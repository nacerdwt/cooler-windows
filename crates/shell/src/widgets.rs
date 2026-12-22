//! Desktop widgets: a big clock, then glass cards for CPU and memory,
//! battery, calendar, network and storage. They sit on the wallpaper, under
//! your windows. Drag any of them to move it; the spot is remembered.

use crate::ctx::{Ctx, Out};
use crate::data;
use crate::gfx::{v3, Curve, Rgba, To, Weight};
use crate::panel::{Look, Panel};
use crate::wins::{self, Hit, Layer, Level};
use cw_core::widgets::{bows_full, cells, place, ring_radius, ring_text, fits_ring, shared_size, week, Rect, LABEL};
use windows::core::{Interface, Result};
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::UI::Composition::*;

/// Moving less than this is a click, not a drag.
const DRAG_START: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Sys,
    Batt,
    Uptime,
    Cal,
    Net,
    Storage,
    /// One of your own widgets (index into the template's list).
    Custom(usize),
}

struct Card {
    kind: Kind,
    _panel: Option<Panel>,
    surf: CompositionDrawingSurface,
    w: f32,
    h: f32,
}

/// Anything you can drag: the clock or a card.
struct Mover {
    id: String,
    visual: Visual,
    /// The grab area; none while widgets are locked (clicks go through).
    hit: Option<Hit>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

struct Drag {
    i: usize,
    from_cursor: (f32, f32),
    from: (f32, f32),
    moved: bool,
}

pub struct Widgets {
    layer: Layer,
    clock: Option<(SpriteVisual, CompositionDrawingSurface)>,
    cards: Vec<Card>,
    movers: Vec<Mover>,
    drag: Option<Drag>,
    minute: u16,
}

impl Widgets {
    pub fn new(cx: &mut Ctx) -> Result<Widgets> {
        let g = cx.g;
        let s = cx.s();
        let (dw, dh) = (cx.scr.dw(), cx.scr.dh());
        // The whole screen, so a widget can go anywhere you drag it.
        let layer = Layer::new(g, cx.scr, 0.0, 0.0, dw, dh, Level::Desktop)?;
        let mut movers = Vec::new();
        let mut clock = None;
        let mut cards = Vec::new();
        for (name, r) in place(cx.cfg, dw, dh) {
            let Rect { x, y, w, h } = r;
            if name == "clock" {
                let (v, surf) = g.painted(x, y, w, h, s, |_| Ok(()))?;
                layer.root.Children()?.InsertAtTop(&v)?;
                let hit = if cx.cfg.widgets_locked { None } else { Some(Hit::at(cx.scr, x, y, w, h, true, Level::Desktop)?) };
                movers.push(Mover { id: name, visual: v.cast()?, hit, x, y, w, h });
                clock = Some((v, surf));
                continue;
            }
            let kind = match name.as_str() {
                "sys" => Kind::Sys,
                "batt" if cx.d.stats.batt.is_some() => Kind::Batt,
                "batt" => Kind::Uptime,
                "cal" => Kind::Cal,
                "net" => Kind::Net,
                "storage" => Kind::Storage,
                id => match cx.cfg.custom.iter().position(|c| c.id == id) {
                    Some(i) => Kind::Custom(i),
                    None => continue,
                },
            };
            let bg = match kind {
                Kind::Custom(i) => cx.cfg.custom[i].bg.as_str(),
                _ => "glass",
            };
            let mut look = Look::glass(cx.t);
            if bg == "solid" {
                // Same color as the rest, but opaque and without the blur.
                look.blur = false;
                look.tint = cx.t.panel.a(1.0);
            }
            if cx.cfg.glow_widgets {
                look.edge = Some(cx.t.accent.a(0.5));
            }
            let (card, visual) = if bg == "none" {
                // Just the numbers, straight on the wallpaper.
                let (content, surf) = g.painted(x, y, w, h, s, |_| Ok(()))?;
                layer.root.Children()?.InsertAtTop(&content)?;
                let v: Visual = content.cast()?;
                (Card { kind, _panel: None, surf, w, h }, v)
            } else {
                let mut panel = Panel::new(g, s, &look, x, y, w, h, 28.0 * cx.t.round)?;
                panel.place(g, x, y, w, h, 28.0 * cx.t.round)?;
                let (content, surf) = g.painted(0.0, 0.0, w, h, s, |_| Ok(()))?;
                panel.content.Children()?.InsertAtTop(&content)?;
                layer.root.Children()?.InsertAtTop(&panel.root)?;
                let v: Visual = panel.root.cast()?;
                (Card { kind, _panel: Some(panel), surf, w, h }, v)
            };
            let hit = if cx.cfg.widgets_locked { None } else { Some(Hit::at(cx.scr, x, y, w, h, true, Level::Desktop)?) };
            movers.push(Mover { id: name.clone(), visual, hit, x, y, w, h });
            cards.push(card);
        }
        let mut wd = Widgets { layer, clock, cards, movers, drag: None, minute: 99 };
        wd.redraw_all(cx)?;
        Ok(wd)
    }

    /// The widgets on screen, by id.
    pub fn ids(&self) -> Vec<String> {
        self.movers.iter().map(|m| m.id.clone()).collect()
    }

    /// Widgets that weren't there before grow in softly.
    pub fn greet(&self, cx: &Ctx, before: &[String]) -> Result<()> {
        for m in self.movers.iter().filter(|m| !before.contains(&m.id)) {
            m.visual.SetCenterPoint(v3(m.w / 2.0, m.h / 2.0, 0.0))?;
            m.visual.SetScale(v3(0.92, 0.92, 1.0))?;
            m.visual.SetOpacity(0.0)?;
            cx.g.anim(&m.visual, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 420)?;
            cx.g.anim(&m.visual, "Opacity", To::S(1.0), Curve::Out, 220)?;
        }
        Ok(())
    }

    /// Replaced by a new set: the widgets it still has disappear at once
    /// (the new set shows them), the others fade away.
    pub fn retire(&mut self, cx: &Ctx, staying: &[String]) -> Result<()> {
        for m in &mut self.movers {
            m.hit = None;
            if staying.contains(&m.id) {
                cx.g.stop(&m.visual, "Opacity");
                m.visual.SetOpacity(0.0)?;
            } else {
                m.visual.SetCenterPoint(v3(m.w / 2.0, m.h / 2.0, 0.0))?;
                cx.g.anim(&m.visual, "Scale", To::V3(v3(0.92, 0.92, 1.0)), Curve::Close, 220)?;
                cx.g.anim(&m.visual, "Opacity", To::S(0.0), Curve::Out, 200)?;
            }
        }
        Ok(())
    }

    pub fn hwnds(&self) -> Vec<HWND> {
        let mut v = vec![self.layer.hwnd];
        v.extend(self.movers.iter().filter_map(|m| m.hit.as_ref().map(|h| h.hwnd)));
        v
    }

    pub fn owns(&self, hwnd: HWND) -> bool {
        self.movers.iter().any(|m| m.hit.as_ref().map(|h| h.hwnd) == Some(hwnd))
    }

    pub fn show(&mut self, scr: &wins::Screen, on: bool) {
        self.layer.show(on);
        for hit in self.movers.iter_mut().filter_map(|m| m.hit.as_mut()) {
            let (x, y, w, h) = (hit.x, hit.y, hit.w, hit.h);
            hit.set(scr, x, y, w, h, on);
        }
    }

    pub fn keep_down(&self) {
        self.layer.to_bottom();
        for hit in self.movers.iter().filter_map(|m| m.hit.as_ref()) {
            hit.keep_down();
        }
    }

    // ---------------- dragging ----------------

    pub fn mouse(&mut self, cx: &mut Ctx, hwnd: HWND, ev: crate::app::Ev) -> Result<()> {
        use crate::app::Ev;
        let g = cx.g;
        match ev {
            Ev::Down(_, _) => {
                let Some(i) = self.movers.iter().position(|m| m.hit.as_ref().map(|h| h.hwnd) == Some(hwnd)) else { return Ok(()) };
                unsafe {
                    SetCapture(hwnd);
                }
                let m = &self.movers[i];
                g.stop(&m.visual, "Offset");
                // Picked up: it lifts a little, from its middle.
                m.visual.SetCenterPoint(v3(m.w / 2.0, m.h / 2.0, 0.0))?;
                g.anim(&m.visual, "Scale", To::V3(v3(1.025, 1.025, 1.0)), Curve::Out, 160)?;
                self.drag = Some(Drag { i, from_cursor: wins::cursor(cx.scr), from: (m.x, m.y), moved: false });
            }
            Ev::Move(_, _) => {
                let Some(d) = &mut self.drag else { return Ok(()) };
                let cur = wins::cursor(cx.scr);
                let (dx, dy) = (cur.0 - d.from_cursor.0, cur.1 - d.from_cursor.1);
                if !d.moved && dx.abs().max(dy.abs()) < DRAG_START {
                    return Ok(());
                }
                if !d.moved {
                    unsafe {
                        use windows::Win32::UI::WindowsAndMessaging::{LoadCursorW, SetCursor, IDC_SIZEALL};
                        if let Ok(c) = LoadCursorW(None, IDC_SIZEALL) {
                            SetCursor(Some(c));
                        }
                    }
                }
                d.moved = true;
                let m = &self.movers[d.i];
                // Glued to the pointer, kept on screen.
                let x = (d.from.0 + dx).clamp(0.0, (cx.scr.dw() - m.w).max(0.0));
                let y = (d.from.1 + dy).clamp(0.0, (cx.scr.dh() - m.h).max(0.0));
                m.visual.SetOffset(v3(x, y, 0.0))?;
            }
            Ev::Up(_, _) => {
                unsafe {
                    let _ = ReleaseCapture();
                }
                let Some(d) = self.drag.take() else { return Ok(()) };
                let i = d.i;
                g.anim(&self.movers[i].visual, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 420)?;
                if !d.moved {
                    return Ok(());
                }
                let cur = wins::cursor(cx.scr);
                let (dw, dh) = (cx.scr.dw(), cx.scr.dh());
                let (w, h) = (self.movers[i].w, self.movers[i].h);
                // Settle on a 4 px grid so rows line up easily.
                let snap = |v: f32| (v / 4.0).round() * 4.0;
                let x = snap((d.from.0 + cur.0 - d.from_cursor.0).clamp(0.0, (dw - w).max(0.0)));
                let y = snap((d.from.1 + cur.1 - d.from_cursor.1).clamp(0.0, (dh - h).max(0.0)));
                // Never on top of another widget: if it would overlap, it goes back.
                let overlaps = self.movers.iter().enumerate().any(|(j, o)| {
                    j != i && x < o.x + o.w + 6.0 && o.x < x + w + 6.0 && y < o.y + o.h + 6.0 && o.y < y + h + 6.0
                });
                let (x, y) = if overlaps { d.from } else { (x, y) };
                let m = &mut self.movers[i];
                g.anim(&m.visual, "Offset", To::V3(v3(x, y, 0.0)), if overlaps { Curve::Pop } else { Curve::Out }, if overlaps { 520 } else { 160 })?;
                m.x = x;
                m.y = y;
                if let Some(hit) = &mut m.hit {
                    let shown = hit.shown;
                    hit.set(cx.scr, x, y, w, h, shown);
                }
                if !overlaps {
                    cx.out.push(Out::WidgetMoved(m.id.clone(), x, y));
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// New numbers (every 2 seconds).
    pub fn stats(&mut self, cx: &mut Ctx) -> Result<()> {
        for c in &self.cards {
            if matches!(c.kind, Kind::Sys | Kind::Batt | Kind::Net | Kind::Uptime | Kind::Storage | Kind::Custom(_)) {
                draw_card(cx, c)?;
            }
        }
        Ok(())
    }

    /// The clock and calendar only change once a minute.
    pub fn tick(&mut self, cx: &mut Ctx) -> Result<()> {
        if let Some(n) = cx.d.now {
            if n.minute != self.minute {
                self.minute = n.minute;
                self.draw_clock(cx)?;
                for c in &self.cards {
                    if matches!(c.kind, Kind::Cal | Kind::Custom(_)) {
                        draw_card(cx, c)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn redraw_all(&mut self, cx: &mut Ctx) -> Result<()> {
        self.draw_clock(cx)?;
        for c in &self.cards {
            draw_card(cx, c)?;
        }
        Ok(())
    }

    fn draw_clock(&self, cx: &Ctx) -> Result<()> {
        let Some((_, surf)) = &self.clock else { return Ok(()) };
        let Some(n) = cx.d.now else { return Ok(()) };
        let g = cx.g;
        // It sits on the wallpaper, not on a card.
        let t = &cx.t.bare(cx.cfg.clock_ink());
        g.redraw(surf, cx.s(), |ctx| {
            let time = g.clock_text(&data::clock(&n), 112.0, if cx.cfg.clock_font.eq_ignore_ascii_case("Nunito") { Weight::Light } else { Weight::Regular }, 420.0)?;
            // A faint shadow keeps it readable on bright wallpapers.
            if !t.light {
                g.draw_text(ctx, &time, 7.0, 10.0, Rgba(0.08, 0.03, 0.16, 0.22))?;
            }
            g.draw_text(ctx, &time, 6.0, 8.0, t.text)?;
            let date = format!("{}, {} {}", data::DAYS[n.weekday as usize], n.day, data::MONTHS[n.month as usize - 1]);
            g.say(ctx, &date, 13.0, 8.0 + time.h + 2.0, 20.0, Weight::Medium, 400.0, t.text.a(if t.light { 1.0 } else { 0.86 }))?;
            Ok(())
        })
    }
}

fn draw_card(cx: &Ctx, c: &Card) -> Result<()> {
    let g = cx.g;
    let t = cx.t;
    let s = &cx.d.stats;
    let (w, h) = (c.w, c.h);
    let simple = cx.cfg.has_simple_cards();
    let bows = cx.cfg.has_bow_battery();
    g.redraw(&c.surf, cx.s(), |ctx| match c.kind {
        Kind::Custom(i) => match cx.cfg.custom.get(i) {
            Some(cw) if cw.bg == "none" => {
                // No card: colors that read on the wallpaper.
                let bare = t.bare(cx.cfg.clock_ink());
                draw_custom(cx, &bare, ctx, cw, w, h)
            }
            Some(cw) => draw_custom(cx, t, ctx, cw, w, h),
            None => Ok(()),
        },
        Kind::Sys if simple => {
            title(cx, ctx, "Computer", w)?;
            for (label, v, y) in [("CPU", s.cpu, 48.0), ("RAM", s.ram, 88.0)] {
                g.say(ctx, label, 16.0, y, 13.0, Weight::SemiBold, 80.0, t.text)?;
                g.say_right(ctx, &format!("{}%", v.round()), w - 16.0, y, 13.0, Weight::SemiBold, t.text)?;
                g.round_rect(ctx, 16.0, y + 23.0, w - 32.0, 6.0, 3.0, t.wash(0.14))?;
                let fill = (w - 32.0) * v.clamp(0.0, 100.0) / 100.0;
                g.round_rect(ctx, 16.0, y + 23.0, fill.max(6.0), 6.0, 3.0, t.accent)?;
            }
            Ok(())
        }
        Kind::Batt if simple => {
            title(cx, ctx, if s.charging { "Charging" } else { "Battery" }, w)?;
            let b = s.batt.unwrap_or(0.0);
            g.say(ctx, &format!("{}%", b.round()), 16.0, 42.0, 34.0, Weight::SemiBold, w - 32.0, t.text)?;
            if bows {
                battery_bows(cx, ctx, b, w, 101.0)?;
            } else {
                g.round_rect(ctx, 16.0, 102.0, w - 32.0, 14.0, 7.0, t.wash(0.14))?;
                g.round_rect(ctx, 16.0, 102.0, ((w - 32.0) * b / 100.0).max(14.0), 14.0, 7.0, t.accent)?;
            }
            Ok(())
        }
        Kind::Cal if simple => {
            let Some(n) = cx.d.now else { return Ok(()) };
            title(cx, ctx, "This week", w)?;
            // Sunday = 0 in `now`; the row starts on Monday.
            let wd = (n.weekday as i32 + 6) % 7;
            let prev = if n.month == 1 { 31 } else { data::days_in_month(n.year, n.month - 1) as i32 };
            let days = week(n.day as i32, wd, data::days_in_month(n.year, n.month) as i32, prev);
            let col = (w - 32.0) / 7.0;
            for (i, day) in days.iter().enumerate() {
                let x = 16.0 + col * (i as f32 + 0.5);
                g.say_center(ctx, ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"][i], x, 50.0, 12.5, Weight::SemiBold, t.dim)?;
                if i as i32 == wd {
                    g.circle(ctx, x, 96.0, 17.0, if t.light { t.pastel(0.6) } else { t.accent })?;
                }
                g.say_center(ctx, &day.to_string(), x, 87.0, 15.0, Weight::Bold, if i as i32 == wd && !t.light { t.on_accent() } else { t.text })?;
            }
            Ok(())
        }
        Kind::Sys => {
            title(cx, ctx, "CPU & RAM", w)?;
            let rings = [("CPU", s.cpu, if t.light { t.accent } else { Rgba::hex("#ffb06b") }), ("RAM", s.ram, if t.light { t.deep() } else { Rgba::hex("#c48bff") })];
            for (i, (label, v, col)) in rings.iter().enumerate() {
                let rx = if i == 0 { 16.0 + 32.0 } else { w - 16.0 - 32.0 };
                ring(cx, ctx, rx, 76.0, *v, *col)?;
                g.say_center(ctx, &format!("{}%", v.round()), rx, 67.0, 15.0, Weight::SemiBold, t.text)?;
                g.say_center(ctx, label, rx, 116.0, 12.0, Weight::Regular, t.dim)?;
            }
            Ok(())
        }
        Kind::Batt => {
            title(cx, ctx, "Battery", w)?;
            let b = s.batt.unwrap_or(0.0);
            let big = g.text_in(&format!("{}", b.round()), 40.0, Weight::SemiBold, 120.0, true)?;
            g.draw_text(ctx, &big, 16.0, 44.0, t.text)?;
            g.say(ctx, "%", 16.0 + big.w + 6.0, 64.0, 16.0, Weight::Regular, 30.0, t.dim)?;
            if bows {
                battery_bows(cx, ctx, b, w, 100.0)?;
            } else {
                g.round_rect(ctx, 16.0, 98.0, w - 32.0, 22.0, 8.0, t.wash(0.12))?;
                let col = if s.charging { Rgba::hex("#8be38f") } else if b < 20.0 { Rgba::hex("#ff6b6b") } else { t.accent };
                g.round_rect(ctx, 16.0, 98.0, (w - 32.0) * b / 100.0, 22.0, 8.0, col)?;
            }
            g.say(ctx, if s.charging { "Charging" } else { "On battery" }, 16.0, 132.0, 12.0, Weight::Regular, w - 32.0, t.text.a(0.72))?;
            Ok(())
        }
        Kind::Uptime => {
            title(cx, ctx, "Up for", w)?;
            // The simple card is lower: a bow instead of the small print.
            if simple && bows {
                g.bow(ctx, w - 16.0 - 34.0, h - 16.0 - 24.0, 34.0, t.bow_colors())?;
            }
            let ms = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() };
            let mins = ms / 60_000;
            let (hours, m) = (mins / 60, mins % 60);
            let big = g.text_in(&format!("{hours}"), 40.0, Weight::SemiBold, 120.0, true)?;
            g.draw_text(ctx, &big, 16.0, 44.0, t.text)?;
            g.say(ctx, &format!("h {m:02}m"), 16.0 + big.w + 6.0, 64.0, 16.0, Weight::Regular, 90.0, t.dim)?;
            if simple {
                return Ok(());
            }
            g.say(ctx, "Since you last", 16.0, 106.0, 12.0, Weight::Regular, w - 32.0, t.text.a(0.72))?;
            g.say(ctx, "started Windows", 16.0, 122.0, 12.0, Weight::Regular, w - 32.0, t.text.a(0.72))?;
            Ok(())
        }
        Kind::Cal => {
            let Some(n) = cx.d.now else { return Ok(()) };
            g.say(ctx, &data::DAYS[n.weekday as usize].to_uppercase(), 16.0, 14.0, 12.0, Weight::Bold, 100.0, t.accent)?;
            let day = g.clock_text(&format!("{}", n.day), 58.0, Weight::SemiBold, 100.0)?;
            g.draw_text(ctx, &day, 14.0, 50.0, t.text)?;
            g.say(ctx, &format!("{} {}", data::MONTHS[n.month as usize - 1], n.year), 16.0, h - 30.0, 12.0, Weight::Regular, 100.0, t.dim)?;
            // Month grid, Monday first.
            let gx = 16.0 + 92.0 + 8.0;
            let gw = w - gx - 14.0;
            let cw = gw / 7.0;
            for (i, d) in ["M", "T", "W", "T", "F", "S", "S"].iter().enumerate() {
                g.say_center(ctx, d, gx + cw * (i as f32 + 0.5), 16.0, 10.5, Weight::SemiBold, t.text.a(0.5))?;
            }
            let lead = (data::first_weekday(&n) + 6) % 7;
            let len = data::days_in_month(n.year, n.month);
            // Six-week months get slightly tighter rows so they still fit.
            let rows = (lead + len).div_ceil(7);
            let (top, step) = if rows > 5 { (34.0, 21.0) } else { (38.0, 23.0) };
            for day in 1..=len {
                let cell = lead + day - 1;
                let (r, c) = (cell / 7, cell % 7);
                let x = gx + cw * (c as f32 + 0.5);
                let y = top + r as f32 * step;
                let today = day == n.day;
                if today {
                    g.circle(ctx, x, y + 9.0, 11.0, t.accent)?;
                }
                let w8 = if today { Weight::Bold } else { Weight::Medium };
                g.say_center(ctx, &format!("{day}"), x, y + 1.5, 11.5, w8, if today { t.on_accent() } else { t.text.a(0.88) })?;
            }
            Ok(())
        }
        Kind::Net => {
            // Light panels need deeper line colors than dark glass.
            let (down, up) = if t.light { (t.deep(), t.accent) } else { (Rgba::hex("#7fd4ff"), Rgba::hex("#ffb08a")) };
            title(cx, ctx, "Network", w)?;
            let max = s.down_hist.iter().chain(s.up_hist.iter()).fold(1.0f32, |a, b| a.max(*b));
            let line = |v: &Vec<f32>| -> Vec<(f32, f32)> {
                let n = v.len().max(2) as f32 - 1.0;
                v.iter().enumerate().map(|(i, x)| (16.0 + i as f32 * (w - 32.0) / n, 44.0 + 44.0 - x / max * 40.0)).collect()
            };
            g.polyline(ctx, &line(&s.up_hist), 2.0, up.a(0.8))?;
            g.polyline(ctx, &line(&s.down_hist), 2.0, down)?;
            g.say(ctx, &format!("↓ {}", speed(s.down)), 16.0, h - 32.0, 12.5, Weight::SemiBold, w / 2.0, down)?;
            g.say_right(ctx, &format!("↑ {}", speed(s.up)), w - 16.0, h - 32.0, 12.5, Weight::SemiBold, if t.light { t.dim } else { up })?;
            Ok(())
        }
        Kind::Storage => {
            title(cx, ctx, "Storage", w)?;
            let big = g.text_in(&format!("{}", s.disk_free_gb.round()), 30.0, Weight::SemiBold, 120.0, true)?;
            g.draw_text(ctx, &big, 16.0, 46.0, t.text)?;
            g.say(ctx, "GB free", 16.0 + big.w + 5.0, 60.0, 13.0, Weight::Regular, 80.0, t.dim)?;
            let used = if s.disk_total_gb > 0.0 { 1.0 - s.disk_free_gb / s.disk_total_gb } else { 0.0 };
            g.round_rect(ctx, 16.0, 98.0, w - 32.0, 8.0, 4.0, t.wash(0.14))?;
            g.round_rect(ctx, 16.0, 98.0, (w - 32.0) * used.clamp(0.0, 1.0), 8.0, 4.0, if t.light { t.accent } else { Rgba::hex("#ffb06b") })?;
            g.say(ctx, &format!("C: · {} GB", s.disk_total_gb.round()), 16.0, 116.0, 12.0, Weight::Regular, w - 32.0, t.dim)?;
            Ok(())
        }
    })
}

/// What one piece of your widget shows: (label, value, how full 0..1).
fn piece(cx: &Ctx, id: &str) -> (&'static str, String, Option<f32>) {
    let s = &cx.d.stats;
    match id {
        "cpu" => ("CPU", format!("{}%", s.cpu.round()), Some(s.cpu / 100.0)),
        "ram" => ("RAM", format!("{}%", s.ram.round()), Some(s.ram / 100.0)),
        "batt" => match s.batt {
            Some(b) => ("Battery", format!("{}%", b.round()), Some(b / 100.0)),
            None => ("Battery", "None".into(), None),
        },
        "time" => ("Time", cx.d.now.map(|n| data::clock(&n)).unwrap_or_default(), None),
        "date" => ("Date", cx.d.now.map(|n| format!("{} {}", &data::DAYS[n.weekday as usize][..3], n.day)).unwrap_or_default(), None),
        "net" => {
            let max = s.down_hist.iter().fold(0.5f32, |a, b| a.max(*b));
            ("Network", speed(s.down), Some(s.down / max))
        }
        "disk" => {
            let used = if s.disk_total_gb > 0.0 { 1.0 - s.disk_free_gb / s.disk_total_gb } else { 0.0 };
            ("Storage", format!("{} GB", s.disk_free_gb.round()), Some(used))
        }
        "music" => {
            let m = &cx.d.media;
            if m.has {
                let frac = if m.dur > 0.0 { (m.pos_now() / m.dur) as f32 } else { 0.0 };
                ("Music", data::mmss(m.pos_now()), Some(frac))
            } else {
                ("Music", "Nothing".into(), None)
            }
        }
        _ => {
            let mins = unsafe { windows::Win32::System::SystemInformation::GetTickCount64() } / 60_000;
            ("Uptime", format!("{}h {:02}m", mins / 60, mins % 60), None)
        }
    }
}

/// One of your own widgets: rings, bars or plain numbers. The layout comes
/// from cw-core, the same one the widget builder shows.
fn draw_custom(cx: &Ctx, t: &crate::theme::Theme, ctx: &ID2D1DeviceContext, cw: &cw_core::shell::CustomWidget, w: f32, h: f32) -> Result<()> {
    let g = cx.g;
    g.say(ctx, &cw.name, 16.0, 16.0, 12.0, Weight::SemiBold, w - 32.0, t.dim)?;
    let pieces: Vec<_> = cw.pieces.iter().take(cw.max_pieces()).map(|p| piece(cx, p)).collect();
    let bars = cw.show == "bar";
    let spots = cells(pieces.len(), w, h, bars);
    let plain = |value: &str, pct: &Option<f32>| cw.show != "ring" || pct.is_none() || !fits_ring(value);
    let size = shared_size(pieces.iter().zip(&spots).filter(|(p, _)| plain(&p.1, &p.2)).map(|(p, c)| (p.1.as_str(), c)), cw.labels);
    for ((label, value, pct), c) in pieces.iter().zip(spots) {
        let mid = c.x + c.w / 2.0;
        if bars {
            let y = c.y + (c.h - 30.0) / 2.0;
            if cw.labels {
                g.say(ctx, label, c.x, y + 1.0, 12.0, Weight::Regular, c.w * 0.55, t.dim)?;
                g.say_right(ctx, value, c.x + c.w, y, 13.0, Weight::SemiBold, t.text)?;
            } else {
                g.say(ctx, value, c.x, y, 13.0, Weight::SemiBold, c.w, t.text)?;
            }
            if let Some(p) = pct {
                g.round_rect(ctx, c.x, y + 23.0, c.w, 6.0, 3.0, t.wash(0.14))?;
                let fill = c.w * p.clamp(0.0, 1.0);
                if fill > 0.5 {
                    g.round_rect(ctx, c.x, y + 23.0, fill.max(6.0), 6.0, 3.0, t.accent)?;
                }
            }
            continue;
        }
        // Things without a percentage (time, date, uptime) are plain numbers.
        let ring = if plain(value, pct) { None } else { *pct };
        let label_h = if cw.labels { LABEL } else { 0.0 };
        let cy = c.y + (c.h - label_h) / 2.0;
        let under = match ring {
            Some(p) => {
                let r = ring_radius(&c, cw.labels);
                g.arc(ctx, mid, cy, r, 0.0, 360.0, 6.0, t.wash(0.14))?;
                if p > 0.004 {
                    g.arc(ctx, mid, cy, r, 0.0, p.clamp(0.0, 1.0) * 360.0, 6.0, t.accent)?;
                }
                let v = g.text_in(value, ring_text(value, r), Weight::SemiBold, 200.0, true)?;
                g.draw_text(ctx, &v, mid - v.w / 2.0, cy - v.h / 2.0, t.text)?;
                cy + r + 6.0
            }
            None => {
                let v = g.clock_text(value, size, Weight::SemiBold, 400.0)?;
                g.draw_text(ctx, &v, mid - v.w / 2.0, cy - v.h / 2.0, t.text)?;
                cy + size * 0.5 + 5.0
            }
        };
        if cw.labels {
            g.say_center(ctx, label, mid, under.min(c.y + c.h - 14.0), 11.5, Weight::Regular, t.dim)?;
        }
    }
    Ok(())
}

/// Five little bows that fill up with the battery.
fn battery_bows(cx: &Ctx, ctx: &ID2D1DeviceContext, percent: f32, w: f32, y: f32) -> Result<()> {
    let t = cx.t;
    let step = (w - 32.0 - 24.0) / 4.0;
    let empty = (t.wash(0.14), t.wash(0.14), t.wash(0.2));
    for i in 0..5 {
        cx.g.bow(ctx, 16.0 + step * i as f32, y, 24.0, if i < bows_full(percent) { t.bow_colors() } else { empty })?;
    }
    Ok(())
}

fn title(cx: &Ctx, ctx: &ID2D1DeviceContext, s: &str, w: f32) -> Result<()> {
    cx.g.say(ctx, s, 16.0, 16.0, 12.0, Weight::SemiBold, w - 32.0, cx.t.dim)?;
    Ok(())
}

fn ring(cx: &Ctx, ctx: &ID2D1DeviceContext, x: f32, y: f32, v: f32, col: Rgba) -> Result<()> {
    cx.g.arc(ctx, x, y, 26.0, 0.0, 360.0, 7.0, cx.t.wash(0.14))?;
    cx.g.arc(ctx, x, y, 26.0, 0.0, v.clamp(0.0, 100.0) * 3.6, 7.0, col)
}

fn speed(mbs: f32) -> String {
    if mbs >= 10.0 {
        format!("{:.0} MB/s", mbs)
    } else if mbs >= 0.1 {
        format!("{:.1} MB/s", mbs)
    } else {
        format!("{:.0} KB/s", mbs * 1024.0)
    }
}
