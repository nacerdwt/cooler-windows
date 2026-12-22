//! One module per area of the settings window.

pub mod desktop;
pub mod explorer;
pub mod hook;
pub mod start;
pub mod taskbar;
pub mod windows;

use cw_core::Settings;

/// Applies everything. `None` puts Windows back to normal.
/// Returns true if Explorer has to restart for some change to show.
pub fn apply_all(s: Option<&Settings>, accent: u32, deep_taskbar: bool) -> bool {
    // The helper first: the taskbar glass depends on whether it draws shapes.
    // The new desktop owns the taskbar while it runs.
    hook::apply(deep_taskbar && !crate::util::shell_running(), s);
    taskbar::apply(s);
    start::apply(s);
    windows::apply(s, accent);
    let restart = explorer::apply(s);
    desktop::apply(s);
    restart
}
