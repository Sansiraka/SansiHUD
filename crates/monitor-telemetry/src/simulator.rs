use crate::frame_stats::FrameStatsAccumulator;
use monitor_core::{
    CaptureStatus, DisplayMode, GraphicsApi, MonitorInfoSnapshot, PawnIoStatus, SensorSources,
    TelemetrySnapshot,
};

pub struct SimulatedTelemetry {
    tick: u64,
    frames: FrameStatsAccumulator,
}

impl SimulatedTelemetry {
    pub fn new() -> Self {
        Self {
            tick: 0,
            frames: FrameStatsAccumulator::new(),
        }
    }

    pub fn sample(&mut self, now_ms: u64) -> TelemetrySnapshot {
        self.tick += 1;
        let phase = (self.tick as f32) * 0.28;
        let base_fps = 138.0 + phase.sin() * 14.0;
        for i in 0..8 {
            let jitter = if (self.tick + i) % 37 == 0 {
                11_800
            } else {
                ((1_000_000.0 / base_fps) + ((i as f32) * 180.0 * phase.cos())) as u32
            };
            self.frames.push_frame(now_ms, jitter.max(2000));
        }
        let fm = self.frames.snapshot(now_ms);

        TelemetrySnapshot {
            timestamp_ms: now_ms,
            active_pid: 4242,
            active_process: "CyberGame_Demo.exe".to_string(),
            in_game: true,
            fps: fm.fps,
            frametime_ms: fm.frametime_ms,
            fps_1_low: fm.fps_1_low,
            fps_0_1_low: fm.fps_0_1_low,
            frametime_history: fm.history,
            gpu_name: "AMD Radeon RX 6600 XT (Simulado)".to_string(),
            gpu_usage_pct: Some(86.0 + phase.sin() * 9.0),
            gpu_temp_c: Some(64.0 + phase.cos() * 3.0),
            gpu_hotspot_c: Some(76.0 + phase.cos() * 4.0),
            gpu_power_w: Some(138.0 + phase.sin() * 12.0),
            gpu_clock_mhz: Some((2480.0 + phase.sin() * 60.0) as u32),
            vram_used_mb: Some(5420.0 + phase.sin() * 95.0),
            vram_budget_mb: Some(8192.0),
            cpu_usage_pct: 42.0 + phase.cos() * 8.0,
            cpu_temp_c: Some(61.0 + phase.sin() * 2.5),
            cpu_clock_mhz: Some(4450),
            ram_used_mb: 11840.0 + phase.sin() * 64.0,
            ram_total_mb: 32768.0,
            monitor_width: 1920,
            monitor_height: 1080,
            active_monitor_left: 0,
            active_monitor_top: 0,
            monitors: vec![MonitorInfoSnapshot {
                index: 0,
                name: "Monitor 1 (Principal · Simulado)".to_string(),
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
            }],
            etw_status: CaptureStatus::Simulated,
            pawnio_status: PawnIoStatus::Simulated,
            sensor_sources: SensorSources {
                win32: true,
                dxgi: true,
                amd_adl: true,
                net_probe: true,
                ..Default::default()
            },
            net_latency_ms: Some((22.0 + phase.sin() * 4.0).max(5.0)),
            net_packet_loss_pct: Some(if self.tick % 29 == 0 { 5.0 } else { 0.0 }),
            net_download_mbps: Some((14.2 + phase.cos() * 3.5).max(0.2)),
            net_upload_mbps: Some((2.4 + phase.sin() * 0.8).max(0.1)),
            net_target: "162.249.72.1".to_string(),
            net_target_is_game: true,
            display_mode: DisplayMode::Borderless,
            graphics_api: GraphicsApi::Dx11,
            hook_active: false,
            target_is_wow64: false,
        }
    }
}

impl Default for SimulatedTelemetry {
    fn default() -> Self {
        Self::new()
    }
}
