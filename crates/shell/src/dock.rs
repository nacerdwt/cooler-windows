//! The dock: your apps with their real icons. Icons grow under the mouse,
//! hop when you open them, and show a dot while the app is running.

use crate::apps::{self, App};
use crate::ctx::{Act, Ctx, Out};
use crate::gfx::{v2, v3, Curve, Rgba, To, Weight};
use crate::panel::{Look, Panel};
use crate::wins::{Hit, Layer, Level};
use std::collections::HashSet;
use windows::core::{Interface, Result};
use windows::UI::Composition::*;

const LH: f32 = 240.0;
const BOTTOM: f32 = 12.0;
const PAD: f32 = 9.0;
/// Space between icons at the design's spacing.
const GAP: f32 = 8.0;
const SEPW: f32 = 9.0;

struct Item {
    app: Option<App>,
    /// Layout box (offset and size animate here).
    wrap: ContainerVisual,
    /// The icon itself (hops and squashes here).
    icon: SpriteVisual,
    dot: SpriteVisual,
    windows: Vec<isize>,
}

impl Item {
    fn sep(&self) -> bool {
        self.app.is_none()
    }
}

pub struct Dock {
    layer: Layer,
    pub hit: Hit,
    panel: Panel,
    items: Vec<Item>,
    label: Option<SpriteVisual>,
    label_for: Option<usize>,
    ripple_tpl: Option<CompositionDrawingSurface>,
    hovering: bool,
    pressed: Option<usize>,
    mx: f32,
    base: f32,
    peak: f32,
    pinned: Vec<App>,
    extra_exes: Vec<String>,
    /// Screen width in design pixels.
    lw: f32,
    /// Show a dot under running apps.
    dots: bool,
    /// "hop", "squash", "zoom" or "none".
    launch_anim: String,
    /// Live values the compositor reads every frame: the mouse x ("mx")
    /// and how magnified the dock is ("h", 0 resting .. 1 hovered).
    props: CompositionPropertySet,
    /// Per-icon live values (see `bind`).
    live: Vec<CompositionObject>,
    /// Space between icons.
    gap: f32,
    /// Slid away ("Show on hover" with a window in front).
    tucked: bool,
}

impl Dock {
    pub fn new(cx: &mut Ctx) -> Result<Dock> {
        let g = cx.g;
        let s = cx.s();
        let base = cx.cfg.dock_size.clamp(32.0, 80.0);
        let peak = (cx.cfg.magnify - 1.0).clamp(0.0, 1.2);
        // The dock lives on the desktop, under your windows.
        // Above windows when it should stay on top, and when it slides in on
        // hover (it would be hidden behind the window otherwise).
        let level = if cx.cfg.dock_on_top || cx.cfg.dock_autohide { Level::Top } else { Level::Desktop };
        let layer = Layer::new(g, cx.scr, 0.0, cx.scr.dh() - LH, cx.scr.dw(), LH, level)?;
        let panel_h = base + PAD * 2.0;
        let mut look = Look::glass(cx.t);
        if cx.cfg.glow_dock {
            look.edge = Some(cx.t.accent.a(0.5));
        }
        let panel = Panel::new(g, s, &look, cx.scr.dw() / 2.0 - 50.0, LH - BOTTOM - panel_h, 100.0, panel_h, (24.0 * cx.t.round).min(panel_h / 2.0))?;
        layer.root.Children()?.InsertAtTop(&panel.root)?;
        if cx.cfg.has_bow_dock() {
            // Tied to the middle of the dock's top edge; icons grow over it.
            let t = cx.t;
            let (bow, _) = g.painted(cx.scr.dw() / 2.0 - 29.0, LH - BOTTOM - panel_h - 27.0, 58.0, 41.0, s, |ctx| g.bow(ctx, 0.0, 0.0, 58.0, t.bow_colors()))?;
            layer.root.Children()?.InsertAtTop(&bow)?;
        }
        let hit = Hit::at(cx.scr, 0.0, 0.0, 10.0, 10.0, true, level)?;
        let pinned = apps::pinned(&cx.cfg.dock_apps);
        let mut dock = Dock {
            layer,
            hit,
            panel,
            items: Vec::new(),
            label: None,
            label_for: None,
            ripple_tpl: None,
            hovering: false,
            pressed: None,
            mx: 0.0,
            base,
            peak,
            pinned,
            extra_exes: Vec::new(),
            lw: cx.scr.dw(),
            dots: cx.cfg.running_dot,
            launch_anim: cx.cfg.launch_anim.clone(),
            props: {
                let p = g.c.CreatePropertySet()?;
                p.InsertScalar(&windows::core::HSTRING::from("mx"), 0.0)?;
                p.InsertScalar(&windows::core::HSTRING::from("h"), 0.0)?;
                p
            },
            live: Vec::new(),
            gap: (GAP * cx.cfg.spacing() / 14.0).clamp(3.0, 20.0),
            tucked: false,
        };
        dock.rebuild(cx, &apps::windows())?;
        Ok(dock)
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

    /// Slides down off the screen (or back) for "Show on hover".
    pub fn tuck(&mut self, cx: &Ctx, away: bool) -> Result<()> {
        if away == self.tucked {
            return Ok(());
        }
        self.tucked = away;
        let g = cx.g;
        let root = &self.layer.root;
        if away {
            let off = (BOTTOM + self.base * (1.0 + self.peak) + PAD * 2.0 + 30.0) * cx.s();
            g.anim(root, "Offset", To::V3(v3(0.0, off, 0.0)), Curve::Close, 380)?;
            g.anim(root, "Opacity", To::S(0.0), Curve::Out, 260)?;
        } else {
            g.anim(root, "Offset", To::V3(v3(0.0, 0.0, 0.0)), Curve::Open, 520)?;
            g.anim(root, "Opacity", To::S(1.0), Curve::Out, 200)?;
        }
        let (x, y, w, h) = (self.hit.x, self.hit.y, self.hit.w, self.hit.h);
        self.hit.set(cx.scr, x, y, w, h, !away);
        Ok(())
    }

    pub fn tucked(&self) -> bool {
        self.tucked
    }

    pub fn show(&mut self, cx: &Ctx, on: bool) {
        self.layer.show(on);
        let (x, y, w, h) = (self.hit.x, self.hit.y, self.hit.w, self.hit.h);
        self.hit.set(cx.scr, x, y, w, h, on && !self.tucked);
    }

    /// Builds the icons from the pinned apps plus any other open apps.
    fn rebuild(&mut self, cx: &mut Ctx, wins: &[apps::Win]) -> Result<()> {
        let g = cx.g;
        let s = cx.s();
        let children = self.layer.root.Children()?;
        for it in self.items.drain(..) {
            let _ = children.Remove(&it.wrap);
            let _ = children.Remove(&it.dot);
        }
        let pinned_exes: HashSet<String> = self.pinned.iter().map(|a| a.exe.clone()).filter(|e| !e.is_empty()).collect();
        let mut extra: Vec<App> = Vec::new();
        for w in wins {
            if w.exe.is_empty() || pinned_exes.contains(&w.exe) || extra.iter().any(|a| a.exe == w.exe) {
                continue;
            }
            // Store apps run through a frame host we cannot show by program.
            if w.exe.ends_with("applicationframehost.exe") || w.exe.ends_with("explorer.exe") {
                continue;
            }
            let name = std::path::Path::new(&w.exe).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            extra.push(App { name: pretty(&name, &w.title), launch: w.exe.clone(), exe: w.exe.clone(), pinned: false });
        }
        self.extra_exes = extra.iter().map(|a| a.exe.clone()).collect();
        let mut list: Vec<Option<App>> = self.pinned.iter().cloned().map(Some).collect();
        if !extra.is_empty() {
            list.push(None);
            list.extend(extra.into_iter().map(Some));
        }
        let max_px = (self.base * (1.0 + self.peak)).ceil();
        for app in list {
            let wrap = g.container()?;
            let icon = g.c.CreateSpriteVisual()?;
            icon.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
            match &app {
                Some(a) => {
                    let img = apps::icon(&a.launch, (max_px * s) as i32).or_else(|| apps::icon(&a.exe, (max_px * s) as i32));
                    let surf = g.draw(max_px, max_px, s, |ctx| match &img {
                        // Your choice: every icon on the same soft tile.
                        Some(im) if cx.cfg.has_icon_tiles() => {
                            g.round_rect(ctx, 0.0, 0.0, max_px, max_px, (max_px * 0.34 * cx.t.round).min(max_px / 2.0), cx.t.tile_on)?;
                            g.image(ctx, im, max_px * 0.17, max_px * 0.17, max_px * 0.66, max_px * 0.66, 0.0)
                        }
                        Some(im) => g.image(ctx, im, 0.0, 0.0, max_px, max_px, 0.0),
                        None => {
                            g.round_rect(ctx, 0.0, 0.0, max_px, max_px, max_px * 0.23, cx.t.tile_on)?;
                            let first: String = a.name.chars().take(1).collect();
                            g.say_center(ctx, &first.to_uppercase(), max_px / 2.0, max_px * 0.22, max_px * 0.45, Weight::SemiBold, cx.t.text)?;
                            Ok(())
                        }
                    })?;
                    let b = g.c.CreateSurfaceBrushWithSurface(&surf)?;
                    b.SetStretch(CompositionStretch::Uniform)?;
                    icon.SetBrush(&b)?;
                }
                None => {
                    icon.SetBrush(&g.color(cx.t.wash(0.22))?)?;
                    icon.SetRelativeSizeAdjustment(v2(0.0, 0.0))?;
                    icon.SetSize(v2(1.0, 36.0))?;
                    icon.SetOffset(v3(4.0, 0.0, 0.0))?;
                }
            }
            wrap.Children()?.InsertAtTop(&icon)?;
            children.InsertAtTop(&wrap)?;
            let dot_color = if cx.cfg.dock_color.trim().is_empty() && !cx.t.light { Rgba::WHITE.a(0.9) } else { cx.t.accent };
            let dot = g.fill(0.0, 0.0, 4.0, 4.0, dot_color)?;
            let (dc, _) = g.round_clip(4.0, 4.0, 2.0)?;
            dot.SetClip(&dc)?;
            dot.SetOpacity(0.0)?;
            dot.SetCenterPoint(v3(2.0, 2.0, 0.0))?;
            children.InsertAtTop(&dot)?;
            self.items.push(Item { app, wrap, icon, dot, windows: Vec::new() });
        }
        self.match_windows(cx, wins)?;
        self.bind(cx)?;
        Ok(())
    }

    /// Updates the running dots; rebuilds if the set of other apps changed.
    pub fn refresh(&mut self, cx: &mut Ctx) -> Result<()> {
        let wins = apps::windows();
        let pinned: HashSet<&String> = self.pinned.iter().map(|a| &a.exe).collect();
        let mut extra: Vec<String> = Vec::new();
        for w in &wins {
            if !w.exe.is_empty() && !pinned.contains(&w.exe) && !extra.contains(&w.exe) && !w.exe.ends_with("applicationframehost.exe") && !w.exe.ends_with("explorer.exe") {
                extra.push(w.exe.clone());
            }
        }
        if extra != self.extra_exes && !self.hovering {
            return self.rebuild(cx, &wins);
        }
        self.match_windows(cx, &wins)
    }

    fn match_windows(&mut self, cx: &Ctx, wins: &[apps::Win]) -> Result<()> {
        for it in &mut self.items {
            let Some(app) = &it.app else { continue };
            let before = !it.windows.is_empty();
            it.windows = wins.iter().filter(|w| !app.exe.is_empty() && w.exe == app.exe).map(|w| w.hwnd).collect();
            let now = !it.windows.is_empty();
            if now != before && self.dots {
                if now {
                    it.dot.SetScale(v3(0.0, 0.0, 1.0))?;
                    cx.g.anim(&it.dot, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 520)?;
                    cx.g.anim(&it.dot, "Opacity", To::S(1.0), Curve::Out, 200)?;
                } else {
                    cx.g.anim(&it.dot, "Opacity", To::S(0.0), Curve::Out, 300)?;
                }
            }
        }
        Ok(())
    }

    /// Icon sizes: a smooth bump around the mouse (`None` = resting).
    /// The same formula runs live in the compositor (see `bind`).
    fn sizes(&self, mx: Option<f32>) -> Vec<f32> {
        let base = self.base;
        let centers = self.centers(&self.rest());
        self.items
            .iter()
            .enumerate()
            .map(|(i, it)| {
                if it.sep() {
                    return SEPW;
                }
                match mx {
                    None => base,
                    Some(mx) => {
                        let d = (mx - centers[i]) / (base * 1.9);
                        base * (1.0 + self.peak * (-2.5 * d * d).exp())
                    }
                }
            })
            .collect()
    }

    fn total(&self, sizes: &[f32]) -> f32 {
        sizes.iter().sum::<f32>() + self.gap * (sizes.len().saturating_sub(1)) as f32 + PAD * 2.0
    }

    /// Centers of each item for the given sizes (dock centered on screen).
    fn centers(&self, sizes: &[f32]) -> Vec<f32> {
        let w = self.lw;
        let total = self.total(sizes);
        let mut x = w / 2.0 - total / 2.0 + PAD;
        sizes
            .iter()
            .map(|s| {
                let c = x + s / 2.0;
                x += s + self.gap;
                c
            })
            .collect()
    }

    fn rest(&self) -> Vec<f32> {
        self.items.iter().map(|it| if it.sep() { SEPW } else { self.base }).collect()
    }

    /// Size of item `i` as a live formula of the mouse x and hover amount.
    fn size_f(&self, i: usize, rest_centers: &[f32]) -> String {
        if self.items[i].sep() {
            return format!("{SEPW:.1}");
        }
        let (b, pk, k) = (self.base, self.peak, self.base * 1.9);
        format!("{b:.3} * (1.0 + {pk:.4} * m.h * Pow(2.718282, -2.5 * Square((m.mx - {c:.2}) / {k:.3})))", c = rest_centers[i])
    }

    /// Ties every icon, dot and the glass behind them to the mouse. The
    /// compositor works the layout out every frame, so it glides with the
    /// pointer instead of stepping after it.
    ///
    /// Each item gets two tiny live values: its size, and the running
    /// total of sizes up to and including it. Every formula reads only a
    /// few of these, so it stays short however many apps you have
    /// (Windows refuses formulas past a certain length).
    fn bind(&mut self, cx: &Ctx) -> Result<()> {
        let g = cx.g;
        let lw = cx.scr.dw();
        let gap = self.gap;
        let n = self.items.len();
        let rc = self.centers(&self.rest());
        let m: CompositionObject = self.props.cast()?;
        let key = |s: &str| windows::core::HSTRING::from(s);
        let mut sizes: Vec<CompositionObject> = Vec::with_capacity(n);
        let mut runs: Vec<CompositionObject> = Vec::with_capacity(n);
        for i in 0..n {
            let s = g.c.CreatePropertySet()?;
            s.InsertScalar(&key("v"), self.base)?;
            g.expr(&s, "v", &self.size_f(i, &rc), &[("m", &m)])?;
            let s: CompositionObject = s.cast()?;
            // run_i = run_(i-1) + size_i + gap (the gap after the last one is taken off below).
            let r = g.c.CreatePropertySet()?;
            r.InsertScalar(&key("v"), 0.0)?;
            match runs.last() {
                Some(prev) => g.expr(&r, "v", &format!("p.v + s.v + {gap:.1}"), &[("p", prev), ("s", &s)])?,
                None => g.expr(&r, "v", &format!("s.v + {gap:.1}"), &[("s", &s)])?,
            }
            sizes.push(s);
            runs.push(r.cast()?);
        }
        let last = runs.last().cloned().unwrap_or(m.clone());
        // The whole dock width, and where its first icon starts.
        let tot = format!("(z.v - {gap:.1} + {:.1})", PAD * 2.0);
        let left = format!("({:.2} - {tot} / 2.0 + {PAD:.1})", lw / 2.0);
        let panel_h = self.base + PAD * 2.0;
        let py = LH - BOTTOM - panel_h;
        let bottom = LH - BOTTOM - PAD;
        self.panel.bind(g, &format!("Vector3({left} - {PAD:.1}, {py:.2}, 0.0)"), &format!("Vector2({tot}, {panel_h:.2})"), &[("z", &last)])?;
        for (i, it) in self.items.iter().enumerate() {
            let s = &sizes[i];
            // Left edge of this item: start of the dock plus everything before it.
            let x = match i {
                0 => left.clone(),
                _ => format!("({left} + q.v)"),
            };
            let prev = if i > 0 { runs[i - 1].clone() } else { m.clone() };
            let refs = [("z", &last), ("q", &prev), ("s", s)];
            if it.sep() {
                g.expr(&it.wrap, "Offset", &format!("Vector3({x}, {:.2}, 0.0)", bottom - self.base / 2.0 - 18.0), &refs)?;
                it.wrap.SetSize(v2(SEPW, 36.0))?;
            } else {
                g.expr(&it.wrap, "Offset", &format!("Vector3({x}, {bottom:.2} - s.v, 0.0)"), &refs)?;
                g.expr(&it.wrap, "Size", "Vector2(s.v, s.v)", &refs)?;
                // Presses and launch animations grow from the icon's foot.
                g.expr(&it.icon, "CenterPoint", "Vector3(s.v / 2.0, s.v, 0.0)", &refs)?;
                g.expr(&it.dot, "Offset", &format!("Vector3({x} + s.v / 2.0 - 2.0, {:.2}, 0.0)", LH - BOTTOM - 5.0), &refs)?;
            }
        }
        // Keep the live values alive as long as the icons use them.
        self.live = sizes.into_iter().chain(runs).collect();
        self.place_hit(cx);
        Ok(())
    }

    /// The mouse area: the dock, plus room above it while magnified. It only
    /// moves when you arrive or leave, never while you glide along.
    fn place_hit(&mut self, cx: &Ctx) {
        let lw = cx.scr.dw();
        let panel_h = self.base + PAD * 2.0;
        let py = LH - BOTTOM - panel_h;
        let extra = if self.hovering { self.base * self.peak + 8.0 } else { 0.0 };
        let base_total = self.total(&self.rest());
        let hx = lw / 2.0 - base_total / 2.0 - 30.0;
        let screen_y = cx.scr.dh() - LH;
        self.hit.set(cx.scr, hx, screen_y + py - extra, base_total + 60.0, panel_h + BOTTOM + extra, self.hit.shown);
    }

    fn set_mx(&self, x: f32) -> Result<()> {
        self.props.InsertScalar(&windows::core::HSTRING::from("mx"), x)
    }

    fn index_at(&self, lx: f32, sizes: &[f32]) -> Option<usize> {
        let centers = self.centers(sizes);
        self.items
            .iter()
            .enumerate()
            .filter(|(_, it)| !it.sep())
            .map(|(i, _)| (i, (lx - centers[i]).abs()))
            .filter(|(i, d)| *d <= sizes[*i] / 2.0 + self.gap / 2.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    pub fn mouse(&mut self, cx: &mut Ctx, ev: crate::app::Ev) -> Result<()> {
        use crate::app::Ev;
        match ev {
            Ev::Move(x, _) => {
                let lx = self.hit.x + x;
                self.mx = lx;
                // The pointer drives the layout directly, frame by frame.
                self.set_mx(lx)?;
                if !self.hovering {
                    self.hovering = true;
                    self.hit.track_leave();
                    cx.g.anim(&self.props, "h", To::S(1.0), Curve::Out, 220)?;
                    self.place_hit(cx);
                }
                let sizes = self.sizes(Some(lx));
                let idx = self.index_at(lx, &sizes);
                self.show_label(cx, idx, &sizes)?;
            }
            Ev::Leave => {
                self.hovering = false;
                self.pressed = None;
                cx.later(60, Act::DockLeave);
            }
            Ev::Down(x, _) => {
                let lx = self.hit.x + x;
                let sizes = self.sizes(Some(lx));
                if let Some(i) = self.index_at(lx, &sizes) {
                    self.pressed = Some(i);
                    cx.g.anim(&self.items[i].icon, "Scale", To::V3(v3(0.86, 0.86, 1.0)), Curve::Out, 120)?;
                }
            }
            Ev::Up(x, _) => {
                let lx = self.hit.x + x;
                let sizes = self.sizes(Some(lx));
                let at = self.index_at(lx, &sizes);
                if let Some(p) = self.pressed.take() {
                    cx.g.anim(&self.items[p].icon, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 420)?;
                    if at == Some(p) {
                        self.launch(cx, p, sizes[p])?;
                    }
                }
            }
            Ev::Enter => {}
        }
        Ok(())
    }

    pub fn act(&mut self, cx: &mut Ctx, a: Act) -> Result<()> {
        if a == Act::DockLeave && !self.hovering {
            // Settle back to resting size, with no bounce below it.
            cx.g.anim(&self.props, "h", To::S(0.0), Curve::Close, 420)?;
            self.place_hit(cx);
            let sizes = self.sizes(None);
            self.show_label(cx, None, &sizes)?;
        }
        Ok(())
    }

    fn launch(&mut self, cx: &mut Ctx, i: usize, size: f32) -> Result<()> {
        let ring = self.ripple(cx)?;
        let it = &self.items[i];
        let Some(app) = it.app.clone() else { return Ok(()) };
        if let Some(&w) = it.windows.first() {
            cx.out.push(Out::Focus(w));
            return Ok(());
        }
        let g = cx.g;
        match self.launch_anim.as_str() {
            "none" => {
                cx.out.push(Out::Run(app.launch.clone()));
                return Ok(());
            }
            "squash" => {
                // Squash down, stretch up, settle: from the bottom of the icon.
                g.keys_v3(
                    &it.icon,
                    "Scale",
                    &[(0.0, v3(1.0, 1.0, 1.0)), (0.2, v3(1.18, 0.78, 1.0)), (0.45, v3(0.9, 1.14, 1.0)), (0.7, v3(1.04, 0.96, 1.0)), (1.0, v3(1.0, 1.0, 1.0))],
                    700,
                )?;
            }
            "zoom" => {
                g.keys_v3(&it.icon, "Scale", &[(0.0, v3(1.0, 1.0, 1.0)), (0.35, v3(1.28, 1.28, 1.0)), (1.0, v3(1.0, 1.0, 1.0))], 600)?;
            }
            _ => {
                // Hop: jump, land, small rebound.
                let up = -(size * 0.42).min(26.0);
                g.keys_v3(
                    &it.icon,
                    "Offset",
                    &[(0.0, v3(0.0, 0.0, 0.0)), (0.28, v3(0.0, up, 0.0)), (0.55, v3(0.0, 0.0, 0.0)), (0.72, v3(0.0, up * 0.32, 0.0)), (1.0, v3(0.0, 0.0, 0.0))],
                    900,
                )?;
            }
        }
        // A soft ring spreads out from the icon.
        let c = it.wrap.Offset()?;
        let sz = it.wrap.Size()?;
        ring.SetOffset(v3(c.X + sz.X / 2.0 - 40.0, c.Y + sz.Y / 2.0 - 40.0, 0.0))?;
        ring.SetCenterPoint(v3(40.0, 40.0, 0.0))?;
        ring.SetScale(v3(0.5, 0.5, 1.0))?;
        ring.SetOpacity(0.7)?;
        self.layer.root.Children()?.InsertAtTop(&ring)?;
        g.anim(&ring, "Scale", To::V3(v3(1.7, 1.7, 1.0)), Curve::Out, 650)?;
        g.anim(&ring, "Opacity", To::S(0.0), Curve::Out, 650)?;
        // The running dot pops in.
        if self.dots {
            it.dot.SetScale(v3(0.0, 0.0, 1.0))?;
            g.anim_delay(&it.dot, "Scale", To::V3(v3(1.0, 1.0, 1.0)), Curve::Pop, 520, 250)?;
            g.anim_delay(&it.dot, "Opacity", To::S(1.0), Curve::Out, 200, 250)?;
        }
        cx.out.push(Out::Run(app.launch.clone()));
        cx.later(1150, Act::DockLaunchEnd(i));
        Ok(())
    }

    fn ripple(&mut self, cx: &Ctx) -> Result<SpriteVisual> {
        if self.ripple_tpl.is_none() {
            let g = cx.g;
            let accent = cx.t.accent;
            let ring = if cx.t.light { accent.a(0.8) } else { Rgba::WHITE.a(0.8) };
            self.ripple_tpl = Some(g.draw(80.0, 80.0, cx.s(), |ctx| {
                g.arc(ctx, 40.0, 40.0, 34.0, 0.0, 360.0, 3.0, ring)?;
                g.arc(ctx, 40.0, 40.0, 30.0, 0.0, 360.0, 6.0, accent.a(0.25))
            })?);
        }
        let s = cx.g.sprite(0.0, 0.0, 80.0, 80.0)?;
        let b = cx.g.c.CreateSurfaceBrushWithSurface(self.ripple_tpl.as_ref().unwrap())?;
        s.SetBrush(&b)?;
        Ok(s)
    }

    fn show_label(&mut self, cx: &Ctx, idx: Option<usize>, sizes: &[f32]) -> Result<()> {
        if idx == self.label_for {
            return Ok(());
        }
        self.label_for = idx;
        if let Some(old) = self.label.take() {
            cx.g.anim(&old, "Opacity", To::S(0.0), Curve::Out, 120)?;
            let _ = self.layer.root.Children()?.Remove(&old);
        }
        let Some(i) = idx else { return Ok(()) };
        let Some(app) = &self.items[i].app else { return Ok(()) };
        let g = cx.g;
        let t = g.text(&app.name, 12.5, Weight::Medium, 260.0)?;
        let (w, h) = (t.w + 24.0, 28.0);
        let tint = cx.t.panel.a(cx.t.panel.3.max(0.92));
        let (l, _) = g.painted(0.0, 0.0, w, h, cx.s(), |ctx| {
            g.round_rect(ctx, 0.0, 0.0, w, h, 10.0, tint)?;
            g.round_stroke(ctx, 0.5, 0.5, w - 1.0, h - 1.0, 9.5, 1.0, cx.t.wash(0.12))?;
            g.draw_text(ctx, &t, 12.0, (h - t.h) / 2.0, cx.t.text)
        })?;
        let centers = self.centers(sizes);
        let y = LH - BOTTOM - PAD - sizes[i] - 38.0;
        l.SetOffset(v3(centers[i] - w / 2.0, y + 6.0, 0.0))?;
        l.SetOpacity(0.0)?;
        self.layer.root.Children()?.InsertAtTop(&l)?;
        g.anim(&l, "Opacity", To::S(1.0), Curve::Out, 160)?;
        // Then it rides above its icon as the icon grows and slides.
        let wrap: CompositionObject = self.items[i].wrap.cast()?;
        g.expr(&l, "Offset", &format!("Vector3(w.Offset.X + w.Size.X / 2.0 - {:.2}, w.Offset.Y - 38.0, 0.0)", w / 2.0), &[("w", &wrap)])?;
        self.label = Some(l);
        Ok(())
    }
}

/// A friendlier name for an open program ("chrome" → "Chrome").
fn pretty(stem: &str, title: &str) -> String {
    let known = [("chrome", "Chrome"), ("msedge", "Edge"), ("firefox", "Firefox"), ("code", "VS Code"), ("spotify", "Spotify"), ("discord", "Discord"), ("windowsterminal", "Terminal"), ("notepad", "Notepad"), ("steam", "Steam")];
    let l = stem.to_lowercase();
    if let Some((_, n)) = known.iter().find(|(k, _)| *k == l) {
        return n.to_string();
    }
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => title.to_string(),
    }
}
