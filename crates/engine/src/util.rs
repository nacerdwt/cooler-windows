//! Small Win32 helpers shared by every module.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// UTF-16, NUL-terminated, for every `W` function.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn find_window(class: &str) -> HWND {
    let c = wide(class);
    unsafe { FindWindowW(c.as_ptr(), null()) }
}

/// True while the new Cooler Windows desktop (cooler-shell) is running.
/// It owns the taskbar then, so the engine must leave it alone.
pub fn shell_running() -> bool {
    let c = wide("CoolerWindows.Shell");
    let t = wide("CoolerWindows.Shell.Main");
    !unsafe { FindWindowW(c.as_ptr(), t.as_ptr()) }.is_null()
}

pub fn find_child(parent: HWND, class: &str) -> HWND {
    let c = wide(class);
    unsafe { FindWindowExW(parent, null_mut(), c.as_ptr(), null()) }
}

pub fn class_name(hwnd: HWND) -> String {
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// Tells Explorer and every app that a setting changed, so they re-read it.
/// `area` is the lParam string Windows uses, e.g. "TraySettings".
pub fn broadcast_setting_change(area: &str) {
    let a = wide(area);
    let mut result = 0usize;
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            a.as_ptr() as LPARAM,
            SMTO_ABORTIFHUNG,
            200,
            &mut result,
        );
    }
}

/// Every taskbar window: the main one and one per extra monitor.
pub fn taskbars() -> Vec<HWND> {
    let mut out = Vec::new();
    let main = find_window("Shell_TrayWnd");
    if !main.is_null() {
        out.push(main);
    }
    let cls = wide("Shell_SecondaryTrayWnd");
    let mut after: HWND = null_mut();
    loop {
        let h = unsafe { FindWindowExW(null_mut(), after, cls.as_ptr(), null()) };
        if h.is_null() {
            break;
        }
        out.push(h);
        after = h;
    }
    out
}

/// Restarts Explorer. Needed only for changes Explorer reads once at start
/// (the classic right-click menu). Windows normally relaunches it by itself;
/// if it hasn't after 3 seconds, we start it.
pub fn restart_explorer() {
    let tray = find_window("Shell_TrayWnd");
    if tray.is_null() {
        return;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(tray, &mut pid) };
    if pid == 0 {
        return;
    }
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            return;
        }
        TerminateProcess(h, 1);
        WaitForSingleObject(h, 5000);
        CloseHandle(h);
    }
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(3));
        if find_window("Shell_TrayWnd").is_null() {
            let _ = std::process::Command::new("explorer.exe").spawn();
        }
    });
}

/// Calls user32's undocumented SetWindowCompositionAttribute, which is how
/// the taskbar gets blur and transparency. Looked up once at runtime.
pub fn set_accent(hwnd: HWND, state: u32, abgr: u32) {
    #[repr(C)]
    struct AccentPolicy {
        state: u32,
        flags: u32,
        gradient: u32,
        animation: u32,
    }
    #[repr(C)]
    struct CompAttrData {
        attrib: u32,
        data: *mut c_void,
        size: usize,
    }
    type SetWca = unsafe extern "system" fn(HWND, *mut CompAttrData) -> BOOL;

    static FUNC: std::sync::OnceLock<Option<SetWca>> = std::sync::OnceLock::new();
    let f = FUNC.get_or_init(|| unsafe {
        use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
        let user32 = GetModuleHandleW(wide("user32.dll").as_ptr());
        if user32.is_null() {
            return None;
        }
        GetProcAddress(user32, b"SetWindowCompositionAttribute\0".as_ptr())
            .map(|p| std::mem::transmute::<_, SetWca>(p))
    });
    let Some(f) = f else { return };
    let mut policy = AccentPolicy { state, flags: 2, gradient: abgr, animation: 0 };
    let mut data = CompAttrData {
        attrib: 19, // WCA_ACCENT_POLICY
        data: &mut policy as *mut _ as *mut c_void,
        size: std::mem::size_of::<AccentPolicy>(),
    };
    unsafe { f(hwnd, &mut data) };
}

/// Windows build number, from the registry (same value `winver` shows).
pub fn windows_build() -> u32 {
    crate::reg::get_string(
        crate::reg::Root::Machine,
        r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
        "CurrentBuildNumber",
    )
    .and_then(|s| s.trim().parse().ok())
    .unwrap_or(0)
}

pub fn message_box(text: &str) {
    let t = wide(text);
    let c = wide("Cooler Windows");
    unsafe { MessageBoxW(null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONINFORMATION) };
}
