//! Tray icon and its right-click menu.

use crate::util::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TRAY_MSG: u32 = WM_APP + 50;
const ID: u32 = 1;

pub enum Choice {
    None,
    Open,
    TogglePause,
    Restore,
    Quit,
}

fn base(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = ID;
    nid
}

fn copy_into(dst: &mut [u16], s: &str) {
    let max = dst.len() - 1;
    for (d, c) in dst.iter_mut().zip(s.encode_utf16().take(max)) {
        *d = c;
    }
}

pub fn add(hwnd: HWND) {
    let mut nid = base(hwnd);
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = TRAY_MSG;
    // Icon 1 from our own resources, or the default app icon if missing.
    unsafe {
        let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        // The small (16px at 100% scale) version, so the tray icon stays crisp.
        let (cx, cy) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        nid.hIcon = LoadImageW(module, 1 as *const u16, IMAGE_ICON, cx, cy, LR_DEFAULTCOLOR) as HICON;
        if nid.hIcon.is_null() {
            nid.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        }
    }
    copy_into(&mut nid.szTip, "Cooler Windows");
    unsafe {
        Shell_NotifyIconW(NIM_DELETE, &nid);
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

pub fn remove(hwnd: HWND) {
    let nid = base(hwnd);
    unsafe { Shell_NotifyIconW(NIM_DELETE, &nid) };
}

pub fn balloon(hwnd: HWND, title: &str, text: &str) {
    let mut nid = base(hwnd);
    nid.uFlags = NIF_INFO;
    copy_into(&mut nid.szInfoTitle, title);
    copy_into(&mut nid.szInfo, text);
    nid.dwInfoFlags = NIIF_INFO;
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &nid) };
}

pub fn show_menu(hwnd: HWND, paused: bool) -> Choice {
    unsafe {
        let menu = CreatePopupMenu();
        let items: [(u32, &str); 4] = [
            (1, "Open Cooler Windows"),
            (2, if paused { "Resume" } else { "Pause" }),
            (3, "Restore normal Windows"),
            (4, "Quit"),
        ];
        for (id, label) in items {
            if id == 4 {
                AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
            }
            let text = wide(label);
            AppendMenuW(menu, MF_STRING, id as usize, text.as_ptr());
        }
        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        // Needed so the menu closes when you click elsewhere.
        SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, std::ptr::null());
        DestroyMenu(menu);
        match picked {
            1 => Choice::Open,
            2 => Choice::TogglePause,
            3 => Choice::Restore,
            4 => Choice::Quit,
            _ => Choice::None,
        }
    }
}
