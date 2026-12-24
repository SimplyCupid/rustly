use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};
use uuid::Uuid;

use crate::discord_rpc::{DEFAULT_BUTTON_LABEL, DEFAULT_BUTTON_URL};
use crate::models::AppError;

pub const SETTINGS_FILE_NAME: &str = "settings.json";
pub const DEFAULT_ACCENT_COLOR: &str = "#1ED760";
pub const DEFAULT_DISCORD_APP_ID: &str = "1585742627410542774";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct UserConfig {
    pub window_transparency: u8,
    pub menu_opacity: u8,
    pub blur_px: u8,
    pub ambient_glow: u8,
    pub corner_radius: u8,
    pub accent_color: String,
    pub animations_enabled: bool,
    pub show_spectrum: bool,
    pub auto_advance: bool,
    pub discord_enabled: bool,
    pub discord_app_id: String,
    pub discord_lookup_artwork: bool,
    pub discord_button_label: String,
    pub discord_button_url: String,
    pub volume_percent: u8,
}

impl Default for UserConfig {
    fn default() -> Self {
        Self {
            window_transparency: 0,
            menu_opacity: 74,
            blur_px: 36,
            ambient_glow: 0,
            corner_radius: 21,
            accent_color: DEFAULT_ACCENT_COLOR.to_string(),
            animations_enabled: true,
            show_spectrum: true,
            auto_advance: true,
            discord_enabled: true,
            discord_app_id: DEFAULT_DISCORD_APP_ID.to_string(),
            discord_lookup_artwork: true,
            discord_button_label: DEFAULT_BUTTON_LABEL.to_string(),
            discord_button_url: DEFAULT_BUTTON_URL.to_string(),
            volume_percent: 72,
        }
    }
}

fn is_valid_hex_color(value: &str) -> bool {
    let Some(digits) = value.strip_prefix('#') else {
        return false;
    };
    matches!(digits.len(), 3 | 6 | 8) && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

impl UserConfig {
    /// Clamp numeric preferences to valid UI bounds and ensure `accent_color` is a valid hex color.
    pub fn sanitize(&mut self) {
        self.window_transparency = self.window_transparency.min(85);
        self.menu_opacity = self.menu_opacity.clamp(15, 95);
        self.blur_px = self.blur_px.clamp(8, 60);
        self.ambient_glow = self.ambient_glow.min(100);
        self.corner_radius = self.corner_radius.clamp(12, 34);
        self.volume_percent = self.volume_percent.min(100);

        let trimmed_accent = self.accent_color.trim();
        if !trimmed_accent.is_empty() && is_valid_hex_color(trimmed_accent) {
            self.accent_color = trimmed_accent.to_string();
        } else {
            self.accent_color = DEFAULT_ACCENT_COLOR.to_string();
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LoadConfigResponse {
    pub config: UserConfig,
    pub config_dir: String,
    pub config_file: String,
}

fn ensure_writable_dir(dir: &Path) -> bool {
    if fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".rustly-probe-{}", Uuid::new_v4()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn resolve_portable_dir_with(
    exe_dir: Option<&Path>,
    app_config_dir: Option<&Path>,
    folder_name: &str,
) -> PathBuf {
    if let Some(dir) = exe_dir {
        let portable_dir = dir.join(folder_name);
        if ensure_writable_dir(&portable_dir) {
            return portable_dir;
        }
    }
    if let Some(base) = app_config_dir {
        let fallback_dir = base.join(folder_name);
        let _ = fs::create_dir_all(&fallback_dir);
        return fallback_dir;
    }
    let temp_fallback = std::env::temp_dir().join("rustly").join(folder_name);
    let _ = fs::create_dir_all(&temp_fallback);
    temp_fallback
}

fn resolve_portable_dir(app: &AppHandle, folder_name: &str) -> PathBuf {
    let exe_path = std::env::current_exe().ok();
    let exe_dir = exe_path.as_deref().and_then(Path::parent);
    let app_cfg = app.path().app_config_dir().ok();
    resolve_portable_dir_with(exe_dir, app_cfg.as_deref(), folder_name)
}

pub fn resolve_config_dir_with(
    exe_dir: Option<&Path>,
    app_config_dir: Option<&Path>,
) -> PathBuf {
    resolve_portable_dir_with(exe_dir, app_config_dir, "config")
}

/// Prefer portable `<current_exe_dir>/config` when writable, falling back to `<app_config_dir>/config`.
pub fn resolve_config_dir(app: &AppHandle) -> PathBuf {
    resolve_portable_dir(app, "config")
}

pub fn resolve_music_dir_with(
    exe_dir: Option<&Path>,
    app_config_dir: Option<&Path>,
) -> PathBuf {
    resolve_portable_dir_with(exe_dir, app_config_dir, "music")
}

/// Prefer portable `<current_exe_dir>/music` when writable, falling back to `<app_config_dir>/music`.
pub fn resolve_music_dir(app: &AppHandle) -> PathBuf {
    resolve_portable_dir(app, "music")
}

pub fn load_config_from_dir(dir: &Path) -> Result<LoadConfigResponse, AppError> {
    fs::create_dir_all(dir)?;
    let config_file = dir.join(SETTINGS_FILE_NAME);

    match fs::read_to_string(&config_file) {
        Ok(raw) => {
            let mut cfg = serde_json::from_str::<UserConfig>(&raw).unwrap_or_default();
            cfg.sanitize();
            Ok(LoadConfigResponse {
                config: cfg,
                config_dir: dir.to_string_lossy().to_string(),
                config_file: config_file.to_string_lossy().to_string(),
            })
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            save_config_to_dir(dir, UserConfig::default())
        }
        Err(e) => Err(AppError::Io(e)),
    }
}

pub fn save_config_to_dir(dir: &Path, mut cfg: UserConfig) -> Result<LoadConfigResponse, AppError> {
    fs::create_dir_all(dir)?;
    cfg.sanitize();
    let config_file = dir.join(SETTINGS_FILE_NAME);
    let mut pretty = serde_json::to_string_pretty(&cfg)
        .map_err(|e| AppError::Message(format!("Failed to serialize settings JSON: {e}")))?;
    pretty.push('\n');

    let temp_file = dir.join(format!(".settings-{}.tmp", Uuid::new_v4()));
    fs::write(&temp_file, pretty.as_bytes())?;
    if fs::rename(&temp_file, &config_file).is_err() {
        let _ = fs::remove_file(&temp_file);
        fs::write(&config_file, pretty.as_bytes())?;
    }

    Ok(LoadConfigResponse {
        config: cfg,
        config_dir: dir.to_string_lossy().to_string(),
        config_file: config_file.to_string_lossy().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new() -> Self {
            Self(std::env::temp_dir().join(format!("rustly-cfg-{}", Uuid::new_v4())))
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn default_config_uses_zero_window_transparency() {
        let cfg = UserConfig::default();
        assert_eq!(cfg.window_transparency, 0);
        assert_eq!(cfg.menu_opacity, 74);
        assert_eq!(cfg.blur_px, 36);
        assert_eq!(cfg.ambient_glow, 0);
        assert_eq!(cfg.corner_radius, 21);
        assert_eq!(cfg.accent_color, "#1ED760");
        assert!(cfg.animations_enabled);
        assert!(cfg.show_spectrum);
        assert!(cfg.auto_advance);
        assert!(cfg.discord_enabled);
        assert_eq!(cfg.discord_app_id, "1585742627410542774");
        assert!(cfg.discord_lookup_artwork);
        assert_eq!(cfg.discord_button_label, "Download Rustly");
        assert_eq!(cfg.discord_button_url, "https://github.com/SimplyCupid/rustly");
        assert_eq!(cfg.volume_percent, 72);
    }

    #[test]
    fn load_config_from_dir_creates_folder_and_default_settings_without_credentials() {
        let guard = TempDirGuard::new();
        let config_dir = guard.path().join("config");
        assert!(!config_dir.exists());

        let resp = load_config_from_dir(&config_dir).expect("load_config_from_dir should succeed");
        let settings_path = config_dir.join(SETTINGS_FILE_NAME);
        assert!(config_dir.is_dir());
        assert!(settings_path.is_file());
        assert_eq!(resp.config, UserConfig::default());
        assert_eq!(resp.config.window_transparency, 0);
        assert_eq!(resp.config_dir, config_dir.to_string_lossy().as_ref());
        assert_eq!(resp.config_file, settings_path.to_string_lossy().as_ref());

        let raw = fs::read_to_string(&settings_path).expect("settings.json should be readable");
        assert!(raw.contains("\"windowTransparency\": 0"));
        assert!(!raw.contains("accessToken"));
        assert!(!raw.contains("refreshToken"));
        assert!(!raw.contains("playlists"));
        assert!(!raw.contains("clientId"));
    }

    #[test]
    fn save_and_reload_persists_custom_transparency_colors_and_preferences() {
        let guard = TempDirGuard::new();
        let config_dir = guard.path().join("config");

        let custom = UserConfig {
            window_transparency: 42,
            menu_opacity: 88,
            blur_px: 48,
            ambient_glow: 65,
            corner_radius: 28,
            accent_color: "#64D2FF".to_string(),
            animations_enabled: false,
            show_spectrum: false,
            auto_advance: false,
            discord_enabled: false,
            discord_app_id: "998877665544332211".to_string(),
            discord_lookup_artwork: false,
            discord_button_label: "Open Track".to_string(),
            discord_button_url: "https://example.com/rustly".to_string(),
            volume_percent: 35,
        };

        let saved = save_config_to_dir(&config_dir, custom.clone()).expect("save should succeed");
        assert_eq!(saved.config, custom);

        let reloaded = load_config_from_dir(&config_dir).expect("reload should succeed");
        assert_eq!(reloaded.config, custom);
    }

    #[test]
    fn sanitize_clamps_invalid_bounds_and_accent_color() {
        let guard = TempDirGuard::new();
        let config_dir = guard.path().join("config");

        let invalid = UserConfig {
            window_transparency: 240,
            menu_opacity: 3,
            blur_px: 200,
            ambient_glow: 150,
            corner_radius: 4,
            accent_color: "   ".to_string(),
            volume_percent: 255,
            ..UserConfig::default()
        };

        let saved = save_config_to_dir(&config_dir, invalid).expect("save should sanitize");
        assert_eq!(saved.config.window_transparency, 85);
        assert_eq!(saved.config.menu_opacity, 15);
        assert_eq!(saved.config.blur_px, 60);
        assert_eq!(saved.config.ambient_glow, 100);
        assert_eq!(saved.config.corner_radius, 12);
        assert_eq!(saved.config.accent_color, "#1ED760");
        assert_eq!(saved.config.volume_percent, 100);

        // Also test upper/lower opposites and malformed accent color loaded from disk.
        let disk_json = r##"{
  "windowTransparency": 90,
  "menuOpacity": 99,
  "blurPx": 1,
  "ambientGlow": 200,
  "cornerRadius": 99,
  "accentColor": "not-a-hex-color",
  "volumePercent": 120
}"##;
        fs::write(config_dir.join(SETTINGS_FILE_NAME), disk_json).expect("write test json");
        let loaded = load_config_from_dir(&config_dir).expect("load should sanitize");
        assert_eq!(loaded.config.window_transparency, 85);
        assert_eq!(loaded.config.menu_opacity, 95);
        assert_eq!(loaded.config.blur_px, 8);
        assert_eq!(loaded.config.ambient_glow, 100);
        assert_eq!(loaded.config.corner_radius, 34);
        assert_eq!(loaded.config.accent_color, "#1ED760");
        assert_eq!(loaded.config.volume_percent, 100);

        // Valid trimmed hex colors are preserved.
        let mut trimmed_cfg = UserConfig {
            accent_color: "  #0A84FF  ".to_string(),
            ..UserConfig::default()
        };
        trimmed_cfg.sanitize();
        assert_eq!(trimmed_cfg.accent_color, "#0A84FF");
    }

    #[test]
    fn partial_json_uses_defaults_and_atomic_overwrites_leave_no_temp_files() {
        let guard = TempDirGuard::new();
        let config_dir = guard.path().join("config");
        fs::create_dir_all(&config_dir).expect("create temp config dir");

        fs::write(
            config_dir.join(SETTINGS_FILE_NAME),
            r##"{"windowTransparency": 25, "accentColor": "#FF375F"}"##,
        )
        .expect("write partial json");

        let loaded = load_config_from_dir(&config_dir).expect("partial json should deserialize");
        assert_eq!(loaded.config.window_transparency, 25);
        assert_eq!(loaded.config.accent_color, "#FF375F");
        assert_eq!(loaded.config.menu_opacity, 74);
        assert_eq!(loaded.config.volume_percent, 72);

        for step in [10u8, 20, 30, 0] {
            let mut next = loaded.config.clone();
            next.window_transparency = step;
            next.volume_percent = 50 + step;
            save_config_to_dir(&config_dir, next).expect("atomic overwrite should succeed");
        }

        let final_cfg = load_config_from_dir(&config_dir).expect("final load should succeed");
        assert_eq!(final_cfg.config.window_transparency, 0);
        assert_eq!(final_cfg.config.volume_percent, 50);

        let entries: Vec<String> = fs::read_dir(&config_dir)
            .expect("read_dir")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        assert_eq!(entries, vec![SETTINGS_FILE_NAME.to_string()]);
    }

    #[test]
    fn resolve_config_dir_with_prefers_portable_then_fallback() {
        let guard = TempDirGuard::new();
        let portable_root = guard.path().join("portable");
        let fallback_root = guard.path().join("appdata");
        fs::create_dir_all(&portable_root).expect("create portable root");

        let resolved = resolve_config_dir_with(Some(&portable_root), Some(&fallback_root));
        assert_eq!(resolved, portable_root.join("config"));
        assert!(resolved.is_dir());

        let fallback = resolve_config_dir_with(None, Some(&fallback_root));
        assert_eq!(fallback, fallback_root.join("config"));
        assert!(fallback.is_dir());
    }

    #[test]
    fn resolve_music_dir_with_prefers_portable_then_fallback() {
        let guard = TempDirGuard::new();
        let portable_root = guard.path().join("portable");
        let fallback_root = guard.path().join("appdata");
        fs::create_dir_all(&portable_root).expect("create portable root");

        let resolved = resolve_music_dir_with(Some(&portable_root), Some(&fallback_root));
        assert_eq!(resolved, portable_root.join("music"));
        assert!(resolved.is_dir());

        let fallback = resolve_music_dir_with(None, Some(&fallback_root));
        assert_eq!(fallback, fallback_root.join("music"));
        assert!(fallback.is_dir());
    }
}
