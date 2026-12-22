//! Windows for the desktop pieces.
//!
//! Each piece draws into a *layer*: a click-through window that only shows
//! composition visuals. Mouse input goes to separate invisible *hit* windows
//! sized to the parts you can actually point at, so the empty space around a
//! piece never blocks clicks on the apps underneath.

use crate::gfx::{v2, Gfx};
use std::sync::Once;
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::ContainerVisual;
use windows_numerics::Vector3;

pub const CLASS: PCWSTR = w!("CoolerWindows.Shell");

/// The main monitor, in physical pixels, plus its scale.
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub scale: f32,
}

impl Screen {
    pub fn primary() -> Screen {
        unsafe {
            let mon = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            let _ = GetMonitorInfoW(mon, &mut mi);
            let (mut dx, mut dy) = (96u32, 96u32);
            let _ = GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let r = mi.rcMonitor;
            Screen { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, scale: dx as f32 / 96.0 }
        }
    }
    /// Screen width in design pixels.
    pub fn dw(&self) -> f32 {
        self.w as f32 / self.scale
    }
    pub fn dh(&self) -> f32 {
        self.h as f32 / self.scale
    }
    /// Design pixels to physical.
    pub fn px(&self, d: f32) -> i32 {
        (d * self.scale).round() as i32
    }
}

pub fn dpi_aware() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn register_class(wndproc: WNDPROC) {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| unsafe {
        let inst = GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: wndproc,
            hInstance: inst.into(),
            lpszClassName: CLASS,
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassExW(&wc);
    });
}

fn create(ex: WINDOW_EX_STYLE, name: PCWSTR, x: i32, y: i32, w: i32, h: i32) -> Result<HWND> {
    unsafe {
        let inst = GetModuleHandleW(None)?;
        CreateWindowExW(ex, CLASS, name, WS_POPUP, x, y, w.max(1), h.max(1), None, None, Some(inst.into()), None)
    }
}

/// A hidden window that only receives messages (timers, data, Explorer restarts).
pub fn message_window() -> Result<HWND> {
    create(WS_EX_TOOLWINDOW, w!("CoolerWindows.Shell.Main"), 0, 0, 1, 1)
}

/// Where a layer sits in the window stack.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// Above apps (island, dock, corner, Control Center).
    Top,
    /// On the desktop, under apps (widgets).
    Desktop,
}

/// A click-through window that shows composition visuals.
pub struct Layer {
    pub hwnd: HWND,
    _target: DesktopWindowTarget,
    /// Scaled so children use design pixels.
    pub root: ContainerVisual,
    /// Position and size in physical pixels.
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub level: Level,
}

impl Layer {
    pub fn new(g: &Gfx, scr: &Screen, x: f32, y: f32, w: f32, h: f32, level: Level) -> Result<Layer> {
        let (px, py, pw, ph) = (scr.x + scr.px(x), scr.y + scr.px(y), scr.px(w), scr.px(h));
        let mut ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        if level == Level::Top {
            ex |= WS_EX_TOPMOST;
        }
        let hwnd = create(ex, w!("CoolerWindows.Layer"), px, py, pw, ph)?;
        unsafe {
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            // Lets the frosted backdrop brush see what is behind the window.
            let on = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_HOSTBACKDROPBRUSH, &on as *const _ as *const _, 4);
            // No Windows border or rounded corners on our own windows.
            let none = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &none as *const _ as *const _, 4);
            // Hide from Alt+Tab peeks and the screen-capture "flash".
            let ex_cloak = windows::core::BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_EXCLUDED_FROM_PEEK, &ex_cloak as *const _ as *const _, 4);
        }
        let interop: ICompositorDesktopInterop = g.c.cast()?;
        let target = unsafe { interop.CreateDesktopWindowTarget(hwnd, level == Level::Top)? };
        let root = g.container()?;
        root.SetScale(Vector3 { X: scr.scale, Y: scr.scale, Z: 1.0 })?;
        root.SetSize(v2(w, h))?;
        target.SetRoot(&root)?;
        let layer = Layer { hwnd, _target: target, root, x: px, y: py, w: pw, h: ph, level };
        layer.show(true);
        Ok(layer)
    }

    pub fn show(&self, on: bool) {
        unsafe {
            if on {
                if self.level == Level::Top {
                    let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNA);
                    self.to_bottom();
                }
            } else {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// Keeps a desktop layer under every app window.
    pub fn to_bottom(&self) {
        sink(self.hwnd);
    }
}

impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn is_topmost(h: HWND) -> bool {
    unsafe { GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 }
}

fn is_ours(h: HWND) -> bool {
    let mut cls = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut cls) };
    String::from_utf16_lossy(&cls[..n.max(0) as usize]).starts_with("CoolerWindows")
}

/// Puts a window under every app window but just above the desktop icons
/// (the very bottom would hide it behind the desktop itself).
pub fn sink(hwnd: HWND) {
    unsafe {
        if is_topmost(hwnd) {
            let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        let Some(desktop) = desktop_window() else { return };
        // Walk up from the desktop past our own desktop windows.
        let mut cur = GetWindow(desktop, GW_HWNDPREV).ok();
        while let Some(h) = cur {
            if h.0.is_null() || h == hwnd {
                return; // Already sitting right above the desktop.
            }
            if is_topmost(h) {
                return; // Nothing but always-on-top windows above: we're low enough.
            }
            if is_ours(h) {
                cur = GetWindow(h, GW_HWNDPREV).ok();
                continue;
            }
            // `h` is the lowest app window: go just below it.
            let _ = SetWindowPos(hwnd, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            return;
        }
    }
}

/// The top-level window that shows the desktop icons (Progman on current
/// Windows, a WorkerW on some older setups).
fn desktop_window() -> Option<HWND> {
    unsafe {
        let mut w: Option<HWND> = None;
        while let Ok(h) = FindWindowExW(None, w, w!("WorkerW"), None) {
            if h.0.is_null() {
                break;
            }
            if FindWindowExW(Some(h), None, w!("SHELLDLL_DefView"), None).map(|c| !c.0.is_null()).unwrap_or(false) {
                return Some(h);
            }
            w = Some(h);
        }
        FindWindowW(w!("Progman"), None).ok().filter(|h| !h.0.is_null())
    }
}

/// An invisible window that catches the mouse over part of a piece.
pub struct Hit {
    pub hwnd: HWND,
    pub level: Level,
    /// Position and size in design pixels (screen space).
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub shown: bool,
}

impl Hit {
    pub fn new(scr: &Screen, x: f32, y: f32, w: f32, h: f32, shown: bool) -> Result<Hit> {
        Hit::at(scr, x, y, w, h, shown, Level::Top)
    }

    pub fn at(scr: &Screen, x: f32, y: f32, w: f32, h: f32, shown: bool, level: Level) -> Result<Hit> {
        let mut ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED;
        if level == Level::Top {
            ex |= WS_EX_TOPMOST;
        }
        let hwnd = create(ex, w!("CoolerWindows.Hit"), scr.x + scr.px(x), scr.y + scr.px(y), scr.px(w), scr.px(h))?;
        unsafe {
            // Alpha 1 of 255: invisible, but it still receives the mouse.
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA)?;
            let none = DWMWCP_DONOTROUND;
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, &none as *const _ as *const _, 4);
        }
        let mut hit = Hit { hwnd, level, x, y, w, h, shown: false };
        hit.set(scr, x, y, w, h, shown);
        Ok(hit)
    }

    pub fn set(&mut self, scr: &Screen, x: f32, y: f32, w: f32, h: f32, shown: bool) {
        let changed = (self.x, self.y, self.w, self.h) != (x, y, w, h);
        if !changed && shown == self.shown {
            return;
        }
        self.x = x;
        self.y = y;
        self.w = w;
        self.h = h;
        self.shown = shown;
        unsafe {
            let flags = SWP_NOACTIVATE | if shown { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
            if self.level == Level::Top {
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), scr.x + scr.px(x), scr.y + scr.px(y), scr.px(w).max(1), scr.px(h).max(1), flags);
            } else {
                let _ = SetWindowPos(self.hwnd, None, scr.x + scr.px(x), scr.y + scr.px(y), scr.px(w).max(1), scr.px(h).max(1), flags | SWP_NOZORDER);
                if shown {
                    sink(self.hwnd);
                }
            }
        }
    }

    /// Desktop pieces: stay under app windows.
    pub fn keep_down(&self) {
        if self.level == Level::Desktop && self.shown {
            sink(self.hwnd);
        }
    }

    /// Asks Windows to tell us when the mouse leaves.
    pub fn track_leave(&self) {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: self.hwnd, dwHoverTime: 0 };
        unsafe {
            let _ = TrackMouseEvent(&mut t);
        }
    }
}

impl Drop for Hit {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// Cursor position in design pixels, relative to the screen.
pub fn cursor(scr: &Screen) -> (f32, f32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    ((p.x - scr.x) as f32 / scr.scale, (p.y - scr.y) as f32 / scr.scale)
}

/// Mouse position in a mouse message, in design pixels relative to the window.
pub fn mouse_pos(lp: LPARAM, scale: f32) -> (f32, f32) {
    let x = (lp.0 & 0xffff) as i16 as f32;
    let y = ((lp.0 >> 16) & 0xffff) as i16 as f32;
    (x / scale, y / scale)
}

/// True when the app in front fills the whole screen (a game or a video).
/// Is an app window in front? `Some(false)` on the desktop, `None` for
/// Windows' own pop-ups (Start, search, notifications), which shouldn't
/// change anything.
pub fn window_in_front() -> Option<bool> {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return Some(false);
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(fg, &mut cls);
        let name = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
        if name == "WorkerW" || name == "Progman" {
            return Some(false);
        }
        if name.starts_with("CoolerWindows")
            || name == "Shell_TrayWnd"
            || name == "Shell_SecondaryTrayWnd"
            || name == "Windows.UI.Core.CoreWindow"
            || name == "XamlExplorerHostIslandWindow"
            || name == "TopLevelWindowForOverflowXamlIsland"
            || name == "NotifyIconOverflowWindow"
        {
            return None;
        }
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return Some(false);
        }
        // A window that's there but hidden by Windows (another virtual desktop...).
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(fg, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut _, 4);
        if cloaked != 0 {
            return Some(false);
        }
        if GetWindowLongW(fg, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return None;
        }
        Some(true)
    }
}

pub fn fullscreen_app(scr: &Screen, ours: &[HWND]) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() || ours.contains(&fg) {
            return false;
        }
        let mut cls = [0u16; 64];
        let n = GetClassNameW(fg, &mut cls);
        let name = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
        if name == "WorkerW" || name == "Progman" || name == "Shell_TrayWnd" || name.starts_with("CoolerWindows") {
            return false;
        }
        // A maximized window still has its title bar; games and full-screen
        // video don't.
        let style = GetWindowLongW(fg, GWL_STYLE) as u32;
        if style & WS_CAPTION.0 == WS_CAPTION.0 {
            return false;
        }
        let mut r = RECT::default();
        if GetWindowRect(fg, &mut r).is_err() {
            return false;
        }
        r.left <= scr.x && r.top <= scr.y && r.right >= scr.x + scr.w && r.bottom >= scr.y + scr.h
    }
}
