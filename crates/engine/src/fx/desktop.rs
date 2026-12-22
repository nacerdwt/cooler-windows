//! Desktop icons: shown, hidden, or shown only while the mouse is on the
//! desktop. Live wallpaper and widgets are phase 3 (their own small app),
//! so the engine itself stays tiny.

use crate::util::{find_child, find_window, wide};
use cw_core::{DesktopIcons, Settings};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// The window that holds the desktop icons. It lives under Progman, or
/// under a WorkerW once a wallpaper slideshow has started.
fn icon_view() -> HWND {
    let progman = find_window("Progman");
    let mut defview = find_child(progman, "SHELLDLL_DefView");
    if defview.is_null() {
        let cls = wide("WorkerW");
        let mut after: HWND = null_mut();
        loop {
            let w = unsafe { FindWindowExW(null_mut(), after, cls.as_ptr(), null()) };
            if w.is_null() {
                break;
            }
            defview = find_child(w, "SHELLDLL_DefView");
            if !defview.is_null() {
                break;
            }
            after = w;
        }
    }
    find_child(defview, "SysListView32")
}

fn set_icons_visible(visible: bool) {
    let view = icon_view();
    if view.is_null() {
        return;
    }
    let now = unsafe { IsWindowVisible(view) } != 0;
    if now != visible {
        unsafe { ShowWindow(view, if visible { SW_SHOW } else { SW_HIDE }) };
    }
}

pub fn apply(s: Option<&Settings>) {
    match s.map(|s| s.dk_icons).unwrap_or(DesktopIcons::Show) {
        DesktopIcons::Show => set_icons_visible(true),
        DesktopIcons::Hide | DesktopIcons::Hover => set_icons_visible(false),
    }
}

pub fn needs_hover_timer(s: Option<&Settings>) -> bool {
    matches!(s, Some(s) if s.dk_icons == DesktopIcons::Hover)
}

/// Called every 150 ms, only in "On hover" mode and only when no
/// fullscreen app is running: shows the icons while the mouse is over the
/// bare desktop.
pub fn hover_tick() {
    let mut pt = POINT { x: 0, y: 0 };
    unsafe { GetCursorPos(&mut pt) };
    let under = unsafe { WindowFromPoint(pt) };
    let root = unsafe { GetAncestor(under, GA_ROOT) };
    let class = crate::util::class_name(root);
    set_icons_visible(class == "Progman" || class == "WorkerW");
}
