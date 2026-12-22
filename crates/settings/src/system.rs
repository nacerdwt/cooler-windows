//! Small calls into Windows: the engine and the desktop processes, file
//! pickers, the wallpaper, fonts, app icons, the battery and the clock.
//! Nothing here keeps state.

use crate::AppWindow;
use cw_core::{config_dir, ENGINE_WINDOW_CLASS};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn from_wide(buf: &[u16]) -> String {
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..n])
}

fn exe_next_to_me(name: &str) -> Option<PathBuf> {
    std::env::current_exe().ok().map(|e| e.with_file_name(name))
}

// ---------------- engine (Windows tweaks) ----------------

fn find_engine() -> HWND {
    let class = wide(ENGINE_WINDOW_CLASS);
    unsafe { FindWindowW(class.as_ptr(), null()) }
}

pub fn engine_running() -> bool {
    !find_engine().is_null()
}

pub fn notify_engine(msg: u32) {
    let hwnd = find_engine();
    if hwnd.is_null() {
        ensure_engine_running(); // a fresh engine reads the config by itself
        return;
    }
    unsafe { PostMessageW(hwnd, msg, 0, 0) };
}

pub fn ensure_engine_running() {
    if engine_running() {
        return;
    }
    if let Some(exe) = exe_next_to_me("cooler-engine.exe") {
        let _ = std::process::Command::new(exe).spawn();
    }
}

// ---------------- desktop (dock, island, widgets) ----------------

pub fn shell_running() -> bool {
    let (class, title) = (wide("CoolerWindows.Shell"), wide("CoolerWindows.Shell.Main"));
    !unsafe { FindWindowW(class.as_ptr(), title.as_ptr()) }.is_null()
}

pub fn start_shell() {
    if shell_running() {
        return;
    }
    if let Some(exe) = exe_next_to_me("cooler-shell.exe") {
        let _ = std::process::Command::new(exe).spawn();
    }
}

/// Closes the desktop; it brings the taskbar back on its way out.
pub fn stop_shell() {
    if !shell_running() {
        return;
    }
    if let Some(exe) = exe_next_to_me("cooler-shell.exe") {
        let _ = std::process::Command::new(exe).arg("--stop").spawn();
    }
}

/// Closes the desktop and waits until the taskbar is back.
pub fn stop_shell_and_wait() {
    if let Some(exe) = exe_next_to_me("cooler-shell.exe") {
        let _ = std::process::Command::new(exe).arg("--stop").status();
    }
}

fn wait_for_engine(running: bool, seconds: u64) -> bool {
    for _ in 0..seconds * 10 {
        if engine_running() == running {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Undoes every Windows tweak, then closes the engine. It is started first
/// if needed: only the engine knows the values you had before.
pub fn restore_and_quit_engine() {
    ensure_engine_running();
    if !wait_for_engine(true, 6) {
        return;
    }
    let h = find_engine();
    unsafe {
        PostMessageW(h, cw_core::MSG_RESTORE, 0, 0);
        PostMessageW(h, cw_core::MSG_QUIT, 0, 0);
    }
    // Putting some settings back restarts Explorer, which takes a while.
    wait_for_engine(false, 25);
}

/// True if the app is already open; its window comes to the front.
pub fn show_other_window() -> bool {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name = wide("CoolerWindows.Settings.Mutex");
    unsafe {
        CreateMutexW(null(), 0, name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return false;
        }
        // The class keeps us from picking a folder that has the same name.
        let (class, title) = (wide("Window Class"), wide("Cooler Windows"));
        let h = FindWindowW(class.as_ptr(), title.as_ptr());
        if h.is_null() {
            return false;
        }
        ShowWindow(h, SW_RESTORE);
        SetForegroundWindow(h);
        true
    }
}

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

fn set_reg_string(path: &str, name: &str, value: &str) {
    let (p, n, v) = (wide(path), wide(name), wide(value));
    unsafe {
        RegSetKeyValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr(), REG_SZ, v.as_ptr() as *const _, (v.len() * 2) as u32);
    }
}

fn delete_reg_value(path: &str, name: &str) {
    let (p, n) = (wide(path), wide(name));
    unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr()) };
}

/// Starts the desktop when you sign in (the engine has its own entry).
pub fn set_shell_autostart(on: bool) {
    match exe_next_to_me("cooler-shell.exe") {
        Some(exe) if on => set_reg_string(RUN, "CoolerWindowsDesktop", &format!("\"{}\"", exe.display())),
        _ => delete_reg_value(RUN, "CoolerWindowsDesktop"),
    }
}

pub fn remove_engine_autostart() {
    delete_reg_value(RUN, "CoolerWindows");
}

// ---------------- registry reads ----------------

fn read_dword(path: &str, name: &str) -> Option<u32> {
    let (p, n) = (wide(path), wide(name));
    let mut v = 0u32;
    let mut size = 4u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr(), RRF_RT_REG_DWORD, null_mut(), &mut v as *mut u32 as *mut _, &mut size) };
    (r == 0).then_some(v)
}

/// Your Windows accent color as 0xRRGGBB (Windows stores 0xAABBGGRR).
#[allow(dead_code)]
pub fn windows_accent() -> u32 {
    read_dword(r"Software\Microsoft\Windows\DWM", "AccentColor")
        .map(|abgr| ((abgr & 0xFF) << 16) | (abgr & 0xFF00) | ((abgr >> 16) & 0xFF))
        .unwrap_or(0x0078D4)
}

// ---------------- wallpaper ----------------

/// How Windows fits your wallpaper now (the raw WallpaperStyle value).
pub fn wallpaper_style() -> Option<String> {
    let (p, n) = (wide(r"Control Panel\Desktop"), wide("WallpaperStyle"));
    let mut buf = [0u16; 16];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut size) };
    (r == 0).then(|| from_wide(&buf)).filter(|s| !s.is_empty())
}

/// The plain color behind the wallpaper, as 0xRRGGBB.
pub fn background_color() -> Option<u32> {
    let (p, n) = (wide(r"Control Panel\Colors"), wide("Background"));
    let mut buf = [0u16; 32];
    let mut size = (buf.len() * 2) as u32;
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, p.as_ptr(), n.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr() as *mut _, &mut size) };
    if r != 0 {
        return None;
    }
    let text = from_wide(&buf);
    let mut c = text.split_whitespace().map(|v| v.parse::<u8>().ok());
    let (r, g, b) = (c.next()??, c.next()??, c.next()??);
    Some((r as u32) << 16 | (g as u32) << 8 | b as u32)
}

/// The picture Windows shows now ("" when it is a solid color).
pub fn current_wallpaper() -> String {
    let mut buf = [0u16; 520];
    let ok = unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, buf.len() as u32, buf.as_mut_ptr() as *mut _, 0) };
    if ok == 0 {
        return String::new();
    }
    let p = from_wide(&buf);
    if !p.is_empty() && Path::new(&p).exists() {
        return p;
    }
    // Slideshows and some themes only keep this copy.
    std::env::var_os("APPDATA")
        .map(|a| PathBuf::from(a).join(r"Microsoft\Windows\Themes\TranscodedWallpaper"))
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Sets a picture. `fit`: "fill", "fit" or "center".
pub fn set_wallpaper(path: &Path, fit: &str) -> bool {
    // Names from the app, or a raw WallpaperStyle number when restoring yours.
    let style = match fit {
        "fit" => "6",
        "center" => "0",
        "fill" => "10",
        raw if !raw.is_empty() && raw.chars().all(|c| c.is_ascii_digit()) => raw,
        _ => "10",
    };
    set_reg_string(r"Control Panel\Desktop", "WallpaperStyle", style);
    set_reg_string(r"Control Panel\Desktop", "TileWallpaper", "0");
    let p = wide(&path.to_string_lossy());
    unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, p.as_ptr() as *mut _, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) != 0 }
}

/// A plain color instead of a picture. `rgb` is 0xRRGGBB.
pub fn set_solid(rgb: u32) -> bool {
    let (r, g, b) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
    set_reg_string(r"Control Panel\Colors", "Background", &format!("{r} {g} {b}"));
    let colorref: u32 = r | (g << 8) | (b << 16);
    let which = [COLOR_DESKTOP as i32];
    let empty = wide("");
    unsafe {
        SetSysColors(1, which.as_ptr(), [colorref].as_ptr());
        SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, empty.as_ptr() as *mut _, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) != 0
    }
}

// ---------------- pictures ----------------

pub fn to_image(rgba: &image::RgbaImage) -> Image {
    Image::from_rgba8(SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
}

/// A picture file, shrunk to `max` pixels wide so it costs little memory.
pub fn load_rgba(path: &Path, max: u32) -> Option<image::RgbaImage> {
    let bytes = std::fs::read(path).ok()?;
    let img = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.decode().ok()?;
    let img = if img.width() > max { img.thumbnail(max, max) } else { img };
    Some(img.to_rgba8())
}

// ---------------- file pickers ----------------

pub fn hwnd(ui: &AppWindow) -> HWND {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = ui.window().window_handle();
    match handle.window_handle().map(|h| h.as_raw()) {
        Ok(RawWindowHandle::Win32(w)) => w.hwnd.get() as HWND,
        _ => null_mut(),
    }
}

/// `filter` is pairs like [("Pictures", "*.jpg;*.png")].
fn file_dialog(owner: HWND, title: &str, filter: &[(&str, &str)], save_as: Option<&str>) -> Option<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut f: Vec<u16> = Vec::new();
    for (name, pat) in filter {
        f.extend(name.encode_utf16());
        f.push(0);
        f.extend(pat.encode_utf16());
        f.push(0);
    }
    f.push(0);
    let title = wide(title);
    let mut file = [0u16; 1024];
    if let Some(name) = save_as {
        for (i, c) in name.encode_utf16().take(1000).enumerate() {
            file[i] = c;
        }
    }
    let def_ext = wide("toml");
    unsafe {
        let mut o: OPENFILENAMEW = std::mem::zeroed();
        o.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        o.hwndOwner = owner;
        o.lpstrFilter = f.as_ptr();
        o.nFilterIndex = 1;
        o.lpstrFile = file.as_mut_ptr();
        o.nMaxFile = file.len() as u32;
        o.lpstrTitle = title.as_ptr();
        let ok = if save_as.is_some() {
            o.lpstrDefExt = def_ext.as_ptr();
            o.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
            GetSaveFileNameW(&mut o)
        } else {
            o.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
            GetOpenFileNameW(&mut o)
        };
        (ok != 0).then(|| PathBuf::from(from_wide(&file)))
    }
}

pub fn pick_file(owner: HWND, title: &str, filter: &[(&str, &str)]) -> Option<PathBuf> {
    file_dialog(owner, title, filter, None)
}

pub fn pick_save(owner: HWND, title: &str, filter: &[(&str, &str)], name: &str) -> Option<PathBuf> {
    file_dialog(owner, title, filter, Some(name))
}

pub fn open(path: &Path) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let (verb, p) = (wide("open"), wide(&path.to_string_lossy()));
    unsafe { ShellExecuteW(null_mut(), verb.as_ptr(), p.as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

// ---------------- fonts ----------------

/// Every font family on this PC, sorted.
pub fn fonts() -> Vec<String> {
    unsafe extern "system" fn each(lf: *const LOGFONTW, _tm: *const TEXTMETRICW, _kind: u32, out: LPARAM) -> i32 {
        let out = &mut *(out as *mut Vec<String>);
        let name = from_wide(&(*lf).lfFaceName);
        if !name.is_empty() && !name.starts_with('@') {
            out.push(name);
        }
        1
    }
    let mut out: Vec<String> = Vec::new();
    unsafe {
        let dc = GetDC(null_mut());
        let mut lf: LOGFONTW = std::mem::zeroed();
        lf.lfCharSet = DEFAULT_CHARSET as _;
        EnumFontFamiliesExW(dc, &lf, Some(each), &mut out as *mut Vec<String> as LPARAM, 0);
        ReleaseDC(null_mut(), dc);
    }
    out.sort_by_key(|s| s.to_lowercase());
    out.dedup();
    out
}

// ---------------- apps ----------------

/// The shortcuts you pinned to the Windows taskbar, File Explorer first.
pub fn taskbar_pins() -> Vec<String> {
    let Some(appdata) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(appdata).join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar");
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
    if let Some(i) = v.iter().position(|s| s.to_lowercase().contains("file explorer")) {
        let e = v.remove(i);
        v.insert(0, e);
    }
    v
}

/// The icon Explorer shows for a file, 32 px.
pub fn app_icon(path: &str) -> Option<image::RgbaImage> {
    use windows_sys::Win32::UI::Shell::*;
    unsafe {
        let p = wide(path);
        let mut info: SHFILEINFOW = std::mem::zeroed();
        let r = SHGetFileInfoW(p.as_ptr(), 0, &mut info, std::mem::size_of::<SHFILEINFOW>() as u32, SHGFI_ICON | SHGFI_LARGEICON);
        if r == 0 || info.hIcon.is_null() {
            return None;
        }
        let out = icon_pixels(info.hIcon);
        DestroyIcon(info.hIcon);
        out
    }
}

unsafe fn icon_pixels(icon: HICON) -> Option<image::RgbaImage> {
    let mut ii: ICONINFO = std::mem::zeroed();
    if GetIconInfo(icon, &mut ii) == 0 {
        return None;
    }
    let result = (|| {
        if ii.hbmColor.is_null() {
            return None;
        }
        let mut bm: BITMAP = std::mem::zeroed();
        if GetObjectW(ii.hbmColor, std::mem::size_of::<BITMAP>() as i32, &mut bm as *mut _ as *mut _) == 0 {
            return None;
        }
        let (w, h) = (bm.bmWidth.max(1) as u32, bm.bmHeight.unsigned_abs().max(1));
        let mut bi: BITMAPINFO = std::mem::zeroed();
        bi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bi.bmiHeader.biWidth = w as i32;
        bi.bmiHeader.biHeight = -(h as i32);
        bi.bmiHeader.biPlanes = 1;
        bi.bmiHeader.biBitCount = 32;
        bi.bmiHeader.biCompression = BI_RGB;
        let mut px = vec![0u8; (w * h * 4) as usize];
        let dc = GetDC(null_mut());
        let lines = GetDIBits(dc, ii.hbmColor, 0, h, px.as_mut_ptr() as *mut _, &mut bi, DIB_RGB_COLORS);
        ReleaseDC(null_mut(), dc);
        if lines == 0 {
            return None;
        }
        let no_alpha = px.chunks(4).all(|c| c[3] == 0);
        for c in px.chunks_mut(4) {
            c.swap(0, 2); // BGRA -> RGBA
            if no_alpha {
                c[3] = 255;
            }
        }
        image::RgbaImage::from_raw(w, h, px)
    })();
    if !ii.hbmColor.is_null() {
        DeleteObject(ii.hbmColor);
    }
    if !ii.hbmMask.is_null() {
        DeleteObject(ii.hbmMask);
    }
    result
}

/// Program names of the apps you have open now, like "photoshop.exe".
pub fn open_apps() -> Vec<String> {
    use windows_sys::Win32::System::Threading::*;
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        let out = &mut *(out as *mut Vec<String>);
        if IsWindowVisible(hwnd) == 0 || GetWindowTextLengthW(hwnd) == 0 || !GetWindow(hwnd, GW_OWNER).is_null() {
            return 1;
        }
        if (GetWindowLongW(hwnd, GWL_EXSTYLE) as u32) & WS_EX_TOOLWINDOW != 0 {
            return 1;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        let proc = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if proc.is_null() {
            return 1;
        }
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        if QueryFullProcessImageNameW(proc, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0 {
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            if let Some(name) = Path::new(&path).file_name() {
                out.push(name.to_string_lossy().to_lowercase());
            }
        }
        CloseHandle(proc);
        1
    }
    let mut out: Vec<String> = Vec::new();
    unsafe { EnumWindows(Some(each), &mut out as *mut Vec<String> as LPARAM) };
    const SKIP: [&str; 8] =
        ["explorer.exe", "applicationframehost.exe", "textinputhost.exe", "systemsettings.exe", "cooler-windows.exe", "cooler-shell.exe", "cooler-engine.exe", "shellexperiencehost.exe"];
    out.retain(|n| !SKIP.contains(&n.as_str()));
    out.sort();
    out.dedup();
    out
}

// ---------------- the rest ----------------

pub fn has_battery() -> bool {
    use windows_sys::Win32::System::Power::*;
    let mut s: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    unsafe { GetSystemPowerStatus(&mut s) != 0 && s.BatteryFlag & 128 == 0 && s.BatteryFlag != 255 }
}

/// Dark title bar in the app's own color. `rgb` is 0xRRGGBB.
pub fn title_bar(ui: &AppWindow, rgb: u32) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let h = hwnd(ui);
    if h.is_null() {
        return;
    }
    // A pale bar needs dark buttons and title.
    let on: i32 = if rgb >> 16 > 0x80 { 0 } else { 1 };
    let caption: u32 = ((rgb & 0xff) << 16) | (rgb & 0xff00) | ((rgb >> 16) & 0xff);
    unsafe {
        DwmSetWindowAttribute(h, DWMWA_USE_IMMERSIVE_DARK_MODE as _, &on as *const i32 as *const _, 4);
        DwmSetWindowAttribute(h, DWMWA_CAPTION_COLOR as _, &caption as *const u32 as *const _, 4);
    }
}

/// Local time as ("9:42", "Monday, 14 December").
pub fn local_time() -> (String, String) {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    (
        format!("{:02}:{:02}", t.wHour, t.wMinute),
        format!("{}, {} {}", DAYS[(t.wDayOfWeek % 7) as usize], t.wDay, MONTHS[(t.wMonth.clamp(1, 12) - 1) as usize]),
    )
}

/// For the calendar: weekday, "December 2026", day, empty cells before the
/// 1st (Monday first) and days in the month.
pub fn today() -> (String, String, i32, i32, i32, i32) {
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let (_, date) = local_time();
    let (weekday, rest) = date.split_once(", ").unwrap_or(("", ""));
    let month = rest.split_once(' ').map(|(_, m)| m).unwrap_or("");
    let (y, day) = (t.wYear as i32, t.wDay as i32);
    let month_len = |m: u16| match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let (days, prev) = (month_len(t.wMonth), month_len(if t.wMonth == 1 { 12 } else { t.wMonth - 1 }));
    // Monday = 0, then back to the 1st.
    let monday_based = (t.wDayOfWeek as i32 + 6) % 7;
    let lead = (monday_based - (day - 1)).rem_euclid(7);
    (weekday.to_uppercase(), format!("{month} {y}"), day, lead, days, prev)
}

/// The desktop's log, for when something looks wrong.
pub fn desktop_log() -> PathBuf {
    config_dir().join("shell.log")
}
