//! Desktop templates, shared by the settings app and the desktop.
//!
//! `shell.toml` holds the template you are using right now, with your edits.
//! Built-in templates live in code; your own are files in `templates\`.
//! `rules.toml` holds the rules that switch templates by themselves.

use crate::style::Skin;
use crate::config_dir;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// A widget you made in the widget builder.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CustomWidget {
    pub id: String,
    pub name: String,
    /// "s" (2 pieces), "m" (4) or "l" (6).
    pub size: String,
    /// cpu, ram, batt, time, date, net, disk, music, uptime.
    pub pieces: Vec<String>,
    /// "ring", "bar" or "num".
    pub show: String,
    /// "glass", "solid" or "none".
    pub bg: String,
    pub labels: bool,
}

impl Default for CustomWidget {
    fn default() -> Self {
        CustomWidget { id: String::new(), name: "My widget".into(), size: "m".into(), pieces: vec!["cpu".into(), "batt".into()], show: "ring".into(), bg: "glass".into(), labels: true }
    }
}

impl CustomWidget {
    pub fn max_pieces(&self) -> usize {
        match self.size.as_str() {
            "s" => 2,
            "l" => 6,
            _ => 4,
        }
    }
}

/// Where you dragged a desktop widget (design pixels from the top-left).
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WidgetPos {
    pub id: String,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ShellConfig {
    /// Look: "dark", "glass", "black" or "pink".
    pub template: String,
    /// Name shown in the app.
    pub name: String,
    /// Where it came from: a built-in id ("dark") or "user:<file>".
    pub source: String,
    /// Main color, like "#ff9f6e".
    pub accent: String,
    /// Take the main color from the wallpaper.
    pub accent_auto: bool,
    /// Per-part colors; empty = main color.
    pub island_color: String,
    pub dock_color: String,
    pub widgets_color: String,
    pub cc_color: String,
    /// Your changes to the look: for everything, then for single parts.
    pub skin: Skin,
    pub island_skin: Skin,
    pub dock_skin: Skin,
    pub widgets_skin: Skin,
    pub cc_skin: Skin,
    /// Pixels between cards, -1 = the design's 14.
    pub gap: i32,
    /// The big clock; empty = readable on the wallpaper.
    pub clock_color: String,
    /// How bright the wallpaper is behind the clock, 0..100 (-1 = not measured).
    pub wall_bright: i32,
    /// Decorations: "on", "off", or empty for what the template has.
    pub bow_island: String,
    pub bow_dock: String,
    pub bow_battery: String,
    pub face: String,
    pub icon_tiles: String,
    pub simple_cards: String,
    /// Empty = main color.
    pub bow_color: String,

    /// Font families for the clock and for other text.
    pub clock_font: String,
    pub text_font: String,

    /// Wallpaper file (image or video); empty = keep yours.
    pub wallpaper: String,
    /// 0..60 percent darker.
    pub wallpaper_dim: u8,
    /// "fill", "fit" or "center".
    pub wallpaper_fit: String,
    pub video_pause_fullscreen: bool,
    pub video_on_battery: bool,

    /// Hides the Windows taskbar while the desktop runs.
    pub hide_taskbar: bool,

    pub island: bool,
    /// Keep the island above your windows (otherwise it stays on the desktop).
    pub island_on_top: bool,
    /// Slides away while an app window is in front; touch the top middle
    /// of the screen to bring it back (above your windows).
    pub island_autohide: bool,
    pub eyes: bool,
    /// "round", "pill" or "happy".
    pub eye_style: String,
    /// "s", "m" or "l".
    pub island_size: String,
    pub follow_cursor: bool,
    /// Minutes without mouse movement before the eyes fall asleep (0 = never).
    pub sleep_after_min: u32,
    /// "music", "time" or "nothing".
    pub hover_shows: String,
    pub click_opens: bool,
    /// Panel tabs, in order: notifications, clipboard, sound, widgets, tray.
    pub tabs: Vec<String>,
    pub mood_startled: bool,
    pub mood_happy: bool,
    pub mood_sleepy: bool,
    pub mood_blink: bool,

    pub corner: bool,
    /// "tr", "tl", "br" or "bl".
    pub corner_pos: String,
    /// "square", "dot" or "hidden".
    pub square_look: String,
    /// Control Center header: time, date, wifi, battery, settings.
    pub header: Vec<String>,
    /// Control Center tiles: wifi, bluetooth, focus, cast, screenshot,
    /// night, airplane, saver, hotspot.
    pub tiles: Vec<String>,

    pub dock: bool,
    pub dock_size: f32,
    /// Peak magnification, 1.0 = off.
    pub magnify: f32,
    /// Not used yet (keeping space free for the dock comes later).
    pub dock_reserve: bool,
    /// Always above windows.
    pub dock_on_top: bool,
    /// The Control Center shows apps from the taskbar corner (hidden icons).
    pub cc_tray: bool,
    /// Slides away while an app window is in front; touch the bottom middle
    /// of the screen to bring it back (above your windows).
    pub dock_autohide: bool,
    /// Shortcuts (.lnk), programs (.exe) or `ms-settings:`-style links.
    /// Empty = take the apps you pinned to the Windows taskbar.
    pub dock_apps: Vec<String>,
    pub running_dot: bool,
    /// "hop", "squash", "zoom" or "none".
    pub launch_anim: String,

    /// clock, sys, batt, cal, net, storage, music, or a custom widget id.
    pub widgets: Vec<String>,
    pub custom: Vec<CustomWidget>,
    /// Widgets you moved by dragging them; the others sit in the default spots.
    pub widget_pos: Vec<WidgetPos>,
    /// Widgets stay put: they can't be dragged and clicks go through them
    /// to your desktop icons. (Yours, not the template's.)
    pub widgets_locked: bool,
    /// All desktop widgets hidden. (Yours, not the template's.)
    pub widgets_hidden: bool,

    pub glow_island: bool,
    pub glow_edges: bool,
    pub glow_dock: bool,
    pub glow_widgets: bool,
    pub glow_cc: bool,
    pub glow_windows: bool,
    /// "react" (only when something happens) or "always".
    pub glow_when: String,
    /// "rainbow", "main" or "white".
    pub glow_color: String,
    /// 10..100.
    pub glow_power: u8,
}

impl Default for ShellConfig {
    fn default() -> Self {
        ShellConfig {
            template: "dark".into(),
            name: "Dark glass".into(),
            source: "dark".into(),
            accent: "#ff9f6e".into(),
            accent_auto: false,
            island_color: String::new(),
            dock_color: String::new(),
            widgets_color: String::new(),
            cc_color: String::new(),
            skin: Skin::default(),
            island_skin: Skin::default(),
            dock_skin: Skin::default(),
            widgets_skin: Skin::default(),
            cc_skin: Skin::default(),
            gap: -1,
            clock_color: String::new(),
            wall_bright: -1,
            bow_island: String::new(),
            bow_dock: String::new(),
            bow_battery: String::new(),
            face: String::new(),
            icon_tiles: String::new(),
            simple_cards: String::new(),
            bow_color: String::new(),
            clock_font: "Inter".into(),
            text_font: "Inter".into(),
            wallpaper: String::new(),
            wallpaper_dim: 0,
            wallpaper_fit: "fill".into(),
            video_pause_fullscreen: true,
            video_on_battery: false,
            hide_taskbar: true,
            island: true,
            island_on_top: true,
            island_autohide: false,
            eyes: true,
            eye_style: "round".into(),
            island_size: "m".into(),
            follow_cursor: true,
            sleep_after_min: 5,
            hover_shows: "music".into(),
            click_opens: true,
            tabs: ["notifications", "clipboard", "sound", "widgets", "tray"].map(String::from).to_vec(),
            mood_startled: true,
            mood_happy: true,
            mood_sleepy: true,
            mood_blink: true,
            corner: true,
            corner_pos: "tr".into(),
            square_look: "square".into(),
            header: ["time", "date", "wifi", "battery", "settings"].map(String::from).to_vec(),
            tiles: ["wifi", "bluetooth", "focus", "cast", "screenshot", "night", "airplane", "saver", "hotspot"].map(String::from).to_vec(),
            dock: true,
            dock_size: 52.0,
            magnify: 1.62,
            dock_reserve: false,
            dock_on_top: false,
            cc_tray: true,
            dock_autohide: false,
            dock_apps: Vec::new(),
            running_dot: true,
            launch_anim: "hop".into(),
            widgets: ["clock", "sys", "batt", "cal", "net", "storage"].map(String::from).to_vec(),
            custom: Vec::new(),
            widget_pos: Vec::new(),
            widgets_locked: false,
            widgets_hidden: false,
            glow_island: true,
            glow_edges: false,
            glow_dock: false,
            glow_widgets: false,
            glow_cc: false,
            glow_windows: false,
            glow_when: "react".into(),
            glow_color: "rainbow".into(),
            glow_power: 70,
        }
    }
}

/// The templates that come with Cooler Windows: (id, name, description).
pub const BUILTIN: [(&str, &str, &str); 4] = [
    ("dark", "Dark glass", "Frosted panels, sunset"),
    ("glass", "Liquid Glass", "Clear, bright edges"),
    ("black", "Minimalist black", "Black and white only"),
    ("pink", "Pink ribbon", "Soft pink, little bows"),
];

/// Built-in wallpapers written next to the settings on first use.
pub const WALL_DUNES: &str = "wallpapers\\Sunset dunes.jpg";
pub const WALL_AURORA: &str = "wallpapers\\Aurora.jpg";
pub const WALL_BOW: &str = "wallpapers\\Pink bow.jpg";

pub fn builtin(id: &str) -> Option<ShellConfig> {
    let (_, name, _) = BUILTIN.iter().find(|(i, _, _)| *i == id)?;
    let base = ShellConfig { name: name.to_string(), source: id.to_string(), ..ShellConfig::default() };
    let walls = config_dir();
    Some(match id {
        "glass" => ShellConfig { template: "glass".into(), wallpaper: walls.join(WALL_DUNES).to_string_lossy().into_owned(), ..base },
        "black" => ShellConfig {
            template: "black".into(),
            accent: "#ffffff".into(),
            wallpaper: "solid:#000000".into(),
            glow_color: "white".into(),
            widgets: ["clock", "sys", "cal", "storage"].map(String::from).to_vec(),
            ..base
        },
        "pink" => ShellConfig {
            template: "pink".into(),
            accent: "#e58aa9".into(),
            clock_font: "Nunito".into(),
            text_font: "Nunito".into(),
            wallpaper: walls.join(WALL_BOW).to_string_lossy().into_owned(),
            glow_island: false,
            glow_color: "main".into(),
            widgets: ["clock", "sys", "batt", "cal"].map(String::from).to_vec(),
            ..base
        },
        _ => ShellConfig { template: "dark".into(), wallpaper: walls.join(WALL_DUNES).to_string_lossy().into_owned(), ..base },
    })
}

impl ShellConfig {
    pub fn path() -> PathBuf {
        config_dir().join("shell.toml")
    }

    /// The template you are using. Creates it from Dark glass the first time.
    pub fn load() -> ShellConfig {
        match std::fs::read_to_string(Self::path()) {
            Ok(text) => toml::from_str(&text).unwrap_or_default(),
            Err(_) => {
                let cfg = builtin("dark").unwrap_or_default();
                let _ = cfg.save();
                cfg
            }
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        write_toml(&Self::path(), self)
    }

    /// Saves, keeping the widget spots you dragged on the desktop (the
    /// desktop writes those while the settings app may be open).
    pub fn save_keeping_layout(&self) -> std::io::Result<()> {
        let mut c = self.clone();
        if let Ok(text) = std::fs::read_to_string(Self::path()) {
            if let Ok(disk) = toml::from_str::<ShellConfig>(&text) {
                c.widget_pos = disk.widget_pos;
            }
        }
        c.save()
    }

    /// Copies your own desktop choices (not part of any template) from
    /// another config: the old taskbar, and widget lock and hide.
    pub fn keep_mine(&mut self, from: &ShellConfig) {
        self.hide_taskbar = from.hide_taskbar;
        self.widgets_locked = from.widgets_locked;
        self.widgets_hidden = from.widgets_hidden;
    }

    pub fn modified() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::path()).and_then(|m| m.modified()).ok()
    }

    /// Where you dragged a widget, if you did.
    pub fn widget_at(&self, id: &str) -> Option<(f32, f32)> {
        self.widget_pos.iter().find(|p| p.id == id).map(|p| (p.x, p.y))
    }

    pub fn custom(&self, id: &str) -> Option<&CustomWidget> {
        self.custom.iter().find(|c| c.id == id)
    }
}

fn write_toml<T: Serialize>(path: &Path, v: &T) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string_pretty(v).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, path)
}

// ---------------- your templates ----------------

pub fn templates_dir() -> PathBuf {
    config_dir().join("templates")
}

/// Your saved templates: (file id, template), sorted by name.
pub fn user_templates() -> Vec<(String, ShellConfig)> {
    let mut out: Vec<(String, ShellConfig)> = std::fs::read_dir(templates_dir())
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| {
                    let p = e.path();
                    if p.extension()?.to_str()? != "toml" {
                        return None;
                    }
                    let id = p.file_stem()?.to_string_lossy().into_owned();
                    let cfg: ShellConfig = toml::from_str(&std::fs::read_to_string(&p).ok()?).ok()?;
                    Some((id, cfg))
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|(_, c)| c.name.to_lowercase());
    out
}

/// A safe file name from a template name.
fn file_id(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { ' ' }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.is_empty() {
        "My template".into()
    } else {
        s.chars().take(48).collect()
    }
}

/// Saves a template under its name. Returns its id ("user:<file>").
pub fn save_user(cfg: &ShellConfig) -> std::io::Result<String> {
    let base = file_id(&cfg.name);
    let mut id = base.clone();
    let mut n = 2;
    // Saving the template you edited from overwrites it; a new name gets a new file.
    let own = cfg.source.strip_prefix("user:").map(|s| s.to_string());
    while templates_dir().join(format!("{id}.toml")).exists() && own.as_deref() != Some(id.as_str()) {
        id = format!("{base} {n}");
        n += 1;
    }
    let mut c = cfg.clone();
    c.source = format!("user:{id}");
    write_toml(&templates_dir().join(format!("{id}.toml")), &c)?;
    Ok(c.source)
}

pub fn delete_user(id: &str) {
    let _ = std::fs::remove_file(templates_dir().join(format!("{id}.toml")));
}

/// Any template by id: "dark", "glass", "black", "pink" or "user:<file>".
pub fn resolve(id: &str) -> Option<ShellConfig> {
    if let Some(file) = id.strip_prefix("user:") {
        let text = std::fs::read_to_string(templates_dir().join(format!("{file}.toml"))).ok()?;
        return toml::from_str(&text).ok();
    }
    builtin(id)
}

pub fn export(cfg: &ShellConfig, path: &Path) -> std::io::Result<()> {
    write_toml(path, cfg)
}

/// Reads a template file someone exported. It is saved as one of yours.
pub fn import(path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("Could not read the file: {e}"))?;
    let mut cfg: ShellConfig = toml::from_str(&text).map_err(|_| "This file is not a Cooler Windows template.".to_string())?;
    if cfg.name.trim().is_empty() {
        cfg.name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Imported".into());
    }
    cfg.source = String::new();
    save_user(&cfg).map_err(|e| format!("Could not save it: {e}"))
}

// ---------------- switching rules ----------------

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rule {
    /// "time", "app", "game" or "battery".
    pub kind: String,
    /// "21:00".
    pub from: String,
    pub to: String,
    /// 0 = Monday .. 6 = Sunday.
    pub days: Vec<u8>,
    /// Program name for "app", like "photoshop.exe".
    pub app: String,
    /// Template id to switch to.
    pub use_template: String,
    pub hide_widgets: bool,
    pub on: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Rule { kind: "time".into(), from: "21:00".into(), to: "07:00".into(), days: (0..7).collect(), app: String::new(), use_template: "black".into(), hide_widgets: false, on: true }
    }
}

impl Rule {
    /// "Weekdays, 21:00 to 07:00", "While Photoshop is open" ...
    pub fn describe(&self) -> String {
        match self.kind.as_str() {
            "app" => format!("While {} is open", pretty_app(&self.app)),
            "game" => "While a game is running".into(),
            "battery" => "On battery saver".into(),
            _ => {
                let mut d = self.days.clone();
                d.sort();
                d.dedup();
                const N: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
                let days = if d.len() == 7 {
                    "Every day".to_string()
                } else if d == [0, 1, 2, 3, 4] {
                    "Weekdays".to_string()
                } else if d == [5, 6] {
                    "Weekends".to_string()
                } else if d.is_empty() {
                    "Never".to_string()
                } else {
                    d.iter().map(|i| N[*i as usize % 7]).collect::<Vec<_>>().join(", ")
                };
                format!("{days}, {} to {}", self.from, self.to)
            }
        }
    }

    /// Is the time rule on at this moment? `weekday` 0 = Monday.
    pub fn time_matches(&self, weekday: u8, minutes: u32) -> bool {
        let (Some(a), Some(b)) = (parse_hm(&self.from), parse_hm(&self.to)) else { return false };
        if a == b {
            return self.days.contains(&weekday);
        }
        if a < b {
            self.days.contains(&weekday) && minutes >= a && minutes < b
        } else {
            // Overnight: the evening part belongs to today, the morning part to yesterday.
            let yesterday = (weekday + 6) % 7;
            (minutes >= a && self.days.contains(&weekday)) || (minutes < b && self.days.contains(&yesterday))
        }
    }
}

fn pretty_app(app: &str) -> String {
    let stem = Path::new(app).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => "an app".into(),
    }
}

pub fn parse_hm(s: &str) -> Option<u32> {
    let (h, m) = s.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Rules {
    pub rules: Vec<Rule>,
}

impl Rules {
    pub fn path() -> PathBuf {
        config_dir().join("rules.toml")
    }
    pub fn load() -> Rules {
        std::fs::read_to_string(Self::path()).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }
    pub fn save(&self) -> std::io::Result<()> {
        write_toml(&Self::path(), self)
    }
    pub fn modified() -> Option<std::time::SystemTime> {
        std::fs::metadata(Self::path()).and_then(|m| m.modified()).ok()
    }
}

/// A template's display name by id.
pub fn template_name(id: &str) -> String {
    if let Some((_, n, _)) = BUILTIN.iter().find(|(i, _, _)| *i == id) {
        return n.to_string();
    }
    resolve(id).map(|c| c.name).unwrap_or_else(|| "a template".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overnight_rules() {
        let r = Rule { days: vec![0, 1, 2, 3, 4], ..Rule::default() };
        // Monday 22:00 on, Tuesday 06:00 on (started Monday), Saturday 06:00 on (from Friday).
        assert!(r.time_matches(0, 22 * 60));
        assert!(r.time_matches(1, 6 * 60));
        assert!(r.time_matches(5, 6 * 60));
        // Saturday 22:00 off, Monday 06:00 off (Sunday not chosen), noon off.
        assert!(!r.time_matches(5, 22 * 60));
        assert!(!r.time_matches(0, 6 * 60));
        assert!(!r.time_matches(2, 12 * 60));
        assert_eq!(r.describe(), "Weekdays, 21:00 to 07:00");
    }

    #[test]
    fn day_rules() {
        let r = Rule { from: "09:00".into(), to: "17:30".into(), days: vec![5, 6], ..Rule::default() };
        assert!(r.time_matches(6, 10 * 60));
        assert!(!r.time_matches(6, 18 * 60));
        assert!(!r.time_matches(1, 10 * 60));
        assert_eq!(r.describe(), "Weekends, 09:00 to 17:30");
    }

    #[test]
    fn old_files_still_load() {
        let c: ShellConfig = toml::from_str("template = \"glass\"\naccent = \"#123456\"\ndock_reserve = true").unwrap();
        assert_eq!(c.template, "glass");
        assert_eq!(c.tabs.len(), 5);
        assert_eq!(c.glow_power, 70);
    }

    #[test]
    fn names_become_files() {
        assert_eq!(file_id("Night / desk!"), "Night desk");
        assert_eq!(file_id("  "), "My template");
    }
}
