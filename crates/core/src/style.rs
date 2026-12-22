//! How a template looks: material, colors, edges, roundness and decorations.
//!
//! Every template brings its own look, and you can override any piece of it:
//! once for everything (`skin`), or for one part only (`island_skin`...).
//! The desktop, the previews and the app window all ask here, so they agree.

use crate::shell::ShellConfig;
use serde::{Deserialize, Serialize};

/// Your changes to a look. Empty (or -1) means "as the template has it".
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Skin {
    /// Parts only: use this skin instead of following the one for everything.
    pub own: bool,
    /// "frosted", "clear" or "solid".
    pub material: String,
    /// "on" or "off".
    pub blur: String,
    /// Panel and text colors, like "#1c122c". Empty text = picked to be readable.
    pub color: String,
    pub text: String,
    /// 5..100 percent.
    pub opacity: i32,
    /// "none", "line" or "shine".
    pub edge: String,
    /// 0..140 percent of the design's corner roundness.
    pub round: i32,
}

impl Default for Skin {
    fn default() -> Self {
        Skin { own: false, material: String::new(), blur: String::new(), color: String::new(), text: String::new(), opacity: -1, edge: String::new(), round: -1 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    All,
    Island,
    Dock,
    Widgets,
    Center,
}

pub const PARTS: [Part; 5] = [Part::All, Part::Island, Part::Dock, Part::Widgets, Part::Center];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Material {
    Frosted,
    Clear,
    Solid,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Edge {
    None,
    Line,
    Shine,
}

pub type Rgb = [f32; 3];

/// A finished look, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub material: Material,
    pub color: Rgb,
    /// What you really see: the color with the wallpaper shining through.
    pub seen: Rgb,
    pub alpha: f32,
    pub blur: bool,
    pub edge: Edge,
    pub text: Rgb,
    /// Dark text on a light panel.
    pub light: bool,
    /// 1.0 = the design's roundness.
    pub round: f32,
}

const DARK_INK: Rgb = [0.11, 0.086, 0.125];

pub fn rgb(hex: &str) -> Option<Rgb> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some([(v >> 16 & 255) as f32 / 255.0, (v >> 8 & 255) as f32 / 255.0, (v & 255) as f32 / 255.0])
}

pub fn hex(c: Rgb) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
}

/// `k` = 0 gives `a`, 1 gives `b`.
pub fn mix(a: Rgb, b: Rgb, k: f32) -> Rgb {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}

fn luminance(c: Rgb) -> f32 {
    let l = c.map(|v| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) });
    0.2126 * l[0] + 0.7152 * l[1] + 0.0722 * l[2]
}

/// 1 (same) to 21 (black on white). Text wants 4.5 or more.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// White or dark text, whichever reads better on `panel`. Dark text takes a
/// little of the main color.
pub fn auto_text(panel: Rgb, accent: Rgb) -> Rgb {
    if contrast([1.0; 3], panel) >= contrast([0.0; 3], panel) {
        return [1.0; 3];
    }
    let tinted = accent.map(|v| v * 0.42);
    if contrast(tinted, panel) >= 6.5 {
        tinted
    } else if contrast(DARK_INK, panel) >= 4.5 {
        DARK_INK
    } else {
        [0.0; 3]
    }
}

/// The main color as it can be seen on a panel: a white accent on a white
/// card would vanish, so the text color stands in.
pub fn visible(accent: Rgb, look: &Look) -> Rgb {
    if contrast(accent, look.seen) < 1.3 { look.text } else { accent }
}

pub fn accent(c: &ShellConfig) -> Rgb {
    rgb(&c.accent).unwrap_or([1.0, 0.624, 0.431])
}

/// How each template comes: material, color, opacity and edge.
fn comes_with(template: &str, part: Part) -> (Material, &'static str, f32, Edge) {
    use {Edge::*, Material::*};
    match (template, part == Part::Island) {
        ("glass", false) => (Clear, "#160e26", 0.22, Shine),
        ("glass", true) => (Clear, "#080510", 0.78, Shine),
        ("black", false) => (Solid, "#0e0e0e", 1.0, Line),
        ("black", true) => (Solid, "#141414", 1.0, None),
        ("pink", _) => (Solid, "#ffffff", 1.0, None),
        (_, true) => (Solid, "#000000", 1.0, None),
        _ => (Frosted, "#1c122c", 0.42, Line),
    }
}

fn skin_of(c: &ShellConfig, part: Part) -> Option<&Skin> {
    let s = match part {
        Part::All => return None,
        Part::Island => &c.island_skin,
        Part::Dock => &c.dock_skin,
        Part::Widgets => &c.widgets_skin,
        Part::Center => &c.cc_skin,
    };
    s.own.then_some(s)
}

/// The look of a part, with your changes on top of the template's.
pub fn look(c: &ShellConfig, part: Part) -> Look {
    let own = skin_of(c, part);
    let word = |f: fn(&Skin) -> &String| own.map(f).filter(|s| !s.is_empty()).or(Some(f(&c.skin)).filter(|s| !s.is_empty())).map(String::as_str);
    let num = |f: fn(&Skin) -> i32| own.map(f).filter(|v| *v >= 0).or(Some(f(&c.skin)).filter(|v| *v >= 0));

    let (m0, color0, alpha0, edge0) = comes_with(&c.template, part);
    let my_material = match word(|s| &s.material) {
        Some("frosted") => Some(Material::Frosted),
        Some("clear") => Some(Material::Clear),
        Some("solid") => Some(Material::Solid),
        _ => None,
    };
    let my_color = word(|s| &s.color).and_then(rgb);
    let material = my_material.unwrap_or(m0);
    let color = my_color.or(rgb(color0)).unwrap_or([0.0; 3]);
    let accent = accent(c);
    // Text for a see-through amount: glass over a dark picture is dark, even
    // white glass.
    let through = |alpha: f32| match c.wall_bright {
        b if b >= 0 => mix([b.min(100) as f32 / 100.0; 3], color, alpha),
        _ => color,
    };
    let ink = |seen: Rgb| match word(|s| &s.text).and_then(rgb) {
        Some(t) => t,
        None if c.template == "pink" && my_color.is_none() => auto_text(seen, [0.898, 0.541, 0.663]),
        None => auto_text(seen, accent),
    };
    let pale = luminance(color) > 0.35;
    let alpha = match (num(|s| s.opacity), material) {
        (_, Material::Solid) => 1.0,
        (Some(o), _) => o.clamp(5, 100) as f32 / 100.0,
        (None, _) if my_material.is_none() && my_color.is_none() => alpha0,
        // Pale panels are a little fuller, so dark text stays readable.
        (None, Material::Frosted) => if pale { 0.62 } else { 0.42 },
        (None, Material::Clear) => if pale { 0.36 } else { 0.22 },
    };
    let seen = through(alpha);
    let text = ink(seen);
    let light = luminance(text) < 0.35;
    let edge = match word(|s| &s.edge) {
        Some("none") => Edge::None,
        Some("line") => Edge::Line,
        Some("shine") => Edge::Shine,
        _ if my_material.is_none() => edge0,
        _ => match material {
            Material::Frosted => Edge::Line,
            Material::Clear => Edge::Shine,
            Material::Solid => Edge::None,
        },
    };
    let blur = material != Material::Solid && word(|s| &s.blur) != Some("off");
    let round = num(|s| s.round).map(|r| r.clamp(0, 140) as f32 / 100.0).unwrap_or(1.0);
    Look { material, color, seen, alpha, blur, edge, text, light, round }
}

/// Writes a look down as a skin, so it no longer depends on the template.
pub fn as_skin(l: &Look) -> Skin {
    Skin {
        own: true,
        material: match l.material {
            Material::Frosted => "frosted",
            Material::Clear => "clear",
            Material::Solid => "solid",
        }
        .into(),
        blur: if l.blur || l.material == Material::Solid { String::new() } else { "off".into() },
        color: hex(l.color),
        text: String::new(),
        opacity: if l.material == Material::Solid { -1 } else { (l.alpha * 100.0).round() as i32 },
        edge: match l.edge {
            Edge::None => "none",
            Edge::Line => "line",
            Edge::Shine => "shine",
        }
        .into(),
        round: (l.round * 100.0).round() as i32,
    }
}

fn flag(s: &str, template: bool) -> bool {
    match s {
        "on" => true,
        "off" => false,
        _ => template,
    }
}

impl ShellConfig {
    fn pinkish(&self) -> bool {
        self.template == "pink"
    }
    pub fn has_bow_island(&self) -> bool {
        flag(&self.bow_island, self.pinkish())
    }
    pub fn has_bow_dock(&self) -> bool {
        flag(&self.bow_dock, self.pinkish())
    }
    pub fn has_bow_battery(&self) -> bool {
        flag(&self.bow_battery, self.pinkish())
    }
    /// Pink cheeks and a smile on the island.
    pub fn has_face(&self) -> bool {
        flag(&self.face, self.pinkish())
    }
    /// Every dock icon on the same soft tile.
    pub fn has_icon_tiles(&self) -> bool {
        flag(&self.icon_tiles, self.pinkish())
    }
    /// Lower, simpler cards: bars, and the week instead of the month.
    pub fn has_simple_cards(&self) -> bool {
        flag(&self.simple_cards, self.pinkish())
    }

    pub fn bow_rgb(&self) -> Rgb {
        rgb(&self.bow_color).unwrap_or_else(|| accent(self))
    }

    /// Space between cards, in pixels.
    pub fn spacing(&self) -> f32 {
        if self.gap < 0 { 14.0 } else { self.gap.clamp(4, 40) as f32 }
    }

    /// The big clock (and widgets without a card) sit on the wallpaper
    /// itself: white on dark pictures, dark on bright ones.
    pub fn clock_ink(&self) -> Rgb {
        if let Some(c) = rgb(&self.clock_color) {
            return c;
        }
        let bright = match self.wall_bright {
            b if b >= 0 => b >= 55,
            _ => self.wallpaper.to_lowercase().ends_with("pink bow.jpg") || self.wallpaper == "bow",
        };
        if bright { auto_text([1.0; 3], accent(self)) } else { [1.0; 3] }
    }

    /// Switches to another template's look but keeps everything else you
    /// chose: colors, wallpaper, widgets, decorations.
    pub fn wear(&mut self, id: &str) {
        let word = |b: bool| if b { "on".to_string() } else { "off".to_string() };
        self.bow_island = word(self.has_bow_island());
        self.bow_dock = word(self.has_bow_dock());
        self.bow_battery = word(self.has_bow_battery());
        self.face = word(self.has_face());
        self.icon_tiles = word(self.has_icon_tiles());
        self.simple_cards = word(self.has_simple_cards());
        self.template = id.to_string();
        let round = self.skin.round;
        self.skin = Skin { round, ..Skin::default() };
        for s in [&mut self.island_skin, &mut self.dock_skin, &mut self.widgets_skin, &mut self.cc_skin] {
            *s = Skin::default();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{builtin, BUILTIN};

    #[test]
    fn templates_look_as_designed() {
        let of = |id: &str, p| look(&builtin(id).unwrap(), p);
        let d = of("dark", Part::Dock);
        assert_eq!((d.material, d.alpha, d.edge, d.light, d.text), (Material::Frosted, 0.42, Edge::Line, false, [1.0; 3]));
        assert_eq!(of("dark", Part::Island).color, [0.0; 3]);
        assert_eq!(of("glass", Part::Center).edge, Edge::Shine);
        assert_eq!(of("black", Part::Widgets).material, Material::Solid);
        let p = of("pink", Part::Widgets);
        assert!(p.light && p.color == [1.0; 3] && !p.blur);
    }

    #[test]
    fn any_material_and_color_on_any_template_stays_readable() {
        for (id, _, _) in BUILTIN {
            for m in ["frosted", "clear", "solid"] {
                for col in ["#ffffff", "#000000", "#e58aa9", "#4fa8ff", "#ffd36e", "#808080", "#1c122c"] {
                    let mut c = builtin(id).unwrap();
                    c.skin.material = m.into();
                    c.skin.color = col.into();
                    for p in PARTS {
                        let l = look(&c, p);
                        assert_eq!(hex(l.color), col);
                        assert!(contrast(l.text, l.color) >= 4.5, "{id} {m} {col}");
                        assert!(contrast(visible(accent(&c), &l), l.color) >= 1.3);
                    }
                }
            }
        }
    }

    #[test]
    fn glass_text_suits_the_wallpaper() {
        let mut c = builtin("pink").unwrap();
        c.skin.material = "clear".into();
        c.wall_bright = 12;
        assert!(!look(&c, Part::Widgets).light);
        c.wall_bright = 93;
        assert!(look(&c, Part::Widgets).light);
        // Solid cards don't care what is behind them.
        c.skin.material = "solid".into();
        c.wall_bright = 0;
        assert!(look(&c, Part::Widgets).light);
        for b in (0..=100).step_by(5) {
            for id in ["dark", "glass", "black", "pink"] {
                let mut c = builtin(id).unwrap();
                c.wall_bright = b;
                let l = look(&c, Part::Dock);
                assert!(contrast(l.text, l.seen) >= 4.5, "{id} {b}");
            }
        }
    }

    #[test]
    fn one_part_can_differ_from_the_rest() {
        let mut c = builtin("pink").unwrap();
        c.skin.material = "clear".into();
        c.dock_skin = Skin { own: true, material: "solid".into(), color: "#000000".into(), ..Skin::default() };
        assert_eq!(look(&c, Part::Widgets).material, Material::Clear);
        assert_eq!((look(&c, Part::Dock).material, look(&c, Part::Dock).light), (Material::Solid, false));
        // Switched off, it follows the rest again.
        c.dock_skin.own = false;
        assert_eq!(look(&c, Part::Dock).material, Material::Clear);
    }

    #[test]
    fn wearing_another_look_keeps_the_bows() {
        let mut c = builtin("pink").unwrap();
        c.wear("glass");
        assert_eq!(look(&c, Part::Dock).material, Material::Clear);
        assert!(c.has_bow_dock() && c.has_simple_cards() && c.clock_font == "Nunito");
        let mut d = builtin("dark").unwrap();
        d.wear("pink");
        assert!(!d.has_bow_island() && look(&d, Part::Island).light);
    }

    #[test]
    fn a_written_down_look_is_the_same_look() {
        for (id, _, _) in BUILTIN {
            for p in PARTS {
                let l = look(&builtin(id).unwrap(), p);
                let mut c = builtin("dark").unwrap();
                c.widgets_skin = as_skin(&l);
                let r = look(&c, Part::Widgets);
                assert_eq!((r.material, r.edge, r.blur, r.light, hex(r.color)), (l.material, l.edge, l.blur, l.light, hex(l.color)));
                assert!((r.alpha - l.alpha).abs() < 0.01);
            }
        }
    }

    #[test]
    fn skins_survive_saving() {
        let mut c = builtin("glass").unwrap();
        c.skin.color = "#ff0000".into();
        c.dock_skin = Skin { own: true, opacity: 30, ..Skin::default() };
        c.bow_dock = "on".into();
        let back: ShellConfig = toml::from_str(&toml::to_string(&c).unwrap()).unwrap();
        assert_eq!(back, c);
    }
}
