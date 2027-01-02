use monitor_web::{HookAttachResult, ProcessCandidate};
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use windows::core::{PCSTR, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, HWND, INVALID_HANDLE_VALUE, LPARAM};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    CreateRemoteThread, IsWow64Process, OpenProcess, QueryFullProcessImageNameW,
    WaitForSingleObject, PROCESS_CREATE_THREAD, PROCESS_NAME_FORMAT, PROCESS_QUERY_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
};

#[link(name = "version")]
extern "system" {
    fn GetFileVersionInfoSizeW(lptstrfilename: *const u16, lpdwhandle: *mut u32) -> u32;
    fn GetFileVersionInfoW(
        lptstrfilename: *const u16,
        dwhandle: u32,
        dwlen: u32,
        lpdata: *mut c_void,
    ) -> i32;
    fn VerQueryValueW(
        pblock: *const c_void,
        lpsubblock: *const u16,
        lplpbuffer: *mut *mut c_void,
        pulen: *mut u32,
    ) -> i32;
}

const SYSTEM_IGNORE: &[&str] = &[
    "[system process]",
    "system",
    "registry",
    "smss.exe",
    "csrss.exe",
    "wininit.exe",
    "services.exe",
    "lsass.exe",
    "svchost.exe",
    "fontdrvhost.exe",
    "dwm.exe",
    "winlogon.exe",
    "sihost.exe",
    "taskhostw.exe",
    "sansihud.exe",
    "pulsehud.exe",
    "conhost.exe",
];

const ANTICHEAT_KEYWORDS: &[&str] = &[
    "vgk",
    "vgc",
    "valorant",
    "riotclient",
    "easyanticheat",
    "eac",
    "battleye",
    "beservice",
    "bedaisy",
    "ricochet",
    "faceit",
    "esportal",
    "gameguard",
    "nprotect",
    "xigncode",
    "anticheat",
    "fortnite",
    "r5apex",
    "cs2",
    "cod",
];

fn anticheat_reason(exe_name: &str) -> Option<&'static str> {
    let lower = exe_name.to_ascii_lowercase();
    if ANTICHEAT_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        Some("Proceso asociado a Anti-Cheat o título protegido. Usa el modo ETW + Overlay transparente.")
    } else {
        None
    }
}

pub fn enumerate_user_processes() -> Vec<ProcessCandidate> {
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else {
        return Vec::new();
    };
    if snap == INVALID_HANDLE_VALUE {
        return Vec::new();
    }

    let window_titles = collect_visible_window_titles();

    let mut entry = PROCESSENTRY32W {
        dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };

    let mut seen_pids = HashSet::new();
    let mut list = Vec::new();

    if unsafe { Process32FirstW(snap, &mut entry) }.is_ok() {
        loop {
            let pid = entry.th32ProcessID;
            if pid > 4 && pid != std::process::id() && seen_pids.insert(pid) {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
                let lower = name.to_ascii_lowercase();
                if !SYSTEM_IGNORE.contains(&lower.as_str()) {
                    let win_title = window_titles.get(&pid).map(String::as_str);
                    let has_window = win_title.is_some();
                    let app_name = resolve_friendly_app_name(pid, &name, win_title);
                    let is_default_non_game =
                        monitor_telemetry::sensors::is_non_game_process(&name);
                    let reason = anticheat_reason(&name).map(str::to_string);
                    list.push(ProcessCandidate {
                        pid,
                        name,
                        app_name,
                        has_window,
                        is_default_non_game,
                        blocked_anticheat: reason.is_some(),
                        block_reason: reason,
                    });
                }
            }
            if unsafe { Process32NextW(snap, &mut entry) }.is_err() {
                break;
            }
        }
    }

    unsafe {
        let _ = CloseHandle(snap);
    }

    list.sort_by(|a, b| {
        b.has_window
            .cmp(&a.has_window)
            .then_with(|| a.app_name.to_ascii_lowercase().cmp(&b.app_name.to_ascii_lowercase()))
            .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
    });
    list
}

fn collect_visible_window_titles() -> HashMap<u32, String> {
    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return BOOL(1);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid <= 4 {
            return BOOL(1);
        }

        let cap = (len as usize).min(256) + 1;
        let mut buf = vec![0u16; cap];
        let copied = GetWindowTextW(hwnd, &mut buf);
        if copied <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&buf[..copied as usize])
            .trim()
            .to_string();
        if title.is_empty()
            || matches!(
                title.as_str(),
                "Program Manager"
                    | "Default IME"
                    | "MSCTFIME UI"
                    | "Windows Input Experience"
            )
        {
            return BOOL(1);
        }

        let map = &mut *(lparam.0 as *mut HashMap<u32, String>);
        map.entry(pid).or_insert(title);
        BOOL(1)
    }

    let mut titles: HashMap<u32, String> = HashMap::new();
    unsafe {
        let _ = EnumWindows(
            Some(enum_cb),
            LPARAM(&mut titles as *mut HashMap<u32, String> as isize),
        );
    }
    titles
}

fn query_process_full_path(pid: u32) -> Option<PathBuf> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 520];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_FORMAT(0),
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    unsafe {
        let _ = CloseHandle(handle);
    }
    if ok.is_ok() && len > 0 {
        Some(PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    } else {
        None
    }
}

fn pe_name_cache() -> &'static Mutex<HashMap<String, Option<String>>> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn resolve_friendly_app_name(pid: u32, exe_name: &str, window_title: Option<&str>) -> String {
    if let Some(full_path) = query_process_full_path(pid) {
        let key = full_path.to_string_lossy().to_ascii_lowercase();
        let cached = pe_name_cache()
            .lock()
            .ok()
            .and_then(|guard| guard.get(&key).cloned());
        let pe_name = match cached {
            Some(val) => val,
            None => {
                let probed = read_pe_friendly_name(&full_path);
                if let Ok(mut guard) = pe_name_cache().lock() {
                    if guard.len() > 512 {
                        guard.clear();
                    }
                    guard.insert(key, probed.clone());
                }
                probed
            }
        };
        if let Some(clean) = pe_name {
            return clean;
        }
    }

    if let Some(title) = window_title {
        let trimmed = title.trim();
        if !trimmed.is_empty() {
            let short: String = trimmed.chars().take(44).collect();
            return short;
        }
    }

    prettify_exe_stem(exe_name)
}

fn read_pe_friendly_name(path: &Path) -> Option<String> {
    let path_w: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let size = unsafe { GetFileVersionInfoSizeW(path_w.as_ptr(), std::ptr::null_mut()) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }

    let mut buf = vec![0u8; size as usize];
    let ok = unsafe {
        GetFileVersionInfoW(
            path_w.as_ptr(),
            0,
            size,
            buf.as_mut_ptr() as *mut c_void,
        )
    };
    if ok == 0 {
        return None;
    }

    let mut langs: Vec<(u16, u16)> = Vec::new();
    let trans_q: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
    let mut trans_ptr: *mut c_void = std::ptr::null_mut();
    let mut trans_bytes: u32 = 0;
    if unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            trans_q.as_ptr(),
            &mut trans_ptr,
            &mut trans_bytes,
        )
    } != 0
        && !trans_ptr.is_null()
        && trans_bytes >= 4
    {
        let start = buf.as_ptr() as usize;
        let end = start + buf.len();
        let addr = trans_ptr as usize;
        if addr >= start && addr.saturating_add(trans_bytes as usize) <= end {
            let count = (trans_bytes as usize / 4).min(8);
            for i in 0..count {
                let pair = unsafe {
                    std::ptr::read_unaligned((addr + i * 4) as *const [u16; 2])
                };
                langs.push((pair[0], pair[1]));
            }
        }
    }

    for fallback in [
        (0x0C0A, 0x04B0),
        (0x0409, 0x04B0),
        (0x0409, 0x04E4),
        (0x0000, 0x04B0),
        (0x0409, 0x0000),
    ] {
        if !langs.contains(&fallback) {
            langs.push(fallback);
        }
    }

    for (lang, cp) in langs {
        let desc = query_pe_string(&buf, lang, cp, "FileDescription");
        let prod = query_pe_string(&buf, lang, cp, "ProductName");

        if let Some(d) = &desc {
            if !d.to_ascii_lowercase().ends_with(".exe") && !is_generic_os_product(d) {
                return Some(d.clone());
            }
        }
        if let Some(p) = &prod {
            if !is_generic_os_product(p) {
                return Some(strip_exe_suffix(p));
            }
        }
        if let Some(d) = desc {
            return Some(strip_exe_suffix(&d));
        }
    }

    None
}

fn query_pe_string(buf: &[u8], lang: u16, cp: u16, key: &str) -> Option<String> {
    let subblock: Vec<u16> = format!("\\StringFileInfo\\{lang:04X}{cp:04X}\\{key}\0")
        .encode_utf16()
        .collect();
    let mut val_ptr: *mut c_void = std::ptr::null_mut();
    let mut char_len: u32 = 0;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            subblock.as_ptr(),
            &mut val_ptr,
            &mut char_len,
        )
    };
    if ok == 0 || val_ptr.is_null() || char_len == 0 {
        return None;
    }

    let start = buf.as_ptr() as usize;
    let end = start + buf.len();
    let addr = val_ptr as usize;
    if addr < start || addr >= end {
        return None;
    }

    let max_u16 = (end - addr) / 2;
    let count = (char_len as usize).min(max_u16).min(160);
    let mut chars = Vec::with_capacity(count);
    for i in 0..count {
        let ch = unsafe { std::ptr::read_unaligned((addr + i * 2) as *const u16) };
        if ch == 0 {
            break;
        }
        chars.push(ch);
    }

    let clean = String::from_utf16_lossy(&chars)
        .trim()
        .trim_matches(|c: char| c.is_control())
        .to_string();
    (!clean.is_empty()).then_some(clean)
}

fn is_generic_os_product(s: &str) -> bool {
    let lower = s.to_ascii_lowercase();
    lower.contains("operating system") || lower.contains("sistema operativo")
}

fn strip_exe_suffix(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() > 4 && trimmed[trimmed.len() - 4..].eq_ignore_ascii_case(".exe") {
        trimmed[..trimmed.len() - 4].to_string()
    } else {
        trimmed.to_string()
    }
}

fn prettify_exe_stem(exe_name: &str) -> String {
    let stem = strip_exe_suffix(exe_name);
    if stem.is_empty() {
        return exe_name.to_string();
    }
    let all_lower = stem
        .chars()
        .filter(|c| c.is_alphabetic())
        .all(|c| c.is_lowercase());
    if all_lower {
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            return first.to_uppercase().collect::<String>() + chars.as_str();
        }
    }
    stem
}

fn find_hook_dll() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let direct = dir.join("sansihud_hook.dll");
    if direct.exists() {
        return Some(direct);
    }
    let deps = dir.join("deps").join("sansihud_hook.dll");
    if deps.exists() {
        return Some(deps);
    }
    None
}

pub fn attach_dx11_hook_to_pid(pid: u32) -> HookAttachResult {
    if pid <= 4 || pid == std::process::id() {
        return HookAttachResult {
            ok: false,
            message: "PID inválido para adjuntar el hook.".to_string(),
        };
    }

    let procs = enumerate_user_processes();
    if let Some(target) = procs.iter().find(|p| p.pid == pid) {
        if target.blocked_anticheat {
            return HookAttachResult {
                ok: false,
                message: target
                    .block_reason
                    .clone()
                    .unwrap_or_else(|| "Bloqueado por seguridad Anti-Cheat.".to_string()),
            };
        }
    }

    let Some(dll_path) = find_hook_dll() else {
        return HookAttachResult {
            ok: false,
            message: "No se encontró sansihud_hook.dll junto al ejecutable. Compila con `cargo build --workspace`."
                .to_string(),
        };
    };

    let access = PROCESS_CREATE_THREAD
        | PROCESS_QUERY_INFORMATION
        | PROCESS_VM_OPERATION
        | PROCESS_VM_WRITE
        | PROCESS_VM_READ;
    let Ok(proc_handle) = (unsafe { OpenProcess(access, false, pid) }) else {
        return HookAttachResult {
            ok: false,
            message: format!("No se pudo abrir el proceso PID {pid} (verifica arquitectura x64 o permisos)."),
        };
    };

    // sansihud_hook.dll es solo x64: rechazar procesos 32-bit (WoW64) con mensaje claro.
    let mut is_wow64 = BOOL(0);
    if unsafe { IsWow64Process(proc_handle, &mut is_wow64) }.is_ok() && is_wow64.as_bool() {
        unsafe {
            let _ = CloseHandle(proc_handle);
        }
        return HookAttachResult {
            ok: false,
            message: format!(
                "El proceso PID {pid} es de 32 bits (x86). El hook DX11 opcional solo soporta juegos x64; usa el modo ETW + Overlay transparente."
            ),
        };
    }

    let dll_w: Vec<u16> = dll_path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let byte_len = dll_w.len() * std::mem::size_of::<u16>();

    let remote_mem = unsafe {
        VirtualAllocEx(
            proc_handle,
            None,
            byte_len,
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE,
        )
    };
    if remote_mem.is_null() {
        unsafe {
            let _ = CloseHandle(proc_handle);
        }
        return HookAttachResult {
            ok: false,
            message: "VirtualAllocEx falló en el proceso destino.".to_string(),
        };
    }

    let write_ok = unsafe {
        windows::Win32::System::Diagnostics::Debug::WriteProcessMemory(
            proc_handle,
            remote_mem,
            dll_w.as_ptr() as *const c_void,
            byte_len,
            None,
        )
    };
    if write_ok.is_err() {
        unsafe {
            let _ = VirtualFreeEx(proc_handle, remote_mem, 0, MEM_RELEASE);
            let _ = CloseHandle(proc_handle);
        }
        return HookAttachResult {
            ok: false,
            message: "WriteProcessMemory falló.".to_string(),
        };
    }

    let k32_w: Vec<u16> = "kernel32.dll\0".encode_utf16().collect();
    let load_lib_addr = unsafe {
        GetModuleHandleW(PCWSTR(k32_w.as_ptr()))
            .ok()
            .and_then(|m| GetProcAddress(m, PCSTR(b"LoadLibraryW\0".as_ptr())))
    };

    let Some(load_lib) = load_lib_addr else {
        unsafe {
            let _ = VirtualFreeEx(proc_handle, remote_mem, 0, MEM_RELEASE);
            let _ = CloseHandle(proc_handle);
        }
        return HookAttachResult {
            ok: false,
            message: "No se pudo resolver LoadLibraryW.".to_string(),
        };
    };

    let thread_fn: unsafe extern "system" fn(*mut c_void) -> u32 =
        unsafe { std::mem::transmute(load_lib) };
    let thread_res = unsafe {
        CreateRemoteThread(
            proc_handle,
            None,
            0,
            Some(thread_fn),
            Some(remote_mem),
            0,
            None,
        )
    };

    match thread_res {
        Ok(th) => {
            unsafe {
                let _ = WaitForSingleObject(th, 3000);
                let _ = CloseHandle(th);
                let _ = VirtualFreeEx(proc_handle, remote_mem, 0, MEM_RELEASE);
                let _ = CloseHandle(proc_handle);
            }
            HookAttachResult {
                ok: true,
                message: format!("Hook DX11 cargado correctamente en PID {pid}."),
            }
        }
        Err(e) => {
            unsafe {
                let _ = VirtualFreeEx(proc_handle, remote_mem, 0, MEM_RELEASE);
                let _ = CloseHandle(proc_handle);
            }
            HookAttachResult {
                ok: false,
                message: format!("CreateRemoteThread falló: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anticheat_guardrail_blocks_known_protected_processes() {
        assert!(anticheat_reason("vgc.exe").is_some());
        assert!(anticheat_reason("EasyAntiCheat_EOS.exe").is_some());
        assert!(anticheat_reason("BEService.exe").is_some());
        assert!(anticheat_reason("VALORANT-Win64-Shipping.exe").is_some());
        assert!(anticheat_reason("MyCustomDX11Game.exe").is_none());
    }

    #[test]
    fn prettifies_exe_stems_and_reads_system_pe_friendly_name() {
        assert_eq!(prettify_exe_stem("warp.exe"), "Warp");
        assert_eq!(prettify_exe_stem("Discord.exe"), "Discord");

        let explorer = PathBuf::from(r"C:\Windows\explorer.exe");
        if explorer.exists() {
            let name = read_pe_friendly_name(&explorer);
            assert!(name.is_some(), "expected FileDescription for explorer.exe");
        }
    }
}
