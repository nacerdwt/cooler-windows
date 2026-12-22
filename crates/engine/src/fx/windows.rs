//! App windows: blur/Mica backdrop, colored borders, corner shape,
//! minimal title bars, and the system window animations.
//!
//! Works from outside the apps: we listen for windows appearing
//! (SetWinEventHook, out of context, so nothing is injected) and set DWM
//! attributes on each one. No polling: zero CPU while nothing happens.

use crate::util::class_name;
use cw_core::{BorderColor, Corners, Settings};
use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::UI::Accessibility::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

thread_local! {
    /// What to apply to new windows. Set by `apply`, read by the event hook.
    static CURRENT: RefCell<Option<(Settings, u32)>> = const { RefCell::new(None) };
    static HOOK: RefCell<HWINEVENTHOOK> = const { RefCell::new(null_mut()) };
}

const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;
const COLOR_NONE: u32 = 0xFFFF_FFFE;
const MINIMAL_CAPTION: u32 = 0x00_25_1E_1A; // #1A1E25 as 0x00BBGGRR

/// Windows we never touch: the shell itself, and our own app.
const SKIP_CLASSES: [&str; 8] = [
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "Progman",
    "WorkerW",
    "Windows.UI.Core.CoreWindow",
    "XamlExplorerHostIslandWindow",
    "TopLevelWindowForOverflowXamlIsland",
    "CoolerWindows.Engine",
];

pub fn apply(s: Option<&Settings>, accent_rgb: u32) {
    let had = CURRENT.with(|c| c.borrow().clone());
    CURRENT.with(|c| *c.borrow_mut() = s.map(|s| (s.clone(), accent_rgb)));

    if s.is_some() {
        install_hook();
    }
    // Re-style (or un-style) every window that is already open.
    if s.is_some() || had.is_some() {
        unsafe { EnumWindows(Some(enum_proc), 0) };
    }
    if s.is_none() {
        remove_hook();
    }
    set_system_animations(s.map(|s| s.w_anim).unwrap_or(true));
}

fn install_hook() {
    HOOK.with(|h| {
        if !h.borrow().is_null() {
            return;
        }
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_SHOW,
                EVENT_OBJECT_SHOW,
                null_mut(),
                Some(on_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        *h.borrow_mut() = hook;
    });
}

fn remove_hook() {
    HOOK.with(|h| {
        let hook = std::mem::replace(&mut *h.borrow_mut(), null_mut());
        if !hook.is_null() {
            unsafe { UnhookWinEvent(hook) };
        }
    });
}

unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _event: u32, hwnd: HWND, id_object: i32, id_child: i32, _: u32, _: u32) {
    if id_object != OBJID_WINDOW || id_child != CHILDID_SELF as i32 || hwnd.is_null() {
        return;
    }
    style_window(hwnd);
}

unsafe extern "system" fn enum_proc(hwnd: HWND, _: LPARAM) -> BOOL {
    style_window(hwnd);
    1
}

fn is_app_window(hwnd: HWND) -> bool {
    unsafe {
        if GetAncestor(hwnd, GA_ROOT) != hwnd || IsWindowVisible(hwnd) == 0 {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if style & WS_CHILD != 0 || style & WS_CAPTION != WS_CAPTION {
            return false;
        }
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if ex & WS_EX_TOOLWINDOW != 0 {
            return false;
        }
    }
    let class = class_name(hwnd);
    !SKIP_CLASSES.contains(&class.as_str()) && !class.starts_with("CoolerWindows")
}

fn style_window(hwnd: HWND) {
    if !is_app_window(hwnd) {
        return;
    }
    let current = CURRENT.with(|c| c.borrow().clone());
    let is_explorer = class_name(hwnd) == "CabinetWClass";

    let (backdrop, border, corner, caption, text) = match current {
        None => (DWMSBT_AUTO, COLOR_DEFAULT, DWMWCP_DEFAULT, COLOR_DEFAULT, COLOR_DEFAULT),
        Some((s, accent)) => {
            let glass = if is_explorer { s.ex_blur } else { s.w_mica };
            let border = match s.w_border {
                BorderColor::Accent => rgb_to_colorref(accent),
                BorderColor::White => 0x00_EC_EC_E8,
                BorderColor::Violet => rgb_to_colorref(0xB69CFF),
                BorderColor::Off => COLOR_NONE,
            };
            let corner = match s.w_corners {
                Corners::Square => DWMWCP_DONOTROUND,
                Corners::Small => DWMWCP_ROUNDSMALL,
                Corners::Round => DWMWCP_ROUND,
            };
            // Minimal title bar: dark caption, and the title text painted in
            // the same color so it disappears. Buttons stay usable.
            let (cap, txt) = if s.w_minimal { (MINIMAL_CAPTION, MINIMAL_CAPTION) } else { (COLOR_DEFAULT, COLOR_DEFAULT) };
            (if glass { DWMSBT_TABBEDWINDOW } else { DWMSBT_AUTO }, border, corner, cap, txt)
        }
    };
    set_attr(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, backdrop as u32);
    set_attr(hwnd, DWMWA_BORDER_COLOR, border);
    set_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, corner as u32);
    set_attr(hwnd, DWMWA_CAPTION_COLOR, caption);
    set_attr(hwnd, DWMWA_TEXT_COLOR, text);
}

fn set_attr(hwnd: HWND, attr: DWMWINDOWATTRIBUTE, value: u32) {
    unsafe { DwmSetWindowAttribute(hwnd, attr as _, &value as *const u32 as *const c_void, 4) };
}

/// 0xRRGGBB → COLORREF (0x00BBGGRR)
fn rgb_to_colorref(rgb: u32) -> u32 {
    let (r, g, b) = ((rgb >> 16) & 0xFF, (rgb >> 8) & 0xFF, rgb & 0xFF);
    (b << 16) | (g << 8) | r
}

/// Turns Windows' own open/close/minimize animations on or off.
/// (Our custom spring animations come with the deep hook, milestone 2.)
fn set_system_animations(on: bool) {
    unsafe {
        let mut info = ANIMATIONINFO { cbSize: std::mem::size_of::<ANIMATIONINFO>() as u32, iMinAnimate: on as i32 };
        SystemParametersInfoW(SPI_SETANIMATION, info.cbSize, &mut info as *mut _ as *mut c_void, SPIF_SENDCHANGE);
        SystemParametersInfoW(SPI_SETCLIENTAREAANIMATION, 0, on as usize as *mut c_void, SPIF_SENDCHANGE);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn colorref_swaps_red_and_blue() {
        assert_eq!(super::rgb_to_colorref(0x8BD8FF), 0x00FFD88B);
    }
}
