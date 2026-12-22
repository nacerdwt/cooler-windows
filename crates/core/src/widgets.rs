//! Where widgets go and how the pieces inside your own widgets are laid out.
//! The desktop, the live preview and the widget builder all use this, so
//! what you see while building is what lands on the desktop.

use crate::shell::ShellConfig;

/// Left edge of the default column.
pub const LEFT: f32 = 44.0;
/// A half-width card. Wide cards are two of these plus the gap.
pub const COL: f32 = 173.0;
/// The big clock's box: wide enough for any font, tall enough for its date.
pub const CLOCK: (f32, f32, f32, f32) = (38.0, 46.0, 420.0, 172.0);
const GRID_TOP: f32 = 232.0;
const TOP_NO_CLOCK: f32 = 54.0;
/// Free space kept at the bottom for the dock.
const BOTTOM: f32 = 96.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    /// Closer than `gap` counts as touching.
    pub fn hits(&self, o: &Rect, gap: f32) -> bool {
        self.x < o.x + o.w + gap && o.x < self.x + self.w + gap && self.y < o.y + o.h + gap && o.y < self.y + self.h + gap
    }
}

/// A widget's size on the desktop, or `None` if there is no such widget.
pub fn size(c: &ShellConfig, id: &str) -> Option<(f32, f32)> {
    let (col, wide) = (COL, COL * 2.0 + c.spacing());
    let simple = c.has_simple_cards();
    Some(match id {
        "clock" => (CLOCK.2, CLOCK.3),
        // Simple cards are lower, with the week instead of the whole month.
        "sys" | "batt" if simple => (col, 140.0),
        "cal" if simple => (wide, 140.0),
        "sys" | "batt" => (col, 166.0),
        "cal" => (wide, 172.0),
        "net" | "storage" => (col, 150.0),
        _ => custom_size(&c.custom(id)?.size, c.spacing()),
    })
}

/// Card size of your own widgets: "s", "m" or "l".
pub fn custom_size(size: &str, gap: f32) -> (f32, f32) {
    match size {
        "s" => (COL, 166.0),
        "l" => (COL * 2.0 + gap, 230.0),
        _ => (COL * 2.0 + gap, 166.0),
    }
}

/// The little bow of the Pink ribbon template, drawn on a 100 x 70 canvas:
/// tails first, then the loops, then the knot (x, y, w, h, radius).
pub const BOW_TAILS: [&str; 2] = ["M50 24C46 38 38 50 27 60L36 59L40 68C49 55 54 40 52 24Z", "M50 24C54 38 62 50 73 60L64 59L60 68C51 55 46 40 48 24Z"];
pub const BOW_LOOPS: [&str; 2] = ["M48 21C38 8 20 0 10 4C2 8 2 34 10 38C20 42 38 34 48 25Z", "M52 21C62 8 80 0 90 4C98 8 98 34 90 38C80 42 62 34 52 25Z"];
pub const BOW_KNOT: (f32, f32, f32, f32, f32) = (43.0, 14.0, 14.0, 17.0, 6.0);

/// How many of the battery's five bows are filled.
pub fn bows_full(percent: f32) -> usize {
    if percent <= 0.0 {
        return 0;
    }
    ((percent / 20.0).round() as usize).clamp(1, 5)
}

/// The seven days of this week, Monday first. `wd`: today's weekday
/// (Monday = 0); `len` and `prev`: days in this month and the one before.
pub fn week(day: i32, wd: i32, len: i32, prev: i32) -> [i32; 7] {
    std::array::from_fn(|i| {
        let d = day - wd + i as i32;
        if d < 1 {
            d + prev
        } else if d > len {
            d - len
        } else {
            d
        }
    })
}

/// Places every widget on a screen of `dw` x `dh`. Widgets you dragged stay
/// where you left them; the rest flow down in columns, skipping any spot
/// that is taken and never running off the bottom.
pub fn place(c: &ShellConfig, dw: f32, dh: f32) -> Vec<(String, Rect)> {
    let fit = |x: f32, y: f32, w: f32, h: f32| Rect { x: x.clamp(0.0, (dw - w).max(0.0)), y: y.clamp(0.0, (dh - h).max(0.0)), w, h };
    let mut spots: Vec<(String, Option<Rect>)> = Vec::new();
    for id in &c.widgets {
        let Some((w, h)) = size(c, id) else { continue };
        if spots.iter().any(|(i, _)| i == id) {
            continue;
        }
        spots.push((id.clone(), c.widget_at(id).map(|(x, y)| fit(x, y, w, h))));
    }
    let mut taken: Vec<Rect> = spots.iter().filter_map(|(_, r)| *r).collect();
    // The clock's default spot is outside the flow.
    if let Some((_, r @ None)) = spots.iter_mut().find(|(i, _)| i == "clock") {
        let at = fit(CLOCK.0, CLOCK.1, CLOCK.2, CLOCK.3);
        *r = Some(at);
        taken.push(at);
    }
    let clock = c.widgets.iter().any(|w| w == "clock") && c.widget_at("clock").is_none();
    let top = if clock { GRID_TOP } else { TOP_NO_CLOCK };
    let (col, gap) = (COL, c.spacing());
    for (id, r) in spots.iter_mut().filter(|(_, r)| r.is_none()) {
        let (w, h) = size(c, id).unwrap_or((col, 166.0));
        let mut found = None;
        // First level with the main column, then higher up if that is full.
        'search: for (column, from) in (0..8).map(|c| (c, top)).chain((1..8).map(|c| (c, TOP_NO_CLOCK))) {
            let left = LEFT + column as f32 * (col * 2.0 + gap * 2.0);
            if column > 0 && left + w > dw {
                continue;
            }
            let mut y = from;
            while y + h <= dh - BOTTOM {
                let xs: &[f32] = if w > col + 1.0 { &[0.0] } else { &[0.0, col + gap] };
                for dx in xs {
                    let at = Rect { x: left + dx, y, w, h };
                    if !taken.iter().any(|t| at.hits(t, gap - 1.0)) {
                        found = Some(at);
                        break 'search;
                    }
                }
                y += 2.0;
            }
        }
        let at = found.unwrap_or_else(|| fit(LEFT, top, w, h));
        taken.push(at);
        *r = Some(at);
    }
    spots.into_iter().filter_map(|(id, r)| r.map(|r| (id, r))).collect()
}

/// Space above the pieces (the title) and around them.
const TITLE: f32 = 40.0;
const PAD: f32 = 16.0;

/// Where each of `n` pieces goes inside a card of `w` x `h`. Rows that
/// aren't full are centered; a single piece sits in the middle of the card.
pub fn cells(n: usize, w: f32, h: f32, bars: bool) -> Vec<Rect> {
    if n == 0 {
        return Vec::new();
    }
    let gap = if bars { 22.0 } else { 8.0 };
    let (small, tall) = (w < 200.0, h > 200.0);
    let cols = if bars {
        if small || n <= 2 || (tall && n <= 3) {
            1
        } else {
            2
        }
    } else if small {
        n.min(2)
    } else if tall {
        match n {
            1..=3 => n,
            4 => 2,
            _ => 3,
        }
    } else {
        n.min(4)
    };
    let rows = n.div_ceil(cols);
    let cw = (w - PAD * 2.0 - gap * (cols - 1) as f32) / cols as f32;
    let area = h - TITLE - 14.0;
    // Bars keep a comfortable height and sit in the middle.
    let ch = if bars { (area / rows as f32).min(46.0) } else { area / rows as f32 };
    let top = TITLE + (area - ch * rows as f32) / 2.0;
    (0..n)
        .map(|i| {
            let (r, c) = (i / cols, i % cols);
            let in_row = if r == rows - 1 { n - r * cols } else { cols };
            if bars && in_row < cols {
                return Rect { x: PAD, y: top + ch * r as f32, w: w - PAD * 2.0, h: ch };
            }
            let left = PAD + (cols - in_row) as f32 * (cw + gap) / 2.0;
            Rect { x: left + c as f32 * (cw + gap), y: top + ch * r as f32, w: cw, h: ch }
        })
        .collect()
}

/// Height kept for the label under a ring or number.
pub const LABEL: f32 = 20.0;

/// About how wide a text is, in units of its size (semi-bold digits are
/// wide, dots and colons are narrow).
fn width_of(text: &str) -> f32 {
    text.chars()
        .map(|c| match c {
            '.' | ':' | ',' | ' ' | '/' | 'i' | 'l' => 0.36,
            '%' | 'M' | 'W' | 'm' => 0.92,
            _ => 0.65,
        })
        .sum::<f32>()
        .max(1.0)
}

/// Text size for a plain number so it always fits its cell.
pub fn number_size(text: &str, cell: &Rect, labels: bool) -> f32 {
    let room = cell.h - if labels { LABEL } else { 0.0 };
    (room * 0.5).min((cell.w - 2.0) / width_of(text)).clamp(12.0, 46.0)
}

/// One size for all the plain numbers of a card, so a row reads as a row.
pub fn shared_size<'a>(items: impl Iterator<Item = (&'a str, &'a Rect)>, labels: bool) -> f32 {
    items.map(|(t, c)| number_size(t, c, labels)).fold(46.0, f32::min)
}

/// Ring radius (to the middle of its line) for a cell.
pub fn ring_radius(cell: &Rect, labels: bool) -> f32 {
    let room = cell.h - if labels { LABEL } else { 0.0 };
    (room.min(cell.w) / 2.0 - 5.0).clamp(12.0, 38.0)
}

/// Only short values fit inside a ring ("82%", not "2.4 MB/s").
pub fn fits_ring(text: &str) -> bool {
    text.chars().count() <= 4
}

/// Text size inside a ring of radius `r`.
pub fn ring_text(text: &str, r: f32) -> f32 {
    ((r * 2.0 - 12.0) / width_of(text)).min(r * 0.56).clamp(8.5, 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::{builtin, CustomWidget, WidgetPos};

    fn overlaps(v: &[(String, Rect)]) -> bool {
        v.iter().enumerate().any(|(i, a)| v[i + 1..].iter().any(|b| a.1.hits(&b.1, 0.0)))
    }

    #[test]
    fn default_spots_match_the_design() {
        let c = builtin("dark").unwrap();
        let v = place(&c, 1920.0, 1080.0);
        let at = |id: &str| v.iter().find(|(i, _)| i == id).unwrap().1;
        assert_eq!((at("sys").x, at("sys").y), (44.0, 232.0));
        assert_eq!((at("batt").x, at("batt").y), (231.0, 232.0));
        assert_eq!(at("cal").x, 44.0);
        assert!(!overlaps(&v));
    }

    #[test]
    fn new_widgets_never_land_on_moved_ones_or_off_screen() {
        let mut c = builtin("dark").unwrap();
        c.widget_pos.push(WidgetPos { id: "cal".into(), x: 60.0, y: 240.0 });
        c.widget_pos.push(WidgetPos { id: "clock".into(), x: 840.0, y: 48.0 });
        for i in 0..5 {
            let id = format!("custom-{i}");
            c.custom.push(CustomWidget { id: id.clone(), size: ["s", "m", "l"][i % 3].into(), ..Default::default() });
            c.widgets.push(id);
        }
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (1536.0, 864.0)] {
            let v = place(&c, w, h);
            assert_eq!(v.len(), c.widgets.len());
            assert!(v.iter().all(|(_, r)| r.x >= 0.0 && r.y >= 0.0 && r.x + r.w <= w && r.y + r.h <= h), "{w}x{h}");
            if w > 1900.0 {
                assert!(!overlaps(&v), "{v:?}");
            }
        }
    }

    #[test]
    fn pieces_are_centered_and_inside() {
        for (w, h, max) in [(173.0, 166.0, 2), (360.0, 166.0, 4), (360.0, 230.0, 6)] {
            for bars in [false, true] {
                for n in 1..=max {
                    let v = cells(n, w, h, bars);
                    assert_eq!(v.len(), n);
                    let (l, r) = v.iter().fold((f32::MAX, 0f32), |a, c| (a.0.min(c.x), a.1.max(c.x + c.w)));
                    assert!((l - (w - r)).abs() < 0.01, "not centered: {n} in {w}x{h}");
                    let last = v.last().unwrap();
                    let row: Vec<_> = v.iter().filter(|c| c.y == last.y).collect();
                    let (l, r) = (row[0].x, row[row.len() - 1].x + row[0].w);
                    assert!((l - (w - r)).abs() < 0.01, "last row not centered: {n} in {w}x{h}");
                    assert!(v.iter().all(|c| c.y >= 40.0 && c.y + c.h <= h - 13.0));
                }
            }
        }
    }

    #[test]
    fn text_fits_its_cell() {
        for t in ["9:41", "Wed 16", "12.4 MB/s", "123h 04m", "Nothing"] {
            for n in 1..=4 {
                let c = cells(n, 360.0, 166.0, false)[0];
                let s = number_size(t, &c, true);
                assert!(width_of(t) * s <= c.w + 1.0, "{t} {n}");
            }
        }
    }

    #[test]
    fn weeks_cross_months() {
        // Wednesday 16 December 2026.
        assert_eq!(week(16, 2, 31, 30), [14, 15, 16, 17, 18, 19, 20]);
        // Friday 1 January 2027, and Thursday 31 December 2026.
        assert_eq!(week(1, 4, 31, 31), [28, 29, 30, 31, 1, 2, 3]);
        assert_eq!(week(31, 3, 31, 30), [28, 29, 30, 31, 1, 2, 3]);
        assert_eq!((bows_full(0.0), bows_full(3.0), bows_full(82.0), bows_full(100.0)), (0, 1, 4, 5));
    }
}
