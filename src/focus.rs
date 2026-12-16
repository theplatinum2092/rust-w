//! Watches which window has focus and tells the app when to auto-pause
//! (some other app is active) vs. auto-resume (back at the desktop).
//!
//! Implementation note: this polls `GetForegroundWindow` on a background
//! thread every 200ms rather than using `SetWinEventHook`. A hook is more
//! "correct" Win32 style, but it must pump messages on the thread that
//! installed it and is fiddly to tear down cleanly from a worker thread;
//! a cheap poll is simpler, nearly as responsive (200ms is imperceptible
//! for a wallpaper), and costs essentially nothing at idle. If sub-50ms
//! reaction time is ever needed, swap this loop for `SetWinEventHook`
//! (EVENT_SYSTEM_FOREGROUND) on the main thread instead.

use std::sync::mpsc::Sender;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetForegroundWindow, PostThreadMessageW, WM_APP,
};

const POLL_INTERVAL: Duration = Duration::from_millis(200);
/// Posted to the main thread's message queue whenever we send a new
/// `FocusState`, so the main loop's blocking `GetMessageW` wakes up
/// immediately instead of waiting for the next OS message (keeps the app
/// fully idle — 0% CPU — between real events).
pub const WAKE_MSG: u32 = WM_APP + 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusState {
    /// Desktop (or nothing) is focused — safe to render/play the wallpaper.
    Desktop,
    /// Some other application window is focused — should be paused.
    OtherApp,
}

/// Window classes that count as "the desktop" rather than "an app".
/// `Progman` and `WorkerW` are the desktop/icon layer itself; our own host
/// window class also counts, since mpv embedding can briefly steal focus.
const DESKTOP_CLASSES: &[&str] = &["Progman", "WorkerW", "RustWHostWindow"];

/// Spawns the watcher thread. Sends a `FocusState` on `tx` every time the
/// desktop/app focus boundary is crossed (not on every poll — only on
/// change), so the receiver can just react to transitions. `main_thread_id`
/// (from `GetCurrentThreadId()` on the main thread) lets us wake its
/// blocking message loop immediately instead of it idling.
pub fn spawn_watcher(tx: Sender<FocusState>, main_thread_id: u32) {
    thread::spawn(move || {
        let mut last: Option<FocusState> = None;
        loop {
            let current = classify_foreground();
            if last != Some(current) {
                // A send error just means the receiver (app) has shut down;
                // exit the thread quietly rather than looping forever.
                if tx.send(current).is_err() {
                    return;
                }
                unsafe {
                    let _ = PostThreadMessageW(
                        main_thread_id,
                        WAKE_MSG,
                        windows::Win32::Foundation::WPARAM(0),
                        windows::Win32::Foundation::LPARAM(0),
                    );
                }
                last = Some(current);
            }
            thread::sleep(POLL_INTERVAL);
        }
    });
}

fn classify_foreground() -> FocusState {
    let hwnd: HWND = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        // No window has focus at all — treat like the desktop.
        return FocusState::Desktop;
    }

    let class = window_class_name(hwnd);
    if DESKTOP_CLASSES.iter().any(|c| *c == class) {
        FocusState::Desktop
    } else {
        FocusState::OtherApp
    }
}

fn window_class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}
