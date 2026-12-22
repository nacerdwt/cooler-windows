//! Cooler Windows desktop: the island, dock, corner square, Control Center and
//! widgets from your template, drawn by the graphics card.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod apps;
#[cfg(windows)]
mod corner;
#[cfg(windows)]
mod ctx;
#[cfg(windows)]
mod data;
#[cfg(windows)]
mod dock;
#[cfg(windows)]
mod island;
#[cfg(windows)]
mod taskbar;
#[cfg(windows)]
mod widgets;
#[cfg(windows)]
mod config;
#[cfg(windows)]
mod gfx;
#[cfg(windows)]
mod panel;
#[cfg(windows)]
mod svg;
#[cfg(windows)]
mod theme;
#[cfg(windows)]
mod tray;
#[cfg(windows)]
mod wins;

#[cfg(windows)]
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--stop") {
        // Close a running desktop gracefully (it gives the taskbar back).
        stop();
        return;
    }
    app::run();
}

#[cfg(windows)]
fn stop() {
    use windows::core::w;
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, WM_CLOSE};
    unsafe {
        if let Ok(h) = FindWindowW(wins::CLASS, w!("CoolerWindows.Shell.Main")) {
            if !h.0.is_null() {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                for _ in 0..30 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if FindWindowW(wins::CLASS, w!("CoolerWindows.Shell.Main")).map(|h| h.0.is_null()).unwrap_or(true) {
                        break;
                    }
                }
            }
        }
    }
    taskbar::recover();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Cooler Windows only runs on Windows.");
}
