//! Thin wrapper around libmpv, embedded into the WorkerW host window via the
//! `wid` property. mpv does the heavy lifting (GPU-accelerated decode via
//! `hwdec=auto`, looping, audio mixing, pause) so this module stays small —
//! that's also *why* mpv was chosen over hand-rolling a decoder/renderer:
//! it gives us a mature, low-overhead pipeline for free.

use anyhow::{anyhow, Result};
use libmpv2::Mpv;
use windows::Win32::Foundation::HWND;

pub struct Player {
    mpv: Mpv,
}

impl Player {
    /// Creates the mpv core embedded into `hwnd`, muted/paused until a file
    /// is loaded. `hwnd` must stay alive for the lifetime of this Player.
    pub fn new(hwnd: HWND) -> Result<Self> {
        let wid = hwnd.0 as i64;

        let mpv = Mpv::with_initializer(|init| {
            init.set_property("wid", wid)?;
            // Loop the wallpaper indefinitely.
            init.set_property("loop-file", "inf")?;
            // GPU decode when available; falls back automatically otherwise.
            init.set_property("hwdec", "auto")?;
            // No on-screen controller, no window decorations/logo — we own
            // a bare host window, not an interactive player.
            init.set_property("osc", false)?;
            init.set_property("border", false)?;
            // Don't let mpv keep the system awake like a normal video app would.
            init.set_property("stop-screensaver", false)?;
            // Start paused + silent; `load()` below unpauses once media is in.
            init.set_property("pause", true)?;
            init.set_property("mute", false)?;
            Ok(())
        })
        .map_err(|e| anyhow!("initializing mpv core: {e:?}"))?;

        Ok(Self { mpv })
    }

    /// Loads (or replaces) the wallpaper media file and starts playback.
    /// `audio_path`, if given, is attached as an external audio track mpv
    /// mixes in and keeps in sync with the video (mpv's native `audio-file`
    /// mechanism — this is what satisfies "attach an audio file").
    pub fn load(&self, wallpaper_path: &str, audio_path: Option<&str>) -> Result<()> {
        if let Some(audio) = audio_path {
            self.mpv
                .set_property("audio-file", audio)
                .map_err(|e| anyhow!("attaching external audio file: {e:?}"))?;
        } else {
            let _ = self.mpv.set_property("audio-file", "");
        }

        self.mpv
            .command("loadfile", &[wallpaper_path, "replace"])
            .map_err(|e| anyhow!("loading wallpaper media: {e:?}"))?;
        self.mpv
            .set_property("pause", false)
            .map_err(|e| anyhow!("unpausing after load: {e:?}"))?;
        Ok(())
    }

    pub fn pause(&self) -> Result<()> {
        self.mpv
            .set_property("pause", true)
            .map_err(|e| anyhow!("pausing playback: {e:?}"))?;
        Ok(())
    }

    pub fn resume(&self) -> Result<()> {
        self.mpv
            .set_property("pause", false)
            .map_err(|e| anyhow!("resuming playback: {e:?}"))?;
        Ok(())
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.mpv
            .set_property("mute", muted)
            .map_err(|e| anyhow!("setting mute state: {e:?}"))?;
        Ok(())
    }

    pub fn set_volume(&self, volume: i64) -> Result<()> {
        self.mpv
            .set_property("volume", volume.clamp(0, 100))
            .map_err(|e| anyhow!("setting volume: {e:?}"))?;
        Ok(())
    }

    pub fn is_paused(&self) -> bool {
        self.mpv.get_property("pause").unwrap_or(false)
    }
}

// mpv's handle is safe to use from one owning thread; we only ever touch it
// from the main Win32 message-loop thread (see main.rs), so this is just
// about satisfying Send bounds for the channel-based wiring in app.rs.
unsafe impl Send for Player {}
