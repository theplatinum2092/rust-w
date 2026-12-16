//! Ties every module together and holds the mutable runtime state. All of
//! this runs on the main thread; `focus.rs`'s watcher thread only ever
//! talks to it through the `focus_rx` channel, and the tray only through
//! `tray::pump_events` + the global `MenuEvent` channel — so there's no
//! locking needed anywhere in here.

use std::sync::mpsc::Receiver;

use anyhow::Result;

use crate::config::AppConfig;
use crate::focus::FocusState;
use crate::player::Player;
use crate::tray::{self, Tray, TrayCommand};
use crate::workerw::{self, WallpaperHost};

pub struct App {
    config: AppConfig,
    tray: Tray,
    host: Option<WallpaperHost>,
    player: Option<Player>,
    /// Manual override: user explicitly paused via the tray, independent of
    /// auto-pause/focus state. While set, focus changes won't auto-resume.
    manual_pause: bool,
}

impl App {
    pub fn new() -> Result<Self> {
        let config = AppConfig::load();

        // Attaching to WorkerW can fail (Explorer internals vary by build);
        // treat that as non-fatal — the tray still runs, playback just stays
        // off until the user retries (e.g. by restarting after an Explorer
        // update). This satisfies "handle edge cases without crashing."
        let host = match workerw::attach() {
            Ok(h) => Some(h),
            Err(e) => {
                log::error!("could not attach to desktop (WorkerW): {e:#}");
                None
            }
        };

        let player = match &host {
            Some(h) => match Player::new(h.hwnd) {
                Ok(p) => Some(p),
                Err(e) => {
                    log::error!("could not start mpv player: {e:#}");
                    None
                }
            },
            None => None,
        };

        if let (Some(p), Some(wallpaper)) = (&player, &config.wallpaper_path) {
            if let Err(e) = p.load(wallpaper, config.audio_path.as_deref()) {
                log::error!("failed to resume last wallpaper: {e:#}");
            } else {
                let _ = p.set_muted(config.muted);
                let _ = p.set_volume(config.volume);
            }
        }

        let tray = Tray::build(config.auto_pause)?;

        Ok(Self {
            config,
            tray,
            host,
            player,
            manual_pause: false,
        })
    }

    /// Drains pending tray clicks. Call once per message-loop wakeup.
    pub fn pump_tray(&mut self, tray_tx: &std::sync::mpsc::Sender<TrayCommand>) {
        tray::pump_events(tray_tx);
    }

    pub fn handle_tray_command(&mut self, cmd: TrayCommand) {
        match cmd {
            TrayCommand::PickWallpaper => {
                if let Some(path) = tray::pick_wallpaper_file() {
                    self.config.wallpaper_path = Some(path.clone());
                    self.apply_media();
                    self.save_config();
                }
            }
            TrayCommand::PickAudio => {
                if let Some(path) = tray::pick_audio_file() {
                    self.config.audio_path = Some(path);
                    self.apply_media();
                    self.save_config();
                }
            }
            TrayCommand::ClearAudio => {
                self.config.audio_path = None;
                self.apply_media();
                self.save_config();
            }
            TrayCommand::ToggleAutoPause => {
                self.config.auto_pause = !self.config.auto_pause;
                self.tray.set_auto_pause_checked(self.config.auto_pause);
                // Switching to "force continuous" should immediately resume
                // if we were only paused because of focus, not a manual pause.
                if !self.config.auto_pause && !self.manual_pause {
                    self.resume();
                }
                self.save_config();
            }
            TrayCommand::TogglePlayPause => {
                self.manual_pause = !self.manual_pause;
                if self.manual_pause {
                    self.pause();
                } else {
                    self.resume();
                }
            }
            TrayCommand::Quit => {
                self.save_config();
                unsafe {
                    windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                }
            }
        }
    }

    pub fn handle_focus_change(&mut self, state: FocusState) {
        if !self.config.auto_pause || self.manual_pause {
            return; // user forced continuous playback, or paused manually
        }
        match state {
            FocusState::Desktop => self.resume(),
            FocusState::OtherApp => self.pause(),
        }
    }

    fn apply_media(&mut self) {
        let Some(player) = &self.player else { return };
        let Some(wallpaper) = &self.config.wallpaper_path else { return };
        if let Err(e) = player.load(wallpaper, self.config.audio_path.as_deref()) {
            log::error!("failed to load media: {e:#}");
            return;
        }
        if self.manual_pause {
            let _ = player.pause();
        }
    }

    fn pause(&self) {
        if let Some(p) = &self.player {
            if let Err(e) = p.pause() {
                log::warn!("pause failed: {e:#}");
            }
        }
        self.tray.set_play_pause_label(true);
    }

    fn resume(&self) {
        if let Some(p) = &self.player {
            if self.config.wallpaper_path.is_some() {
                if let Err(e) = p.resume() {
                    log::warn!("resume failed: {e:#}");
                }
            }
        }
        self.tray.set_play_pause_label(false);
    }

    fn save_config(&self) {
        if let Err(e) = self.config.save() {
            log::warn!("could not persist config: {e:#}");
        }
    }

    pub fn has_host(&self) -> bool {
        self.host.is_some()
    }
}

/// Drains the focus-change channel without blocking; call alongside `pump_tray`.
pub fn drain_focus(rx: &Receiver<FocusState>, app: &mut App) {
    while let Ok(state) = rx.try_recv() {
        app.handle_focus_change(state);
    }
}
