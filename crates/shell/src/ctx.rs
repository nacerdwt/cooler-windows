//! What every piece receives when it runs: drawing, theme, screen, settings,
//! the latest data, and a list where it can ask the app to do things.

use crate::config::ShellConfig;
use crate::data::{Media, MediaCmd, Now, Stats};
use crate::gfx::{Gfx, Image};
use crate::theme::Theme;
use crate::wins::Screen;
use windows::Win32::Foundation::HWND;

/// Something a piece asks the app to do.
pub enum Out {
    /// Run `Act` once after some milliseconds.
    Later(u32, Act),
    Media(MediaCmd),
    Volume(f32),
    Mute,
    /// Put this text back on the clipboard.
    Copy(String),
    /// Open a program, shortcut or link.
    Run(String),
    /// Bring an open window to the front (or minimize it if it already is).
    Focus(isize),
    /// Open the Cooler Windows settings app.
    Settings,
    /// You dragged a widget here: remember the spot.
    WidgetMoved(String, f32, f32),
}

/// Timed follow-ups.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Blink,
    IslandLeave,
    IslandSettle,
    CornerHide,
    CcLeave,
    DockLeave,
    DockLaunchEnd(usize),
    ClipFlashEnd,
    /// The widgets that were replaced have faded out.
    OldWidgetsGone,
}

/// The latest data from Windows.
#[derive(Default)]
pub struct Shared {
    pub media: Media,
    pub art: Option<Image>,
    pub stats: Stats,
    pub clips: Vec<String>,
    pub vol: f32,
    pub muted: bool,
    pub now: Option<Now>,
}

pub struct Ctx<'a> {
    pub g: &'a Gfx,
    pub t: &'a Theme,
    pub scr: &'a Screen,
    pub cfg: &'a ShellConfig,
    pub d: &'a Shared,
    pub main: HWND,
    pub out: &'a mut Vec<Out>,
}

impl Ctx<'_> {
    pub fn later(&mut self, ms: u32, a: Act) {
        self.out.push(Out::Later(ms, a));
    }
    pub fn s(&self) -> f32 {
        self.scr.scale
    }
}
