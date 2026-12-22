//! Taskbar: alignment, auto-hide, glass and opacity.
//!
//! The shapes (Floating, Pill, Dock, Island) are drawn by the Explorer
//! helper (see `hook.rs`) when Deep taskbar styling is on.

use crate::util::{broadcast_setting_change, set_accent, taskbars};
use cw_core::Settings;
use windows_sys::Win32::Foundation::LPARAM;
use windows_sys::Win32::UI::Shell::*;

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

const ACCENT_DISABLED: u32 = 0;
const ACCENT_TRANSPARENT_GRADIENT: u32 = 2;
const ACCENT_ACRYLIC: u32 = 4;

pub fn apply(s: Option<&Settings>) {
    // The new desktop hides the taskbar itself; changing it here would fight it.
    if crate::util::shell_running() {
        return;
    }
    // Icons centered (1) or on the left (0).
    let changed = match s {
        Some(s) => crate::reg::set_dword_tracked(ADVANCED, "TaskbarAl", s.tb_center as u32),
        None => crate::reg::restore_dword(ADVANCED, "TaskbarAl"),
    };
    if changed {
        broadcast_setting_change("TraySettings");
    }

    set_auto_hide(s.map(|s| s.tb_hide).unwrap_or(false));
    refresh_glass(s);
}

fn set_auto_hide(on: bool) {
    let mut data: APPBARDATA = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<APPBARDATA>() as u32;
    data.hWnd = crate::util::find_window("Shell_TrayWnd");
    let current = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
    let want = if on { ABS_AUTOHIDE } else { ABS_ALWAYSONTOP };
    if current & ABS_AUTOHIDE == want & ABS_AUTOHIDE {
        return;
    }
    data.lParam = want as LPARAM;
    unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
}

/// Explorer repaints the taskbar now and then and drops the effect, so the
/// engine calls this again on a slow timer (about once a second) and after
/// Explorer restarts. It costs a few microseconds.
pub fn refresh_glass(s: Option<&Settings>) {
    if crate::util::shell_running() {
        return;
    }
    let (state, color) = match s {
        // The helper paints rounded shapes itself; the window must stay clear.
        // (ACCENT_DISABLED shows black behind clear XAML, so don't use it.)
        Some(_) if crate::fx::hook::shaped() => (ACCENT_TRANSPARENT_GRADIENT, 0),
        Some(s) if s.tb_blur || s.tb_opacity < 100 => {
            // Tint #161A21 with the chosen opacity, in AABBGGRR order.
            let alpha = (s.tb_opacity as u32 * 255 / 100).min(255);
            let tint = 0x00_21_1A_16 | (alpha << 24);
            (if s.tb_blur { ACCENT_ACRYLIC } else { ACCENT_TRANSPARENT_GRADIENT }, tint)
        }
        _ => (ACCENT_DISABLED, 0),
    };
    for tb in taskbars() {
        set_accent(tb, state, color);
    }
}

/// True when the taskbar needs the refresh timer at all.
pub fn needs_refresh(s: Option<&Settings>) -> bool {
    crate::fx::hook::shaped() || matches!(s, Some(s) if s.tb_blur || s.tb_opacity < 100)
}
