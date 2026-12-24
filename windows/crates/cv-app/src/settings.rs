//! What the app itself remembers: the accent and how the sidebar looks. The
//! Mac app keeps these in UserDefaults under the same names. Everything about
//! clips belongs to the engine.
use crate::theme::Accent;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The sidebar's narrowest, usual and widest width.
pub const SIDEBAR: [f32; 3] = [206.0, 220.0, 250.0];

#[derive(Clone, PartialEq, Debug)]
pub struct Settings {
    pub accent: Accent,
    pub show_games: bool,
    pub show_moments: bool,
    pub sidebar_width: f32,
    pub sidebar_open: bool,
    /// From 0 to 1.
    pub player_volume: f32,
    path: Option<PathBuf>,
}

impl Default for Settings {
    /// Kept in memory only.
    fn default() -> Self {
        Self { accent: Accent::Mint, show_games: true, show_moments: true, sidebar_width: SIDEBAR[1], sidebar_open: true, player_volume: 1.0, path: None }
    }
}

/// Beside a library named in the environment, so a test never changes the
/// settings of the installed app.
fn file() -> Option<PathBuf> {
    let var = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    let folder = var("CLIPVAULT_DATA_DIR").or_else(|| {
        if cfg!(windows) { Some(var("APPDATA")?.join("Clipvault")) } else { Some(var("HOME")?.join(".config/clipvault-app")) }
    })?;
    Some(folder.join("app-settings.json"))
}

impl Settings {
    pub fn load() -> Self { file().map(Self::load_from).unwrap_or_default() }

    /// A missing or damaged file gives the defaults.
    pub fn load_from(path: PathBuf) -> Self {
        let saved: Value = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let d = Self::default();
        Self {
            accent: saved["vaultAccent"].as_str().and_then(Accent::from_id).unwrap_or(d.accent),
            show_games: saved["showGameFolders"].as_bool().unwrap_or(true),
            show_moments: saved["showMomentFolders"].as_bool().unwrap_or(true),
            sidebar_width: saved["sidebarWidth"].as_f64().map_or(d.sidebar_width, |w| (w as f32).clamp(SIDEBAR[0], SIDEBAR[2])),
            sidebar_open: saved["sidebarOpen"].as_bool().unwrap_or(true),
            player_volume: saved["playerVolume"].as_f64().map_or(d.player_volume, |v| (v as f32).clamp(0.0, 1.0)),
            path: Some(path),
        }
    }

    /// Writes a new file and swaps it in, so a crash never leaves half of one.
    pub fn save(&self) {
        let Some(path) = &self.path else { return };
        let value = json!({
            "vaultAccent": self.accent.id(), "showGameFolders": self.show_games, "showMomentFolders": self.show_moments,
            "sidebarWidth": self.sidebar_width, "sidebarOpen": self.sidebar_open, "playerVolume": self.player_volume,
        });
        let next = path.with_extension("json.new");
        let _ = path.parent().map(std::fs::create_dir_all);
        if std::fs::write(&next, value.to_string()).is_ok() { let _ = std::fs::rename(&next, path); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_survive_a_restart_and_a_damaged_file() {
        let folder = std::env::temp_dir().join(format!("clipvault-settings-{}", std::process::id()));
        let path = folder.join("app-settings.json");
        let mut s = Settings::load_from(path.clone());
        assert_eq!(s.accent, Accent::Mint);
        (s.accent, s.show_games, s.sidebar_width, s.player_volume) = (Accent::Coral, false, 240.0, 0.25);
        s.save();
        assert_eq!(Settings::load_from(path.clone()), s);
        std::fs::write(&path, "{\"sidebarWidth\": 9000, \"vaultAccent\": 4").unwrap();
        assert_eq!(Settings::load_from(path.clone()), Settings { path: Some(path), ..Settings::default() });
        std::fs::remove_dir_all(folder).unwrap();
    }
}
