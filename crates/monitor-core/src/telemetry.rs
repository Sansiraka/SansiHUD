use crate::scene::{MetricKind, WidgetConfig};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureStatus {
    Active,
    NeedsElevation,
    UsingHookIpc,
    Simulated,
    Disabled,
}

impl Default for CaptureStatus {
    fn default() -> Self {
        Self::Disabled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PawnIoStatus {
    Active,
    NeedsElevation,
    DriverNotInstalled,
    MissingModules,
    UnsupportedCpu,
    LoadError,
    Simulated,
}

impl Default for PawnIoStatus {
    fn default() -> Self {
        Self::DriverNotInstalled
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayMode {
    Desktop,
    Windowed,
    Borderless,
    ExclusiveFullscreen,
}

impl Default for DisplayMode {
    fn default() -> Self {
        Self::Desktop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphicsApi {
    Unknown,
    Dx9,
    Dx11,
    Dx12,
    Vulkan,
    OpenGl,
}

impl Default for GraphicsApi {
    fn default() -> Self {
        Self::Unknown
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MonitorInfoSnapshot {
    pub index: u32,
    pub name: String,
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub is_primary: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SensorSources {
    pub win32: bool,
    pub dxgi: bool,
    pub d3dkmt: bool,
    pub amd_adl: bool,
    pub nvidia_nvml: bool,
    pub hwinfo_shm: bool,
    pub librehw_http: bool,
    pub pawnio: bool,
    #[serde(default)]
    pub net_probe: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TelemetrySnapshot {
    pub timestamp_ms: u64,
    pub active_pid: u32,
    pub active_process: String,
    pub in_game: bool,
    pub fps: f32,
    pub frametime_ms: f32,
    pub fps_1_low: f32,
    pub fps_0_1_low: f32,
    pub frametime_history: Vec<f32>,
    pub gpu_name: String,
    pub gpu_usage_pct: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_hotspot_c: Option<f32>,
    pub gpu_power_w: Option<f32>,
    pub gpu_clock_mhz: Option<u32>,
    pub vram_used_mb: Option<f32>,
    pub vram_budget_mb: Option<f32>,
    pub cpu_usage_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub cpu_clock_mhz: Option<u32>,
    pub ram_used_mb: f32,
    pub ram_total_mb: f32,
    pub monitor_width: u32,
    pub monitor_height: u32,
    #[serde(default)]
    pub active_monitor_left: i32,
    #[serde(default)]
    pub active_monitor_top: i32,
    #[serde(default)]
    pub monitors: Vec<MonitorInfoSnapshot>,
    pub etw_status: CaptureStatus,
    #[serde(default)]
    pub pawnio_status: PawnIoStatus,
    pub sensor_sources: SensorSources,
    #[serde(default)]
    pub net_latency_ms: Option<f32>,
    #[serde(default)]
    pub net_packet_loss_pct: Option<f32>,
    #[serde(default)]
    pub net_download_mbps: Option<f32>,
    #[serde(default)]
    pub net_upload_mbps: Option<f32>,
    #[serde(default)]
    pub net_target: String,
    #[serde(default)]
    pub net_target_is_game: bool,
    #[serde(default)]
    pub display_mode: DisplayMode,
    #[serde(default)]
    pub graphics_api: GraphicsApi,
    #[serde(default)]
    pub hook_active: bool,
    #[serde(default)]
    pub target_is_wow64: bool,
}

impl TelemetrySnapshot {
    pub fn metric_value(&self, kind: MetricKind) -> Option<f32> {
        match kind {
            MetricKind::Fps => (self.fps > 0.0).then_some(self.fps),
            MetricKind::FrametimeMs | MetricKind::FrametimeGraph => {
                (self.frametime_ms > 0.0).then_some(self.frametime_ms)
            }
            MetricKind::OnePercentLow => (self.fps_1_low > 0.0).then_some(self.fps_1_low),
            MetricKind::ZeroOnePercentLow => {
                (self.fps_0_1_low > 0.0).then_some(self.fps_0_1_low)
            }
            MetricKind::GpuUsage => self.gpu_usage_pct,
            MetricKind::GpuTemp => self.gpu_temp_c,
            MetricKind::GpuHotspotTemp => self.gpu_hotspot_c,
            MetricKind::GpuPowerWatts => self.gpu_power_w,
            MetricKind::GpuClockMhz => self.gpu_clock_mhz.map(|v| v as f32),
            MetricKind::VramUsedMb => self.vram_used_mb,
            MetricKind::VramUsedGb => self.vram_used_mb.map(|v| v / 1024.0),
            MetricKind::CpuUsage => Some(self.cpu_usage_pct),
            MetricKind::CpuTemp => self.cpu_temp_c,
            MetricKind::CpuClockMhz => self.cpu_clock_mhz.map(|v| v as f32),
            MetricKind::RamUsedMb => Some(self.ram_used_mb),
            MetricKind::RamUsedGb => Some(self.ram_used_mb / 1024.0),
            MetricKind::NetLatencyMs => self.net_latency_ms,
            MetricKind::NetPacketLoss => self.net_packet_loss_pct,
            MetricKind::NetDownloadMbps => self.net_download_mbps,
            MetricKind::NetUploadMbps => self.net_upload_mbps,
            MetricKind::TargetApp | MetricKind::CustomLabel | MetricKind::Separator => None,
        }
    }

    pub fn metric_ratio(&self, kind: MetricKind) -> Option<f32> {
        match kind {
            MetricKind::GpuUsage => self.gpu_usage_pct.map(|v| (v / 100.0).clamp(0.0, 1.0)),
            MetricKind::CpuUsage => Some((self.cpu_usage_pct / 100.0).clamp(0.0, 1.0)),
            MetricKind::VramUsedMb | MetricKind::VramUsedGb => {
                match (self.vram_used_mb, self.vram_budget_mb) {
                    (Some(u), Some(b)) if b > 0.0 => Some((u / b).clamp(0.0, 1.0)),
                    _ => None,
                }
            }
            MetricKind::RamUsedMb | MetricKind::RamUsedGb if self.ram_total_mb > 0.0 => {
                Some((self.ram_used_mb / self.ram_total_mb).clamp(0.0, 1.0))
            }
            MetricKind::GpuTemp | MetricKind::GpuHotspotTemp | MetricKind::CpuTemp => {
                self.metric_value(kind).map(|v| (v / 105.0).clamp(0.0, 1.0))
            }
            MetricKind::Fps | MetricKind::OnePercentLow | MetricKind::ZeroOnePercentLow => {
                self.metric_value(kind).map(|v| (v / 240.0).clamp(0.0, 1.0))
            }
            MetricKind::NetLatencyMs => self.net_latency_ms.map(|v| (v / 150.0).clamp(0.0, 1.0)),
            MetricKind::NetPacketLoss => {
                self.net_packet_loss_pct.map(|v| (v / 20.0).clamp(0.0, 1.0))
            }
            MetricKind::NetDownloadMbps => {
                self.net_download_mbps.map(|v| (v / 100.0).clamp(0.0, 1.0))
            }
            MetricKind::NetUploadMbps => {
                self.net_upload_mbps.map(|v| (v / 50.0).clamp(0.0, 1.0))
            }
            _ => None,
        }
    }

    pub fn format_widget_text(&self, w: &WidgetConfig) -> String {
        let sep = if w.show_colon { ": " } else { " " };
        match w.metric {
            MetricKind::CustomLabel => w.label.clone(),
            MetricKind::Separator => "|".to_string(),
            MetricKind::TargetApp => {
                let proc_name = if self.active_process.is_empty() {
                    match self.etw_status {
                        CaptureStatus::NeedsElevation => "ETW requiere Admin/PerfLog",
                        _ => "Esperando juego...",
                    }
                } else {
                    self.active_process.as_str()
                };
                if w.show_label && !w.label.trim().is_empty() {
                    format!("{}{}{}", w.label, sep, proc_name)
                } else {
                    proc_name.to_string()
                }
            }
            _ => {
                let val_text = match self.metric_value(w.metric) {
                    Some(v) => {
                        let p = w.precision as usize;
                        let formatted = format!("{v:.p$}");
                        if w.show_unit {
                            let unit = w.metric.default_unit();
                            if unit.is_empty() {
                                formatted
                            } else {
                                format!("{formatted} {unit}")
                            }
                        } else {
                            formatted
                        }
                    }
                    None => match (w.metric, self.etw_status) {
                        (
                            MetricKind::Fps
                            | MetricKind::FrametimeMs
                            | MetricKind::OnePercentLow
                            | MetricKind::ZeroOnePercentLow,
                            CaptureStatus::NeedsElevation,
                        ) => "Admin/PLU".to_string(),
                        _ => "--".to_string(),
                    },
                };

                if w.show_label && !w.label.trim().is_empty() {
                    format!("{}{}{}", w.label, sep, val_text)
                } else {
                    val_text
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_ram_gb_and_inline_colon_option() {
        let mut snap = TelemetrySnapshot::default();
        snap.ram_used_mb = 17612.8;
        snap.cpu_usage_pct = 37.0;

        let ram_w = WidgetConfig {
            metric: MetricKind::RamUsedGb,
            show_label: false,
            show_unit: true,
            precision: 1,
            ..Default::default()
        };
        assert_eq!(snap.format_widget_text(&ram_w), "17.2 GB");

        let cpu_w = WidgetConfig {
            metric: MetricKind::CpuUsage,
            label: "CPU".to_string(),
            show_label: true,
            show_colon: false,
            show_unit: true,
            precision: 0,
            ..Default::default()
        };
        assert_eq!(snap.format_widget_text(&cpu_w), "CPU 37 %");

        snap.net_latency_ms = Some(24.0);
        snap.net_packet_loss_pct = Some(2.0);
        snap.net_download_mbps = Some(15.4);

        let ping_w = WidgetConfig {
            metric: MetricKind::NetLatencyMs,
            label: "PING".to_string(),
            show_label: true,
            show_colon: false,
            show_unit: true,
            precision: 0,
            ..Default::default()
        };
        assert_eq!(snap.format_widget_text(&ping_w), "PING 24 ms");

        let dl_w = WidgetConfig {
            metric: MetricKind::NetDownloadMbps,
            label: "↓".to_string(),
            show_label: true,
            show_colon: false,
            show_unit: true,
            precision: 1,
            ..Default::default()
        };
        assert_eq!(snap.format_widget_text(&dl_w), "↓ 15.4 Mbps");
    }
}
