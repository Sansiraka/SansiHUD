use crate::ipc_writer::SharedFramePublisher;
use crate::renderer::SceneD2DRenderer;
use monitor_core::{SceneProfile, TelemetrySnapshot};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use tracing::{info, warn};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{AC_SRC_ALPHA, AC_SRC_OVER, BLENDFUNCTION};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT,
    VK_DELETE, VK_END, VK_F1, VK_F10, VK_F11, VK_F12, VK_F2, VK_F3, VK_F4, VK_F5, VK_F6, VK_F7,
    VK_F8, VK_F9, VK_HOME, VK_INSERT, VK_NEXT, VK_PRIOR, VK_SPACE, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
    GetSystemMetrics, PostMessageW, PostQuitMessage, RegisterClassW, SetWindowPos, ShowWindow,
    TranslateMessage, UpdateLayeredWindow, HWND_TOPMOST, MSG, SM_CXSCREEN, SM_CYSCREEN,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP,
    WM_DESTROY, WM_HOTKEY, WNDCLASSW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};

const WM_APP_REFRESH: u32 = WM_APP + 1;
const WM_APP_SHUTDOWN: u32 = WM_APP + 2;
const WM_APP_UPDATE_HOTKEYS: u32 = WM_APP + 3;
const HOTKEY_TOGGLE_ID: i32 = 1;
const HOTKEY_CYCLE_ID: i32 = 2;

#[derive(Debug, Clone)]
pub enum OverlayCommand {
    UpdateFrame {
        scene: SceneProfile,
        telemetry: TelemetrySnapshot,
        visible: bool,
        ipc_only: bool,
    },
    UpdateHotkeys {
        toggle_hotkey: String,
        cycle_hotkey: String,
    },
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    ToggleVisibility,
    CycleScene,
}

struct OverlaySharedState {
    scene: SceneProfile,
    telemetry: TelemetrySnapshot,
    visible: bool,
    ipc_only: bool,
    toggle_hotkey: String,
    cycle_hotkey: String,
    hotkey_warning: Option<String>,
}

struct WindowUserData {
    state: Arc<Mutex<OverlaySharedState>>,
    renderer: SceneD2DRenderer,
    ipc_pub: Option<SharedFramePublisher>,
    hotkey_tx: Sender<HotkeyEvent>,
}

pub struct OverlayHandle {
    hwnd_raw: usize,
    state: Arc<Mutex<OverlaySharedState>>,
    thread: Option<JoinHandle<()>>,
    hotkey_rx: mpsc::Receiver<HotkeyEvent>,
}

impl OverlayHandle {
    pub fn spawn(
        initial_scene: SceneProfile,
        initial_visible: bool,
        toggle_hotkey: &str,
        cycle_hotkey: &str,
    ) -> Result<Self, String> {
        let state = Arc::new(Mutex::new(OverlaySharedState {
            scene: initial_scene,
            telemetry: TelemetrySnapshot::default(),
            visible: initial_visible,
            ipc_only: false,
            toggle_hotkey: toggle_hotkey.to_string(),
            cycle_hotkey: cycle_hotkey.to_string(),
            hotkey_warning: None,
        }));
        let state_clone = Arc::clone(&state);
        let (ready_tx, ready_rx) = mpsc::channel::<Result<usize, String>>();
        let (hotkey_tx, hotkey_rx) = mpsc::channel::<HotkeyEvent>();

        let thread = thread::Builder::new()
            .name("sansihud-overlay".to_string())
            .spawn(move || run_overlay_thread(state_clone, hotkey_tx, ready_tx))
            .map_err(|e| format!("No se pudo lanzar hilo overlay: {e}"))?;

        let hwnd_raw = ready_rx
            .recv()
            .map_err(|e| format!("Overlay thread terminó inesperadamente: {e}"))??;

        Ok(Self {
            hwnd_raw,
            state,
            thread: Some(thread),
            hotkey_rx,
        })
    }

    pub fn poll_hotkey(&self) -> Option<HotkeyEvent> {
        self.hotkey_rx.try_recv().ok()
    }

    pub fn hotkey_warning(&self) -> Option<String> {
        self.state.lock().ok().and_then(|s| s.hotkey_warning.clone())
    }

    pub fn send(&self, cmd: OverlayCommand) {
        let hwnd = HWND(self.hwnd_raw as *mut std::ffi::c_void);
        if hwnd.0.is_null() {
            return;
        }
        match cmd {
            OverlayCommand::UpdateFrame {
                scene,
                telemetry,
                visible,
                ipc_only,
            } => {
                if let Ok(mut st) = self.state.lock() {
                    st.scene = scene;
                    st.telemetry = telemetry;
                    st.visible = visible;
                    st.ipc_only = ipc_only;
                }
                unsafe {
                    let _ = PostMessageW(hwnd, WM_APP_REFRESH, WPARAM(0), LPARAM(0));
                }
            }
            OverlayCommand::UpdateHotkeys {
                toggle_hotkey,
                cycle_hotkey,
            } => {
                if let Ok(mut st) = self.state.lock() {
                    st.toggle_hotkey = toggle_hotkey;
                    st.cycle_hotkey = cycle_hotkey;
                }
                unsafe {
                    let _ = PostMessageW(hwnd, WM_APP_UPDATE_HOTKEYS, WPARAM(0), LPARAM(0));
                }
            }
            OverlayCommand::Shutdown => unsafe {
                let _ = PostMessageW(hwnd, WM_APP_SHUTDOWN, WPARAM(0), LPARAM(0));
            },
        }
    }
}

impl Drop for OverlayHandle {
    fn drop(&mut self) {
        self.send(OverlayCommand::Shutdown);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

fn run_overlay_thread(
    state: Arc<Mutex<OverlaySharedState>>,
    hotkey_tx: Sender<HotkeyEvent>,
    ready_tx: mpsc::Sender<Result<usize, String>>,
) {
    let init_scene = state
        .lock()
        .map(|s| (s.scene.width, s.scene.height, s.visible))
        .unwrap_or((320, 200, true));

    let renderer = match SceneD2DRenderer::new(init_scene.0, init_scene.1) {
        Ok(r) => r,
        Err(e) => {
            let _ = ready_tx.send(Err(e));
            return;
        }
    };

    let ipc_pub = SharedFramePublisher::try_new();
    let user_data = Box::new(WindowUserData {
        state,
        renderer,
        ipc_pub,
        hotkey_tx,
    });
    let user_ptr = Box::into_raw(user_data);

    let class_name: Vec<u16> = "SansiHUDOverlayClass\0".encode_utf16().collect();
    let title: Vec<u16> = "SansiHUD Overlay\0".encode_utf16().collect();
    let hinst: HINSTANCE = unsafe { GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into() };

    let wc = WNDCLASSW {
        lpfnWndProc: Some(overlay_wnd_proc),
        hInstance: hinst,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe { RegisterClassW(&wc) };

    let ex_style = WS_EX_LAYERED
        | WS_EX_TRANSPARENT
        | WS_EX_TOPMOST
        | WS_EX_TOOLWINDOW
        | WS_EX_NOACTIVATE;

    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP,
            0,
            0,
            init_scene.0 as i32,
            init_scene.1 as i32,
            None,
            None,
            hinst,
            Some(user_ptr as *const std::ffi::c_void),
        )
    };

    let Ok(hwnd) = hwnd else {
        unsafe {
            drop(Box::from_raw(user_ptr));
        }
        let _ = ready_tx.send(Err("CreateWindowExW falló".to_string()));
        return;
    };

    unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW(
            hwnd,
            windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            user_ptr as isize,
        );
    }

    unsafe {
        register_configured_hotkeys(hwnd, &(*user_ptr).state);
    }

    unsafe {
        let _ = ShowWindow(hwnd, if init_scene.2 { SW_SHOWNOACTIVATE } else { SW_HIDE });
        let _ = PostMessageW(hwnd, WM_APP_REFRESH, WPARAM(0), LPARAM(0));
    }
    info!("Ventana overlay click-through iniciada");
    let _ = ready_tx.send(Ok(hwnd.0 as usize));

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
        let _ = UnregisterHotKey(hwnd, HOTKEY_CYCLE_ID);
        drop(Box::from_raw(user_ptr));
    }
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_APP_REFRESH => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            ) as *mut WindowUserData;
            if !ptr.is_null() {
                let data = &mut *ptr;
                paint_overlay(hwnd, data);
            }
            LRESULT(0)
        }
        WM_HOTKEY => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            ) as *mut WindowUserData;
            if !ptr.is_null() {
                let data = &*ptr;
                match wparam.0 as i32 {
                    HOTKEY_TOGGLE_ID => {
                        let _ = data.hotkey_tx.send(HotkeyEvent::ToggleVisibility);
                    }
                    HOTKEY_CYCLE_ID => {
                        let _ = data.hotkey_tx.send(HotkeyEvent::CycleScene);
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_APP_UPDATE_HOTKEYS => {
            let ptr = windows::Win32::UI::WindowsAndMessaging::GetWindowLongPtrW(
                hwnd,
                windows::Win32::UI::WindowsAndMessaging::GWLP_USERDATA,
            ) as *mut WindowUserData;
            if !ptr.is_null() {
                let data = &*ptr;
                register_configured_hotkeys(hwnd, &data.state);
            }
            LRESULT(0)
        }
        WM_APP_SHUTDOWN => {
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

unsafe fn paint_overlay(hwnd: HWND, data: &mut WindowUserData) {
    let Ok((scene, telemetry, visible, ipc_only)) = data
        .state
        .lock()
        .map(|s| (s.scene.clone(), s.telemetry.clone(), s.visible, s.ipc_only))
    else {
        return;
    };

    if !visible {
        let _ = ShowWindow(hwnd, SW_HIDE);
        if let Some(pub_ipc) = &mut data.ipc_pub {
            pub_ipc.publish(&scene, false, &[]);
        }
        return;
    }

    if data.renderer.render(&scene, &telemetry).is_err() {
        return;
    }

    if let Some(pub_ipc) = &mut data.ipc_pub {
        pub_ipc.publish(&scene, true, data.renderer.pixel_bytes());
    }

    if ipc_only {
        let _ = ShowWindow(hwnd, SW_HIDE);
        return;
    }

    let (mon_left, mon_top, screen_w, screen_h) = if telemetry.monitor_width > 0 && telemetry.monitor_height > 0 {
        (
            telemetry.active_monitor_left,
            telemetry.active_monitor_top,
            telemetry.monitor_width as i32,
            telemetry.monitor_height as i32,
        )
    } else {
        (
            0,
            0,
            GetSystemMetrics(SM_CXSCREEN).max(640),
            GetSystemMetrics(SM_CYSCREEN).max(480),
        )
    };
    let (px, py) = scene.compute_screen_position(screen_w, screen_h);
    let (w, h) = data.renderer.size();

    let dst_pos = POINT {
        x: mon_left + px,
        y: mon_top + py,
    };
    let size = SIZE {
        cx: w as i32,
        cy: h as i32,
    };
    let src_pos = POINT { x: 0, y: 0 };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };

    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    let _ = SetWindowPos(
        hwnd,
        HWND_TOPMOST,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
    if let Err(e) = UpdateLayeredWindow(
        hwnd,
        None,
        Some(&dst_pos),
        Some(&size),
        data.renderer.mem_dc(),
        Some(&src_pos),
        None,
        Some(&blend),
        ULW_ALPHA,
    ) {
        warn!("UpdateLayeredWindow falló: {e}");
    }
}

unsafe fn register_configured_hotkeys(hwnd: HWND, state: &Arc<Mutex<OverlaySharedState>>) {
    let _ = UnregisterHotKey(hwnd, HOTKEY_TOGGLE_ID);
    let _ = UnregisterHotKey(hwnd, HOTKEY_CYCLE_ID);

    let Ok((toggle_spec, cycle_spec)) = state
        .lock()
        .map(|s| (s.toggle_hotkey.clone(), s.cycle_hotkey.clone()))
    else {
        return;
    };

    let mut warnings = Vec::new();

    for (id, label, spec) in [
        (HOTKEY_TOGGLE_ID, "mostrar/ocultar", toggle_spec.trim()),
        (HOTKEY_CYCLE_ID, "cambiar escena", cycle_spec.trim()),
    ] {
        if spec.is_empty() {
            continue;
        }
        match parse_hotkey(spec) {
            Some((mods, vk)) => {
                if RegisterHotKey(hwnd, id, mods, vk).is_err() {
                    let msg = format!("Atajo '{spec}' ({label}) ocupado o no disponible.");
                    warn!("{msg}");
                    warnings.push(msg);
                }
            }
            None => {
                let msg = format!("Atajo '{spec}' ({label}) no reconocido.");
                warn!("{msg}");
                warnings.push(msg);
            }
        }
    }

    if let Ok(mut st) = state.lock() {
        st.hotkey_warning = if warnings.is_empty() {
            None
        } else {
            Some(warnings.join(" "))
        };
    }
}

fn parse_hotkey(spec: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let mut mods = HOT_KEY_MODIFIERS(0);
    let mut vk: Option<u32> = None;

    for part in spec.split('+').map(|s| s.trim().to_ascii_uppercase()) {
        match part.as_str() {
            "" => {}
            "ALT" => mods |= MOD_ALT,
            "CTRL" | "CONTROL" => mods |= MOD_CONTROL,
            "SHIFT" => mods |= MOD_SHIFT,
            "F1" => vk = Some(VK_F1.0 as u32),
            "F2" => vk = Some(VK_F2.0 as u32),
            "F3" => vk = Some(VK_F3.0 as u32),
            "F4" => vk = Some(VK_F4.0 as u32),
            "F5" => vk = Some(VK_F5.0 as u32),
            "F6" => vk = Some(VK_F6.0 as u32),
            "F7" => vk = Some(VK_F7.0 as u32),
            "F8" => vk = Some(VK_F8.0 as u32),
            "F9" => vk = Some(VK_F9.0 as u32),
            "F10" => vk = Some(VK_F10.0 as u32),
            "F11" => vk = Some(VK_F11.0 as u32),
            "F12" => vk = Some(VK_F12.0 as u32),
            "INSERT" | "INS" => vk = Some(VK_INSERT.0 as u32),
            "DELETE" | "DEL" => vk = Some(VK_DELETE.0 as u32),
            "HOME" => vk = Some(VK_HOME.0 as u32),
            "END" => vk = Some(VK_END.0 as u32),
            "PAGEUP" | "PGUP" => vk = Some(VK_PRIOR.0 as u32),
            "PAGEDOWN" | "PGDN" => vk = Some(VK_NEXT.0 as u32),
            "SPACE" => vk = Some(VK_SPACE.0 as u32),
            "TAB" => vk = Some(VK_TAB.0 as u32),
            s if s.len() == 1 => {
                let b = s.as_bytes()[0];
                if b.is_ascii_alphanumeric() {
                    vk = Some(b as u32);
                } else {
                    return None;
                }
            }
            _ => return None,
        }
    }

    vk.map(|code| (mods, code))
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::builtin_presets;
    use windows::Win32::Foundation::RECT;
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

    #[test]
    fn layered_overlay_window_becomes_visible_with_scene_bounds() {
        let scene = builtin_presets().into_iter().next().unwrap();
        let handle = OverlayHandle::spawn(scene.clone(), true, "F9", "F10").unwrap();
        let mut tel = TelemetrySnapshot::default();
        tel.fps = 120.0;
        tel.cpu_usage_pct = 37.0;
        tel.ram_used_mb = 12_000.0;

        handle.send(OverlayCommand::UpdateFrame {
            scene: scene.clone(),
            telemetry: tel.clone(),
            visible: true,
            ipc_only: false,
        });
        std::thread::sleep(std::time::Duration::from_millis(120));

        let hwnd = HWND(handle.hwnd_raw as *mut std::ffi::c_void);
        let mut rect = RECT::default();
        unsafe {
            assert!(IsWindowVisible(hwnd).as_bool(), "overlay HWND should be visible");
            GetWindowRect(hwnd, &mut rect).unwrap();
        }
        assert_eq!(rect.right - rect.left, scene.width as i32);
        assert_eq!(rect.bottom - rect.top, scene.height as i32);

        // Cuando el hook DX11 dibuja vía IPC, la ventana Win32 debe ocultarse para evitar doble dibujo.
        handle.send(OverlayCommand::UpdateFrame {
            scene,
            telemetry: tel,
            visible: true,
            ipc_only: true,
        });
        std::thread::sleep(std::time::Duration::from_millis(120));
        unsafe {
            assert!(!IsWindowVisible(hwnd).as_bool(), "overlay HWND should hide in ipc_only mode");
        }
    }

    #[test]
    fn parses_extended_hotkeys_and_rejects_invalid_tokens() {
        assert_eq!(parse_hotkey("F9"), Some((HOT_KEY_MODIFIERS(0), VK_F9.0 as u32)));
        assert_eq!(
            parse_hotkey("Ctrl+Shift+O"),
            Some((MOD_CONTROL | MOD_SHIFT, b'O' as u32))
        );
        assert_eq!(
            parse_hotkey("Alt+Insert"),
            Some((MOD_ALT, VK_INSERT.0 as u32))
        );
        assert_eq!(
            parse_hotkey("Ctrl+PageUp"),
            Some((MOD_CONTROL, VK_PRIOR.0 as u32))
        );
        assert!(parse_hotkey("Ctrl+TeclaInvalida").is_none());
        assert!(parse_hotkey("").is_none());
    }
}
