// Rust-w only targets Windows: it drives Win32 directly (WorkerW attach,
// foreground-window watching) and there's no cross-platform wallpaper API
// to fall back to.
#![cfg(windows)]
// A tray app has no console to show, and no need for one once running.
#![windows_subsystem = "windows"]

mod app;
mod config;
mod focus;
mod player;
mod tray;
mod workerw;

use std::sync::mpsc;

use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, GetMessageW, TranslateMessage, MSG, WM_QUIT,
};

fn main() {
    init_logging();

    let mut app = match app::App::new() {
        Ok(a) => a,
        Err(e) => {
            log::error!("fatal startup error: {e:#}");
            // Nothing to show the user without a window; the error is in
            // the log file so it's debuggable rather than silently vanishing.
            return;
        }
    };
    if !app.has_host() {
        log::warn!(
            "running without a desktop surface attached — the tray works, \
             but nothing will render until this is fixed (see log above)"
        );
    }

    let (tray_tx, tray_rx) = mpsc::channel::<tray::TrayCommand>();
    let (focus_tx, focus_rx) = mpsc::channel::<focus::FocusState>();

    let main_thread_id = unsafe { GetCurrentThreadId() };
    focus::spawn_watcher(focus_tx, main_thread_id);

    run_message_loop(&mut app, &tray_tx, &tray_rx, &focus_rx);
}

/// A blocking `GetMessageW` loop: 0% CPU while nothing is happening. It
/// wakes on real window messages (tray clicks route through here too) and
/// on the explicit wake message the focus watcher posts after a transition.
fn run_message_loop(
    app: &mut app::App,
    tray_tx: &mpsc::Sender<tray::TrayCommand>,
    tray_rx: &mpsc::Receiver<tray::TrayCommand>,
    focus_rx: &mpsc::Receiver<focus::FocusState>,
) {
    let mut msg = MSG::default();
    loop {
        let ok = unsafe { GetMessageW(&mut msg, None, 0, 0) };
        match ok.0 {
            0 => break,  // WM_QUIT
            -1 => break, // error — don't spin forever on a broken queue
            _ => {}
        }

        if msg.message == WM_QUIT {
            break;
        }

        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        // Whatever woke us (a tray click, our focus-watcher's wake message,
        // or something unrelated) — cheaply drain both channels every time.
        app.pump_tray(tray_tx);
        while let Ok(cmd) = tray_rx.try_recv() {
            app.handle_tray_command(cmd);
        }
        app::drain_focus(focus_rx, app);
    }
}

fn init_logging() {
    use simplelog::*;

    let Some(dirs) = directories::ProjectDirs::from("dev", "rust-w", "rust-w") else {
        return;
    };
    let dir = dirs.data_local_dir();
    let _ = std::fs::create_dir_all(dir);
    let log_path = dir.join("rust-w.log");

    if let Ok(file) = std::fs::File::create(&log_path) {
        let _ = WriteLogger::init(LevelFilter::Info, Config::default(), file);
    }
}
