#![cfg_attr(all(not(debug_assertions), not(test)), windows_subsystem = "windows")]

mod attach;
mod autostart;
mod elevation;
mod logging;
mod tray;

use monitor_core::{AppConfig, AutoHookMode, CaptureMode, DisplayMode, GraphicsApi, TelemetrySnapshot};
use monitor_overlay::window::HotkeyEvent;
use monitor_overlay::{OverlayCommand, OverlayHandle};
use monitor_telemetry::{TelemetryCollector, TelemetryConfig};
use monitor_web::{
    serve_web_server, BackendActions, HookAttachResult, ProcessCandidate, SystemStatus,
    WebAppState,
};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, Notify};
use tracing::{error, info, warn};
use tray::{open_url_in_browser, TrayAction, TrayHandle};

struct CliArgs {
    port_override: Option<u16>,
    config_path: Option<PathBuf>,
    simulate: bool,
    headless: bool,
    open_browser: bool,
    attach_pid: Option<u32>,
}

fn parse_args() -> CliArgs {
    let mut args = std::env::args().skip(1);
    let mut out = CliArgs {
        port_override: None,
        config_path: None,
        simulate: false,
        headless: false,
        open_browser: false,
        attach_pid: None,
    };

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--simulate" => out.simulate = true,
            "--headless" => out.headless = true,
            "--open" => out.open_browser = true,
            "--port" => {
                if let Some(v) = args.next().and_then(|s| s.parse::<u16>().ok()) {
                    out.port_override = Some(v);
                }
            }
            "--config" => {
                if let Some(v) = args.next() {
                    out.config_path = Some(PathBuf::from(v));
                }
            }
            "--attach-pid" => {
                if let Some(v) = args.next().and_then(|s| s.parse::<u32>().ok()) {
                    out.attach_pid = Some(v);
                }
            }
            "--version" | "-V" => {
                println!("SansiHUD v{}", env!("CARGO_PKG_VERSION"));
                std::process::exit(0);
            }
            "--help" | "-h" => {
                println!(
                    "SansiHUD v{} — Monitor de rendimiento de bajo consumo\n\
                     Uso: sansihud [OPCIONES]\n\
                     \n\
                     Opciones:\n\
                       --open              Abre el editor web en tu navegador al iniciar\n\
                       --port <PUERTO>     Puerto HTTP/WS local (por defecto: 4848)\n\
                       --config <RUTA>     Ruta al archivo JSON de configuración/escenas\n\
                       --simulate          Simula telemetría (ideal para diseñar escenas sin juego)\n\
                       --headless          Ejecuta solo servidor web y telemetría (sin overlay Win32)\n\
                       --attach-pid <PID>  Carga el hook DX11 opt-in en un proceso específico\n\
                       --version, -V       Muestra la versión de la aplicación\n",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("Argumento desconocido ignorado: {other}");
            }
        }
    }
    out
}

fn default_config_path() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local).join("SansiHUD").join("config.json")
    } else {
        PathBuf::from("sansihud.config.json")
    }
}

fn current_system_status(
    hotkey_warning: Option<String>,
    adaptive_hint: Option<String>,
) -> SystemStatus {
    SystemStatus {
        is_elevated: elevation::is_elevated(),
        autostart_enabled: autostart::is_enabled(),
        autostart_mode: autostart::current_mode().as_str().to_string(),
        hotkey_warning,
        hook_dll_available: attach::is_hook_dll_available(),
        adaptive_hint,
    }
}

struct AppActions {
    config_path: PathBuf,
    redraw_notify: Arc<Notify>,
    relaunch_requested: Arc<AtomicBool>,
    hotkey_warning: Arc<RwLock<Option<String>>>,
    adaptive_hint: Arc<RwLock<Option<String>>>,
}

impl AppActions {
    fn read_hotkey_warning(&self) -> Option<String> {
        self.hotkey_warning.read().ok().and_then(|g| g.clone())
    }

    fn read_adaptive_hint(&self) -> Option<String> {
        self.adaptive_hint.read().ok().and_then(|g| g.clone())
    }
}

impl BackendActions for AppActions {
    fn save_config(&self, config: &AppConfig) {
        if let Err(e) = config.save(&self.config_path) {
            warn!("Error guardando configuración: {e}");
        }
    }

    fn request_overlay_redraw(&self) {
        self.redraw_notify.notify_one();
    }

    fn list_processes(&self) -> Vec<ProcessCandidate> {
        attach::enumerate_user_processes()
    }

    fn attach_dx11_hook(&self, pid: u32) -> HookAttachResult {
        attach::attach_dx11_hook_to_pid(pid)
    }

    fn system_status(&self) -> SystemStatus {
        current_system_status(self.read_hotkey_warning(), self.read_adaptive_hint())
    }

    fn set_autostart(&self, enabled: bool) -> Result<SystemStatus, String> {
        autostart::set_enabled(enabled)?;
        Ok(current_system_status(
            self.read_hotkey_warning(),
            self.read_adaptive_hint(),
        ))
    }

    fn request_relaunch_admin(&self) {
        self.relaunch_requested.store(true, Ordering::SeqCst);
        self.redraw_notify.notify_one();
    }
}

fn main() {
    elevation::enable_per_monitor_dpi();

    let cli = parse_args();
    let log_path = logging::init_logging(cli.headless);
    if let Some(lp) = &log_path {
        info!("SansiHUD v{} iniciado. Log: {}", env!("CARGO_PKG_VERSION"), lp.display());
    }

    let config_path = cli.config_path.unwrap_or_else(default_config_path);
    let mut config = match AppConfig::load_or_create(&config_path) {
        Ok(c) => c,
        Err(e) => {
            warn!("{e}. Usando configuración por defecto.");
            AppConfig::default()
        }
    };
    if let Some(p) = cli.port_override {
        config.web_port = p;
    }

    let mut single_instance = if !cli.headless && cli.attach_pid.is_none() {
        match acquire_single_instance() {
            SingleInstanceResult::Primary(guard) => Some(guard),
            SingleInstanceResult::AlreadyRunning => {
                let url = format!("http://127.0.0.1:{}", config.web_port);
                info!("SansiHUD ya está activo; abriendo {url}");
                open_url_in_browser(&url);
                return;
            }
        }
    } else {
        None
    };

    autostart::sync_on_startup();

    if !elevation::is_elevated() {
        warn!(
            "SansiHUD ejecutándose sin permisos elevados (Administrador). \
             PawnIO CPU °C y ETW pueden requerir elevación."
        );
        if !cli.headless && cli.attach_pid.is_none() && !config.skip_elevation_prompt {
            let advice = elevation::show_elevation_advice_dialog();
            if advice.skip_next_time {
                config.skip_elevation_prompt = true;
                if let Err(e) = config.save(&config_path) {
                    warn!("Error guardando preferencia de aviso: {e}");
                }
            }
            if advice.relaunch_admin {
                drop(single_instance.take());
                match elevation::relaunch_as_admin() {
                    Ok(()) => return,
                    Err(msg) => {
                        warn!("{msg}");
                        match acquire_single_instance() {
                            SingleInstanceResult::Primary(g) => single_instance = Some(g),
                            SingleInstanceResult::AlreadyRunning => return,
                        }
                    }
                }
            }
        }
    }

    info!("Configuración cargada desde {}", config_path.display());

    if let Some(pid) = cli.attach_pid {
        let res = attach::attach_dx11_hook_to_pid(pid);
        if res.ok {
            info!("{}", res.message);
        } else {
            warn!("{}", res.message);
        }
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("sansihud-rt")
        .enable_all()
        .build()
        .expect("No se pudo iniciar Tokio runtime");

    let redraw_notify = Arc::new(Notify::new());
    let relaunch_requested = Arc::new(AtomicBool::new(false));
    let hotkey_warning: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
    let adaptive_hint: Arc<RwLock<Option<String>>> = Arc::new(RwLock::new(None));
    let (ws_tx, _) = broadcast::channel::<String>(32);

    let actions = Arc::new(AppActions {
        config_path: config_path.clone(),
        redraw_notify: Arc::clone(&redraw_notify),
        relaunch_requested: Arc::clone(&relaunch_requested),
        hotkey_warning: Arc::clone(&hotkey_warning),
        adaptive_hint: Arc::clone(&adaptive_hint),
    });

    let web_state = Arc::new(WebAppState {
        config: RwLock::new(config.clone()),
        telemetry: RwLock::new(TelemetrySnapshot::default()),
        ws_tx,
        ws_clients: Default::default(),
        actions,
    });

    let port = config.web_port;
    let web_url = format!("http://127.0.0.1:{port}");
    let web_state_srv = Arc::clone(&web_state);
    let headless_srv = cli.headless;
    let log_path_srv = log_path.clone();
    rt.spawn(async move {
        if let Err(e) = serve_web_server(port, web_state_srv).await {
            error!("{e}");
            if !headless_srv {
                let log_hint = log_path_srv
                    .as_ref()
                    .map(|p| format!("\n\nRegistro: {}", p.display()))
                    .unwrap_or_default();
                tray::show_error_message(
                    "SansiHUD — Error al iniciar servidor web",
                    &format!(
                        "No se pudo abrir el editor local en http://127.0.0.1:{port}.\n\n\
                         Detalle: {e}\n\n\
                         Comprueba si otra aplicación está usando ese puerto o inicia con `--port <PUERTO>`.{log_hint}"
                    ),
                );
            }
        }
    });

    let overlay = if cli.headless {
        None
    } else {
        match OverlayHandle::spawn(
            config.active_scene().clone(),
            config.overlay_visible,
            &config.toggle_hotkey,
            &config.cycle_scene_hotkey,
        ) {
            Ok(h) => Some(h),
            Err(e) => {
                warn!("No se pudo crear ventana overlay: {e}");
                None
            }
        }
    };

    let tray = if cli.headless {
        None
    } else {
        TrayHandle::spawn(web_url.clone())
    };

    if cli.open_browser {
        open_url_in_browser(&web_url);
    }

    info!("SansiHUD en ejecución. Editor local: {web_url} | Vista OBS: {web_url}/obs");

    let running = Arc::new(AtomicBool::new(true));
    let running_ctrlc = Arc::clone(&running);
    rt.spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            running_ctrlc.store(false, Ordering::SeqCst);
        }
    });

    let mut collector = TelemetryCollector::new(TelemetryConfig {
        capture_mode: config.capture_mode,
        simulate: cli.simulate,
    });

    let mut last_sample = Instant::now() - Duration::from_secs(1);
    let mut latest_snap = TelemetrySnapshot::default();
    let mut active_toggle_hk = config.toggle_hotkey.clone();
    let mut active_cycle_hk = config.cycle_scene_hotkey.clone();
    let mut last_hk_warning: Option<String> = None;
    let mut fse_pid: u32 = 0;
    let mut fse_since: Option<Instant> = None;
    let mut attempted_hook_pids: HashSet<u32> = HashSet::new();
    let mut last_adaptive_hint: Option<String> = None;
    let mut last_auto_hook_msg: Option<(u32, String)> = None;
    let hook_dll_avail = attach::is_hook_dll_available();

    while running.load(Ordering::Relaxed) {
        if let Some(ov) = &overlay {
            while let Some(ev) = ov.poll_hotkey() {
                handle_hotkey(ev, &web_state, &config_path);
            }
            let cur_warn = ov.hotkey_warning();
            if cur_warn != last_hk_warning {
                last_hk_warning = cur_warn.clone();
                if let Ok(mut hw) = hotkey_warning.write() {
                    *hw = cur_warn.clone();
                }
                web_state.broadcast_system_status(&current_system_status(
                    cur_warn,
                    last_adaptive_hint.clone(),
                ));
            }
        }
        if let Some(tr) = &tray {
            while let Some(act) = tr.poll_action() {
                match act {
                    TrayAction::ToggleOverlay => {
                        handle_hotkey(HotkeyEvent::ToggleVisibility, &web_state, &config_path)
                    }
                    TrayAction::ToggleOnlyInGames => {
                        toggle_only_in_games(&web_state, &config_path)
                    }
                    TrayAction::CycleScene => {
                        handle_hotkey(HotkeyEvent::CycleScene, &web_state, &config_path)
                    }
                    TrayAction::ToggleAutostart => {
                        let next = !autostart::is_enabled();
                        match autostart::set_enabled(next) {
                            Ok(mode) => {
                                info!("Inicio automático con Windows: {:?}", mode);
                                web_state.broadcast_system_status(&current_system_status(
                                    last_hk_warning.clone(),
                                    last_adaptive_hint.clone(),
                                ));
                            }
                            Err(e) => {
                                warn!("{e}");
                                tray::show_warning_message("SansiHUD — Inicio con Windows", &e);
                            }
                        }
                    }
                    TrayAction::RelaunchAsAdmin => {
                        relaunch_requested.store(true, Ordering::SeqCst);
                    }
                    TrayAction::Exit => running.store(false, Ordering::SeqCst),
                }
            }
        }

        if relaunch_requested.swap(false, Ordering::SeqCst) {
            drop(single_instance.take());
            match elevation::relaunch_as_admin() {
                Ok(()) => {
                    running.store(false, Ordering::SeqCst);
                    break;
                }
                Err(e) => {
                    warn!("{e}");
                    match acquire_single_instance() {
                        SingleInstanceResult::Primary(g) => single_instance = Some(g),
                        SingleInstanceResult::AlreadyRunning => {
                            running.store(false, Ordering::SeqCst);
                            break;
                        }
                    }
                }
            }
        }

        if !running.load(Ordering::Relaxed) {
            break;
        }

        let current_cfg = web_state.config.read().map(|g| g.clone()).unwrap_or_default();
        if current_cfg.toggle_hotkey != active_toggle_hk
            || current_cfg.cycle_scene_hotkey != active_cycle_hk
        {
            active_toggle_hk = current_cfg.toggle_hotkey.clone();
            active_cycle_hk = current_cfg.cycle_scene_hotkey.clone();
            if let Some(ov) = &overlay {
                ov.send(OverlayCommand::UpdateHotkeys {
                    toggle_hotkey: active_toggle_hk.clone(),
                    cycle_hotkey: active_cycle_hk.clone(),
                });
            }
        }
        collector.set_capture_mode(current_cfg.capture_mode);
        collector.set_custom_games(current_cfg.custom_games.clone());
        collector.set_excluded_apps(current_cfg.excluded_apps.clone());
        collector.set_target_monitor(current_cfg.target_monitor.clone());
        let active_scene = current_cfg.active_scene().clone();
        let interval = Duration::from_millis((1000 / active_scene.refresh_hz.max(1)) as u64);

        let need_redraw = rt.block_on(async {
            let elapsed = last_sample.elapsed();
            if elapsed >= interval {
                return false;
            }
            tokio::select! {
                _ = redraw_notify.notified() => true,
                _ = tokio::time::sleep(interval - elapsed) => false,
            }
        });

        if !running.load(Ordering::Relaxed) {
            break;
        }

        if last_sample.elapsed() >= interval || !need_redraw {
            latest_snap = collector.sample();
            web_state.broadcast_telemetry(&latest_snap);
            last_sample = Instant::now();
        }

        if let Some(ov) = &overlay {
            let cfg_now = web_state.config.read().map(|g| g.clone()).unwrap_or_default();
            let is_excluded = monitor_core::matches_exe_list(
                &cfg_now.excluded_apps,
                &latest_snap.active_process,
            );

            // Seguimiento de Pantalla Completa Exclusiva (FSE) real y auto-hook DX11 opt-in seguro.
            if latest_snap.in_game
                && latest_snap.display_mode == DisplayMode::ExclusiveFullscreen
                && latest_snap.active_pid > 0
            {
                if fse_pid != latest_snap.active_pid {
                    fse_pid = latest_snap.active_pid;
                    fse_since = Some(Instant::now());
                }
            } else {
                fse_pid = 0;
                fse_since = None;
            }

            let pid = latest_snap.active_pid;
            let allowed_by_mode = match cfg_now.auto_hook_mode {
                AutoHookMode::Off => false,
                AutoHookMode::SafeDx11Fse => true,
                AutoHookMode::WhitelistOnly => monitor_core::matches_exe_list(
                    &cfg_now.auto_hook_games,
                    &latest_snap.active_process,
                ),
            };
            let should_auto_hook = !cli.simulate
                && allowed_by_mode
                && cfg_now.capture_mode != CaptureMode::EtwOnly
                && latest_snap.in_game
                && latest_snap.display_mode == DisplayMode::ExclusiveFullscreen
                && !latest_snap.hook_active
                && fse_since.is_some_and(|t| t.elapsed() >= Duration::from_millis(1500))
                && pid > 0
                && !attempted_hook_pids.contains(&pid)
                && !is_excluded
                && monitor_core::anticheat_block_reason(&latest_snap.active_process).is_none()
                && !latest_snap.target_is_wow64
                && latest_snap.graphics_api == GraphicsApi::Dx11
                && hook_dll_avail;

            if should_auto_hook {
                if attempted_hook_pids.len() > 64 {
                    attempted_hook_pids.clear();
                }
                attempted_hook_pids.insert(pid);
                info!(
                    "Auto-hook DX11 en pantalla completa exclusiva: {} (PID {pid})",
                    latest_snap.active_process
                );
                let res = attach::attach_dx11_hook_to_pid(pid);
                if res.ok {
                    info!("{}", res.message);
                } else {
                    warn!("{}", res.message);
                }
                last_auto_hook_msg = Some((pid, res.message));
            }

            let cur_adaptive_hint = compute_adaptive_hint(
                &latest_snap,
                &cfg_now,
                hook_dll_avail,
                last_auto_hook_msg.as_ref(),
            );
            if cur_adaptive_hint != last_adaptive_hint {
                last_adaptive_hint = cur_adaptive_hint.clone();
                if let Ok(mut ah) = adaptive_hint.write() {
                    *ah = cur_adaptive_hint.clone();
                }
                web_state.broadcast_system_status(&current_system_status(
                    last_hk_warning.clone(),
                    cur_adaptive_hint,
                ));
            }

            let effective_visible = cfg_now.overlay_visible
                && !is_excluded
                && (!cfg_now.only_in_games || latest_snap.in_game);
            ov.send(OverlayCommand::UpdateFrame {
                scene: cfg_now.active_scene().clone(),
                telemetry: latest_snap.clone(),
                visible: effective_visible,
                ipc_only: latest_snap.hook_active,
            });
        }
    }

    info!("Cerrando SansiHUD...");
    drop(tray);
    drop(overlay);
    drop(collector);
    rt.shutdown_timeout(Duration::from_millis(300));
}

fn compute_adaptive_hint(
    snap: &TelemetrySnapshot,
    cfg: &AppConfig,
    hook_dll_avail: bool,
    last_auto_hook_msg: Option<&(u32, String)>,
) -> Option<String> {
    if !snap.in_game || snap.active_pid == 0 {
        return None;
    }

    if snap.hook_active {
        return Some(format!(
            "Hook DX11 activo en {} (ventana Win32 pausada para evitar doble dibujo).",
            snap.active_process
        ));
    }

    if snap.display_mode != DisplayMode::ExclusiveFullscreen {
        return None;
    }

    if monitor_core::anticheat_block_reason(&snap.active_process).is_some() {
        return Some(format!(
            "Pantalla completa exclusiva en {} (protegido por Anti-Cheat). Cambia el juego a Ventana sin bordes.",
            snap.active_process
        ));
    }
    if snap.target_is_wow64 {
        return Some(format!(
            "Pantalla completa exclusiva en {} (32 bits/x86). El hook DX11 solo soporta x64; usa Ventana sin bordes.",
            snap.active_process
        ));
    }
    if !matches!(snap.graphics_api, GraphicsApi::Dx11 | GraphicsApi::Unknown) {
        let api_label = match snap.graphics_api {
            GraphicsApi::Dx12 => "DirectX 12",
            GraphicsApi::Vulkan => "Vulkan",
            GraphicsApi::OpenGl => "OpenGL",
            GraphicsApi::Dx9 => "DirectX 9",
            _ => "API no DX11",
        };
        return Some(format!(
            "Pantalla completa exclusiva en {} ({api_label}). El hook opcional solo soporta DX11 x64; usa Ventana sin bordes.",
            snap.active_process
        ));
    }
    if !hook_dll_avail {
        return Some(
            "Pantalla completa exclusiva detectada: sansihud_hook.dll no está instalado. Reinstala marcando el componente Hook DX11 o usa Ventana sin bordes."
                .to_string(),
        );
    }
    if cfg.capture_mode == CaptureMode::EtwOnly || cfg.auto_hook_mode == AutoHookMode::Off {
        return Some(format!(
            "Pantalla completa exclusiva en {}: cambia a Ventana sin bordes o activa Auto-hook DX11 en Configuración.",
            snap.active_process
        ));
    }
    if cfg.auto_hook_mode == AutoHookMode::WhitelistOnly
        && !monitor_core::matches_exe_list(&cfg.auto_hook_games, &snap.active_process)
    {
        return Some(format!(
            "Pantalla completa exclusiva en {}: no está en tu lista de auto-hook DX11 (o usa Ventana sin bordes).",
            snap.active_process
        ));
    }
    if let Some((pid, msg)) = last_auto_hook_msg {
        if *pid == snap.active_pid {
            return Some(msg.clone());
        }
    }
    None
}

fn handle_hotkey(ev: HotkeyEvent, web_state: &Arc<WebAppState>, config_path: &PathBuf) {
    let updated = {
        let Ok(mut cfg) = web_state.config.write() else {
            return;
        };
        match ev {
            HotkeyEvent::ToggleVisibility => {
                cfg.overlay_visible = !cfg.overlay_visible;
            }
            HotkeyEvent::CycleScene => {
                if !cfg.scenes.is_empty() {
                    let cur_idx = cfg
                        .scenes
                        .iter()
                        .position(|s| s.id == cfg.active_scene_id)
                        .unwrap_or(0);
                    let next_idx = (cur_idx + 1) % cfg.scenes.len();
                    cfg.active_scene_id = cfg.scenes[next_idx].id.clone();
                }
            }
        }
        cfg.clone()
    };
    let _ = updated.save(config_path);
    web_state.broadcast_config(&updated);
    web_state.actions.request_overlay_redraw();
}

fn toggle_only_in_games(web_state: &Arc<WebAppState>, config_path: &PathBuf) {
    let updated = {
        let Ok(mut cfg) = web_state.config.write() else {
            return;
        };
        cfg.only_in_games = !cfg.only_in_games;
        cfg.clone()
    };
    let _ = updated.save(config_path);
    web_state.broadcast_config(&updated);
    web_state.actions.request_overlay_redraw();
}

enum SingleInstanceResult {
    Primary(MutexGuard),
    AlreadyRunning,
}

struct MutexGuard(windows::Win32::Foundation::HANDLE);

impl Drop for MutexGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = windows::Win32::Foundation::CloseHandle(self.0);
            }
        }
    }
}

fn acquire_single_instance() -> SingleInstanceResult {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;

    let name: Vec<u16> = "Local\\SansiHUD_SingleInstance_Mutex\0"
        .encode_utf16()
        .collect();
    match unsafe { CreateMutexW(None, false, PCWSTR(name.as_ptr())) } {
        Ok(handle) => {
            if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
                unsafe {
                    let _ = windows::Win32::Foundation::CloseHandle(handle);
                }
                SingleInstanceResult::AlreadyRunning
            } else {
                SingleInstanceResult::Primary(MutexGuard(handle))
            }
        }
        Err(_) => SingleInstanceResult::Primary(MutexGuard(
            windows::Win32::Foundation::HANDLE::default(),
        )),
    }
}
