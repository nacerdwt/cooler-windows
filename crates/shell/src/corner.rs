//! The hidden corner square and the Control Center it opens.
//!
//! Point at the corner of the screen and a small square pops out. Click it and
//! the Control Center opens: time, Wi-Fi and battery at the top, quick tiles,
//! volume and what's playing.

use crate::ctx::{Act, Ctx, Out};
use crate::data::{self, MediaCmd};
use crate::gfx::{v3, Curve, Rgba, To, Weight};
use crate::panel::{Glow, Look, Panel};
use crate::wins::{Hit, Layer, Level};
use windows::core::Result;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::UI::Composition::*;

/// Wide enough for the Control Center (356) plus the glow fading out on its inner side.
const LW: f32 = 460.0;
/// Tall enough for the Control Center (with apps from the taskbar corner)
/// plus the glow fading out below it.
const LH: f32 = 820.0;
/// Apps from the taskbar corner: icons per row, cell size, most rows shown.
const TRAY_COLS: usize = 7;
const TRAY_CELL: f32 = 44.0;
const TRAY_ROWS: usize = 3;
const SQ: f32 = 46.0;
const M: f32 = 12.0;
const CCW: f32 = 356.0;
/// Tile height and gap in the Control Center.
const TH: f32 = 58.0;
const TGAP: f32 = 8.0;

const SLIDERS: &str = "M4 7h9M17 7h3M4 17h3M11 17h9M15 5v4M9 15v4";
const WIFI: &str = "M2.5 9a14 14 0 0 1 19 0M5.5 12.5a9.5 9.5 0 0 1 13 0M9 16a4.5 4.5 0 0 1 6 0M12 19.2h.01";
const ETHERNET: &str = "M4 4h16v11H4zM9 19h6M12 15v4";
const BT: &str = "M7 7l10 10-5 4V3l5 4L7 17";
const MOON: &str = "M20 14.5A8 8 0 0 1 9.5 4a8 8 0 1 0 10.5 10.5z";
const SUN: &str = "M12 4v2M12 18v2M4 12h2M18 12h2M6.3 6.3l1.4 1.4M16.3 16.3l1.4 1.4M6.3 17.7l1.4-1.4M16.3 7.7l1.4-1.4M12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6z";
const PLANE: &str = "M10.5 21l1.5-1v-5.5l8 2.5v-2l-8-5V5a1.5 1.5 0 0 0-3 0v5l-8 5v2l8-2.5V20l1.5 1z";
const LEAF: &str = "M3 8h15v8H3zM20 11v2M6 11h5";
const HOT: &str = "M12 13h.01M8.5 16.5a5 5 0 0 1 0-7M15.5 9.5a5 5 0 0 1 0 7M5.6 19.4a9 9 0 0 1 0-12.8M18.4 6.6a9 9 0 0 1 0 12.8";
const CAST: &str = "M3 5h13v10H3zM8 19h12V9";
const SHOT: &str = "M4 8V5h3M17 5h3v3M20 16v3h-3M7 19H4v-3M9 12h6M12 9v6";
const SPEAKER: &str = "M11 5L6 9H3v6h3l5 4zM15.5 9a4 4 0 0 1 0 6M18.5 6.5a8 8 0 0 1 0 11";
const MUTED: &str = "M11 5L6 9H3v6h3l5 4zM16 9l5 6M21 9l-5 6";
const GEAR: &str = "M12 8.5a3.5 3.5 0 1 0 0 7a3.5 3.5 0 0 0 0-7zM12 2.5v3M12 18.5v3M2.5 12h3M18.5 12h3M5.3 5.3l2.1 2.1M16.6 16.6l2.1 2.1M5.3 18.7l2.1-2.1M16.6 7.4l2.1-2.1";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Target {
    Square,
    Tile(usize),
    Volume,
    Mute,
    Prev,
    Play,
    Next,
    Settings,
    /// An app from the taskbar corner.
    Tray(usize),
}

struct Tile {
    id: &'static str,
    label: &'static str,
    icon: &'static str,
    span: u8,
    /// What a click does.
    open: &'static str,
}

const TILES: [Tile; 9] = [
    Tile { id: "wifi", label: "Wi-Fi", icon: WIFI, span: 2, open: "ms-settings:network" },
    Tile { id: "bluetooth", label: "Bluetooth", icon: BT, span: 2, open: "ms-settings:bluetooth" },
    Tile { id: "focus", label: "Focus", icon: MOON, span: 2, open: "" },
    Tile { id: "cast", label: "Cast", icon: CAST, span: 1, open: "ms-settings-connectabledevices:devicediscovery" },
    Tile { id: "screenshot", label: "Screenshot", icon: SHOT, span: 1, open: "ms-screenclip:" },
    Tile { id: "night", label: "Night light", icon: SUN, span: 2, open: "ms-settings:nightlight" },
    Tile { id: "airplane", label: "Airplane", icon: PLANE, span: 2, open: "ms-settings:network-airplanemode" },
    Tile { id: "saver", label: "Battery saver", icon: LEAF, span: 2, open: "ms-settings:batterysaver" },
    Tile { id: "hotspot", label: "Hotspot", icon: HOT, span: 2, open: "ms-settings:network-mobilehotspot" },
];

pub struct Corner {
    layer: Layer,
    pub hit_sq: Hit,
    pub hit_cc: Hit,
    square: Panel,
    sq_icon: SpriteVisual,
    cc: Panel,
    cc_glow: Option<Glow>,
    content: SpriteVisual,
    surf: CompositionDrawingSurface,
    targets: Vec<(Rect, Target)>,
    pub sq_shown: bool,
    pub open: bool,
    in_sq: bool,
    in_cc: bool,
    dragging: bool,
    /// Quiet island ("Focus" tile).
    pub quiet: bool,
    corner: String,
    net_name: String,
    minute: u16,
    /// The small dot that marks the corner ("Small dot" look).
    dot: Option<SpriteVisual>,
    /// Apps from the taskbar corner, read again each time it opens.
    tray: Vec<crate::tray::TrayApp>,
    show_tray: bool,
    /// Control Center height now, and where the layer sits on screen.
    cch: f32,
    lx: f32,
    ly: f32,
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

impl Corner {
    pub fn new(cx: &mut Ctx) -> Result<Corner> {
        let g = cx.g;
        let s = cx.s();
        let corner = cx.cfg.corner_pos.clone();
        let (lx, ly) = layer_pos(&corner, cx);
        let layer = Layer::new(g, cx.scr, lx, ly, LW, LH, Level::Top)?;
        let (sx, sy) = sq_pos(&corner);
        let mut square = Panel::new(g, s, &Look::glass(cx.t), sx, sy, SQ, SQ, 15.0 * cx.t.round)?;
        square.place(g, sx, sy, SQ, SQ, 15.0 * cx.t.round)?;
        square.root.SetCenterPoint(v3(SQ / 2.0, SQ / 2.0, 0.0))?;
        square.root.SetScale(v3(0.5, 0.5, 1.0))?;
        square.root.SetOpacity(0.0)?;
        let (sq_icon, _) = g.painted(13.0, 13.0, 20.0, 20.0, s, |ctx| g.icon(ctx, SLIDERS, 0.0, 0.0, 20.0, 1.9, cx.t.text))?;
        square.content.Children()?.InsertAtTop(&sq_icon)?;
        let show_tray = cx.cfg.cc_tray;
        let tray = if show_tray { crate::tray::running() } else { Vec::new() };
        let cch = cc_height(cx.cfg) + tray_height(tray.len());
        // Drawn tall enough for the most tray rows; the panel shows what fits.
        let max_h = cc_height(cx.cfg) + tray_height(TRAY_COLS * TRAY_ROWS);
        let (cx0, cy0) = cc_pos(&corner, cch);
        let cc_glow = if cx.cfg.glow_cc {
            let gl = Glow::new(g, cx.t, s, 28.0 * cx.t.round)?;
            gl.place(cx0, cy0, CCW, cch)?;
            layer.root.Children()?.InsertAtTop(&gl.sprite)?;
            Some(gl)
        } else {
            None
        };
        let mut cc = Panel::new(g, s, &Look::glass(cx.t), cx0, cy0, CCW, cch, 28.0 * cx.t.round)?;
        cc.place(g, cx0, cy0, CCW, cch, 28.0 * cx.t.round)?;
        cc.root.SetCenterPoint(v3(if corner.ends_with('r') { CCW } else { 0.0 }, if corner.starts_with('t') { 0.0 } else { cch }, 0.0))?;
        cc.root.SetOpacity(0.0)?;
        cc.root.SetScale(v3(0.85, 0.85, 1.0))?;
        let (content, surf) = g.painted(0.0, 0.0, CCW, max_h, s, |_| Ok(()))?;
        cc.content.Children()?.InsertAtTop(&content)?;
        layer.root.Children()?.InsertAtTop(&cc.root)?;
        layer.root.Children()?.InsertAtTop(&square.root)?;
        // "Small dot": a quiet mark where the corner is, always visible.
        let dot = if cx.cfg.square_look == "dot" {
            let (dx, dy) = dot_pos(&corner);
            let d = g.fill(dx, dy, 8.0, 8.0, cx.t.accent.a(0.9))?;
            let e = g.c.CreateEllipseGeometry()?;
            e.SetCenter(crate::gfx::v2(4.0, 4.0))?;
            e.SetRadius(crate::gfx::v2(4.0, 4.0))?;
            d.SetClip(&g.c.CreateGeometricClipWithGeometry(&e)?)?;
            layer.root.Children()?.InsertAtTop(&d)?;
            Some(d)
        } else {
            None
        };
        let hit_sq = Hit::new(cx.scr, lx + sx - 6.0, ly + sy - 6.0, SQ + 12.0, SQ + 12.0, false)?;
        let hit_cc = Hit::new(cx.scr, lx + cx0, ly + cy0, CCW, cch, false)?;
        Ok(Corner {
            layer,
            hit_sq,
            hit_cc,
            square,
            sq_icon,
            cc,
            cc_glow,
            content,
            surf,
            targets: Vec::new(),
            sq_shown: false,
            open: false,
            in_sq: false,
            in_cc: false,
            dragging: false,
            quiet: false,
            corner,
            net_name: String::new(),
            minute: 99,
            dot,
            tray,
            show_tray,
            cch,
            lx,
            ly,
        })
    }

    pub fn hwnds(&self) -> Vec<windows::Win32::Foundation::HWND> {
        vec![self.layer.hwnd, self.hit_sq.hwnd, self.hit_cc.hwnd]
    }

    pub fn show(&mut self, cx: &Ctx, on: bool) {
        self.layer.show(on);
        if !on {
            let (x, y, w, h) = (self.hit_sq.x, self.hit_sq.y, self.hit_sq.w, self.hit_sq.h);
            self.hit_sq.set(cx.scr, x, y, w, h, false);
            let (x, y, w, h) = (self.hit_cc.x, self.hit_cc.y, self.hit_cc.w, self.hit_cc.h);
            self.hit_cc.set(cx.scr, x, y, w, h, false);
        }
    }

    /// Called about 20 times a second with the cursor position.
    pub fn poll(&mut self, cx: &mut Ctx, cur: (f32, f32)) -> Result<()> {
        if self.sq_shown || self.open {
            return Ok(());
        }
        let (w, h) = (cx.scr.dw(), cx.scr.dh());
        // The dot gives a slightly bigger target than the bare corner.
        let reach = if self.dot.is_some() { 16.0 } else { 2.5 };
        let near = |v: f32, edge: f32| (v - edge).abs() <= reach;
        let hot = match self.corner.as_str() {
            "tl" => near(cur.0, 0.0) && near(cur.1, 0.0),
            "bl" => near(cur.0, 0.0) && near(cur.1, h - 1.0),
            "br" => near(cur.0, w - 1.0) && near(cur.1, h - 1.0),
            _ => near(cur.0, w - 1.0) && near(cur.1, 0.0),
        };
        if hot {
            self.show_square(cx, true)?;
            // Hide again unless the mouse moves onto it.
            cx.later(1400, Act::CornerHide);
        }
        Ok(())
    }

    fn show_square(&mut self, cx: &mut Ctx, on: bool) -> Result<()> {
        if on == self.sq_shown {
            return Ok(());
        }
        self.sq_shown = on;
        let g = cx.g;
        if let Some(d) = &self.dot {
            g.anim(d, "Opacity", To::S(if on { 0.0 } else { 1.0 }), Curve::Out, 200)?;
        }
        if on {
            g.anim(&self.square.root, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 500)?;
            g.anim(&self.square.root, "Opacity", To::S(1.0), Curve::Out, 180)?;
        } else {
            g.anim(&self.square.root, "Scale", To::V3(v3(0.5, 0.5, 1.0)), Curve::Close, 260)?;
            g.anim_delay(&self.square.root, "Opacity", To::S(0.0), Curve::Out, 200, 50)?;
        }
        let (x, y, w, h) = (self.hit_sq.x, self.hit_sq.y, self.hit_sq.w, self.hit_sq.h);
        self.hit_sq.set(cx.scr, x, y, w, h, on);
        Ok(())
    }

    fn set_open(&mut self, cx: &mut Ctx, on: bool) -> Result<()> {
        if on == self.open {
            return Ok(());
        }
        self.open = on;
        let g = cx.g;
        if on {
            self.net_name = network_name();
            if self.show_tray {
                // Apps may have started or quit since last time.
                self.tray = crate::tray::running();
                let base = cc_height(cx.cfg);
                self.resize(cx, base + tray_height(self.tray.len()))?;
            }
            self.redraw(cx)?;
            g.anim(&self.cc.root, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 500)?;
            g.anim(&self.cc.root, "Opacity", To::S(1.0), Curve::Out, 160)?;
            if let Some(gl) = &self.cc_glow {
                gl.fade(g, 0.8, 420)?;
            }
            g.anim(&self.sq_icon, "Opacity", To::S(0.6), Curve::Out, 200)?;
        } else {
            g.anim(&self.cc.root, "Scale", To::V3(v3(0.9, 0.9, 1.0)), Curve::Close, 260)?;
            g.anim(&self.cc.root, "Opacity", To::S(0.0), Curve::Out, 200)?;
            if let Some(gl) = &self.cc_glow {
                gl.fade(g, 0.0, 300)?;
            }
            g.anim(&self.sq_icon, "Opacity", To::S(1.0), Curve::Out, 200)?;
        }
        let (x, y, w, h) = (self.hit_cc.x, self.hit_cc.y, self.hit_cc.w, self.hit_cc.h);
        self.hit_cc.set(cx.scr, x, y, w, h, on);
        Ok(())
    }

    /// New height while it's closed (so you never see it jump).
    fn resize(&mut self, cx: &Ctx, cch: f32) -> Result<()> {
        if (cch - self.cch).abs() < 0.5 {
            return Ok(());
        }
        self.cch = cch;
        let g = cx.g;
        let (x0, y0) = cc_pos(&self.corner, cch);
        self.cc.place(g, x0, y0, CCW, cch, 28.0 * cx.t.round)?;
        self.cc.root.SetCenterPoint(v3(if self.corner.ends_with('r') { CCW } else { 0.0 }, if self.corner.starts_with('t') { 0.0 } else { cch }, 0.0))?;
        if let Some(gl) = &self.cc_glow {
            gl.place(x0, y0, CCW, cch)?;
        }
        let shown = self.hit_cc.shown;
        self.hit_cc.set(cx.scr, self.lx + x0, self.ly + y0, CCW, cch, shown);
        Ok(())
    }

    pub fn owns(&self, hwnd: windows::Win32::Foundation::HWND) -> bool {
        hwnd == self.hit_sq.hwnd || hwnd == self.hit_cc.hwnd
    }

    pub fn mouse(&mut self, cx: &mut Ctx, hwnd: windows::Win32::Foundation::HWND, ev: crate::app::Ev) -> Result<()> {
        use crate::app::Ev;
        let on_sq = hwnd == self.hit_sq.hwnd;
        match ev {
            Ev::Move(x, _) => {
                if on_sq && !self.in_sq {
                    self.in_sq = true;
                    self.hit_sq.track_leave();
                }
                if !on_sq && !self.in_cc {
                    self.in_cc = true;
                    self.hit_cc.track_leave();
                }
                if self.dragging {
                    self.drag_volume(cx, x)?;
                }
            }
            Ev::Leave => {
                if on_sq {
                    self.in_sq = false;
                } else {
                    self.in_cc = false;
                }
                if !self.dragging {
                    cx.later(if self.open { 700 } else { 500 }, Act::CornerHide);
                }
            }
            Ev::Down(x, y) => {
                if !on_sq {
                    if let Some(Target::Volume) = self.target(x, y) {
                        self.dragging = true;
                        unsafe {
                            SetCapture(self.hit_cc.hwnd);
                        }
                        self.drag_volume(cx, x)?;
                    }
                }
            }
            Ev::Up(x, y) => {
                if self.dragging {
                    self.dragging = false;
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    if !self.in_cc {
                        cx.later(700, Act::CornerHide);
                    }
                    return Ok(());
                }
                if on_sq {
                    let open = !self.open;
                    self.set_open(cx, open)?;
                    return Ok(());
                }
                match self.target(x, y) {
                    Some(Target::Tile(i)) => {
                        let t = &TILES[i];
                        if t.label == "Focus" {
                            self.quiet = !self.quiet;
                            self.redraw(cx)?;
                        } else {
                            cx.out.push(Out::Run(t.open.to_string()));
                            self.set_open(cx, false)?;
                        }
                    }
                    Some(Target::Mute) => cx.out.push(Out::Mute),
                    Some(Target::Prev) => cx.out.push(Out::Media(MediaCmd::Prev)),
                    Some(Target::Play) => cx.out.push(Out::Media(MediaCmd::PlayPause)),
                    Some(Target::Next) => cx.out.push(Out::Media(MediaCmd::Next)),
                    Some(Target::Settings) => {
                        cx.out.push(Out::Settings);
                        self.set_open(cx, false)?;
                    }
                    Some(Target::Tray(i)) => {
                        if let Some(app) = self.tray.get(i) {
                            cx.out.push(Out::Run(app.open()));
                        }
                        self.set_open(cx, false)?;
                    }
                    _ => {}
                }
            }
            Ev::Enter => {}
        }
        Ok(())
    }

    fn target(&self, x: f32, y: f32) -> Option<Target> {
        self.targets.iter().find(|(r, _)| r.has(x, y)).map(|(_, t)| *t)
    }

    fn drag_volume(&mut self, cx: &mut Ctx, x: f32) -> Result<()> {
        let (sx, sw) = slider();
        cx.out.push(Out::Volume(((x - sx) / sw).clamp(0.0, 1.0)));
        Ok(())
    }

    pub fn act(&mut self, cx: &mut Ctx, a: Act) -> Result<()> {
        if a == Act::CornerHide && !self.in_sq && !self.in_cc && !self.dragging {
            self.set_open(cx, false)?;
            self.show_square(cx, false)?;
        }
        Ok(())
    }

    /// Data changed (volume, music, battery, clock).
    pub fn refresh(&mut self, cx: &mut Ctx, minute_tick: bool) -> Result<()> {
        if minute_tick {
            if let Some(n) = cx.d.now {
                if n.minute == self.minute {
                    return Ok(());
                }
                self.minute = n.minute;
            }
        }
        if self.open {
            self.redraw(cx)?;
        }
        Ok(())
    }

    fn redraw(&mut self, cx: &mut Ctx) -> Result<()> {
        let g = cx.g;
        let t = cx.t;
        let d = cx.d;
        let quiet = self.quiet;
        let net = self.net_name.clone();
        let mut targets = vec![(Rect { x: 0.0, y: 0.0, w: 0.0, h: 0.0 }, Target::Square)];
        let header = &cx.cfg.header;
        let tray = &self.tray;
        let show = |id: &str| header.iter().any(|h| h == id);
        let tiles_on: Vec<usize> = (0..TILES.len()).filter(|i| cx.cfg.tiles.iter().any(|x| x == TILES[*i].id)).collect();
        let rows = tile_rows(&tiles_on);
        g.redraw(&self.surf, cx.s(), |ctx| {
            // Header.
            if let Some(n) = d.now {
                let mut hx = 20.0;
                if show("time") {
                    let c = g.clock_text(&data::clock(&n), 22.0, Weight::SemiBold, 120.0)?;
                    g.draw_text(ctx, &c, hx, 16.0, t.text)?;
                    hx += c.w + 10.0;
                }
                if show("date") {
                    let date = format!("{}, {} {}", &data::DAYS[n.weekday as usize][..3], n.day, &data::MONTHS[n.month as usize - 1][..3]);
                    g.say(ctx, &date, hx, 24.0, 12.5, Weight::Regular, 140.0, t.dim)?;
                }
            }
            let mut x = CCW - 20.0;
            if show("battery") {
                if let Some(b) = d.stats.batt {
                    let w = g.say_right(ctx, &format!("{}%", b.round()), x, 24.0, 12.0, Weight::Medium, t.text)?;
                    x -= w + 6.0;
                    battery_icon(g, ctx, x - 22.0, 25.0, b, d.stats.charging, t.text)?;
                    x -= 30.0;
                }
            }
            if show("wifi") {
                g.icon(ctx, if net == "Ethernet" { ETHERNET } else { WIFI }, x - 18.0, 21.0, 18.0, 1.8, if net.is_empty() { t.faint } else { t.text })?;
                x -= 26.0;
            }
            if show("settings") {
                g.icon(ctx, GEAR, x - 18.0, 21.0, 18.0, 1.8, t.dim)?;
                targets.push((Rect { x: x - 22.0, y: 14.0, w: 26.0, h: 30.0 }, Target::Settings));
            }

            // Tiles: 4 columns.
            let (gx, gy, gap) = (12.0, 60.0, TGAP);
            let col = (CCW - 24.0 - gap * 3.0) / 4.0;
            let th = TH;
            let (mut c, mut r) = (0u8, 0u8);
            for &i in &tiles_on {
                let tile = &TILES[i];
                if c + tile.span > 4 {
                    c = 0;
                    r += 1;
                }
                let x = gx + c as f32 * (col + gap);
                let y = gy + r as f32 * (th + gap);
                let w = col * tile.span as f32 + gap * (tile.span - 1) as f32;
                let on = tile.label == "Focus" && quiet;
                g.round_rect(ctx, x, y, w, th, 18.0 * t.round, if on { t.tile_on } else { t.tile })?;
                if tile.span == 2 {
                    g.circle(ctx, x + 27.0, y + th / 2.0, 16.0, if on && t.light { t.pastel(0.6) } else if on { Rgba::WHITE } else { t.wash(0.14) })?;
                    g.icon(ctx, tile.icon, x + 18.0, y + th / 2.0 - 9.0, 18.0, 1.8, if on && !t.light { t.accent } else { t.text })?;
                    g.say(ctx, tile.label, x + 52.0, y + 12.0, 13.0, Weight::SemiBold, w - 60.0, t.text)?;
                    let sub = match tile.label {
                        "Wi-Fi" => if net.is_empty() { "Not connected".to_string() } else { net.clone() },
                        "Focus" => if quiet { "Quiet island".into() } else { "Off".into() },
                        _ => "Settings".into(),
                    };
                    g.say(ctx, &sub, x + 52.0, y + 31.0, 11.5, Weight::Regular, w - 60.0, t.dim)?;
                } else {
                    g.icon(ctx, tile.icon, x + w / 2.0 - 10.0, y + th / 2.0 - 10.0, 20.0, 1.8, t.text)?;
                }
                targets.push((Rect { x, y, w, h: th }, Target::Tile(i)));
                c += tile.span;
            }

            // Volume.
            let vy = gy + rows as f32 * (th + gap) + 6.0;
            g.round_rect(ctx, 12.0, vy, CCW - 24.0, 52.0, 18.0 * t.round, t.tile)?;
            g.icon(ctx, if d.muted { MUTED } else { SPEAKER }, 24.0, vy + 16.0, 20.0, 1.8, t.text)?;
            targets.push((Rect { x: 16.0, y: vy + 8.0, w: 34.0, h: 36.0 }, Target::Mute));
            let (sx, sw) = slider();
            g.round_rect(ctx, sx, vy + 23.0, sw, 6.0, 3.0, t.wash(0.16))?;
            let fill = if d.muted { 0.0 } else { d.vol };
            g.round_rect(ctx, sx, vy + 23.0, sw * fill, 6.0, 3.0, t.accent)?;
            g.circle(ctx, sx + sw * fill, vy + 26.0, 9.0, t.knob())?;
            targets.push((Rect { x: sx - 10.0, y: vy + 6.0, w: sw + 20.0, h: 40.0 }, Target::Volume));
            g.say_right(ctx, &format!("{}%", (d.vol * 100.0).round()), CCW - 22.0, vy + 18.0, 12.0, Weight::Medium, t.dim)?;

            // What's playing.
            let my = vy + 62.0;
            g.round_rect(ctx, 12.0, my, CCW - 24.0, 70.0, 18.0 * t.round, t.tile)?;
            if d.media.has {
                match &d.art {
                    Some(img) => g.image(ctx, img, 24.0, my + 12.0, 46.0, 46.0, 11.0)?,
                    None => g.round_rect(ctx, 24.0, my + 12.0, 46.0, 46.0, 11.0, t.accent.a(0.85))?,
                }
                g.say(ctx, &d.media.title, 82.0, my + 16.0, 13.5, Weight::SemiBold, 140.0, t.text)?;
                g.say(ctx, &d.media.artist, 82.0, my + 36.0, 12.0, Weight::Regular, 140.0, t.dim)?;
                let bx = CCW - 24.0 - 104.0;
                let cy = my + 35.0;
                g.icon_fill(ctx, "M6 5h2v14H6zM20 5v14L9 12z", bx + 6.0, cy - 8.0, 16.0, t.text)?;
                targets.push((Rect { x: bx, y: cy - 16.0, w: 30.0, h: 32.0 }, Target::Prev));
                g.circle(ctx, bx + 52.0, cy, 17.0, t.wash(0.14))?;
                g.icon_fill(ctx, if d.media.playing { "M6 5h4v14H6zM14 5h4v14h-4z" } else { "M7 4.5v15l13-7.5z" }, bx + 44.0, cy - 8.0, 16.0, t.text)?;
                targets.push((Rect { x: bx + 34.0, y: cy - 17.0, w: 36.0, h: 34.0 }, Target::Play));
                g.icon_fill(ctx, "M16 5h2v14h-2zM4 5v14l11-7z", bx + 80.0, cy - 8.0, 16.0, t.text)?;
                targets.push((Rect { x: bx + 74.0, y: cy - 16.0, w: 30.0, h: 32.0 }, Target::Next));
            } else {
                g.say(ctx, "Nothing is playing", 26.0, my + 26.0, 13.0, Weight::Medium, 260.0, t.dim)?;
            }

            // Apps from the taskbar corner (the hidden icons).
            if !tray.is_empty() {
                let ty = my + 80.0;
                let rows = tray.len().div_ceil(TRAY_COLS).min(TRAY_ROWS);
                g.round_rect(ctx, 12.0, ty, CCW - 24.0, 34.0 + rows as f32 * TRAY_CELL + 6.0, 18.0 * t.round, t.tile)?;
                g.say(ctx, "Running in the background", 26.0, ty + 12.0, 12.0, Weight::Medium, 260.0, t.dim)?;
                let left = 12.0 + (CCW - 24.0 - TRAY_COLS as f32 * TRAY_CELL) / 2.0;
                for (i, app) in tray.iter().take(TRAY_COLS * TRAY_ROWS).enumerate() {
                    let (c, r) = ((i % TRAY_COLS) as f32, (i / TRAY_COLS) as f32);
                    let (x, y) = (left + c * TRAY_CELL + 7.0, ty + 34.0 + r * TRAY_CELL + 4.0);
                    match &app.icon {
                        Some(img) => g.image(ctx, img, x, y, 30.0, 30.0, 7.0)?,
                        None => {
                            g.round_rect(ctx, x, y, 30.0, 30.0, 8.0, t.tile_on)?;
                            let first: String = app.name.chars().take(1).collect();
                            g.say_center(ctx, &first, x + 15.0, y + 7.0, 13.0, Weight::SemiBold, t.text)?;
                        }
                    }
                    targets.push((Rect { x: x - 6.0, y: y - 6.0, w: 42.0, h: 42.0 }, Target::Tray(i)));
                }
            }
            Ok(())
        })?;
        self.targets = targets;
        Ok(())
    }
}

fn slider() -> (f32, f32) {
    (58.0, CCW - 58.0 - 64.0)
}

fn battery_icon(g: &crate::gfx::Gfx, ctx: &ID2D1DeviceContext, x: f32, y: f32, pct: f32, charging: bool, ink: Rgba) -> Result<()> {
    g.round_stroke(ctx, x, y, 19.0, 10.0, 3.0, 1.3, ink.a(0.8))?;
    g.round_rect(ctx, x + 19.8, y + 3.0, 1.6, 4.0, 0.8, ink.a(0.8))?;
    let c = if charging { Rgba::hex("#8be38f") } else if pct < 20.0 { Rgba::hex("#ff6b6b") } else { ink };
    g.round_rect(ctx, x + 2.0, y + 2.0, 15.0 * pct.clamp(0.0, 100.0) / 100.0, 6.0, 1.5, c)
}

fn layer_pos(corner: &str, cx: &Ctx) -> (f32, f32) {
    let (w, h) = (cx.scr.dw(), cx.scr.dh());
    match corner {
        "tl" => (0.0, 0.0),
        "bl" => (0.0, h - LH),
        "br" => (w - LW, h - LH),
        _ => (w - LW, 0.0),
    }
}

/// The square inside the layer.
fn sq_pos(corner: &str) -> (f32, f32) {
    match corner {
        "tl" => (M, M),
        "bl" => (M, LH - M - SQ),
        "br" => (LW - M - SQ, LH - M - SQ),
        _ => (LW - M - SQ, M),
    }
}

/// The Control Center inside the layer.
fn cc_pos(corner: &str, cch: f32) -> (f32, f32) {
    match corner {
        "tl" => (M, M + SQ + 10.0),
        "bl" => (M, LH - M - SQ - 10.0 - cch),
        "br" => (LW - M - CCW, LH - M - SQ - 10.0 - cch),
        _ => (LW - M - CCW, M + SQ + 10.0),
    }
}

/// The "Small dot" mark, right in the corner.
fn dot_pos(corner: &str) -> (f32, f32) {
    match corner {
        "tl" => (5.0, 5.0),
        "bl" => (5.0, LH - 13.0),
        "br" => (LW - 13.0, LH - 13.0),
        _ => (LW - 13.0, 5.0),
    }
}

/// Rows the tiles take: wide tiles use 2 of the 4 columns.
fn tile_rows(on: &[usize]) -> u8 {
    let (mut c, mut r) = (0u8, 0u8);
    for &i in on {
        let span = TILES[i].span;
        if c + span > 4 {
            c = 0;
            r += 1;
        }
        c += span;
    }
    if c > 0 {
        r + 1
    } else {
        r
    }
}

/// The "Running in the background" box for `n` apps (none: no box).
fn tray_height(n: usize) -> f32 {
    if n == 0 {
        return 0.0;
    }
    let rows = n.div_ceil(TRAY_COLS).min(TRAY_ROWS);
    10.0 + 34.0 + rows as f32 * TRAY_CELL + 6.0
}

/// Header, tiles, volume and music: 470 with every tile on.
fn cc_height(cfg: &crate::config::ShellConfig) -> f32 {
    let on: Vec<usize> = (0..TILES.len()).filter(|i| cfg.tiles.iter().any(|x| x == TILES[*i].id)).collect();
    60.0 + tile_rows(&on) as f32 * (TH + TGAP) + 6.0 + 62.0 + 70.0 + 8.0
}

/// The name of the network you're on (Wi-Fi name, or "Ethernet").
fn network_name() -> String {
    use windows::Networking::Connectivity::NetworkInformation;
    let Ok(p) = NetworkInformation::GetInternetConnectionProfile() else { return String::new() };
    if p.IsWlanConnectionProfile().unwrap_or(false) {
        return p.ProfileName().map(|n| n.to_string()).unwrap_or_default();
    }
    if p.IsWwanConnectionProfile().unwrap_or(false) {
        return "Mobile".into();
    }
    "Ethernet".into()
}
