pub mod etw;
pub mod frame_stats;
pub mod hook_ipc;
pub mod network;
pub mod pawnio;
pub mod sensors;
pub mod simulator;

use etw::EtwNetworkTracker;
use frame_stats::FrameStatsAccumulator;
use monitor_core::{CaptureMode, CaptureStatus, DisplayMode, GraphicsApi, TelemetrySnapshot};
use network::NetworkMonitor;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

pub use etw::EtwFrameCapture;
pub use hook_ipc::HookTelemetryReader;
pub use sensors::HardwareSensors;
pub use simulator::SimulatedTelemetry;

#[derive(Debug, Clone)]
pub struct TelemetryConfig {
    pub capture_mode: CaptureMode,
    pub simulate: bool,
}

/// Orquestador ligero de telemetría (ETW / Hook IPC + sensores nativos Win32/DXGI/PDH/ADL/NVML).
pub struct TelemetryCollector {
    target_pid: Arc<AtomicU32>,
    in_game_flag: Arc<AtomicBool>,
    etw_frames: Arc<Mutex<FrameStatsAccumulator>>,
    hook_frames: FrameStatsAccumulator,
    etw_status: Arc<Mutex<CaptureStatus>>,
    etw_capture: Option<EtwFrameCapture>,
    net_monitor: Option<NetworkMonitor>,
    hook_reader: HookTelemetryReader,
    sensors: HardwareSensors,
    simulator: SimulatedTelemetry,
    simulate: bool,
    capture_mode: CaptureMode,
    custom_games: Vec<String>,
    excluded_apps: Vec<String>,
    target_monitor: String,
    gfx_cache_pid: u32,
    gfx_cache_info: sensors::ProcessGraphicsInfo,
    gfx_cache_last_probe_ms: u64,
    gfx_cache_attempts: u8,
    stop_flag: Arc<AtomicBool>,
}

impl TelemetryCollector {
    pub fn new(config: TelemetryConfig) -> Self {
        let target_pid = Arc::new(AtomicU32::new(0));
        let in_game_flag = Arc::new(AtomicBool::new(false));
        let etw_frames = Arc::new(Mutex::new(FrameStatsAccumulator::new()));
        let etw_net = Arc::new(Mutex::new(EtwNetworkTracker::default()));
        let etw_status = Arc::new(Mutex::new(CaptureStatus::Disabled));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let etw_capture = if !config.simulate && config.capture_mode != CaptureMode::Dx11HookIpc {
            Some(EtwFrameCapture::start(
                Arc::clone(&target_pid),
                Arc::clone(&etw_frames),
                Arc::clone(&etw_net),
                Arc::clone(&etw_status),
                Arc::clone(&stop_flag),
            ))
        } else {
            None
        };

        let net_monitor = if !config.simulate {
            Some(NetworkMonitor::start(
                Arc::clone(&target_pid),
                Arc::clone(&in_game_flag),
                Arc::clone(&etw_net),
                Arc::clone(&stop_flag),
            ))
        } else {
            None
        };

        Self {
            target_pid,
            in_game_flag,
            etw_frames,
            hook_frames: FrameStatsAccumulator::new(),
            etw_status,
            etw_capture,
            net_monitor,
            hook_reader: HookTelemetryReader::new(),
            sensors: HardwareSensors::new(),
            simulator: SimulatedTelemetry::new(),
            simulate: config.simulate,
            capture_mode: config.capture_mode,
            custom_games: Vec::new(),
            excluded_apps: Vec::new(),
            target_monitor: "auto".to_string(),
            gfx_cache_pid: 0,
            gfx_cache_info: sensors::ProcessGraphicsInfo::default(),
            gfx_cache_last_probe_ms: 0,
            gfx_cache_attempts: 0,
            stop_flag,
        }
    }

    pub fn set_capture_mode(&mut self, mode: CaptureMode) {
        self.capture_mode = mode;
    }

    pub fn set_custom_games(&mut self, games: Vec<String>) {
        self.custom_games = games;
    }

    pub fn set_excluded_apps(&mut self, apps: Vec<String>) {
        self.excluded_apps = apps;
    }

    pub fn set_target_monitor(&mut self, target: String) {
        self.target_monitor = target;
    }

    pub fn sample(&mut self) -> TelemetrySnapshot {
        let now_ms = unix_now_ms();
        if self.simulate {
            return self.simulator.sample(now_ms);
        }

        let fg = sensors::detect_foreground_app();
        let prev_pid = self.target_pid.swap(fg.pid, Ordering::Relaxed);
        if prev_pid != fg.pid && fg.pid != 0 {
            if let Ok(mut acc) = self.etw_frames.lock() {
                acc.clear();
            }
        }

        let mut hw = self.sensors.sample();

        // Intentar leer frames del Hook IPC si está activo (Fullscreen exclusivo o fallback sin admin).
        let hook_active = if self.capture_mode != CaptureMode::EtwOnly {
            self.hook_reader.poll(&mut self.hook_frames, now_ms)
        } else {
            false
        };

        let is_fullscreen_monitor = fg.is_fullscreen_monitor;
        let fg_pid = fg.pid;
        let hook_foreground_active =
            hook_active && (fg_pid == 0 || fg_pid == self.hook_reader.last_pid());

        let (frame_metrics, status) = if hook_foreground_active
            && (self.capture_mode == CaptureMode::Dx11HookIpc
                || matches!(
                    self.etw_status.lock().ok().map(|s| *s),
                    Some(CaptureStatus::NeedsElevation | CaptureStatus::Disabled)
                ))
        {
            (self.hook_frames.snapshot(now_ms), CaptureStatus::UsingHookIpc)
        } else if let Ok(mut acc) = self.etw_frames.lock() {
            let status = self
                .etw_status
                .lock()
                .map(|s| *s)
                .unwrap_or(CaptureStatus::Disabled);
            (acc.snapshot(now_ms), status)
        } else {
            (Default::default(), CaptureStatus::Disabled)
        };

        let (mon_left, mon_top, mon_w, mon_h) = resolve_target_monitor(
            &self.target_monitor,
            &hw.monitors,
            &fg,
            hw.monitor_width,
            hw.monitor_height,
        );

        let active_process = if hook_foreground_active {
            self.hook_reader
                .last_process_name()
                .unwrap_or(fg.name)
        } else {
            fg.name
        };
        let active_pid = if hook_foreground_active {
            self.hook_reader.last_pid()
        } else {
            fg_pid
        };
        let is_excluded = monitor_core::matches_exe_list(&self.excluded_apps, &active_process);
        let in_custom =
            !is_excluded && monitor_core::matches_exe_list(&self.custom_games, &active_process);
        let in_game = active_pid != 0
            && !is_excluded
            && (hook_foreground_active
                || in_custom
                || (!sensors::is_non_game_process(&active_process)
                    && (is_fullscreen_monitor || frame_metrics.fps >= 2.0)));
        self.in_game_flag.store(in_game, Ordering::Relaxed);

        let display_mode = if !in_game {
            DisplayMode::Desktop
        } else if fg.is_exclusive_fullscreen {
            DisplayMode::ExclusiveFullscreen
        } else if is_fullscreen_monitor {
            DisplayMode::Borderless
        } else {
            DisplayMode::Windowed
        };

        let gfx_info = if in_game && active_pid > 0 {
            let need_probe = active_pid != self.gfx_cache_pid
                || (self.gfx_cache_info.api == GraphicsApi::Unknown
                    && self.gfx_cache_attempts < 5
                    && now_ms.saturating_sub(self.gfx_cache_last_probe_ms) >= 2_000);
            if need_probe {
                if active_pid != self.gfx_cache_pid {
                    self.gfx_cache_pid = active_pid;
                    self.gfx_cache_attempts = 0;
                }
                self.gfx_cache_info = sensors::inspect_process_graphics(active_pid, &active_process);
                self.gfx_cache_last_probe_ms = now_ms;
                self.gfx_cache_attempts = self.gfx_cache_attempts.saturating_add(1);
            }
            self.gfx_cache_info
        } else {
            self.gfx_cache_pid = 0;
            self.gfx_cache_info = sensors::ProcessGraphicsInfo::default();
            self.gfx_cache_attempts = 0;
            self.gfx_cache_last_probe_ms = 0;
            sensors::ProcessGraphicsInfo::default()
        };

        let net = self
            .net_monitor
            .as_ref()
            .map(|m| m.snapshot())
            .unwrap_or_default();
        hw.sources.net_probe = net.active;

        TelemetrySnapshot {
            timestamp_ms: now_ms,
            active_pid,
            active_process,
            in_game,
            fps: frame_metrics.fps,
            frametime_ms: frame_metrics.frametime_ms,
            fps_1_low: frame_metrics.fps_1_low,
            fps_0_1_low: frame_metrics.fps_0_1_low,
            frametime_history: frame_metrics.history,
            gpu_name: hw.gpu_name,
            gpu_usage_pct: hw.gpu_usage_pct,
            gpu_temp_c: hw.gpu_temp_c,
            gpu_hotspot_c: hw.gpu_hotspot_c,
            gpu_power_w: hw.gpu_power_w,
            gpu_clock_mhz: hw.gpu_clock_mhz,
            vram_used_mb: hw.vram_used_mb,
            vram_budget_mb: hw.vram_budget_mb,
            cpu_usage_pct: hw.cpu_usage_pct,
            cpu_temp_c: hw.cpu_temp_c,
            cpu_clock_mhz: hw.cpu_clock_mhz,
            ram_used_mb: hw.ram_used_mb,
            ram_total_mb: hw.ram_total_mb,
            monitor_width: mon_w,
            monitor_height: mon_h,
            active_monitor_left: mon_left,
            active_monitor_top: mon_top,
            monitors: hw.monitors,
            etw_status: status,
            pawnio_status: hw.pawnio_status,
            sensor_sources: hw.sources,
            net_latency_ms: net.latency_ms,
            net_packet_loss_pct: net.packet_loss_pct,
            net_download_mbps: net.download_mbps,
            net_upload_mbps: net.upload_mbps,
            net_target: net.target,
            net_target_is_game: net.target_is_game,
            display_mode,
            graphics_api: gfx_info.api,
            hook_active: hook_foreground_active,
            target_is_wow64: gfx_info.is_wow64,
        }
    }
}

fn resolve_target_monitor(
    target: &str,
    monitors: &[monitor_core::MonitorInfoSnapshot],
    fg: &sensors::ForegroundWindowInfo,
    fallback_w: u32,
    fallback_h: u32,
) -> (i32, i32, u32, u32) {
    if target == "primary" {
        if let Some(m) = monitors.iter().find(|m| m.is_primary).or_else(|| monitors.first()) {
            return (m.left, m.top, m.width, m.height);
        }
    } else if let Ok(idx) = target.parse::<usize>() {
        if let Some(m) = monitors.get(idx) {
            return (m.left, m.top, m.width, m.height);
        }
    } else if fg.monitor_width > 0 && fg.monitor_height > 0 {
        return (fg.monitor_left, fg.monitor_top, fg.monitor_width, fg.monitor_height);
    }

    if let Some(m) = monitors.iter().find(|m| m.is_primary).or_else(|| monitors.first()) {
        (m.left, m.top, m.width, m.height)
    } else {
        (0, 0, fallback_w.max(640), fallback_h.max(480))
    }
}

impl Drop for TelemetryCollector {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::SeqCst);
        let _ = self.etw_capture.take();
        let _ = self.net_monitor.take();
    }
}

pub fn unix_now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
