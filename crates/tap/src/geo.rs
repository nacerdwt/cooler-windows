//! Where the pills go. Plain math, no Windows calls, so it's tested anywhere.
//!
//! All values are XAML units (DIPs): Windows scales them for the display.

/// The look the engine asks for, read from `taskbar-style.txt`.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub on: bool,
    pub shape: Shape,
    pub glass: bool,
    /// 0.1 to 1.0
    pub opacity: f64,
    pub light: bool,
}

impl Default for Wanted {
    fn default() -> Self {
        Wanted { on: false, shape: Shape::Full, glass: true, opacity: 1.0, light: false }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The Windows look, untouched.
    Full,
    /// The whole bar, rounded, with space around it.
    Floating,
    /// Round pills around the apps and the tray.
    Pill,
    /// A wider, softer-cornered pill, like a dock.
    Dock,
    /// Small, tight pills.
    Island,
}

/// Reads the engine's file: `key=value` lines. Unknown keys are ignored.
pub fn parse(text: &str) -> Wanted {
    let mut w = Wanted::default();
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "on" => w.on = v == "1",
            "style" => {
                w.shape = match v {
                    "float" => Shape::Floating,
                    "pill" => Shape::Pill,
                    "dock" => Shape::Dock,
                    "island" => Shape::Island,
                    _ => Shape::Full, // full, vertical (preview only), anything new
                }
            }
            "glass" => w.glass = v == "1",
            "opacity" => w.opacity = (v.parse::<f64>().unwrap_or(100.0) / 100.0).clamp(0.1, 1.0),
            "light" => w.light = v == "1",
            _ => {}
        }
    }
    w
}

/// A box in the taskbar: x, y, width, height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bx {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Bx {
    fn right(&self) -> f64 {
        self.x + self.w
    }
}

/// One pill to draw: its box and corner radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub b: Bx,
    pub radius: f64,
}

/// Buttons closer than this belong to the same pill.
const GROUP_GAP: f64 = 24.0;

struct Recipe {
    /// Space between the outer icons and the pill's ends.
    pad_x: f64,
    /// Space between the pill and the bar's top and bottom.
    inset_y: f64,
    /// Corner radius; `None` = fully round.
    radius: Option<f64>,
}

fn recipe(shape: Shape) -> Option<Recipe> {
    match shape {
        Shape::Full => None,
        Shape::Floating => Some(Recipe { pad_x: 8.0, inset_y: 4.0, radius: Some(12.0) }),
        Shape::Pill => Some(Recipe { pad_x: 8.0, inset_y: 4.0, radius: None }),
        Shape::Dock => Some(Recipe { pad_x: 12.0, inset_y: 2.0, radius: Some(14.0) }),
        Shape::Island => Some(Recipe { pad_x: 4.0, inset_y: 6.0, radius: None }),
    }
}

/// The margin for the whole-bar Floating shape: left, top, right, bottom.
pub fn floating_margin() -> (f64, f64, f64, f64) {
    (8.0, 4.0, 8.0, 4.0)
}

pub fn floating_radius() -> f64 {
    12.0
}

/// Groups the app buttons into islands and adds the tray as its own pill.
/// `apps` are the buttons' boxes, `tray` the clock-and-icons area,
/// `bar_h` the taskbar's height.
pub fn pills(shape: Shape, apps: &[Bx], tray: Option<Bx>, bar_h: f64) -> Vec<Pill> {
    let Some(r) = recipe(shape) else { return Vec::new() };
    if shape == Shape::Floating || bar_h <= 0.0 {
        return Vec::new();
    }
    let h = (bar_h - 2.0 * r.inset_y).max(8.0);
    let radius = r.radius.unwrap_or(h / 2.0).min(h / 2.0);
    let make = |left: f64, right: f64, pad: f64| Pill {
        b: Bx { x: (left - pad).round(), y: r.inset_y, w: (right - left + 2.0 * pad).round(), h },
        radius,
    };

    let mut sorted: Vec<Bx> = apps.iter().copied().filter(|b| b.w > 0.0).collect();
    sorted.sort_by(|a, b| a.x.total_cmp(&b.x));

    let mut out = Vec::new();
    let mut group: Option<(f64, f64)> = None;
    for b in sorted {
        group = match group {
            Some((l, rt)) if b.x - rt <= GROUP_GAP => Some((l, rt.max(b.right()))),
            Some((l, rt)) => {
                out.push(make(l, rt, r.pad_x));
                Some((b.x, b.right()))
            }
            None => Some((b.x, b.right())),
        };
    }
    if let Some((l, rt)) = group {
        out.push(make(l, rt, r.pad_x));
    }
    if let Some(t) = tray.filter(|t| t.w > 0.0) {
        let tray_pill = make(t.x, t.right(), 4.0);
        // Only if it doesn't run into an app pill.
        if out.iter().all(|p| tray_pill.b.x >= p.b.right() || tray_pill.b.right() <= p.b.x) {
            out.push(tray_pill);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bx(x: f64, w: f64) -> Bx {
        Bx { x, y: 4.0, w, h: 40.0 }
    }

    #[test]
    fn reads_the_engine_file() {
        let w = parse("on=1\nstyle=pill\nglass=0\nopacity=70\nlight=1\nnew_thing=5\n");
        assert_eq!(w, Wanted { on: true, shape: Shape::Pill, glass: false, opacity: 0.7, light: true });
        assert_eq!(parse("").on, false);
        assert_eq!(parse("on=1\nstyle=vertical").shape, Shape::Full);
    }

    #[test]
    fn apps_and_tray_get_separate_round_pills() {
        let apps = [bx(500.0, 44.0), bx(544.0, 44.0), bx(588.0, 44.0)];
        let p = pills(Shape::Pill, &apps, Some(bx(1700.0, 200.0)), 48.0);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].b, Bx { x: 492.0, y: 4.0, w: 148.0, h: 40.0 });
        assert_eq!(p[0].radius, 20.0);
        assert_eq!(p[1].b.x, 1696.0);
    }

    #[test]
    fn far_apart_buttons_make_two_islands() {
        // Widgets on the far left, apps in the middle.
        let apps = [bx(10.0, 44.0), bx(800.0, 44.0), bx(844.0, 44.0)];
        assert_eq!(pills(Shape::Island, &apps, None, 48.0).len(), 2);
    }

    #[test]
    fn full_and_floating_add_no_pills() {
        let apps = [bx(500.0, 44.0)];
        assert!(pills(Shape::Full, &apps, None, 48.0).is_empty());
        assert!(pills(Shape::Floating, &apps, None, 48.0).is_empty());
    }

    #[test]
    fn dock_radius_never_exceeds_half_height() {
        let p = pills(Shape::Dock, &[bx(0.0, 44.0)], None, 20.0);
        assert!(p[0].radius <= p[0].b.h / 2.0);
    }
}
