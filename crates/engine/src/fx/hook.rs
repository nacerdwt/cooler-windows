//! Deep taskbar styling: loads the Cooler Windows helper (`cooler_tap.dll`)
//! into Explorer.
//!
//! We don't inject code ourselves. We ask Windows to do it through XAML
//! diagnostics, the official way developer tools look inside XAML apps
//! (TranslucentTB uses the same call). Windows loads the helper into Explorer
//! and hands it a view of the taskbar's parts.
//!
//! The engine tells the helper what to do through `taskbar-style.txt`
//! (on, shape, glass, opacity, light theme); the helper checks it a few
//! times a second and restyles the taskbar on its own thread.
//!
//! The helper is copied to `%APPDATA%\CoolerWindows\helper\` before loading,
//! because Explorer keeps a loaded DLL locked until it restarts. Loading the
//! copy means `cargo build` can always replace the original.

use crate::log;
use crate::util::{find_window, wide};
use cw_core::{hook, Settings, TaskbarStyle};
use std::path::PathBuf;
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};

/// The helper is drawing its own shapes, so the engine must keep the
/// taskbar window itself clear (see `taskbar::refresh_glass`).
static SHAPED: AtomicBool = AtomicBool::new(false);

pub fn shaped() -> bool {
    SHAPED.load(Ordering::Relaxed)
}
use windows_sys::core::{GUID, HRESULT, PCWSTR};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;

/// A load is running on its own thread; don't start another.
static LOADING: AtomicBool = AtomicBool::new(false);

type InitializeXamlDiagnosticsEx =
    unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

/// Called on every apply and after Explorer restarts.
/// `wanted` = the switch is on and the engine isn't paused.
pub fn apply(wanted: bool, s: Option<&Settings>) {
    write_style(wanted, s);
    let pid = explorer_pid();
    let loaded = pid.map(already_loaded).unwrap_or(false);

    if !wanted {
        hook::write(if loaded {
            "off: the helper stays in Explorer doing nothing until Explorer restarts"
        } else {
            "off"
        });
        return;
    }
    let Some(pid) = pid else {
        hook::write("loading: waiting for the taskbar");
        return;
    };
    if loaded {
        // Explorer can't unload a helper. If it holds an older build, say so.
        if loaded_build(pid).as_deref() != current_build().as_deref() {
            hook::write("update: a newer helper is ready");
        }
        return; // otherwise the helper reports its own status
    }
    if LOADING.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(dll) = prepare_dll() else {
        LOADING.store(false, Ordering::SeqCst);
        return;
    };
    hook::write("loading: asking Windows to load the helper");
    // Windows waits for Explorer during the load, so keep it off our message loop.
    std::thread::spawn(move || {
        load(pid, &dll);
        LOADING.store(false, Ordering::SeqCst);
    });
}

/// Tells the helper what to draw. It restores Windows' look when `on=0`.
fn write_style(wanted: bool, s: Option<&Settings>) {
    let on = wanted && s.is_some();
    let shaped = on && s.is_some_and(|s| matches!(s.tb_style, TaskbarStyle::Floating | TaskbarStyle::Pill | TaskbarStyle::Dock | TaskbarStyle::Island));
    SHAPED.store(shaped, Ordering::Relaxed);
    let text = match s {
        Some(s) if on => format!(
            "on=1\nstyle={}\nglass={}\nopacity={}\nlight={}\n",
            s.tb_style.id(),
            s.tb_blur as u8,
            s.tb_opacity,
            light_taskbar() as u8
        ),
        _ => "on=0\n".to_string(),
    };
    let path = cw_core::config_dir().join("taskbar-style.txt");
    if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
        let _ = std::fs::create_dir_all(cw_core::config_dir());
        let _ = std::fs::write(path, text);
    }
}

/// Puts the taskbar back to Windows' look (engine quitting).
pub fn stop() {
    write_style(false, None);
}

/// The taskbar follows "Choose your default Windows mode", not the app mode.
fn light_taskbar() -> bool {
    crate::reg::get_dword(crate::reg::Root::User, r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "SystemUsesLightTheme")
        .unwrap_or(0)
        == 1
}

/// The process that owns the taskbar.
fn explorer_pid() -> Option<u32> {
    let bar = find_window("Shell_TrayWnd");
    if bar.is_null() {
        return None;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(bar, &mut pid) };
    (pid != 0).then_some(pid)
}

/// The helper creates this marker when it loads, so we never load it twice.
fn already_loaded(pid: u32) -> bool {
    let name = wide(&format!("Local\\CoolerWindows.Tap.{pid}"));
    let h = unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, 0, name.as_ptr()) };
    if h.is_null() {
        return false;
    }
    unsafe { CloseHandle(h) };
    true
}

fn source_dll() -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.with_file_name("cooler_tap.dll"))
}

/// A name that changes with every build of the helper.
fn current_build() -> Option<String> {
    let meta = std::fs::metadata(source_dll()?).ok()?;
    let stamp = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    Some(format!("cooler_tap-{stamp}-{}.dll", meta.len()))
}

/// Which build we loaded into this Explorer (`helper\loaded.txt`).
fn loaded_build(pid: u32) -> Option<String> {
    let text = std::fs::read_to_string(cw_core::config_dir().join("helper").join("loaded.txt")).ok()?;
    let (p, name) = text.trim().split_once(' ')?;
    (p.parse::<u32>().ok()? == pid).then(|| name.to_string())
}

/// Copies `cooler_tap.dll` (next to the engine) to a name that changes with
/// every build, and removes older copies that nothing uses any more.
fn prepare_dll() -> Option<PathBuf> {
    let (Some(src), Some(name)) = (source_dll(), current_build()) else {
        hook::write("failed: cooler_tap.dll is missing next to the engine. Run the build again.");
        log::line("hook: cooler_tap.dll not found next to the engine");
        return None;
    };
    let dir = cw_core::config_dir().join("helper");
    let _ = std::fs::create_dir_all(&dir);
    let dst = dir.join(&name);

    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let file = e.file_name().to_string_lossy().to_string();
            if file != name && file.ends_with(".dll") {
                let _ = std::fs::remove_file(e.path()); // fails while Explorer uses it; fine
            }
        }
    }
    if !dst.exists() {
        if let Err(e) = std::fs::copy(&src, &dst) {
            hook::write(&format!("failed: couldn't copy the helper ({e})"));
            log::line(&format!("hook: copy failed: {e}"));
            return None;
        }
    }
    Some(dst)
}

fn load(pid: u32, dll: &std::path::Path) {
    let xaml = wide("Windows.UI.Xaml.dll");
    let lib = unsafe { LoadLibraryW(xaml.as_ptr()) };
    let proc = if lib.is_null() { None } else { unsafe { GetProcAddress(lib, c"InitializeXamlDiagnosticsEx".as_ptr().cast()) } };
    let Some(proc) = proc else {
        hook::write("failed: this Windows build has no XAML diagnostics");
        log::line("hook: InitializeXamlDiagnosticsEx not found");
        return;
    };
    let init: InitializeXamlDiagnosticsEx = unsafe { std::mem::transmute(proc) };

    let dll_w = wide(&dll.to_string_lossy());
    let data_w = wide(&cw_core::config_dir().to_string_lossy());
    let clsid = GUID::from_u128(cw_core::TAP_CLSID);

    // Each connection needs a free name; other tools (TranslucentTB) may hold #1.
    let mut last: HRESULT = 0;
    for n in 1..=5 {
        let endpoint = wide(&format!("VisualDiagConnection{n}"));
        let hr = unsafe { init(endpoint.as_ptr(), pid, null(), dll_w.as_ptr(), clsid, data_w.as_ptr()) };
        if hr >= 0 {
            log::line(&format!("hook: helper loaded into Explorer (pid {pid}, connection {n})"));
            if let Some(name) = dll.file_name() {
                let note = format!("{pid} {}", name.to_string_lossy());
                let _ = std::fs::write(cw_core::config_dir().join("helper").join("loaded.txt"), note);
            }
            return;
        }
        last = hr;
    }
    hook::write(&format!("failed: Windows wouldn't load the helper (error 0x{:08X})", last as u32));
    log::line(&format!("hook: load failed, error 0x{:08X}", last as u32));
}
