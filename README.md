# Rust-w

A lightweight, performance-first live wallpaper engine for Windows, written in Rust.

No GUI framework, no idle CPU burn by design: the entire interface is a system
tray icon, and the process sits at ~0% CPU / a few MB of RAM when nothing is
changing on screen.

## Architecture

```
src/
  main.rs      entry point: logging setup, spawns the focus watcher,
               runs a blocking Win32 message loop (GetMessageW) — the
               process is asleep until something actually happens
  app.rs       orchestrator: owns config + player + tray state, routes
               tray clicks and focus-change events into actions
  config.rs    JSON settings persisted to %LOCALAPPDATA%\rust-w\config.json
               (last wallpaper/audio path, auto-pause toggle, volume)
  workerw.rs   the WorkerW trick: asks Explorer's Progman window to spawn
               its hidden WorkerW layer, finds it, and parents a borderless
               host window into it — this is what puts the wallpaper
               behind the desktop icons
  player.rs    wraps libmpv, embedded into the host window via mpv's `wid`
               property; handles load/pause/resume/mute/volume and
               attaching an external audio file in sync with the video
  focus.rs     background thread polling GetForegroundWindow every 200ms,
               classifying it as "Desktop" or "OtherApp", and only
               notifying the main thread on a state *change* (via an
               mpsc channel + PostThreadMessageW wake-up)
  tray.rs      the tray icon + menu (Select Wallpaper, Select Audio,
               Clear Audio, Pause/Resume, Auto-pause toggle, Quit), using
               native OS file pickers via `rfd`
```

### Why mpv instead of hand-rolled decoding?

Reimplementing a video decoder/compositor on top of Media Foundation or
DirectX from scratch is a multi-month project on its own, and would very
likely end up *slower* and less format-compatible than the alternative:
embedding `libmpv`. mpv already does GPU-accelerated decode (`hwdec=auto`),
efficient presentation, looping, and audio mixing — including mixing in a
second, independent audio file in sync with the video, which is exactly
the "attach an audio file" requirement. This keeps `player.rs` under 100
lines instead of several thousand, while still being genuinely
high-performance, because the heavy lifting is done by a renderer that's
already optimized for exactly this job.

### How "behind the desktop icons" works

Windows has no public, documented API for this. Every live-wallpaper tool
(Wallpaper Engine, Lively Wallpaper, etc.) uses the same undocumented
trick, implemented here in `workerw.rs`:

1. Find Explorer's `Progman` window.
2. Send it an undocumented message (`0x052C`) that makes it spawn a
   `WorkerW` sibling window behind the desktop-icons layer.
3. Enumerate top-level windows to find the specific `WorkerW` that sits
   next to the `SHELLDLL_DefView` (icons) window.
4. Create our own window and reparent it into that `WorkerW`.
5. Point mpv's renderer at that window via the `wid` property.

Because this depends on Explorer's internal window layout, it can
occasionally break across major Windows updates. Every step returns a
`Result` instead of panicking — if the attach fails, Rust-w logs the error
and keeps running as a tray-only app rather than crashing (requirement 3).

### Auto-pause behavior

`focus.rs` watches which window is in the foreground. The desktop itself
(`Progman`/`WorkerW`) and our own host window don't count as "an app" —
anything else does. On every transition it notifies `app.rs`, which:

- pauses rendering *and* audio (`player.pause()`, which pauses mpv
  entirely — no decode/present work happens while paused) when another
  app is focused, and
- resumes both when focus returns to the desktop,

unless the tray's **"Auto-pause when app is focused"** checkbox is
unticked, in which case playback runs continuously regardless of focus —
or the user has manually paused from the tray, which takes precedence
over focus changes either way.

## Building

Windows only — this links directly against Win32 APIs and mpv, so it
can't be cross-compiled from Linux/macOS in any meaningful way.

1. Install Rust (stable) via <https://rustup.rs>.
2. Install `mpv`'s shared library so `libmpv2`'s build script can link
   against it. The simplest route on Windows is via
   [MSYS2](https://www.msys2.org/):
   ```
   pacman -S mingw-w64-x86_64-mpv
   ```
   and make sure that MSYS2 `mingw64/bin` (containing `libmpv-2.dll`) is
   on your `PATH` at build *and* run time. Alternatively, grab a prebuilt
   `libmpv` dev package and point `LIBMPV_LIB_DIR` at it.
3. Build:
   ```
   cargo build --release
   ```
4. The binary (`target\release\rust-w.exe`) is a normal Win32 GUI app —
   double-click to run; it appears as a tray icon. Right-click the tray
   icon to pick a wallpaper file (video, gif, or image) and, optionally,
   an audio file.

## Known limitations / next steps

- **Single (primary) monitor.** `workerw.rs` sizes the host window to
  `GetSystemMetrics(SM_CXSCREEN/SM_CYSCREEN)`, i.e. the primary display.
  Multi-monitor support means enumerating monitors (`EnumDisplayMonitors`)
  and creating one host window + mpv instance per monitor — the existing
  `WallpaperHost`/`Player` split was kept deliberately so this is additive,
  not a rewrite.
- **Focus classification is coarse.** Any non-desktop foreground window
  (including, e.g., File Explorer windows) triggers a pause. If you want
  Explorer windows to *not* count as "an app," add their class
  (`CabinetWClass`) to `DESKTOP_CLASSES` in `focus.rs`.
- **No bundled icon.** `tray.rs` generates a flat-color placeholder icon
  at runtime so the project has no binary asset dependencies. Swap
  `build_fallback_icon()` for `Icon::from_path("assets/icon.ico", None)`
  once you have real artwork.
- **Static images and GIFs** play fine through mpv (it treats a still
  image as a single looping "frame" and a GIF as a normal looped clip),
  but if you want a *lower-overhead* path for plain static wallpapers
  specifically (no mpv/codec overhead at all), that's a good candidate
  for a second, simpler GDI-based code path in `player.rs`.
