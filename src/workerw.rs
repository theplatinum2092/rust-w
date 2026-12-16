//! Attaches a borderless host window behind the desktop icons, by parenting it
//! into Explorer's hidden `WorkerW` window — the same trick every Windows live
//! wallpaper tool (Wallpaper Engine, Lively, etc.) relies on, since Microsoft
//! has no public API for this. mpv renders into this host window via `wid`.
//!
//! This is inherently fragile against future Explorer changes; every step is
//! checked and returns an error instead of panicking, so a failed attach just
//! means "no wallpaper today," not a crash.

use anyhow::{anyhow, Result};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::HBRUSH;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, EnumWindows, FindWindowExW, FindWindowW, GetSystemMetrics,
    RegisterClassExW, SendMessageTimeoutW, SetParent, ShowWindow, CS_HREDRAW, CS_VREDRAW,
    SMTO_NORMAL, SM_CXSCREEN, SM_CYSCREEN, SW_SHOW, WNDCLASSEXW, WS_CHILD, WS_EX_NOACTIVATE,
    WS_EX_TOOLWINDOW, WS_VISIBLE,
};

const HOST_CLASS: PCWSTR = windows::core::w!("RustWHostWindow");

/// The result of a successful attach: the host HWND mpv should render into,
/// plus the screen size it was sized to (primary monitor, for simplicity —
/// see README for the multi-monitor extension point).
pub struct WallpaperHost {
    pub hwnd: HWND,
    pub width: i32,
    pub height: i32,
}

pub fn attach() -> Result<WallpaperHost> {
    let worker = find_or_spawn_workerw()?;
    let hwnd = create_host_window(worker)?;
    let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
    Ok(WallpaperHost { hwnd, width, height })
}

/// Explorer's `Progman` window understands an (undocumented) message that
/// forces it to spawn a `WorkerW` sibling behind the desktop icons. We send
/// that, then enumerate top-level windows to find the `WorkerW` that sits
/// next to `SHELLDLL_DefView` (the icons layer) — that's the one we want.
fn find_or_spawn_workerw() -> Result<HWND> {
    unsafe {
        let progman = FindWindowW(windows::core::w!("Progman"), PCWSTR::null())?;
        if progman.0.is_null() {
            return Err(anyhow!("Progman window not found — unexpected desktop shell"));
        }

        // Undocumented message (0x052C) that asks Explorer to create WorkerW.
        // Harmless if it already exists; errors here are non-fatal, we just
        // fall through to the enumeration below either way.
        let _ = SendMessageTimeoutW(
            progman,
            0x052C,
            WPARAM(0xD),
            LPARAM(0x1),
            SMTO_NORMAL,
            1000,
            None,
        );

        let mut found: HWND = HWND(std::ptr::null_mut());
        let _ = EnumWindows(
            Some(enum_find_workerw),
            LPARAM(&mut found as *mut HWND as isize),
        );

        if found.0.is_null() {
            return Err(anyhow!(
                "could not locate WorkerW behind the desktop icons (Explorer layout changed?)"
            ));
        }
        Ok(found)
    }
}

unsafe extern "system" fn enum_find_workerw(hwnd: HWND, lparam: LPARAM) -> windows::Win32::Foundation::BOOL {
    use windows::Win32::Foundation::BOOL;

    let shell_view = FindWindowExW(
        Some(hwnd),
        None,
        windows::core::w!("SHELLDLL_DefView"),
        PCWSTR::null(),
    );
    if let Ok(shell_view) = shell_view {
        if !shell_view.0.is_null() {
            // The WorkerW we want is the *next* top-level window after this
            // one, not a child of it — find it as a sibling via FindWindowEx
            // starting the search after `hwnd`.
            if let Ok(worker) = FindWindowExW(
                None,
                Some(hwnd),
                windows::core::w!("WorkerW"),
                PCWSTR::null(),
            ) {
                if !worker.0.is_null() {
                    let out = lparam.0 as *mut HWND;
                    *out = worker;
                    return BOOL(0); // stop enumerating, we found it
                }
            }
        }
    }
    BOOL(1) // keep enumerating
}

/// Creates our own minimal, borderless, click-through-free child window and
/// parents it into the WorkerW layer. mpv is pointed at this HWND via `wid`.
fn create_host_window(worker: HWND) -> Result<HWND> {
    unsafe {
        let hmodule = GetModuleHandleW(None)?;
        let hinstance: HINSTANCE = hmodule.into();

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(host_wndproc),
            hInstance: hinstance,
            hbrBackground: HBRUSH(std::ptr::null_mut()),
            lpszClassName: HOST_CLASS,
            ..Default::default()
        };
        // Ignore "already registered" — benign on process restart edge cases.
        let _ = RegisterClassExW(&wc);

        let width = GetSystemMetrics(SM_CXSCREEN);
        let height = GetSystemMetrics(SM_CYSCREEN);

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            HOST_CLASS,
            windows::core::w!("Rust-w Wallpaper Surface"),
            WS_CHILD | WS_VISIBLE,
            0,
            0,
            width,
            height,
            Some(worker),
            None,
            Some(hinstance),
            None,
        )?;

        if hwnd.0.is_null() {
            return Err(anyhow!("CreateWindowExW returned a null host window"));
        }

        // Re-parent explicitly in case WS_CHILD creation didn't fully attach
        // (some Explorer builds need this second nudge).
        let _ = SetParent(hwnd, Some(worker));
        let _ = ShowWindow(hwnd, SW_SHOW);

        Ok(hwnd)
    }
}

unsafe extern "system" fn host_wndproc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // We render nothing ourselves — mpv owns this HWND's client area via its
    // `wid` embedding. Just pass everything through to the default handler.
    DefWindowProcW(hwnd, msg, wparam, lparam)
}
