//! Your apps: the ones pinned to the Windows taskbar, the windows that are
//! open right now, and their real icons.

use crate::gfx::Image;
use std::path::{Path, PathBuf};
use windows::core::{Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    /// What to open (a shortcut, a program or a link).
    pub launch: String,
    /// The program it runs, lowercase, for matching open windows.
    pub exe: String,
    pub pinned: bool,
}

/// The apps to show: from settings, otherwise your taskbar pins.
pub fn pinned(list: &[String]) -> Vec<App> {
    let paths: Vec<String> = if !list.is_empty() {
        list.to_vec()
    } else {
        taskbar_pins()
    };
    let mut out: Vec<App> = paths.into_iter().map(|p| describe(&p)).collect();
    if out.is_empty() {
        out.push(App { name: "File Explorer".into(), launch: "explorer.exe".into(), exe: "explorer.exe".into(), pinned: true });
    }
    out
}

fn taskbar_pins() -> Vec<String> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(appdata).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("lnk")).unwrap_or(false))
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort_by_key(|s| s.to_lowercase());
    // Explorer first, like the real taskbar.
    if let Some(i) = v.iter().position(|s| s.to_lowercase().contains("file explorer")) {
        let e = v.remove(i);
        v.insert(0, e);
    }
    v
}

fn describe(path: &str) -> App {
    let p = Path::new(path);
    let name = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string());
    let lower = path.to_lowercase();
    let exe = if lower.ends_with(".lnk") {
        link_target(path).unwrap_or_default()
    } else {
        lower.clone()
    };
    let exe = if exe.is_empty() && name.eq_ignore_ascii_case("file explorer") { "c:\\windows\\explorer.exe".into() } else { exe };
    App { name, launch: path.to_string(), exe, pinned: true }
}

/// The program a shortcut points to.
fn link_target(path: &str) -> Option<String> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let pf: IPersistFile = link.cast().ok()?;
        pf.Load(&HSTRING::from(path), STGM_READ).ok()?;
        let mut buf = [0u16; 520];
        link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..n]).to_lowercase();
        (!s.is_empty()).then_some(s)
    }
}

/// An app's icon as a BGRA premultiplied image.
pub fn icon(path: &str, size: i32) -> Option<Image> {
    unsafe {
        let item: IShellItemImageFactory = SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let hbm = item.GetImage(SIZE { cx: size, cy: size }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let img = bitmap_pixels(hbm);
        let _ = DeleteObject(hbm.into());
        img
    }
}

unsafe fn bitmap_pixels(hbm: HBITMAP) -> Option<Image> {
    let mut bm = BITMAP::default();
    if GetObjectW(hbm.into(), std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut _)) == 0 {
        return None;
    }
    let (w, h) = (bm.bmWidth.max(1) as u32, bm.bmHeight.unsigned_abs().max(1));
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut px = vec![0u8; (w * h * 4) as usize];
    let dc = GetDC(None);
    let lines = GetDIBits(dc, hbm, 0, h, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
    ReleaseDC(None, dc);
    if lines == 0 {
        return None;
    }
    // Some icons come without alpha (all zero): treat them as opaque.
    if px.chunks(4).all(|c| c[3] == 0) {
        for c in px.chunks_mut(4) {
            c[3] = 255;
        }
    }
    // Most come with straight alpha: premultiply so edges look right.
    let straight = px.chunks(4).any(|c| c[0].max(c[1]).max(c[2]) > c[3]);
    if straight {
        for c in px.chunks_mut(4) {
            let a = c[3] as u32;
            for i in 0..3 {
                c[i] = ((c[i] as u32 * a + 127) / 255) as u8;
            }
        }
    }
    Some(Image { w, h, px })
}

/// A visible app window.
#[derive(Clone, Debug)]
pub struct Win {
    pub hwnd: isize,
    pub exe: String,
    pub title: String,
}

/// Every app window you could switch to, like Alt+Tab shows.
pub fn windows() -> Vec<Win> {
    let mut out: Vec<Win> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut out as *mut _ as isize));
    }
    out
}

unsafe extern "system" fn collect(hwnd: HWND, lp: LPARAM) -> windows::core::BOOL {
    let out = &mut *(lp.0 as *mut Vec<Win>);
    if !IsWindowVisible(hwnd).as_bool() {
        return TRUE;
    }
    if GetWindow(hwnd, GW_OWNER).map(|o| !o.0.is_null()).unwrap_or(false) {
        return TRUE;
    }
    let ex = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
    if ex & WS_EX_TOOLWINDOW.0 != 0 {
        return TRUE;
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 {
        return TRUE;
    }
    let mut title = [0u16; 256];
    let n = GetWindowTextW(hwnd, &mut title);
    if n <= 0 {
        return TRUE;
    }
    let mut cls = [0u16; 64];
    let cn = GetClassNameW(hwnd, &mut cls);
    let class = String::from_utf16_lossy(&cls[..cn.max(0) as usize]);
    if class.starts_with("CoolerWindows") || class == "Progman" || class == "WorkerW" || class == "Shell_TrayWnd" {
        return TRUE;
    }
    let exe = process_path(hwnd).unwrap_or_default();
    out.push(Win { hwnd: hwnd.0 as isize, exe, title: String::from_utf16_lossy(&title[..n as usize]) });
    TRUE
}

fn process_path(hwnd: HWND) -> Option<String> {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]).to_lowercase())
    }
}

/// Opens a program, shortcut or link.
pub fn run(what: &str) {
    unsafe {
        let file = HSTRING::from(what);
        ShellExecuteW(None, windows::core::w!("open"), PCWSTR(file.as_ptr()), PCWSTR::null(), PCWSTR::null(), SW_SHOWNORMAL);
    }
}

/// Brings a window forward, or minimizes it when it already is in front.
pub fn focus(hwnd: isize) {
    unsafe {
        let h = HWND(hwnd as *mut _);
        if GetForegroundWindow() == h && !IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_MINIMIZE);
            return;
        }
        if IsIconic(h).as_bool() {
            let _ = ShowWindow(h, SW_RESTORE);
        }
        let _ = SetForegroundWindow(h);
    }
}
