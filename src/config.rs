//! Persisted app settings: last wallpaper/audio file and the auto-pause toggle.
//! Stored as JSON in %APPDATA%\rust-w\config.json so settings survive restarts.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    /// Path to the live wallpaper media file (video/gif/image). None = nothing loaded.
    pub wallpaper_path: Option<String>,
    /// Optional external audio file played alongside the wallpaper.
    pub audio_path: Option<String>,
    /// If true, rendering + audio auto-pause whenever another window is focused,
    /// and resume when the desktop regains focus. If false, playback is continuous
    /// regardless of what's focused ("force continuous playback").
    pub auto_pause: bool,
    /// Muted state, independent of pause.
    pub muted: bool,
    /// Volume 0-100.
    pub volume: i64,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            wallpaper_path: None,
            audio_path: None,
            auto_pause: true,
            muted: false,
            volume: 70,
        }
    }
}

fn config_path() -> Result<PathBuf> {
    let dirs = directories::ProjectDirs::from("dev", "rust-w", "rust-w")
        .context("could not resolve a config directory for this platform")?;
    let dir = dirs.config_dir();
    fs::create_dir_all(dir).context("creating config directory")?;
    Ok(dir.join("config.json"))
}

impl AppConfig {
    /// Load the saved config, or fall back to defaults if none exists / it's unreadable.
    /// Never panics — a corrupt config file should not crash the wallpaper engine.
    pub fn load() -> Self {
        match Self::try_load() {
            Ok(cfg) => cfg,
            Err(e) => {
                log::warn!("falling back to default config: {e:#}");
                Self::default()
            }
        }
    }

    fn try_load() -> Result<Self> {
        let path = config_path()?;
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(&path).context("reading config.json")?;
        let cfg: AppConfig = serde_json::from_str(&raw).context("parsing config.json")?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path()?;
        let raw = serde_json::to_string_pretty(self)?;
        fs::write(&path, raw).context("writing config.json")?;
        Ok(())
    }
}
