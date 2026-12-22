//! Cooler Windows engine.
//!
//! A hidden window plus a tray icon. It applies your profile, re-applies it
//! when Explorer restarts, and otherwise sleeps: there is no polling except
//! two light timers that only run when a feature needs them.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fx;
mod log;
mod reg;
mod tray;
mod util;

use cw_core::{
    AccentSource, Config, EngineStatus, Settings, ENGINE_WINDOW_CLASS, ICE_ACCENT, MIN_BUILD, MSG_APPLY, MSG_PAUSE, MSG_QUIT,
    MSG_RESTORE, MSG_RESUME,
};
use std::cell::RefCell;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use util::wide;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const TIMER_SLOW: usize = 1; // 1 s: fullscreen check + taskbar glass refresh
const TIMER_HOVER: usize = 2; // 150 ms: desktop icons "on hover" mode

struct Engine {
    hwnd: HWND,
    cfg: Config,
    paused: bool,
    /// Paused by the crash guard (rather than by you).
    guard: bool,
    fullscreen: bool,
    taskbar_created: u32,
    explorer_restarts: Vec<Instant>,
    hover_timer_on: bool,
}

thread_local! {
    static ENGINE: RefCell<Option<Engine>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
    ENGINE.with(|e| e.borrow_mut().as_mut().map(f))
}

fn main() {
    // `cooler-engine --stop`: close the running engine and wait until it is
    // gone (used by dev.bat so the program can be rebuilt).
    if std::env::args().any(|a| a == "--stop") {
        let other = util::find_window(ENGINE_WINDOW_CLASS);
        if !other.is_null() {
            unsafe { PostMessageW(other, MSG_QUIT, 0, 0) };
            for _ in 0..50 {
                std::thread::sleep(Duration::from_millis(100));
                if util::find_window(ENGINE_WINDOW_CLASS).is_null() {
                    break;
                }
            }
            // Give the process a moment to finish closing after its window.
            std::thread::sleep(Duration::from_millis(400));
        }
        return;
    }
    // One engine at a time. A second launch just asks the first to re-apply.
    let mutex_name = wide("CoolerWindows.Engine.Mutex");
    unsafe {
        CreateMutexW(null(), 0, mutex_name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let other = util::find_window(ENGINE_WINDOW_CLASS);
            if !other.is_null() {
                PostMessageW(other, MSG_APPLY, 0, 0);
            }
            return;
        }
    }

    // Real pixel coordinates on every monitor, so taskbar shapes line up.
    unsafe {
        windows_sys::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows_sys::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let build = util::windows_build();
    if build < MIN_BUILD {
        util::message_box(&format!(
            "Cooler Windows needs Windows 11 24H2 or newer (build {MIN_BUILD}+).\nThis PC is on build {build}, so nothing was changed."
        ));
        return;
    }
    log::line(&format!("engine start, Windows build {build}"));

    let hwnd = create_window();
    if hwnd.is_null() {
        log::line("could not create the engine window");
        return;
    }
    let taskbar_created = unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) };
    ENGINE.with(|e| {
        *e.borrow_mut() = Some(Engine {
            hwnd,
            cfg: Config::load(),
            paused: false,
            guard: false,
            fullscreen: false,
            taskbar_created,
            explorer_restarts: vec![],
            hover_timer_on: false,
        })
    });

    tray::add(hwnd);
    apply();
    unsafe { SetTimer(hwnd, TIMER_SLOW, 1000, None) };

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    tray::remove(hwnd);
    log::line("engine stop");
}

fn create_window() -> HWND {
    let class = wide(ENGINE_WINDOW_CLASS);
    unsafe {
        let instance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: instance,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class.as_ptr(),
        };
        RegisterClassW(&wc);
        // A normal (never shown) top-level window, not a message-only one:
        // only top-level windows receive the TaskbarCreated broadcast.
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0, 0, 0, 0,
            null_mut(),
            null_mut(),
            instance,
            null(),
        )
    }
}

/// What should be on screen right now: your profile, or normal Windows.
fn effective(e: &Engine) -> Option<Settings> {
    if e.paused { None } else { e.cfg.current() }
}

fn apply() {
    let Some((s, accent, hwnd, deep)) = with(|e| {
        e.cfg = Config::load();
        (effective(e), accent_rgb(e.cfg.engine.accent), e.hwnd, e.cfg.engine.deep_taskbar)
    }) else { return };

    let restart = fx::apply_all(s.as_ref(), accent, deep);
    write_status();
    set_autostart(with(|e| e.cfg.engine.start_with_windows).unwrap_or(false));
    update_hover_timer(hwnd, s.as_ref());
    log::line(&format!("applied profile {:?}", with(|e| e.cfg.active.clone()).unwrap_or_default()));

    if restart {
        log::line("restarting Explorer for the right-click menu change");
        util::restart_explorer();
    }
}

fn update_hover_timer(hwnd: HWND, s: Option<&Settings>) {
    let want = fx::desktop::needs_hover_timer(s) && !with(|e| e.fullscreen).unwrap_or(false);
    with(|e| {
        if want && !e.hover_timer_on {
            unsafe { SetTimer(hwnd, TIMER_HOVER, 150, None) };
        } else if !want && e.hover_timer_on {
            unsafe { KillTimer(hwnd, TIMER_HOVER) };
        }
        e.hover_timer_on = want;
    });
}

fn set_paused(paused: bool) {
    with(|e| {
        e.paused = paused;
        e.guard = false;
        if !paused {
            e.explorer_restarts.clear();
        }
    });
    apply();
}

fn write_status() {
    let status = with(|e| match (e.paused, e.guard) {
        (true, true) => EngineStatus::Guard,
        (true, false) => EngineStatus::Paused,
        _ => EngineStatus::Running,
    })
    .unwrap_or(EngineStatus::Running);
    status.write();
}

/// The accent as 0xRRGGBB: your Windows accent color, or the icy blue.
fn accent_rgb(source: AccentSource) -> u32 {
    if source == AccentSource::Ice {
        return ICE_ACCENT;
    }
    // Windows stores it as 0xAABBGGRR.
    reg::get_dword(reg::Root::User, r"Software\Microsoft\Windows\DWM", "AccentColor")
        .map(|abgr| ((abgr & 0xFF) << 16) | (abgr & 0xFF00) | ((abgr >> 16) & 0xFF))
        .unwrap_or(0x0078D4)
}

fn restore_normal() {
    with(|e| {
        e.cfg = Config::load();
        e.cfg.applied = None;
        e.cfg.engine.deep_taskbar = false; // the Explorer helper goes off too
        let _ = e.cfg.save();
    });
    apply();
}

fn set_autostart(on: bool) {
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    if on {
        if let Ok(exe) = std::env::current_exe() {
            reg::set_string(RUN, "CoolerWindows", &format!("\"{}\"", exe.display()));
        }
    } else {
        let (p, n) = (wide(RUN), wide("CoolerWindows"));
        unsafe {
            windows_sys::Win32::System::Registry::RegDeleteKeyValueW(
                windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
                p.as_ptr(),
                n.as_ptr(),
            )
        };
    }
}

/// Explorer restarted (crash, update, or us). Re-apply, and if it keeps
/// restarting right after we apply, assume we are the cause and back off.
fn on_explorer_restart() {
    let now = Instant::now();
    let tripped = with(|e| {
        e.explorer_restarts.retain(|t| now.duration_since(*t) < Duration::from_secs(120));
        e.explorer_restarts.push(now);
        e.cfg.engine.crash_guard && e.explorer_restarts.len() >= 3 && !e.paused
    })
    .unwrap_or(false);

    if tripped {
        log::line("crash guard: Explorer restarted 3 times in 2 minutes, pausing all changes");
        with(|e| {
            e.paused = true;
            e.guard = true;
        });
        if let Some(h) = with(|e| e.hwnd) {
            tray::balloon(h, "Cooler Windows paused", "Explorer kept restarting, so every change is off for now. Open the tray menu to resume.");
        }
    }
    if let Some(h) = with(|e| e.hwnd) {
        tray::add(h); // the old tray icon died with Explorer
    }
    apply();
}

fn slow_tick() {
    let Some((s, pause_fs, hwnd, was_fs)) = with(|e| (effective(e), e.cfg.engine.pause_fullscreen, e.hwnd, e.fullscreen))
    else { return };

    let fs = pause_fs && fullscreen_app_running();
    if fs != was_fs {
        with(|e| e.fullscreen = fs);
        update_hover_timer(hwnd, s.as_ref());
    }
    if !fs && fx::taskbar::needs_refresh(s.as_ref()) {
        fx::taskbar::refresh_glass(s.as_ref());
    }
}

fn fullscreen_app_running() -> bool {
    let mut state: QUERY_USER_NOTIFICATION_STATE = 0;
    if unsafe { SHQueryUserNotificationState(&mut state) } < 0 {
        return false;
    }
    matches!(state, QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
}

pub fn open_settings() {
    if let Ok(exe) = std::env::current_exe() {
        let ui = exe.with_file_name("cooler-windows.exe");
        if std::process::Command::new(ui).spawn().is_err() {
            util::message_box("Couldn't find cooler-windows.exe next to the engine.");
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let taskbar_created = with(|e| e.taskbar_created).unwrap_or(0);
    match msg {
        MSG_APPLY => apply(),
        MSG_RESTORE => restore_normal(),
        MSG_PAUSE => set_paused(true),
        MSG_RESUME => set_paused(false),
        MSG_QUIT => {
            DestroyWindow(hwnd);
        }
        WM_TIMER if wparam == TIMER_SLOW => slow_tick(),
        WM_TIMER if wparam == TIMER_HOVER => fx::desktop::hover_tick(),
        tray::TRAY_MSG => match lparam as u32 & 0xFFFF {
            WM_LBUTTONUP => open_settings(),
            WM_RBUTTONUP | WM_CONTEXTMENU => {
                let paused = with(|e| e.paused).unwrap_or(false);
                match tray::show_menu(hwnd, paused) {
                    tray::Choice::Open => open_settings(),
                    tray::Choice::TogglePause => {
                        let paused = with(|e| e.paused).unwrap_or(false);
                        set_paused(!paused);
                    }
                    tray::Choice::Restore => restore_normal(),
                    tray::Choice::Quit => {
                        DestroyWindow(hwnd);
                    }
                    tray::Choice::None => {}
                }
            }
            _ => {}
        },
        WM_DESTROY => {
            fx::hook::stop(); // the helper puts the taskbar back
            PostQuitMessage(0);
        }
        m if m == taskbar_created && m != 0 => on_explorer_restart(),
        _ => return DefWindowProcW(hwnd, msg, wparam, lparam),
    }
    0
}
