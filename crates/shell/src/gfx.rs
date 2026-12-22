//! Drawing foundation shared by every piece.
//!
//! Pieces are built from Windows composition visuals: the graphics card moves,
//! scales and fades them, so animations stay smooth and cost almost no CPU.
//! Text, icons and small images are drawn once with Direct2D into composition
//! surfaces and only redrawn when their content changes.
//!
//! All coordinates are in design pixels (the same numbers as the canvas). Each
//! window's root visual is scaled by the monitor's DPI scale.

use crate::svg;
use windows::core::{Interface, Result, HSTRING, PCWSTR};
use windows::Foundation::{Size, TimeSpan};
use windows::Graphics::DirectX::{DirectXAlphaMode, DirectXPixelFormat};
use windows::Win32::Foundation::{E_FAIL, HMODULE, POINT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::System::WinRT::Composition::{ICompositionDrawingSurfaceInterop, ICompositorInterop};
use windows::UI::Color;
use windows::UI::Composition::*;
use windows_numerics::{Matrix3x2, Vector2, Vector3};

/// sRGB color with straight alpha, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba(pub f32, pub f32, pub f32, pub f32);

impl Rgba {
    pub const WHITE: Rgba = Rgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Rgba = Rgba(0.0, 0.0, 0.0, 1.0);
    pub const CLEAR: Rgba = Rgba(0.0, 0.0, 0.0, 0.0);
    pub fn hex(s: &str) -> Rgba {
        let h = s.trim().trim_start_matches('#');
        let p = |i: usize| u8::from_str_radix(h.get(i..i + 2).unwrap_or("ff"), 16).unwrap_or(255) as f32 / 255.0;
        if h.len() >= 8 {
            Rgba(p(0), p(2), p(4), p(6))
        } else {
            Rgba(p(0), p(2), p(4), 1.0)
        }
    }
    pub const fn a(self, a: f32) -> Rgba {
        Rgba(self.0, self.1, self.2, a)
    }
    pub fn ui(self) -> Color {
        let c = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        Color { A: c(self.3), R: c(self.0), G: c(self.1), B: c(self.2) }
    }
    pub fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.0, g: self.1, b: self.2, a: self.3 }
    }
}

pub fn v2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
pub fn v3(x: f32, y: f32, z: f32) -> Vector3 {
    Vector3 { X: x, Y: y, Z: z }
}

/// Motion curves sampled from the design (CSS `linear()` easings).
#[derive(Clone, Copy, Debug)]
pub enum Curve {
    /// Opening a panel: quick start, small overshoot (594 ms in the design).
    Open,
    /// Closing a panel: no overshoot (391 ms).
    Close,
    /// Popping in: a livelier overshoot.
    Pop,
    /// Plain ease-out, for small follow movements.
    Out,
    /// Constant speed.
    Linear,
}

const OPEN: [f32; 31] = [
    0.0, 0.035, 0.12, 0.234, 0.358, 0.481, 0.596, 0.698, 0.785, 0.856, 0.912, 0.954, 0.985, 1.007, 1.02, 1.028, 1.031, 1.031,
    1.029, 1.026, 1.022, 1.018, 1.015, 1.011, 1.008, 1.006, 1.004, 1.002, 1.001, 1.0, 1.0,
];
const CLOSE: [f32; 31] = [
    0.0, 0.025, 0.085, 0.164, 0.251, 0.339, 0.424, 0.502, 0.574, 0.637, 0.693, 0.742, 0.784, 0.82, 0.85, 0.876, 0.897, 0.915,
    0.93, 0.943, 0.953, 0.961, 0.969, 0.974, 0.979, 0.983, 0.986, 0.989, 0.991, 0.993, 1.0,
];
const POP: [f32; 31] = [
    0.0, 0.049, 0.167, 0.322, 0.485, 0.64, 0.775, 0.884, 0.967, 1.025, 1.061, 1.079, 1.084, 1.079, 1.069, 1.056, 1.042, 1.029,
    1.018, 1.009, 1.002, 0.998, 0.995, 0.993, 0.993, 0.993, 0.994, 0.995, 0.997, 0.998, 1.0,
];
const OUT: [f32; 11] = [0.0, 0.29, 0.52, 0.68, 0.8, 0.88, 0.93, 0.965, 0.985, 0.996, 1.0];
const LINEAR: [f32; 2] = [0.0, 1.0];

impl Curve {
    fn samples(self) -> &'static [f32] {
        match self {
            Curve::Open => &OPEN,
            Curve::Close => &CLOSE,
            Curve::Pop => &POP,
            Curve::Out => &OUT,
            Curve::Linear => &LINEAR,
        }
    }
}

/// A value to animate to.
#[derive(Clone, Copy, Debug)]
pub enum To {
    S(f32),
    V2(Vector2),
    V3(Vector3),
}

pub fn ms(n: u32) -> TimeSpan {
    TimeSpan { Duration: n as i64 * 10_000 }
}

/// Font weights used in the design.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Weight {
    Light,
    Regular,
    Medium,
    SemiBold,
    Bold,
}

/// A piece of measured text, ready to draw.
pub struct Text {
    pub layout: IDWriteTextLayout,
    pub w: f32,
    pub h: f32,
}

pub struct Gfx {
    pub c: Compositor,
    d2d_factory: ID2D1Factory1,
    dwrite: IDWriteFactory,
    fonts: Option<IDWriteFontCollection>,
    /// Font families from your template (text, and the big clocks).
    text_family: std::cell::RefCell<String>,
    clock_family: std::cell::RefCell<String>,
    gdev: CompositionGraphicsDevice,
    round: ID2D1StrokeStyle1,
    linear: LinearEasingFunction,
}

/// The fonts inside the program: Inter, and Nunito for Pink ribbon.
static BUNDLED: [(&str, &[u8]); 9] = [
    ("Inter-Regular", include_bytes!("../../settings/ui/fonts/Inter-Regular.ttf")),
    ("Inter-Medium", include_bytes!("../../settings/ui/fonts/Inter-Medium.ttf")),
    ("Inter-SemiBold", include_bytes!("../../settings/ui/fonts/Inter-SemiBold.ttf")),
    ("Inter-Bold", include_bytes!("../../settings/ui/fonts/Inter-Bold.ttf")),
    ("Nunito-Light", include_bytes!("../../settings/ui/fonts/Nunito-Light.ttf")),
    ("Nunito-Regular", include_bytes!("../../settings/ui/fonts/Nunito-Regular.ttf")),
    ("Nunito-Medium", include_bytes!("../../settings/ui/fonts/Nunito-Medium.ttf")),
    ("Nunito-SemiBold", include_bytes!("../../settings/ui/fonts/Nunito-SemiBold.ttf")),
    ("Nunito-Bold", include_bytes!("../../settings/ui/fonts/Nunito-Bold.ttf")),
];

fn create_d3d(kind: D3D_DRIVER_TYPE) -> Result<ID3D11Device> {
    let mut dev = None;
    unsafe {
        D3D11CreateDevice(
            None,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            None,
            D3D11_SDK_VERSION,
            Some(&mut dev),
            None,
            None,
        )?;
    }
    dev.ok_or_else(|| windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL))
}

impl Gfx {
    pub fn new() -> Result<Gfx> {
        let c = Compositor::new()?;
        let d3d = create_d3d(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| create_d3d(D3D_DRIVER_TYPE_WARP))?;
        let dxgi: IDXGIDevice = d3d.cast()?;
        let d2d_factory: ID2D1Factory1 = unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? };
        let d2d_device = unsafe { d2d_factory.CreateDevice(&dxgi)? };
        let interop: ICompositorInterop = c.cast()?;
        let gdev = unsafe { interop.CreateGraphicsDevice(&d2d_device)? };
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        let fonts = load_inter(&dwrite).map_err(|e| crate::app::log(&format!("The Inter font is not available, using Segoe UI: {e}"))).ok();
        let round = unsafe {
            d2d_factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES1 {
                    transformType: D2D1_STROKE_TRANSFORM_TYPE_NORMAL,
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 10.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?
        };
        let linear = c.CreateLinearEasingFunction()?;
        let text_family = std::cell::RefCell::new("Inter".to_string());
        let clock_family = std::cell::RefCell::new("Inter".to_string());
        Ok(Gfx { c, d2d_factory, dwrite, fonts, text_family, clock_family, gdev, round, linear })
    }

    // ---------- visuals ----------

    pub fn container(&self) -> Result<ContainerVisual> {
        self.c.CreateContainerVisual()
    }

    pub fn sprite(&self, x: f32, y: f32, w: f32, h: f32) -> Result<SpriteVisual> {
        let s = self.c.CreateSpriteVisual()?;
        s.SetOffset(v3(x, y, 0.0))?;
        s.SetSize(v2(w, h))?;
        Ok(s)
    }

    pub fn color(&self, c: Rgba) -> Result<CompositionColorBrush> {
        self.c.CreateColorBrushWithColor(c.ui())
    }

    /// Solid sprite.
    pub fn fill(&self, x: f32, y: f32, w: f32, h: f32, c: Rgba) -> Result<SpriteVisual> {
        let s = self.sprite(x, y, w, h)?;
        s.SetBrush(&self.color(c)?)?;
        Ok(s)
    }

    /// Rounded clip that can be resized and re-rounded with animations.
    pub fn round_clip(&self, w: f32, h: f32, r: f32) -> Result<(CompositionGeometricClip, CompositionRoundedRectangleGeometry)> {
        let g = self.c.CreateRoundedRectangleGeometry()?;
        g.SetSize(v2(w, h))?;
        g.SetCornerRadius(v2(r, r))?;
        let clip = self.c.CreateGeometricClipWithGeometry(&g)?;
        Ok((clip, g))
    }

    /// The blurred view of whatever is behind the window (Windows' own frosted glass).
    pub fn backdrop(&self) -> Result<CompositionBrush> {
        Ok(self.c.CreateHostBackdropBrush()?.cast()?)
    }

    // ---------- animation ----------

    /// Animate any composition property from its current value to `to`.
    pub fn anim<T: Interface>(&self, obj: &T, prop: &str, to: To, curve: Curve, dur_ms: u32) -> Result<()> {
        self.anim_delay(obj, prop, to, curve, dur_ms, 0)
    }

    pub fn anim_delay<T: Interface>(&self, obj: &T, prop: &str, to: To, curve: Curve, dur_ms: u32, delay_ms: u32) -> Result<()> {
        let obj: CompositionObject = obj.cast()?;
        let ks = curve.samples();
        let n = (ks.len() - 1) as f32;
        let expr = |k: f32| HSTRING::from(format!("this.StartingValue + (F - this.StartingValue) * {k:.4}"));
        let a: CompositionAnimation = match to {
            To::S(v) => {
                let a = self.c.CreateScalarKeyFrameAnimation()?;
                a.SetScalarParameter(&HSTRING::from("F"), v)?;
                for (i, k) in ks.iter().enumerate() {
                    a.InsertExpressionKeyFrameWithEasingFunction(i as f32 / n, &expr(*k), &self.linear)?;
                }
                a.SetDuration(ms(dur_ms.max(1)))?;
                if delay_ms > 0 {
                    a.SetDelayTime(ms(delay_ms))?;
                }
                a.cast()?
            }
            To::V2(v) => {
                let a = self.c.CreateVector2KeyFrameAnimation()?;
                a.SetVector2Parameter(&HSTRING::from("F"), v)?;
                for (i, k) in ks.iter().enumerate() {
                    a.InsertExpressionKeyFrameWithEasingFunction(i as f32 / n, &expr(*k), &self.linear)?;
                }
                a.SetDuration(ms(dur_ms.max(1)))?;
                if delay_ms > 0 {
                    a.SetDelayTime(ms(delay_ms))?;
                }
                a.cast()?
            }
            To::V3(v) => {
                let a = self.c.CreateVector3KeyFrameAnimation()?;
                a.SetVector3Parameter(&HSTRING::from("F"), v)?;
                for (i, k) in ks.iter().enumerate() {
                    a.InsertExpressionKeyFrameWithEasingFunction(i as f32 / n, &expr(*k), &self.linear)?;
                }
                a.SetDuration(ms(dur_ms.max(1)))?;
                if delay_ms > 0 {
                    a.SetDelayTime(ms(delay_ms))?;
                }
                a.cast()?
            }
        };
        obj.StartAnimation(&HSTRING::from(prop), &a)
    }

    /// A value that keeps turning forever (used for the glow).
    pub fn spin<T: Interface>(&self, obj: &T, prop: &str, period_ms: u32) -> Result<()> {
        let obj: CompositionObject = obj.cast()?;
        let a = self.c.CreateScalarKeyFrameAnimation()?;
        a.InsertKeyFrameWithEasingFunction(0.0, 0.0, &self.linear)?;
        a.InsertKeyFrameWithEasingFunction(1.0, 360.0, &self.linear)?;
        a.SetDuration(ms(period_ms))?;
        a.SetIterationBehavior(AnimationIterationBehavior::Forever)?;
        obj.StartAnimation(&HSTRING::from(prop), &a)
    }

    /// Plays a sequence of (progress, value) scalar keys once, e.g. a blink.
    pub fn keys_s<T: Interface>(&self, obj: &T, prop: &str, keys: &[(f32, f32)], dur_ms: u32) -> Result<()> {
        let obj: CompositionObject = obj.cast()?;
        let a = self.c.CreateScalarKeyFrameAnimation()?;
        for (k, v) in keys {
            a.InsertKeyFrameWithEasingFunction(*k, *v, &self.linear)?;
        }
        a.SetDuration(ms(dur_ms))?;
        obj.StartAnimation(&HSTRING::from(prop), &a)
    }

    pub fn keys_v3<T: Interface>(&self, obj: &T, prop: &str, keys: &[(f32, Vector3)], dur_ms: u32) -> Result<()> {
        let obj: CompositionObject = obj.cast()?;
        let a = self.c.CreateVector3KeyFrameAnimation()?;
        let ease = self.c.CreateCubicBezierEasingFunction(v2(0.45, 0.0), v2(0.55, 1.0))?;
        for (k, v) in keys {
            a.InsertKeyFrameWithEasingFunction(*k, *v, &ease)?;
        }
        a.SetDuration(ms(dur_ms))?;
        obj.StartAnimation(&HSTRING::from(prop), &a)
    }

    /// Ties a property to a live formula the compositor works out every
    /// frame (`refs` name the objects the formula reads, like "p").
    pub fn expr<T: Interface>(&self, obj: &T, prop: &str, formula: &str, refs: &[(&str, &CompositionObject)]) -> Result<()> {
        let obj: CompositionObject = obj.cast()?;
        let e = self.c.CreateExpressionAnimationWithExpression(&HSTRING::from(formula))?;
        for (name, r) in refs {
            e.SetReferenceParameter(&HSTRING::from(*name), *r)?;
        }
        obj.StartAnimation(&HSTRING::from(prop), &e)
    }

    pub fn stop<T: Interface>(&self, obj: &T, prop: &str) {
        if let Ok(o) = obj.cast::<CompositionObject>() {
            let _ = o.StopAnimation(&HSTRING::from(prop));
        }
    }

    // ---------- drawing ----------

    /// Creates a surface of `w` x `h` design pixels at `scale` and draws into it.
    pub fn draw(&self, w: f32, h: f32, scale: f32, paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<CompositionDrawingSurface> {
        let pw = (w * scale).ceil().max(1.0);
        let ph = (h * scale).ceil().max(1.0);
        let surf = self.gdev.CreateDrawingSurface(
            Size { Width: pw, Height: ph },
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            DirectXAlphaMode::Premultiplied,
        )?;
        self.redraw(&surf, scale, paint)?;
        Ok(surf)
    }

    /// Draws again into an existing surface (same size).
    pub fn redraw(&self, surf: &CompositionDrawingSurface, scale: f32, paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<()> {
        let interop: ICompositionDrawingSurfaceInterop = surf.cast()?;
        let mut off = POINT::default();
        let ctx: ID2D1DeviceContext = unsafe { interop.BeginDraw(None, &mut off)? };
        unsafe {
            ctx.SetTransform(&Matrix3x2 { M11: scale, M12: 0.0, M21: 0.0, M22: scale, M31: off.x as f32, M32: off.y as f32 });
            ctx.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            ctx.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            ctx.Clear(Some(&Rgba::CLEAR.d2d()));
        }
        let r = paint(&ctx);
        unsafe { interop.EndDraw()? };
        r
    }

    /// A sprite showing a freshly drawn surface.
    pub fn painted(&self, x: f32, y: f32, w: f32, h: f32, scale: f32, paint: impl FnOnce(&ID2D1DeviceContext) -> Result<()>) -> Result<(SpriteVisual, CompositionDrawingSurface)> {
        let surf = self.draw(w, h, scale, paint)?;
        let s = self.sprite(x, y, w, h)?;
        let b = self.c.CreateSurfaceBrushWithSurface(&surf)?;
        b.SetStretch(CompositionStretch::Fill)?;
        s.SetBrush(&b)?;
        Ok((s, surf))
    }

    pub fn brush(&self, ctx: &ID2D1DeviceContext, c: Rgba) -> Result<ID2D1SolidColorBrush> {
        unsafe { ctx.CreateSolidColorBrush(&c.d2d(), None) }
    }

    pub fn round_rect(&self, ctx: &ID2D1DeviceContext, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgba) -> Result<()> {
        let b = self.brush(ctx, c)?;
        unsafe {
            ctx.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r },
                &b,
            );
        }
        Ok(())
    }

    pub fn round_stroke(&self, ctx: &ID2D1DeviceContext, x: f32, y: f32, w: f32, h: f32, r: f32, width: f32, c: Rgba) -> Result<()> {
        let b = self.brush(ctx, c)?;
        unsafe {
            ctx.DrawRoundedRectangle(
                &D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r },
                &b,
                width,
                &self.round,
            );
        }
        Ok(())
    }

    pub fn circle(&self, ctx: &ID2D1DeviceContext, cx: f32, cy: f32, r: f32, c: Rgba) -> Result<()> {
        let b = self.brush(ctx, c)?;
        unsafe { ctx.FillEllipse(&D2D1_ELLIPSE { point: v2(cx, cy), radiusX: r, radiusY: r }, &b) };
        Ok(())
    }

    pub fn line(&self, ctx: &ID2D1DeviceContext, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Rgba) -> Result<()> {
        let b = self.brush(ctx, c)?;
        unsafe { ctx.DrawLine(v2(x0, y0), v2(x1, y1), &b, width, &self.round) };
        Ok(())
    }

    /// Arc around a center, from `start` degrees (0 = top, clockwise) for `sweep` degrees.
    pub fn arc(&self, ctx: &ID2D1DeviceContext, cx: f32, cy: f32, r: f32, start: f32, sweep: f32, width: f32, c: Rgba) -> Result<()> {
        if sweep <= 0.01 {
            return Ok(());
        }
        let sweep = sweep.min(359.9);
        let pt = |deg: f32| {
            let a = (deg - 90.0).to_radians();
            v2(cx + r * a.cos(), cy + r * a.sin())
        };
        let geo = unsafe { self.d2d_factory.CreatePathGeometry()? };
        unsafe {
            let sink = geo.Open()?;
            sink.BeginFigure(pt(start), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: pt(start + sweep),
                size: D2D_SIZE_F { width: r, height: r },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if sweep > 180.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
        }
        let b = self.brush(ctx, c)?;
        unsafe { ctx.DrawGeometry(&geo, &b, width, &self.round) };
        Ok(())
    }

    /// A polyline (used for the network graph).
    pub fn polyline(&self, ctx: &ID2D1DeviceContext, pts: &[(f32, f32)], width: f32, c: Rgba) -> Result<()> {
        if pts.len() < 2 {
            return Ok(());
        }
        let geo = unsafe { self.d2d_factory.CreatePathGeometry()? };
        unsafe {
            let sink = geo.Open()?;
            sink.BeginFigure(v2(pts[0].0, pts[0].1), D2D1_FIGURE_BEGIN_HOLLOW);
            for p in &pts[1..] {
                sink.AddLine(v2(p.0, p.1));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
        }
        let b = self.brush(ctx, c)?;
        unsafe { ctx.DrawGeometry(&geo, &b, width, &self.round) };
        Ok(())
    }

    /// Draws an SVG path (24x24 icon space) stroked like the design's icons.
    pub fn icon(&self, ctx: &ID2D1DeviceContext, d: &str, x: f32, y: f32, size: f32, stroke: f32, c: Rgba) -> Result<()> {
        let geo = svg::geometry(&self.d2d_factory, d, false)?;
        let b = self.brush(ctx, c)?;
        let k = size / 24.0;
        unsafe {
            let mut old = Matrix3x2::default();
            ctx.GetTransform(&mut old);
            let local = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
            ctx.SetTransform(&mul(&local, &old));
            ctx.DrawGeometry(&geo, &b, stroke / k, &self.round);
            ctx.SetTransform(&old);
        }
        Ok(())
    }

    /// Same as `icon` but filled (for play/pause glyphs).
    pub fn icon_fill(&self, ctx: &ID2D1DeviceContext, d: &str, x: f32, y: f32, size: f32, c: Rgba) -> Result<()> {
        let geo = svg::geometry(&self.d2d_factory, d, true)?;
        let b = self.brush(ctx, c)?;
        let k = size / 24.0;
        unsafe {
            let mut old = Matrix3x2::default();
            ctx.GetTransform(&mut old);
            let local = Matrix3x2 { M11: k, M12: 0.0, M21: 0.0, M22: k, M31: x, M32: y };
            ctx.SetTransform(&mul(&local, &old));
            ctx.FillGeometry(&geo, &b, None);
            ctx.SetTransform(&old);
        }
        Ok(())
    }

    /// The Pink ribbon bow, `w` wide (its height is 0.7 of that).
    pub fn bow(&self, ctx: &ID2D1DeviceContext, x: f32, y: f32, w: f32, (loops, tails, knot): (Rgba, Rgba, Rgba)) -> Result<()> {
        use cw_core::widgets::{BOW_KNOT, BOW_LOOPS, BOW_TAILS};
        let k = w / 100.0;
        for d in BOW_TAILS {
            self.icon_fill(ctx, d, x, y, 24.0 * k, tails)?;
        }
        for d in BOW_LOOPS {
            self.icon_fill(ctx, d, x, y, 24.0 * k, loops)?;
        }
        let (kx, ky, kw, kh, kr) = BOW_KNOT;
        self.round_rect(ctx, x + kx * k, y + ky * k, kw * k, kh * k, kr * k, knot)
    }

    /// Draws a BGRA premultiplied image.
    pub fn image(&self, ctx: &ID2D1DeviceContext, img: &Image, x: f32, y: f32, w: f32, h: f32, radius: f32) -> Result<()> {
        if img.w == 0 || img.h == 0 {
            return Ok(());
        }
        let props = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: D2D1_PIXEL_FORMAT { format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: D2D1_BITMAP_OPTIONS_NONE,
            colorContext: std::mem::ManuallyDrop::new(None),
        };
        let bmp = unsafe {
            ctx.CreateBitmap(D2D_SIZE_U { width: img.w, height: img.h }, Some(img.px.as_ptr() as *const _), img.w * 4, &props)?
        };
        let dest = D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h };
        if radius > 0.0 {
            // Rounded image: paint with a bitmap brush inside a rounded rectangle.
            let brush = unsafe { ctx.CreateBitmapBrush(&bmp, None, None)? };
            let sx = w / img.w as f32;
            let sy = h / img.h as f32;
            unsafe {
                brush.SetTransform(&Matrix3x2 { M11: sx, M12: 0.0, M21: 0.0, M22: sy, M31: x, M32: y });
                ctx.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: dest, radiusX: radius, radiusY: radius }, &brush);
            }
        } else {
            unsafe { ctx.DrawBitmap(&bmp, Some(&dest), 1.0, D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC, None, None) };
        }
        Ok(())
    }

    // ---------- text ----------

    pub fn text(&self, s: &str, size: f32, weight: Weight, max_w: f32) -> Result<Text> {
        self.text_in(s, size, weight, max_w, false)
    }

    /// Uses the fonts from your template from now on.
    pub fn set_fonts(&self, text: &str, clock: &str) {
        let pick = |f: &str| if f.trim().is_empty() { "Inter".to_string() } else { f.trim().to_string() };
        *self.text_family.borrow_mut() = pick(text);
        *self.clock_family.borrow_mut() = pick(clock);
    }

    /// `tabular` gives digits equal widths so clocks don't wobble.
    pub fn text_in(&self, s: &str, size: f32, weight: Weight, max_w: f32, tabular: bool) -> Result<Text> {
        let family = self.text_family.borrow().clone();
        self.text_with(&family, s, size, weight, max_w, tabular)
    }

    /// Text in the clock font (big times and dates' numbers).
    pub fn clock_text(&self, s: &str, size: f32, weight: Weight, max_w: f32) -> Result<Text> {
        let family = self.clock_family.borrow().clone();
        self.text_with(&family, s, size, weight, max_w, true)
    }

    fn text_with(&self, family: &str, s: &str, size: f32, weight: Weight, max_w: f32, tabular: bool) -> Result<Text> {
        let wt = match weight {
            Weight::Light => DWRITE_FONT_WEIGHT_LIGHT,
            Weight::Regular => DWRITE_FONT_WEIGHT_REGULAR,
            Weight::Medium => DWRITE_FONT_WEIGHT_MEDIUM,
            Weight::SemiBold => DWRITE_FONT_WEIGHT_SEMI_BOLD,
            Weight::Bold => DWRITE_FONT_WEIGHT_BOLD,
        };
        // Inter and Nunito come inside the program; other fonts come from Windows (a
        // font that isn't installed falls back to Segoe UI by itself).
        let (family, coll): (HSTRING, Option<&IDWriteFontCollection>) = if family.eq_ignore_ascii_case("Inter") || family.eq_ignore_ascii_case("Nunito") {
            match &self.fonts {
                Some(f) => (family.into(), Some(f)),
                None => ("Segoe UI Variable Text".into(), None),
            }
        } else {
            (family.into(), None)
        };
        let fmt = unsafe {
            self.dwrite.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                coll,
                wt,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                windows::core::w!("en-us"),
            )?
        };
        unsafe {
            fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            // Every font gets Inter's line height, so a taller font never
            // pushes the text under it out of its box.
            fmt.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, size * 1.21, size * 0.969)?;
        }
        let wide: Vec<u16> = s.encode_utf16().collect();
        let layout = unsafe { self.dwrite.CreateTextLayout(&wide, &fmt, max_w.max(1.0), 1000.0)? };
        unsafe {
            // Long text ends with an ellipsis instead of spilling over.
            let sign = self.dwrite.CreateEllipsisTrimmingSign(&fmt)?;
            layout.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 }, &sign)?;
            if tabular {
                if let Ok(typo) = self.dwrite.CreateTypography() {
                    let _ = typo.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 });
                    let _ = layout.SetTypography(&typo, DWRITE_TEXT_RANGE { startPosition: 0, length: wide.len() as u32 });
                }
            }
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { layout.GetMetrics(&mut m)? };
        Ok(Text { layout, w: m.widthIncludingTrailingWhitespace.min(max_w), h: m.height })
    }

    pub fn draw_text(&self, ctx: &ID2D1DeviceContext, t: &Text, x: f32, y: f32, c: Rgba) -> Result<()> {
        let b = self.brush(ctx, c)?;
        unsafe { ctx.DrawTextLayout(v2(x, y), &t.layout, &b, D2D1_DRAW_TEXT_OPTIONS_NONE) };
        Ok(())
    }

    /// Convenience: lays out and draws in one go. Returns the text width.
    pub fn say(&self, ctx: &ID2D1DeviceContext, s: &str, x: f32, y: f32, size: f32, weight: Weight, max_w: f32, c: Rgba) -> Result<f32> {
        let t = self.text(s, size, weight, max_w)?;
        self.draw_text(ctx, &t, x, y, c)?;
        Ok(t.w)
    }

    /// Same, right-aligned to `right`.
    pub fn say_right(&self, ctx: &ID2D1DeviceContext, s: &str, right: f32, y: f32, size: f32, weight: Weight, c: Rgba) -> Result<f32> {
        let t = self.text_in(s, size, weight, 2000.0, true)?;
        self.draw_text(ctx, &t, right - t.w, y, c)?;
        Ok(t.w)
    }

    /// Same, centered on `cx`.
    pub fn say_center(&self, ctx: &ID2D1DeviceContext, s: &str, cx: f32, y: f32, size: f32, weight: Weight, c: Rgba) -> Result<f32> {
        let t = self.text_in(s, size, weight, 2000.0, true)?;
        self.draw_text(ctx, &t, cx - t.w / 2.0, y, c)?;
        Ok(t.w)
    }

    // ---------- reusable decorations ----------

    /// A soft drop shadow for a rounded panel, as a nine-grid so it can be
    /// stretched to any size. Place it behind the panel, `spread` larger on
    /// every side.
    pub fn shadow(&self, radius: f32, spread: f32, strength: f32, scale: f32) -> Result<(SpriteVisual, CompositionNineGridBrush)> {
        // The corner pieces hold the blur plus the rounded corner, no more:
        // if they were larger than half the panel they would overlap and
        // smear on small panels.
        let inset = radius + spread;
        let side = inset * 2.0 + 4.0;
        let surf = self.draw(side, side, scale, |ctx| {
            // Concentric rounded rectangles with falling alpha make a soft blur.
            let steps = (spread.max(1.0) as i32).min(28);
            for i in 0..steps {
                let t = i as f32 / steps as f32;
                let grow = spread * (1.0 - t);
                let a = strength * (t * t) / steps as f32 * 2.2;
                self.round_rect(ctx, spread - grow, spread - grow, side - 2.0 * (spread - grow), side - 2.0 * (spread - grow), radius + grow, Rgba(0.0, 0.0, 0.0, a))?;
            }
            Ok(())
        })?;
        let sb = self.c.CreateSurfaceBrushWithSurface(&surf)?;
        sb.SetStretch(CompositionStretch::Fill)?;
        let nine = self.c.CreateNineGridBrush()?;
        nine.SetSource(&sb)?;
        nine.SetInsets(inset * scale)?;
        // Insets are in source pixels; show them at their design size.
        nine.SetInsetScales(1.0 / scale)?;
        nine.SetIsCenterHollow(false)?;
        let s = self.c.CreateSpriteVisual()?;
        s.SetBrush(&nine)?;
        Ok((s, nine))
    }

    /// The thin light edge around glass panels (an inset 1px line).
    pub fn edge(&self, radius: f32, color: Rgba, scale: f32) -> Result<SpriteVisual> {
        let inset = radius + 2.0;
        let side = inset * 2.0 + 2.0;
        let surf = self.draw(side, side, scale, |ctx| self.round_stroke(ctx, 0.5, 0.5, side - 1.0, side - 1.0, radius, 1.0, color))?;
        let sb = self.c.CreateSurfaceBrushWithSurface(&surf)?;
        sb.SetStretch(CompositionStretch::Fill)?;
        let nine = self.c.CreateNineGridBrush()?;
        nine.SetSource(&sb)?;
        nine.SetInsets(inset * scale)?;
        // Insets are in source pixels; show them at their design size.
        nine.SetInsetScales(1.0 / scale)?;
        nine.SetIsCenterHollow(true)?;
        let s = self.c.CreateSpriteVisual()?;
        s.SetBrush(&nine)?;
        s.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        Ok(s)
    }

    /// Light catching the top edge of a glass panel: a 1 px line that is
    /// brightest along the top and fades to nothing before the corners turn
    /// down, so there's no outline on the sides or bottom.
    pub fn shine(&self, radius: f32, color: Rgba, scale: f32) -> Result<SpriteVisual> {
        let inset = radius + 2.0;
        let side = inset * 2.0 + 2.0;
        let px = (side * scale).ceil().max(1.0) as u32;
        let k = side / px as f32;
        let mut img = Image { w: px, h: px, px: vec![0u8; (px * px * 4) as usize] };
        let half = side / 2.0 - 0.5;
        for j in 0..px {
            for i in 0..px {
                let (x, y) = ((i as f32 + 0.5) * k, (j as f32 + 0.5) * k);
                // Distance to the panel's rounded edge, half a pixel inside it.
                let qx = (x - side / 2.0).abs() - (half - radius);
                let qy = (y - side / 2.0).abs() - (half - radius);
                let d = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt() + qx.max(qy).min(0.0) - radius;
                let line = (1.0 - (d + 0.5).abs() / (0.75 * k.max(0.5))).clamp(0.0, 1.0);
                // Only the top: full at the top edge, gone by the bottom of the corner.
                let fade = (1.0 - y / inset).clamp(0.0, 1.0).powf(1.6);
                let a = color.3 * line * fade;
                let o = ((j * px + i) * 4) as usize;
                let (r, g, b) = (color.0 * a, color.1 * a, color.2 * a);
                img.px[o..o + 4].copy_from_slice(&[(b * 255.0) as u8, (g * 255.0) as u8, (r * 255.0) as u8, (a * 255.0) as u8]);
            }
        }
        let surf = self.draw(side, side, scale, |ctx| self.image(ctx, &img, 0.0, 0.0, side, side, 0.0))?;
        let sb = self.c.CreateSurfaceBrushWithSurface(&surf)?;
        sb.SetStretch(CompositionStretch::Fill)?;
        let nine = self.c.CreateNineGridBrush()?;
        nine.SetSource(&sb)?;
        nine.SetInsets(inset * scale)?;
        nine.SetInsetScales(1.0 / scale)?;
        nine.SetIsCenterHollow(true)?;
        let s = self.c.CreateSpriteVisual()?;
        s.SetBrush(&nine)?;
        s.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        Ok(s)
    }

    /// A soft halo the shape of a rounded rectangle (radius `r`), blurred
    /// like CSS `filter: blur(sigma)`: solid inside, fading out over
    /// `reach` beyond the edge. Works as a mask for the glow; it stretches
    /// to any size without smearing because its corner pieces are exactly
    /// the corner and the fade.
    pub fn halo_mask(&self, r: f32, reach: f32, sigma: f32, scale: f32) -> Result<CompositionNineGridBrush> {
        let inset = reach + r;
        let side = inset * 2.0 + 2.0;
        let px = (side * scale).ceil().max(1.0) as u32;
        let k = side / px as f32;
        let mut img = Image { w: px, h: px, px: vec![0u8; (px * px * 4) as usize] };
        // The shape sits `reach` in from each edge.
        let (x0, x1) = (reach, side - reach);
        for j in 0..px {
            for i in 0..px {
                let (x, y) = ((i as f32 + 0.5) * k, (j as f32 + 0.5) * k);
                // Signed distance to a rounded rectangle (negative inside).
                let qx = (x - (x0 + x1) / 2.0).abs() - ((x1 - x0) / 2.0 - r);
                let qy = (y - (x0 + x1) / 2.0).abs() - ((x1 - x0) / 2.0 - r);
                let out = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
                let d = out + qx.max(qy).min(0.0) - r;
                // Gaussian blur of an edge: 0.5 * erfc(d / (sigma * sqrt 2)).
                let a = 0.5 * erfc(d / (sigma * std::f32::consts::SQRT_2));
                let v = (a.clamp(0.0, 1.0) * 255.0).round() as u8;
                let o = ((j * px + i) * 4) as usize;
                img.px[o..o + 4].copy_from_slice(&[v, v, v, v]);
            }
        }
        let surf = self.draw(side, side, scale, |ctx| self.image(ctx, &img, 0.0, 0.0, side, side, 0.0))?;
        let sb = self.c.CreateSurfaceBrushWithSurface(&surf)?;
        sb.SetStretch(CompositionStretch::Fill)?;
        let nine = self.c.CreateNineGridBrush()?;
        nine.SetSource(&sb)?;
        nine.SetInsets(inset * scale)?;
        nine.SetInsetScales(1.0 / scale)?;
        Ok(nine)
    }

    /// The Siri-style rainbow: a colour wheel that slowly turns.
    pub fn color_wheel(&self, colors: &[Rgba], scale: f32) -> Result<CompositionSurfaceBrush> {
        let side = 256.0;
        let surf = self.draw(side, side, scale.min(1.0), |ctx| {
            let n = 180;
            let c = side / 2.0;
            for i in 0..n {
                let t = i as f32 / n as f32;
                let col = sample(colors, t);
                let a0 = (t * 360.0 - 90.0).to_radians();
                let a1 = ((t + 1.2 / n as f32) * 360.0 - 90.0).to_radians();
                let geo = unsafe { self.d2d_factory.CreatePathGeometry()? };
                unsafe {
                    let sink = geo.Open()?;
                    sink.BeginFigure(v2(c, c), D2D1_FIGURE_BEGIN_FILLED);
                    sink.AddLine(v2(c + c * 1.5 * a0.cos(), c + c * 1.5 * a0.sin()));
                    sink.AddLine(v2(c + c * 1.5 * a1.cos(), c + c * 1.5 * a1.sin()));
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                }
                let b = self.brush(ctx, col)?;
                unsafe { ctx.FillGeometry(&geo, &b, None) };
            }
            Ok(())
        })?;
        let sb = self.c.CreateSurfaceBrushWithSurface(&surf)?;
        sb.SetStretch(CompositionStretch::UniformToFill)?;
        Ok(sb)
    }

    pub fn mask(&self, source: &CompositionBrush, mask: &CompositionBrush) -> Result<CompositionMaskBrush> {
        let m = self.c.CreateMaskBrush()?;
        m.SetSource(source)?;
        m.SetMask(mask)?;
        Ok(m)
    }
}

/// Complementary error function (Abramowitz & Stegun 7.1.26, error < 1.5e-7).
fn erfc(x: f32) -> f32 {
    let z = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * z);
    let y = t * (0.254_829_6 + t * (-0.284_496_7 + t * (1.421_413_7 + t * (-1.453_152_1 + t * 1.061_405_4)))) * (-z * z).exp();
    if x >= 0.0 {
        y
    } else {
        2.0 - y
    }
}

fn sample(colors: &[Rgba], t: f32) -> Rgba {
    let n = colors.len();
    let f = t * n as f32;
    let i = (f as usize) % n;
    let j = (i + 1) % n;
    let k = f - f.floor();
    let a = colors[i];
    let b = colors[j];
    Rgba(a.0 + (b.0 - a.0) * k, a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k, 1.0)
}

fn mul(a: &Matrix3x2, b: &Matrix3x2) -> Matrix3x2 {
    Matrix3x2 {
        M11: a.M11 * b.M11 + a.M12 * b.M21,
        M12: a.M11 * b.M12 + a.M12 * b.M22,
        M21: a.M21 * b.M11 + a.M22 * b.M21,
        M22: a.M21 * b.M12 + a.M22 * b.M22,
        M31: a.M31 * b.M11 + a.M32 * b.M21 + b.M31,
        M32: a.M31 * b.M12 + a.M32 * b.M22 + b.M32,
    }
}

/// A small BGRA, premultiplied image (album art, app icons).
#[derive(Clone, Default)]
pub struct Image {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

/// Loads the Inter font from inside the program, so it works on any PC.
/// Checks that Windows really knows it as "Inter": asking for a family that
/// isn't there gives Segoe UI without any error.
fn load_inter(dwrite: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    match inter_from_memory(dwrite).and_then(has_inter) {
        Ok(c) => Ok(c),
        Err(e) => {
            crate::app::log(&format!("Inter did not load from memory ({e}); trying from a file."));
            inter_from_files(dwrite).and_then(has_inter)
        }
    }
}

fn has_inter(c: IDWriteFontCollection) -> Result<IDWriteFontCollection> {
    let (mut index, mut found) = (0u32, windows::core::BOOL(0));
    unsafe { c.FindFamilyName(windows::core::w!("Inter"), &mut index, &mut found)? };
    if found.as_bool() {
        return Ok(c);
    }
    Err(windows::core::Error::new(E_FAIL, format!("no family called Inter among {}", unsafe { c.GetFontFamilyCount() })))
}

fn inter_from_memory(dwrite: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    let f5: IDWriteFactory5 = dwrite.cast()?;
    unsafe {
        let loader = f5.CreateInMemoryFontFileLoader()?;
        f5.RegisterFontFileLoader(&loader)?;
        let builder = f5.CreateFontSetBuilder()?;
        for (_, data) in BUNDLED.iter() {
            let file = loader.CreateInMemoryFontFileReference(&f5, data.as_ptr() as *const _, data.len() as u32, None)?;
            builder.AddFontFile(&file)?;
        }
        let set = builder.CreateFontSet()?;
        f5.CreateFontCollectionFromFontSet(&set)?.cast()
    }
}

fn inter_from_files(dwrite: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    let f5: IDWriteFactory5 = dwrite.cast()?;
    let dir = cw_core::config_dir().join("fonts");
    let _ = std::fs::create_dir_all(&dir);
    unsafe {
        let builder = f5.CreateFontSetBuilder()?;
        for (name, data) in BUNDLED.iter() {
            let path = dir.join(format!("{name}.ttf"));
            if std::fs::metadata(&path).map(|m| m.len()).ok() != Some(data.len() as u64) {
                let _ = std::fs::write(&path, data);
            }
            let file = f5.CreateFontFileReference(&HSTRING::from(path.as_os_str()), None)?;
            builder.AddFontFile(&file)?;
        }
        let set = builder.CreateFontSet()?;
        f5.CreateFontCollectionFromFontSet(&set)?.cast()
    }
}
