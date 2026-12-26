use monitor_web::{HookAttachResult, ProcessCandidate};
use std::collections::HashSet;
use std::ffi::c_void;
use std::path::PathBuf;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, BOOL, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows::Win32::System::Memory::{
    VirtualAllocEx, VirtualFreeEx, MEM_COMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};
use windows::Win32::System::Threading::{
    CreateRemoteThread, IsWow64Process, OpenProcess, WaitForSingleObject, PROCESS_CREATE_THREAD,
    PROCESS_QUERY_INFORMATION, PROCESS_VM_OPERATION, PROCESS_VM_READ, PROCESS_VM_WRITE,
};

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
                    let reason = anticheat_reason(&name).map(str::to_string);
                    list.push(ProcessCandidate {
                        pid,
                        name,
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

    list.sort_by(|a, b| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()));
    list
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
}
