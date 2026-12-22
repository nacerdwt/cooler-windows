//! Turns SVG path data (the `d="..."` strings from the design) into shapes
//! Direct2D can draw. Supports M L H V C S Q T A Z, absolute and relative.

use windows::core::Result;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows_numerics::Vector2;

#[derive(Debug, Clone, PartialEq)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Quad(f32, f32, f32, f32),
    Arc { rx: f32, ry: f32, rot: f32, large: bool, sweep: bool, x: f32, y: f32 },
    Close,
}

/// Parses path data into absolute segments.
pub fn parse(d: &str) -> Vec<Seg> {
    let mut out = Vec::new();
    let mut nums = Tokens { s: d.as_bytes(), i: 0 };
    let (mut cx, mut cy) = (0.0f32, 0.0f32);
    let (mut sx, mut sy) = (0.0f32, 0.0f32);
    let mut last_ctrl: Option<(f32, f32)> = None;
    let mut last_quad: Option<(f32, f32)> = None;
    let mut cmd = b'M';
    loop {
        nums.skip_sep();
        if nums.i >= nums.s.len() {
            break;
        }
        let ch = nums.s[nums.i];
        if ch.is_ascii_alphabetic() {
            cmd = ch;
            nums.i += 1;
            if cmd == b'Z' || cmd == b'z' {
                out.push(Seg::Close);
                cx = sx;
                cy = sy;
                last_ctrl = None;
                last_quad = None;
                continue;
            }
        }
        let rel = cmd.is_ascii_lowercase();
        let (ox, oy) = if rel { (cx, cy) } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            b'M' => {
                let (Some(x), Some(y)) = (nums.num(), nums.num()) else { break };
                cx = ox + x;
                cy = oy + y;
                sx = cx;
                sy = cy;
                out.push(Seg::Move(cx, cy));
                // Further pairs after M are lines.
                cmd = if rel { b'l' } else { b'L' };
                last_ctrl = None;
                last_quad = None;
            }
            b'L' => {
                let (Some(x), Some(y)) = (nums.num(), nums.num()) else { break };
                cx = ox + x;
                cy = oy + y;
                out.push(Seg::Line(cx, cy));
                last_ctrl = None;
                last_quad = None;
            }
            b'H' => {
                let Some(x) = nums.num() else { break };
                cx = ox + x;
                out.push(Seg::Line(cx, cy));
                last_ctrl = None;
                last_quad = None;
            }
            b'V' => {
                let Some(y) = nums.num() else { break };
                cy = oy + y;
                out.push(Seg::Line(cx, cy));
                last_ctrl = None;
                last_quad = None;
            }
            b'C' => {
                let v: Vec<f32> = (0..6).filter_map(|_| nums.num()).collect();
                if v.len() < 6 {
                    break;
                }
                let (x1, y1, x2, y2, x, y) = (ox + v[0], oy + v[1], ox + v[2], oy + v[3], ox + v[4], oy + v[5]);
                out.push(Seg::Cubic(x1, y1, x2, y2, x, y));
                last_ctrl = Some((x2, y2));
                last_quad = None;
                cx = x;
                cy = y;
            }
            b'S' => {
                let v: Vec<f32> = (0..4).filter_map(|_| nums.num()).collect();
                if v.len() < 4 {
                    break;
                }
                let (x1, y1) = match last_ctrl {
                    Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
                    None => (cx, cy),
                };
                let (x2, y2, x, y) = (ox + v[0], oy + v[1], ox + v[2], oy + v[3]);
                out.push(Seg::Cubic(x1, y1, x2, y2, x, y));
                last_ctrl = Some((x2, y2));
                last_quad = None;
                cx = x;
                cy = y;
            }
            b'Q' => {
                let v: Vec<f32> = (0..4).filter_map(|_| nums.num()).collect();
                if v.len() < 4 {
                    break;
                }
                let (x1, y1, x, y) = (ox + v[0], oy + v[1], ox + v[2], oy + v[3]);
                out.push(Seg::Quad(x1, y1, x, y));
                last_quad = Some((x1, y1));
                last_ctrl = None;
                cx = x;
                cy = y;
            }
            b'T' => {
                let (Some(x), Some(y)) = (nums.num(), nums.num()) else { break };
                let (x1, y1) = match last_quad {
                    Some((px, py)) => (2.0 * cx - px, 2.0 * cy - py),
                    None => (cx, cy),
                };
                let (x, y) = (ox + x, oy + y);
                out.push(Seg::Quad(x1, y1, x, y));
                last_quad = Some((x1, y1));
                last_ctrl = None;
                cx = x;
                cy = y;
            }
            b'A' => {
                let rx = nums.num();
                let ry = nums.num();
                let rot = nums.num();
                let large = nums.flag();
                let sweep = nums.flag();
                let x = nums.num();
                let y = nums.num();
                let (Some(rx), Some(ry), Some(rot), Some(large), Some(sweep), Some(x), Some(y)) = (rx, ry, rot, large, sweep, x, y) else { break };
                let (x, y) = (ox + x, oy + y);
                out.push(Seg::Arc { rx: rx.abs(), ry: ry.abs(), rot, large, sweep, x, y });
                cx = x;
                cy = y;
                last_ctrl = None;
                last_quad = None;
            }
            _ => break,
        }
    }
    out
}

struct Tokens<'a> {
    s: &'a [u8],
    i: usize,
}

impl Tokens<'_> {
    fn skip_sep(&mut self) {
        while self.i < self.s.len() && (self.s[self.i].is_ascii_whitespace() || self.s[self.i] == b',') {
            self.i += 1;
        }
    }
    /// Arc flags may be written without separators ("0 01 1" or "011").
    fn flag(&mut self) -> Option<bool> {
        self.skip_sep();
        let c = *self.s.get(self.i)?;
        if c == b'0' || c == b'1' {
            self.i += 1;
            Some(c == b'1')
        } else {
            None
        }
    }
    fn num(&mut self) -> Option<f32> {
        self.skip_sep();
        let start = self.i;
        let s = self.s;
        let mut i = self.i;
        if i < s.len() && (s[i] == b'-' || s[i] == b'+') {
            i += 1;
        }
        let mut dot = false;
        let mut digits = false;
        while i < s.len() {
            let c = s[i];
            if c.is_ascii_digit() {
                digits = true;
                i += 1;
            } else if c == b'.' && !dot {
                dot = true;
                i += 1;
            } else {
                break;
            }
        }
        if i < s.len() && (s[i] == b'e' || s[i] == b'E') {
            let mut j = i + 1;
            if j < s.len() && (s[j] == b'-' || s[j] == b'+') {
                j += 1;
            }
            if j < s.len() && s[j].is_ascii_digit() {
                i = j;
                while i < s.len() && s[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
        if !digits {
            return None;
        }
        self.i = i;
        std::str::from_utf8(&s[start..i]).ok()?.parse().ok()
    }
}

fn p(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

/// Builds a Direct2D path from SVG data. `filled` closes figures for filling.
pub fn geometry(f: &ID2D1Factory1, d: &str, filled: bool) -> Result<ID2D1PathGeometry1> {
    let segs = parse(d);
    let geo = unsafe { f.CreatePathGeometry()? };
    unsafe {
        let sink = geo.Open()?;
        sink.SetFillMode(D2D1_FILL_MODE_WINDING);
        let begin = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
        let mut open = false;
        for s in &segs {
            match *s {
                Seg::Move(x, y) => {
                    if open {
                        sink.EndFigure(if filled { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
                    }
                    sink.BeginFigure(p(x, y), begin);
                    open = true;
                }
                Seg::Line(x, y) => sink.AddLine(p(x, y)),
                Seg::Cubic(x1, y1, x2, y2, x, y) => sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(x1, y1), point2: p(x2, y2), point3: p(x, y) }),
                Seg::Quad(x1, y1, x, y) => sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: p(x1, y1), point2: p(x, y) }),
                Seg::Arc { rx, ry, rot, large, sweep, x, y } => sink.AddArc(&D2D1_ARC_SEGMENT {
                    point: p(x, y),
                    size: D2D_SIZE_F { width: rx, height: ry },
                    rotationAngle: rot,
                    sweepDirection: if sweep { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                    arcSize: if large { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                }),
                Seg::Close => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                }
            }
        }
        if open {
            sink.EndFigure(if filled { D2D1_FIGURE_END_CLOSED } else { D2D1_FIGURE_END_OPEN });
        }
        sink.Close()?;
    }
    Ok(geo)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_and_dots() {
        let s = parse("M12 3a9 9 0 1 0 0 18M15 10h.01");
        assert_eq!(s[0], Seg::Move(12.0, 3.0));
        assert!(matches!(s[1], Seg::Arc { x, y, large: true, sweep: false, .. } if x == 12.0 && y == 21.0));
        assert_eq!(s[2], Seg::Move(15.0, 10.0));
        assert_eq!(s[3], Seg::Line(15.01, 10.0));
    }

    #[test]
    fn packed_arc_flags_and_implicit_lines() {
        let s = parse("M4 4h7v7H4zM9 18a3 3 0 1 1-6 0a3 3 0 0 1 6 0z");
        assert_eq!(s[1], Seg::Line(11.0, 4.0));
        assert_eq!(s[2], Seg::Line(11.0, 11.0));
        assert_eq!(s[3], Seg::Line(4.0, 11.0));
        assert_eq!(s[4], Seg::Close);
        assert!(matches!(s[6], Seg::Arc { x, y, large: true, sweep: true, .. } if x == 3.0 && y == 18.0));
        let t = parse("M3 7.5A1.5 1.5 0 0 1 4.5 6H9l2 2h8.5");
        assert!(matches!(t[1], Seg::Arc { x, y, .. } if x == 4.5 && y == 6.0));
        assert_eq!(t[3], Seg::Line(11.0, 8.0));
        let u = parse("M10 10l5-5 4 4");
        assert_eq!(u[1], Seg::Line(15.0, 5.0));
        assert_eq!(u[2], Seg::Line(19.0, 9.0));
    }

    #[test]
    fn smooth_curves() {
        let s = parse("M0 0C1 1 2 2 3 3S5 5 6 6");
        assert_eq!(s[2], Seg::Cubic(4.0, 4.0, 5.0, 5.0, 6.0, 6.0));
    }
}
