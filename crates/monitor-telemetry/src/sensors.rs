use crate::pawnio::PawnIoCpuReader;
use monitor_core::{GraphicsApi, MonitorInfoSnapshot, PawnIoStatus, SensorSources};
use std::ffi::{c_void, CString};
use std::path::Path;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::core::{PCWSTR, PCSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, BOOL, FILETIME, HMODULE, LPARAM, LUID, RECT};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIAdapter3, IDXGIFactory4, DXGI_ADAPTER_FLAG_SOFTWARE,
    DXGI_MEMORY_SEGMENT_GROUP_LOCAL, DXGI_QUERY_VIDEO_MEMORY_INFO,
};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromWindow, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTONEAREST,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualQuery, FILE_MAP_READ,
    MEMORY_BASIC_INFORMATION,
};
use windows::Win32::System::Performance::{
    PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
    PdhGetFormattedCounterValue, PdhOpenQueryW, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W,
    PDH_FMT_DOUBLE, PDH_FMT_LARGE,
};
use windows::Win32::System::Power::{CallNtPowerInformation, ProcessorInformation};
use windows::Win32::System::SystemInformation::{
    GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Module32FirstW, Module32NextW, MODULEENTRY32W, TH32CS_SNAPMODULE,
    TH32CS_SNAPMODULE32,
};
use windows::Win32::System::Threading::{
    GetSystemTimes, IsWow64Process, OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_FORMAT,
    PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN};
use windows::Win32::UI::WindowsAndMessaging::{
    GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetSystemMetrics, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, SM_CXSCREEN, SM_CYSCREEN,
};

#[derive(Debug, Clone, Default)]
pub struct HardwareSnapshot {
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
    pub monitors: Vec<MonitorInfoSnapshot>,
    pub pawnio_status: PawnIoStatus,
    pub sources: SensorSources,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ProcessorPowerInfo {
    number: u32,
    max_mhz: u32,
    current_mhz: u32,
    mhz_limit: u32,
    max_idle_state: u32,
    current_idle_state: u32,
}

const VENDOR_ID_AMD: u32 = 0x1002;
const VENDOR_ID_NVIDIA: u32 = 0x10DE;
const PDH_MORE_DATA: u32 = 0x8000_07D2;
const PDH_CSTATUS_VALID_DATA: u32 = 0x0;
const PDH_CSTATUS_NEW_DATA: u32 = 0x1;

pub struct HardwareSensors {
    prev_idle: u64,
    prev_kernel: u64,
    prev_user: u64,
    cpu_count: usize,
    dxgi_adapter: Option<IDXGIAdapter3>,
    adapter_vendor_id: Option<u32>,
    gpu_name: String,
    pdh_gpu: Option<PdhGpuCounters>,
    amd_adl: Option<AmdAdlReader>,
    nvidia_nvml: Option<NvidiaNvmlReader>,
    pawnio_cpu: Option<PawnIoCpuReader>,
    pawnio_status: PawnIoStatus,
    lhm_http: LibreHardwareHttpReader,
}

impl HardwareSensors {
    pub fn new() -> Self {
        let mut sys_info = SYSTEM_INFO::default();
        unsafe { GetSystemInfo(&mut sys_info) };
        let cpu_count = (sys_info.dwNumberOfProcessors as usize).max(1);

        let (prev_idle, prev_kernel, prev_user) = read_system_times();
        let (dxgi_adapter, gpu_name, adapter_luid, adapter_vendor_id) = init_primary_dxgi_adapter();
        let pdh_gpu = PdhGpuCounters::new(adapter_luid);
        // En portátiles híbridos AMD iGPU + NVIDIA dGPU ambos drivers pueden estar presentes.
        let amd_adl = AmdAdlReader::try_new();
        let nvidia_nvml = NvidiaNvmlReader::try_new();
        let (pawnio_cpu, pawnio_status) = PawnIoCpuReader::try_probe();

        Self {
            prev_idle,
            prev_kernel,
            prev_user,
            cpu_count,
            dxgi_adapter,
            adapter_vendor_id,
            gpu_name,
            pdh_gpu,
            amd_adl,
            nvidia_nvml,
            pawnio_cpu,
            pawnio_status,
            lhm_http: LibreHardwareHttpReader::new(),
        }
    }

    pub fn sample(&mut self) -> HardwareSnapshot {
        let mut out = HardwareSnapshot {
            gpu_name: self.gpu_name.clone(),
            ..Default::default()
        };
        out.sources.win32 = true;

        // 1. CPU %
        let (idle, kernel, user) = read_system_times();
        let d_idle = idle.saturating_sub(self.prev_idle);
        let d_kernel = kernel.saturating_sub(self.prev_kernel);
        let d_user = user.saturating_sub(self.prev_user);
        self.prev_idle = idle;
        self.prev_kernel = kernel;
        self.prev_user = user;
        let total = d_kernel + d_user;
        if total > 0 {
            let busy = total.saturating_sub(d_idle);
            out.cpu_usage_pct = ((busy as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32;
        }

        // 2. CPU MHz via NtPowerInformation
        out.cpu_clock_mhz = read_cpu_clock_mhz(self.cpu_count);

        // 3. RAM
        let mut mem = MEMORYSTATUSEX {
            dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        if unsafe { GlobalMemoryStatusEx(&mut mem) }.is_ok() {
            let total_mb = mem.ullTotalPhys as f64 / (1024.0 * 1024.0);
            let avail_mb = mem.ullAvailPhys as f64 / (1024.0 * 1024.0);
            out.ram_total_mb = total_mb as f32;
            out.ram_used_mb = (total_mb - avail_mb).max(0.0) as f32;
        }

        // 4. DXGI VRAM Budget + PDH VRAM global del adaptador (WDDM)
        if let Some(adapter) = &self.dxgi_adapter {
            let mut vinfo = DXGI_QUERY_VIDEO_MEMORY_INFO::default();
            if unsafe { adapter.QueryVideoMemoryInfo(0, DXGI_MEMORY_SEGMENT_GROUP_LOCAL, &mut vinfo) }.is_ok() {
                out.vram_budget_mb = Some((vinfo.Budget as f64 / (1024.0 * 1024.0)) as f32);
                out.sources.dxgi = true;
            }
        }

        // 5 y 6. Priorizar el proveedor que coincide con la GPU primaria (evita mezclar iGPU AMD con dGPU NVIDIA).
        let prefer_nvidia = self.adapter_vendor_id == Some(VENDOR_ID_NVIDIA);
        let sample_adl = |out: &mut HardwareSnapshot, adl: &Option<AmdAdlReader>| {
            if let Some(reader) = adl {
                if let Some(metrics) = reader.sample() {
                    out.sources.amd_adl = true;
                    out.gpu_usage_pct = out.gpu_usage_pct.or(metrics.usage_pct);
                    out.gpu_temp_c = out.gpu_temp_c.or(metrics.temp_c);
                    out.gpu_hotspot_c = out.gpu_hotspot_c.or(metrics.hotspot_c);
                    out.gpu_power_w = out.gpu_power_w.or(metrics.power_w);
                    out.gpu_clock_mhz = out.gpu_clock_mhz.or(metrics.clock_mhz);
                }
            }
        };
        let sample_nvml = |out: &mut HardwareSnapshot, nvml: &Option<NvidiaNvmlReader>| {
            if let Some(reader) = nvml {
                if let Some(metrics) = reader.sample() {
                    out.sources.nvidia_nvml = true;
                    out.gpu_usage_pct = out.gpu_usage_pct.or(metrics.usage_pct);
                    out.gpu_temp_c = out.gpu_temp_c.or(metrics.temp_c);
                    out.gpu_power_w = out.gpu_power_w.or(metrics.power_w);
                    out.gpu_clock_mhz = out.gpu_clock_mhz.or(metrics.clock_mhz);
                }
            }
        };
        if prefer_nvidia {
            sample_nvml(&mut out, &self.nvidia_nvml);
            if self.adapter_vendor_id != Some(VENDOR_ID_NVIDIA) || out.gpu_usage_pct.is_none() && out.gpu_temp_c.is_none() {
                sample_adl(&mut out, &self.amd_adl);
            }
        } else {
            sample_adl(&mut out, &self.amd_adl);
            if self.adapter_vendor_id != Some(VENDOR_ID_AMD) || out.gpu_usage_pct.is_none() && out.gpu_temp_c.is_none() {
                sample_nvml(&mut out, &self.nvidia_nvml);
            }
        }

        // 7. PDH GPU Engine + VRAM global del adaptador (Windows 10/11 WDDM sin WMI)
        if let Some(pdh) = &mut self.pdh_gpu {
            let (pdh_usage, pdh_vram_mb) = pdh.sample();
            if pdh_vram_mb.is_some() {
                out.vram_used_mb = pdh_vram_mb;
                out.sources.d3dkmt = true;
            }
            if out.gpu_usage_pct.is_none() {
                if let Some(pct) = pdh_usage {
                    out.gpu_usage_pct = Some(pct);
                    out.sources.d3dkmt = true;
                }
            }
        }

        // 8. PawnIO nativo (directo) -> HWiNFO Shared Memory -> LibreHardwareMonitor HTTP
        out.pawnio_status = self.pawnio_status;
        if let Some(cpu_temp) = self.pawnio_cpu.as_ref().and_then(|p| p.sample_cpu_temp()) {
            out.cpu_temp_c = Some(cpu_temp);
            out.sources.pawnio = true;
            out.pawnio_status = PawnIoStatus::Active;
        } else if let Some(cpu_temp) = try_read_hwinfo_cpu_temp() {
            out.cpu_temp_c = Some(cpu_temp);
            out.sources.hwinfo_shm = true;
        } else if let Some(cpu_temp) = self.lhm_http.sample() {
            out.cpu_temp_c = Some(cpu_temp);
            out.sources.librehw_http = true;
        }

        let monitors = enumerate_monitors();
        if let Some(primary) = monitors.iter().find(|m| m.is_primary).or_else(|| monitors.first()) {
            out.monitor_width = primary.width;
            out.monitor_height = primary.height;
        } else {
            unsafe {
                out.monitor_width = GetSystemMetrics(SM_CXSCREEN).max(640) as u32;
                out.monitor_height = GetSystemMetrics(SM_CYSCREEN).max(480) as u32;
            }
        }
        out.monitors = monitors;

        out
    }
}

impl Default for HardwareSensors {
    fn default() -> Self {
        Self::new()
    }
}

const NON_GAME_PROCESSES: &[&str] = &[
    "explorer.exe",
    "dwm.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "applicationframehost.exe",
    "lockapp.exe",
    "systemsettings.exe",
    "taskmgr.exe",
    "chrome.exe",
    "msedge.exe",
    "firefox.exe",
    "brave.exe",
    "opera.exe",
    "vivaldi.exe",
    "discord.exe",
    "slack.exe",
    "teams.exe",
    "ms-teams.exe",
    "steam.exe",
    "steamwebhelper.exe",
    "epicgameslauncher.exe",
    "epicwebhelper.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "battle.net.exe",
    "ubisoftconnect.exe",
    "upc.exe",
    "eadesktop.exe",
    "galaxyclient.exe",
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "windowsterminal.exe",
    "wt.exe",
    "warp.exe",
    "alacritty.exe",
    "wezterm-gui.exe",
    "kitty.exe",
    "tabby.exe",
    "hyper.exe",
    "conhost.exe",
    "code.exe",
    "antigravity.exe",
    "devenv.exe",
    "notepad.exe",
    "notepad++.exe",
    "librehardwaremonitor.exe",
    "hwinfo64.exe",
    "hwinfo32.exe",
    "sansihud.exe",
    "pulsehud.exe",
    "snippingtool.exe",
    "obs64.exe",
    "vlc.exe",
    "mpv.exe",
    "mpc-hc64.exe",
    "mpc-be64.exe",
    "wmplayer.exe",
    "video.ui.exe",
    "photosapp.exe",
    "spotify.exe",
    "launcher.exe",
    "crashreporter.exe",
];

#[derive(Debug, Clone, Default)]
pub struct ForegroundWindowInfo {
    pub pid: u32,
    pub name: String,
    pub is_fullscreen_monitor: bool,
    pub is_exclusive_fullscreen: bool,
    pub monitor_left: i32,
    pub monitor_top: i32,
    pub monitor_width: u32,
    pub monitor_height: u32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProcessGraphicsInfo {
    pub api: GraphicsApi,
    pub is_wow64: bool,
}

pub fn classify_graphics_api(modules: &[&str]) -> GraphicsApi {
    let mut has_d3d12_core = false;
    let mut has_vulkan = false;
    let mut has_d3d12 = false;
    let mut has_d3d11 = false;
    let mut has_d3d9 = false;
    let mut has_opengl = false;

    for raw in modules {
        let lower = raw.to_ascii_lowercase();
        match lower.as_str() {
            "d3d12core.dll" => has_d3d12_core = true,
            "vulkan-1.dll" => has_vulkan = true,
            "d3d12.dll" => has_d3d12 = true,
            "d3d11.dll" => has_d3d11 = true,
            "d3d9.dll" => has_d3d9 = true,
            "opengl32.dll" => has_opengl = true,
            _ => {}
        }
    }

    if has_d3d12_core {
        GraphicsApi::Dx12
    } else if has_vulkan {
        GraphicsApi::Vulkan
    } else if has_d3d12 {
        GraphicsApi::Dx12
    } else if has_d3d11 {
        GraphicsApi::Dx11
    } else if has_d3d9 {
        GraphicsApi::Dx9
    } else if has_opengl {
        GraphicsApi::OpenGl
    } else {
        GraphicsApi::Unknown
    }
}

/// Inspecciona la arquitectura (WoW64 32-bit vs x64) y la API gráfica cargada por un proceso.
/// Se omite automáticamente en procesos protegidos por Anti-Cheat conocidos.
pub fn inspect_process_graphics(pid: u32, exe_name: &str) -> ProcessGraphicsInfo {
    if pid <= 4 || monitor_core::anticheat_block_reason(exe_name).is_some() {
        return ProcessGraphicsInfo::default();
    }

    let mut info = ProcessGraphicsInfo::default();
    if let Ok(proc_handle) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        let mut is_wow64 = BOOL(0);
        if unsafe { IsWow64Process(proc_handle, &mut is_wow64) }.is_ok() {
            info.is_wow64 = is_wow64.as_bool();
        }
        unsafe {
            let _ = CloseHandle(proc_handle);
        }
    }

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) };
    let Ok(snap) = snap else {
        return info;
    };
    if snap == windows::Win32::Foundation::INVALID_HANDLE_VALUE {
        return info;
    }

    let mut entry = MODULEENTRY32W {
        dwSize: std::mem::size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    let mut mod_names: Vec<String> = Vec::new();
    if unsafe { Module32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let end = entry
                .szModule
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szModule.len());
            let name = String::from_utf16_lossy(&entry.szModule[..end]).to_ascii_lowercase();
            if matches!(
                name.as_str(),
                "d3d12core.dll"
                    | "vulkan-1.dll"
                    | "d3d12.dll"
                    | "d3d11.dll"
                    | "d3d9.dll"
                    | "opengl32.dll"
            ) {
                mod_names.push(name);
            }
            if unsafe { Module32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    unsafe {
        let _ = CloseHandle(snap);
    }

    let refs: Vec<&str> = mod_names.iter().map(String::as_str).collect();
    info.api = classify_graphics_api(&refs);
    info
}

unsafe extern "system" fn enum_monitor_cb(
    hmon: HMONITOR,
    _hdc: HDC,
    _lprc: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let list = &mut *(lparam.0 as *mut Vec<MonitorInfoSnapshot>);
    let mut mi = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if GetMonitorInfoW(hmon, &mut mi).as_bool() {
        let idx = list.len() as u32;
        let is_primary = (mi.dwFlags & 1) != 0;
        let width = (mi.rcMonitor.right - mi.rcMonitor.left).max(640) as u32;
        let height = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(480) as u32;
        let name = if is_primary {
            format!("Monitor {} (Principal · {}×{})", idx + 1, width, height)
        } else {
            format!("Monitor {} ({}×{})", idx + 1, width, height)
        };
        list.push(MonitorInfoSnapshot {
            index: idx,
            name,
            left: mi.rcMonitor.left,
            top: mi.rcMonitor.top,
            width,
            height,
            is_primary,
        });
    }
    BOOL(1)
}

pub fn enumerate_monitors() -> Vec<MonitorInfoSnapshot> {
    let mut list: Vec<MonitorInfoSnapshot> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_cb),
            LPARAM(&mut list as *mut Vec<MonitorInfoSnapshot> as isize),
        );
    }
    if list.is_empty() {
        let (w, h) = unsafe {
            (
                GetSystemMetrics(SM_CXSCREEN).max(640) as u32,
                GetSystemMetrics(SM_CYSCREEN).max(480) as u32,
            )
        };
        list.push(MonitorInfoSnapshot {
            index: 0,
            name: format!("Monitor 1 (Principal · {w}×{h})"),
            left: 0,
            top: 0,
            width: w,
            height: h,
            is_primary: true,
        });
    }
    list
}

pub fn is_non_game_process(name: &str) -> bool {
    if name.trim().is_empty() {
        return true;
    }
    let lower = name.trim().to_ascii_lowercase();
    NON_GAME_PROCESSES.contains(&lower.as_str())
}

/// Detecta el PID, ejecutable, si cubre todo el monitor y en qué monitor está enfocada la ventana.
pub fn detect_foreground_app() -> ForegroundWindowInfo {
    let hwnd = unsafe { GetForegroundWindow() };
    let shell_hwnd = unsafe { GetShellWindow() };
    let desktop_hwnd = unsafe { GetDesktopWindow() };
    if hwnd.0.is_null() || hwnd == shell_hwnd || hwnd == desktop_hwnd || unsafe { IsIconic(hwnd).as_bool() } {
        return ForegroundWindowInfo::default();
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 || pid == std::process::id() {
        return ForegroundWindowInfo::default();
    }
    let name = process_name_by_pid(pid).unwrap_or_default();
    let lower = name.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "dwm.exe" | "shellexperiencehost.exe" | "searchhost.exe" | "startmenuexperiencehost.exe"
    ) {
        return ForegroundWindowInfo::default();
    }

    let mut info = ForegroundWindowInfo {
        pid,
        name,
        ..Default::default()
    };

    unsafe {
        let mut win_rect = RECT::default();
        let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(hmon, &mut mi).as_bool() {
            info.monitor_left = mi.rcMonitor.left;
            info.monitor_top = mi.rcMonitor.top;
            info.monitor_width = (mi.rcMonitor.right - mi.rcMonitor.left).max(640) as u32;
            info.monitor_height = (mi.rcMonitor.bottom - mi.rcMonitor.top).max(480) as u32;

            if GetWindowRect(hwnd, &mut win_rect).is_ok() {
                info.is_fullscreen_monitor = win_rect.left <= mi.rcMonitor.left + 2
                    && win_rect.top <= mi.rcMonitor.top + 2
                    && win_rect.right >= mi.rcMonitor.right - 2
                    && win_rect.bottom >= mi.rcMonitor.bottom - 2;
            }
        }
        let quns_fse =
            SHQueryUserNotificationState().ok() == Some(QUNS_RUNNING_D3D_FULL_SCREEN);
        info.is_exclusive_fullscreen = quns_fse && info.is_fullscreen_monitor;
    }

    info
}

pub fn process_name_by_pid(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    if let Ok(handle) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
        let mut buf = [0u16; 260];
        let mut len = buf.len() as u32;
        let ok = unsafe {
            QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_FORMAT(0),
                windows::core::PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
        };
        unsafe {
            let _ = CloseHandle(handle);
        }
        if ok.is_ok() && len > 0 {
            let full = String::from_utf16_lossy(&buf[..len as usize]);
            if let Some(name) = Path::new(&full).file_name() {
                return Some(name.to_string_lossy().into_owned());
            }
        }
    }

    // Fallback sin abrir handle al proceso (útil frente a anti-cheat como Vanguard/HoYoKProtect).
    process_name_from_snapshot(pid)
}

fn process_name_from_snapshot(target_pid: u32) -> Option<String> {
    use windows::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    if snap == INVALID_HANDLE_VALUE {
        return None;
    }

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut found = None;
    if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            if entry.th32ProcessID == target_pid {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                if !name.is_empty() {
                    found = Some(name);
                }
                break;
            }
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    found
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64)
}

fn read_system_times() -> (u64, u64, u64) {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user));
    }
    (
        filetime_to_u64(idle),
        filetime_to_u64(kernel),
        filetime_to_u64(user),
    )
}

fn read_cpu_clock_mhz(cpu_count: usize) -> Option<u32> {
    let mut infos = vec![ProcessorPowerInfo::default(); cpu_count];
    let byte_len = (infos.len() * std::mem::size_of::<ProcessorPowerInfo>()) as u32;
    let status = unsafe {
        CallNtPowerInformation(
            ProcessorInformation,
            None,
            0,
            Some(infos.as_mut_ptr() as *mut c_void),
            byte_len,
        )
    };
    if status.0 != 0 {
        return None;
    }
    let mut sum = 0u64;
    let mut cnt = 0u64;
    for info in infos {
        if info.current_mhz > 0 {
            sum += info.current_mhz as u64;
            cnt += 1;
        }
    }
    (cnt > 0).then(|| (sum / cnt) as u32)
}

fn init_primary_dxgi_adapter() -> (Option<IDXGIAdapter3>, String, Option<LUID>, Option<u32>) {
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory4>() }) else {
        return (None, "GPU Desconocida".to_string(), None, None);
    };

    let mut idx = 0u32;
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(idx) } {
        idx += 1;
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            continue;
        }
        let end = desc
            .Description
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(desc.Description.len());
        let name = String::from_utf16_lossy(&desc.Description[..end]);
        let luid = Some(desc.AdapterLuid);
        let vendor_id = Some(desc.VendorId);
        if let Ok(a3) = windows::core::Interface::cast::<IDXGIAdapter3>(&adapter) {
            return (Some(a3), name, luid, vendor_id);
        }
        return (None, name, luid, vendor_id);
    }

    (None, "GPU Desconocida".to_string(), None, None)
}

// ---------- PDH GPU Engine & Adapter Memory Counters (sin WMI) ----------

struct PdhGpuCounters {
    query: isize,
    engine_counter: isize,
    vram_counter: isize,
    vram_is_wildcard: bool,
    warmed_up: bool,
}

impl PdhGpuCounters {
    fn new(luid: Option<LUID>) -> Option<Self> {
        let mut query: isize = 0;
        let mut engine_counter: isize = 0;
        let mut vram_counter: isize = 0;

        let engine_path_str = match luid {
            Some(l) => format!(
                "\\GPU Engine(*luid_0x{:08X}_0x{:08X}*engtype_3D)\\Utilization Percentage",
                l.HighPart as u32, l.LowPart
            ),
            None => "\\GPU Engine(*engtype_3D)\\Utilization Percentage".to_string(),
        };
        let engine_path: Vec<u16> = engine_path_str
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        let (vram_path_str, vram_is_wildcard) = match luid {
            Some(l) => (
                format!(
                    "\\GPU Adapter Memory(luid_0x{:08X}_0x{:08X}_phys_0)\\Dedicated Usage",
                    l.HighPart as u32, l.LowPart
                ),
                false,
            ),
            None => (
                "\\GPU Adapter Memory(*)\\Dedicated Usage".to_string(),
                true,
            ),
        };
        let vram_path: Vec<u16> = vram_path_str
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let _ = PdhAddEnglishCounterW(
                query,
                PCWSTR(engine_path.as_ptr()),
                0,
                &mut engine_counter,
            );
            let _ = PdhAddEnglishCounterW(
                query,
                PCWSTR(vram_path.as_ptr()),
                0,
                &mut vram_counter,
            );
            let _ = PdhCollectQueryData(query);
        }

        Some(Self {
            query,
            engine_counter,
            vram_counter,
            vram_is_wildcard,
            warmed_up: false,
        })
    }

    fn sample(&mut self) -> (Option<f32>, Option<f32>) {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return (None, None);
            }
            let mut vram_mb = None;
            if self.vram_counter != 0 {
                if self.vram_is_wildcard {
                    if let Some(bytes) = sum_pdh_counter_array_large(self.vram_counter) {
                        vram_mb = Some((bytes / (1024.0 * 1024.0)) as f32);
                    }
                } else {
                    let mut vval = PDH_FMT_COUNTERVALUE::default();
                    if PdhGetFormattedCounterValue(self.vram_counter, PDH_FMT_LARGE, None, &mut vval) == 0 {
                        let bytes = vval.Anonymous.largeValue.max(0) as f64;
                        vram_mb = Some((bytes / (1024.0 * 1024.0)) as f32);
                    }
                }
            }

            if !self.warmed_up {
                self.warmed_up = true;
                return (None, vram_mb);
            }

            let mut usage_pct = None;
            if self.engine_counter != 0 {
                // Los contadores con comodín (*) deben leerse como array para sumar todas las instancias 3D del LUID.
                if let Some(sum) = sum_pdh_counter_array_double(self.engine_counter) {
                    usage_pct = Some(sum.clamp(0.0, 100.0) as f32);
                }
            }
            (usage_pct, vram_mb)
        }
    }
}

unsafe fn sum_pdh_counter_array_double(counter: isize) -> Option<f64> {
    let mut buf_size = 0u32;
    let mut item_count = 0u32;
    let first = PdhGetFormattedCounterArrayW(
        counter,
        PDH_FMT_DOUBLE,
        &mut buf_size,
        &mut item_count,
        None,
    );
    if first != PDH_MORE_DATA || buf_size == 0 || buf_size > 4 * 1024 * 1024 {
        return None;
    }
    let words = (buf_size as usize).div_ceil(std::mem::size_of::<u64>());
    let mut raw = vec![0u64; words];
    let items_ptr = raw.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if PdhGetFormattedCounterArrayW(
        counter,
        PDH_FMT_DOUBLE,
        &mut buf_size,
        &mut item_count,
        Some(items_ptr),
    ) != 0
    {
        return None;
    }
    let items = std::slice::from_raw_parts(items_ptr, item_count as usize);
    let mut sum = 0.0f64;
    let mut any_valid = false;
    for item in items {
        if item.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA
            || item.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA
        {
            let v = item.FmtValue.Anonymous.doubleValue;
            if v.is_finite() && v >= 0.0 {
                sum += v;
                any_valid = true;
            }
        }
    }
    any_valid.then_some(sum)
}

unsafe fn sum_pdh_counter_array_large(counter: isize) -> Option<f64> {
    let mut buf_size = 0u32;
    let mut item_count = 0u32;
    let first = PdhGetFormattedCounterArrayW(
        counter,
        PDH_FMT_LARGE,
        &mut buf_size,
        &mut item_count,
        None,
    );
    if first != PDH_MORE_DATA || buf_size == 0 || buf_size > 4 * 1024 * 1024 {
        return None;
    }
    let words = (buf_size as usize).div_ceil(std::mem::size_of::<u64>());
    let mut raw = vec![0u64; words];
    let items_ptr = raw.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
    if PdhGetFormattedCounterArrayW(
        counter,
        PDH_FMT_LARGE,
        &mut buf_size,
        &mut item_count,
        Some(items_ptr),
    ) != 0
    {
        return None;
    }
    let items = std::slice::from_raw_parts(items_ptr, item_count as usize);
    let mut sum = 0.0f64;
    let mut any_valid = false;
    for item in items {
        if item.FmtValue.CStatus == PDH_CSTATUS_VALID_DATA
            || item.FmtValue.CStatus == PDH_CSTATUS_NEW_DATA
        {
            let v = item.FmtValue.Anonymous.largeValue;
            if v >= 0 {
                sum += v as f64;
                any_valid = true;
            }
        }
    }
    any_valid.then_some(sum)
}

impl Drop for PdhGpuCounters {
    fn drop(&mut self) {
        unsafe {
            let _ = PdhCloseQuery(self.query);
        }
    }
}

// ---------- GPU Vendor Metric Struct ----------

#[derive(Default)]
struct VendorGpuMetrics {
    usage_pct: Option<f32>,
    temp_c: Option<f32>,
    hotspot_c: Option<f32>,
    power_w: Option<f32>,
    clock_mhz: Option<u32>,
}

// ---------- AMD ADL2 Dynamic Loader (atiadlxx.dll) ----------

type AdlMainMalloc = unsafe extern "C" fn(i32) -> *mut c_void;
type Adl2MainControlCreate = unsafe extern "C" fn(AdlMainMalloc, i32, *mut *mut c_void) -> i32;
type Adl2MainControlDestroy = unsafe extern "C" fn(*mut c_void) -> i32;
type Adl2AdapterNumberGet = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
type Adl2AdapterInfoGet = unsafe extern "C" fn(*mut c_void, *mut AdlAdapterInfo, i32) -> i32;
type Adl2NewQueryPmLogDataGet =
    unsafe extern "C" fn(*mut c_void, i32, *mut AdlPmLogDataOutput) -> i32;
type Adl2OverdriveNTempGet = unsafe extern "C" fn(*mut c_void, i32, i32, *mut i32) -> i32;

const ADL_MAX_PATH: usize = 256;
const ADL_PMLOG_MAX_SENSORS: usize = 256;
// Códigos verificados de ADL_PMLOG_SENSORS (adl_defines.h)
const ADL_PMLOG_CLK_GFXCLK: usize = 1;
const ADL_PMLOG_TEMPERATURE_EDGE: usize = 8;
const ADL_PMLOG_INFO_ACTIVITY_GFX: usize = 19;
const ADL_PMLOG_ASIC_POWER: usize = 23;
const ADL_PMLOG_TEMPERATURE_HOTSPOT: usize = 27;

#[repr(C)]
#[derive(Clone, Copy)]
struct AdlAdapterInfo {
    size: i32,
    adapter_index: i32,
    udid: [u8; ADL_MAX_PATH],
    bus_number: i32,
    device_number: i32,
    function_number: i32,
    vendor_id: i32,
    adapter_name: [u8; ADL_MAX_PATH],
    display_name: [u8; ADL_MAX_PATH],
    present: i32,
    exist: i32,
    driver_path: [u8; ADL_MAX_PATH],
    driver_path_ext: [u8; ADL_MAX_PATH],
    pnp_string: [u8; ADL_MAX_PATH],
    os_display_index: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdlSingleSensorData {
    supported: i32,
    value: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AdlPmLogDataOutput {
    size: i32,
    sensors: [AdlSingleSensorData; ADL_PMLOG_MAX_SENSORS],
}

impl Default for AdlPmLogDataOutput {
    fn default() -> Self {
        Self {
            size: std::mem::size_of::<Self>() as i32,
            sensors: [AdlSingleSensorData::default(); ADL_PMLOG_MAX_SENSORS],
        }
    }
}

unsafe extern "C" fn adl_malloc(size: i32) -> *mut c_void {
    if size <= 0 {
        return null_mut();
    }
    let layout = std::alloc::Layout::from_size_align(size as usize, 8).unwrap();
    std::alloc::alloc_zeroed(layout) as *mut c_void
}

struct AmdAdlReader {
    dll: HMODULE,
    ctx: *mut c_void,
    adapter_index: i32,
    destroy_fn: Adl2MainControlDestroy,
    pmlog_fn: Option<Adl2NewQueryPmLogDataGet>,
    odn_temp_fn: Option<Adl2OverdriveNTempGet>,
}

unsafe impl Send for AmdAdlReader {}

impl AmdAdlReader {
    fn try_new() -> Option<Self> {
        let name: Vec<u16> = "atiadlxx.dll\0".encode_utf16().collect();
        let dll = unsafe { LoadLibraryW(PCWSTR(name.as_ptr())) }.ok()?;

        unsafe {
            let create_fn: Adl2MainControlCreate = load_proc(dll, "ADL2_Main_Control_Create")?;
            let destroy_fn: Adl2MainControlDestroy = load_proc(dll, "ADL2_Main_Control_Destroy")?;
            let num_fn: Adl2AdapterNumberGet =
                load_proc(dll, "ADL2_Adapter_NumberOfAdapters_Get")?;
            let info_fn: Adl2AdapterInfoGet = load_proc(dll, "ADL2_Adapter_AdapterInfo_Get")?;
            let pmlog_fn: Option<Adl2NewQueryPmLogDataGet> =
                load_proc(dll, "ADL2_New_QueryPMLogData_Get");
            let odn_temp_fn: Option<Adl2OverdriveNTempGet> =
                load_proc(dll, "ADL2_OverdriveN_Temperature_Get");

            let mut ctx: *mut c_void = null_mut();
            if create_fn(adl_malloc, 1, &mut ctx) != 0 || ctx.is_null() {
                let _ = FreeLibrary(dll);
                return None;
            }

            let mut count = 0i32;
            if num_fn(ctx, &mut count) != 0 || count <= 0 {
                let _ = destroy_fn(ctx);
                let _ = FreeLibrary(dll);
                return None;
            }

            let mut infos: Vec<AdlAdapterInfo> =
                vec![std::mem::zeroed::<AdlAdapterInfo>(); count as usize];
            let bytes = (infos.len() * std::mem::size_of::<AdlAdapterInfo>()) as i32;
            let adapter_index = if info_fn(ctx, infos.as_mut_ptr(), bytes) == 0 {
                infos
                    .iter()
                    .find(|a| a.present != 0 && a.vendor_id == 1002)
                    .or_else(|| infos.iter().find(|a| a.present != 0))
                    .map(|a| a.adapter_index)
                    .unwrap_or(0)
            } else {
                0
            };

            Some(Self {
                dll,
                ctx,
                adapter_index,
                destroy_fn,
                pmlog_fn,
                odn_temp_fn,
            })
        }
    }

    fn sample(&self) -> Option<VendorGpuMetrics> {
        let mut metrics = VendorGpuMetrics::default();
        let mut got_any = false;

        if let Some(pmlog) = self.pmlog_fn {
            let mut out = AdlPmLogDataOutput::default();
            let rc = unsafe { pmlog(self.ctx, self.adapter_index, &mut out) };
            if rc == 0 {
                let s_usage = out.sensors[ADL_PMLOG_INFO_ACTIVITY_GFX];
                if s_usage.supported != 0 {
                    metrics.usage_pct = Some((s_usage.value as f32).clamp(0.0, 100.0));
                    got_any = true;
                }
                let s_edge = out.sensors[ADL_PMLOG_TEMPERATURE_EDGE];
                if s_edge.supported != 0 && s_edge.value > 0 {
                    metrics.temp_c = Some(s_edge.value as f32);
                    got_any = true;
                }
                let s_hotspot = out.sensors[ADL_PMLOG_TEMPERATURE_HOTSPOT];
                if s_hotspot.supported != 0 && s_hotspot.value > 0 {
                    metrics.hotspot_c = Some(s_hotspot.value as f32);
                    got_any = true;
                }
                let s_clk = out.sensors[ADL_PMLOG_CLK_GFXCLK];
                if s_clk.supported != 0 && s_clk.value > 0 {
                    metrics.clock_mhz = Some(s_clk.value as u32);
                    got_any = true;
                }
                let s_pwr = out.sensors[ADL_PMLOG_ASIC_POWER];
                if s_pwr.supported != 0 && s_pwr.value >= 0 {
                    metrics.power_w = Some(s_pwr.value as f32);
                    got_any = true;
                }
            }
        }

        if metrics.temp_c.is_none() {
            if let Some(odn_temp) = self.odn_temp_fn {
                let mut milli_c = 0i32;
                if unsafe { odn_temp(self.ctx, self.adapter_index, 1, &mut milli_c) } == 0
                    && milli_c > 0
                {
                    metrics.temp_c = Some(milli_c as f32 / 1000.0);
                    got_any = true;
                }
            }
        }

        got_any.then_some(metrics)
    }
}

impl Drop for AmdAdlReader {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.destroy_fn)(self.ctx);
            let _ = FreeLibrary(self.dll);
        }
    }
}

// ---------- NVIDIA NVML Dynamic Loader (nvml.dll) ----------

type NvmlInit = unsafe extern "C" fn() -> i32;
type NvmlShutdown = unsafe extern "C" fn() -> i32;
type NvmlDeviceGetHandleByIndex = unsafe extern "C" fn(u32, *mut *mut c_void) -> i32;
type NvmlDeviceGetUtilizationRates = unsafe extern "C" fn(*mut c_void, *mut NvmlUtilization) -> i32;
type NvmlDeviceGetTemperature = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;
type NvmlDeviceGetPowerUsage = unsafe extern "C" fn(*mut c_void, *mut u32) -> i32;
type NvmlDeviceGetClockInfo = unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> i32;

#[repr(C)]
#[derive(Default)]
struct NvmlUtilization {
    gpu: u32,
    memory: u32,
}

struct NvidiaNvmlReader {
    dll: HMODULE,
    device: *mut c_void,
    shutdown_fn: NvmlShutdown,
    util_fn: Option<NvmlDeviceGetUtilizationRates>,
    temp_fn: Option<NvmlDeviceGetTemperature>,
    power_fn: Option<NvmlDeviceGetPowerUsage>,
    clock_fn: Option<NvmlDeviceGetClockInfo>,
}

unsafe impl Send for NvidiaNvmlReader {}

impl NvidiaNvmlReader {
    fn try_new() -> Option<Self> {
        let candidates = [
            "nvml.dll\0",
            "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvml.dll\0",
        ];
        let mut loaded: Option<HMODULE> = None;
        for c in candidates {
            let w: Vec<u16> = c.encode_utf16().collect();
            if let Ok(h) = unsafe { LoadLibraryW(PCWSTR(w.as_ptr())) } {
                loaded = Some(h);
                break;
            }
        }
        let dll = loaded?;
        unsafe {
            let init_fn: NvmlInit = load_proc(dll, "nvmlInit_v2")
                .or_else(|| load_proc(dll, "nvmlInit"))?;
            let shutdown_fn: NvmlShutdown = load_proc(dll, "nvmlShutdown")?;
            let handle_fn: NvmlDeviceGetHandleByIndex =
                load_proc(dll, "nvmlDeviceGetHandleByIndex_v2")
                    .or_else(|| load_proc(dll, "nvmlDeviceGetHandleByIndex"))?;

            if init_fn() != 0 {
                let _ = FreeLibrary(dll);
                return None;
            }
            let mut device: *mut c_void = null_mut();
            if handle_fn(0, &mut device) != 0 || device.is_null() {
                let _ = shutdown_fn();
                let _ = FreeLibrary(dll);
                return None;
            }

            Some(Self {
                dll,
                device,
                shutdown_fn,
                util_fn: load_proc(dll, "nvmlDeviceGetUtilizationRates"),
                temp_fn: load_proc(dll, "nvmlDeviceGetTemperature"),
                power_fn: load_proc(dll, "nvmlDeviceGetPowerUsage"),
                clock_fn: load_proc(dll, "nvmlDeviceGetClockInfo"),
            })
        }
    }

    fn sample(&self) -> Option<VendorGpuMetrics> {
        let mut metrics = VendorGpuMetrics::default();
        let mut ok = false;
        unsafe {
            if let Some(f) = self.util_fn {
                let mut u = NvmlUtilization::default();
                if f(self.device, &mut u) == 0 {
                    metrics.usage_pct = Some(u.gpu.min(100) as f32);
                    ok = true;
                }
            }
            if let Some(f) = self.temp_fn {
                let mut t = 0u32;
                if f(self.device, 0, &mut t) == 0 {
                    metrics.temp_c = Some(t as f32);
                    ok = true;
                }
            }
            if let Some(f) = self.power_fn {
                let mut mw = 0u32;
                if f(self.device, &mut mw) == 0 {
                    metrics.power_w = Some(mw as f32 / 1000.0);
                    ok = true;
                }
            }
            if let Some(f) = self.clock_fn {
                let mut mhz = 0u32;
                if f(self.device, 0, &mut mhz) == 0 {
                    metrics.clock_mhz = Some(mhz);
                    ok = true;
                }
            }
        }
        ok.then_some(metrics)
    }
}

impl Drop for NvidiaNvmlReader {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown_fn)();
            let _ = FreeLibrary(self.dll);
        }
    }
}

unsafe fn load_proc<T>(dll: HMODULE, name: &str) -> Option<T> {
    let c_name = CString::new(name).ok()?;
    let ptr = GetProcAddress(dll, PCSTR(c_name.as_ptr() as *const u8))?;
    Some(std::mem::transmute_copy(&ptr))
}

// ---------- HWiNFO Shared Memory Opcional (CPU Temp sin driver de kernel) ----------

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct HwInfoShmHeader {
    signature: u32,
    version: u32,
    revision: u32,
    poll_time: i64,
    offset_sensor_section: u32,
    size_sensor_element: u32,
    num_sensor_elements: u32,
    offset_reading_section: u32,
    size_reading_element: u32,
    num_reading_elements: u32,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct HwInfoReadingElement {
    reading_type: u32, // 1 = Temp
    sensor_index: u32,
    reading_id: u32,
    label_orig: [u8; 128],
    label_user: [u8; 128],
    unit: [u8; 16],
    value: f64,
    value_min: f64,
    value_max: f64,
    value_avg: f64,
}

fn try_read_hwinfo_cpu_temp() -> Option<f32> {
    for map_name in ["Global\\HWiNFO_SENS_SM2\0", "Local\\HWiNFO_SENS_SM2\0"] {
        let w: Vec<u16> = map_name.encode_utf16().collect();
        let Ok(handle) = (unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(w.as_ptr())) })
        else {
            continue;
        };
        let view = unsafe { MapViewOfFile(handle, FILE_MAP_READ, 0, 0, 0) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
            continue;
        }

        let temp = unsafe {
            let mut mbi = MEMORY_BASIC_INFORMATION::default();
            let queried = VirtualQuery(
                Some(view.Value),
                &mut mbi,
                std::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            let region_bytes = if queried > 0 {
                (mbi.BaseAddress as usize)
                    .saturating_add(mbi.RegionSize)
                    .saturating_sub(view.Value as usize)
            } else {
                0
            };
            parse_hwinfo_shm_cpu_temp(view.Value as *const u8, region_bytes)
        };

        unsafe {
            let _ = UnmapViewOfFile(view);
            let _ = CloseHandle(handle);
        }
        if temp.is_some() {
            return temp;
        }
    }
    None
}

unsafe fn parse_hwinfo_shm_cpu_temp(base: *const u8, region_bytes: usize) -> Option<f32> {
    if base.is_null() || region_bytes < std::mem::size_of::<HwInfoShmHeader>() {
        return None;
    }
    let hdr = std::ptr::read_unaligned(base as *const HwInfoShmHeader);
    let elem_min = std::mem::size_of::<HwInfoReadingElement>();
    let elem_size = hdr.size_reading_element as usize;
    if hdr.signature != 0x5369_5748 || elem_size < elem_min {
        return None;
    }
    let section_offset = hdr.offset_reading_section as usize;
    let count = (hdr.num_reading_elements.min(512)) as usize;
    for i in 0..count {
        let Some(offset) = i
            .checked_mul(elem_size)
            .and_then(|rel| section_offset.checked_add(rel))
        else {
            break;
        };
        let Some(end) = offset.checked_add(elem_min) else {
            break;
        };
        if end > region_bytes {
            break;
        }
        let elem = std::ptr::read_unaligned(base.add(offset) as *const HwInfoReadingElement);
        if elem.reading_type == 1 {
            let label = cstr_bytes(&elem.label_orig).to_ascii_lowercase();
            if label.contains("cpu (tctl") || label.contains("cpu package") || label == "cpu" {
                return Some(elem.value as f32);
            }
        }
    }
    None
}

fn cstr_bytes(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

// ---------- LibreHardwareMonitor Local HTTP Bridge (127.0.0.1:8085/data.json) ----------

struct LhmHttpState {
    cached_temp: Option<f32>,
    backoff_until: Option<std::time::Instant>,
}

struct LibreHardwareHttpReader {
    last_attempt: Option<std::time::Instant>,
    in_flight: Arc<AtomicBool>,
    state: Arc<Mutex<LhmHttpState>>,
}

impl LibreHardwareHttpReader {
    fn new() -> Self {
        Self {
            last_attempt: None,
            in_flight: Arc::new(AtomicBool::new(false)),
            state: Arc::new(Mutex::new(LhmHttpState {
                cached_temp: None,
                backoff_until: None,
            })),
        }
    }

    /// Consulta LibreHardwareMonitor en segundo plano para no bloquear el hilo del overlay.
    fn sample(&mut self) -> Option<f32> {
        let now = std::time::Instant::now();
        let (cached_temp, in_backoff) = self
            .state
            .lock()
            .map(|g| (g.cached_temp, g.backoff_until.is_some_and(|u| now < u)))
            .unwrap_or((None, false));

        if in_backoff {
            return None;
        }

        let due = self
            .last_attempt
            .is_none_or(|last| now.duration_since(last) >= std::time::Duration::from_millis(900));

        if due
            && self
                .in_flight
                .compare_exchange(false, true, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
        {
            self.last_attempt = Some(now);
            let in_flight = Arc::clone(&self.in_flight);
            let state = Arc::clone(&self.state);
            let _ = std::thread::Builder::new()
                .name("sansihud-lhm".to_string())
                .spawn(move || {
                    let temp = fetch_lhm_cpu_temp();
                    if let Ok(mut g) = state.lock() {
                        match temp {
                            Some(t) => {
                                g.cached_temp = Some(t);
                                g.backoff_until = None;
                            }
                            None => {
                                g.cached_temp = None;
                                g.backoff_until =
                                    Some(std::time::Instant::now() + std::time::Duration::from_secs(15));
                            }
                        }
                    }
                    in_flight.store(false, Ordering::SeqCst);
                });
        }

        cached_temp
    }
}

fn fetch_lhm_cpu_temp() -> Option<f32> {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;

    let addr: SocketAddr = "127.0.0.1:8085".parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(25)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(180)));
    let _ = stream.set_write_timeout(Some(Duration::from_millis(80)));
    stream
        .write_all(b"GET /data.json HTTP/1.1\r\nHost: 127.0.0.1:8085\r\nConnection: close\r\n\r\n")
        .ok()?;

    let mut buf = Vec::with_capacity(64 * 1024);
    stream.read_to_end(&mut buf).ok()?;
    let body_start = buf.windows(4).position(|w| w == b"\r\n\r\n")? + 4;
    let json_bytes = &buf[body_start..];
    let root: serde_json::Value = serde_json::from_slice(json_bytes).ok()?;

    let mut package_temp: Option<f32> = None;
    let mut fallback_temp: Option<f32> = None;
    find_lhm_cpu_temp(&root, &mut package_temp, &mut fallback_temp);
    package_temp.or(fallback_temp)
}

fn find_lhm_cpu_temp(
    node: &serde_json::Value,
    package_temp: &mut Option<f32>,
    fallback_temp: &mut Option<f32>,
) {
    if package_temp.is_some() {
        return;
    }
    if let (Some(sid), Some(val_str)) = (
        node.get("SensorId").and_then(|v| v.as_str()),
        node.get("Value").and_then(|v| v.as_str()),
    ) {
        if (sid.starts_with("/intelcpu/") || sid.starts_with("/amdcpu/"))
            && sid.contains("/temperature/")
        {
            let text = node.get("Text").and_then(|v| v.as_str()).unwrap_or("");
            if let Some(parsed) = parse_localized_float(val_str) {
                if text.eq_ignore_ascii_case("CPU Package") || text.contains("Tctl") {
                    *package_temp = Some(parsed);
                    return;
                } else if fallback_temp.is_none()
                    && (text.eq_ignore_ascii_case("Core Average")
                        || text.eq_ignore_ascii_case("Core Max"))
                {
                    *fallback_temp = Some(parsed);
                }
            }
        }
    }
    if let Some(children) = node.get("Children").and_then(|v| v.as_array()) {
        for c in children {
            find_lhm_cpu_temp(c, package_temp, fallback_temp);
            if package_temp.is_some() {
                break;
            }
        }
    }
}

fn parse_localized_float(s: &str) -> Option<f32> {
    let mut num = String::new();
    for ch in s.trim().chars() {
        if ch.is_ascii_digit() || ch == '-' {
            num.push(ch);
        } else if ch == ',' || ch == '.' {
            num.push('.');
        } else if !num.is_empty() {
            break;
        }
    }
    num.parse::<f32>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_game_filter_excludes_desktop_and_browsers_only() {
        assert!(is_non_game_process(""));
        assert!(is_non_game_process("explorer.exe"));
        assert!(is_non_game_process("Chrome.exe"));
        assert!(is_non_game_process("Discord.exe"));
        assert!(is_non_game_process("warp.exe"));
        assert!(!is_non_game_process("FortniteClient-Win64-Shipping.exe"));
        assert!(!is_non_game_process("Cyberpunk2077.exe"));
    }

    #[test]
    fn parses_localized_lhm_temperatures() {
        assert_eq!(parse_localized_float("58,0 °C"), Some(58.0));
        assert_eq!(parse_localized_float("51.5 °C"), Some(51.5));
        assert_eq!(parse_localized_float("NaN °C"), None);
    }

    #[test]
    fn reads_real_hardware_sensors_without_panic() {
        let mut s = HardwareSensors::new();
        std::thread::sleep(std::time::Duration::from_millis(200));
        let snap = s.sample();
        assert!(snap.ram_total_mb > 512.0, "ram_total_mb={}", snap.ram_total_mb);
        assert!(snap.cpu_usage_pct >= 0.0 && snap.cpu_usage_pct <= 100.0);
        assert!(!snap.gpu_name.is_empty());
        assert!(snap.sources.win32);
    }

    #[test]
    fn enumerates_at_least_one_monitor_with_valid_bounds() {
        let mons = enumerate_monitors();
        assert!(!mons.is_empty());
        assert!(mons.iter().any(|m| m.is_primary));
        assert!(mons[0].width >= 640 && mons[0].height >= 480);
    }

    #[test]
    fn hwinfo_parser_rejects_truncated_shared_memory() {
        let mut buf = vec![0u8; std::mem::size_of::<HwInfoShmHeader>()];
        let hdr = HwInfoShmHeader {
            signature: 0x5369_5748,
            version: 1,
            revision: 0,
            poll_time: 0,
            offset_sensor_section: 0,
            size_sensor_element: 0,
            num_sensor_elements: 0,
            offset_reading_section: std::mem::size_of::<HwInfoShmHeader>() as u32,
            size_reading_element: std::mem::size_of::<HwInfoReadingElement>() as u32,
            num_reading_elements: 10,
        };
        unsafe {
            std::ptr::write_unaligned(buf.as_mut_ptr() as *mut HwInfoShmHeader, hdr);
            assert_eq!(parse_hwinfo_shm_cpu_temp(buf.as_ptr(), buf.len()), None);
            assert_eq!(parse_hwinfo_shm_cpu_temp(buf.as_ptr(), 4), None);
        }
    }

    #[test]
    fn classifies_graphics_api_from_module_names() {
        assert_eq!(classify_graphics_api(&[]), GraphicsApi::Unknown);
        assert_eq!(
            classify_graphics_api(&["d3d11.dll", "d3d12.dll", "D3D12Core.dll"]),
            GraphicsApi::Dx12
        );
        assert_eq!(
            classify_graphics_api(&["d3d11.dll", "vulkan-1.dll"]),
            GraphicsApi::Vulkan
        );
        assert_eq!(
            classify_graphics_api(&["d3d11.dll", "dxgi.dll"]),
            GraphicsApi::Dx11
        );
        assert_eq!(classify_graphics_api(&["D3D9.DLL"]), GraphicsApi::Dx9);
        assert_eq!(classify_graphics_api(&["opengl32.dll"]), GraphicsApi::OpenGl);
    }
}
