use std::collections::HashMap;
use std::path::{Path, PathBuf};

use nigito_core::ThemeMode;
use serde::{Deserialize, Serialize};

/// Maximum number of recent repositories remembered in the welcome view.
pub const MAX_RECENT_REPOS: usize = 10;

pub const DEFAULT_LEFT_PANEL_WIDTH: u16 = 248;
pub const DEFAULT_RIGHT_PANEL_WIDTH: u16 = 356;

fn default_left_panel_width() -> u16 {
    DEFAULT_LEFT_PANEL_WIDTH
}

fn default_right_panel_width() -> u16 {
    DEFAULT_RIGHT_PANEL_WIDTH
}

/// User workspace state persisted under XDG config (`~/.config/nigito/settings.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub open_repos: Vec<PathBuf>,
    #[serde(default)]
    pub active_repo: Option<PathBuf>,
    #[serde(default)]
    pub recent_repos: Vec<PathBuf>,
    #[serde(default)]
    pub default_ssh_key: Option<PathBuf>,
    #[serde(default)]
    pub repo_ssh_keys: HashMap<PathBuf, PathBuf>,
    #[serde(default = "default_left_panel_width")]
    pub left_panel_width: u16,
    #[serde(default = "default_right_panel_width")]
    pub right_panel_width: u16,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            open_repos: Vec::new(),
            active_repo: None,
            recent_repos: Vec::new(),
            default_ssh_key: None,
            repo_ssh_keys: HashMap::new(),
            left_panel_width: DEFAULT_LEFT_PANEL_WIDTH,
            right_panel_width: DEFAULT_RIGHT_PANEL_WIDTH,
        }
    }
}

/// Persistence port (DIP) so settings storage can be swapped or mocked in tests.
pub trait SettingsStore: Send + Sync {
    fn load(&self) -> AppSettings;
    fn save(&self, settings: &AppSettings) -> Result<(), String>;
}

/// Atomic JSON settings store adhering to XDG Base Directory specification on Linux
/// and Application Support on macOS.
#[derive(Debug, Clone)]
pub struct JsonFileSettingsStore {
    path: PathBuf,
}

impl JsonFileSettingsStore {
    #[must_use]
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Resolves the default OS-appropriate configuration file path.
    #[must_use]
    pub fn default_config_path() -> PathBuf {
        #[cfg(target_os = "macos")]
        {
            if let Ok(home) = std::env::var("HOME") {
                return PathBuf::from(home)
                    .join("Library")
                    .join("Application Support")
                    .join("NiGiTo")
                    .join("settings.json");
            }
        }

        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            return PathBuf::from(xdg).join("nigito").join("settings.json");
        }

        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("nigito")
                .join("settings.json");
        }

        PathBuf::from("nigito-settings.json")
    }

    #[must_use]
    pub fn for_default_location() -> Self {
        Self::new(Self::default_config_path())
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl SettingsStore for JsonFileSettingsStore {
    fn load(&self) -> AppSettings {
        let Ok(raw) = std::fs::read_to_string(&self.path) else {
            return AppSettings::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    fn save(&self, settings: &AppSettings) -> Result<(), String> {
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|err| format!("failed to create config directory: {err}"))?;
        }

        let serialized = serde_json::to_string_pretty(settings)
            .map_err(|err| format!("failed to serialize settings: {err}"))?;

        // Atomic write via sibling temp file + rename to avoid partial writes on crash.
        let tmp_path = self.path.with_extension("json.tmp");
        std::fs::write(&tmp_path, serialized)
            .map_err(|err| format!("failed to write temporary settings file: {err}"))?;
        std::fs::rename(&tmp_path, &self.path)
            .map_err(|err| format!("failed to finalize settings file: {err}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    fn unique_temp_settings_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir()
            .join(format!("nigito-test-{tag}-{nanos}"))
            .join("settings.json")
    }

    #[test]
    fn round_trips_settings_atomically() {
        let path = unique_temp_settings_path("roundtrip");
        let store = JsonFileSettingsStore::new(path.clone());

        let original = AppSettings {
            theme_mode: ThemeMode::Light,
            open_repos: vec![PathBuf::from("/repos/NiGiTo"), PathBuf::from("/repos/ShopCart")],
            active_repo: Some(PathBuf::from("/repos/ShopCart")),
            recent_repos: vec![PathBuf::from("/repos/NiGiTo")],
            default_ssh_key: Some(PathBuf::from("/home/dev/.ssh/id_ed25519")),
            repo_ssh_keys: HashMap::new(),
            left_panel_width: 280,
            right_panel_width: 400,
        };

        store.save(&original).expect("save succeeds");
        let loaded = store.load();
        assert_eq!(loaded, original);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn corrupt_json_falls_back_to_default_safely() {
        let path = unique_temp_settings_path("corrupt");
        std::fs::create_dir_all(path.parent().unwrap()).expect("create temp dir");
        std::fs::write(&path, "{ invalid json").expect("write corrupt file");

        let store = JsonFileSettingsStore::new(path.clone());
        assert_eq!(store.load(), AppSettings::default());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
