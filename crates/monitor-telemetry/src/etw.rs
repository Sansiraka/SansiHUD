use crate::frame_stats::FrameStatsAccumulator;
use crate::unix_now_ms;
use monitor_core::CaptureStatus;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use tracing::{debug, info, warn};
use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    CONTROLTRACE_HANDLE, ENABLE_TRACE_PARAMETERS, EVENT_CONTROL_CODE_ENABLE_PROVIDER,
    EVENT_RECORD, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW, EVENT_TRACE_PROPERTIES,
    EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, WNODE_FLAG_TRACED_GUID,
};
use windows::Win32::System::Performance::QueryPerformanceFrequency;

const SESSION_NAME: &str = "SansiHUD_ETW_PresentTrace";

// Microsoft-Windows-DXGI {CA11C036-0102-4A2D-A6AD-F03CFED5D3C9}
const DXGI_PROVIDER: GUID = GUID::from_u128(0xCA11C036_0102_4A2D_A6AD_F03CFED5D3C9);
// Microsoft-Windows-D3D9 {783ACA0A-790E-4D7F-8451-AA850511C6B9}
const D3D9_PROVIDER: GUID = GUID::from_u128(0x783ACA0A790E4D7F8451AA850511C6B9);
// Microsoft-Windows-Kernel-Network {7DD42A49-5329-4832-8DFD-43D979153A88}
const KERNEL_NETWORK_PROVIDER: GUID = GUID::from_u128(0x7DD42A49_5329_4832_8DFD_43D979153A88);

const DXGI_PRESENT_START_EVENT_ID: u16 = 42;
const DXGI_PRESENT_MPO_START_EVENT_ID: u16 = 55;
const D3D9_PRESENT_START_EVENT_ID: u16 = 1;

const NET_EVENT_TCP_SEND_V4: u16 = 10;
const NET_EVENT_TCP_RECV_V4: u16 = 11;
const NET_EVENT_TCP_RETRANSMIT_V4: u16 = 14;
const NET_EVENT_UDP_SEND_V4: u16 = 42;
const NET_EVENT_UDP_RECV_V4: u16 = 43;

#[derive(Debug, Clone, Copy, Default)]
pub struct PeerTraffic {
    pub packets: u64,
    pub bytes: u64,
    pub last_seen_ms: u64,
    pub is_udp: bool,
}

#[derive(Debug, Default)]
pub struct EtwNetworkTracker {
    pub pid: u32,
    pub peers: HashMap<[u8; 4], PeerTraffic>,
    pub tcp_tx_packets: u64,
    pub tcp_retransmits: u64,
    pub window_start_ms: u64,
}

impl EtwNetworkTracker {
    pub fn reset_for_pid(&mut self, pid: u32, now_ms: u64) {
        self.pid = pid;
        self.peers.clear();
        self.tcp_tx_packets = 0;
        self.tcp_retransmits = 0;
        self.window_start_ms = now_ms;
    }

    /// Renueva solo los contadores TCP de la ventana de 10 s sin descartar peers UDP/TCP activos.
    pub fn reset_tcp_window(&mut self, now_ms: u64) {
        self.tcp_tx_packets = 0;
        self.tcp_retransmits = 0;
        self.window_start_ms = now_ms;
        if self.peers.len() > 128 {
            self.peers
                .retain(|_, info| now_ms.saturating_sub(info.last_seen_ms) <= 6_000);
        }
    }

    pub fn ranked_public_peers(&mut self, pid: u32, now_ms: u64) -> Vec<[u8; 4]> {
        if self.pid != pid || pid == 0 {
            return Vec::new();
        }
        self.peers
            .retain(|_, info| now_ms.saturating_sub(info.last_seen_ms) <= 6_000);
        let mut entries: Vec<([u8; 4], PeerTraffic)> =
            self.peers.iter().map(|(&ip, &t)| (ip, t)).collect();
        entries.sort_by(|a, b| {
            b.1.is_udp
                .cmp(&a.1.is_udp)
                .then_with(|| b.1.packets.cmp(&a.1.packets))
                .then_with(|| b.1.bytes.cmp(&a.1.bytes))
        });
        entries.into_iter().map(|(ip, _)| ip).collect()
    }
}

pub fn is_public_ipv4(octets: [u8; 4]) -> bool {
    let [a, b, _, _] = octets;
    if a == 0 || a == 10 || a == 127 || a >= 224 {
        return false;
    }
    if a == 169 && b == 254 {
        return false;
    }
    if a == 172 && (16..=31).contains(&b) {
        return false;
    }
    if a == 192 && b == 168 {
        return false;
    }
    if a == 100 && (64..=127).contains(&b) {
        return false;
    }
    true
}

struct PidFrameState {
    last_qpc: i64,
    prefer_present_42: bool,
}

struct EtwCallbackContext {
    target_pid: Arc<AtomicU32>,
    frames: Arc<Mutex<FrameStatsAccumulator>>,
    net_stats: Arc<Mutex<EtwNetworkTracker>>,
    qpc_freq: i64,
    state_by_pid: HashMap<u32, PidFrameState>,
}

pub struct EtwFrameCapture {
    stop_flag: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl EtwFrameCapture {
    pub fn start(
        target_pid: Arc<AtomicU32>,
        frames: Arc<Mutex<FrameStatsAccumulator>>,
        net_stats: Arc<Mutex<EtwNetworkTracker>>,
        status: Arc<Mutex<CaptureStatus>>,
        stop_flag: Arc<AtomicBool>,
    ) -> Self {
        let stop_clone = Arc::clone(&stop_flag);
        let handle = thread::Builder::new()
            .name("sansihud-etw".to_string())
            .spawn(move || run_etw_loop(target_pid, frames, net_stats, status, stop_clone))
            .ok();

        Self { stop_flag, handle }
    }
}

impl Drop for EtwFrameCapture {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        stop_existing_session();
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

fn wide_session_name() -> Vec<u16> {
    SESSION_NAME.encode_utf16().chain(std::iter::once(0)).collect()
}

fn build_properties_buffer() -> (Vec<u8>, usize) {
    let name_w = wide_session_name();
    let prop_size = std::mem::size_of::<EVENT_TRACE_PROPERTIES>();
    let total_size = prop_size + name_w.len() * 2;
    let mut buf = vec![0u8; total_size];

    let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    props.Wnode.BufferSize = total_size as u32;
    props.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    props.Wnode.ClientContext = 1; // QPC clock
    props.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    props.MaximumFileSize = 0;
    props.LoggerNameOffset = prop_size as u32;
    props.BufferSize = 64; // 64 KB buffers para mínimo consumo de RAM
    props.MinimumBuffers = 4;
    props.MaximumBuffers = 16;
    props.FlushTimer = 1;

    let name_dst = unsafe { buf.as_mut_ptr().add(prop_size) as *mut u16 };
    unsafe {
        std::ptr::copy_nonoverlapping(name_w.as_ptr(), name_dst, name_w.len());
    }

    (buf, total_size)
}

fn stop_existing_session() {
    let (mut buf, _) = build_properties_buffer();
    let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    let name_w = wide_session_name();
    unsafe {
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE::default(),
            PCWSTR(name_w.as_ptr()),
            props,
            EVENT_TRACE_CONTROL_STOP,
        );
    }
}

fn run_etw_loop(
    target_pid: Arc<AtomicU32>,
    frames: Arc<Mutex<FrameStatsAccumulator>>,
    net_stats: Arc<Mutex<EtwNetworkTracker>>,
    status: Arc<Mutex<CaptureStatus>>,
    stop_flag: Arc<AtomicBool>,
) {
    while !stop_flag.load(Ordering::Relaxed) {
        let should_retry =
            run_etw_once(&target_pid, &frames, &net_stats, &status, &stop_flag);
        if !should_retry || stop_flag.load(Ordering::Relaxed) {
            break;
        }
        warn!("Sesión ETW finalizada inesperadamente; reintentando en 1s...");
        if let Ok(mut st) = status.lock() {
            *st = CaptureStatus::Disabled;
        }
        for _ in 0..10 {
            if stop_flag.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
}

fn run_etw_once(
    target_pid: &Arc<AtomicU32>,
    frames: &Arc<Mutex<FrameStatsAccumulator>>,
    net_stats: &Arc<Mutex<EtwNetworkTracker>>,
    status: &Arc<Mutex<CaptureStatus>>,
    stop_flag: &Arc<AtomicBool>,
) -> bool {
    stop_existing_session();

    let (mut buf, _) = build_properties_buffer();
    let props = unsafe { &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES) };
    let name_w = wide_session_name();
    let mut session_handle = CONTROLTRACE_HANDLE::default();

    let err = unsafe { StartTraceW(&mut session_handle, PCWSTR(name_w.as_ptr()), props) };
    if err == ERROR_ACCESS_DENIED {
        warn!("ETW requiere privilegios de Administrador o grupo 'Performance Log Users'");
        if let Ok(mut st) = status.lock() {
            *st = CaptureStatus::NeedsElevation;
        }
        return false;
    }

    if err == ERROR_ALREADY_EXISTS {
        stop_existing_session();
        let err2 = unsafe { StartTraceW(&mut session_handle, PCWSTR(name_w.as_ptr()), props) };
        if err2 != ERROR_SUCCESS {
            warn!("No se pudo reiniciar sesión ETW: {:?}", err2);
            if let Ok(mut st) = status.lock() {
                *st = CaptureStatus::Disabled;
            }
            return false;
        }
    } else if err != ERROR_SUCCESS {
        warn!("StartTraceW falló con error {:?}", err);
        if let Ok(mut st) = status.lock() {
            *st = CaptureStatus::Disabled;
        }
        return false;
    }

    let enable_params = ENABLE_TRACE_PARAMETERS {
        Version: 2,
        ..Default::default()
    };

    unsafe {
        // Keyword 0x2 (Events) evita inundar el buffer con objetos/analítica DXGI innecesarios.
        let r_dxgi = EnableTraceEx2(
            session_handle,
            &DXGI_PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            4, // TRACE_LEVEL_INFORMATION
            0x2,
            0,
            0,
            Some(&enable_params),
        );
        if r_dxgi != ERROR_SUCCESS {
            warn!("EnableTraceEx2 DXGI devolvió {:?}", r_dxgi);
        }
        let r_d3d9 = EnableTraceEx2(
            session_handle,
            &D3D9_PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            4,
            0xFFFFFFFFFFFFFFFF,
            0,
            0,
            Some(&enable_params),
        );
        if r_d3d9 != ERROR_SUCCESS {
            warn!("EnableTraceEx2 D3D9 devolvió {:?}", r_d3d9);
        }
        // Keyword 0x10 = KERNEL_NETWORK_KEYWORD_IPV4 (TCP/UDP Send/Recv/Retransmit IPv4 por PID)
        let r_net = EnableTraceEx2(
            session_handle,
            &KERNEL_NETWORK_PROVIDER,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            4,
            0x10,
            0,
            0,
            Some(&enable_params),
        );
        if r_net != ERROR_SUCCESS {
            debug!("EnableTraceEx2 Kernel-Network devolvió {:?}", r_net);
        }
    }

    let mut qpc_freq = 10_000_000i64;
    unsafe {
        let _ = QueryPerformanceFrequency(&mut qpc_freq);
    }

    let ctx = Box::new(EtwCallbackContext {
        target_pid: Arc::clone(target_pid),
        frames: Arc::clone(frames),
        net_stats: Arc::clone(net_stats),
        qpc_freq: qpc_freq.max(1),
        state_by_pid: HashMap::with_capacity(8),
    });
    let ctx_ptr = Box::into_raw(ctx);

    let mut logger_name_buf = wide_session_name();
    let mut logfile = EVENT_TRACE_LOGFILEW::default();
    logfile.LoggerName = PWSTR(logger_name_buf.as_mut_ptr());
    logfile.Anonymous1.ProcessTraceMode =
        PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
    logfile.Anonymous2.EventRecordCallback = Some(etw_event_callback);
    logfile.Context = ctx_ptr as *mut std::ffi::c_void;

    let trace_handle: PROCESSTRACE_HANDLE = unsafe { OpenTraceW(&mut logfile) };
    if trace_handle.Value == u64::MAX {
        warn!("OpenTraceW falló al abrir la sesión ETW en tiempo real");
        unsafe {
            drop(Box::from_raw(ctx_ptr));
        }
        stop_existing_session();
        if let Ok(mut st) = status.lock() {
            *st = CaptureStatus::Disabled;
        }
        return false;
    }

    info!("Sesión ETW PresentTrace iniciada correctamente");
    if let Ok(mut st) = status.lock() {
        *st = CaptureStatus::Active;
    }

    let handles = [trace_handle];
    let res = unsafe { ProcessTrace(&handles, None, None) };
    debug!(
        "ProcessTrace finalizado: {:?} (stop={})",
        res,
        stop_flag.load(Ordering::Relaxed)
    );

    unsafe {
        let _ = CloseTrace(trace_handle);
        drop(Box::from_raw(ctx_ptr));
    }
    stop_existing_session();
    !stop_flag.load(Ordering::Relaxed)
}

fn qpc_delta_to_frame_us(delta: i64, qpc_freq: i64) -> Option<u32> {
    if delta <= 0 || qpc_freq <= 0 {
        return None;
    }
    // Evitar truncamiento `as u32` tras pausas muy largas (>71 min) que podrían colarse en [100, 2_000_000].
    let us = (delta as i128 * 1_000_000) / (qpc_freq as i128);
    if (100..=2_000_000).contains(&us) {
        Some(us as u32)
    } else {
        None
    }
}

unsafe extern "system" fn etw_event_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let rec = &*record;
    let provider = rec.EventHeader.ProviderId;
    let event_id = rec.EventHeader.EventDescriptor.Id;

    let ctx_ptr = rec.UserContext as *mut EtwCallbackContext;
    if ctx_ptr.is_null() {
        return;
    }
    let ctx = &mut *ctx_ptr;

    if provider == KERNEL_NETWORK_PROVIDER {
        handle_kernel_network_event(rec, event_id, ctx);
        return;
    }

    let is_dxgi_42 = provider == DXGI_PROVIDER && event_id == DXGI_PRESENT_START_EVENT_ID;
    let is_dxgi_55 = provider == DXGI_PROVIDER && event_id == DXGI_PRESENT_MPO_START_EVENT_ID;
    let is_d3d9 = provider == D3D9_PROVIDER && event_id == D3D9_PRESENT_START_EVENT_ID;

    if !is_dxgi_42 && !is_dxgi_55 && !is_d3d9 {
        return;
    }

    let target = ctx.target_pid.load(Ordering::Relaxed);
    let pid = rec.EventHeader.ProcessId;
    if target == 0 || pid != target {
        return;
    }

    let ts_qpc = rec.EventHeader.TimeStamp;
    if let Some(st) = ctx.state_by_pid.get_mut(&pid) {
        if is_dxgi_42 {
            st.prefer_present_42 = true;
        } else if is_dxgi_55 && st.prefer_present_42 {
            // Evitar doble conteo si el runtime emite 42 y 55 para el mismo frame.
            return;
        }
        let delta = ts_qpc.saturating_sub(st.last_qpc);
        st.last_qpc = ts_qpc;
        if let Some(duration_us) = qpc_delta_to_frame_us(delta, ctx.qpc_freq) {
            if let Ok(mut acc) = ctx.frames.lock() {
                acc.push_frame(unix_now_ms(), duration_us);
            }
        }
    } else {
        if ctx.state_by_pid.len() > 32 {
            let max_age_qpc = ctx.qpc_freq.saturating_mul(60);
            ctx.state_by_pid
                .retain(|&p, st| p == pid || ts_qpc.saturating_sub(st.last_qpc) <= max_age_qpc);
        }
        ctx.state_by_pid.insert(
            pid,
            PidFrameState {
                last_qpc: ts_qpc,
                prefer_present_42: is_dxgi_42,
            },
        );
    }
}

unsafe fn handle_kernel_network_event(
    rec: &EVENT_RECORD,
    event_id: u16,
    ctx: &EtwCallbackContext,
) {
    if !matches!(
        event_id,
        NET_EVENT_TCP_SEND_V4
            | NET_EVENT_TCP_RECV_V4
            | NET_EVENT_TCP_RETRANSMIT_V4
            | NET_EVENT_UDP_SEND_V4
            | NET_EVENT_UDP_RECV_V4
    ) {
        return;
    }
    if rec.UserData.is_null() || rec.UserDataLength < 16 {
        return;
    }
    let data = std::slice::from_raw_parts(rec.UserData as *const u8, rec.UserDataLength as usize);
    let pid = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let target = ctx.target_pid.load(Ordering::Relaxed);
    if target == 0 || pid != target {
        return;
    }

    let size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as u64;
    let daddr = [data[8], data[9], data[10], data[11]];
    let saddr = [data[12], data[13], data[14], data[15]];

    let is_send = matches!(
        event_id,
        NET_EVENT_TCP_SEND_V4 | NET_EVENT_TCP_RETRANSMIT_V4 | NET_EVENT_UDP_SEND_V4
    );
    let remote_ip = if is_send { daddr } else { saddr };
    let now_ms = unix_now_ms();

    if let Ok(mut tracker) = ctx.net_stats.try_lock() {
        if tracker.pid != pid {
            tracker.reset_for_pid(pid, now_ms);
        } else if now_ms.saturating_sub(tracker.window_start_ms) > 10_000 {
            tracker.reset_tcp_window(now_ms);
        }
        if event_id == NET_EVENT_TCP_SEND_V4 {
            tracker.tcp_tx_packets += 1;
        } else if event_id == NET_EVENT_TCP_RETRANSMIT_V4 {
            tracker.tcp_retransmits += 1;
        }
        if is_public_ipv4(remote_ip) {
            let is_udp = matches!(event_id, NET_EVENT_UDP_SEND_V4 | NET_EVENT_UDP_RECV_V4);
            let entry = tracker.peers.entry(remote_ip).or_default();
            entry.packets += 1;
            entry.bytes += size;
            entry.last_seen_ms = now_ms;
            entry.is_udp |= is_udp;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qpc_delta_rejects_long_pause_wraparound() {
        let freq = 10_000_000i64;
        // Delta normal de 16.67 ms (60 FPS)
        assert_eq!(qpc_delta_to_frame_us(166_667, freq), Some(16_666));
        // Pausa de ~71.58 min (2^32 us + 16_000 us): antes envolvía a 16_000 us al castear a u32.
        let huge_delta = ((u32::MAX as i64 + 16_001) * freq) / 1_000_000;
        assert_eq!(qpc_delta_to_frame_us(huge_delta, freq), None);
        assert_eq!(qpc_delta_to_frame_us(0, freq), None);
    }

    #[test]
    fn reset_tcp_window_preserves_active_peers() {
        let mut tracker = EtwNetworkTracker::default();
        tracker.reset_for_pid(4242, 1000);
        tracker.peers.insert(
            [162, 249, 72, 1],
            PeerTraffic {
                packets: 12,
                bytes: 2400,
                last_seen_ms: 10_500,
                is_udp: true,
            },
        );
        tracker.tcp_tx_packets = 50;
        tracker.tcp_retransmits = 3;

        tracker.reset_tcp_window(11_500);
        assert_eq!(tracker.tcp_tx_packets, 0);
        assert_eq!(tracker.tcp_retransmits, 0);
        assert_eq!(tracker.window_start_ms, 11_500);
        assert_eq!(tracker.ranked_public_peers(4242, 11_500), vec![[162, 249, 72, 1]]);
    }
}
