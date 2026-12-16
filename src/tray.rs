//! The entire "UI" for Rust-w: a system tray icon with a context menu.
//! No window, no GUI framework event loop of its own — this is what "simple,
//! minimal, performance-first" means in practice: near-zero idle cost, and
//! file selection reuses the OS's native picker (via `rfd`) instead of us
//! building one.

use anyhow::Result;
use std::sync::mpsc::Sender;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

/// Commands the tray can ask the main app to perform. Kept deliberately
/// coarse — the tray only *asks*, `app.rs` decides what's actually valid
/// (e.g. ignoring a stray resume while no media is loaded).
pub enum TrayCommand {
    PickWallpaper,
    PickAudio,
    ClearAudio,
    ToggleAutoPause,
    TogglePlayPause,
    Quit,
}

/// Owns the tray icon + menu item handles so we can update checkmarks later
/// (e.g. reflect the current auto-pause state without rebuilding the menu).
pub struct Tray {
    _icon: TrayIcon, // kept alive for the icon's lifetime; never read again
    auto_pause_item: CheckMenuItem,
    play_pause_item: MenuItem,
}

impl Tray {
    pub fn build(auto_pause_default: bool) -> Result<Self> {
        let menu = Menu::new();

        let pick_wallpaper = MenuItem::new("Select Wallpaper…", true, None);
        let pick_audio = MenuItem::new("Select Audio…", true, None);
        let clear_audio = MenuItem::new("Clear Audio", true, None);
        let play_pause_item = MenuItem::new("Pause", true, None);
        let auto_pause_item =
            CheckMenuItem::new("Auto-pause when app is focused", true, auto_pause_default, None);
        let quit_item = MenuItem::new("Quit Rust-w", true, None);

        menu.append_items(&[
            &pick_wallpaper,
            &pick_audio,
            &clear_audio,
            &PredefinedMenuItem::separator(),
            &play_pause_item,
            &auto_pause_item,
            &PredefinedMenuItem::separator(),
            &quit_item,
        ])?;

        // Ids are stable per-item for the process lifetime; stash them so the
        // dispatch loop (below) can map incoming events back to commands.
        let ids = Ids {
            pick_wallpaper: pick_wallpaper.id().clone(),
            pick_audio: pick_audio.id().clone(),
            clear_audio: clear_audio.id().clone(),
            play_pause: play_pause_item.id().clone(),
            auto_pause: auto_pause_item.id().clone(),
            quit: quit_item.id().clone(),
        };
        IDS.set(ids).ok();

        let icon = build_fallback_icon();
        let tray = TrayIconBuilder::new()
            .with_menu(Box::new(menu))
            .with_tooltip("Rust-w — live wallpaper")
            .with_icon(icon)
            .build()?;

        Ok(Self {
            _icon: tray,
            auto_pause_item,
            play_pause_item,
        })
    }

    pub fn set_auto_pause_checked(&self, checked: bool) {
        self.auto_pause_item.set_checked(checked);
    }

    pub fn set_play_pause_label(&self, paused: bool) {
        self.play_pause_item
            .set_text(if paused { "Resume" } else { "Pause" });
    }
}

/// Call once per message-loop iteration (non-blocking) to drain tray menu
/// clicks and translate them into `TrayCommand`s on `tx`.
pub fn pump_events(tx: &Sender<TrayCommand>) {
    let Some(ids) = IDS.get() else { return };
    let receiver = MenuEvent::receiver();
    while let Ok(event) = receiver.try_recv() {
        let cmd = if event.id == ids.pick_wallpaper {
            Some(TrayCommand::PickWallpaper)
        } else if event.id == ids.pick_audio {
            Some(TrayCommand::PickAudio)
        } else if event.id == ids.clear_audio {
            Some(TrayCommand::ClearAudio)
        } else if event.id == ids.play_pause {
            Some(TrayCommand::TogglePlayPause)
        } else if event.id == ids.auto_pause {
            Some(TrayCommand::ToggleAutoPause)
        } else if event.id == ids.quit {
            Some(TrayCommand::Quit)
        } else {
            None
        };
        if let Some(cmd) = cmd {
            let _ = tx.send(cmd);
        }
    }
}

/// Opens the native "pick a wallpaper" file dialog. Blocking — only ever
/// called from a tray click, so a brief block is invisible to the user.
pub fn pick_wallpaper_file() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Choose a live wallpaper")
        .add_filter("Video / GIF / Image", &[
            "mp4", "mkv", "webm", "mov", "avi", "gif", "png", "jpg", "jpeg",
        ])
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

pub fn pick_audio_file() -> Option<String> {
    rfd::FileDialog::new()
        .set_title("Choose an audio track")
        .add_filter("Audio", &["mp3", "wav", "flac", "ogg", "m4a"])
        .pick_file()
        .map(|p| p.to_string_lossy().into_owned())
}

struct Ids {
    pick_wallpaper: tray_icon::menu::MenuId,
    pick_audio: tray_icon::menu::MenuId,
    clear_audio: tray_icon::menu::MenuId,
    play_pause: tray_icon::menu::MenuId,
    auto_pause: tray_icon::menu::MenuId,
    quit: tray_icon::menu::MenuId,
}

static IDS: std::sync::OnceLock<Ids> = std::sync::OnceLock::new();

/// A tiny generated 16x16 icon (solid color) so the app doesn't depend on a
/// bundled .ico asset. Swap for `Icon::from_path("assets/icon.ico", None)`
/// once you have real art — see README.
fn build_fallback_icon() -> Icon {
    const SIZE: u32 = 16;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for _ in 0..(SIZE * SIZE) {
        rgba.extend_from_slice(&[64, 160, 255, 255]); // a flat blue square
    }
    Icon::from_rgba(rgba, SIZE, SIZE).expect("static fallback icon is well-formed")
}
