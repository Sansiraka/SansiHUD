pub const SHARED_FRAME_MAP_NAME: &str = "Local\\SansiHUD_SharedFrame_v1";
pub const SHARED_TELEMETRY_MAP_NAME: &str = "Local\\SansiHUD_HookTelemetry_v1";
pub const SHARED_FRAME_MAGIC: u32 = 0x5348_5544; // "SHUD"
pub const SHARED_TELEMETRY_MAGIC: u32 = 0x5348_544C; // "SHTL"

pub const MAX_HUD_WIDTH: u32 = 1440;
pub const MAX_HUD_HEIGHT: u32 = 600;
pub const MAX_HUD_PIXEL_BYTES: usize = (MAX_HUD_WIDTH as usize) * (MAX_HUD_HEIGHT as usize) * 4;
pub const SHARED_FRAME_TOTAL_BYTES: usize =
    std::mem::size_of::<SharedFrameHeader>() + MAX_HUD_PIXEL_BYTES;

/// Cabecera de memoria compartida para transferir el framebuffer BGRA pre-renderizado
/// desde el daemon hacia el hook DX11 en juegos Fullscreen exclusivo.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SharedFrameHeader {
    pub magic: u32,
    pub version: u32,
    pub seq: u64,
    pub visible: u32,
    pub anchor: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub width: u32,
    pub height: u32,
    pub stride_bytes: u32,
    pub _reserved: u32,
}

impl Default for SharedFrameHeader {
    fn default() -> Self {
        Self {
            magic: SHARED_FRAME_MAGIC,
            version: 1,
            seq: 0,
            visible: 1,
            anchor: 0,
            offset_x: 16,
            offset_y: 16,
            width: 0,
            height: 0,
            stride_bytes: 0,
            _reserved: 0,
        }
    }
}

/// Cabecera de telemetría escrita directamente por el hook `IDXGISwapChain::Present`
/// para medir FPS y frametimes con precisión de QPC incluso sin permisos ETW.
#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct SharedHookTelemetry {
    pub magic: u32,
    pub version: u32,
    pub pid: u32,
    pub swapchain_width: u32,
    pub swapchain_height: u32,
    pub ring_head: u32,
    pub seq: u64,
    pub qpc_freq: u64,
    pub last_present_qpc: u64,
    pub frame_count: u64,
    pub frame_times_us: [u32; 128],
}

impl Default for SharedHookTelemetry {
    fn default() -> Self {
        Self {
            magic: SHARED_TELEMETRY_MAGIC,
            version: 1,
            pid: 0,
            swapchain_width: 0,
            swapchain_height: 0,
            ring_head: 0,
            seq: 0,
            qpc_freq: 0,
            last_present_qpc: 0,
            frame_count: 0,
            frame_times_us: [0; 128],
        }
    }
}
