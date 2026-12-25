use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{Html, IntoResponse, Json};
use axum::routing::{get, post, put};
use axum::Router;
use monitor_core::{AppConfig, CaptureMode, SceneProfile, TelemetrySnapshot};
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;
use tracing::info;

const INDEX_HTML: &str = include_str!("../static/index.html");
const STYLES_CSS: &str = include_str!("../static/styles.css");
const APP_JS: &str = include_str!("../static/app.js");
const OBS_HTML: &str = include_str!("../static/obs.html");

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemStatus {
    pub is_elevated: bool,
    pub autostart_enabled: bool,
    pub autostart_mode: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SystemActionResult {
    pub ok: bool,
    pub message: String,
    pub system: SystemStatus,
}

#[derive(Debug, Clone, Serialize)]
pub struct StatePayload {
    pub config: AppConfig,
    pub telemetry: TelemetrySnapshot,
    pub system: SystemStatus,
    pub builtin_preset_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProcessCandidate {
    pub pid: u32,
    pub name: String,
    pub blocked_anticheat: bool,
    pub block_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HookAttachResult {
    pub ok: bool,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ClientWsMessage {
    UpdateScene { scene: SceneProfile },
    ActivateScene { id: String },
    DeleteScene { id: String },
    ResetPresets,
    ToggleOverlay { visible: bool },
    SetOnlyInGames { only_in_games: bool },
    SetTargetMonitor { target_monitor: String },
    AddCustomGame { name: String },
    SetCaptureMode { mode: CaptureMode },
    SetSkipElevationPrompt { skip: bool },
    SetAutostart { enabled: bool },
    UpdateConfig { config: AppConfig },
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerWsEvent {
    FullState {
        config: AppConfig,
        telemetry: TelemetrySnapshot,
        system: SystemStatus,
        builtin_preset_ids: Vec<String>,
    },
    Telemetry {
        telemetry: TelemetrySnapshot,
    },
    ConfigUpdated {
        config: AppConfig,
    },
    SystemStatusUpdated {
        system: SystemStatus,
    },
}

pub trait BackendActions: Send + Sync {
    fn save_config(&self, config: &AppConfig);
    fn request_overlay_redraw(&self);
    fn list_processes(&self) -> Vec<ProcessCandidate>;
    fn attach_dx11_hook(&self, pid: u32) -> HookAttachResult;
    fn system_status(&self) -> SystemStatus {
        SystemStatus::default()
    }
    fn set_autostart(&self, _enabled: bool) -> Result<SystemStatus, String> {
        Ok(self.system_status())
    }
    fn request_relaunch_admin(&self) {}
}

pub struct WebAppState {
    pub config: RwLock<AppConfig>,
    pub telemetry: RwLock<TelemetrySnapshot>,
    pub ws_tx: broadcast::Sender<String>,
    pub ws_clients: AtomicUsize,
    pub actions: Arc<dyn BackendActions>,
}

impl WebAppState {
    pub fn broadcast_telemetry(&self, snap: &TelemetrySnapshot) {
        if let Ok(mut guard) = self.telemetry.write() {
            *guard = snap.clone();
        }
        if self.ws_clients.load(Ordering::Relaxed) == 0 {
            return;
        }
        if let Ok(json) = serde_json::to_string(&ServerWsEvent::Telemetry {
            telemetry: snap.clone(),
        }) {
            let _ = self.ws_tx.send(json);
        }
    }

    pub fn broadcast_config(&self, cfg: &AppConfig) {
        if self.ws_clients.load(Ordering::Relaxed) == 0 {
            return;
        }
        if let Ok(json) = serde_json::to_string(&ServerWsEvent::ConfigUpdated {
            config: cfg.clone(),
        }) {
            let _ = self.ws_tx.send(json);
        }
    }

    pub fn broadcast_system_status(&self, system: &SystemStatus) {
        if self.ws_clients.load(Ordering::Relaxed) == 0 {
            return;
        }
        if let Ok(json) = serde_json::to_string(&ServerWsEvent::SystemStatusUpdated {
            system: system.clone(),
        }) {
            let _ = self.ws_tx.send(json);
        }
    }
}

pub fn build_router(state: Arc<WebAppState>) -> Router {
    Router::new()
        .route("/", get(serve_index))
        .route("/styles.css", get(serve_css))
        .route("/app.js", get(serve_js))
        .route("/obs", get(serve_obs))
        .route("/api/state", get(get_state))
        .route("/api/config", put(put_config))
        .route("/api/scenes/:id/activate", post(activate_scene))
        .route("/api/overlay/toggle", post(toggle_overlay))
        .route("/api/processes", get(get_processes))
        .route("/api/hook/attach", post(post_hook_attach))
        .route("/api/system/autostart", post(post_system_autostart))
        .route("/api/system/relaunch-admin", post(post_relaunch_admin))
        .route("/ws", get(ws_handler))
        .with_state(state)
}

pub async fn serve_web_server(port: u16, state: Arc<WebAppState>) -> Result<(), String> {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let mut attempts = 0u32;
    let listener = loop {
        match tokio::net::TcpListener::bind(addr).await {
            Ok(l) => break l,
            Err(e) if e.kind() == std::io::ErrorKind::AddrInUse && attempts < 15 => {
                attempts += 1;
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            }
            Err(e) => return Err(format!("No se pudo enlazar puerto {port}: {e}")),
        }
    };
    info!("Editor web local disponible en http://127.0.0.1:{port}");
    axum::serve(listener, build_router(state))
        .await
        .map_err(|e| format!("Error en servidor web: {e}"))
}

async fn serve_index() -> Html<&'static str> {
    Html(INDEX_HTML)
}

async fn serve_obs() -> Html<&'static str> {
    Html(OBS_HTML)
}

async fn serve_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], STYLES_CSS)
}

async fn serve_js() -> impl IntoResponse {
    (
        [(header::CONTENT_TYPE, "application/javascript; charset=utf-8")],
        APP_JS,
    )
}

async fn get_state(State(state): State<Arc<WebAppState>>) -> Json<StatePayload> {
    let config = state.config.read().map(|g| g.clone()).unwrap_or_default();
    let telemetry = state.telemetry.read().map(|g| g.clone()).unwrap_or_default();
    let system = state.actions.system_status();
    let builtin_preset_ids = monitor_core::BUILTIN_PRESET_IDS
        .iter()
        .map(|s| (*s).to_string())
        .collect();
    Json(StatePayload {
        config,
        telemetry,
        system,
        builtin_preset_ids,
    })
}

async fn put_config(
    State(state): State<Arc<WebAppState>>,
    Json(mut incoming): Json<AppConfig>,
) -> (StatusCode, Json<AppConfig>) {
    incoming.sanitize();
    if let Ok(mut guard) = state.config.write() {
        *guard = incoming.clone();
    }
    state.actions.save_config(&incoming);
    state.actions.request_overlay_redraw();
    state.broadcast_config(&incoming);
    (StatusCode::OK, Json(incoming))
}

async fn activate_scene(
    State(state): State<Arc<WebAppState>>,
    Path(id): Path<String>,
) -> (StatusCode, Json<AppConfig>) {
    let updated = {
        let mut guard = state.config.write().expect("rwlock poisoned");
        if guard.scenes.iter().any(|s| s.id == id) {
            guard.active_scene_id = id;
        }
        guard.clone()
    };
    state.actions.save_config(&updated);
    state.actions.request_overlay_redraw();
    state.broadcast_config(&updated);
    (StatusCode::OK, Json(updated))
}

#[derive(Deserialize)]
struct ToggleBody {
    visible: Option<bool>,
}

async fn toggle_overlay(
    State(state): State<Arc<WebAppState>>,
    Json(body): Json<ToggleBody>,
) -> (StatusCode, Json<AppConfig>) {
    let updated = {
        let mut guard = state.config.write().expect("rwlock poisoned");
        guard.overlay_visible = body.visible.unwrap_or(!guard.overlay_visible);
        guard.clone()
    };
    state.actions.save_config(&updated);
    state.actions.request_overlay_redraw();
    state.broadcast_config(&updated);
    (StatusCode::OK, Json(updated))
}

async fn get_processes(State(state): State<Arc<WebAppState>>) -> Json<Vec<ProcessCandidate>> {
    Json(state.actions.list_processes())
}

#[derive(Deserialize)]
struct AttachBody {
    pid: u32,
}

async fn post_hook_attach(
    State(state): State<Arc<WebAppState>>,
    Json(body): Json<AttachBody>,
) -> Json<HookAttachResult> {
    Json(state.actions.attach_dx11_hook(body.pid))
}

#[derive(Deserialize)]
struct AutostartBody {
    enabled: bool,
}

async fn post_system_autostart(
    State(state): State<Arc<WebAppState>>,
    Json(body): Json<AutostartBody>,
) -> (StatusCode, Json<SystemActionResult>) {
    match state.actions.set_autostart(body.enabled) {
        Ok(system) => {
            state.broadcast_system_status(&system);
            let message = if system.autostart_enabled {
                "Inicio automático al iniciar sesión activado.".to_string()
            } else {
                "Inicio automático desactivado.".to_string()
            };
            (
                StatusCode::OK,
                Json(SystemActionResult {
                    ok: true,
                    message,
                    system,
                }),
            )
        }
        Err(err) => {
            let system = state.actions.system_status();
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(SystemActionResult {
                    ok: false,
                    message: err,
                    system,
                }),
            )
        }
    }
}

async fn post_relaunch_admin(
    State(state): State<Arc<WebAppState>>,
) -> Json<SystemActionResult> {
    state.actions.request_relaunch_admin();
    Json(SystemActionResult {
        ok: true,
        message: "Solicitando elevación UAC para reiniciar como Administrador…".to_string(),
        system: state.actions.system_status(),
    })
}

async fn ws_handler(
    ws: WebSocketUpgrade,
    State(state): State<Arc<WebAppState>>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| handle_ws(socket, state))
}

async fn handle_ws(mut socket: WebSocket, state: Arc<WebAppState>) {
    state.ws_clients.fetch_add(1, Ordering::Relaxed);
    let mut rx = state.ws_tx.subscribe();

    let init_payload = {
        let config = state.config.read().map(|g| g.clone()).unwrap_or_default();
        let telemetry = state.telemetry.read().map(|g| g.clone()).unwrap_or_default();
        let system = state.actions.system_status();
        let builtin_preset_ids = monitor_core::BUILTIN_PRESET_IDS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        serde_json::to_string(&ServerWsEvent::FullState {
            config,
            telemetry,
            system,
            builtin_preset_ids,
        })
        .ok()
    };
    if let Some(msg) = init_payload {
        let _ = socket.send(Message::Text(msg)).await;
    }

    loop {
        tokio::select! {
            recv = socket.recv() => {
                match recv {
                    Some(Ok(Message::Text(txt))) => {
                        if let Ok(cmd) = serde_json::from_str::<ClientWsMessage>(&txt) {
                            apply_ws_command(&state, cmd);
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    _ => {}
                }
            }
            bcast = rx.recv() => {
                match bcast {
                    Ok(msg) => {
                        if socket.send(Message::Text(msg)).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        }
    }

    state.ws_clients.fetch_sub(1, Ordering::Relaxed);
}

fn apply_ws_command(state: &Arc<WebAppState>, cmd: ClientWsMessage) {
    if let ClientWsMessage::SetAutostart { enabled } = cmd {
        if let Ok(system) = state.actions.set_autostart(enabled) {
            state.broadcast_system_status(&system);
        }
        return;
    }

    let updated = {
        let Ok(mut cfg) = state.config.write() else {
            return;
        };
        match cmd {
            ClientWsMessage::UpdateScene { mut scene } => {
                scene.sanitize();
                if let Some(existing) = cfg.scenes.iter_mut().find(|s| s.id == scene.id) {
                    *existing = scene;
                } else {
                    cfg.active_scene_id = scene.id.clone();
                    cfg.scenes.push(scene);
                }
            }
            ClientWsMessage::ActivateScene { id } => {
                if cfg.scenes.iter().any(|s| s.id == id) {
                    cfg.active_scene_id = id;
                }
            }
            ClientWsMessage::DeleteScene { id } => {
                if !monitor_core::is_builtin_preset(&id) && cfg.scenes.len() > 1 {
                    cfg.scenes.retain(|s| s.id != id);
                    if cfg.active_scene_id == id {
                        cfg.active_scene_id = cfg.scenes[0].id.clone();
                    }
                }
            }
            ClientWsMessage::ResetPresets => {
                for preset in monitor_core::builtin_presets() {
                    if let Some(existing) = cfg.scenes.iter_mut().find(|s| s.id == preset.id) {
                        *existing = preset;
                    } else {
                        cfg.scenes.push(preset);
                    }
                }
                cfg.sanitize();
            }
            ClientWsMessage::ToggleOverlay { visible } => {
                cfg.overlay_visible = visible;
            }
            ClientWsMessage::SetOnlyInGames { only_in_games } => {
                cfg.only_in_games = only_in_games;
            }
            ClientWsMessage::SetTargetMonitor { target_monitor } => {
                cfg.target_monitor = if target_monitor.trim().is_empty() {
                    "auto".to_string()
                } else {
                    target_monitor.trim().to_string()
                };
            }
            ClientWsMessage::AddCustomGame { name } => {
                let clean = name.trim().to_string();
                if !clean.is_empty()
                    && !cfg.custom_games.iter().any(|g| g.eq_ignore_ascii_case(&clean))
                {
                    cfg.custom_games.push(clean);
                }
            }
            ClientWsMessage::SetCaptureMode { mode } => {
                cfg.capture_mode = mode;
            }
            ClientWsMessage::SetSkipElevationPrompt { skip } => {
                cfg.skip_elevation_prompt = skip;
            }
            ClientWsMessage::SetAutostart { .. } => unreachable!(),
            ClientWsMessage::UpdateConfig { mut config } => {
                config.sanitize();
                *cfg = config;
            }
        }
        cfg.clone()
    };

    state.actions.save_config(&updated);
    state.actions.request_overlay_redraw();
    state.broadcast_config(&updated);
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    struct DummyActions;
    impl BackendActions for DummyActions {
        fn save_config(&self, _config: &AppConfig) {}
        fn request_overlay_redraw(&self) {}
        fn list_processes(&self) -> Vec<ProcessCandidate> {
            Vec::new()
        }
        fn attach_dx11_hook(&self, pid: u32) -> HookAttachResult {
            HookAttachResult {
                ok: false,
                message: format!("test {pid}"),
            }
        }
    }

    #[tokio::test]
    async fn web_server_serves_editor_obs_and_api_state() {
        let (ws_tx, _) = broadcast::channel(8);
        let state = Arc::new(WebAppState {
            config: RwLock::new(AppConfig::default()),
            telemetry: RwLock::new(TelemetrySnapshot::default()),
            ws_tx,
            ws_clients: AtomicUsize::new(0),
            actions: Arc::new(DummyActions),
        });

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let _ = axum::serve(listener, build_router(state)).await;
        });

        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        stream
            .write_all(b"GET /api/state HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).await.unwrap();
        assert!(resp.starts_with("HTTP/1.1 200 OK"));
        assert!(resp.contains("esports-minimal"));
    }

    #[test]
    fn ws_commands_delete_reset_and_configure_monitor() {
        let (ws_tx, _) = broadcast::channel(8);
        let state = Arc::new(WebAppState {
            config: RwLock::new(AppConfig::default()),
            telemetry: RwLock::new(TelemetrySnapshot::default()),
            ws_tx,
            ws_clients: AtomicUsize::new(0),
            actions: Arc::new(DummyActions),
        });

        let initial_len = state.config.read().unwrap().scenes.len();
        // Intentar eliminar una plantilla predeterminada no debe borrarla
        apply_ws_command(
            &state,
            ClientWsMessage::DeleteScene {
                id: "barra-inline".to_string(),
            },
        );
        assert_eq!(state.config.read().unwrap().scenes.len(), initial_len);

        // Una escena personalizada sí debe poder crearse y eliminarse
        let mut custom = monitor_core::SceneProfile::default();
        custom.id = "custom-test-scene".to_string();
        custom.name = "Escena Test".to_string();
        apply_ws_command(&state, ClientWsMessage::UpdateScene { scene: custom });
        assert_eq!(state.config.read().unwrap().scenes.len(), initial_len + 1);

        apply_ws_command(
            &state,
            ClientWsMessage::DeleteScene {
                id: "custom-test-scene".to_string(),
            },
        );
        assert_eq!(state.config.read().unwrap().scenes.len(), initial_len);

        apply_ws_command(&state, ClientWsMessage::ResetPresets);
        assert_eq!(state.config.read().unwrap().scenes.len(), initial_len);

        apply_ws_command(
            &state,
            ClientWsMessage::SetTargetMonitor {
                target_monitor: "1".to_string(),
            },
        );
        assert_eq!(state.config.read().unwrap().target_monitor, "1");

        apply_ws_command(
            &state,
            ClientWsMessage::AddCustomGame {
                name: "MiJuego.exe".to_string(),
            },
        );
        assert!(state
            .config
            .read()
            .unwrap()
            .custom_games
            .iter()
            .any(|g| g == "MiJuego.exe"));

        apply_ws_command(&state, ClientWsMessage::SetSkipElevationPrompt { skip: true });
        assert!(state.config.read().unwrap().skip_elevation_prompt);
    }
}
