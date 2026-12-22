//! Shared types for Cooler Windows: the settings model, profiles, the
//! config file on disk, and the tiny message protocol between the
//! settings window and the background engine.
//!
//! How changes flow:
//! 1. The settings window edits a draft in memory (never on disk).
//! 2. "Apply" copies the draft into `Config::applied`, saves, and posts
//!    `MSG_APPLY` to the engine.
//! 3. The engine applies `Config::applied` to Windows (`None` = normal Windows).
//! 4. The engine writes its state (running / paused / guard) to `status.txt`
//!    so the settings window can show it.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Oldest Windows build we support: Windows 11 24H2.
pub const MIN_BUILD: u32 = 26100;

/// Window class of the engine's hidden message window. The settings app
/// finds the engine with `FindWindowW(ENGINE_WINDOW_CLASS, None)`.
pub const ENGINE_WINDOW_CLASS: &str = "CoolerWindows.Engine";

/// Messages the settings app posts to the engine (WM_APP + n).
pub const MSG_APPLY: u32 = 0x8000 + 1; // re-read config.toml and apply it
pub const MSG_RESTORE: u32 = 0x8000 + 2; // put Windows back to normal
pub const MSG_QUIT: u32 = 0x8000 + 3; // stop the engine
pub const MSG_PAUSE: u32 = 0x8000 + 4; // pause: Windows looks normal, settings kept
pub const MSG_RESUME: u32 = 0x8000 + 5; // resume after a pause or the crash guard

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskbarStyle { Full, Floating, Pill, Dock, Island, Vertical }

impl TaskbarStyle {
    pub const ALL: [TaskbarStyle; 6] = [Self::Full, Self::Floating, Self::Pill, Self::Dock, Self::Island, Self::Vertical];
    pub fn id(self) -> &'static str {
        match self {
            Self::Full => "full", Self::Floating => "float", Self::Pill => "pill",
            Self::Dock => "dock", Self::Island => "island", Self::Vertical => "vertical",
        }
    }
    pub fn from_id(s: &str) -> Self {
        Self::ALL.into_iter().find(|x| x.id() == s).unwrap_or(Self::Pill)
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "Full", Self::Floating => "Floating", Self::Pill => "Pill",
            Self::Dock => "Dock", Self::Island => "Island", Self::Vertical => "Vertical",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartSize { Compact, Medium, Large }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BorderColor { Accent, White, Violet, Off }

/// The three corner shapes Windows 11 supports for app windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Corners { Square, Small, Round }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DesktopIcons { Show, Hide, Hover }

/// Where the accent color comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AccentSource { Windows, Ice }

/// The icy blue used when the accent isn't taken from Windows.
pub const ICE_ACCENT: u32 = 0x3A9AD9;

/// Everything one profile controls. Field names match the settings UI.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    // Taskbar
    pub tb_style: TaskbarStyle,
    pub tb_center: bool,
    pub tb_blur: bool,
    pub tb_opacity: u8, // 10..=100
    pub tb_morph: bool, // grow icons on hover
    pub tb_hide: bool,
    // Start menu
    pub st_no_ads: bool,
    pub st_blur: bool,
    pub st_morph: bool, // grow out of the Start button
    pub st_launcher: bool,
    pub st_size: StartSize,
    // Windows
    pub w_mica: bool,
    pub w_border: BorderColor,
    pub w_corners: Corners,
    pub w_anim: bool,
    pub w_minimal: bool,
    // Explorer & menus
    pub ex_blur: bool,
    pub ex_compact: bool,
    pub ex_classic: bool,
    pub ex_anim_menu: bool,
    // Desktop
    pub dk_icons: DesktopIcons,
    pub dk_live: bool,
    pub dk_clock: bool,
    pub dk_cpu: bool,
    pub dk_media: bool,
}

impl Default for Settings {
    fn default() -> Self { preset("work") }
}

/// Engine-wide options (not part of a profile).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EngineSettings {
    pub start_with_windows: bool,
    pub crash_guard: bool,
    pub pause_fullscreen: bool,
    pub accent: AccentSource,
    /// Load the Cooler Windows helper into Explorer to style the real
    /// taskbar ("Deep taskbar styling"). Off by default.
    pub deep_taskbar: bool,
}

impl Default for EngineSettings {
    fn default() -> Self {
        Self { start_with_windows: true, crash_guard: true, pause_fullscreen: true, accent: AccentSource::Windows, deep_taskbar: false }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Selected profile ("work", "gaming", "minimal"), or "" for none.
    pub active: String,
    pub profiles: BTreeMap<String, Settings>,
    /// What is on Windows right now. `None` = normal Windows.
    pub applied: Option<Settings>,
    pub engine: EngineSettings,
    /// The welcome window has been shown.
    pub setup_done: bool,
}

impl Default for Config {
    fn default() -> Self {
        let profiles = PROFILE_IDS.iter().map(|id| (id.to_string(), preset(id))).collect();
        Self { active: "work".into(), profiles, applied: None, engine: EngineSettings::default(), setup_done: false }
    }
}

pub const PROFILE_IDS: [&str; 3] = ["work", "gaming", "minimal"];

impl Config {
    /// The settings to apply right now. `None` means "normal Windows".
    pub fn current(&self) -> Option<Settings> {
        self.applied.clone()
    }

    /// The saved settings of a profile.
    pub fn profile(&self, id: &str) -> Settings {
        self.profiles.get(id).cloned().unwrap_or_else(|| preset(id))
    }

    pub fn path() -> PathBuf { config_dir().join("config.toml") }

    pub fn load() -> Self {
        std::fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| toml::from_str(&s).ok())
            .unwrap_or_default()
    }

    /// Writes atomically (temp file + rename) so the engine never reads half a file.
    pub fn save(&self) -> std::io::Result<()> {
        let dir = config_dir();
        std::fs::create_dir_all(&dir)?;
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        let tmp = dir.join("config.toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(tmp, Self::path())
    }
}

/// What the engine is doing. Written by the engine, read by the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineStatus { Running, Paused, Guard }

impl EngineStatus {
    fn path() -> PathBuf { config_dir().join("status.txt") }

    pub fn write(self) {
        let text = match self { Self::Running => "running", Self::Paused => "paused", Self::Guard => "guard" };
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(Self::path(), text);
    }

    pub fn read() -> Self {
        match std::fs::read_to_string(Self::path()).unwrap_or_default().trim() {
            "paused" => Self::Paused,
            "guard" => Self::Guard,
            _ => Self::Running,
        }
    }
}

/// The helper's ID, shared by the engine and `cooler_tap.dll`.
pub const TAP_CLSID: u128 = 0xb55934e0_aa5b_487b_98a2_0e93ef68a1b0;

/// One line about the Explorer helper, written by the engine and the helper,
/// shown in the app: "off", "loading…", "on: …" or "failed: …".
pub mod shell;
pub mod style;
pub mod widgets;

pub mod hook {
    use super::config_dir;

    pub fn write(text: &str) {
        let _ = std::fs::create_dir_all(config_dir());
        let _ = std::fs::write(config_dir().join("hook.txt"), text);
    }

    pub fn read() -> String {
        std::fs::read_to_string(config_dir().join("hook.txt")).unwrap_or_default().trim().to_string()
    }
}

/// `%APPDATA%\CoolerWindows`
pub fn config_dir() -> PathBuf {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("CoolerWindows")
}

/// The three built-in profiles. Same values as the approved design.
pub fn preset(id: &str) -> Settings {
    let work = Settings {
        tb_style: TaskbarStyle::Pill, tb_blur: true, tb_opacity: 70, tb_morph: true,
        st_no_ads: true, st_blur: true, st_morph: true, st_launcher: true,
        w_mica: true, w_border: BorderColor::Accent, w_corners: Corners::Small,
        ex_blur: true, ex_compact: true, ex_classic: true,
        dk_icons: DesktopIcons::Hover, dk_clock: true,
        ..normal_windows()
    };
    match id {
        "gaming" => Settings {
            tb_style: TaskbarStyle::Island, tb_hide: true, w_anim: false, dk_icons: DesktopIcons::Hide,
            dk_cpu: true, w_border: BorderColor::Violet, ..work
        },
        "minimal" => Settings {
            tb_style: TaskbarStyle::Dock, tb_hide: true, tb_opacity: 45, dk_icons: DesktopIcons::Hide,
            dk_clock: false, w_border: BorderColor::Off, ..work
        },
        _ => work,
    }
}

/// What "normal Windows" looks like: every Cooler Windows change turned off.
pub fn normal_windows() -> Settings {
    Settings {
        tb_style: TaskbarStyle::Full, tb_center: true, tb_blur: false, tb_opacity: 100, tb_morph: false, tb_hide: false,
        st_no_ads: false, st_blur: false, st_morph: false, st_launcher: false, st_size: StartSize::Medium,
        w_mica: false, w_border: BorderColor::Off, w_corners: Corners::Round, w_anim: true, w_minimal: false,
        ex_blur: false, ex_compact: false, ex_classic: false, ex_anim_menu: true,
        dk_icons: DesktopIcons::Show, dk_live: false, dk_clock: false, dk_cpu: false, dk_media: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_through_toml() {
        let mut c = Config::default();
        c.applied = Some(preset("gaming"));
        let text = toml::to_string_pretty(&c).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(c, back);
        assert_eq!(back.current().unwrap().tb_style, TaskbarStyle::Island);
    }

    #[test]
    fn new_config_changes_nothing() {
        assert!(Config::default().current().is_none());
        let c: Config = toml::from_str("active = \"minimal\"").unwrap();
        assert!(c.current().is_none());
        assert_eq!(c.profile("minimal"), preset("minimal"));
    }

    #[test]
    fn old_config_files_still_load() {
        // Milestone 1 files had `draft` and `w_radius`; they must not break loading.
        let old = "active = \"work\"\n[draft]\nw_radius = 12\ntb_style = \"dock\"\n";
        let c: Config = toml::from_str(old).unwrap();
        assert_eq!(c.active, "work");
    }

    #[test]
    fn style_ids_round_trip() {
        for s in TaskbarStyle::ALL { assert_eq!(TaskbarStyle::from_id(s.id()), s); }
    }
}
