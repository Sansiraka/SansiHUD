pub mod ipc;
pub mod presets;
pub mod scene;
pub mod telemetry;

pub use ipc::{
    SharedFrameHeader, SharedHookTelemetry, MAX_HUD_HEIGHT, MAX_HUD_WIDTH,
    SHARED_FRAME_MAGIC, SHARED_FRAME_MAP_NAME, SHARED_FRAME_TOTAL_BYTES,
    SHARED_TELEMETRY_MAP_NAME,
};
pub use presets::{builtin_presets, default_app_config, is_builtin_preset, BUILTIN_PRESET_IDS};
pub use scene::{
    anticheat_block_reason, matches_exe_list, normalize_exe_name, AppConfig, AutoHookMode,
    CaptureMode, MetricKind, SceneProfile, ScreenAnchor, WidgetConfig,
};
pub use telemetry::{
    CaptureStatus, DisplayMode, GraphicsApi, MonitorInfoSnapshot, PawnIoStatus, SensorSources,
    TelemetrySnapshot,
};
