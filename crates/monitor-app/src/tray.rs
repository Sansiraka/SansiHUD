use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    ShellExecuteW, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
    NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, KillTimer, LoadIconW,
    MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetTimer, TrackPopupMenu, IDI_APPLICATION, MB_ICONERROR, MB_ICONWARNING,
    MB_OK, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, MSGFLT_ALLOW, SW_SHOWNORMAL,
    TPM_BOTTOMALIGN, TPM_LEFTALIGN, WM_APP, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};

const WM_TRAY_CALLBACK: u32 = WM_APP + 10;
const WM_TRAY_QUIT: u32 = WM_APP + 11;
const TIMER_RETRY_ADD: usize = 1;
const MAX_ADD_RETRIES: u32 = 20;

const MENU_OPEN_WEB: usize = 1001;
const MENU_TOGGLE_OVERLAY: usize = 1002;
const MENU_TOGGLE_GAMES_ONLY: usize = 1003;
const MENU_CYCLE_SCENE: usize = 1004;
const MENU_TOGGLE_AUTOSTART: usize = 1005;
const MENU_RELAUNCH_ADMIN: usize = 1006;
const MENU_EXIT: usize = 1007;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ToggleOverlay,
    ToggleOnlyInGames,
    CycleScene,
    ToggleAutostart,
    RelaunchAsAdmin,
    Exit,
}

pub struct TrayHandle {
    hwnd_raw: usize,
    rx: Receiver<TrayAction>,
    thread: Option<JoinHandle<()>>,
}

impl TrayHandle {
    pub fn spawn(web_url: String) -> Option<Self> {
        let (tx, rx) = mpsc::channel();
        let (hwnd_tx, hwnd_rx) = mpsc::channel();

        let thread = thread::Builder::new()
            .name("sansihud-tray".to_string())
            .spawn(move || run_tray_loop(web_url, tx, hwnd_tx))
            .ok()?;

        let hwnd_raw = hwnd_rx.recv().ok()??;
        Some(Self {
            hwnd_raw,
            rx,
            thread: Some(thread),
        })
    }

    pub fn poll_action(&self) -> Option<TrayAction> {
        self.rx.try_recv().ok()
    }
}

impl Drop for TrayHandle {
    fn drop(&mut self) {
        let hwnd = HWND(self.hwnd_raw as *mut std::ffi::c_void);
        if !hwnd.0.is_null() {
            unsafe {
                let _ = PostMessageW(hwnd, WM_TRAY_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct TrayData {
    web_url: String,
    tx: Sender<TrayAction>,
    nid: NOTIFYICONDATAW,
    wm_taskbar_created: u32,
    retries_left: u32,
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn run_tray_loop(web_url: String, tx: Sender<TrayAction>, hwnd_tx: Sender<Option<usize>>) {
    let class_name = to_wide("SansiHUDTrayClass");
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into() };

    let wc = WNDCLASSW {
        lpfnWndProc: Some(tray_wnd_proc),
        hInstance: hinst,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(class_name.as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            hinst,
            None,
        )
    }) else {
        let _ = hwnd_tx.send(None);
        return;
    };

    let custom_icon = unsafe { LoadIconW(hinst, PCWSTR(1usize as *const u16)) }.ok();
    let app_icon = custom_icon
        .or_else(|| unsafe { LoadIconW(None, IDI_APPLICATION) }.ok())
        .unwrap_or_default();

    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY_CALLBACK,
        hIcon: app_icon,
        ..Default::default()
    };
    let tip = format!("SansiHUD — Editor: {web_url}");
    let tip_u16: Vec<u16> = tip.encode_utf16().take(127).collect();
    nid.szTip[..tip_u16.len()].copy_from_slice(&tip_u16);

    let taskbar_msg_name = to_wide("TaskbarCreated");
    let wm_taskbar_created = unsafe { RegisterWindowMessageW(PCWSTR(taskbar_msg_name.as_ptr())) };
    if wm_taskbar_created != 0 {
        unsafe {
            let _ = ChangeWindowMessageFilterEx(hwnd, wm_taskbar_created, MSGFLT_ALLOW, None);
        }
    }

    let added = unsafe { Shell_NotifyIconW(NIM_ADD, &nid).as_bool() };

    let data_ptr = Box::into_raw(Box::new(TrayData {
        web_url: web_url.clone(),
        tx,
        nid,
        wm_taskbar_created,
        retries_left: if added { 0 } else { MAX_ADD_RETRIES },
    }));
    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            data_ptr as isize,
        );
        if !added {
            let _ = SetTimer(hwnd, TIMER_RETRY_ADD, 1000, None);
        }
    }

    let _ = hwnd_tx.send(Some(hwnd.0 as usize));

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
        let data = Box::from_raw(data_ptr);
        let _ = Shell_NotifyIconW(NIM_DELETE, &data.nid);
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
        hwnd,
        windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
    ) as *mut TrayData;

    if !ptr.is_null() {
        let data = &mut *ptr;
        if data.wm_taskbar_created != 0 && msg == data.wm_taskbar_created {
            let _ = Shell_NotifyIconW(NIM_ADD, &data.nid);
            return LRESULT(0);
        }
    }

    match msg {
        WM_TIMER if !ptr.is_null() && wparam.0 == TIMER_RETRY_ADD => {
            let data = &mut *ptr;
            if Shell_NotifyIconW(NIM_ADD, &data.nid).as_bool() || data.retries_left == 0 {
                data.retries_left = 0;
                let _ = KillTimer(hwnd, TIMER_RETRY_ADD);
            } else {
                data.retries_left -= 1;
            }
            LRESULT(0)
        }
        WM_TRAY_CALLBACK if !ptr.is_null() => {
            let data = &*ptr;
            let event = lparam.0 as u32;
            if event == WM_LBUTTONDBLCLK {
                open_url_in_browser(&data.web_url);
            } else if event == WM_RBUTTONUP {
                show_context_menu(hwnd, &data.web_url);
            }
            LRESULT(0)
        }
        WM_COMMAND if !ptr.is_null() => {
            let data = &*ptr;
            match wparam.0 & 0xFFFF {
                MENU_OPEN_WEB => open_url_in_browser(&data.web_url),
                MENU_TOGGLE_OVERLAY => {
                    let _ = data.tx.send(TrayAction::ToggleOverlay);
                }
                MENU_TOGGLE_GAMES_ONLY => {
                    let _ = data.tx.send(TrayAction::ToggleOnlyInGames);
                }
                MENU_CYCLE_SCENE => {
                    let _ = data.tx.send(TrayAction::CycleScene);
                }
                MENU_TOGGLE_AUTOSTART => {
                    let _ = data.tx.send(TrayAction::ToggleAutostart);
                }
                MENU_RELAUNCH_ADMIN => {
                    let _ = data.tx.send(TrayAction::RelaunchAsAdmin);
                }
                MENU_EXIT => {
                    let _ = data.tx.send(TrayAction::Exit);
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TRAY_QUIT => {
            let _ = KillTimer(hwnd, TIMER_RETRY_ADD);
            let _ = DestroyWindow(hwnd);
            LRESULT(0)
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_context_menu(hwnd: HWND, web_url: &str) {
    let Ok(menu) = CreatePopupMenu() else {
        return;
    };
    let label_open = to_wide(&format!("Abrir Editor Web ({web_url})"));
    let label_toggle = to_wide("Mostrar / Ocultar Overlay (F9)");
    let label_games_only = to_wide("Alternar: Solo mostrar en juegos");
    let label_cycle = to_wide("Cambiar Escena (F10)");
    let label_autostart = to_wide("Iniciar al iniciar sesión en Windows");
    let label_elevate = to_wide("Reiniciar como Administrador");
    let label_exit = to_wide("Salir de SansiHUD");

    let autostart_flag = if crate::autostart::is_enabled() {
        MF_STRING | MF_CHECKED
    } else {
        MF_STRING | MF_UNCHECKED
    };

    let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN_WEB, PCWSTR(label_open.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_OVERLAY, PCWSTR(label_toggle.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_TOGGLE_GAMES_ONLY, PCWSTR(label_games_only.as_ptr()));
    let _ = AppendMenuW(menu, MF_STRING, MENU_CYCLE_SCENE, PCWSTR(label_cycle.as_ptr()));
    let _ = AppendMenuW(menu, autostart_flag, MENU_TOGGLE_AUTOSTART, PCWSTR(label_autostart.as_ptr()));
    if !crate::elevation::is_elevated() {
        let _ = AppendMenuW(menu, MF_STRING, MENU_RELAUNCH_ADMIN, PCWSTR(label_elevate.as_ptr()));
    }
    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, PCWSTR(label_exit.as_ptr()));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let _ = TrackPopupMenu(menu, TPM_LEFTALIGN | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
    let _ = DestroyMenu(menu);
}

pub fn show_warning_message(title: &str, message: &str) {
    let title_w = to_wide(title);
    let msg_w = to_wide(message);
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(msg_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            MB_OK | MB_ICONWARNING,
        );
    }
}

pub fn show_error_message(title: &str, message: &str) {
    let title_w = to_wide(title);
    let msg_w = to_wide(message);
    unsafe {
        let _ = MessageBoxW(
            None,
            PCWSTR(msg_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub fn open_url_in_browser(url: &str) {
    let url_w = to_wide(url);
    let verb_w = to_wide("open");
    unsafe {
        let _ = ShellExecuteW(
            None,
            PCWSTR(verb_w.as_ptr()),
            PCWSTR(url_w.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
