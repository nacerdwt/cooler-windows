//! Start menu: no ads, no Recommended clutter, more pins.
//!
//! Blur, the morph-open animation and the search-first launcher need the
//! deep hook (milestone 2) or our own launcher (phase 2).

use crate::reg::{restore_dword, set_dword_tracked};
use cw_core::{Settings, StartSize};

const ADVANCED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";

/// (value name, value when "remove ads" is on)
const NO_ADS: [(&str, u32); 4] = [
    ("Start_IrisRecommendations", 0), // tips, shortcuts, new apps
    ("Start_TrackDocs", 0),           // recent files in Recommended
    ("Start_AccountNotifications", 0), // account and Microsoft 365 nags
    ("Start_RecoPersonalizedSites", 0), // suggested websites
];

pub fn apply(s: Option<&Settings>) {
    let mut changed = false;
    for (name, value) in NO_ADS {
        changed |= match s {
            Some(s) if s.st_no_ads => set_dword_tracked(ADVANCED, name, value),
            _ => restore_dword(ADVANCED, name),
        };
    }
    // Start_Layout: 0 = default, 1 = more pins, 2 = more recommendations.
    changed |= match s {
        Some(s) if s.st_size == StartSize::Large => set_dword_tracked(ADVANCED, "Start_Layout", 1),
        Some(s) if s.st_no_ads => set_dword_tracked(ADVANCED, "Start_Layout", 1),
        _ => restore_dword(ADVANCED, "Start_Layout"),
    };
    if changed {
        crate::util::broadcast_setting_change("ImmersiveColorSet");
    }
}
