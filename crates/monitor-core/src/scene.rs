use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenAnchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Custom,
}

impl Default for ScreenAnchor {
    fn default() -> Self {
        Self::TopLeft
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMode {
    /// ETW + Overlay transparente por defecto; si hay un hook IPC activo, lo integra.
    AutoEtwFirst,
    /// Solo ETW + Overlay transparente (100% seguro frente a Anti-Cheat).
    EtwOnly,
    /// Prioriza DX11 Hook IPC para Fullscreen exclusivo opt-in (lista blanca).
    Dx11HookIpc,
}

impl Default for CaptureMode {
    fn default() -> Self {
        Self::AutoEtwFirst
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AutoHookMode {
    /// Nunca inyecta automáticamente (comportamiento seguro por defecto).
    Off,
    /// Auto-adjunta el hook DX11 en FSE solo a los juegos indicados en `auto_hook_games`.
    WhitelistOnly,
    /// Auto-adjunta el hook DX11 en FSE a cualquier juego DX11 x64 sin Anti-Cheat conocido.
    SafeDx11Fse,
}

impl Default for AutoHookMode {
    fn default() -> Self {
        Self::Off
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetricKind {
    Fps,
    FrametimeMs,
    OnePercentLow,
    ZeroOnePercentLow,
    FrametimeGraph,
    GpuUsage,
    GpuTemp,
    GpuHotspotTemp,
    GpuPowerWatts,
    GpuClockMhz,
    VramUsedMb,
    VramUsedGb,
    CpuUsage,
    CpuTemp,
    CpuClockMhz,
    RamUsedMb,
    RamUsedGb,
    NetLatencyMs,
    NetPacketLoss,
    NetDownloadMbps,
    NetUploadMbps,
    TargetApp,
    CustomLabel,
    Separator,
}

impl MetricKind {
    pub fn default_unit(self) -> &'static str {
        match self {
            Self::Fps | Self::OnePercentLow | Self::ZeroOnePercentLow => "FPS",
            Self::FrametimeMs | Self::FrametimeGraph => "ms",
            Self::NetLatencyMs => "ms",
            Self::GpuUsage | Self::CpuUsage | Self::NetPacketLoss => "%",
            Self::GpuTemp | Self::GpuHotspotTemp | Self::CpuTemp => "°C",
            Self::GpuPowerWatts => "W",
            Self::GpuClockMhz | Self::CpuClockMhz => "MHz",
            Self::VramUsedMb | Self::RamUsedMb => "MB",
            Self::VramUsedGb | Self::RamUsedGb => "GB",
            Self::NetDownloadMbps | Self::NetUploadMbps => "Mbps",
            Self::TargetApp | Self::CustomLabel | Self::Separator => "",
        }
    }

    pub fn is_higher_better(self) -> bool {
        matches!(self, Self::Fps | Self::OnePercentLow | Self::ZeroOnePercentLow)
    }

    pub fn is_percentage(self) -> bool {
        matches!(self, Self::GpuUsage | Self::CpuUsage)
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetConfig {
    pub id: String,
    pub metric: MetricKind,
    pub label: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub font_size: f32,
    pub color: String,
    pub accent_color: String,
    pub show_label: bool,
    #[serde(default = "default_true")]
    pub show_colon: bool,
    pub show_unit: bool,
    pub show_bar: bool,
    pub warning_threshold: Option<f32>,
    pub critical_threshold: Option<f32>,
    pub warning_color: String,
    pub critical_color: String,
    pub precision: u8,
    pub visible: bool,
}

impl Default for WidgetConfig {
    fn default() -> Self {
        Self {
            id: "widget".to_string(),
            metric: MetricKind::Fps,
            label: "FPS".to_string(),
            x: 12,
            y: 12,
            width: 150,
            height: 28,
            font_size: 16.0,
            color: "#F8FAFCFF".to_string(),
            accent_color: "#38BDF8FF".to_string(),
            show_label: true,
            show_colon: true,
            show_unit: true,
            show_bar: false,
            warning_threshold: None,
            critical_threshold: None,
            warning_color: "#FBBF24FF".to_string(),
            critical_color: "#EF4444FF".to_string(),
            precision: 0,
            visible: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SceneProfile {
    pub id: String,
    pub name: String,
    pub anchor: ScreenAnchor,
    pub offset_x: i32,
    pub offset_y: i32,
    pub width: u32,
    pub height: u32,
    pub background_color: String,
    pub border_color: String,
    pub border_width: f32,
    pub corner_radius: f32,
    pub font_family: String,
    #[serde(default = "default_true")]
    pub text_shadow: bool,
    pub refresh_hz: u32,
    pub opacity: f32,
    pub widgets: Vec<WidgetConfig>,
}

impl Default for SceneProfile {
    fn default() -> Self {
        Self {
            id: "default".to_string(),
            name: "Escena Principal".to_string(),
            anchor: ScreenAnchor::TopLeft,
            offset_x: 16,
            offset_y: 16,
            width: 340,
            height: 220,
            background_color: "#0B1120CC".to_string(),
            border_color: "#38BDF866".to_string(),
            border_width: 1.0,
            corner_radius: 10.0,
            font_family: "Consolas".to_string(),
            text_shadow: true,
            refresh_hz: 4,
            opacity: 1.0,
            widgets: Vec::new(),
        }
    }
}

impl SceneProfile {
    pub fn sanitize(&mut self) {
        self.width = self.width.clamp(120, crate::MAX_HUD_WIDTH);
        self.height = self.height.clamp(24, crate::MAX_HUD_HEIGHT);
        self.refresh_hz = self.refresh_hz.clamp(1, 15);
        self.opacity = self.opacity.clamp(0.1, 1.0);
        self.corner_radius = self.corner_radius.clamp(0.0, 32.0);
        self.border_width = self.border_width.clamp(0.0, 8.0);
        if self.font_family.trim().is_empty() {
            self.font_family = "Consolas".to_string();
        }
        self.background_color = normalize_hex_rgba(&self.background_color, "#0B1120CC");
        self.border_color = normalize_hex_rgba(&self.border_color, "#38BDF866");

        for w in &mut self.widgets {
            w.x = w.x.clamp(0, (self.width as i32).saturating_sub(8));
            w.y = w.y.clamp(0, (self.height as i32).saturating_sub(12));
            w.width = w.width.clamp(8, self.width);
            w.height = w.height.clamp(14, self.height);
            w.font_size = w.font_size.clamp(9.0, 48.0);
            w.precision = w.precision.min(3);
            w.color = normalize_hex_rgba(&w.color, "#F8FAFCFF");
            w.accent_color = normalize_hex_rgba(&w.accent_color, "#38BDF8FF");
            w.warning_color = normalize_hex_rgba(&w.warning_color, "#FBBF24FF");
            w.critical_color = normalize_hex_rgba(&w.critical_color, "#EF4444FF");
        }
    }

    /// Determina el color final de un widget evaluando sus umbrales de advertencia/crítico.
    pub fn resolve_widget_color<'a>(&'a self, widget: &'a WidgetConfig, value: Option<f32>) -> &'a str {
        let Some(v) = value else {
            return &widget.color;
        };

        let higher_better = widget.metric.is_higher_better();
        if let Some(crit) = widget.critical_threshold {
            let triggered = if higher_better { v <= crit } else { v >= crit };
            if triggered {
                return &widget.critical_color;
            }
        }
        if let Some(warn) = widget.warning_threshold {
            let triggered = if higher_better { v <= warn } else { v >= warn };
            if triggered {
                return &widget.warning_color;
            }
        }
        &widget.color
    }

    pub fn compute_screen_position(&self, screen_w: i32, screen_h: i32) -> (i32, i32) {
        let w = self.width as i32;
        let h = self.height as i32;
        let max_x = (screen_w - w).max(0);
        let max_y = (screen_h - h).max(0);
        match self.anchor {
            ScreenAnchor::TopLeft => (self.offset_x.clamp(0, max_x), self.offset_y.clamp(0, max_y)),
            ScreenAnchor::Custom => (self.offset_x.clamp(0, max_x), self.offset_y.clamp(0, max_y)),
            ScreenAnchor::TopRight => ((screen_w - w - self.offset_x).clamp(0, max_x), self.offset_y.clamp(0, max_y)),
            ScreenAnchor::BottomLeft => (self.offset_x.clamp(0, max_x), (screen_h - h - self.offset_y).clamp(0, max_y)),
            ScreenAnchor::BottomRight => ((screen_w - w - self.offset_x).clamp(0, max_x), (screen_h - h - self.offset_y).clamp(0, max_y)),
        }
    }
}

fn default_target_monitor() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub active_scene_id: String,
    pub overlay_visible: bool,
    #[serde(default = "default_true")]
    pub only_in_games: bool,
    #[serde(default = "default_target_monitor")]
    pub target_monitor: String,
    pub custom_games: Vec<String>,
    #[serde(default)]
    pub excluded_apps: Vec<String>,
    pub capture_mode: CaptureMode,
    #[serde(default)]
    pub auto_hook_mode: AutoHookMode,
    #[serde(default)]
    pub auto_hook_games: Vec<String>,
    pub web_port: u16,
    pub toggle_hotkey: String,
    pub cycle_scene_hotkey: String,
    #[serde(default)]
    pub skip_elevation_prompt: bool,
    pub scenes: Vec<SceneProfile>,
}

impl Default for AppConfig {
    fn default() -> Self {
        crate::presets::default_app_config()
    }
}

impl AppConfig {
    pub fn active_scene(&self) -> &SceneProfile {
        self.scenes
            .iter()
            .find(|s| s.id == self.active_scene_id)
            .or_else(|| self.scenes.first())
            .expect("AppConfig always retains at least one scene")
    }

    pub fn active_scene_mut(&mut self) -> &mut SceneProfile {
        let idx = self
            .scenes
            .iter()
            .position(|s| s.id == self.active_scene_id)
            .unwrap_or(0);
        &mut self.scenes[idx]
    }

    pub fn sanitize(&mut self) {
        for (idx, preset) in crate::presets::builtin_presets().into_iter().enumerate() {
            if !self.scenes.iter().any(|s| s.id == preset.id) {
                let insert_at = idx.min(self.scenes.len());
                self.scenes.insert(insert_at, preset);
            }
        }
        if self.target_monitor.trim().is_empty() {
            self.target_monitor = default_target_monitor();
        }
        self.excluded_apps = sanitize_exe_list(&self.excluded_apps);
        let excluded_ref = self.excluded_apps.clone();
        self.custom_games = sanitize_exe_list(&self.custom_games)
            .into_iter()
            .filter(|g| !matches_exe_list(&excluded_ref, g))
            .collect();
        self.auto_hook_games = sanitize_exe_list(&self.auto_hook_games)
            .into_iter()
            .filter(|g| {
                !matches_exe_list(&excluded_ref, g) && anticheat_block_reason(g).is_none()
            })
            .collect();
        for s in &mut self.scenes {
            s.sanitize();
        }
        if !self.scenes.iter().any(|s| s.id == self.active_scene_id) {
            self.active_scene_id = self.scenes[0].id.clone();
        }
        if self.web_port == 0 {
            self.web_port = 4848;
        }
    }

    pub fn load_or_create(path: &Path) -> Result<Self, String> {
        if path.exists() {
            let raw = fs::read_to_string(path)
                .map_err(|e| format!("No se pudo leer {}: {e}", path.display()))?;
            match serde_json::from_str::<AppConfig>(&raw) {
                Ok(mut cfg) => {
                    cfg.sanitize();
                    Ok(cfg)
                }
                Err(e) => {
                    let backup_note = backup_corrupt_file(path)
                        .map(|p| format!(" (respaldo guardado en {})", p.display()))
                        .unwrap_or_default();
                    Err(format!(
                        "JSON inválido en {}: {e}{backup_note}",
                        path.display()
                    ))
                }
            }
        } else {
            let mut cfg = Self::default();
            cfg.sanitize();
            cfg.save(path)?;
            Ok(cfg)
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;
        use std::sync::atomic::{AtomicU64, Ordering};

        static SAVE_SEQ: AtomicU64 = AtomicU64::new(0);

        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("No se pudo crear directorio {}: {e}", parent.display()))?;
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| format!("Error serializando configuración: {e}"))?;

        let seq = SAVE_SEQ.fetch_add(1, Ordering::Relaxed);
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("config.json");
        let tmp_path = path.with_file_name(format!("{file_name}.{}.{seq}.tmp", std::process::id()));

        let write_res = (|| -> std::io::Result<()> {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(body.as_bytes())?;
            file.sync_all()?;
            Ok(())
        })();
        if let Err(e) = write_res {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("No se pudo escribir {}: {e}", tmp_path.display()));
        }

        let mut last_err = None;
        for attempt in 0..4 {
            match fs::rename(&tmp_path, path) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 3 {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    }
                }
            }
        }
        let _ = fs::remove_file(&tmp_path);
        Err(format!(
            "No se pudo reemplazar {}: {}",
            path.display(),
            last_err.map(|e| e.to_string()).unwrap_or_default()
        ))
    }
}

fn backup_corrupt_file(path: &Path) -> Option<std::path::PathBuf> {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("config.json");
    let bak = path.with_file_name(format!("{file_name}.corrupt-{ts}.bak"));
    fs::copy(path, &bak).ok()?;
    Some(bak)
}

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

/// Devuelve el motivo de bloqueo si un ejecutable está asociado a Anti-Cheat o títulos protegidos.
pub fn anticheat_block_reason(exe_name: &str) -> Option<&'static str> {
    let lower = exe_name.to_ascii_lowercase();
    if ANTICHEAT_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        Some("Proceso asociado a Anti-Cheat o título protegido. Usa el modo ETW + Overlay transparente.")
    } else {
        None
    }
}

/// Normaliza un nombre o ruta de ejecutable (`C:\Apps\Warp\warp.exe` -> `warp.exe`, `warp` -> `warp.exe`).
pub fn normalize_exe_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('"');
    if trimmed.is_empty() {
        return None;
    }
    let base = trimmed
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(trimmed)
        .trim();
    if base.is_empty() {
        return None;
    }
    if base.contains('.') {
        Some(base.to_string())
    } else {
        Some(format!("{base}.exe"))
    }
}

/// Comprueba si `process_name` coincide (sin distinción de mayúsculas/minúsculas) con alguna entrada de `list`.
pub fn matches_exe_list(list: &[String], process_name: &str) -> bool {
    let Some(proc_norm) = normalize_exe_name(process_name) else {
        return false;
    };
    let proc_lower = proc_norm.to_ascii_lowercase();
    let proc_stem = proc_lower.strip_suffix(".exe").unwrap_or(&proc_lower);

    list.iter().any(|entry| {
        let Some(norm) = normalize_exe_name(entry) else {
            return false;
        };
        let entry_lower = norm.to_ascii_lowercase();
        if entry_lower == proc_lower {
            return true;
        }
        let entry_stem = entry_lower.strip_suffix(".exe").unwrap_or(&entry_lower);
        entry_stem == proc_stem
    })
}

fn sanitize_exe_list(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in raw {
        if let Some(norm) = normalize_exe_name(item) {
            if !matches_exe_list(&out, &norm) {
                out.push(norm);
            }
        }
    }
    out
}

pub fn normalize_hex_rgba(input: &str, fallback: &str) -> String {
    let trimmed = input.trim();
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("#{}FF", hex.to_ascii_uppercase())
    } else if hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        format!("#{}", hex.to_ascii_uppercase())
    } else {
        fallback.to_string()
    }
}

/// Parsea `#RRGGBB` o `#RRGGBBAA` a `(r, g, b, a)` normalizados `0.0..=1.0`.
pub fn parse_hex_rgba(input: &str) -> [f32; 4] {
    let norm = normalize_hex_rgba(input, "#FFFFFFFF");
    let h = &norm[1..];
    let r = u8::from_str_radix(&h[0..2], 16).unwrap_or(255) as f32 / 255.0;
    let g = u8::from_str_radix(&h[2..4], 16).unwrap_or(255) as f32 / 255.0;
    let b = u8::from_str_radix(&h[4..6], 16).unwrap_or(255) as f32 / 255.0;
    let a = u8::from_str_radix(&h[6..8], 16).unwrap_or(255) as f32 / 255.0;
    [r, g, b, a]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_rgba_normalization_and_parsing() {
        assert_eq!(normalize_hex_rgba("#38bdf8", "#000000FF"), "#38BDF8FF");
        assert_eq!(normalize_hex_rgba("0b1120cc", "#000000FF"), "#0B1120CC");
        assert_eq!(normalize_hex_rgba("invalid", "#11223344"), "#11223344");
        let parsed = parse_hex_rgba("#FF8000FF");
        assert!((parsed[0] - 1.0).abs() < 0.01);
        assert!((parsed[1] - 0.502).abs() < 0.01);
        assert!((parsed[2] - 0.0).abs() < 0.01);
        assert!((parsed[3] - 1.0).abs() < 0.01);
    }

    #[test]
    fn threshold_color_respects_metric_direction() {
        let scene = SceneProfile::default();
        let fps_widget = WidgetConfig {
            metric: MetricKind::Fps,
            color: "#22C55EFF".to_string(),
            warning_threshold: Some(60.0),
            critical_threshold: Some(30.0),
            ..Default::default()
        };
        assert_eq!(scene.resolve_widget_color(&fps_widget, Some(120.0)), "#22C55EFF");
        assert_eq!(scene.resolve_widget_color(&fps_widget, Some(50.0)), "#FBBF24FF");
        assert_eq!(scene.resolve_widget_color(&fps_widget, Some(25.0)), "#EF4444FF");

        let temp_widget = WidgetConfig {
            metric: MetricKind::GpuTemp,
            color: "#F8FAFCFF".to_string(),
            warning_threshold: Some(75.0),
            critical_threshold: Some(88.0),
            ..Default::default()
        };
        assert_eq!(scene.resolve_widget_color(&temp_widget, Some(62.0)), "#F8FAFCFF");
        assert_eq!(scene.resolve_widget_color(&temp_widget, Some(80.0)), "#FBBF24FF");
        assert_eq!(scene.resolve_widget_color(&temp_widget, Some(91.0)), "#EF4444FF");
    }

    #[test]
    fn anchor_screen_position_math() {
        let mut s = SceneProfile {
            width: 300,
            height: 200,
            offset_x: 20,
            offset_y: 10,
            anchor: ScreenAnchor::BottomRight,
            ..Default::default()
        };
        assert_eq!(s.compute_screen_position(1920, 1080), (1600, 870));
        s.anchor = ScreenAnchor::TopRight;
        assert_eq!(s.compute_screen_position(1920, 1080), (1600, 10));
        s.anchor = ScreenAnchor::Custom;
        s.offset_x = 640;
        s.offset_y = 300;
        assert_eq!(s.compute_screen_position(1920, 1080), (640, 300));
    }

    #[test]
    fn sanitize_preserves_custom_scenes_and_restores_missing_builtin_presets() {
        let mut cfg = AppConfig::default();
        assert_eq!(cfg.target_monitor, "auto");
        let custom = SceneProfile {
            id: "mi-escena".to_string(),
            name: "Mi Escena".to_string(),
            ..Default::default()
        };
        cfg.scenes = vec![custom];
        cfg.active_scene_id = "mi-escena".to_string();
        cfg.sanitize();
        assert!(cfg.scenes.iter().any(|s| s.id == "mi-escena"));
        for id in crate::BUILTIN_PRESET_IDS {
            assert!(cfg.scenes.iter().any(|s| s.id == *id));
        }
        assert_eq!(cfg.scenes[0].id, "barra-inline");
        assert_eq!(cfg.scenes[1].id, "esports");
        assert_eq!(cfg.active_scene_id, "mi-escena");

        cfg.active_scene_id = "inexistente".to_string();
        cfg.sanitize();
        assert_eq!(cfg.active_scene_id, "barra-inline");

        cfg.scenes.clear();
        cfg.sanitize();
        assert_eq!(cfg.scenes.len(), crate::BUILTIN_PRESET_IDS.len());
    }

    #[test]
    fn scene_dimensions_allow_up_to_1440x600() {
        let mut s = SceneProfile {
            width: 1440,
            height: 600,
            ..Default::default()
        };
        s.sanitize();
        assert_eq!(s.width, 1440);
        assert_eq!(s.height, 600);

        s.width = 2000;
        s.height = 900;
        s.sanitize();
        assert_eq!(s.width, 1440);
        assert_eq!(s.height, 600);
    }

    #[test]
    fn save_is_atomic_and_corrupt_load_creates_backup() {
        let dir = std::env::temp_dir().join(format!(
            "sansihud-cfg-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let cfg_path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.custom_games.push("TestGame.exe".to_string());
        cfg.save(&cfg_path).unwrap();

        let loaded = AppConfig::load_or_create(&cfg_path).unwrap();
        assert!(loaded.custom_games.iter().any(|g| g == "TestGame.exe"));

        // Ningún archivo temporal debe quedar atrás tras save()
        let leftover_tmp = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".tmp"));
        assert!(!leftover_tmp);

        // Si el archivo está corrupto, load_or_create genera respaldo .bak antes de devolver Err
        fs::write(&cfg_path, "{ corrupto").unwrap();
        let err = AppConfig::load_or_create(&cfg_path).unwrap_err();
        assert!(err.contains("respaldo guardado"));
        let has_bak = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().ends_with(".bak"));
        assert!(has_bak);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalizes_and_prioritizes_excluded_apps_over_custom_games() {
        assert_eq!(
            normalize_exe_name("C:\\Users\\Test\\Warp\\warp.exe"),
            Some("warp.exe".to_string())
        );
        assert_eq!(normalize_exe_name("warp"), Some("warp.exe".to_string()));
        assert!(matches_exe_list(&["warp.exe".to_string()], "WARP.EXE"));
        assert!(matches_exe_list(&["warp".to_string()], "warp.exe"));

        let mut cfg = AppConfig::default();
        cfg.custom_games = vec!["warp.exe".to_string(), "MiJuego.exe".to_string()];
        cfg.excluded_apps = vec!["WARP".to_string(), "warp.exe".to_string()];
        cfg.sanitize();

        assert_eq!(cfg.excluded_apps, vec!["WARP.exe".to_string()]);
        assert_eq!(cfg.custom_games, vec!["MiJuego.exe".to_string()]);
        assert!(matches_exe_list(&cfg.excluded_apps, "warp.exe"));
    }

    #[test]
    fn sanitize_strips_excluded_and_anticheat_from_auto_hook_games() {
        assert!(anticheat_block_reason("VALORANT-Win64-Shipping.exe").is_some());
        assert!(anticheat_block_reason("EasyAntiCheat_EOS.exe").is_some());
        assert!(anticheat_block_reason("MyDX11Game.exe").is_none());

        let mut cfg = AppConfig::default();
        cfg.excluded_apps = vec!["ExcludedGame.exe".to_string()];
        cfg.auto_hook_games = vec![
            "ExcludedGame.exe".to_string(),
            "valorant.exe".to_string(),
            "MyDX11Game".to_string(),
            "mydx11game.exe".to_string(),
        ];
        cfg.sanitize();
        assert_eq!(cfg.auto_hook_games, vec!["MyDX11Game.exe".to_string()]);
    }
}
