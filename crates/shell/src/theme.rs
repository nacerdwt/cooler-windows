//! The colors each part is drawn with. The look itself (material, colors,
//! your changes) comes from cw-core, which the previews use too.

use crate::config::ShellConfig;
use crate::gfx::Rgba;
use cw_core::style::{self, look, Edge, Part, Rgb};

#[derive(Clone, Debug)]
pub struct Theme {
    pub id: String,
    pub accent: Rgba,
    /// Tint laid over the frosted backdrop of panels.
    pub panel: Rgba,
    /// Blur what is behind.
    pub blur: bool,
    /// The thin inside edge of panels (none in Liquid Glass: its shine does that job).
    pub edge: Option<Rgba>,
    /// A brighter top edge (Liquid Glass).
    pub shine: Option<Rgba>,
    pub shadow: f32,
    /// Corner roundness, 1.0 = as designed.
    pub round: f32,
    pub tile: Rgba,
    pub tile_on: Rgba,
    pub text: Rgba,
    /// Light panels with dark text.
    pub light: bool,
    pub dim: Rgba,
    pub faint: Rgba,
    /// Color of the bows.
    pub bow: Rgba,
    pub glow: Vec<Rgba>,
    /// How strong the glow is, 0.1..1.
    pub glow_power: f32,
    /// Glow stays on instead of only when something happens.
    pub glow_always: bool,
}

/// One theme per part, so the island, dock, widgets and Control Center can
/// each have their own color.
pub struct Themes {
    pub base: Theme,
    pub island: Theme,
    pub dock: Theme,
    pub widgets: Theme,
    pub cc: Theme,
}

impl Themes {
    pub fn from(cfg: &ShellConfig) -> Themes {
        let part = |p: Part, own: &str| Theme::of(cfg, p, own);
        Themes {
            island: part(Part::Island, &cfg.island_color),
            dock: part(Part::Dock, &cfg.dock_color),
            widgets: part(Part::Widgets, &cfg.widgets_color),
            cc: part(Part::Center, &cfg.cc_color),
            base: part(Part::All, ""),
        }
    }

    /// The theme for a piece, by its field name in the app.
    pub fn pick(&self, piece: &str) -> &Theme {
        match piece {
            "island" => &self.island,
            "dock" => &self.dock,
            "widgets" | "old_widgets" => &self.widgets,
            "corner" => &self.cc,
            _ => &self.base,
        }
    }
}

fn glow_colors(accent: Rgba, kind: &str, black: bool) -> Vec<Rgba> {
    match kind {
        "main" => vec![accent, accent.a(0.35), accent, accent.a(0.6)],
        "white" => vec![Rgba::WHITE, Rgba::hex("#3a3a3a"), Rgba::hex("#d9d9d9"), Rgba::hex("#1a1a1a")],
        _ if black => vec![Rgba::WHITE, Rgba::hex("#3a3a3a"), Rgba::hex("#d9d9d9"), Rgba::hex("#1a1a1a")],
        // The design's Siri colours, in its order.
        _ => ["#ff6b9d", "#ff9a4d", "#ffd36e", "#b57bff", "#4fa8ff", "#6fe3ff"].iter().map(|h| Rgba::hex(h)).collect(),
    }
}

fn solid(c: Rgb) -> Rgba {
    Rgba(c[0], c[1], c[2], 1.0)
}

impl Theme {
    /// `own`: this part's own main color, or empty.
    pub fn of(cfg: &ShellConfig, part: Part, own: &str) -> Theme {
        let l = look(cfg, part);
        let main = style::rgb(own).unwrap_or_else(|| match cfg.template.as_str() {
            // Minimalist black has no color until you give it one.
            "black" if cfg.accent.eq_ignore_ascii_case("#ff9f6e") => [1.0; 3],
            _ => style::accent(cfg),
        });
        let accent = solid(style::visible(main, &l));
        let text = solid(l.text);
        let mut t = Theme {
            id: cfg.template.clone(),
            accent,
            panel: solid(l.color).a(l.alpha),
            blur: l.blur,
            edge: (l.edge == Edge::Line).then(|| if l.light { accent.a(0.3) } else { Rgba::WHITE.a(if l.alpha > 0.99 { 0.06 } else { 0.16 }) }),
            // No outline all the way round: just light catching the top edge.
            shine: (l.edge == Edge::Shine).then(|| Rgba::WHITE.a(if l.light { 0.9 } else { 0.55 })),
            // No drop shadows: on glass over a wallpaper they read as dirty smudges.
            shadow: 0.0,
            round: l.round,
            tile: Rgba::WHITE,
            tile_on: Rgba::WHITE,
            text,
            light: l.light,
            dim: text.a(if l.light { 0.78 } else { 0.66 }),
            faint: text.a(if l.light { 0.6 } else { 0.4 }),
            bow: solid(cfg.bow_rgb()),
            glow: glow_colors(solid(main), &cfg.glow_color, cfg.template == "black"),
            glow_power: (cfg.glow_power as f32 / 100.0).clamp(0.1, 1.0),
            glow_always: cfg.glow_when == "always",
        };
        t.tile = t.wash(if l.alpha > 0.99 && !l.light { 0.05 } else { 0.08 });
        t.tile_on = t.wash(if l.light { 0.14 } else { 0.18 });
        t
    }

    /// Quiet fills on a panel (tracks, tiles): white on dark looks, a soft
    /// tint of the main color on light ones.
    pub fn wash(&self, a: f32) -> Rgba {
        if self.light {
            // A very pale main color gives no tint: use the text color.
            let pale = self.accent.0.min(self.accent.1).min(self.accent.2) > 0.8;
            if pale { self.text.a(a) } else { self.accent.a((a * 1.7).min(1.0)) }
        } else {
            Rgba::WHITE.a(a)
        }
    }

    /// Slider knobs: white would vanish on a white panel.
    pub fn knob(&self) -> Rgba {
        if self.light { self.accent } else { Rgba::WHITE }
    }

    /// The main color thinned with white, `k` = 1 keeps it whole.
    pub fn pastel(&self, k: f32) -> Rgba {
        let mix = |v: f32| 1.0 - (1.0 - v) * k;
        Rgba(mix(self.accent.0), mix(self.accent.1), mix(self.accent.2), 1.0)
    }

    /// A deeper second color next to the main one, for light panels.
    pub fn deep(&self) -> Rgba {
        let m = |a: f32, b: f32| a + (b - a) * 0.45;
        Rgba(m(self.accent.0, self.text.0), m(self.accent.1, self.text.1), m(self.accent.2, self.text.2), 1.0)
    }

    /// The bows' colors: loops, tails and knot.
    pub fn bow_colors(&self) -> (Rgba, Rgba, Rgba) {
        let mix = |k: f32| {
            let m = |v: f32| 1.0 - (1.0 - v) * k;
            Rgba(m(self.bow.0), m(self.bow.1), m(self.bow.2), 1.0)
        };
        (mix(0.75), mix(0.5), self.bow)
    }

    /// The same colors for things drawn straight on the wallpaper.
    pub fn bare(&self, ink: Rgb) -> Theme {
        let text = solid(ink);
        let light = style::contrast(ink, [1.0; 3]) > 4.0;
        Theme { text, light, dim: text.a(0.8), faint: text.a(0.6), ..self.clone() }
    }

    /// Dark ink used on accent-colored buttons.
    pub fn on_accent(&self) -> Rgba {
        let l = 0.2126 * self.accent.0 + 0.7152 * self.accent.1 + 0.0722 * self.accent.2;
        if l > 0.5 {
            Rgba::hex("#1a0f0a")
        } else {
            Rgba::WHITE
        }
    }
}
