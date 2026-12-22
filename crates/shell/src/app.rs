//! The desktop program: owns every piece, routes mouse input, data and timers.

use crate::config::ShellConfig;
use crate::corner::Corner;
use crate::ctx::{Act, Ctx, Out, Shared};
use crate::data::{self, clip, MediaFeed, StatsReader};
use crate::dock::Dock;
use crate::gfx::Gfx;
use crate::island::{Island, Tab};
use crate::theme::Themes;
use cw_core::shell::Rules;
use crate::widgets::Widgets;
use crate::wins::{self, Screen};
use crate::{apps, taskbar};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::System::Console::SetConsoleCtrlHandler;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Mouse events, in design pixels relative to the hit window.
#[derive(Clone, Copy, Debug)]
pub enum Ev {
    #[allow(dead_code)]
    Enter,
    Leave,
    Move(f32, f32),
    Down(f32, f32),
    Up(f32, f32),
}

const T_SEC: usize = 1;
const T_POLL: usize = 2;
const T_REHIDE: usize = 3;
const T_HIDE: usize = 4;
const T_FIRST_LATER: usize = 100;
const HOTKEY_QUIT: i32 = 1;
const WM_HOTKEY_: u32 = 0x0312;
/// Not exported under this name by every version of the bindings.
const WM_MOUSELEAVE_: u32 = 0x02A3;
const WM_CLIPBOARDUPDATE_: u32 = 0x031D;
const WM_MEDIA: u32 = WM_APP + 1;

pub struct App {
    g: Gfx,
    cfg: ShellConfig,
    themes: Themes,
    scr: Screen,
    main: HWND,
    later: HashMap<usize, Act>,
    next_timer: usize,
    d: Shared,
    media: MediaFeed,
    stats: StatsReader,
    island: Option<Island>,
    dock: Option<Dock>,
    corner: Option<Corner>,
    widgets: Option<Widgets>,
    hidden: bool,
    cfg_time: Option<SystemTime>,
    cursor: (f32, f32),
    moved_at: Instant,
    taskbar_created: u32,
    /// The previous run did not close properly: leave the taskbar alone.
    safe: bool,
    /// How often Windows brought the taskbar back by itself.
    reshown: u32,
    /// Second of the last time it came back.
    reshown_at: u64,
    /// The widgets being replaced, while they fade out.
    old_widgets: Option<Widgets>,
    ticks: u64,
    /// Rules that switch templates by themselves.
    rules: Rules,
    rules_time: Option<SystemTime>,
    /// The rule in charge right now (index), if any.
    rule_on: Option<usize>,
    /// "Show on hover": an app window is in front, and since when the mouse
    /// left the island or dock.
    front: bool,
    island_left: Option<Instant>,
    dock_left: Option<Instant>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs a piece's method with a fresh context, then carries out what it asked.
macro_rules! piece {
    ($app:ident, $field:ident, |$p:ident, $cx:ident| $body:expr) => {{
        let mut out = Vec::new();
        if let Some($p) = $app.$field.as_mut() {
            #[allow(unused_mut)]
            let mut $cx = Ctx { g: &$app.g, t: $app.themes.pick(stringify!($field)), scr: &$app.scr, cfg: &$app.cfg, d: &$app.d, main: $app.main, out: &mut out };
            let r: windows::core::Result<()> = (|| $body)();
            if let Err(e) = r {
                log(&format!("{}: {e}", stringify!($field)));
            }
        }
        $app.run_out(out);
    }};
}

pub fn log(text: &str) {
    eprintln!("{text}");
    let path = cw_core::config_dir().join("shell.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{text}");
    }
}

pub fn run() {
    unsafe {
        let _ = CreateMutexW(None, false, w!("CoolerWindows.Shell.Mutex"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            eprintln!("Cooler Windows desktop is already running.");
            return;
        }
    }
    // Whatever happens, never leave you without a taskbar.
    taskbar::recover();
    let safe = taskbar::begin_run();
    if safe {
        log("The last run did not close properly, so the taskbar stays visible this time.");
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        taskbar::restore();
        log(&format!("crash: {info}"));
        default_hook(info);
    }));
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(console_closed), true);
        wins::dpi_aware();
        let _ = RoInitialize(RO_INIT_SINGLETHREADED);
    }
    let _queue = unsafe {
        CreateDispatcherQueueController(DispatcherQueueOptions {
            dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
            threadType: DQTYPE_THREAD_CURRENT,
            // COM is already set up on this thread (Microsoft: use NONE with THREAD_CURRENT).
            apartmentType: DQTAT_COM_NONE,
        })
    };
    wins::register_class(Some(wndproc));
    let g = match Gfx::new() {
        Ok(g) => g,
        Err(e) => return fail(&format!("Could not start the graphics: {e}")),
    };
    let main = match wins::message_window() {
        Ok(h) => h,
        Err(e) => return fail(&format!("Could not create the main window: {e}")),
    };
    let cfg = ShellConfig::load();
    g.set_fonts(&cfg.text_font, &cfg.clock_font);
    let themes = Themes::from(&cfg);
    let scr = Screen::primary();
    let media = MediaFeed::start(main, WM_MEDIA);
    let stats = StatsReader::new();
    let (vol, muted) = data::volume();
    let d = Shared { stats: stats.now.clone(), vol, muted, now: Some(data::now()), ..Default::default() };
    clip::listen(main);
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let mut app = App {
        g,
        cfg,
        themes,
        scr,
        main,
        later: HashMap::new(),
        next_timer: T_FIRST_LATER,
        d,
        media,
        stats,
        island: None,
        dock: None,
        corner: None,
        widgets: None,
        old_widgets: None,
        hidden: false,
        cfg_time: ShellConfig::modified(),
        cursor: (0.0, 0.0),
        moved_at: Instant::now(),
        taskbar_created,
        safe,
        reshown: 0,
        reshown_at: 0,
        ticks: 0,
        rules: Rules::load(),
        rules_time: Rules::modified(),
        rule_on: None,
        front: false,
        island_left: None,
        dock_left: None,
    };
    // A rule may be in charge from the start (it's night, a game is open...).
    app.rule_on = app.rule_now(false);
    if app.rule_on.is_some() {
        app.cfg = app.wanted();
        app.themes = Themes::from(&app.cfg);
        app.g.set_fonts(&app.cfg.text_font, &app.cfg.clock_font);
    }
    app.build();
    APP.with(|a| *a.borrow_mut() = Some(app));
    unsafe {
        // Emergency exit, always available: Ctrl + Alt + Shift + X.
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        if RegisterHotKey(Some(main), HOTKEY_QUIT, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, 'X' as u32).is_err() {
            log("Could not register Ctrl+Alt+Shift+X");
        }
        SetTimer(Some(main), T_SEC, 1000, None);
        SetTimer(Some(main), T_POLL, 33, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Some(mut app) = APP.with(|a| a.borrow_mut().take()) {
        app.teardown();
    }
    taskbar::restore();
    taskbar::end_run();
}

fn fail(text: &str) {
    log(text);
    taskbar::restore();
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        MessageBoxW(None, windows::core::PCWSTR(wide.as_ptr()), w!("Cooler Windows"), MB_ICONERROR);
    }
}

/// Closing the console window during development: give the taskbar back. It
/// counts as a normal exit, so the next run isn't in safe mode.
unsafe extern "system" fn console_closed(_kind: u32) -> windows::core::BOOL {
    taskbar::restore();
    taskbar::end_run();
    TRUE
}

impl App {
    /// Creates every piece the settings turn on.
    fn build(&mut self) {
        // The taskbar goes a few seconds after the pieces are up, so if
        // anything is wrong you still have it.
        if self.cfg.hide_taskbar && !self.safe {
            unsafe {
                SetTimer(Some(self.main), T_HIDE, 4000, None);
            }
        } else {
            taskbar::restore();
        }
        if !self.cfg.widgets.is_empty() && !self.cfg.widgets_hidden {
            self.widgets = self.make(|cx| Widgets::new(cx), "widgets");
        }
        if self.cfg.dock {
            self.dock = self.make(|cx| Dock::new(cx), "dock");
        }
        if self.cfg.island {
            self.island = self.make(|cx| Island::new(cx), "island");
        }
        if self.cfg.corner {
            self.corner = self.make(|cx| Corner::new(cx), "corner");
        }
    }

    fn make<T>(&mut self, f: impl FnOnce(&mut Ctx) -> windows::core::Result<T>, name: &str) -> Option<T> {
        let mut out = Vec::new();
        let r = {
            let mut cx = Ctx { g: &self.g, t: self.themes.pick(name), scr: &self.scr, cfg: &self.cfg, d: &self.d, main: self.main, out: &mut out };
            f(&mut cx)
        };
        self.run_out(out);
        match r {
            Ok(p) => Some(p),
            Err(e) => {
                log(&format!("Could not start the {name}: {e}"));
                None
            }
        }
    }

    fn teardown(&mut self) {
        self.island = None;
        self.dock = None;
        self.corner = None;
        self.widgets = None;
        self.old_widgets = None;
    }

    /// Only widgets changed (shown, hidden, locked, added): the island and
    /// dock stay as they are, and the widgets cross over softly.
    fn swap_widgets(&mut self) {
        let old = self.widgets.take();
        let before = old.as_ref().map(|w| w.ids()).unwrap_or_default();
        if !self.cfg.widgets.is_empty() && !self.cfg.widgets_hidden {
            self.widgets = self.make(|cx| Widgets::new(cx), "widgets");
        }
        let now = self.widgets.as_ref().map(|w| w.ids()).unwrap_or_default();
        piece!(self, widgets, |p, cx| p.greet(&cx, &before));
        self.old_widgets = old;
        piece!(self, old_widgets, |p, cx| p.retire(&cx, &now));
        self.later(320, Act::OldWidgetsGone);
        if self.hidden {
            self.show_all(false);
        }
    }

    /// Settings changed: rebuild everything with the new look.
    fn reload(&mut self) {
        let next = self.wanted();
        let scr = Screen::primary();
        let same_screen = (scr.w, scr.h, scr.scale) == (self.scr.w, self.scr.h, self.scr.scale);
        if same_screen {
            // The same settings apart from the widgets?
            let mut a = next.clone();
            a.widgets = self.cfg.widgets.clone();
            a.custom = self.cfg.custom.clone();
            a.widget_pos = self.cfg.widget_pos.clone();
            a.widgets_locked = self.cfg.widgets_locked;
            a.widgets_hidden = self.cfg.widgets_hidden;
            if a == self.cfg {
                if next != self.cfg {
                    self.cfg = next;
                    self.swap_widgets();
                }
                return;
            }
        }
        self.cfg = next;
        self.themes = Themes::from(&self.cfg);
        self.g.set_fonts(&self.cfg.text_font, &self.cfg.clock_font);
        self.scr = scr;
        self.teardown();
        self.build();
        // Rebuilt during a game or video: stay out of the way.
        if self.hidden {
            self.show_all(false);
        }
    }

    /// Your template, or the one a switching rule picks right now.
    fn wanted(&self) -> ShellConfig {
        let mine = ShellConfig::load();
        let Some(rule) = self.rule_on.and_then(|i| self.rules.rules.get(i)) else { return mine };
        let Some(mut c) = cw_core::shell::resolve(&rule.use_template) else { return mine };
        // The taskbar and widget lock/hide are yours, not the template's.
        c.keep_mine(&mine);
        if rule.hide_widgets {
            c.widgets.clear();
        }
        c
    }

    /// The first switched-on rule that matches now.
    fn rule_now(&self, full: bool) -> Option<usize> {
        let n = data::now();
        let weekday = ((n.weekday + 6) % 7) as u8; // rules count from Monday
        let minutes = n.hour as u32 * 60 + n.minute as u32;
        let mut open: Option<Vec<String>> = None;
        self.rules.rules.iter().position(|r| {
            r.on && match r.kind.as_str() {
                "time" => r.time_matches(weekday, minutes),
                "app" => {
                    let list = open.get_or_insert_with(|| {
                        apps::windows()
                            .into_iter()
                            .filter_map(|w| std::path::Path::new(&w.exe).file_name().map(|f| f.to_string_lossy().to_lowercase()))
                            .collect()
                    });
                    let want = r.app.trim().to_lowercase();
                    !want.is_empty() && list.iter().any(|e| *e == want)
                }
                "game" => full,
                "battery" => battery_saver_on(),
                _ => false,
            }
        })
    }

    fn show_all(&mut self, on: bool) {
        piece!(self, island, |p, cx| {
            p.show(&cx, on);
            Ok(())
        });
        piece!(self, dock, |p, cx| {
            p.show(&cx, on);
            Ok(())
        });
        piece!(self, corner, |p, cx| {
            p.show(&cx, on);
            Ok(())
        });
        if let Some(w) = &mut self.widgets {
            w.show(&self.scr, on);
        }
    }

    /// Runs `act` once after `ms` milliseconds.
    fn later(&mut self, ms: u32, act: Act) {
        let id = self.next_timer;
        self.next_timer += 1;
        if self.next_timer > 10_000 {
            self.next_timer = T_FIRST_LATER;
        }
        self.later.insert(id, act);
        unsafe {
            SetTimer(Some(self.main), id, ms.max(1), None);
        }
    }

    fn run_out(&mut self, out: Vec<Out>) {
        for o in out {
            match o {
                Out::Later(ms, a) => self.later(ms, a),
                Out::Media(c) => self.media.send(c),
                Out::Volume(v) => {
                    data::set_volume(v);
                    self.d.vol = v;
                    self.d.muted = false;
                    self.sound_changed();
                }
                Out::Mute => {
                    data::toggle_mute();
                    let (v, m) = data::volume();
                    self.d.vol = v;
                    self.d.muted = m;
                    self.sound_changed();
                }
                Out::Copy(text) => clip::write(self.main, &text),
                Out::Run(what) => {
                    if !what.is_empty() {
                        apps::run(&what);
                    }
                }
                Out::Focus(h) => apps::focus(h),
                Out::WidgetMoved(id, x, y) => self.save_widget_spot(&id, x, y),
                Out::Settings => {
                    let exe = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join("cooler-windows.exe")));
                    match exe {
                        Some(p) if p.exists() => apps::run(&p.to_string_lossy()),
                        _ => log("Could not find cooler-windows.exe next to cooler-shell.exe"),
                    }
                }
            }
        }
    }

    /// Writes a dragged widget's spot into shell.toml without rebuilding
    /// (the desktop already shows it there).
    fn save_widget_spot(&mut self, id: &str, x: f32, y: f32) {
        // Read the file itself: the template on screen may be one a rule picked.
        let mut disk = ShellConfig::load();
        disk.widget_pos.retain(|p| p.id != id);
        disk.widget_pos.push(cw_core::shell::WidgetPos { id: id.to_string(), x, y });
        match disk.save() {
            Ok(()) => {
                self.cfg_time = ShellConfig::modified();
                self.cfg.widget_pos = disk.widget_pos;
            }
            Err(e) => log(&format!("Could not save where the widget went: {e}")),
        }
    }

    fn sound_changed(&mut self) {
        piece!(self, island, |p, cx| p.refresh(&mut cx, Tab::Sound));
        piece!(self, corner, |p, cx| p.refresh(&mut cx, false));
    }

    fn act(&mut self, a: Act) {
        match a {
            Act::Blink | Act::IslandLeave | Act::IslandSettle | Act::ClipFlashEnd => piece!(self, island, |p, cx| p.act(&mut cx, a)),
            Act::CornerHide | Act::CcLeave => piece!(self, corner, |p, cx| p.act(&mut cx, a)),
            Act::OldWidgetsGone => self.old_widgets = None,
            Act::DockLeave | Act::DockLaunchEnd(_) => piece!(self, dock, |p, cx| p.act(&mut cx, a)),
        }
    }

    fn timer(&mut self, id: usize) {
        match id {
            T_SEC => self.second(),
            T_POLL => self.poll(),
            T_HIDE => {
                unsafe {
                    let _ = KillTimer(Some(self.main), T_HIDE);
                }
                taskbar::hide();
            }
            T_REHIDE => {
                unsafe {
                    let _ = KillTimer(Some(self.main), T_REHIDE);
                }
                if self.cfg.hide_taskbar && !self.safe {
                    taskbar::hide_again();
                }
            }
            _ => {
                unsafe {
                    let _ = KillTimer(Some(self.main), id);
                }
                if let Some(act) = self.later.remove(&id) {
                    self.act(act);
                }
            }
        }
    }

    /// 30 times a second: the eyes and the hidden corner follow the mouse.
    fn poll(&mut self) {
        if self.hidden {
            return;
        }
        let cur = wins::cursor(&self.scr);
        if (cur.0 - self.cursor.0).abs() > 0.5 || (cur.1 - self.cursor.1).abs() > 0.5 {
            self.cursor = cur;
            self.moved_at = Instant::now();
        }
        let idle = self.moved_at.elapsed().as_secs_f32();
        piece!(self, island, |p, cx| {
            if idle < 0.1 && p.sleeping {
                p.wake(&cx)?;
            }
            p.follow(&mut cx, cur, idle)
        });
        piece!(self, corner, |p, cx| p.poll(&mut cx, cur));
        self.autohide(cur);
    }

    /// "Show on hover" for the island and dock: there on the desktop; with an
    /// app window in front they slide away, and come back while the mouse
    /// touches the top middle (island) or bottom middle (dock) of the screen.
    fn autohide(&mut self, cur: (f32, f32)) {
        if !self.cfg.island_autohide && !self.cfg.dock_autohide {
            return;
        }
        if let Some(f) = wins::window_in_front() {
            self.front = f;
        }
        let (dw, dh) = (self.scr.dw(), self.scr.dh());
        let now = Instant::now();
        // Away once the mouse has been off it for a moment.
        let away = |keep: bool, left: &mut Option<Instant>| -> bool {
            if keep {
                *left = None;
                false
            } else {
                now.duration_since(*left.get_or_insert(now)) > Duration::from_millis(450)
            }
        };
        let inside = |r: (f32, f32, f32, f32), m: f32| cur.0 >= r.0 - m && cur.0 <= r.0 + r.2 + m && cur.1 >= r.1 - m && cur.1 <= r.1 + r.3 + m;
        if self.cfg.island_autohide {
            if let Some(isl) = &self.island {
                let r = (isl.hit.x, isl.hit.y, isl.hit.w, isl.hit.h);
                let edge = cur.1 <= 2.0 && (cur.0 - dw / 2.0).abs() <= 220.0;
                let keep = !self.front || edge || isl.busy() || (!isl.tucked() && inside(r, 24.0));
                let go = away(keep, &mut self.island_left);
                piece!(self, island, |p, cx| p.tuck(&cx, go));
            }
        }
        if self.cfg.dock_autohide {
            if let Some(dock) = &self.dock {
                let r = (dock.hit.x, dock.hit.y, dock.hit.w, dock.hit.h);
                let edge = cur.1 >= dh - 2.0 && (cur.0 - dw / 2.0).abs() <= (r.2 / 2.0).max(200.0);
                let keep = !self.front || edge || (!dock.tucked() && inside(r, 16.0));
                let go = away(keep, &mut self.dock_left);
                piece!(self, dock, |p, cx| p.tuck(&cx, go));
            }
        }
    }

    /// Once a second.
    fn second(&mut self) {
        self.ticks += 1;
        self.d.now = Some(data::now());
        self.d.media = self.media.get();
        piece!(self, island, |p, cx| p.tick(&mut cx));
        piece!(self, widgets, |p, cx| p.tick(&mut cx));
        piece!(self, corner, |p, cx| p.refresh(&mut cx, true));

        // Hide everything while a game or video fills the screen.
        let mut ours = Vec::new();
        if let Some(p) = &self.island {
            ours.extend(p.hwnds());
        }
        if let Some(p) = &self.dock {
            ours.extend(p.hwnds());
        }
        if let Some(p) = &self.corner {
            ours.extend(p.hwnds());
        }
        if let Some(p) = &self.widgets {
            ours.extend(p.hwnds());
        }
        let full = wins::fullscreen_app(&self.scr, &ours);
        if full != self.hidden {
            self.hidden = full;
            self.show_all(!full);
        }

        if self.ticks % 2 == 0 {
            self.d.stats = self.stats.read().clone();
            piece!(self, widgets, |p, cx| p.stats(&mut cx));
            piece!(self, island, |p, cx| p.refresh(&mut cx, Tab::Widgets));
            if !self.hidden {
                piece!(self, dock, |p, cx| p.refresh(&mut cx));
            }
            let (v, m) = data::volume();
            if (v - self.d.vol).abs() > 0.004 || m != self.d.muted {
                self.d.vol = v;
                self.d.muted = m;
                self.sound_changed();
            }
            // Windows brings the taskbar back now and then (a notification, an
            // update): hide it again. Five times within a minute means
            // something insists, so stop fighting it.
            if self.reshown < 5 && self.ticks.saturating_sub(self.reshown_at) > 60 {
                self.reshown = 0;
            }
            if self.cfg.hide_taskbar && !self.safe && self.reshown < 5 && taskbar::reappeared() {
                self.reshown += 1;
                self.reshown_at = self.ticks;
                taskbar::hide_again();
                if self.reshown == 5 {
                    log("Windows keeps showing the taskbar, so it stays visible.");
                }
            }
            if let Some(w) = &self.widgets {
                w.keep_down();
            }
            if let Some(d) = &self.dock {
                d.keep_down();
            }
            if let Some(i) = &self.island {
                i.keep_down();
            }
            let rt = Rules::modified();
            if rt != self.rules_time {
                self.rules_time = rt;
                self.rules = Rules::load();
            }
            let rule = self.rule_now(full);
            let t = ShellConfig::modified();
            if t != self.cfg_time || rule != self.rule_on {
                if rule != self.rule_on {
                    log(&match rule.and_then(|i| self.rules.rules.get(i)) {
                        Some(r) => format!("Rule on: {}", r.describe()),
                        None => "Rules off: back to your template".into(),
                    });
                }
                self.cfg_time = t;
                self.rule_on = rule;
                self.reload();
            }
        }
    }

    fn on_media(&mut self) {
        let m = self.media.get();
        if m.art_id != self.d.media.art_id || self.d.art.is_none() {
            self.d.art = self.media.art.lock().ok().and_then(|a| a.clone());
        }
        self.d.media = m;
        piece!(self, island, |p, cx| p.on_media(&mut cx));
        piece!(self, corner, |p, cx| p.refresh(&mut cx, false));
    }

    fn on_clipboard(&mut self) {
        let Some(text) = clip::read(self.main) else { return };
        if text.trim().is_empty() {
            return;
        }
        self.d.clips.retain(|c| c != &text);
        self.d.clips.insert(0, text);
        self.d.clips.truncate(10);
        piece!(self, island, |p, cx| p.refresh(&mut cx, Tab::Clipboard));
    }

    fn mouse(&mut self, hwnd: HWND, ev: Ev) -> bool {
        if self.island.as_ref().map(|p| p.hit.hwnd == hwnd).unwrap_or(false) {
            piece!(self, island, |p, cx| p.mouse(&mut cx, ev));
            return true;
        }
        if self.dock.as_ref().map(|p| p.hit.hwnd == hwnd).unwrap_or(false) {
            piece!(self, dock, |p, cx| p.mouse(&mut cx, ev));
            return true;
        }
        if self.corner.as_ref().map(|p| p.owns(hwnd)).unwrap_or(false) {
            piece!(self, corner, |p, cx| p.mouse(&mut cx, hwnd, ev));
            return true;
        }
        if self.widgets.as_ref().map(|p| p.owns(hwnd)).unwrap_or(false) {
            piece!(self, widgets, |p, cx| p.mouse(&mut cx, hwnd, ev));
            return true;
        }
        false
    }
}

fn battery_saver_on() -> bool {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).is_ok() && s.SystemStatusFlag == 1 }
}

extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Our handlers can trigger messages synchronously (moving a window, say).
    // Those nested calls find the app busy and get default handling.
    let handled = APP.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else { return None };
        let app = slot.as_mut()?;
        let scale = app.scr.scale;
        match msg {
            WM_TIMER if hwnd == app.main => {
                app.timer(wp.0);
                Some(LRESULT(0))
            }
            WM_MEDIA => {
                app.on_media();
                Some(LRESULT(0))
            }
            WM_CLIPBOARDUPDATE_ => {
                app.on_clipboard();
                Some(LRESULT(0))
            }
            WM_HOTKEY_ if wp.0 as i32 == HOTKEY_QUIT => {
                log("Closed with Ctrl+Alt+Shift+X");
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            WM_DISPLAYCHANGE | WM_SETTINGCHANGE if hwnd == app.main => {
                let s = Screen::primary();
                if (s.w, s.h, s.scale) != (app.scr.w, app.scr.h, app.scr.scale) {
                    app.reload();
                }
                None
            }
            m if m == app.taskbar_created && m != 0 => {
                // Explorer restarted: hide its new taskbar once it is ready.
                unsafe {
                    SetTimer(Some(app.main), T_REHIDE, 1500, None);
                }
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let (x, y) = wins::mouse_pos(lp, scale);
                app.mouse(hwnd, Ev::Move(x, y)).then_some(LRESULT(0))
            }
            WM_MOUSELEAVE_ => app.mouse(hwnd, Ev::Leave).then_some(LRESULT(0)),
            WM_LBUTTONDOWN => {
                let (x, y) = wins::mouse_pos(lp, scale);
                app.mouse(hwnd, Ev::Down(x, y)).then_some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                let (x, y) = wins::mouse_pos(lp, scale);
                app.mouse(hwnd, Ev::Up(x, y)).then_some(LRESULT(0))
            }
            // Never take focus from the app you are using.
            WM_MOUSEACTIVATE => Some(LRESULT(MA_NOACTIVATE as isize)),
            // Signing out or shutting down is a normal exit too.
            WM_ENDSESSION if hwnd == app.main && wp.0 != 0 => {
                taskbar::restore();
                taskbar::end_run();
                Some(LRESULT(0))
            }
            WM_CLOSE if hwnd == app.main => {
                unsafe { PostQuitMessage(0) };
                Some(LRESULT(0))
            }
            _ => None,
        }
    });
    if let Some(r) = handled {
        return r;
    }
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}
