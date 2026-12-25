use crate::etw::{is_public_ipv4, EtwNetworkTracker};
use crate::unix_now_ms;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterface, GetExtendedTcpTable, GetIfEntry2, GetIfTable2,
    IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, MIB_IF_ROW2, MIB_IF_TABLE2,
    MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL,
};
use windows::Win32::Networking::WinSock::AF_INET;

const IF_TYPE_SOFTWARE_LOOPBACK: u32 = 24;
const IF_OPER_STATUS_UP: i32 = 1;
const MIB_TCP_STATE_ESTAB: u32 = 5;
const IP_SUCCESS: u32 = 0;

const FALLBACK_DNS_A: [u8; 4] = [1, 1, 1, 1];
const FALLBACK_DNS_B: [u8; 4] = [8, 8, 8, 8];
const LOSS_WINDOW_LEN: usize = 20;
const PROBE_INTERVAL_MS: u64 = 500;
const ICMP_TIMEOUT_MS: u32 = 600;
const ICMP_UNVERIFIED_GAME_TIMEOUT_MS: u32 = 300;
const GAME_BLOCK_TTL_SECS: u64 = 300;
const FALLBACK_COOLDOWN_SECS: u64 = 10;
const STALE_HOLD_SECS: u64 = 4;

#[derive(Debug, Clone, Default)]
pub struct NetworkSnapshot {
    pub latency_ms: Option<f32>,
    pub packet_loss_pct: Option<f32>,
    pub download_mbps: Option<f32>,
    pub upload_mbps: Option<f32>,
    pub target: String,
    pub target_is_game: bool,
    pub active: bool,
}

#[derive(Debug, Default)]
struct IpProbeState {
    ever_replied: bool,
    consecutive_fails: u32,
    blocked_until: Option<Instant>,
    history: VecDeque<bool>,
    last_rtt_ms: Option<f32>,
}

impl IpProbeState {
    fn is_blocked(&self, now: Instant) -> bool {
        self.blocked_until.is_some_and(|until| now < until)
    }

    fn record_success(&mut self, rtt_ms: f32) {
        self.ever_replied = true;
        self.consecutive_fails = 0;
        self.blocked_until = None;
        self.last_rtt_ms = Some(rtt_ms);
        if self.history.len() >= LOSS_WINDOW_LEN {
            self.history.pop_front();
        }
        self.history.push_back(true);
    }

    /// Devuelve `true` si el destino quedó marcado en enfriamiento/bloqueado porque nunca respondió.
    fn record_failure(&mut self, now: Instant, is_fallback: bool) -> bool {
        self.consecutive_fails += 1;
        if !self.ever_replied {
            let threshold = if is_fallback { 3 } else { 2 };
            if self.consecutive_fails >= threshold {
                let ttl = if is_fallback {
                    FALLBACK_COOLDOWN_SECS
                } else {
                    GAME_BLOCK_TTL_SECS
                };
                self.blocked_until = Some(now + Duration::from_secs(ttl));
                return true;
            }
            return false;
        }
        if self.history.len() >= LOSS_WINDOW_LEN {
            self.history.pop_front();
        }
        self.history.push_back(false);
        if self.consecutive_fails >= 12 {
            // El servidor pudo haber cerrado o cambiado; reevaluar en el próximo ciclo.
            self.ever_replied = false;
            self.consecutive_fails = 0;
            self.history.clear();
        }
        false
    }

    fn loss_pct(&self) -> Option<f32> {
        if !self.ever_replied || self.history.is_empty() {
            return None;
        }
        let lost = self.history.iter().filter(|&&ok| !ok).count();
        Some((lost as f32 / self.history.len() as f32) * 100.0)
    }
}

struct SpeedTracker {
    prev_if_index: Option<u32>,
    prev_in_octets: u64,
    prev_out_octets: u64,
    prev_at: Option<Instant>,
}

impl SpeedTracker {
    fn new() -> Self {
        Self {
            prev_if_index: None,
            prev_in_octets: 0,
            prev_out_octets: 0,
            prev_at: None,
        }
    }

    fn sample(&mut self, target_hint: Option<[u8; 4]>) -> (Option<f32>, Option<f32>) {
        let Some((if_idx, in_octets, out_octets)) = read_active_interface_octets(target_hint)
        else {
            return (None, None);
        };
        let now = Instant::now();
        let res = match (self.prev_if_index, self.prev_at) {
            (Some(prev_idx), Some(prev_t)) if prev_idx == if_idx => {
                let dt = now.duration_since(prev_t).as_secs_f64();
                if dt >= 0.15 {
                    let d_in = in_octets.saturating_sub(self.prev_in_octets);
                    let d_out = out_octets.saturating_sub(self.prev_out_octets);
                    let dl = ((d_in as f64 * 8.0) / (dt * 1_000_000.0)) as f32;
                    let ul = ((d_out as f64 * 8.0) / (dt * 1_000_000.0)) as f32;
                    (Some(dl.max(0.0)), Some(ul.max(0.0)))
                } else {
                    (None, None)
                }
            }
            _ => (None, None),
        };
        self.prev_if_index = Some(if_idx);
        self.prev_in_octets = in_octets;
        self.prev_out_octets = out_octets;
        self.prev_at = Some(now);
        res
    }
}

/// Monitor ligero de red (latencia ICMP al servidor del juego o Internet,
/// pérdida de paquetes por ventana móvil/retransmisiones TCP y velocidad de red).
pub struct NetworkMonitor {
    latest: Arc<Mutex<NetworkSnapshot>>,
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl NetworkMonitor {
    pub fn start(
        target_pid: Arc<AtomicU32>,
        in_game_flag: Arc<AtomicBool>,
        etw_net: Arc<Mutex<EtwNetworkTracker>>,
        stop_flag: Arc<AtomicBool>,
    ) -> Self {
        let latest = Arc::new(Mutex::new(NetworkSnapshot::default()));
        let latest_clone = Arc::clone(&latest);
        let stop_clone = Arc::clone(&stop_flag);

        let handle = thread::Builder::new()
            .name("sansihud-netprobe".to_string())
            .spawn(move || {
                run_network_loop(target_pid, in_game_flag, etw_net, latest_clone, stop_clone)
            })
            .ok();

        Self {
            latest,
            stop_flag,
            handle,
        }
    }

    pub fn snapshot(&self) -> NetworkSnapshot {
        self.latest
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Drop for NetworkMonitor {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

struct ProbeOutcome {
    latency_ms: Option<f32>,
    packet_loss_pct: Option<f32>,
    target: String,
    target_is_game: bool,
    replied: bool,
}

fn probe_best_target<F>(
    game_candidates: &[[u8; 4]],
    ip_states: &mut HashMap<Ipv4Addr, IpProbeState>,
    now: Instant,
    mut probe_fn: F,
) -> ProbeOutcome
where
    F: FnMut(Ipv4Addr, u32) -> Option<f32>,
{
    let mut attempts: Vec<(Ipv4Addr, bool)> = Vec::with_capacity(4);

    for octets in game_candidates {
        let ip = Ipv4Addr::from(*octets);
        if !ip_states.get(&ip).is_some_and(|st| st.is_blocked(now)) {
            attempts.push((ip, true));
            if attempts.len() >= 2 {
                break;
            }
        }
    }

    let mut fallback_added = false;
    for fallback in [FALLBACK_DNS_A, FALLBACK_DNS_B] {
        let ip = Ipv4Addr::from(fallback);
        if !ip_states.get(&ip).is_some_and(|st| st.is_blocked(now)) {
            attempts.push((ip, false));
            fallback_added = true;
        }
    }
    // Si ambos DNS estuvieron en enfriamiento temporal, reintentar 1.1.1.1 en lugar de quedarse ciego.
    if !fallback_added {
        attempts.push((Ipv4Addr::from(FALLBACK_DNS_A), false));
    }

    let mut out = ProbeOutcome {
        latency_ms: None,
        packet_loss_pct: None,
        target: String::new(),
        target_is_game: false,
        replied: false,
    };

    for (ip, is_game_ip) in attempts {
        let ever_replied = ip_states.get(&ip).is_some_and(|st| st.ever_replied);
        let timeout_ms = if is_game_ip && !ever_replied {
            ICMP_UNVERIFIED_GAME_TIMEOUT_MS
        } else {
            ICMP_TIMEOUT_MS
        };

        let rtt = probe_fn(ip, timeout_ms);
        let st = ip_states.entry(ip).or_default();

        if let Some(ms) = rtt {
            st.record_success(ms);
            out.latency_ms = Some(ms);
            out.packet_loss_pct = st.loss_pct();
            out.target = ip.to_string();
            out.target_is_game = is_game_ip;
            out.replied = true;
            return out;
        }

        let newly_blocked = st.record_failure(now, !is_game_ip);
        if !newly_blocked && st.ever_replied {
            // Destino verificado sufrió una pérdida real de paquete; reportarla directamente.
            out.latency_ms = st.last_rtt_ms;
            out.packet_loss_pct = st.loss_pct();
            out.target = ip.to_string();
            out.target_is_game = is_game_ip;
            out.replied = false;
            return out;
        }
        // Si es un destino de juego que bloquea ICMP (ej. servidor UDP de Riot/LoL),
        // continuar inmediatamente con el siguiente candidato o el respaldo en este mismo ciclo.
    }

    out
}

fn run_network_loop(
    target_pid: Arc<AtomicU32>,
    in_game_flag: Arc<AtomicBool>,
    etw_net: Arc<Mutex<EtwNetworkTracker>>,
    latest: Arc<Mutex<NetworkSnapshot>>,
    stop_flag: Arc<AtomicBool>,
) {
    let mut icmp_handle = unsafe { IcmpCreateFile() }.ok();
    let mut speed = SpeedTracker::new();
    let mut ip_states: HashMap<Ipv4Addr, IpProbeState> = HashMap::new();
    let mut last_dl: Option<f32> = None;
    let mut last_ul: Option<f32> = None;
    let mut last_speed_at: Option<Instant> = None;

    let mut held_latency: Option<f32> = None;
    let mut held_loss: Option<f32> = None;
    let mut held_target = String::new();
    let mut held_is_game = false;
    let mut held_at: Option<Instant> = None;
    let mut prev_in_game = false;
    let mut total_fail_streak: u32 = 0;

    while !stop_flag.load(Ordering::Relaxed) {
        let tick_start = Instant::now();
        let pid = target_pid.load(Ordering::Relaxed);
        let in_game = in_game_flag.load(Ordering::Relaxed);
        let now_ms = unix_now_ms();

        if in_game != prev_in_game {
            // Al entrar o salir de un juego, no retener latencia del destino anterior.
            held_latency = None;
            held_loss = None;
            held_target.clear();
            held_is_game = false;
            held_at = None;
            prev_in_game = in_game;
        }

        let (game_candidates, etw_tcp_loss) = collect_game_candidates(pid, in_game, &etw_net, now_ms);
        let primary_hint = game_candidates.first().copied();
        let (dl, ul) = speed.sample(primary_hint);
        let speed_now = Instant::now();
        if dl.is_some() || ul.is_some() {
            last_dl = dl;
            last_ul = ul;
            last_speed_at = Some(speed_now);
        } else if last_speed_at
            .is_some_and(|t| speed_now.duration_since(t) > Duration::from_secs(STALE_HOLD_SECS))
        {
            // Limpiar velocidades obsoletas si la interfaz desapareció o cambió durante >4 s.
            last_dl = None;
            last_ul = None;
            last_speed_at = None;
        }

        if icmp_handle.is_none() {
            icmp_handle = unsafe { IcmpCreateFile() }.ok();
        }

        let now = Instant::now();
        if ip_states.len() > 64 {
            ip_states.retain(|_, st| st.is_blocked(now) || st.ever_replied);
        }

        let mut latency_ms: Option<f32> = None;
        let mut packet_loss_pct: Option<f32> = None;
        let mut target_str = String::new();
        let mut target_is_game = false;

        if let Some(h_icmp) = icmp_handle {
            let outcome = probe_best_target(&game_candidates, &mut ip_states, now, |ip, timeout| {
                send_icmp_echo(h_icmp, ip.octets(), timeout)
            });

            if outcome.replied {
                total_fail_streak = 0;
                latency_ms = outcome.latency_ms;
                packet_loss_pct = outcome.packet_loss_pct;
                target_str = outcome.target.clone();
                target_is_game = outcome.target_is_game;

                held_latency = latency_ms;
                held_loss = packet_loss_pct;
                held_target = outcome.target;
                held_is_game = outcome.target_is_game;
                held_at = Some(now);
            } else if outcome.latency_ms.is_some() {
                total_fail_streak = 0;
                latency_ms = outcome.latency_ms;
                packet_loss_pct = outcome.packet_loss_pct;
                target_str = outcome.target.clone();
                target_is_game = outcome.target_is_game;

                held_latency = latency_ms;
                held_loss = packet_loss_pct;
                held_target = outcome.target;
                held_is_game = outcome.target_is_game;
                held_at = Some(now);
            } else {
                total_fail_streak += 1;
                if total_fail_streak >= 3 {
                    // Posible handle ICMP obsoleto tras suspensión de Windows o cambio de red: reabrir.
                    unsafe {
                        let _ = IcmpCloseHandle(h_icmp);
                    }
                    icmp_handle = unsafe { IcmpCreateFile() }.ok();
                    total_fail_streak = 0;
                }
                if held_at.is_some_and(|t| now.duration_since(t) <= Duration::from_secs(STALE_HOLD_SECS))
                {
                    latency_ms = held_latency;
                    packet_loss_pct = held_loss;
                    target_str = held_target.clone();
                    target_is_game = held_is_game;
                }
            }
        }

        if let Some(tcp_loss) = etw_tcp_loss {
            packet_loss_pct = Some(packet_loss_pct.map_or(tcp_loss, |l| l.max(tcp_loss)));
        }

        if let Ok(mut guard) = latest.lock() {
            guard.latency_ms = latency_ms;
            guard.packet_loss_pct = packet_loss_pct.map(|v| v.clamp(0.0, 100.0));
            guard.download_mbps = last_dl;
            guard.upload_mbps = last_ul;
            guard.target = target_str;
            guard.target_is_game = target_is_game;
            guard.active = last_dl.is_some() || latency_ms.is_some();
        }

        let elapsed = tick_start.elapsed();
        let target_sleep = Duration::from_millis(PROBE_INTERVAL_MS);
        if elapsed < target_sleep {
            let mut remaining = target_sleep - elapsed;
            while remaining > Duration::ZERO && !stop_flag.load(Ordering::Relaxed) {
                let step = remaining.min(Duration::from_millis(100));
                thread::sleep(step);
                remaining = remaining.saturating_sub(step);
            }
        }
    }

    if let Some(h) = icmp_handle {
        unsafe {
            let _ = IcmpCloseHandle(h);
        }
    }
}

fn collect_game_candidates(
    pid: u32,
    in_game: bool,
    etw_net: &Arc<Mutex<EtwNetworkTracker>>,
    now_ms: u64,
) -> (Vec<[u8; 4]>, Option<f32>) {
    if pid == 0 || !in_game {
        return (Vec::new(), None);
    }

    let mut out: Vec<[u8; 4]> = Vec::new();
    let mut tcp_loss = None;

    if let Ok(mut tracker) = etw_net.try_lock() {
        out = tracker.ranked_public_peers(pid, now_ms);
        if tracker.pid == pid && tracker.tcp_tx_packets >= 10 {
            let pct = (tracker.tcp_retransmits as f32 / tracker.tcp_tx_packets as f32) * 100.0;
            tcp_loss = Some(pct.clamp(0.0, 100.0));
        }
    }

    for tcp_ip in find_tcp_remote_ips_for_pid(pid) {
        if !out.contains(&tcp_ip) {
            out.push(tcp_ip);
        }
    }

    (out, tcp_loss)
}

fn find_tcp_remote_ips_for_pid(pid: u32) -> Vec<[u8; 4]> {
    let mut size = 0u32;
    let family = AF_INET.0 as u32;
    let _ = unsafe { GetExtendedTcpTable(None, &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return Vec::new();
    }
    let mut buf = vec![0u8; size as usize];
    let ret = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut size,
            false,
            family,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if ret != NO_ERROR.0 {
        return Vec::new();
    }

    let table = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
    let count = table.dwNumEntries as usize;
    let header_size = std::mem::size_of::<u32>();
    let row_size = std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
    let max_rows = buf.len().saturating_sub(header_size) / row_size;
    let safe_count = count.min(max_rows);
    let rows = unsafe { std::slice::from_raw_parts(table.table.as_ptr(), safe_count) };

    let mut ips = Vec::new();
    for r in rows {
        if r.dwOwningPid == pid && r.dwState == MIB_TCP_STATE_ESTAB {
            let octets = r.dwRemoteAddr.to_ne_bytes();
            if is_public_ipv4(octets) && !ips.contains(&octets) {
                ips.push(octets);
            }
        }
    }
    ips
}

fn send_icmp_echo(icmp_handle: HANDLE, dest_octets: [u8; 4], timeout_ms: u32) -> Option<f32> {
    let dest_addr = u32::from_ne_bytes(dest_octets);
    let payload: [u8; 32] = *b"SansiHUDNetworkLatencyProbe12345";
    let reply_size = std::mem::size_of::<ICMP_ECHO_REPLY>() + payload.len() + 32;
    let mut reply_buf = vec![0u8; reply_size];

    let replies = unsafe {
        IcmpSendEcho(
            icmp_handle,
            dest_addr,
            payload.as_ptr() as *const c_void,
            payload.len() as u16,
            None,
            reply_buf.as_mut_ptr() as *mut c_void,
            reply_size as u32,
            timeout_ms,
        )
    };
    if replies == 0 {
        return None;
    }

    let reply = unsafe { &*(reply_buf.as_ptr() as *const ICMP_ECHO_REPLY) };
    if reply.Status == IP_SUCCESS {
        Some(reply.RoundTripTime as f32)
    } else {
        None
    }
}

fn read_active_interface_octets(target_hint: Option<[u8; 4]>) -> Option<(u32, u64, u64)> {
    let dest = target_hint.unwrap_or(FALLBACK_DNS_A);
    let dest_addr = u32::from_ne_bytes(dest);
    let mut best_idx = 0u32;
    if unsafe { GetBestInterface(dest_addr, &mut best_idx) } == NO_ERROR.0 && best_idx > 0 {
        let mut row = MIB_IF_ROW2 {
            InterfaceIndex: best_idx,
            ..Default::default()
        };
        if unsafe { GetIfEntry2(&mut row) } == NO_ERROR {
            return Some((best_idx, row.InOctets, row.OutOctets));
        }
    }

    let mut table_ptr: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
    if unsafe { GetIfTable2(&mut table_ptr) } != NO_ERROR || table_ptr.is_null() {
        return None;
    }
    let mut total_in = 0u64;
    let mut total_out = 0u64;
    let mut found = false;
    unsafe {
        let table = &*table_ptr;
        let rows = std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
        for row in rows {
            if row.OperStatus.0 == IF_OPER_STATUS_UP
                && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
                && row.PhysicalAddressLength > 0
            {
                total_in = total_in.saturating_add(row.InOctets);
                total_out = total_out.saturating_add(row.OutOctets);
                found = true;
            }
        }
        FreeMibTable(table_ptr as *const c_void);
    }
    found.then_some((0, total_in, total_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_private_and_special_ipv4_addresses() {
        assert!(!is_public_ipv4([127, 0, 0, 1]));
        assert!(!is_public_ipv4([10, 0, 0, 5]));
        assert!(!is_public_ipv4([172, 16, 1, 2]));
        assert!(!is_public_ipv4([192, 168, 1, 1]));
        assert!(!is_public_ipv4([169, 254, 10, 1]));
        assert!(!is_public_ipv4([224, 0, 0, 1]));
        assert!(is_public_ipv4([1, 1, 1, 1]));
        assert!(is_public_ipv4([162, 249, 72, 1]));
    }

    #[test]
    fn icmp_blocking_server_does_not_report_fake_packet_loss() {
        let mut st = IpProbeState::default();
        let now = Instant::now();
        assert!(!st.record_failure(now, false));
        assert_eq!(st.loss_pct(), None);
        assert!(st.record_failure(now, false));
        assert!(st.is_blocked(now + Duration::from_secs(10)));
        assert_eq!(st.loss_pct(), None);

        // Un destino verificado sí reporta pérdida real.
        let mut verified = IpProbeState::default();
        verified.record_success(20.0);
        verified.record_success(22.0);
        verified.record_success(21.0);
        assert!(!verified.record_failure(now, false));
        let loss = verified.loss_pct().unwrap();
        assert!((loss - 25.0).abs() < 0.01);
    }

    #[test]
    fn blocked_game_ip_falls_back_in_same_tick_without_blank_latency() {
        let mut states = HashMap::new();
        let now = Instant::now();
        let game_udp_blocked = [104, 160, 136, 50];
        let game_tcp_ok = [104, 16, 55, 40];

        let out = probe_best_target(
            &[game_udp_blocked, game_tcp_ok],
            &mut states,
            now,
            |ip, _| {
                if ip == Ipv4Addr::from(game_udp_blocked) {
                    None
                } else {
                    Some(18.0)
                }
            },
        );
        assert!(out.replied);
        assert_eq!(out.latency_ms, Some(18.0));
        assert_eq!(out.packet_loss_pct, Some(0.0));
        assert_eq!(out.target, "104.16.55.40");
        assert!(out.target_is_game);

        // Si ambos candidatos del juego bloquean ICMP, cae a 1.1.1.1 en el mismo ciclo.
        let out2 = probe_best_target(&[game_udp_blocked], &mut states, now, |ip, _| {
            if ip == Ipv4Addr::from(FALLBACK_DNS_A) {
                Some(15.0)
            } else {
                None
            }
        });
        assert!(out2.replied);
        assert_eq!(out2.latency_ms, Some(15.0));
        assert_eq!(out2.target, "1.1.1.1");
        assert!(!out2.target_is_game);
    }

    #[test]
    fn reads_interface_octets_without_panicking() {
        let _ = read_active_interface_octets(None);
        let _ = find_tcp_remote_ips_for_pid(std::process::id());
    }
}
