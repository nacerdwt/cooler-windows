//! Cooler Windows settings app.
//!
//! You pick a template, edit it in the editor and press Apply. Apply writes
//! `shell.toml`; the desktop (cooler-shell) notices the change and redraws.
//! Windows tweaks (Start, windows, Explorer) live in `config.toml` and go
//! to the engine. Closing this window changes nothing: the desktop and the
//! engine keep running on their own.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

slint::include_modules!();

mod model;
mod system;
mod walls;

use cw_core::shell::{self, Rule, Rules, ShellConfig};
use cw_core::{config_dir, normal_windows, BorderColor, Config, Corners, DesktopIcons, EngineStatus, MSG_APPLY, MSG_PAUSE, MSG_RESUME};
use model::{color, wall_kind};
use slint::{ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

struct State {
    /// Windows tweaks and engine options (config.toml).
    cfg: Config,
    /// What the desktop shows right now (shell.toml).
    applied: ShellConfig,
    /// The template open in the editor, before your edits.
    base: ShellConfig,
    /// Your edits, as the editor holds them.
    draft: Draft,
    /// Apply was pressed and nothing changed since.
    just_applied: bool,
    paused: bool,
    battery: bool,
    rules: Rules,
    /// Template ids in the order the rule dialog lists them.
    tpl_ids: Vec<String>,
    walls: Vec<walls::Entry>,
    thumbs: HashMap<PathBuf, Image>,
    icons: HashMap<String, Image>,
    /// Wallpaper brightness behind the clock, by file.
    bright: HashMap<PathBuf, i32>,
    backdrop_key: String,
    /// The widget builder's pieces, updated in place.
    wb_parts: Rc<VecModel<Piece>>,
    /// One line shown under the preview and on the System page.
    note: String,
}

type Shared = Rc<RefCell<State>>;

/// Gives Windows back completely: the taskbar, the wallpaper, every tweak
/// and the start-up entries. Your templates and settings files stay.
fn put_windows_back() {
    system::stop_shell_and_wait();
    system::restore_and_quit_engine();
    walls::restore_original_and_wait();
    system::set_shell_autostart(false);
    system::remove_engine_autostart();
}

/// Written by "Restore normal Windows": the desktop stays off until you apply again.
fn desktop_off_file() -> PathBuf {
    config_dir().join("desktop-off.txt")
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn main() -> Result<(), slint::PlatformError> {
    // The uninstaller runs this first, so nothing of ours stays behind.
    if std::env::args().any(|a| a == "--uninstall") {
        put_windows_back();
        return Ok(());
    }
    // Opening the app again brings the open window forward instead.
    if system::show_other_window() {
        return Ok(());
    }
    let ui = AppWindow::new()?;
    walls::ensure_builtin();

    let cfg = Config::load();
    let applied = ShellConfig::load();
    let paused = system::engine_running() && EngineStatus::read() == EngineStatus::Paused;
    let state = Rc::new(RefCell::new(State {
        draft: model::draft(&applied),
        base: applied.clone(),
        applied,
        cfg,
        just_applied: false,
        paused,
        battery: system::has_battery(),
        rules: Rules::load(),
        tpl_ids: Vec::new(),
        walls: Vec::new(),
        thumbs: HashMap::new(),
        icons: HashMap::new(),
        bright: HashMap::new(),
        backdrop_key: String::new(),
        wb_parts: Rc::new(VecModel::default()),
        note: String::new(),
    }));

    // Start what should be running (dev.bat may already have started the desktop).
    {
        let s = state.borrow();
        if s.cfg.setup_done && !s.paused {
            system::ensure_engine_running();
            if !desktop_off_file().exists() {
                system::start_shell();
                // After an update or a move, sign-in must start this copy.
                if !cfg!(debug_assertions) {
                    system::set_shell_autostart(s.cfg.engine.start_with_windows);
                }
            }
        }
    }

    {
        let mut s = state.borrow_mut();
        let g = ui.global::<S>();
        g.set_show_welcome(!s.cfg.setup_done);
        g.set_version(env!("CARGO_PKG_VERSION").into());
        g.set_pc_fonts(model(system::fonts().into_iter().map(SharedString::from).collect()));
        let base = s.base.clone();
        load_base(&ui, &mut s, base);
        let now = s.applied.clone();
        s.applied = s.measured(now);
        refresh_all(&ui, &mut s);
    }

    wire_templates(&ui, &state);
    wire_editor(&ui, &state);
    wire_rules(&ui, &state);
    wire_walls(&ui, &state);
    wire_widgets(&ui, &state);
    wire_system(&ui, &state);
    wire_welcome(&ui, &state);

    // Dark title bar once the window exists.
    {
        let w = ui.as_weak();
        let st = state.clone();
        Timer::single_shot(Duration::from_millis(50), move || {
            if let (Some(ui), Ok(s)) = (w.upgrade(), st.try_borrow()) {
                system::title_bar(&ui, bar_color(&s.applied));
            }
        });
    }

    // Every 2 seconds: is the desktop running, the clock. Cheap reads only.
    let ticker = Timer::default();
    ticker.start(TimerMode::Repeated, Duration::from_secs(2), {
        let (w, st) = (ui.as_weak(), state.clone());
        move || {
            if let (Some(ui), Ok(s)) = (w.upgrade(), st.try_borrow()) {
                refresh_status(&ui, &s);
            }
        }
    });

    ui.run()
}

// ======================================================================
// Showing state
// ======================================================================

impl State {
    fn thumb(&mut self, path: &Path, max: u32) -> Image {
        if let Some(i) = self.thumbs.get(path) {
            return i.clone();
        }
        let img = system::load_rgba(path, max).map(|p| system::to_image(&p)).unwrap_or_default();
        self.thumbs.insert(path.to_path_buf(), img.clone());
        img
    }

    /// The picture file behind a wallpaper setting, if it has one.
    fn wall_file(&self, w: &str) -> Option<PathBuf> {
        match wall_kind(w) {
            "dunes" => walls::builtin_file("dunes"),
            "aurora" => walls::builtin_file("aurora"),
            "bow" => walls::builtin_file("bow"),
            "image" => Some(PathBuf::from(w)),
            "current" => self.walls.iter().find(|e| e.path == "current").and_then(|e| e.file.clone()),
            _ => None,
        }
    }

    /// Your own picture for the mini desktops (built-in ones are inside the app).
    fn wall_image(&mut self, w: &str) -> Image {
        match wall_kind(w) {
            "image" | "current" => match self.wall_file(w) {
                Some(p) => self.thumb(&p, 640),
                None => Image::default(),
            },
            _ => Image::default(),
        }
    }

    fn accent_for(&self, w: &str) -> Option<String> {
        if wall_kind(w) == "black" {
            return Some("#ffffff".into());
        }
        let px = system::load_rgba(&self.wall_file(w)?, 64)?;
        Some(model::accent_from(px.as_raw()))
    }

    fn edited(&mut self) -> ShellConfig {
        let c = model::apply_draft(&self.draft, &self.base);
        self.measured(c)
    }

    /// Notes how bright the wallpaper is behind the clock, so the clock's
    /// own color suits it.
    fn measured(&mut self, mut c: ShellConfig) -> ShellConfig {
        c.wall_bright = match wall_kind(&c.wallpaper) {
            "black" => 0,
            "video" => -1,
            _ => match self.wall_file(&c.wallpaper) {
                Some(p) => match self.bright.get(&p) {
                    Some(b) => *b,
                    None => {
                        let b = system::load_rgba(&p, 64).map(|px| model::brightness(px.as_raw(), px.width() as usize)).unwrap_or(-1);
                        self.bright.insert(p, b);
                        b
                    }
                },
                None => -1,
            },
        };
        if c.wall_bright >= 0 {
            // The picture is darkened on the desktop too.
            c.wall_bright = c.wall_bright * (100 - c.wallpaper_dim.min(60) as i32) / 100;
        }
        c
    }

    fn card(&mut self, id: &str, c: &ShellConfig, user: bool) -> TplCard {
        let img = self.wall_image(&c.wallpaper);
        model::card(id, c, self.applied.source == id, user, &img, self.battery)
    }
}

fn refresh_all(ui: &AppWindow, s: &mut State) {
    refresh_walls(ui, s);
    refresh_templates(ui, s);
    refresh_rules(ui, s);
    refresh_lists(ui, s);
    refresh_theme(ui, s);
    refresh_editor(ui, s);
    refresh_system_page(ui, s);
    refresh_status(ui, s);
}

/// Opens a template in the editor.
fn load_base(ui: &AppWindow, s: &mut State, base: ShellConfig) {
    s.base = base;
    s.draft = model::draft(&s.base);
    let g = ui.global::<S>();
    g.set_d(s.draft.clone());
    if s.walls.is_empty() {
        s.walls = walls::list();
    }
    let sel = s.walls.iter().position(|e| e.path == s.draft.wall.as_str()).map(|i| i as i32).unwrap_or(0);
    g.set_wall_sel(sel);
    refresh_lists(ui, s);
    refresh_editor(ui, s);
}

fn refresh_editor(ui: &AppWindow, s: &mut State) {
    let edited = s.edited();
    let img = s.wall_image(&edited.wallpaper);
    let g = ui.global::<S>();
    g.set_skins(model(model::skin_edits(&edited)));
    g.set_deco(model::deco(&edited));
    g.set_preview(model::tpl(&edited, &img, s.battery));
    let dirty = edited != s.applied;
    g.set_dirty(dirty);
    g.set_applied(s.just_applied && !dirty);
    g.set_status(s.note.clone().into());
}

fn refresh_templates(ui: &AppWindow, s: &mut State) {
    let builtins: Vec<TplCard> = shell::BUILTIN
        .iter()
        .map(|(id, _, _)| {
            // The active built-in shows your edits; the others show how they come.
            let c = if s.applied.source == *id { s.applied.clone() } else { shell::builtin(id).unwrap_or_default() };
            s.card(id, &c, false)
        })
        .collect();
    let mut ids: Vec<String> = shell::BUILTIN.iter().map(|(id, _, _)| id.to_string()).collect();
    let mut names: Vec<SharedString> = shell::BUILTIN.iter().map(|(_, n, _)| SharedString::from(*n)).collect();
    let mut mine = Vec::new();
    for (file, c) in shell::user_templates() {
        let id = format!("user:{file}");
        let c = if s.applied.source == id { s.applied.clone() } else { c };
        names.push(c.name.clone().into());
        mine.push(s.card(&id, &c, true));
        ids.push(id);
    }
    s.tpl_ids = ids;
    let g = ui.global::<S>();
    g.set_welcome_looks(model(builtins.clone()));
    g.set_builtins(model(builtins));
    g.set_mine(model(mine));
    g.set_template_names(model(names));
    g.set_active_name(s.applied.name.clone().into());
}

fn refresh_rules(ui: &AppWindow, s: &mut State) {
    let rows: Vec<RuleRow> = s
        .rules
        .rules
        .iter()
        .map(|r| {
            let mut use_ = format!("Use {}", shell::template_name(&r.use_template));
            if r.hide_widgets {
                use_.push_str(", widgets hidden");
            }
            RuleRow { when: r.describe().into(), r#use: use_.into(), kind: r.kind.clone().into(), on: r.on }
        })
        .collect();
    ui.global::<S>().set_rules(model(rows));
}

fn refresh_walls(ui: &AppWindow, s: &mut State) {
    s.walls = walls::list();
    let used = model::wall_to_ui(&s.applied.wallpaper);
    let entries: Vec<(String, String, String, Option<PathBuf>, bool)> =
        s.walls.iter().map(|e| (e.name.clone(), e.meta.clone(), e.path.clone(), e.file.clone(), e.video)).collect();
    let (mut images, mut videos) = (0, 0);
    let rows: Vec<Wall> = entries
        .into_iter()
        .map(|(name, meta, path, file, video)| Wall {
            slot: {
                let n = if video { &mut videos } else { &mut images };
                *n += 1;
                *n - 1
            },
            img: file.map(|f| s.thumb(&f, 640)).unwrap_or_default(),
            used: path == used,
            name: name.into(),
            meta: meta.into(),
            path: path.into(),
            video,
        })
        .collect();
    ui.global::<S>().set_walls(model(rows));
}

/// The dock apps and your own widgets, from the template being edited.
fn refresh_lists(ui: &AppWindow, s: &mut State) {
    let paths = if s.base.dock_apps.is_empty() { system::taskbar_pins() } else { s.base.dock_apps.clone() };
    let apps: Vec<DockApp> = paths
        .iter()
        .map(|p| {
            let icon = s
                .icons
                .entry(p.clone())
                .or_insert_with(|| system::app_icon(p).map(|i| system::to_image(&i)).unwrap_or_default())
                .clone();
            let name = Path::new(p).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| p.clone());
            DockApp { color: pastel(&name), name: name.into(), icon }
        })
        .collect();
    let mine: Vec<MyWidget> = s
        .base
        .custom
        .iter()
        .map(|w| MyWidget { id: w.id.clone().into(), name: w.name.clone().into(), on: s.base.widgets.contains(&w.id), pieces: model::piece_names(w) })
        .collect();
    let g = ui.global::<S>();
    g.set_dock_apps(model(apps));
    g.set_my_widgets(model(mine));
}

/// A steady color per app name, for apps without an icon.
fn pastel(name: &str) -> slint::Color {
    const P: [&str; 8] = ["#4fa8ff", "#2bd4a4", "#ff6fa0", "#1ed760", "#b98cff", "#ffb35c", "#5b6cff", "#ff5d6c"];
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    color(P[(h % 8) as usize])
}

/// The app's title bar, matched to its background.
fn bar_color(cfg: &ShellConfig) -> u32 {
    model::window_color(cfg).iter().fold(0, |a, v| a << 8 | (v.clamp(0.0, 1.0) * 255.0).round() as u32)
}

/// The app follows the template on your desktop: its look, color and wallpaper.
fn refresh_theme(ui: &AppWindow, s: &mut State) {
    let t = ui.global::<T>();
    model::paint(&t, &s.applied);
    let key = s.applied.wallpaper.clone();
    system::title_bar(ui, bar_color(&s.applied));
    if key == s.backdrop_key {
        return;
    }
    s.backdrop_key = key.clone();
    match s.wall_file(&key).and_then(|p| system::load_rgba(&p, 160)) {
        Some(px) if wall_kind(&key) != "black" => {
            let blurred = image::imageops::blur(&px, 9.0);
            t.set_backdrop(system::to_image(&blurred));
            t.set_has_backdrop(true);
        }
        _ => t.set_has_backdrop(false),
    }
    system::title_bar(ui, bar_color(&s.applied));
}

fn refresh_status(ui: &AppWindow, s: &State) {
    let g = ui.global::<S>();
    g.set_running(system::shell_running());
    g.set_paused(s.paused);
    let (time, date) = system::local_time();
    g.set_time(time.into());
    g.set_date(date.into());
    let (weekday, month, day, lead, days, prev) = system::today();
    let t = ui.global::<Today>();
    t.set_weekday(weekday.into());
    t.set_month(month.into());
    t.set_day(day);
    t.set_lead(lead);
    t.set_days(days);
    t.set_prev(prev);
}

// ---------------- System page ----------------

fn sys_from(cfg: &Config, applied: &ShellConfig) -> SysSet {
    let st = cfg.applied.clone().unwrap_or_else(normal_windows);
    SysSet {
        no_ads: st.st_no_ads,
        launcher: st.st_launcher,
        morph_start: st.st_morph,
        smooth: st.w_anim,
        minimal_bars: st.w_minimal,
        border: st.w_border != BorderColor::Off,
        corners: match st.w_corners {
            Corners::Square => 0,
            Corners::Small => 1,
            Corners::Round => 2,
        },
        glass_explorer: st.ex_blur,
        compact: st.ex_compact,
        full_menu: st.ex_classic,
        anim_menus: st.ex_anim_menu,
        taskbar: if applied.hide_taskbar { 0 } else { 2 },
        center_icons: st.tb_center,
        icons: match st.dk_icons {
            DesktopIcons::Show => 0,
            DesktopIcons::Hide => 1,
            DesktopIcons::Hover => 2,
        },
        startup: cfg.engine.start_with_windows,
        fs_pause: cfg.engine.pause_fullscreen,
        guard: cfg.engine.crash_guard,
    }
}

fn sys_into(x: &SysSet, cfg: &mut Config) {
    let mut st = cfg.applied.clone().unwrap_or_else(normal_windows);
    st.st_no_ads = x.no_ads;
    st.st_launcher = x.launcher;
    st.st_morph = x.morph_start;
    st.w_anim = x.smooth;
    st.w_minimal = x.minimal_bars;
    st.w_border = match (x.border, st.w_border) {
        (false, _) => BorderColor::Off,
        (true, BorderColor::Off) => BorderColor::Accent,
        (true, keep) => keep,
    };
    st.w_corners = match x.corners {
        0 => Corners::Square,
        1 => Corners::Small,
        _ => Corners::Round,
    };
    st.ex_blur = x.glass_explorer;
    st.ex_compact = x.compact;
    st.ex_classic = x.full_menu;
    st.ex_anim_menu = x.anim_menus;
    st.tb_center = x.center_icons;
    st.dk_icons = [DesktopIcons::Show, DesktopIcons::Hide, DesktopIcons::Hover][x.icons.clamp(0, 2) as usize];
    cfg.applied = Some(st);
    cfg.engine.start_with_windows = x.startup;
    cfg.engine.pause_fullscreen = x.fs_pause;
    cfg.engine.crash_guard = x.guard;
}

fn refresh_system_page(ui: &AppWindow, s: &State) {
    let g = ui.global::<S>();
    g.set_sys(sys_from(&s.cfg, &s.applied));
    g.set_widgets_locked(s.applied.widgets_locked);
    g.set_widgets_hidden(s.applied.widgets_hidden);
}

// ======================================================================
// Doing things
// ======================================================================

/// Puts a template on your desktop.
fn apply_cfg(ui: &AppWindow, s: &mut State, mut cfg: ShellConfig) {
    // Your old-taskbar choice and widget lock/hide aren't part of templates.
    cfg.keep_mine(&s.applied);
    if cfg.accent_auto {
        if let Some(a) = s.accent_for(&cfg.wallpaper) {
            cfg.accent = a;
        }
    }
    let cfg = s.measured(cfg);
    s.note = walls::apply(&cfg).unwrap_or_default();
    if let Err(e) = cfg.save_keeping_layout() {
        s.note = format!("Could not save your template: {e}");
        refresh_editor(ui, s);
        return;
    }
    let _ = std::fs::remove_file(desktop_off_file());
    s.applied = cfg.clone();
    s.just_applied = true;
    if !s.paused {
        system::start_shell();
    }
    system::set_shell_autostart(s.cfg.engine.start_with_windows);
    load_base(ui, s, cfg);
    refresh_templates(ui, s);
    refresh_walls(ui, s);
    refresh_theme(ui, s);
    refresh_editor(ui, s);
    refresh_status(ui, s);
}

/// A template by id, with your edits if it is the one on your desktop.
fn template(s: &State, id: &str) -> Option<ShellConfig> {
    if s.applied.source == id {
        Some(s.applied.clone())
    } else {
        shell::resolve(id)
    }
}

/// Saves Windows tweaks and tells the engine.
fn save_engine_cfg(s: &mut State) {
    if let Err(e) = s.cfg.save() {
        s.note = format!("Could not save: {e}");
    }
    system::notify_engine(MSG_APPLY);
}

/// Runs `f` with the window and the state, if both are still there.
fn with(w: &slint::Weak<AppWindow>, st: &Shared, f: impl FnOnce(&AppWindow, &mut State)) {
    let Some(ui) = w.upgrade() else { return };
    let Ok(mut s) = st.try_borrow_mut() else { return };
    f(&ui, &mut s);
}

const TEMPLATE_FILTER: [(&str, &str); 1] = [("Cooler Windows template (*.toml)", "*.toml")];
const PICTURE_FILTER: [(&str, &str); 1] = [("Pictures (*.jpg, *.png, *.bmp, *.webp)", "*.jpg;*.jpeg;*.png;*.bmp;*.webp")];
const VIDEO_FILTER: [(&str, &str); 1] = [("Videos (*.mp4, *.mov, *.wmv, *.webm)", "*.mp4;*.mov;*.m4v;*.wmv;*.avi;*.webm;*.mkv")];
const APP_FILTER: [(&str, &str); 1] = [("Apps and shortcuts (*.exe, *.lnk)", "*.exe;*.lnk")];

// ---------------- Templates page ----------------

fn wire_templates(ui: &AppWindow, st: &Shared) {
    let g = ui.global::<S>();

    g.on_use_template({
        let (w, st) = (ui.as_weak(), st.clone());
        move |id| {
            with(&w, &st, |ui, s| {
                let Some(cfg) = template(s, &id) else { return };
                let name = cfg.name.clone();
                apply_cfg(ui, s, cfg);
                if s.note.is_empty() {
                    s.note = format!("{name} is on your desktop.");
                    refresh_editor(ui, s);
                }
            })
        }
    });

    g.on_edit_template({
        let (w, st) = (ui.as_weak(), st.clone());
        move |id| {
            with(&w, &st, |ui, s| {
                let base = if id.is_empty() { s.applied.clone() } else { template(s, &id).unwrap_or_else(|| s.applied.clone()) };
                s.note.clear();
                load_base(ui, s, base);
                let g = ui.global::<S>();
                g.set_section(8);
                g.set_page(1);
            })
        }
    });

    g.on_template_action({
        let (w, st) = (ui.as_weak(), st.clone());
        move |id, action| {
            let Some(ui) = w.upgrade() else { return };
            match action.as_str() {
                "export" => {
                    let Some(cfg) = st.try_borrow().ok().and_then(|s| template(&s, &id)) else { return };
                    // The file dialog runs its own loop: hold no state while it is open.
                    let Some(path) = system::pick_save(system::hwnd(&ui), "Export template", &TEMPLATE_FILTER, &format!("{}.toml", cfg.name)) else { return };
                    with(&w, &st, |ui, s| {
                        s.note = match shell::export(&cfg, &path) {
                            Ok(()) => format!("Exported {} to {}", cfg.name, path.display()),
                            Err(e) => format!("Could not export: {e}"),
                        };
                        refresh_editor(ui, s);
                    });
                }
                "duplicate" => with(&w, &st, |ui, s| {
                    let Some(mut c) = template(s, &id) else { return };
                    c.name = format!("{} copy", c.name);
                    c.source.clear();
                    s.note = match shell::save_user(&c) {
                        Ok(_) => format!("Made {}", c.name),
                        Err(e) => format!("Could not save it: {e}"),
                    };
                    refresh_templates(ui, s);
                    refresh_editor(ui, s);
                }),
                "reset" => with(&w, &st, |ui, s| {
                    let Some(orig) = shell::builtin(&id) else { return };
                    let name = orig.name.clone();
                    if s.applied.source == id.as_str() {
                        // Keep your Windows taskbar choice; it lives on the System page.
                        let orig = ShellConfig { hide_taskbar: s.applied.hide_taskbar, ..orig };
                        apply_cfg(ui, s, orig);
                    } else if s.base.source == id.as_str() {
                        load_base(ui, s, orig);
                    }
                    s.note = format!("{name} is back to how it came.");
                    refresh_templates(ui, s);
                    refresh_editor(ui, s);
                }),
                "delete" => with(&w, &st, |ui, s| {
                    let Some(file) = id.strip_prefix("user:") else { return };
                    let name = shell::template_name(&id);
                    shell::delete_user(file);
                    // The desktop keeps showing it; it just isn't saved as a template any more.
                    if s.applied.source == id.as_str() {
                        s.applied.source.clear();
                        let _ = s.applied.save_keeping_layout();
                    }
                    if s.base.source == id.as_str() {
                        s.base.source.clear();
                    }
                    s.note = format!("Deleted {name}");
                    refresh_templates(ui, s);
                    refresh_editor(ui, s);
                }),
                _ => {}
            }
        }
    });

    g.on_import_template({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            let Some(ui) = w.upgrade() else { return };
            let Some(path) = system::pick_file(system::hwnd(&ui), "Import a template", &TEMPLATE_FILTER) else { return };
            with(&w, &st, |ui, s| {
                s.note = match shell::import(&path) {
                    Ok(id) => format!("Added {} to your templates", shell::template_name(&id)),
                    Err(e) => e,
                };
                refresh_templates(ui, s);
                refresh_editor(ui, s);
            });
        }
    });
}

// ---------------- Editor ----------------

fn wire_editor(ui: &AppWindow, st: &Shared) {
    let g = ui.global::<S>();

    g.on_changed({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                s.draft = ui.global::<S>().get_d();
                s.note.clear();
                refresh_editor(ui, s);
            })
        }
    });

    // Design changes go into the template you are editing, one at a time.
    g.on_design_num({
        let (w, st) = (ui.as_weak(), st.clone());
        move |scope, what, v| {
            with(&w, &st, |ui, s| {
                model::design_num(&mut s.base, scope, &what, v);
                s.note.clear();
                refresh_editor(ui, s);
            })
        }
    });

    g.on_design_color({
        let (w, st) = (ui.as_weak(), st.clone());
        move |scope, what, c| {
            with(&w, &st, |ui, s| {
                model::design_color(&mut s.base, scope, &what, c);
                s.note.clear();
                refresh_editor(ui, s);
            })
        }
    });

    g.on_wear({
        let (w, st) = (ui.as_weak(), st.clone());
        move |scope, id| {
            with(&w, &st, |ui, s| {
                // The main color you picked stays, also if it isn't applied yet.
                model::wear(&mut s.base, scope, &id);
                s.note.clear();
                refresh_editor(ui, s);
            })
        }
    });

    g.on_hex_of(|c| model::hex(c).into());
    g.on_from_hex(|text, now| model::parse_hex(&text).unwrap_or(now));

    g.on_apply({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let cfg = s.edited();
                apply_cfg(ui, s, cfg);
            })
        }
    });

    g.on_reset({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let orig = shell::resolve(&s.base.source).unwrap_or_else(|| s.base.clone());
                s.note = format!("Back to {} as it was saved. Press Apply to use it.", orig.name);
                load_base(ui, s, orig);
            })
        }
    });

    g.on_save_template({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let mut cfg = s.edited();
                let old_source = s.base.source.clone();
                // Never overwrite a built-in: your version gets its own name.
                if !old_source.starts_with("user:") && shell::BUILTIN.iter().any(|(_, n, _)| *n == cfg.name) {
                    cfg.name = format!("My {}", cfg.name);
                }
                match shell::save_user(&cfg) {
                    Ok(id) => {
                        cfg.source = id;
                        s.note = format!("Saved as {}", cfg.name);
                        // If this is the template on your desktop, it now points at your copy.
                        if s.applied.source == old_source {
                            s.applied.source = cfg.source.clone();
                            s.applied.name = cfg.name.clone();
                            let _ = s.applied.save_keeping_layout();
                        }
                        load_base(ui, s, cfg);
                    }
                    Err(e) => s.note = format!("Could not save it: {e}"),
                }
                refresh_templates(ui, s);
                refresh_editor(ui, s);
            })
        }
    });

    g.on_pin_app({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            let Some(ui) = w.upgrade() else { return };
            let Some(path) = system::pick_file(system::hwnd(&ui), "Pin an app to the dock", &APP_FILTER) else { return };
            with(&w, &st, |ui, s| {
                if s.base.dock_apps.is_empty() {
                    s.base.dock_apps = system::taskbar_pins();
                }
                s.base.dock_apps.push(path.to_string_lossy().into_owned());
                refresh_lists(ui, s);
                refresh_editor(ui, s);
            });
        }
    });

    g.on_unpin_app({
        let (w, st) = (ui.as_weak(), st.clone());
        move |i| {
            with(&w, &st, |ui, s| {
                if s.base.dock_apps.is_empty() {
                    s.base.dock_apps = system::taskbar_pins();
                }
                if (i as usize) < s.base.dock_apps.len() {
                    s.base.dock_apps.remove(i as usize);
                }
                // An empty list means "use my taskbar pins"; keep at least one app.
                if s.base.dock_apps.is_empty() {
                    s.base.dock_apps.push("explorer.exe".into());
                }
                refresh_lists(ui, s);
                refresh_editor(ui, s);
            })
        }
    });

    g.on_taskbar_pins({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                s.base.dock_apps.clear();
                refresh_lists(ui, s);
                refresh_editor(ui, s);
            })
        }
    });

    g.on_open_desktop_log(|| system::open(&system::desktop_log()));
}

// ---------------- Rules ----------------

/// "9" -> "09:00", "930" -> "09:30", "9.30" -> "09:30".
fn tidy_time(t: &str) -> Option<String> {
    if !t.is_ascii() {
        return None;
    }
    let t = t.trim().replace(['.', 'h', 'H'], ":");
    let (h, m) = match t.split_once(':') {
        Some((h, m)) => (h.to_string(), if m.is_empty() { "0".to_string() } else { m.to_string() }),
        None if t.len() <= 2 => (t.clone(), "0".into()),
        None if t.len() <= 4 => (t[..t.len() - 2].to_string(), t[t.len() - 2..].to_string()),
        None => return None,
    };
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then(|| format!("{h:02}:{m:02}"))
}

fn wire_rules(ui: &AppWindow, st: &Shared) {
    let g = ui.global::<S>();

    g.on_rule_new({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let g = ui.global::<S>();
                g.set_r_kind(0);
                g.set_r_from("21:00".into());
                g.set_r_to("07:00".into());
                g.set_r_days(model(vec![true; 7]));
                g.set_r_app(SharedString::new());
                g.set_r_apps(model(system::open_apps().into_iter().take(12).map(SharedString::from).collect()));
                // Suggest a template other than the one you use now.
                let other = s.tpl_ids.iter().position(|id| *id != s.applied.source).unwrap_or(0);
                g.set_r_use(other as i32);
                g.set_r_hide(false);
                g.set_rule_open(true);
            })
        }
    });

    g.on_rule_save({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let g = ui.global::<S>();
                let kind = ["time", "app", "game", "battery"][g.get_r_kind().clamp(0, 3) as usize];
                let (from, to) = (tidy_time(&g.get_r_from()), tidy_time(&g.get_r_to()));
                if kind == "time" && (from.is_none() || to.is_none()) {
                    // Show the problem in the fields themselves.
                    if from.is_none() {
                        g.set_r_from("21:00".into());
                    }
                    if to.is_none() {
                        g.set_r_to("07:00".into());
                    }
                    return;
                }
                let app = g.get_r_app().trim().to_string();
                if kind == "app" && app.is_empty() {
                    return;
                }
                let days: Vec<u8> = g.get_r_days().iter().enumerate().filter(|(_, on)| *on).map(|(i, _)| i as u8).collect();
                let use_template = s.tpl_ids.get(g.get_r_use().max(0) as usize).cloned().unwrap_or_else(|| "black".into());
                s.rules.rules.push(Rule {
                    kind: kind.into(),
                    from: from.unwrap_or_else(|| "21:00".into()),
                    to: to.unwrap_or_else(|| "07:00".into()),
                    days,
                    app: if kind == "app" && !app.contains('.') { format!("{app}.exe") } else { app },
                    use_template,
                    hide_widgets: g.get_r_hide(),
                    on: true,
                });
                let _ = s.rules.save();
                g.set_rule_open(false);
                refresh_rules(ui, s);
            })
        }
    });

    g.on_rule_toggle({
        let (w, st) = (ui.as_weak(), st.clone());
        move |i| {
            with(&w, &st, |ui, s| {
                if let Some(r) = s.rules.rules.get_mut(i as usize) {
                    r.on = !r.on;
                    let _ = s.rules.save();
                }
                refresh_rules(ui, s);
            })
        }
    });

    g.on_rule_delete({
        let (w, st) = (ui.as_weak(), st.clone());
        move |i| {
            with(&w, &st, |ui, s| {
                if (i as usize) < s.rules.rules.len() {
                    s.rules.rules.remove(i as usize);
                    let _ = s.rules.save();
                }
                refresh_rules(ui, s);
            })
        }
    });
}

// ---------------- Wallpapers ----------------

fn add_wall(w: &slint::Weak<AppWindow>, st: &Shared, video: bool) {
    let Some(ui) = w.upgrade() else { return };
    let (title, filter) = if video { ("Add a video wallpaper", &VIDEO_FILTER) } else { ("Add a picture", &PICTURE_FILTER) };
    let Some(src) = system::pick_file(system::hwnd(&ui), title, filter) else { return };
    with(w, st, |ui, s| match walls::add(&src) {
        Ok(copy) => {
            refresh_walls(ui, s);
            let path = copy.to_string_lossy().into_owned();
            let g = ui.global::<S>();
            if let Some(i) = s.walls.iter().position(|e| e.path == path) {
                g.set_wall_sel(i as i32);
            }
            // Show it in the preview right away; Apply puts it on Windows.
            s.draft.wall = path.into();
            g.set_d(s.draft.clone());
            s.note = if video { "Added. Video wallpapers play in a later update; for now the preview shows a still.".into() } else { String::new() };
            refresh_editor(ui, s);
        }
        Err(e) => {
            s.note = format!("Could not add it: {e}");
            refresh_editor(ui, s);
        }
    });
}

fn wire_walls(ui: &AppWindow, st: &Shared) {
    let g = ui.global::<S>();
    g.on_add_image({
        let (w, st) = (ui.as_weak(), st.clone());
        move || add_wall(&w, &st, false)
    });
    g.on_add_video({
        let (w, st) = (ui.as_weak(), st.clone());
        move || add_wall(&w, &st, true)
    });
    g.on_pick_wall({
        let (w, st) = (ui.as_weak(), st.clone());
        move |i| {
            with(&w, &st, |ui, s| {
                if let Some(e) = s.walls.get(i as usize) {
                    s.draft.wall = e.path.clone().into();
                    ui.global::<S>().set_d(s.draft.clone());
                    refresh_editor(ui, s);
                }
            })
        }
    });
    g.on_use_wall({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let i = ui.global::<S>().get_wall_sel().max(0) as usize;
                let Some(path) = s.walls.get(i).map(|e| e.path.clone()) else { return };
                // The wallpaper page changes the template on your desktop.
                s.base = s.applied.clone();
                s.draft = Draft { wall: path.into(), ..ui.global::<S>().get_d() };
                let cfg = model::apply_draft(&s.draft, &s.base);
                apply_cfg(ui, s, cfg);
            })
        }
    });
    g.on_remove_wall({
        let (w, st) = (ui.as_weak(), st.clone());
        move |i| {
            with(&w, &st, |ui, s| {
                let Some(path) = s.walls.get(i as usize).map(|e| e.path.clone()) else { return };
                walls::remove(&path);
                s.thumbs.remove(Path::new(&path));
                if s.draft.wall.as_str() == path {
                    s.draft.wall = "current".into();
                    ui.global::<S>().set_d(s.draft.clone());
                }
                refresh_walls(ui, s);
                ui.global::<S>().set_wall_sel(0);
                refresh_editor(ui, s);
            })
        }
    });
}

// ---------------- Widget builder ----------------

fn wire_widgets(ui: &AppWindow, st: &Shared) {
    let g = ui.global::<S>();

    g.on_wb_add({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let g = ui.global::<S>();
                let pieces: Vec<bool> = g.get_wb_pieces().iter().collect();
                let cw = model::custom_widget(&g.get_wb_name(), g.get_wb_size(), &pieces, g.get_wb_show(), g.get_wb_bg(), g.get_wb_labels());
                if cw.pieces.is_empty() {
                    return;
                }
                // It goes straight onto your desktop, and into the template you are editing.
                for c in [&mut s.applied, &mut s.base] {
                    c.custom.push(cw.clone());
                    c.widgets.push(cw.id.clone());
                }
                s.applied.widgets_hidden = false;
                s.base.widgets_hidden = false;
                g.set_widgets_hidden(false);
                s.note.clear();
                if let Err(e) = s.applied.save_keeping_layout() {
                    s.note = format!("Could not save it: {e}");
                }
                g.set_wb_added(true);
                refresh_lists(ui, s);
                refresh_templates(ui, s);
                refresh_editor(ui, s);
            });
            // "Added" shows for a moment.
            let w = w.clone();
            Timer::single_shot(Duration::from_millis(2500), move || {
                if let Some(ui) = w.upgrade() {
                    ui.global::<S>().set_wb_added(false);
                }
            });
        }
    });

    g.on_wb_changed({
        let (w, st) = (ui.as_weak(), st.clone());
        move || with(&w, &st, |ui, s| refresh_builder(ui, s))
    });

    g.on_widget_toggle({
        let (w, st) = (ui.as_weak(), st.clone());
        move |id, on| {
            with(&w, &st, |ui, s| {
                model::set_widget(&mut s.draft, &mut s.base, &id, on);
                widgets_edited(ui, s);
            })
        }
    });

    g.on_widget_delete({
        let (w, st) = (ui.as_weak(), st.clone());
        move |id| {
            with(&w, &st, |ui, s| {
                model::set_widget(&mut s.draft, &mut s.base, &id, false);
                s.base.custom.retain(|c| c.id != id.as_str());
                widgets_edited(ui, s);
            })
        }
    });
}

/// A widget was shown, hidden or deleted. If you're editing the template
/// that is on your desktop, it changes there right away; otherwise it waits
/// for Apply like every other edit.
fn widgets_edited(ui: &AppWindow, s: &mut State) {
    s.note.clear();
    if s.base.source == s.applied.source {
        let edited = s.edited();
        s.applied.widgets = edited.widgets;
        s.applied.custom = edited.custom;
        if let Err(e) = s.applied.save_keeping_layout() {
            s.note = format!("Could not save it: {e}");
        }
        refresh_templates(ui, s);
    }
    ui.global::<S>().set_d(s.draft.clone());
    refresh_lists(ui, s);
    refresh_editor(ui, s);
}

/// The builder's live card, after any change on that page.
fn refresh_builder(ui: &AppWindow, s: &mut State) {
    let g = ui.global::<S>();
    let picked = g.get_wb_pieces();
    // A smaller card holds fewer pieces: let go of the last ones.
    let limit = [2, 4, 6][g.get_wb_size().clamp(0, 2) as usize];
    let on: Vec<usize> = (0..picked.row_count()).filter(|i| picked.row_data(*i) == Some(true)).collect();
    for i in on.into_iter().skip(limit) {
        picked.set_row_data(i, false);
    }
    let flags: Vec<bool> = picked.iter().collect();
    let cw = model::custom_widget(&g.get_wb_name(), g.get_wb_size(), &flags, g.get_wb_show(), g.get_wb_bg(), g.get_wb_labels());
    g.set_wb_auto(model::auto_name(&cw.pieces).into());
    let tint = g.get_preview().sw.tint;
    let gap = g.get_deco().gap;
    // The same nine rows each time, so the pieces glide instead of jumping.
    for (i, p) in model::builder_parts(&cw, tint, gap).into_iter().enumerate() {
        if i < s.wb_parts.row_count() {
            s.wb_parts.set_row_data(i, p);
        } else {
            s.wb_parts.push(p);
        }
    }
    g.set_wb_card(Card { parts: ModelRc::from(s.wb_parts.clone()), ..model::custom_card(&cw, tint, gap) });
}

// ---------------- System ----------------

fn wire_system(ui: &AppWindow, st: &Shared) {
    let g = ui.global::<S>();

    g.on_sys_changed({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let x = ui.global::<S>().get_sys();
                sys_into(&x, &mut s.cfg);
                save_engine_cfg(s);
                system::set_shell_autostart(s.cfg.engine.start_with_windows && !desktop_off_file().exists());
                // The old taskbar choice belongs to the desktop, not the engine.
                let hide = x.taskbar == 0;
                if s.applied.hide_taskbar != hide {
                    s.applied.hide_taskbar = hide;
                    s.base.hide_taskbar = hide;
                    if let Err(e) = s.applied.save_keeping_layout() {
                        s.note = format!("Could not save: {e}");
                    }
                }
                refresh_system_page(ui, s);
                refresh_editor(ui, s);
            })
        }
    });

    // Lock and hide act on the desktop at once; they belong to you, not
    // to a template, so they go straight into what's on screen.
    g.on_widgets_prefs_changed({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                let g = ui.global::<S>();
                s.applied.widgets_locked = g.get_widgets_locked();
                s.applied.widgets_hidden = g.get_widgets_hidden();
                s.base.widgets_locked = s.applied.widgets_locked;
                s.base.widgets_hidden = s.applied.widgets_hidden;
                if let Err(e) = s.applied.save_keeping_layout() {
                    s.note = format!("Could not save: {e}");
                }
                refresh_editor(ui, s);
            })
        }
    });

    g.on_pause_toggle({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                if s.paused {
                    system::notify_engine(MSG_RESUME);
                    if !desktop_off_file().exists() {
                        system::start_shell();
                    }
                    s.paused = false;
                    s.note.clear();
                } else {
                    system::notify_engine(MSG_PAUSE);
                    system::stop_shell();
                    s.paused = true;
                    s.note.clear();
                }
                refresh_status(ui, s);
                refresh_editor(ui, s);
            })
        }
    });

    g.on_restore_windows({
        let (w, st) = (ui.as_weak(), st.clone());
        move || {
            with(&w, &st, |ui, s| {
                system::stop_shell();
                system::set_shell_autostart(false);
                let _ = std::fs::write(desktop_off_file(), "Restore normal Windows was pressed. Apply a template to turn the desktop back on.");
                s.cfg.applied = None;
                s.cfg.engine.deep_taskbar = false;
                save_engine_cfg(s);
                walls::restore_original();
                s.just_applied = false;
                s.note = "Windows is back to normal. Your templates are kept; apply one to turn the desktop back on.".into();
                refresh_walls(ui, s);
                refresh_system_page(ui, s);
                refresh_status(ui, s);
                refresh_editor(ui, s);
            })
        }
    });
}

// ---------------- Welcome ----------------

fn wire_welcome(ui: &AppWindow, st: &Shared) {
    ui.global::<S>().on_welcome_finish({
        let (w, st) = (ui.as_weak(), st.clone());
        move |apply_now| {
            with(&w, &st, |ui, s| {
                let g = ui.global::<S>();
                let x = g.get_sys();
                s.cfg.setup_done = true;
                sys_into(&x, &mut s.cfg);
                save_engine_cfg(s);
                system::ensure_engine_running();
                let id = shell::BUILTIN.get(g.get_welcome_pick().max(0) as usize).map(|(i, _, _)| *i).unwrap_or("dark");
                let mut cfg = shell::builtin(id).unwrap_or_default();
                s.applied.hide_taskbar = x.taskbar == 0;
                cfg.hide_taskbar = s.applied.hide_taskbar;
                g.set_show_welcome(false);
                if apply_now {
                    apply_cfg(ui, s, cfg);
                } else {
                    load_base(ui, s, cfg);
                    g.set_section(8);
                    g.set_page(1);
                }
                refresh_system_page(ui, s);
            })
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_tidied() {
        assert_eq!(tidy_time("9").as_deref(), Some("09:00"));
        assert_eq!(tidy_time("930").as_deref(), Some("09:30"));
        assert_eq!(tidy_time("21:5").as_deref(), Some("21:05"));
        assert_eq!(tidy_time("7.15").as_deref(), Some("07:15"));
        assert_eq!(tidy_time("25:00"), None);
        assert_eq!(tidy_time("soon"), None);
    }

    #[test]
    fn system_page_round_trips() {
        let mut cfg = Config::default();
        let shell = ShellConfig::default();
        let mut x = sys_from(&cfg, &shell);
        // New installs start from normal Windows.
        assert_eq!(x.corners, 2);
        assert!(!x.no_ads);
        x.no_ads = true;
        x.corners = 0;
        x.border = true;
        sys_into(&x, &mut cfg);
        let back = sys_from(&cfg, &shell);
        assert!(back.no_ads && back.border);
        assert_eq!(back.corners, 0);
    }
}
