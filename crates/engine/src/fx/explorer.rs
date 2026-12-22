//! File Explorer and menus: full right-click menu, compact layout,
//! menu animations. (Glass Explorer is handled with the other windows in
//! `windows.rs`, because it is a window backdrop.)

use crate::reg::{delete_tree, key_exists, restore_dword, set_dword_tracked, set_string};
use cw_core::Settings;
use std::ffi::c_void;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
/// Creating this empty key makes Windows 11 show the full menu straight away.
const CLASSIC_MENU: &str = r"Software\Classes\CLSID\{86ca1aa0-34aa-4e8b-a509-50c905bae2a2}";

/// Returns true when Explorer must restart for a change to show
/// (the right-click menu is only read when Explorer starts).
pub fn apply(s: Option<&Settings>) -> bool {
    // Compact layout.
    let compact_changed = match s {
        Some(s) => set_dword_tracked(ADVANCED, "UseCompactMode", s.ex_compact as u32),
        None => restore_dword(ADVANCED, "UseCompactMode"),
    };
    if compact_changed {
        crate::util::broadcast_setting_change("ShellState");
    }

    // Full right-click menu.
    let want_classic = s.map(|s| s.ex_classic).unwrap_or(false);
    let inproc = format!(r"{CLASSIC_MENU}\InprocServer32");
    let has_classic = key_exists(&inproc);
    let mut needs_restart = false;
    if want_classic && !has_classic {
        set_string(&inproc, "", "");
        needs_restart = true;
    } else if !want_classic && has_classic {
        delete_tree(CLASSIC_MENU);
        needs_restart = true;
    }

    // Menus that animate open (fade) instead of appearing instantly.
    let anim = s.map(|s| s.ex_anim_menu).unwrap_or(true);
    unsafe {
        SystemParametersInfoW(SPI_SETMENUANIMATION, 0, anim as usize as *mut c_void, SPIF_SENDCHANGE);
        SystemParametersInfoW(SPI_SETMENUFADE, 0, anim as usize as *mut c_void, SPIF_SENDCHANGE);
        SystemParametersInfoW(SPI_SETSELECTIONFADE, 0, anim as usize as *mut c_void, SPIF_SENDCHANGE);
    }
    needs_restart
}
