//! Hides the Windows taskbar while the desktop runs, and always gives it
//! back: on exit, on a crash, and the next time anything starts if it was
//! left hidden.

use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn marker() -> std::path::PathBuf {
    cw_core::config_dir().join("taskbar-hidden.txt")
}

fn bars() -> Vec<HWND> {
    let mut v = Vec::new();
    unsafe {
        if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
            v.push(h);
        }
        let mut after: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, after, w!("Shell_SecondaryTrayWnd"), None) {
            if h.0.is_null() {
                break;
            }
            v.push(h);
            after = Some(h);
        }
    }
    v
}

fn state() -> u32 {
    let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut abd) as u32 }
}

fn set_state(s: u32) {
    let mut abd = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, lParam: LPARAM(s as isize), ..Default::default() };
    if let Some(tray) = bars().first() {
        abd.hWnd = *tray;
    }
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut abd);
    }
}

/// Hides the taskbar (and remembers how it was set up).
pub fn hide() {
    if !marker().exists() {
        let _ = std::fs::create_dir_all(cw_core::config_dir());
        let _ = std::fs::write(marker(), state().to_string());
    }
    // Auto-hide frees the space at the bottom for windows.
    set_state(ABS_AUTOHIDE);
    for h in bars() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

/// True if Windows brought the taskbar back on its own.
pub fn reappeared() -> bool {
    bars().iter().any(|h| unsafe { IsWindowVisible(*h).as_bool() })
}

/// Hides the taskbar windows again without changing any setting (changing
/// settings makes Windows re-arrange every window, so that is done once).
pub fn hide_again() {
    for h in bars() {
        unsafe {
            let _ = ShowWindow(h, SW_HIDE);
        }
    }
}

// ---------- knowing whether the last run ended properly ----------

fn running_marker() -> std::path::PathBuf {
    cw_core::config_dir().join("shell-running.txt")
}

/// Call at start. Returns true if the previous run never closed (the PC
/// froze or was switched off), so this run should play it safe.
pub fn begin_run() -> bool {
    let unclean = running_marker().exists();
    let _ = std::fs::create_dir_all(cw_core::config_dir());
    let _ = std::fs::write(running_marker(), std::process::id().to_string());
    unclean
}

/// Call on a clean exit.
pub fn end_run() {
    let _ = std::fs::remove_file(running_marker());
}

/// Shows the taskbar again exactly as it was.
pub fn restore() {
    let before = std::fs::read_to_string(marker()).ok().and_then(|s| s.trim().parse::<u32>().ok());
    if let Some(s) = before {
        set_state(s);
    }
    for h in bars() {
        unsafe {
            let _ = ShowWindow(h, SW_SHOWNA);
        }
    }
    let _ = std::fs::remove_file(marker());
}

/// If a previous run was cut off with the taskbar hidden, bring it back.
pub fn recover() {
    if marker().exists() {
        restore();
    }
}

