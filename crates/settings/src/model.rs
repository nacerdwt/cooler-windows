//! Turns templates into what the screens show, and edits back into
//! templates. No Windows calls here, so it can be tested anywhere.

use crate::{Card, Deco, Draft, Piece, Skin, SkinEdit, Tpl, TplCard, T};
use cw_core::shell::{self, CustomWidget, ShellConfig};
use cw_core::style::{self, look, Edge, Look, Material, Part, Rgb, PARTS};
use cw_core::widgets::{bows_full, cells, custom_size, place, ring_radius, ring_text, fits_ring, shared_size, Rect};
use slint::{Color, Image, ModelRc, SharedString, VecModel};

pub fn color(hex: &str) -> Color {
    let h = hex.trim().trim_start_matches('#');
    let v = u32::from_str_radix(h.get(0..6).unwrap_or("ff9f6e"), 16).unwrap_or(0xff9f6e);
    Color::from_argb_encoded(0xff00_0000 | v)
}

pub fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

/// Where a wallpaper setting points, as the preview understands it.
pub fn wall_kind(w: &str) -> &'static str {
    let l = w.to_lowercase();
    if w.is_empty() || w == "current" {
        "current"
    } else if l.starts_with("solid:") || w == "black" {
        "black"
    } else if w == "dunes" || l.ends_with("\\dunes.jpg") || l.ends_with("sunset dunes.jpg") {
        "dunes"
    } else if w == "aurora" || l.ends_with("aurora.jpg") {
        "aurora"
    } else if w == "bow" || l.ends_with("pink bow.jpg") {
        "bow"
    } else if is_video(w) {
        "video"
    } else {
        "image"
    }
}

/// "When a window is open": 0 under windows, 1 hide and show on hover, 2 on top.
fn when(autohide: bool, on_top: bool) -> i32 {
    if autohide {
        1
    } else if on_top {
        2
    } else {
        0
    }
}

/// A template's wallpaper setting as the screens name it.
pub fn wall_to_ui(w: &str) -> String {
    match wall_kind(w) {
        "current" => "current".into(),
        "black" if w.eq_ignore_ascii_case("solid:#000000") || w == "black" => "black".into(),
        "dunes" => "dunes".into(),
        "aurora" => "aurora".into(),
        "bow" => "bow".into(),
        _ => w.to_string(),
    }
}

/// The screens' wallpaper name back as a template setting.
pub fn wall_from_ui(w: &str) -> String {
    match w {
        "current" => String::new(),
        "black" => "solid:#000000".into(),
        "dunes" => cw_core::config_dir().join(shell::WALL_DUNES).to_string_lossy().into_owned(),
        "aurora" => cw_core::config_dir().join(shell::WALL_AURORA).to_string_lossy().into_owned(),
        "bow" => cw_core::config_dir().join(shell::WALL_BOW).to_string_lossy().into_owned(),
        other => other.to_string(),
    }
}

/// A main color that suits a picture: the most common strong hue, made
/// bright enough to read as an accent. White for black-and-white pictures.
pub fn accent_from(px: &[u8]) -> String {
    // 12 hue buckets, weighted by how colorful each pixel is.
    let mut weight = [0f32; 12];
    let mut sum = [[0f32; 3]; 12];
    for c in px.chunks_exact(4) {
        let (r, g, b) = (c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        if sat < 0.25 || mx < 0.25 {
            continue;
        }
        let d = mx - mn;
        let h = if mx == r {
            ((g - b) / d).rem_euclid(6.0)
        } else if mx == g {
            (b - r) / d + 2.0
        } else {
            (r - g) / d + 4.0
        } / 6.0;
        let i = ((h * 12.0) as usize).min(11);
        let w = sat * mx;
        weight[i] += w;
        sum[i][0] += r * w;
        sum[i][1] += g * w;
        sum[i][2] += b * w;
    }
    let total: f32 = weight.iter().sum();
    let (best, w) = weight.iter().copied().enumerate().fold((0, 0.0), |a, (i, w)| if w > a.1 { (i, w) } else { a });
    if total < (px.len() / 4) as f32 * 0.02 || w <= 0.0 {
        return "#ffffff".into();
    }
    let (r, g, b) = (sum[best][0] / w, sum[best][1] / w, sum[best][2] / w);
    // Brighten so it glows on dark glass.
    let mx = r.max(g).max(b).max(0.001);
    let k = 0.95 / mx;
    let to = |v: f32| ((v * k).clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", to(r), to(g), to(b))
}

/// How bright the top left of a picture is, 0..100: that is where the clock
/// sits.
pub fn brightness(px: &[u8], w: usize) -> i32 {
    let h = if w > 0 { px.len() / 4 / w } else { 0 };
    let (mut sum, mut n) = (0f32, 0f32);
    for y in 0..(h * 2 / 5).max(1).min(h) {
        for x in 0..(w * 2 / 5).max(1).min(w) {
            let i = (y * w + x) * 4;
            sum += 0.2126 * px[i] as f32 + 0.7152 * px[i + 1] as f32 + 0.0722 * px[i + 2] as f32;
            n += 1.0;
        }
    }
    if n == 0.0 { -1 } else { (sum / n / 2.55).round() as i32 }
}

pub fn is_video(path: &str) -> bool {
    let l = path.to_lowercase();
    [".mp4", ".wmv", ".mov", ".m4v", ".avi", ".webm", ".mkv"].iter().any(|e| l.ends_with(e))
}

/// The desktop cards for the preview, placed and drawn like the desktop's.
/// Widgets you dragged show in their default spots: the preview's screen has
/// its own size.
pub fn cards(c: &ShellConfig, has_battery: bool) -> Vec<Card> {
    let l = look(c, Part::Widgets);
    let main = style::visible(part_accent(c, Part::Widgets), &l);
    let accent = rgb(main);
    let (simple, light) = (c.has_simple_cards(), l.light);
    let orange = if light { accent } else { color("#ffb06b") };
    let purple = if light { rgb(style::mix(main, l.text, 0.45)) } else { color("#c48bff") };
    let one = |label: &str, value: &str, pct: f32, color: Color| vec![Piece { label: label.into(), value: value.into(), pct, color, on: true, ..Default::default() }];
    let mut auto = c.clone();
    auto.widget_pos.clear();
    let mut out = Vec::new();
    for (id, r) in place(&auto, 1440.0, 900.0) {
        let (kind, title, bg, parts) = match id.as_str() {
            "clock" => continue,
            "sys" if simple => {
                let bar = |label: &str, pct: f32, y: f32| Piece {
                    label: label.into(),
                    value: format!("{}%", (pct * 100.0).round()).into(),
                    pct,
                    color: accent,
                    mode: 1,
                    x: 16.0,
                    y,
                    w: r.w - 32.0,
                    h: 30.0,
                    labels: true,
                    on: true,
                    ..Default::default()
                };
                ("sys", "Computer", 0, vec![bar("CPU", 0.18, 48.0), bar("RAM", 0.46, 88.0)])
            }
            "batt" if simple && has_battery => {
                let kind = if c.has_bow_battery() { "bows" } else { "level" };
                (kind, "Battery", 0, one("", "82%", if kind == "bows" { bows_full(82.0) as f32 } else { 0.82 }, accent))
            }
            "batt" if has_battery && c.has_bow_battery() => ("batt-bows", "Battery", 0, one("%", "82", bows_full(82.0) as f32, accent)),
            "cal" if simple => ("week", "This week", 0, Vec::new()),
            "sys" => {
                let ring = |label: &str, pct: f32, x: f32, color: Color| Piece {
                    label: label.into(),
                    value: format!("{}%", (pct * 100.0).round()).into(),
                    pct,
                    color,
                    mode: 0,
                    x,
                    y: 44.0,
                    w: 64.0,
                    h: 88.0,
                    size: 15.0,
                    r: 26.0,
                    labels: true,
                    on: true,
                };
                ("sys", "CPU & RAM", 0, vec![ring("CPU", 0.18, 16.0, orange), ring("RAM", 0.46, r.w - 80.0, purple)])
            }
            "batt" if has_battery => ("batt", "Battery", 0, one("%", "82", 0.82, color("#8be38f"))),
            "batt" => (if !simple { "uptime" } else if c.has_bow_battery() { "uptime-bow" } else { "uptime-low" }, "Up for", 0, one("h 12m", "3", 0.0, accent)),
            "cal" => ("cal", "", 0, Vec::new()),
            "net" => ("net", "Network", 0, Vec::new()),
            "storage" => ("storage", "Storage", 0, one("GB free", "200", 0.61, orange)),
            _ => {
                let Some(cw) = c.custom(&id) else { continue };
                out.push(Card { x: r.x, y: r.y, ..custom_card(cw, accent, c.spacing()) });
                continue;
            }
        };
        out.push(Card { kind: kind.into(), title: title.into(), x: r.x, y: r.y, w: r.w, h: r.h, bg, parts: ModelRc::new(VecModel::from(parts)) });
    }
    out
}

/// Sample values for a piece: label, value, and how full (below 0: no
/// percentage, so it is always a plain number).
fn demo(id: &str) -> (&'static str, &'static str, f32) {
    match id {
        "cpu" => ("CPU", "12%", 0.12),
        "ram" => ("RAM", "41%", 0.41),
        "batt" => ("Battery", "82%", 0.82),
        "time" => ("Time", "09:41", -1.0),
        "date" => ("Date", "Wed 16", -1.0),
        "net" => ("Network", "2.4 MB/s", 0.4),
        "disk" => ("Storage", "200 GB", 0.61),
        "music" => ("Music", "1:27", 0.38),
        _ => ("Uptime", "3h 12m", -1.0),
    }
}

/// The size every plain number in this widget gets.
fn number_for(cw: &CustomWidget, spots: &[Rect]) -> f32 {
    let plain = cw.pieces.iter().zip(spots).map(|(id, c)| (demo(id), c)).filter(|(d, _)| cw.show != "ring" || d.2 < 0.0 || !fits_ring(d.1));
    shared_size(plain.map(|(d, c)| (d.1, c)), cw.labels)
}

/// One piece in its cell, sized by the same rules as the desktop.
fn piece_in(id: &str, cell: &Rect, show: &str, labels: bool, tint: Color, number: f32) -> Piece {
    let (label, value, pct) = demo(id);
    let mode = match show {
        "bar" => 1,
        "ring" if pct >= 0.0 && fits_ring(value) => 0,
        _ => 2,
    };
    let r = ring_radius(cell, labels);
    let size = if mode == 0 { ring_text(value, r) } else { number };
    Piece { label: label.into(), value: value.into(), pct, color: tint, mode, x: cell.x, y: cell.y, w: cell.w, h: cell.h, size, r, labels, on: true }
}

fn bg_index(bg: &str) -> i32 {
    match bg {
        "solid" => 1,
        "none" => 2,
        _ => 0,
    }
}

/// One of your own widgets, at 0, 0.
pub fn custom_card(cw: &CustomWidget, tint: Color, gap: f32) -> Card {
    let (w, h) = custom_size(&cw.size, gap);
    let spots = cells(cw.pieces.len().min(cw.max_pieces()), w, h, cw.show == "bar");
    let number = number_for(cw, &spots);
    let parts: Vec<Piece> = cw.pieces.iter().zip(&spots).map(|(id, c)| piece_in(id, c, &cw.show, cw.labels, tint, number)).collect();
    Card { kind: "custom".into(), title: cw.name.clone().into(), x: 0.0, y: 0.0, w, h, bg: bg_index(&cw.bg), parts: ModelRc::new(VecModel::from(parts)) }
}

/// Every piece you can pick, in the builder's order.
pub const PIECES: [&str; 9] = ["cpu", "ram", "batt", "time", "date", "net", "disk", "music", "uptime"];

/// The builder's live card: all nine pieces, the picked ones in place and
/// the others waiting invisibly, so they can glide in and out.
pub fn builder_parts(cw: &CustomWidget, tint: Color, gap: f32) -> Vec<Piece> {
    let (w, h) = custom_size(&cw.size, gap);
    let spots = cells(cw.pieces.len(), w, h, cw.show == "bar");
    let number = number_for(cw, &spots);
    let mut spots = spots.into_iter();
    PIECES
        .iter()
        .map(|id| {
            if cw.pieces.iter().any(|p| p == id) {
                if let Some(c) = spots.next() {
                    return piece_in(id, &c, &cw.show, cw.labels, tint, number);
                }
            }
            let mid = Rect { x: w / 2.0 - 40.0, y: h / 2.0 - 30.0, w: 80.0, h: 80.0 };
            Piece { on: false, ..piece_in(id, &mid, &cw.show, cw.labels, tint, number) }
        })
        .collect()
}

/// A name made from the pieces: "CPU · Battery", or "Time".
pub fn auto_name(pieces: &[String]) -> String {
    match pieces.len() {
        0 => "My widget".into(),
        1..=3 => pieces.iter().map(|p| demo(p).0).collect::<Vec<_>>().join(" · "),
        n => format!("{} and {} more", demo(&pieces[0]).0, n - 1),
    }
}

fn rgb(c: Rgb) -> Color {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color::from_rgb_u8(b(c[0]), b(c[1]), b(c[2]))
}

fn rgba(c: Rgb, a: f32) -> Color {
    rgb(c).with_alpha(a.clamp(0.0, 1.0))
}

/// The main color of a part: its own, or the template's.
fn part_accent(c: &ShellConfig, part: Part) -> Rgb {
    let own = match part {
        Part::All => "",
        Part::Island => &c.island_color,
        Part::Dock => &c.dock_color,
        Part::Widgets => &c.widgets_color,
        Part::Center => &c.cc_color,
    };
    style::rgb(own).unwrap_or_else(|| style::accent(c))
}

/// Colors for one part of the preview. The preview can't blur what is
/// behind a panel, so frosted ones are drawn a little fuller instead.
fn skin(c: &ShellConfig, part: Part) -> Skin {
    let l = look(c, part);
    let main = style::visible(part_accent(c, part), &l);
    let alpha = if l.blur && l.material == Material::Frosted { l.alpha + (1.0 - l.alpha) * 0.45 } else { l.alpha };
    let pale = main.iter().all(|v| *v > 0.8);
    Skin {
        bg: rgba(l.color, alpha),
        fill: rgb(l.color),
        edge: match l.edge {
            Edge::None => Color::from_argb_u8(0, 0, 0, 0),
            Edge::Line if l.light => rgba(main, 0.3),
            Edge::Line => rgba([1.0; 3], if l.alpha > 0.99 { 0.06 } else { 0.16 }),
            Edge::Shine => rgba([1.0; 3], if l.light { 0.9 } else { 0.5 }),
        },
        ink: rgb(l.text),
        dim: rgba(l.text, if l.light { 0.78 } else { 0.66 }),
        // Quiet fills: a tint of the main color on light panels.
        wash: if !l.light { rgb([1.0; 3]) } else if pale { rgb(l.text) } else { rgb(main) },
        wash_k: if l.light && !pale { 1.7 } else { 1.0 },
        tint: rgb(main),
        deep: if l.light { rgb(style::mix(main, l.text, 0.45)) } else { rgb(main) },
        light: l.light,
        round: l.round,
    }
}

/// The preview's colors for things that sit straight on the wallpaper.
fn bare(c: &ShellConfig) -> Skin {
    let ink = c.clock_ink();
    Skin { ink: rgb(ink), dim: rgba(ink, 0.8), light: style::contrast(ink, [1.0; 3]) > 4.0, ..skin(c, Part::Widgets) }
}

/// Dresses the app window in the design on your desktop. Text is always
/// picked to be readable, whatever colors you chose.
pub fn paint(t: &T, c: &ShellConfig) {
    let l = look(c, Part::All);
    let chosen = style::rgb(&c.skin.text).filter(|x| style::contrast(*x, l.color) >= 4.5);
    let ink = chosen.unwrap_or_else(|| style::auto_text(l.color, style::accent(c)));
    let light = style::contrast(ink, [1.0; 3]) > style::contrast(ink, [0.0; 3]);
    let shown = Look { text: ink, light, seen: l.color, ..l };
    let main = style::visible(style::accent(c), &shown);
    let pale = main.iter().all(|v| *v > 0.8);
    let white = [1.0; 3];
    t.set_light(light);
    t.set_accent(rgb(main));
    t.set_ink(rgb(ink));
    t.set_ink_2(rgba(ink, if light { 0.8 } else { 0.66 }));
    t.set_ink_3(rgba(ink, if light { 0.64 } else { 0.5 }));
    t.set_wash_c(if !light { rgb(white) } else if pale { rgb(ink) } else { rgb(main) });
    t.set_wash_k(if light && !pale { 1.5 } else { 1.0 });
    t.set_pick(if !light { rgb(white) } else { rgb(style::mix(l.color, if pale { ink } else { main }, if pale { 0.16 } else { 0.55 })) });
    t.set_pick_ink(rgb([0.1, 0.06, 0.04]));
    t.set_hint(if light { rgb(style::mix(main, ink, 0.55)) } else { rgb(style::mix(main, white, 0.55)) });
    t.set_base(rgb(window_color(c)));
    let glassy = l.material == Material::Clear;
    t.set_veil(rgba(window_color(c), if light { 0.9 } else if glassy { 0.2 } else if l.material == Material::Solid { 0.96 } else { 0.5 }));
    let own = !c.skin.color.is_empty();
    t.set_panel(match l.material {
        _ if light => rgba(l.color, 0.85),
        Material::Clear if own => rgba(l.color, 0.36),
        Material::Clear => rgba(white, 0.08),
        Material::Frosted => rgba(l.color, 0.42),
        Material::Solid => rgb(l.color),
    });
    t.set_sheet(rgba(if light { l.color } else { style::mix(l.color, white, 0.03) }, 0.94));
    t.set_edge(if light { rgb(style::mix(l.color, if pale { ink } else { main }, 0.3)) } else { rgba(white, if glassy { 0.25 } else if l.material == Material::Solid { 0.06 } else { 0.12 }) });
    t.set_shadow(l.material != Material::Solid || light);
}

/// The app's background (and title bar).
pub fn window_color(c: &ShellConfig) -> Rgb {
    let l = look(c, Part::All);
    if style::auto_text(l.color, [0.0; 3]) != [1.0; 3] {
        let a = style::visible(style::accent(c), &Look { seen: l.color, ..l });
        style::mix(l.color, a, 0.15)
    } else {
        l.color.map(|v| v * if l.material == Material::Solid { 0.4 } else { 0.74 })
    }
}

// ---------------- the Design section ----------------

fn skin_mut(c: &mut ShellConfig, scope: usize) -> &mut style::Skin {
    match scope {
        1 => &mut c.island_skin,
        2 => &mut c.dock_skin,
        3 => &mut c.widgets_skin,
        4 => &mut c.cc_skin,
        _ => &mut c.skin,
    }
}

/// What the Design section shows for each part (0 = everything).
pub fn skin_edits(c: &ShellConfig) -> Vec<SkinEdit> {
    PARTS
        .iter()
        .enumerate()
        .map(|(i, part)| {
            let l = look(c, *part);
            let own = [None, Some(&c.island_skin), Some(&c.dock_skin), Some(&c.widgets_skin), Some(&c.cc_skin)][i].map(|s| s.own);
            let text_auto = c.skin.text.is_empty() && [None, Some(&c.island_skin), Some(&c.dock_skin), Some(&c.widgets_skin), Some(&c.cc_skin)][i].is_none_or(|s| !s.own || s.text.is_empty());
            SkinEdit {
                own: own.unwrap_or(true),
                material: l.material as i32,
                blur: l.blur,
                color: rgb(l.color),
                text_auto,
                text: rgb(l.text),
                clear: ((1.0 - l.alpha) * 100.0).round(),
                edge: l.edge as i32,
                round: (l.round * 100.0).round(),
                readable: style::contrast(l.text, l.seen) >= 3.0,
            }
        })
        .collect()
}

pub fn deco(c: &ShellConfig) -> Deco {
    Deco {
        bow_island: c.has_bow_island(),
        bow_dock: c.has_bow_dock(),
        bow_battery: c.has_bow_battery(),
        face: c.has_face(),
        tiles: c.has_icon_tiles(),
        simple: c.has_simple_cards(),
        gap: c.spacing(),
        bow_own: !c.bow_color.is_empty(),
        bow_c: rgb(c.bow_rgb()),
        clock_auto: c.clock_color.is_empty(),
        clock_c: rgb(c.clock_ink()),
    }
}

/// One change in the Design section: a switch, a choice or a slider.
pub fn design_num(c: &mut ShellConfig, scope: i32, what: &str, v: f32) {
    let scope = scope.clamp(0, 4) as usize;
    let word = |on: bool| if on { "on".to_string() } else { "off".to_string() };
    let on = v > 0.5;
    match what {
        "own" => {
            // Starts out looking exactly as it does now.
            let now = style::as_skin(&look(c, PARTS[scope]));
            let s = skin_mut(c, scope);
            *s = if on { now } else { style::Skin::default() };
        }
        "material" => {
            let s = skin_mut(c, scope);
            s.material = ["frosted", "clear", "solid"][(v as usize).min(2)].into();
            // The new material brings its own see-through amount, blur and edge.
            s.opacity = -1;
            s.edge.clear();
            s.blur.clear();
        }
        "blur" => skin_mut(c, scope).blur = word(on),
        "clear" => skin_mut(c, scope).opacity = (100.0 - v).round().clamp(5.0, 100.0) as i32,
        "edge" => skin_mut(c, scope).edge = ["none", "line", "shine"][(v as usize).min(2)].into(),
        "round" => skin_mut(c, scope).round = v.round().clamp(0.0, 140.0) as i32,
        "text-auto" => {
            let ink = style::hex(look(c, PARTS[scope]).text);
            skin_mut(c, scope).text = if on { String::new() } else { ink };
        }
        "gap" => c.gap = v.round().clamp(4.0, 40.0) as i32,
        "clock-auto" => c.clock_color = if on { String::new() } else { style::hex(c.clock_ink()) },
        "bow-own" => c.bow_color = if on { style::hex(c.bow_rgb()) } else { String::new() },
        "bow-island" => c.bow_island = word(on),
        "bow-dock" => c.bow_dock = word(on),
        "bow-battery" => c.bow_battery = word(on),
        "face" => c.face = word(on),
        "tiles" => c.icon_tiles = word(on),
        "simple" => c.simple_cards = word(on),
        _ => {}
    }
}

pub fn design_color(c: &mut ShellConfig, scope: i32, what: &str, v: Color) {
    let scope = scope.clamp(0, 4) as usize;
    match what {
        "panel" => skin_mut(c, scope).color = hex(v),
        "text" => skin_mut(c, scope).text = hex(v),
        "clock" => c.clock_color = hex(v),
        "bow" => c.bow_color = hex(v),
        _ => {}
    }
}

/// Another template's look, on everything or on one part.
pub fn wear(c: &mut ShellConfig, scope: i32, id: &str) {
    if scope <= 0 {
        c.wear(id);
    } else if let Some(from) = shell::builtin(id) {
        let scope = scope.min(4) as usize;
        let round = look(c, PARTS[scope]).round;
        *skin_mut(c, scope) = style::Skin { round: (round * 100.0).round() as i32, ..style::as_skin(&look(&from, PARTS[scope])) };
    }
}

/// "#ff9f6e", "ff9f6e" or "f96" as a color.
pub fn parse_hex(s: &str) -> Option<Color> {
    let h = s.trim().trim_start_matches('#').to_string();
    let long = if h.len() == 3 && h.is_ascii() { h.chars().flat_map(|c| [c, c]).collect() } else { h };
    style::rgb(&long).map(rgb)
}

/// A template as the mini desktop draws it. `wall_img` fills in your own
/// wallpaper (or the picture you chose).
pub fn tpl(c: &ShellConfig, wall_img: &Image, has_battery: bool) -> Tpl {
    let accent = color(&c.accent);
    let part = |s: &str| if s.is_empty() { accent } else { color(s) };
    let (g1, g2) = match c.glow_color.as_str() {
        "main" => (accent, accent),
        "white" => (Color::from_rgb_u8(255, 255, 255), Color::from_rgb_u8(0xd9, 0xd9, 0xd9)),
        _ => (part(&c.island_color), color("#4fa8ff")),
    };
    Tpl {
        theme: c.template.clone().into(),
        accent,
        island_tint: part(&c.island_color),
        dock_tint: if c.dock_color.is_empty() && !look(c, Part::Dock).light { Color::from_rgb_u8(255, 255, 255) } else { skin(c, Part::Dock).tint },
        si: skin(c, Part::Island),
        sd: skin(c, Part::Dock),
        sw: skin(c, Part::Widgets),
        sc: skin(c, Part::Center),
        sb: bare(c),
        thin_clock: c.clock_font.eq_ignore_ascii_case("Nunito"),
        bow: rgb(c.bow_rgb()),
        bow_island: c.has_bow_island(),
        bow_dock: c.has_bow_dock(),
        face: c.has_face(),
        tiles: c.has_icon_tiles(),
        gap: c.spacing(),
        widgets_tint: part(&c.widgets_color),
        cc_tint: part(&c.cc_color),
        wall: wall_kind(&c.wallpaper).into(),
        wall_img: wall_img.clone(),
        dim: c.wallpaper_dim as f32,
        island: c.island,
        eyes: c.eyes,
        eye_style: c.eye_style.clone().into(),
        isize: c.island_size.clone().into(),
        corner: c.corner,
        corner_pos: c.corner_pos.clone().into(),
        square: c.square_look.clone().into(),
        dock: c.dock,
        dsize: c.dock_size,
        clock: c.widgets.iter().any(|w| w == "clock"),
        cards: ModelRc::new(VecModel::from(cards(c, has_battery))),
        glow_island: c.glow_island,
        glow_dock: c.glow_dock,
        glow_widgets: c.glow_widgets,
        glow_cc: c.glow_cc,
        glow_edges: false,
        glow_windows: false,
        glow: g1,
        glow2: g2,
        cfont: c.clock_font.clone().into(),
        tfont: c.text_font.clone().into(),
    }
}

pub fn card(id: &str, c: &ShellConfig, active: bool, user: bool, wall_img: &Image, has_battery: bool) -> TplCard {
    let desc = shell::BUILTIN.iter().find(|(i, _, _)| *i == id).map(|(_, _, d)| d.to_string()).unwrap_or_else(|| describe(c));
    TplCard { id: id.into(), name: c.name.clone().into(), desc: desc.into(), tpl: tpl(c, wall_img, has_battery), active, user }
}

/// A short line for your own templates: "From Minimalist black · 4 widgets".
fn describe(c: &ShellConfig) -> String {
    let base = shell::BUILTIN.iter().find(|(i, _, _)| *i == c.template).map(|(_, n, _)| *n).unwrap_or("Dark glass");
    let n = c.widgets.len();
    format!("Based on {base}, {n} widget{}", if n == 1 { "" } else { "s" })
}

fn has(list: &[String], id: &str) -> bool {
    list.iter().any(|x| x == id)
}

/// The template's settings as the editor shows them.
pub fn draft(c: &ShellConfig) -> Draft {
    let accent = color(&c.accent);
    let part = |s: &str| (!s.is_empty(), if s.is_empty() { accent } else { color(s) });
    let (io, ic) = part(&c.island_color);
    let (dko, dkc) = part(&c.dock_color);
    let (wo, wc) = part(&c.widgets_color);
    let (co, cc) = part(&c.cc_color);
    Draft {
        name: c.name.clone().into(),
        theme: c.template.clone().into(),
        accent,
        accent_auto: c.accent_auto,
        island_own: io,
        island_c: ic,
        dock_own: dko,
        dock_c: dkc,
        widgets_own: wo,
        widgets_c: wc,
        cc_own: co,
        cc_c: cc,
        clock_font: c.clock_font.clone().into(),
        text_font: c.text_font.clone().into(),
        wall: wall_to_ui(&c.wallpaper).into(),
        dim: c.wallpaper_dim as f32,
        fit: match c.wallpaper_fit.as_str() {
            "fit" => 1,
            "center" => 2,
            _ => 0,
        },
        vid_pause: c.video_pause_fullscreen,
        vid_batt: c.video_on_battery,
        hide_taskbar: c.hide_taskbar,
        island: c.island,
        island_when: when(c.island_autohide, c.island_on_top),
        dock_when: when(c.dock_autohide, c.dock_on_top),
        eyes: c.eyes,
        eye_style: c.eye_style.clone().into(),
        isize: c.island_size.clone().into(),
        follow: c.follow_cursor,
        sleep: match c.sleep_after_min {
            0 => 3,
            1 => 0,
            10 => 2,
            _ => 1,
        },
        hover: if c.hover_shows == "nothing" { 1 } else { 0 },
        click_opens: c.click_opens,
        tab_notifications: has(&c.tabs, "notifications"),
        tab_clipboard: has(&c.tabs, "clipboard"),
        tab_sound: has(&c.tabs, "sound"),
        tab_widgets: has(&c.tabs, "widgets"),
        tab_tray: has(&c.tabs, "tray"),
        mood_startled: c.mood_startled,
        mood_blink: c.mood_blink,
        mood_sleepy: c.mood_sleepy,
        corner: c.corner,
        corner_pos: c.corner_pos.clone().into(),
        square: if c.square_look == "dot" { 1 } else { 0 },
        h_time: has(&c.header, "time"),
        cc_tray: c.cc_tray,
        h_date: has(&c.header, "date"),
        h_wifi: has(&c.header, "wifi"),
        h_battery: has(&c.header, "battery"),
        h_settings: has(&c.header, "settings"),
        t_wifi: has(&c.tiles, "wifi"),
        t_bluetooth: has(&c.tiles, "bluetooth"),
        t_focus: has(&c.tiles, "focus"),
        t_cast: has(&c.tiles, "cast"),
        t_screenshot: has(&c.tiles, "screenshot"),
        t_night: has(&c.tiles, "night"),
        t_airplane: has(&c.tiles, "airplane"),
        t_saver: has(&c.tiles, "saver"),
        t_hotspot: has(&c.tiles, "hotspot"),
        dock: c.dock,
        dsize: c.dock_size,
        magnify: (c.magnify * 100.0).round(),
        launch: match c.launch_anim.as_str() {
            "squash" => 1,
            "zoom" => 2,
            "none" => 3,
            _ => 0,
        },
        running_dot: c.running_dot,
        w_clock: has(&c.widgets, "clock"),
        w_sys: has(&c.widgets, "sys"),
        w_batt: has(&c.widgets, "batt"),
        w_cal: has(&c.widgets, "cal"),
        w_net: has(&c.widgets, "net"),
        w_storage: has(&c.widgets, "storage"),
        g_island: c.glow_island,
        g_dock: c.glow_dock,
        g_widgets: c.glow_widgets,
        g_cc: c.glow_cc,
        g_when: if c.glow_when == "always" { 1 } else { 0 },
        g_color: match c.glow_color.as_str() {
            "main" => 1,
            "white" => 2,
            _ => 0,
        },
        g_power: c.glow_power as f32,
    }
}

/// Writes the editor's settings back into a template (keeping what the
/// editor doesn't show, like your dock apps and custom widgets).
pub fn apply_draft(d: &Draft, base: &ShellConfig) -> ShellConfig {
    let mut c = base.clone();
    let part = |own: bool, col: Color| if own { hex(col) } else { String::new() };
    c.name = d.name.to_string();
    c.accent = hex(d.accent);
    c.accent_auto = d.accent_auto;
    c.island_color = part(d.island_own, d.island_c);
    c.dock_color = part(d.dock_own, d.dock_c);
    c.widgets_color = part(d.widgets_own, d.widgets_c);
    c.cc_color = part(d.cc_own, d.cc_c);
    c.clock_font = d.clock_font.to_string();
    c.text_font = d.text_font.to_string();
    c.wallpaper = wall_from_ui(&d.wall);
    c.wallpaper_dim = d.dim.round().clamp(0.0, 60.0) as u8;
    c.wallpaper_fit = ["fill", "fit", "center"][d.fit.clamp(0, 2) as usize].into();
    c.video_pause_fullscreen = d.vid_pause;
    c.video_on_battery = d.vid_batt;
    c.island = d.island;
    (c.island_autohide, c.island_on_top) = (d.island_when == 1, d.island_when == 2);
    (c.dock_autohide, c.dock_on_top) = (d.dock_when == 1, d.dock_when == 2);
    c.eyes = d.eyes;
    c.eye_style = d.eye_style.to_string();
    c.island_size = d.isize.to_string();
    c.follow_cursor = d.follow;
    c.sleep_after_min = [1, 5, 10, 0][d.sleep.clamp(0, 3) as usize];
    c.hover_shows = if d.hover == 1 { "nothing".into() } else { "music".into() };
    c.click_opens = d.click_opens;
    let pick = |pairs: &[(bool, &str)]| pairs.iter().filter(|(on, _)| *on).map(|(_, id)| id.to_string()).collect::<Vec<_>>();
    c.tabs = pick(&[(d.tab_notifications, "notifications"), (d.tab_clipboard, "clipboard"), (d.tab_sound, "sound"), (d.tab_widgets, "widgets"), (d.tab_tray, "tray")]);
    c.mood_startled = d.mood_startled;
    c.mood_blink = d.mood_blink;
    c.mood_sleepy = d.mood_sleepy;
    c.corner = d.corner;
    c.corner_pos = d.corner_pos.to_string();
    c.square_look = if d.square == 1 { "dot".into() } else { "square".into() };
    c.header = pick(&[(d.h_time, "time"), (d.h_date, "date"), (d.h_wifi, "wifi"), (d.h_battery, "battery"), (d.h_settings, "settings")]);
    c.cc_tray = d.cc_tray;
    c.tiles = pick(&[
        (d.t_wifi, "wifi"),
        (d.t_bluetooth, "bluetooth"),
        (d.t_focus, "focus"),
        (d.t_cast, "cast"),
        (d.t_screenshot, "screenshot"),
        (d.t_night, "night"),
        (d.t_airplane, "airplane"),
        (d.t_saver, "saver"),
        (d.t_hotspot, "hotspot"),
    ]);
    c.dock = d.dock;
    c.dock_size = d.dsize.round().clamp(32.0, 80.0);
    c.magnify = (d.magnify / 100.0).clamp(1.0, 2.2);
    c.launch_anim = ["hop", "squash", "zoom", "none"][d.launch.clamp(0, 3) as usize].into();
    c.running_dot = d.running_dot;
    // Built-in widgets keep their order; your own widgets keep theirs.
    let builtin_on = [("clock", d.w_clock), ("sys", d.w_sys), ("batt", d.w_batt), ("cal", d.w_cal), ("net", d.w_net), ("storage", d.w_storage)];
    let mut widgets: Vec<String> = builtin_on.iter().filter(|(_, on)| *on).map(|(id, _)| id.to_string()).collect();
    widgets.extend(base.widgets.iter().filter(|w| base.custom(w).is_some()).cloned());
    c.widgets = widgets;
    c.glow_island = d.g_island;
    c.glow_dock = d.g_dock;
    c.glow_widgets = d.g_widgets;
    c.glow_cc = d.g_cc;
    c.glow_when = if d.g_when == 1 { "always".into() } else { "react".into() };
    c.glow_color = ["rainbow", "main", "white"][d.g_color.clamp(0, 2) as usize].into();
    c.glow_power = d.g_power.round().clamp(10.0, 100.0) as u8;
    c
}

/// Shows or hides one widget, in both places the editor keeps them.
pub fn set_widget(d: &mut Draft, base: &mut ShellConfig, id: &str, on: bool) {
    match id {
        "clock" => d.w_clock = on,
        "sys" => d.w_sys = on,
        "batt" => d.w_batt = on,
        "cal" => d.w_cal = on,
        "net" => d.w_net = on,
        "storage" => d.w_storage = on,
        _ => {}
    }
    base.widgets.retain(|x| x != id);
    if on {
        base.widgets.push(id.to_string());
    }
}

/// A new widget from the builder.
pub fn custom_widget(name: &str, size: i32, pieces: &[bool], show: i32, bg: i32, labels: bool) -> CustomWidget {
    let size = ["s", "m", "l"][size.clamp(0, 2) as usize].to_string();
    let max = match size.as_str() {
        "s" => 2,
        "l" => 6,
        _ => 4,
    };
    let id = format!("custom-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0));
    let pieces: Vec<String> = PIECES.iter().zip(pieces.iter()).filter(|(_, on)| **on).map(|(id, _)| id.to_string()).take(max).collect();
    CustomWidget {
        id,
        name: if name.trim().is_empty() { auto_name(&pieces) } else { name.trim().to_string() },
        size,
        pieces,
        show: ["ring", "bar", "num"][show.clamp(0, 2) as usize].into(),
        bg: ["glass", "solid", "none"][bg.clamp(0, 2) as usize].into(),
        labels,
    }
}

pub fn piece_names(w: &CustomWidget) -> SharedString {
    w.pieces.iter().map(|p| demo(p).0).collect::<Vec<_>>().join(" · ").into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draft_round_trip_keeps_everything() {
        let mut c = shell::builtin("black").unwrap();
        c.custom.push(custom_widget("Mine", 1, &[true, false, true, false, false, false, false, false, false], 0, 0, true));
        c.widgets.push(c.custom[0].id.clone());
        c.dock_apps = vec!["C:\\x.lnk".into()];
        c.island_color = "#4fa8ff".into();
        let back = apply_draft(&draft(&c), &c);
        assert_eq!(back, c);
    }

    #[test]
    fn hiding_one_widget_really_hides_it() {
        let mut base = shell::builtin("dark").unwrap();
        base.custom.push(custom_widget("", 1, &[false, false, false, true, false, false, false, false, false], 0, 0, true));
        let mine = base.custom[0].id.clone();
        base.widgets.push(mine.clone());
        for id in ["clock", "sys", "batt", "cal", "net", "storage", mine.as_str()] {
            let (mut b, mut d) = (base.clone(), draft(&base));
            set_widget(&mut d, &mut b, id, false);
            let off = apply_draft(&d, &b);
            assert!(!off.widgets.iter().any(|w| w == id), "{id} is still there");
            assert_eq!(off.widgets.len(), base.widgets.len() - 1);
            set_widget(&mut d, &mut b, id, true);
            assert!(apply_draft(&d, &b).widgets.iter().any(|w| w == id), "{id} did not come back");
        }
    }

    #[test]
    fn names_follow_the_pieces() {
        let w = custom_widget(" ", 1, &[false, false, false, true, false, false, false, false, false], 0, 0, true);
        assert_eq!(w.name, "Time");
        assert_eq!(custom_widget("Mine", 1, &[true; 9], 0, 0, true).name, "Mine");
    }

    #[test]
    fn wall_names_round_trip() {
        for id in ["dark", "glass", "black", "pink"] {
            let c = shell::builtin(id).unwrap();
            assert_eq!(wall_from_ui(&wall_to_ui(&c.wallpaper)), c.wallpaper);
        }
        assert_eq!(wall_to_ui(""), "current");
        assert_eq!(wall_to_ui("D:\\a.png"), "D:\\a.png");
    }

    #[test]
    fn accent_picks_the_strong_color() {
        // Mostly dark blue-grey with a big orange patch.
        let mut px = Vec::new();
        for i in 0..1000 {
            if i % 3 == 0 {
                px.extend([240u8, 140, 60, 255]);
            } else {
                px.extend([30u8, 32, 40, 255]);
            }
        }
        let a = accent_from(&px);
        let r = u8::from_str_radix(&a[1..3], 16).unwrap();
        let b = u8::from_str_radix(&a[5..7], 16).unwrap();
        assert!(r > 200 && b < 120, "{a}");
        assert_eq!(accent_from(&[0, 0, 0, 255].repeat(100)), "#ffffff");
    }

    #[test]
    fn walls() {
        assert_eq!(wall_kind(""), "current");
        assert_eq!(wall_kind("solid:#000000"), "black");
        assert_eq!(wall_kind("C:\\Users\\x\\AppData\\Roaming\\CoolerWindows\\wallpapers\\Sunset dunes.jpg"), "dunes");
        assert_eq!(wall_kind("D:\\clips\\rain.MP4"), "video");
        assert_eq!(wall_kind("D:\\pics\\a.png"), "image");
    }

    #[test]
    fn cards_wrap_like_the_desktop() {
        let c = shell::builtin("dark").unwrap();
        let cards = cards(&c, false);
        assert_eq!(cards.len(), 5);
        assert_eq!(cards[0].y, 232.0);
        assert_eq!(cards[1].x, 44.0 + 173.0 + 14.0);
        // Calendar takes a whole row.
        assert_eq!(cards[2].w, 360.0);
        assert!(cards[2].y > cards[0].y);
    }

    #[test]
    fn design_changes_stick_and_can_be_undone() {
        let mut c = shell::builtin("pink").unwrap();
        design_num(&mut c, 0, "material", 1.0);
        assert_eq!(look(&c, Part::Widgets).material, Material::Clear);
        // A part switched to its own style looks the same at first.
        let before = look(&c, Part::Dock);
        design_num(&mut c, 2, "own", 1.0);
        assert_eq!(look(&c, Part::Dock).material, before.material);
        design_color(&mut c, 2, "panel", color("#102030"));
        assert!(!look(&c, Part::Dock).light && look(&c, Part::Widgets).light);
        design_num(&mut c, 2, "own", 0.0);
        assert!(look(&c, Part::Dock).light);
        // The editor's own settings don't disturb the design.
        assert_eq!(apply_draft(&draft(&c), &c), c);
        wear(&mut c, 0, "dark");
        assert!(c.has_bow_dock() && look(&c, Part::Dock).material == Material::Frosted);
        assert_eq!(hex(parse_hex("f96").unwrap()), "#ff9966");
        assert!(parse_hex("nope").is_none());
    }
}
