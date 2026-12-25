use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateFontW, DeleteObject, COLOR_BTNFACE, HBRUSH, HFONT, HGDIOBJ,
};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForSystem, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    IsDialogMessageW, LoadCursorW, LoadIconW, PostQuitMessage, RegisterClassW, SendMessageW,
    SetForegroundWindow, ShowWindow, SystemParametersInfoW, TranslateMessage, UnregisterClassW,
    BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CREATESTRUCTW, GWLP_USERDATA, IDC_ARROW,
    IDI_SHIELD, IDI_WARNING, MSG, SPI_GETWORKAREA, SW_SHOWNORMAL,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
    WM_CREATE, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_EX_DLGMODALFRAME,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const SS_ICON: u32 = 0x0000_0003;
const SS_LEFT: u32 = 0x0000_0000;

const ID_BTN_RELAUNCH: i32 = 101;
const ID_BTN_CONTINUE: i32 = 102;
const ID_CHK_SKIP: i32 = 103;
const IDCANCEL_ID: i32 = 2;

const BM_GETCHECK_MSG: u32 = 0x00F0;
const BCM_SETSHIELD_MSG: u32 = 0x160C;
const STM_SETICON_MSG: u32 = 0x0170;
const BST_CHECKED_VAL: usize = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElevationAdviceResult {
    pub relaunch_admin: bool,
    pub skip_next_time: bool,
}

/// Activa DPI PerMonitorV2 en tiempo de ejecución (complemento al manifiesto embebido).
pub fn enable_per_monitor_dpi() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// Comprueba si el proceso actual cuenta con permisos elevados de Administrador.
pub fn is_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut ret_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut ret_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

/// Relanza el ejecutable actual solicitando elevación UAC mediante `ShellExecuteW("runas")`.
pub fn relaunch_as_admin() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("No se pudo obtener ruta del ejecutable: {e}"))?;
    let exe_w: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb_w: Vec<u16> = "runas\0".encode_utf16().collect();

    let args_joined = build_relaunch_args();
    let args_w: Option<Vec<u16>> = if args_joined.is_empty() {
        None
    } else {
        Some(args_joined.encode_utf16().chain(Some(0)).collect())
    };
    let cwd_w: Option<Vec<u16>> = exe
        .parent()
        .map(|p| p.as_os_str().encode_wide().chain(Some(0)).collect());

    let res = unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(exe_w.as_ptr()),
            args_w
                .as_ref()
                .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
            cwd_w
                .as_ref()
                .map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
            SW_SHOWNORMAL,
        )
    };

    if (res.0 as isize) > 32 {
        Ok(())
    } else {
        Err("La solicitud de permisos de Administrador fue cancelada o rechazada.".to_string())
    }
}

fn build_relaunch_args() -> String {
    std::env::args_os()
        .skip(1)
        .map(|arg| quote_win32_arg(&arg.to_string_lossy()))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_win32_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| c == ' ' || c == '\t' || c == '"') {
        return arg.to_string();
    }
    let mut out = String::from('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            out.push_str(&"\\".repeat(backslashes * 2 + 1));
            out.push('"');
            backslashes = 0;
        } else {
            out.push_str(&"\\".repeat(backslashes));
            backslashes = 0;
            out.push(ch);
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

struct DialogState {
    dpi: u32,
    chk_skip: HWND,
    font_title: HFONT,
    font_body: HFONT,
    result: ElevationAdviceResult,
}

fn scale(px: i32, dpi: u32) -> i32 {
    (px * dpi as i32 + 48) / 96
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Muestra un diálogo nativo informando que SansiHUD no tiene permisos elevados,
/// aconsejando ejecutar como administrador o activar la casilla en Propiedades,
/// con opción para omitir el aviso en futuros inicios.
pub fn show_elevation_advice_dialog() -> ElevationAdviceResult {
    let dpi = unsafe {
        let d = GetDpiForSystem();
        if d >= 96 { d } else { 96 }
    };

    let hinst = unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default() };
    let hinst_param: HINSTANCE = hinst.into();
    let class_name = to_wide("SansiHUDElevationDialogClass");

    let wc = WNDCLASSW {
        lpfnWndProc: Some(elevation_dlg_proc),
        hInstance: hinst_param,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
        hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as *mut c_void),
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let style: WINDOW_STYLE = WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU;
    let ex_style: WINDOW_EX_STYLE = WS_EX_DLGMODALFRAME;

    let client_w = scale(520, dpi);
    let client_h = scale(286, dpi);
    let mut win_rect = RECT {
        left: 0,
        top: 0,
        right: client_w,
        bottom: client_h,
    };
    unsafe {
        let _ = AdjustWindowRectExForDpi(&mut win_rect, style, false, ex_style, dpi);
    }
    let win_w = win_rect.right - win_rect.left;
    let win_h = win_rect.bottom - win_rect.top;

    let mut work = RECT {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    let pos_x = work.left + ((work.right - work.left) - win_w) / 2;
    let pos_y = work.top + ((work.bottom - work.top) - win_h) / 2;

    let mut state = Box::new(DialogState {
        dpi,
        chk_skip: HWND::default(),
        font_title: HFONT::default(),
        font_body: HFONT::default(),
        result: ElevationAdviceResult {
            relaunch_admin: false,
            skip_next_time: false,
        },
    });
    let state_ptr: *mut DialogState = &mut *state;

    let title = to_wide("SansiHUD — Permisos de Administrador recomendados");
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            style,
            pos_x.max(0),
            pos_y.max(0),
            win_w,
            win_h,
            None,
            None,
            hinst_param,
            Some(state_ptr as *const c_void),
        )
    };

    let Ok(hwnd) = hwnd else {
        unsafe {
            let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinst_param);
        }
        return ElevationAdviceResult {
            relaunch_admin: false,
            skip_next_time: false,
        };
    };

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if !IsDialogMessageW(hwnd, &msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        let _ = UnregisterClassW(PCWSTR(class_name.as_ptr()), hinst_param);
    }

    state.result
}

unsafe extern "system" fn elevation_dlg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_CREATE => {
            let cs = &*(lparam.0 as *const CREATESTRUCTW);
            let state_ptr = cs.lpCreateParams as *mut DialogState;
            windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
                state_ptr as isize,
            );
            if !state_ptr.is_null() {
                build_dialog_controls(hwnd, cs.hInstance, &mut *state_ptr);
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
            ) as *mut DialogState;
            if ptr.is_null() {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }
            let st = &mut *ptr;
            let ctrl_id = (wparam.0 & 0xFFFF) as i32;
            match ctrl_id {
                ID_BTN_RELAUNCH => {
                    st.result.relaunch_admin = true;
                    st.result.skip_next_time = is_checkbox_checked(st.chk_skip);
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                ID_BTN_CONTINUE | IDCANCEL_ID => {
                    st.result.relaunch_admin = false;
                    st.result.skip_next_time = is_checkbox_checked(st.chk_skip);
                    let _ = DestroyWindow(hwnd);
                    LRESULT(0)
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        WM_CLOSE => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
            ) as *mut DialogState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                st.result.relaunch_admin = false;
                st.result.skip_next_time = is_checkbox_checked(st.chk_skip);
            }
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                GWLP_USERDATA,
            ) as *mut DialogState;
            if !ptr.is_null() {
                let st = &mut *ptr;
                if !st.font_title.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(st.font_title.0));
                    st.font_title = HFONT::default();
                }
                if !st.font_body.0.is_null() {
                    let _ = DeleteObject(HGDIOBJ(st.font_body.0));
                    st.font_body = HFONT::default();
                }
            }
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn is_checkbox_checked(chk: HWND) -> bool {
    if chk.0.is_null() {
        return false;
    }
    SendMessageW(chk, BM_GETCHECK_MSG, WPARAM(0), LPARAM(0)).0 as usize == BST_CHECKED_VAL
}

unsafe fn build_dialog_controls(hwnd: HWND, hinst: HINSTANCE, st: &mut DialogState) {
    let dpi = st.dpi;
    let face = to_wide("Segoe UI");
    st.font_title = CreateFontW(
        -((11 * dpi as i32) / 72),
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        PCWSTR(face.as_ptr()),
    );
    st.font_body = CreateFontW(
        -((9 * dpi as i32) / 72),
        0,
        0,
        0,
        400,
        0,
        0,
        0,
        1,
        0,
        0,
        5,
        0,
        PCWSTR(face.as_ptr()),
    );

    let cls_static = to_wide("STATIC");
    let cls_button = to_wide("BUTTON");

    // Icono de escudo UAC o advertencia
    let icon_hwnd = CreateWindowExW(
        Default::default(),
        PCWSTR(cls_static.as_ptr()),
        PCWSTR::null(),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_ICON),
        scale(18, dpi),
        scale(18, dpi),
        scale(32, dpi),
        scale(32, dpi),
        hwnd,
        None,
        hinst,
        None,
    );
    if let Ok(ic) = icon_hwnd {
        let hicon = LoadIconW(None, IDI_SHIELD)
            .or_else(|_| LoadIconW(None, IDI_WARNING))
            .unwrap_or_default();
        let _ = SendMessageW(ic, STM_SETICON_MSG, WPARAM(hicon.0 as usize), LPARAM(0));
    }

    let heading = to_wide("SansiHUD se está ejecutando sin permisos elevados");
    if let Ok(h_title) = CreateWindowExW(
        Default::default(),
        PCWSTR(cls_static.as_ptr()),
        PCWSTR(heading.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT),
        scale(62, dpi),
        scale(18, dpi),
        scale(440, dpi),
        scale(24, dpi),
        hwnd,
        None,
        hinst,
        None,
    ) {
        let _ = SendMessageW(h_title, WM_SETFONT, WPARAM(st.font_title.0 as usize), LPARAM(1));
    }

    let body = to_wide(
        "Para leer la temperatura nativa de la CPU (PawnIO) y capturar FPS por ETW de forma directa, se recomienda ejecutar la aplicación como Administrador.\r\n\r\n\
        Consejo: Haz clic derecho sobre sansihud.exe y elige \"Ejecutar como administrador\", o abre Propiedades → Compatibilidad y marca \"Ejecutar este programa como administrador\" para que siempre inicie con permisos elevados.",
    );
    if let Ok(h_body) = CreateWindowExW(
        Default::default(),
        PCWSTR(cls_static.as_ptr()),
        PCWSTR(body.as_ptr()),
        WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_LEFT),
        scale(62, dpi),
        scale(48, dpi),
        scale(440, dpi),
        scale(138, dpi),
        hwnd,
        None,
        hinst,
        None,
    ) {
        let _ = SendMessageW(h_body, WM_SETFONT, WPARAM(st.font_body.0 as usize), LPARAM(1));
    }

    let chk_label = to_wide("Omitir este mensaje para la siguiente vez");
    if let Ok(h_chk) = CreateWindowExW(
        Default::default(),
        PCWSTR(cls_button.as_ptr()),
        PCWSTR(chk_label.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
        scale(62, dpi),
        scale(194, dpi),
        scale(360, dpi),
        scale(24, dpi),
        hwnd,
        windows::Win32::UI::WindowsAndMessaging::HMENU(ID_CHK_SKIP as isize as *mut c_void),
        hinst,
        None,
    ) {
        let _ = SendMessageW(h_chk, WM_SETFONT, WPARAM(st.font_body.0 as usize), LPARAM(1));
        st.chk_skip = h_chk;
    }

    let btn_admin_label = to_wide("Ejecutar como administrador");
    if let Ok(h_btn_admin) = CreateWindowExW(
        Default::default(),
        PCWSTR(cls_button.as_ptr()),
        PCWSTR(btn_admin_label.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_DEFPUSHBUTTON as u32),
        scale(152, dpi),
        scale(234, dpi),
        scale(200, dpi),
        scale(32, dpi),
        hwnd,
        windows::Win32::UI::WindowsAndMessaging::HMENU(ID_BTN_RELAUNCH as isize as *mut c_void),
        hinst,
        None,
    ) {
        let _ = SendMessageW(h_btn_admin, WM_SETFONT, WPARAM(st.font_body.0 as usize), LPARAM(1));
        let _ = SendMessageW(h_btn_admin, BCM_SETSHIELD_MSG, WPARAM(0), LPARAM(1));
    }

    let btn_cont_label = to_wide("Continuar así");
    if let Ok(h_btn_cont) = CreateWindowExW(
        Default::default(),
        PCWSTR(cls_button.as_ptr()),
        PCWSTR(btn_cont_label.as_ptr()),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_PUSHBUTTON as u32),
        scale(362, dpi),
        scale(234, dpi),
        scale(140, dpi),
        scale(32, dpi),
        hwnd,
        windows::Win32::UI::WindowsAndMessaging::HMENU(ID_BTN_CONTINUE as isize as *mut c_void),
        hinst,
        None,
    ) {
        let _ = SendMessageW(h_btn_cont, WM_SETFONT, WPARAM(st.font_body.0 as usize), LPARAM(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_win32_arguments_safely() {
        assert_eq!(quote_win32_arg("--open"), "--open");
        assert_eq!(
            quote_win32_arg("C:\\Program Files\\SansiHUD\\config.json"),
            "\"C:\\Program Files\\SansiHUD\\config.json\""
        );
        assert_eq!(quote_win32_arg("a\"b"), "\"a\\\"b\"");
    }
}
