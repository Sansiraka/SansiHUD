use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::PCWSTR;
use windows::Win32::Foundation::ERROR_FILE_NOT_FOUND;
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ, REG_VALUE_TYPE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;

const TASK_NAME: &str = "SansiHUD_Autostart";
const LEGACY_TASK_NAME: &str = "PulseHUD_Autostart";
const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const RUN_VALUE_NAME: &str = "SansiHUD";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const STATUS_CACHE_TTL: Duration = Duration::from_secs(30);

static MODE_CACHE: Mutex<Option<(AutostartMode, Instant)>> = Mutex::new(None);

fn store_cached_mode(mode: AutostartMode) {
    if let Ok(mut guard) = MODE_CACHE.lock() {
        *guard = Some((mode, Instant::now()));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutostartMode {
    Disabled,
    ElevatedTask,
    UserRegistry,
}

impl AutostartMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::ElevatedTask => "elevated_task",
            Self::UserRegistry => "user_registry",
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn has_scheduled_task(task_name: &str) -> bool {
    Command::new("schtasks")
        .args(["/Query", "/TN", task_name])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn read_registry_run() -> Option<String> {
    let subkey = to_wide(RUN_SUBKEY);
    let val_name = to_wide(RUN_VALUE_NAME);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }
        let mut typ = REG_VALUE_TYPE::default();
        let mut bytes_len = 0u32;
        let query_len = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            Some(&mut typ),
            None,
            Some(&mut bytes_len),
        );
        if query_len.is_err() || bytes_len == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (bytes_len as usize).div_ceil(2)];
        let mut len_copy = bytes_len;
        let ok = RegQueryValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            None,
            Some(&mut typ),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut len_copy),
        )
        .is_ok();
        let _ = RegCloseKey(hkey);
        if !ok {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

fn write_registry_run(cmd_line: &str) -> Result<(), String> {
    let subkey = to_wide(RUN_SUBKEY);
    let val_name = to_wide(RUN_VALUE_NAME);
    let data = to_wide(cmd_line);
    let byte_slice =
        unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2) };

    unsafe {
        let mut hkey = HKEY::default();
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .ok()
        .map_err(|e| format!("No se pudo abrir la clave de inicio en el Registro: {e}"))?;

        let res = RegSetValueExW(
            hkey,
            PCWSTR(val_name.as_ptr()),
            0,
            REG_SZ,
            Some(byte_slice),
        )
        .ok();
        let _ = RegCloseKey(hkey);
        res.map_err(|e| format!("No se pudo guardar inicio automático en el Registro: {e}"))
    }
}

fn delete_registry_run_value(name: &str) -> Result<(), String> {
    let subkey = to_wide(RUN_SUBKEY);
    let val_name = to_wide(name);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            0,
            KEY_WRITE,
            &mut hkey,
        )
        .is_err()
        {
            return Ok(());
        }
        let st = RegDeleteValueW(hkey, PCWSTR(val_name.as_ptr()));
        let _ = RegCloseKey(hkey);
        if st.is_ok() || st == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("No se pudo quitar la entrada de Registro ({name}): {st:?}"))
        }
    }
}

fn create_elevated_task(exe: &PathBuf) -> Result<(), String> {
    let task_cmd = format!("\"{}\"", exe.display());
    let out = Command::new("schtasks")
        .args([
            "/Create",
            "/TN",
            TASK_NAME,
            "/TR",
            &task_cmd,
            "/SC",
            "ONLOGON",
            "/RL",
            "HIGHEST",
            "/F",
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error ejecutando schtasks: {e}"))?;

    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let msg = err.trim();
        let out_txt = String::from_utf8_lossy(&out.stdout);
        let detail = if msg.is_empty() { out_txt.trim() } else { msg };
        Err(format!("No se pudo crear la tarea de inicio automático: {detail}"))
    }
}

fn delete_scheduled_task(task_name: &str) -> Result<(), String> {
    if !has_scheduled_task(task_name) {
        return Ok(());
    }
    let out = Command::new("schtasks")
        .args(["/Delete", "/TN", task_name, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Error ejecutando schtasks: {e}"))?;

    if out.status.success() || !has_scheduled_task(task_name) {
        return Ok(());
    }

    // Si la tarea fue creada por Administrador y la app corre sin elevar, intentar elevación puntual.
    if !crate::elevation::is_elevated() {
        let exe_w = to_wide("schtasks.exe");
        let verb_w = to_wide("runas");
        let args_w = to_wide(&format!("/Delete /TN \"{task_name}\" /F"));
        let res = unsafe {
            ShellExecuteW(
                None,
                PCWSTR(verb_w.as_ptr()),
                PCWSTR(exe_w.as_ptr()),
                PCWSTR(args_w.as_ptr()),
                PCWSTR::null(),
                SW_HIDE,
            )
        };
        if (res.0 as isize) > 32 {
            for _ in 0..15 {
                std::thread::sleep(std::time::Duration::from_millis(120));
                if !has_scheduled_task(task_name) {
                    return Ok(());
                }
            }
        }
    }

    let msg = String::from_utf8_lossy(&out.stderr);
    Err(format!(
        "No se pudo eliminar la tarea de inicio automático: {}",
        msg.trim()
    ))
}

/// Devuelve el modo actual de arranque automático al iniciar sesión en Windows.
/// Cachea el resultado 30 s para no lanzar `schtasks.exe` en cada consulta de UI o bandeja.
pub fn current_mode() -> AutostartMode {
    if let Ok(guard) = MODE_CACHE.lock() {
        if let Some((mode, at)) = *guard {
            if at.elapsed() < STATUS_CACHE_TTL {
                return mode;
            }
        }
    }
    let mode = query_mode_uncached();
    store_cached_mode(mode);
    mode
}

fn query_mode_uncached() -> AutostartMode {
    if has_scheduled_task(TASK_NAME) {
        AutostartMode::ElevatedTask
    } else if read_registry_run().is_some() {
        AutostartMode::UserRegistry
    } else {
        AutostartMode::Disabled
    }
}

/// Consulta si está activo el inicio automático al iniciar sesión en Windows.
pub fn is_enabled() -> bool {
    current_mode() != AutostartMode::Disabled
}

/// Activa o desactiva el arranque automático al iniciar sesión en Windows.
/// - Con permisos elevados: crea una tarea programada ONLOGON /RL HIGHEST (sin UAC al iniciar).
/// - Sin permisos elevados: registra la entrada estándar de usuario en HKCU\...\Run.
pub fn set_enabled(enable: bool) -> Result<AutostartMode, String> {
    if enable {
        let exe = std::env::current_exe()
            .map_err(|e| format!("No se pudo obtener la ruta del ejecutable: {e}"))?;

        if crate::elevation::is_elevated() {
            if create_elevated_task(&exe).is_ok() {
                let _ = delete_registry_run_value(RUN_VALUE_NAME);
                let _ = delete_scheduled_task(LEGACY_TASK_NAME);
                store_cached_mode(AutostartMode::ElevatedTask);
                return Ok(AutostartMode::ElevatedTask);
            }
        }

        let cmd_line = format!("\"{}\"", exe.display());
        write_registry_run(&cmd_line)?;
        store_cached_mode(AutostartMode::UserRegistry);
        Ok(AutostartMode::UserRegistry)
    } else {
        let _ = delete_registry_run_value(RUN_VALUE_NAME);
        let _ = delete_registry_run_value("PulseHUD");
        delete_scheduled_task(TASK_NAME)?;
        let _ = delete_scheduled_task(LEGACY_TASK_NAME);
        store_cached_mode(AutostartMode::Disabled);
        Ok(AutostartMode::Disabled)
    }
}

/// Si la app corre elevada y tenía inicio registrado por usuario en HKCU\...\Run para el mismo ejecutable,
/// lo actualiza a tarea programada elevada para que funcione incluso con "Ejecutar como administrador".
pub fn sync_on_startup() {
    if !crate::elevation::is_elevated() {
        return;
    }
    let Some(reg_val) = read_registry_run() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let normalized_reg = reg_val.trim_matches('"');
    let exe_str = exe.to_string_lossy();
    if normalized_reg.eq_ignore_ascii_case(&exe_str) && create_elevated_task(&exe).is_ok() {
        let _ = delete_registry_run_value(RUN_VALUE_NAME);
        store_cached_mode(AutostartMode::ElevatedTask);
    }
}
