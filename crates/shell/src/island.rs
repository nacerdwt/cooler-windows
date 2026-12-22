//! The island at the top of the screen.
//!
//! Idle: a small black pill with eyes that blink, follow the cursor and fall
//! asleep. Hover: what's playing, with previous / play / next and a progress
//! bar. Click: the full panel with clock, music and tabs.

use crate::ctx::{Act, Ctx, Out};
use crate::data::{self, MediaCmd};
use crate::gfx::{v2, v3, Curve, Gfx, Rgba, To, Weight};
use crate::panel::{Glow, Look, Panel};
use crate::wins::{Hit, Layer, Level};
use windows::core::{Interface, Result};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::UI::Composition::*;

/// Wide enough for the open panel (620) plus the glow fading out on both sides.
const LW: f32 = 780.0;
const LH: f32 = 470.0;
const CX: f32 = LW / 2.0;
const TOP: f32 = 10.0;

const PREV: &str = "M6 5h2v14H6zM20 5v14L9 12z";
const PLAY: &str = "M7 4.5v15l13-7.5z";
const PAUSE: &str = "M6 5h4v14H6zM14 5h4v14h-4z";
const NEXT: &str = "M16 5h2v14h-2zM4 5v14l11-7z";
const BELL: &str = "M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15zM10 20.5a2 2 0 0 0 4 0";
const SPEAKER: &str = "M11 5L6 9H3v6h3l5 4zM15.5 9a4 4 0 0 1 0 6M18.5 6.5a8 8 0 0 1 0 11";
const MUTED: &str = "M11 5L6 9H3v6h3l5 4zM16 9l5 6M21 9l-5 6";
const COPY: &str = "M8 8h12v12H8zM4 16V4h12";
const TRAY: &str = "M4 15h16v5H4zM8 11l4-4 4 4M12 7v8";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Idle,
    Media,
    Open,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Notifications,
    Clipboard,
    Sound,
    Widgets,
    Tray,
}

const TABS: [(Tab, &str, &str); 5] = [
    (Tab::Notifications, "Notifications", "notifications"),
    (Tab::Clipboard, "Clipboard", "clipboard"),
    (Tab::Sound, "Sound", "sound"),
    (Tab::Widgets, "Widgets", "widgets"),
    (Tab::Tray, "Tray", "tray"),
];

/// The tabs your template turns on, in their usual order.
fn tabs_on(cfg: &crate::config::ShellConfig) -> Vec<(Tab, &'static str)> {
    TABS.iter().filter(|(_, _, id)| cfg.tabs.iter().any(|t| t == id)).map(|(tab, label, _)| (*tab, *label)).collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Open,
    Prev,
    Play,
    Next,
    Tab(Tab),
    Clip(usize),
    Volume,
    Mute,
    Settings,
}

#[derive(Clone, Copy)]
struct Rect {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl Rect {
    fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

struct Eye {
    v: SpriteVisual,
    w: f32,
    h: f32,
}

pub struct Island {
    layer: Layer,
    /// Slid away ("Show on hover" with a window in front).
    tucked: bool,
    pub hit: Hit,
    panel: Panel,
    glow: Option<Glow>,
    // Idle.
    idle: ContainerVisual,
    eyes_box: ContainerVisual,
    eyes: Vec<Eye>,
    zz: SpriteVisual,
    /// The bow hanging from the pill.
    bow: Option<SpriteVisual>,
    art_dot: SpriteVisual,
    art_dot_surf: CompositionDrawingSurface,
    eq: Vec<SpriteVisual>,
    // Hover.
    media: SpriteVisual,
    media_surf: CompositionDrawingSurface,
    prog: SpriteVisual,
    // Open.
    open: SpriteVisual,
    open_surf: Option<CompositionDrawingSurface>,
    open_h: f32,
    open_prog: SpriteVisual,

    pub mode: Mode,
    tab: Tab,
    targets: Vec<(Rect, Target)>,
    hovering: bool,
    dragging: bool,
    pub sleeping: bool,
    gaze: (f32, f32),
    playing_shown: bool,
    art_id: u64,
    minute: u16,
    copied: Option<usize>,
    eye_w: f32,
    eye_h: f32,
}

fn eye_size(size: &str) -> (f32, f32) {
    match size {
        "s" => (7.0, 10.0),
        "l" => (11.0, 15.0),
        _ => (9.0, 13.0),
    }
}

impl Island {
    pub fn new(cx: &mut Ctx) -> Result<Island> {
        let g = cx.g;
        let s = cx.s();
        let x = (cx.scr.dw() - LW) / 2.0;
        // Above windows when it should stay on top, and when it slides in on
        // hover (it would be hidden behind the window otherwise).
        let level = if cx.cfg.island_on_top || cx.cfg.island_autohide { Level::Top } else { Level::Desktop };
        let layer = Layer::new(g, cx.scr, x, 0.0, LW, LH, level)?;
        let (w, h) = idle_size(cx);
        let mut panel = Panel::new(g, s, &Look::glass(cx.t), CX - w / 2.0, TOP, w, h, h / 2.0 * cx.t.round.min(1.0))?;
        let glow = if cx.cfg.glow_island {
            let gl = Glow::new(g, cx.t, s, h / 2.0)?;
            gl.place(CX - w / 2.0, TOP, w, h)?;
            layer.root.Children()?.InsertAtTop(&gl.sprite)?;
            Some(gl)
        } else {
            None
        };
        panel.place(g, CX - w / 2.0, TOP, w, h, h / 2.0 * cx.t.round.min(1.0))?;
        layer.root.Children()?.InsertAtTop(&panel.root)?;

        // ----- idle: eyes, a tiny album square and equalizer bars -----
        let idle = g.container()?;
        layer.root.Children()?.InsertAtTop(&idle)?;
        let eyes_box = g.container()?;
        idle.Children()?.InsertAtTop(&eyes_box)?;
        let (ew, eh) = eye_size(&cx.cfg.island_size);
        let mut eyes = Vec::new();
        for i in 0..2 {
            let v = make_eye(g, &cx.cfg.eye_style, ew, eh, s, cx.t.text)?;
            v.SetOffset(v3(i as f32 * (ew + 12.0), 0.0, 0.0))?;
            eyes_box.Children()?.InsertAtTop(&v)?;
            eyes.push(Eye { v, w: ew, h: eh });
        }
        if cx.cfg.has_face() {
            // Pink cheeks and a small smile. They move with the eyes.
            let (mid, cheek) = (ew + 6.0, if cx.t.light { cx.t.pastel(0.6) } else { cx.t.accent.a(0.7) });
            let (face, _) = g.painted(mid - 32.0, 0.0, 64.0, eh + 6.0, s, |ctx| {
                for x in [5.5, 58.5] {
                    draw_eye(g, ctx, x, eh * 0.5 + 5.0, 11.0, 6.0, cheek)?;
                }
                g.arc(ctx, 32.0, eh - 2.5, 4.0, 120.0, 120.0, 1.9, cx.t.text)
            })?;
            eyes_box.Children()?.InsertAtBottom(&face)?;
        }
        eyes_box.SetSize(v2(ew * 2.0 + 12.0, eh))?;
        eyes_box.SetOffset(v3(CX - (ew * 2.0 + 12.0) / 2.0, TOP + h / 2.0 - eh / 2.0, 0.0))?;
        eyes_box.SetIsVisible(cx.cfg.eyes)?;
        let (zz, _) = g.painted(0.0, 0.0, 20.0, 16.0, s, |ctx| {
            g.say(ctx, "z", 0.0, 2.0, 10.0, Weight::Bold, 20.0, cx.t.text.a(0.7))?;
            g.say(ctx, "z", 7.0, 0.0, 8.0, Weight::Bold, 20.0, cx.t.text.a(0.5))?;
            Ok(())
        })?;
        zz.SetOpacity(0.0)?;
        idle.Children()?.InsertAtTop(&zz)?;
        let (art_dot, art_dot_surf) = g.painted(0.0, 0.0, 18.0, 18.0, s, |ctx| g.round_rect(ctx, 0.0, 0.0, 18.0, 18.0, 6.0, Rgba::hex("#e2557d")))?;
        art_dot.SetOpacity(0.0)?;
        idle.Children()?.InsertAtTop(&art_dot)?;
        let mut eq = Vec::new();
        for i in 0..3 {
            let b = g.sprite(0.0, 0.0, 3.0, 12.0)?;
            let (clip, _) = g.round_clip(3.0, 12.0, 1.5)?;
            b.SetClip(&clip)?;
            b.SetBrush(&g.color(cx.t.accent)?)?;
            b.SetCenterPoint(v3(1.5, 12.0, 0.0))?;
            b.SetOpacity(0.0)?;
            b.SetOffset(v3(i as f32 * 5.0, 0.0, 0.0))?;
            idle.Children()?.InsertAtTop(&b)?;
            eq.push(b);
        }

        // ----- hover: what's playing -----
        let (media, media_surf) = g.painted(CX - 210.0, TOP, 420.0, 96.0, s, |_| Ok(()))?;
        media.SetOpacity(0.0)?;
        layer.root.Children()?.InsertAtTop(&media)?;
        let prog = g.fill(CX - 210.0 + 58.0, TOP + 72.0, 0.0, 4.0, if cx.t.light { cx.t.accent } else { Rgba::WHITE })?;
        let (pc, _) = g.round_clip(400.0, 4.0, 2.0)?;
        prog.SetClip(&pc)?;
        prog.SetOpacity(0.0)?;
        layer.root.Children()?.InsertAtTop(&prog)?;

        // ----- open: the full panel -----
        let open = g.sprite(CX - 310.0, TOP, 620.0, 274.0)?;
        open.SetOpacity(0.0)?;
        layer.root.Children()?.InsertAtTop(&open)?;
        let open_prog = g.fill(0.0, 0.0, 0.0, 3.0, if cx.t.light { cx.t.accent } else { Rgba::WHITE })?;
        open_prog.SetOpacity(0.0)?;
        layer.root.Children()?.InsertAtTop(&open_prog)?;

        let bow = if cx.cfg.has_bow_island() {
            let t = cx.t;
            let (b, _) = g.painted(CX - 23.0, TOP + h - 11.0, 46.0, 33.0, s, |ctx| g.bow(ctx, 0.0, 0.0, 46.0, t.bow_colors()))?;
            layer.root.Children()?.InsertAtTop(&b)?;
            Some(b)
        } else {
            None
        };

        let hit = Hit::at(cx.scr, x + CX - w / 2.0 - 8.0, 0.0, w + 16.0, TOP + h + 8.0, true, level)?;
        let mut isl = Island {
            layer,
            hit,
            panel,
            glow,
            idle,
            eyes_box,
            eyes,
            zz,
            bow,
            art_dot,
            art_dot_surf,
            eq,
            media,
            media_surf,
            prog,
            open,
            open_surf: None,
            open_h: 274.0,
            open_prog,
            mode: Mode::Idle,
            tucked: false,
            tab: tabs_on(cx.cfg).first().map(|(t, _)| *t).unwrap_or(Tab::Notifications),
            targets: Vec::new(),
            hovering: false,
            dragging: false,
            sleeping: false,
            gaze: (0.0, 0.0),
            playing_shown: false,
            art_id: u64::MAX,
            minute: 99,
            copied: None,
            eye_w: ew,
            eye_h: eh,
        };
        isl.place_idle_extras(cx)?;
        cx.later(2500, Act::Blink);
        Ok(isl)
    }

    pub fn hwnds(&self) -> Vec<windows::Win32::Foundation::HWND> {
        vec![self.layer.hwnd, self.hit.hwnd]
    }

    pub fn keep_down(&self) {
        if self.layer.level == Level::Desktop {
            self.layer.to_bottom();
            self.hit.keep_down();
        }
    }

    pub fn show(&mut self, cx: &Ctx, on: bool) {
        self.layer.show(on);
        let (x, y, w, h) = (self.hit.x, self.hit.y, self.hit.w, self.hit.h);
        self.hit.set(cx.scr, x, y, w, h, on && !self.tucked);
    }

    /// Slides up off the screen (or back) for "Show on hover".
    pub fn tuck(&mut self, cx: &Ctx, away: bool) -> Result<()> {
        if away == self.tucked {
            return Ok(());
        }
        self.tucked = away;
        let g = cx.g;
        let off = if away { -(TOP + self.shape(cx).1 + 40.0) * cx.s() } else { 0.0 };
        let root = &self.layer.root;
        if away {
            g.anim(root, "Offset", To::V3(v3(0.0, off, 0.0)), Curve::Close, 380)?;
            g.anim(root, "Opacity", To::S(0.0), Curve::Out, 260)?;
        } else {
            g.anim(root, "Offset", To::V3(v3(0.0, 0.0, 0.0)), Curve::Open, 520)?;
            g.anim(root, "Opacity", To::S(1.0), Curve::Out, 200)?;
        }
        // Nothing to catch the mouse while it's away.
        let (x, y, w, h) = (self.hit.x, self.hit.y, self.hit.w, self.hit.h);
        self.hit.set(cx.scr, x, y, w, h, !away);
        Ok(())
    }

    pub fn tucked(&self) -> bool {
        self.tucked
    }

    /// Showing music or its panel: don't slide away under the mouse.
    pub fn busy(&self) -> bool {
        self.mode != Mode::Idle
    }

    fn origin_x(&self, cx: &Ctx) -> f32 {
        (cx.scr.dw() - LW) / 2.0
    }

    /// The shape for the current mode.
    fn shape(&self, cx: &Ctx) -> (f32, f32, f32) {
        match self.mode {
            Mode::Idle => {
                let (w, h) = idle_size(cx);
                (w, h, h / 2.0 * cx.t.round.min(1.0))
            }
            Mode::Media => (420.0, 96.0, 30.0 * cx.t.round),
            Mode::Open => (620.0, self.open_h, 32.0 * cx.t.round),
        }
    }

    /// The bow follows the bottom edge. Under the full panel it hangs lower,
    /// so it never covers text.
    fn move_bow(&self, cx: &Ctx, curve: Curve, dur: u32) -> Result<()> {
        let Some(b) = &self.bow else { return Ok(()) };
        let up = if self.mode == Mode::Open { 3.0 } else { 11.0 };
        cx.g.anim(b, "Offset", To::V3(v3(CX - 23.0, TOP + self.shape(cx).1 - up, 0.0)), curve, dur)
    }

    fn update_hit(&mut self, cx: &Ctx) {
        let (w, h, _) = self.shape(cx);
        let ox = self.origin_x(cx);
        let shown = self.hit.shown;
        // Reach up to the screen edge so flicking the mouse to the top works.
        self.hit.set(cx.scr, ox + CX - w / 2.0 - 8.0, 0.0, w + 16.0, TOP + h + 8.0, shown);
    }

    fn go(&mut self, cx: &mut Ctx, mode: Mode) -> Result<()> {
        if self.mode == mode {
            return Ok(());
        }
        let g = cx.g;
        let from = self.mode;
        self.mode = mode;
        if mode == Mode::Open {
            self.redraw_open(cx)?;
        }
        if mode == Mode::Media {
            self.redraw_media(cx)?;
        }
        let (w, h, r) = self.shape(cx);
        let opening = matches!((from, mode), (Mode::Idle, _) | (Mode::Media, Mode::Open));
        let (curve, dur) = if opening { (Curve::Open, 594) } else { (Curve::Close, 391) };
        self.panel.morph(g, CX - w / 2.0, TOP, w, h, r, curve, dur)?;
        self.move_bow(cx, curve, dur)?;
        if let Some(gl) = &self.glow {
            gl.morph(g, CX - w / 2.0, TOP, w, h, curve, dur)?;
            let level = match mode {
                Mode::Idle => {
                    if self.hovering {
                        0.7
                    } else {
                        0.0
                    }
                }
                Mode::Media => 0.7,
                Mode::Open => 0.85,
            };
            gl.fade(g, level, 420)?;
        }
        // Fade contents: the old one leaves fast, the new one arrives as the
        // shape settles.
        let fade_out = |v: &Visual| g.anim(v, "Opacity", To::S(0.0), Curve::Out, 110);
        let fade_in = |v: &Visual, delay: u32| g.anim_delay(v, "Opacity", To::S(1.0), Curve::Out, 240, delay);
        let idle_v: Visual = self.idle.cast()?;
        let media_v: Visual = self.media.cast()?;
        let prog_v: Visual = self.prog.cast()?;
        let open_v: Visual = self.open.cast()?;
        let oprog_v: Visual = self.open_prog.cast()?;
        for (v, m) in [(&idle_v, Mode::Idle), (&media_v, Mode::Media), (&open_v, Mode::Open)] {
            if m != mode {
                fade_out(v)?;
            }
        }
        if mode != Mode::Media {
            fade_out(&prog_v)?;
        }
        if mode != Mode::Open {
            fade_out(&oprog_v)?;
        }
        match mode {
            Mode::Idle => fade_in(&idle_v, 140)?,
            Mode::Media => {
                fade_in(&media_v, 150)?;
                fade_in(&prog_v, 150)?;
            }
            Mode::Open => {
                fade_in(&open_v, 160)?;
                if cx.d.media.has {
                    fade_in(&oprog_v, 160)?;
                }
            }
        }
        self.update_hit(cx);
        if mode == Mode::Idle {
            self.place_idle_extras(cx)?;
        } else {
            // The bars are hidden now: stop them bouncing.
            for b in &self.eq {
                g.stop(b, "Scale");
            }
        }
        Ok(())
    }

    /// Positions the eyes, album square and bars for the idle pill.
    fn place_idle_extras(&mut self, cx: &Ctx) -> Result<()> {
        let g = cx.g;
        let (w, h) = idle_size(cx);
        let playing = cx.d.media.playing && cx.d.media.has;
        let left = CX - w / 2.0;
        let bw = self.eye_w * 2.0 + 12.0;
        g.anim(&self.eyes_box, "Offset", To::V3(v3(CX - bw / 2.0 + self.gaze.0, TOP + h / 2.0 - self.eye_h / 2.0 + self.gaze.1, 0.0)), Curve::Out, 200)?;
        self.art_dot.SetOffset(v3(left + 9.0, TOP + h / 2.0 - 9.0, 0.0))?;
        for (i, b) in self.eq.iter().enumerate() {
            b.SetOffset(v3(left + w - 12.0 - 13.0 + i as f32 * 5.0, TOP + h / 2.0 - 6.0, 0.0))?;
        }
        self.zz.SetOffset(v3(left + w - 34.0, TOP + 1.0, 0.0))?;
        let op = if playing { 1.0 } else { 0.0 };
        g.anim(&self.art_dot, "Opacity", To::S(op), Curve::Out, 220)?;
        for (i, b) in self.eq.iter().enumerate() {
            g.anim(b, "Opacity", To::S(op), Curve::Out, 220)?;
            if playing {
                bounce(g, b, 520 + i as u32 * 140)?;
            } else {
                g.stop(b, "Scale");
                b.SetScale(v3(1.0, 0.35, 1.0))?;
            }
        }
        self.playing_shown = playing;
        Ok(())
    }

    // ---------------- input ----------------

    pub fn mouse(&mut self, cx: &mut Ctx, ev: crate::app::Ev) -> Result<()> {
        use crate::app::Ev;
        let ox = self.origin_x(cx);
        // Event position in layer coordinates.
        let to_layer = |x: f32, y: f32, hit: &Hit| (hit.x - ox + x, hit.y + y);
        match ev {
            Ev::Move(x, y) => {
                if !self.hovering {
                    self.hovering = true;
                    self.hit.track_leave();
                    self.wake(cx)?;
                    if self.mode == Mode::Idle {
                        if cx.d.media.has && cx.cfg.hover_shows != "nothing" {
                            self.go(cx, Mode::Media)?;
                        } else if let Some(gl) = &self.glow {
                            gl.fade(cx.g, 0.7, 420)?;
                        }
                    }
                }
                if self.dragging {
                    let (lx, _) = to_layer(x, y, &self.hit);
                    self.drag_volume(cx, lx)?;
                }
            }
            Ev::Leave => {
                self.hovering = false;
                if !self.dragging {
                    let wait = if self.mode == Mode::Open { 500 } else { 260 };
                    cx.later(wait, Act::IslandLeave);
                }
            }
            Ev::Down(x, y) => {
                let (lx, ly) = to_layer(x, y, &self.hit);
                if self.mode == Mode::Open {
                    if let Some(Target::Volume) = self.target_at(lx, ly) {
                        self.dragging = true;
                        unsafe {
                            SetCapture(self.hit.hwnd);
                        }
                        self.drag_volume(cx, lx)?;
                    }
                }
            }
            Ev::Up(x, y) => {
                if self.dragging {
                    self.dragging = false;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if !self.hovering {
                        cx.later(500, Act::IslandLeave);
                    }
                    return Ok(());
                }
                let (lx, ly) = to_layer(x, y, &self.hit);
                match self.mode {
                    Mode::Idle if cx.cfg.click_opens => self.go(cx, Mode::Open)?,
                    Mode::Idle => {}
                    Mode::Media | Mode::Open => match self.target_at(lx, ly) {
                        Some(Target::Prev) => cx.out.push(Out::Media(MediaCmd::Prev)),
                        Some(Target::Play) => cx.out.push(Out::Media(MediaCmd::PlayPause)),
                        Some(Target::Next) => cx.out.push(Out::Media(MediaCmd::Next)),
                        Some(Target::Tab(t)) => {
                            if t != self.tab {
                                self.tab = t;
                                self.redraw_open(cx)?;
                                let (w, h, r) = self.shape(cx);
                                self.panel.morph(cx.g, CX - w / 2.0, TOP, w, h, r, Curve::Open, 480)?;
                                self.move_bow(cx, Curve::Open, 480)?;
                                if let Some(gl) = &self.glow {
                                    gl.morph(cx.g, CX - w / 2.0, TOP, w, h, Curve::Open, 480)?;
                                }
                                self.update_hit(cx);
                            }
                        }
                        Some(Target::Clip(i)) => {
                            if let Some(text) = cx.d.clips.get(i) {
                                cx.out.push(Out::Copy(text.clone()));
                                // Copying moves it to the top of the list.
                                self.copied = Some(0);
                                self.redraw_open(cx)?;
                                cx.later(1200, Act::ClipFlashEnd);
                            }
                        }
                        Some(Target::Mute) => cx.out.push(Out::Mute),
                        Some(Target::Settings) => cx.out.push(Out::Settings),
                        Some(Target::Volume) => {}
                        Some(Target::Open) | None => {
                            if self.mode == Mode::Media && cx.cfg.click_opens {
                                self.go(cx, Mode::Open)?;
                            }
                        }
                    },
                }
            }
            Ev::Enter => {}
        }
        Ok(())
    }

    fn target_at(&self, lx: f32, ly: f32) -> Option<Target> {
        let (w, _, _) = self.shape_raw();
        let px = lx - (CX - w / 2.0);
        let py = ly - TOP;
        self.targets.iter().find(|(r, _)| r.has(px, py)).map(|(_, t)| *t)
    }

    fn shape_raw(&self) -> (f32, f32, f32) {
        match self.mode {
            Mode::Idle => (0.0, 0.0, 0.0),
            Mode::Media => (420.0, 96.0, 30.0),
            Mode::Open => (620.0, self.open_h, 32.0),
        }
    }

    fn drag_volume(&mut self, cx: &mut Ctx, lx: f32) -> Result<()> {
        let px = lx - (CX - 310.0);
        let v = ((px - 56.0) / (620.0 - 18.0 - 56.0 - 58.0)).clamp(0.0, 1.0);
        cx.out.push(Out::Volume(v));
        Ok(())
    }

    pub fn act(&mut self, cx: &mut Ctx, a: Act) -> Result<()> {
        match a {
            Act::IslandLeave => {
                if !self.hovering && !self.dragging && self.mode != Mode::Idle {
                    self.go(cx, Mode::Idle)?;
                } else if !self.hovering && self.mode == Mode::Idle {
                    if let Some(gl) = &self.glow {
                        gl.fade(cx.g, 0.0, 400)?;
                    }
                }
            }
            Act::Blink => {
                if !self.sleeping && cx.cfg.eyes && cx.cfg.mood_blink {
                    let g = cx.g;
                    for e in &self.eyes {
                        e.v.SetCenterPoint(v3(e.w / 2.0, e.h / 2.0, 0.0))?;
                        g.keys_v3(&e.v, "Scale", &[(0.0, v3(1.0, 1.0, 1.0)), (0.4, v3(1.0, 0.1, 1.0)), (1.0, v3(1.0, 1.0, 1.0))], 170)?;
                    }
                }
                cx.later(2000 + rand_ms(4000), Act::Blink);
            }
            Act::ClipFlashEnd => {
                self.copied = None;
                if self.mode == Mode::Open && self.tab == Tab::Clipboard {
                    self.redraw_open(cx)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ---------------- eyes ----------------

    /// Called about 30 times a second while the island is idle.
    pub fn follow(&mut self, cx: &mut Ctx, cursor: (f32, f32), idle_secs: f32) -> Result<()> {
        if !cx.cfg.eyes || self.mode != Mode::Idle {
            return Ok(());
        }
        let sleep_after = cx.cfg.sleep_after_min as f32 * 60.0;
        if cx.cfg.mood_sleepy && sleep_after > 0.0 && idle_secs > sleep_after && !self.sleeping {
            self.fall_asleep(cx)?;
        }
        if self.sleeping || !cx.cfg.follow_cursor {
            return Ok(());
        }
        let center = (cx.scr.dw() / 2.0, 27.0);
        let gx = ((cursor.0 - center.0) / 140.0).clamp(-1.0, 1.0) * 4.0;
        let gy = ((cursor.1 - center.1) / 220.0).clamp(-1.0, 1.0) * 2.6;
        if (gx - self.gaze.0).abs() < 0.15 && (gy - self.gaze.1).abs() < 0.15 {
            return Ok(());
        }
        self.gaze = (gx, gy);
        let (_, h) = idle_size(cx);
        let bw = self.eye_w * 2.0 + 12.0;
        // Updated 30 times a second: a steady glide that lasts a little longer
        // than one update joins the steps into one smooth movement.
        cx.g.anim(&self.eyes_box, "Offset", To::V3(v3(CX - bw / 2.0 + gx, TOP + h / 2.0 - self.eye_h / 2.0 + gy, 0.0)), Curve::Linear, 70)
    }

    fn fall_asleep(&mut self, cx: &Ctx) -> Result<()> {
        self.sleeping = true;
        for e in &self.eyes {
            e.v.SetCenterPoint(v3(e.w / 2.0, e.h / 2.0, 0.0))?;
            cx.g.anim(&e.v, "Scale", To::V3(v3(1.1, 0.22, 1.0)), Curve::Out, 600)?;
        }
        cx.g.anim(&self.zz, "Opacity", To::S(1.0), Curve::Out, 600)?;
        snore(cx.g, &self.zz)
    }

    pub fn wake(&mut self, cx: &Ctx) -> Result<()> {
        if !self.sleeping {
            return Ok(());
        }
        self.sleeping = false;
        for e in &self.eyes {
            cx.g.anim(&e.v, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 420)?;
        }
        cx.g.stop(&self.zz, "Offset");
        cx.g.anim(&self.zz, "Opacity", To::S(0.0), Curve::Out, 200)
    }

    // ---------------- data ----------------

    /// New music info arrived.
    pub fn on_media(&mut self, cx: &mut Ctx) -> Result<()> {
        let m = &cx.d.media;
        if m.art_id != self.art_id {
            self.art_id = m.art_id;
            let art = cx.d.art.clone();
            let accent = cx.t.accent;
            cx.g.redraw(&self.art_dot_surf, cx.s(), |ctx| match &art {
                Some(img) => cx.g.image(ctx, img, 0.0, 0.0, 18.0, 18.0, 6.0),
                None => cx.g.round_rect(ctx, 0.0, 0.0, 18.0, 18.0, 6.0, accent),
            })?;
        }
        let playing = m.playing && m.has;
        if self.mode == Mode::Idle {
            if playing != self.playing_shown {
                let (w, h) = idle_size(cx);
                self.panel.morph(cx.g, CX - w / 2.0, TOP, w, h, h / 2.0 * cx.t.round.min(1.0), Curve::Open, 594)?;
                if let Some(gl) = &self.glow {
                    gl.morph(cx.g, CX - w / 2.0, TOP, w, h, Curve::Open, 594)?;
                }
                self.place_idle_extras(cx)?;
                self.update_hit(cx);
            }
        } else if self.mode == Mode::Media {
            if !m.has {
                self.go(cx, Mode::Idle)?;
            } else {
                self.redraw_media(cx)?;
            }
        } else {
            self.redraw_open(cx)?;
        }
        self.tick(cx)
    }

    /// Once a second: moves the progress bars and keeps the clock right.
    pub fn tick(&mut self, cx: &mut Ctx) -> Result<()> {
        let m = &cx.d.media;
        let frac = if m.dur > 0.0 { (m.pos_now() / m.dur).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let ahead = if m.playing && m.dur > 0.0 { (1.0 / m.dur).min(1.0) as f32 } else { 0.0 };
        let target = (frac + ahead).min(1.0);
        let curve = if m.playing { Curve::Linear } else { Curve::Out };
        // Hover bar: 304 wide at x 58.
        cx.g.anim(&self.prog, "Size", To::V2(v2(304.0 * target, 4.0)), curve, 1000)?;
        // Open-panel bar.
        cx.g.anim(&self.open_prog, "Size", To::V2(v2(OPEN_BAR_W * target, 3.0)), curve, 1000)?;
        if self.mode == Mode::Media {
            self.redraw_media(cx)?;
        }
        if let Some(n) = cx.d.now {
            if n.minute != self.minute {
                self.minute = n.minute;
                if self.mode == Mode::Open {
                    self.redraw_open(cx)?;
                }
            }
        }
        Ok(())
    }

    /// Volume, stats or clipboard changed.
    pub fn refresh(&mut self, cx: &mut Ctx, what: Tab) -> Result<()> {
        if self.mode == Mode::Open && self.tab == what {
            self.redraw_open(cx)?;
        }
        Ok(())
    }

    // ---------------- drawing ----------------

    fn redraw_media(&mut self, cx: &mut Ctx) -> Result<()> {
        let g = cx.g;
        let m = cx.d.media.clone();
        let art = cx.d.art.clone();
        let t = cx.t;
        let mut targets = Vec::new();
        g.redraw(&self.media_surf, cx.s(), |ctx| {
            art_or_tile(g, ctx, art.as_ref(), 12.0, 12.0, 44.0, 12.0, t.accent)?;
            g.say(ctx, &m.title, 68.0, 15.0, 14.0, Weight::SemiBold, 210.0, t.text)?;
            g.say(ctx, &m.artist, 68.0, 35.0, 12.0, Weight::Regular, 210.0, t.dim)?;
            controls(g, ctx, 292.0, 34.0, m.playing, t, &mut targets)?;
            g.say(ctx, &data::mmss(m.pos_now()), 14.0, 67.0, 11.5, Weight::Regular, 40.0, t.dim)?;
            g.say_right(ctx, &data::mmss(m.dur), 406.0, 67.0, 11.5, Weight::Regular, t.dim)?;
            g.round_rect(ctx, 58.0, 72.0, 304.0, 4.0, 2.0, t.wash(0.16))
        })?;
        targets.push((Rect { x: 0.0, y: 0.0, w: 280.0, h: 60.0 }, Target::Open));
        self.targets = targets;
        self.prog.SetOffset(v3(CX - 210.0 + 58.0, TOP + 72.0, 0.0))?;
        Ok(())
    }

    fn redraw_open(&mut self, cx: &mut Ctx) -> Result<()> {
        let g = cx.g;
        let tabs = tabs_on(cx.cfg);
        if !tabs.is_empty() && !tabs.iter().any(|(t, _)| *t == self.tab) {
            self.tab = tabs[0].0;
        }
        let h = if tabs.is_empty() {
            98.0
        } else {
            match self.tab {
                Tab::Notifications => 274.0,
                Tab::Clipboard => 310.0,
                Tab::Sound => 246.0,
                Tab::Widgets => 276.0,
                Tab::Tray => 226.0,
            }
        };
        if self.open_surf.is_none() || (h - self.open_h).abs() > 0.5 {
            let surf = g.draw(620.0, h, cx.s(), |_| Ok(()))?;
            let b = g.c.CreateSurfaceBrushWithSurface(&surf)?;
            b.SetStretch(CompositionStretch::Fill)?;
            self.open.SetBrush(&b)?;
            self.open.SetSize(v2(620.0, h))?;
            self.open_surf = Some(surf);
        }
        self.open_h = h;
        let surf = self.open_surf.clone().unwrap();
        let t = cx.t;
        let d = cx.d;
        let tab = self.tab;
        let copied = self.copied;
        let mut targets = Vec::new();
        g.redraw(&surf, cx.s(), |ctx| {
            // Header: clock and date, the eyes, and what's playing.
            if let Some(n) = d.now {
                let clock = g.clock_text(&data::clock(&n), 34.0, Weight::SemiBold, 150.0)?;
                g.draw_text(ctx, &clock, 18.0, 18.0, t.text)?;
                let date = format!("{}, {} {}", &data::DAYS[n.weekday as usize][..3], n.day, &data::MONTHS[n.month as usize - 1][..3]);
                g.say(ctx, &date, 19.0, 60.0, 12.0, Weight::Regular, 150.0, t.dim)?;
            }
            for i in 0..2 {
                let ex = 184.0 + i as f32 * 13.0;
                draw_eye(g, ctx, ex, 41.0, 7.0, 10.0, t.text)?;
            }
            let (cx0, cw) = (240.0, 362.0);
            g.round_rect(ctx, cx0, 16.0, cw, 64.0, 18.0, t.wash(0.07))?;
            if d.media.has {
                art_or_tile(g, ctx, d.art.as_ref(), cx0 + 10.0, 26.0, 44.0, 11.0, t.accent)?;
                g.say(ctx, &d.media.title, cx0 + 66.0, 28.0, 13.5, Weight::SemiBold, 160.0, t.text)?;
                g.say(ctx, &d.media.artist, cx0 + 66.0, 47.0, 12.0, Weight::Regular, 160.0, t.dim)?;
                g.round_rect(ctx, cx0 + 66.0, 66.0, OPEN_BAR_W, 3.0, 1.5, t.wash(0.16))?;
                let mut tg = Vec::new();
                controls(g, ctx, cx0 + cw - 12.0 - 106.0, 48.0, d.media.playing, t, &mut tg)?;
                targets.extend(tg);
            } else {
                g.icon(ctx, "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0zM19 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z", cx0 + 18.0, 36.0, 22.0, 1.8, t.faint)?;
                g.say(ctx, "Nothing is playing", cx0 + 52.0, 39.0, 13.0, Weight::Medium, 260.0, t.dim)?;
            }

            if tabs.is_empty() {
                return Ok(());
            }
            // Tabs.
            let mut x = 18.0;
            for &(id, label) in &tabs {
                let lt = g.text(label, 12.5, Weight::Medium, 200.0)?;
                let w = lt.w + 26.0;
                let on = id == tab;
                if on {
                    g.round_rect(ctx, x, 92.0, w, 30.0, 15.0, t.wash(0.16))?;
                }
                g.draw_text(ctx, &lt, x + 13.0, 92.0 + (30.0 - lt.h) / 2.0, if on { t.text } else { t.dim })?;
                targets.push((Rect { x, y: 92.0, w, h: 30.0 }, Target::Tab(id)));
                x += w + 4.0;
            }

            // Tab content, from y = 134.
            let y0 = 134.0;
            match tab {
                Tab::Notifications => {
                    g.round_rect(ctx, 18.0, y0, 584.0, 118.0, 18.0, t.wash(0.05))?;
                    g.icon(ctx, BELL, 18.0 + 292.0 - 14.0, y0 + 22.0, 28.0, 1.8, t.faint)?;
                    g.say_center(ctx, "No notifications", 310.0, y0 + 60.0, 14.0, Weight::SemiBold, t.text)?;
                    g.say_center(ctx, "Notifications from your apps will show up here in a later update.", 310.0, y0 + 82.0, 12.0, Weight::Regular, t.dim)?;
                }
                Tab::Clipboard => {
                    if d.clips.is_empty() {
                        g.round_rect(ctx, 18.0, y0, 584.0, 150.0, 18.0, t.wash(0.05))?;
                        g.icon(ctx, COPY, 296.0, y0 + 36.0, 28.0, 1.8, t.faint)?;
                        g.say_center(ctx, "Copy some text and it shows up here.", 310.0, y0 + 80.0, 13.0, Weight::Medium, t.dim)?;
                    }
                    for (i, text) in d.clips.iter().take(3).enumerate() {
                        let y = y0 + i as f32 * 50.0;
                        let flash = copied == Some(i);
                        g.round_rect(ctx, 18.0, y, 584.0, 44.0, 14.0, if flash { t.accent.a(0.22) } else { t.wash(0.06) })?;
                        g.icon(ctx, COPY, 32.0, y + 13.0, 18.0, 1.8, t.dim)?;
                        let one_line: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
                        g.say(ctx, &one_line, 62.0, y + 13.0, 13.0, Weight::Regular, 460.0, t.text)?;
                        if flash {
                            g.say_right(ctx, "Copied", 588.0, y + 14.0, 12.0, Weight::SemiBold, t.accent)?;
                        }
                        targets.push((Rect { x: 18.0, y, w: 584.0, h: 44.0 }, Target::Clip(i)));
                    }
                    g.say(ctx, "Click an item to copy it again.", 20.0, y0 + 156.0, 12.0, Weight::Regular, 400.0, t.faint)?;
                }
                Tab::Sound => {
                    g.round_rect(ctx, 18.0, y0, 584.0, 88.0, 18.0, t.wash(0.06))?;
                    g.say(ctx, "Volume", 34.0, y0 + 14.0, 13.5, Weight::SemiBold, 200.0, t.text)?;
                    let pct = if d.muted { "Muted".to_string() } else { format!("{}%", (d.vol * 100.0).round()) };
                    g.say_right(ctx, &pct, 586.0, y0 + 14.0, 13.0, Weight::Medium, t.dim)?;
                    let icon = if d.muted { MUTED } else { SPEAKER };
                    g.icon(ctx, icon, 30.0, y0 + 46.0, 20.0, 1.8, t.text)?;
                    targets.push((Rect { x: 22.0, y: y0 + 38.0, w: 34.0, h: 36.0 }, Target::Mute));
                    let (sx, sw) = (56.0, 620.0 - 18.0 - 56.0 - 58.0);
                    g.round_rect(ctx, sx, y0 + 53.0, sw, 6.0, 3.0, t.wash(0.16))?;
                    let fill = if d.muted { 0.0 } else { d.vol };
                    g.round_rect(ctx, sx, y0 + 53.0, sw * fill, 6.0, 3.0, t.accent)?;
                    g.circle(ctx, sx + sw * fill, y0 + 56.0, 9.0, t.knob())?;
                    targets.push((Rect { x: sx - 10.0, y: y0 + 38.0, w: sw + 20.0, h: 36.0 }, Target::Volume));
                    g.say(ctx, "Drag to change the volume. Click the speaker to mute.", 20.0, y0 + 98.0, 12.0, Weight::Regular, 500.0, t.faint)?;
                }
                Tab::Widgets => {
                    let s = &d.stats;
                    let boxes: [(&str, f32, String); 3] = [
                        ("CPU", s.cpu, format!("{}%", s.cpu.round())),
                        ("Memory", s.ram, format!("{}%", s.ram.round())),
                        match s.batt {
                            Some(b) => ("Battery", b, format!("{}%", b.round())),
                            None => {
                                let used = if s.disk_total_gb > 0.0 { (1.0 - s.disk_free_gb / s.disk_total_gb) * 100.0 } else { 0.0 };
                                ("Storage", used, format!("{} GB free", s.disk_free_gb.round()))
                            }
                        },
                    ];
                    for (i, (label, pct, text)) in boxes.iter().enumerate() {
                        let x = 18.0 + i as f32 * 198.0;
                        g.round_rect(ctx, x, y0, 188.0, 122.0, 18.0, t.wash(0.06))?;
                        g.arc(ctx, x + 46.0, y0 + 61.0, 26.0, 0.0, 360.0, 6.0, t.wash(0.14))?;
                        g.arc(ctx, x + 46.0, y0 + 61.0, 26.0, 0.0, pct.clamp(0.0, 100.0) * 3.6, 6.0, t.accent)?;
                        g.say(ctx, label, x + 90.0, y0 + 42.0, 12.5, Weight::Medium, 96.0, t.dim)?;
                        g.say(ctx, text, x + 90.0, y0 + 60.0, 17.0, Weight::SemiBold, 96.0, t.text)?;
                    }
                }
                Tab::Tray => {
                    g.round_rect(ctx, 18.0, y0, 584.0, 72.0, 18.0, t.wash(0.05))?;
                    g.icon(ctx, TRAY, 34.0, y0 + 24.0, 24.0, 1.8, t.faint)?;
                    g.say(ctx, "Tray icons are coming in a later update.", 72.0, y0 + 18.0, 13.5, Weight::SemiBold, 400.0, t.text)?;
                    g.say(ctx, "For now, the tray menu is in Cooler Windows settings.", 72.0, y0 + 39.0, 12.0, Weight::Regular, 400.0, t.dim)?;
                    g.round_rect(ctx, 464.0, y0 + 20.0, 124.0, 32.0, 16.0, t.wash(0.14))?;
                    g.say_center(ctx, "Open settings", 526.0, y0 + 28.0, 12.5, Weight::SemiBold, t.text)?;
                    targets.push((Rect { x: 464.0, y: y0 + 20.0, w: 124.0, h: 32.0 }, Target::Settings));
                }
            }
            Ok(())
        })?;
        self.targets = targets;
        self.open_prog.SetOffset(v3(CX - 310.0 + 240.0 + 66.0, TOP + 66.0, 0.0))?;
        Ok(())
    }
}

const OPEN_BAR_W: f32 = 160.0;

fn idle_size(cx: &Ctx) -> (f32, f32) {
    let (w, h) = match cx.cfg.island_size.as_str() {
        "s" => (150.0, 30.0),
        "l" => (210.0, 40.0),
        _ => (172.0, 34.0),
    };
    // With a bow: a taller pill, so the bow never covers the smile.
    let (w, h) = if cx.cfg.has_bow_island() { (w + 6.0, h + 10.0) } else { (w, h) };
    let playing = cx.d.media.playing && cx.d.media.has;
    (if playing { w + 60.0 } else { w }, h)
}

fn make_eye(g: &Gfx, style: &str, w: f32, h: f32, scale: f32, ink: Rgba) -> Result<SpriteVisual> {
    match style {
        "happy" => {
            // Smiling eyes: little arcs.
            let (v, _) = g.painted(0.0, 0.0, w + 2.0, h, scale, |ctx| {
                let r = w / 2.0;
                g.arc(ctx, w / 2.0 + 1.0, h * 0.75, r, 270.0, 180.0, 2.6, ink)
            })?;
            Ok(v)
        }
        "pill" => {
            let v = g.fill(0.0, 0.0, w * 0.75, h * 1.1, ink)?;
            let (clip, _) = g.round_clip(w * 0.75, h * 1.1, w * 0.375)?;
            v.SetClip(&clip)?;
            Ok(v)
        }
        _ => {
            let v = g.fill(0.0, 0.0, w, h, ink)?;
            let e = g.c.CreateEllipseGeometry()?;
            e.SetCenter(v2(w / 2.0, h / 2.0))?;
            e.SetRadius(v2(w / 2.0, h / 2.0))?;
            v.SetClip(&g.c.CreateGeometricClipWithGeometry(&e)?)?;
            Ok(v)
        }
    }
}

fn draw_eye(g: &Gfx, ctx: &ID2D1DeviceContext, cx: f32, cy: f32, w: f32, h: f32, ink: Rgba) -> Result<()> {
    let b = g.brush(ctx, ink)?;
    unsafe {
        ctx.FillEllipse(
            &windows::Win32::Graphics::Direct2D::D2D1_ELLIPSE { point: v2(cx, cy), radiusX: w / 2.0, radiusY: h / 2.0 },
            &b,
        );
    }
    Ok(())
}

/// Album art if we have it, otherwise a warm tile with a note.
fn art_or_tile(g: &Gfx, ctx: &ID2D1DeviceContext, art: Option<&crate::gfx::Image>, x: f32, y: f32, size: f32, r: f32, accent: Rgba) -> Result<()> {
    match art {
        Some(img) => g.image(ctx, img, x, y, size, size, r),
        None => {
            g.round_rect(ctx, x, y, size, size, r, accent.a(0.85))?;
            g.icon(ctx, "M9 18V6l10-2v12M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0zM19 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z", x + size * 0.22, y + size * 0.22, size * 0.56, 2.0, Rgba::WHITE)
        }
    }
}

/// Previous / play-pause / next, starting at `x`, centered on `cy`.
fn controls(g: &Gfx, ctx: &ID2D1DeviceContext, x: f32, cy: f32, playing: bool, t: &crate::theme::Theme, targets: &mut Vec<(Rect, Target)>) -> Result<()> {
    g.icon_fill(ctx, PREV, x + 8.0, cy - 9.0, 18.0, t.text)?;
    targets.push((Rect { x, y: cy - 17.0, w: 34.0, h: 34.0 }, Target::Prev));
    let px = x + 38.0;
    g.circle(ctx, px + 19.0, cy, 19.0, t.wash(0.14))?;
    g.icon_fill(ctx, if playing { PAUSE } else { PLAY }, px + 10.0, cy - 9.0, 18.0, t.text)?;
    targets.push((Rect { x: px, y: cy - 19.0, w: 38.0, h: 38.0 }, Target::Play));
    let nx = px + 42.0;
    g.icon_fill(ctx, NEXT, nx + 8.0, cy - 9.0, 18.0, t.text)?;
    targets.push((Rect { x: nx, y: cy - 17.0, w: 34.0, h: 34.0 }, Target::Next));
    Ok(())
}

/// Equalizer bar: keeps bouncing while music plays.
fn bounce(g: &Gfx, b: &SpriteVisual, period: u32) -> Result<()> {
    let a = g.c.CreateVector3KeyFrameAnimation()?;
    let ease = g.c.CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))?;
    a.InsertKeyFrameWithEasingFunction(0.0, v3(1.0, 0.35, 1.0), &ease)?;
    a.InsertKeyFrameWithEasingFunction(0.5, v3(1.0, 1.0, 1.0), &ease)?;
    a.InsertKeyFrameWithEasingFunction(1.0, v3(1.0, 0.35, 1.0), &ease)?;
    a.SetDuration(crate::gfx::ms(period))?;
    a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
    b.StartAnimation(&windows::core::HSTRING::from("Scale"), &a)
}

/// The sleepy "z z" drifts up and down.
fn snore(g: &Gfx, v: &SpriteVisual) -> Result<()> {
    let o = v.Offset()?;
    let a = g.c.CreateVector3KeyFrameAnimation()?;
    let ease = g.c.CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))?;
    a.InsertKeyFrameWithEasingFunction(0.0, o, &ease)?;
    a.InsertKeyFrameWithEasingFunction(0.5, v3(o.X + 1.0, o.Y - 3.0, 0.0), &ease)?;
    a.InsertKeyFrameWithEasingFunction(1.0, o, &ease)?;
    a.SetDuration(crate::gfx::ms(2400))?;
    // A minute of snoring, then it rests (no work while you're away).
    a.SetIterationBehavior(AnimationIterationBehavior::Count)?;
    a.SetIterationCount(25)?;
    v.StartAnimation(&windows::core::HSTRING::from("Offset"), &a)
}

/// Random number of milliseconds below `max`.
pub fn rand_ms(max: u32) -> u32 {
    use std::cell::Cell;
    thread_local!(static SEED: Cell<u64> = Cell::new(0x9E37_79B9_7F4A_7C15 ^ std::process::id() as u64));
    SEED.with(|s| {
        let mut x = s.get() ^ (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as u64).unwrap_or(1));
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        s.set(x);
        (x % max.max(1) as u64) as u32
    })
}
