//! A rounded panel: soft shadow, frosted backdrop, theme tint, thin light
//! edge, and a content layer. Its size and corner radius animate together.

use crate::gfx::{v2, v3, Curve, Gfx, Rgba, To};
use crate::theme::Theme;
use windows::core::Result;
use windows::UI::Composition::*;

pub struct Panel {
    /// Positioned at the panel's top-left corner.
    pub root: ContainerVisual,
    shadow: Option<SpriteVisual>,
    body: SpriteVisual,
    geom: CompositionRoundedRectangleGeometry,
    /// Children go here; clipped to the rounded shape.
    pub content: ContainerVisual,
    spread: f32,
    pub w: f32,
    pub h: f32,
    pub r: f32,
}

pub struct Look {
    /// Use the frosted backdrop under the tint.
    pub blur: bool,
    pub tint: Rgba,
    pub edge: Option<Rgba>,
    pub shine: Option<Rgba>,
    pub shadow: f32,
}

impl Look {
    pub fn glass(t: &Theme) -> Look {
        Look { blur: t.blur, tint: t.panel, edge: t.edge, shine: t.shine, shadow: t.shadow }
    }
}

impl Panel {
    pub fn new(g: &Gfx, scale: f32, look: &Look, x: f32, y: f32, w: f32, h: f32, r: f32) -> Result<Panel> {
        let root = g.container()?;
        root.SetOffset(v3(x, y, 0.0))?;
        root.SetSize(v2(w, h))?;
        let spread = 18.0;
        let shadow = if look.shadow > 0.0 {
            let (s, _) = g.shadow(r.min(40.0), spread, look.shadow, scale)?;
            s.SetOffset(v3(-spread, -spread + 8.0, 0.0))?;
            s.SetSize(v2(w + spread * 2.0, h + spread * 2.0))?;
            root.Children()?.InsertAtTop(&s)?;
            Some(s)
        } else {
            None
        };
        let body = g.sprite(0.0, 0.0, w, h)?;
        let (clip, geom) = g.round_clip(w, h, r)?;
        body.SetClip(&clip)?;
        if look.blur {
            body.SetBrush(&g.backdrop()?)?;
            let tint = g.fill(0.0, 0.0, 0.0, 0.0, look.tint)?;
            tint.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
            body.Children()?.InsertAtTop(&tint)?;
        } else {
            // See-through without blur works the same way: just the tint.
            body.SetBrush(&g.color(look.tint)?)?;
        }
        if let Some(shine) = look.shine {
            // Liquid Glass: a bright top edge that fades out before the sides.
            let s = g.shine(r.min(40.0), shine, scale)?;
            s.SetOpacity(0.55)?;
            body.Children()?.InsertAtTop(&s)?;
        }
        if let Some(edge) = look.edge {
            body.Children()?.InsertAtTop(&g.edge(r.min(40.0), edge, scale)?)?;
        }
        let content = g.container()?;
        content.SetRelativeSizeAdjustment(v2(1.0, 1.0))?;
        body.Children()?.InsertAtTop(&content)?;
        root.Children()?.InsertAtTop(&body)?;
        Ok(Panel { root, shadow, body, geom, content, spread, w, h, r })
    }

    /// Moves and reshapes the panel with a motion curve.
    pub fn morph(&mut self, g: &Gfx, x: f32, y: f32, w: f32, h: f32, r: f32, curve: Curve, dur: u32) -> Result<()> {
        g.anim(&self.root, "Offset", To::V3(v3(x, y, 0.0)), curve, dur)?;
        g.anim(&self.root, "Size", To::V2(v2(w, h)), curve, dur)?;
        g.anim(&self.body, "Size", To::V2(v2(w, h)), curve, dur)?;
        g.anim(&self.geom, "Size", To::V2(v2(w, h)), curve, dur)?;
        g.anim(&self.geom, "CornerRadius", To::V2(v2(r, r)), curve, dur)?;
        if let Some(s) = &self.shadow {
            g.anim(s, "Size", To::V2(v2(w + self.spread * 2.0, h + self.spread * 2.0)), curve, dur)?;
        }
        self.w = w;
        self.h = h;
        self.r = r;
        Ok(())
    }

    /// Ties the panel's position and size to live formulas (Vector3 for
    /// the offset, Vector2 for the size) that the compositor follows.
    pub fn bind(&mut self, g: &Gfx, offset: &str, size: &str, refs: &[(&str, &CompositionObject)]) -> Result<()> {
        g.expr(&self.root, "Offset", offset, refs)?;
        g.expr(&self.root, "Size", size, refs)?;
        g.expr(&self.body, "Size", size, refs)?;
        g.expr(&self.geom, "Size", size, refs)?;
        if let Some(s) = &self.shadow {
            let sp = self.spread * 2.0;
            g.expr(s, "Size", &format!("({size}) + Vector2({sp:.1}, {sp:.1})"), refs)?;
        }
        Ok(())
    }

    /// Jumps straight to a shape (no animation).
    pub fn place(&mut self, g: &Gfx, x: f32, y: f32, w: f32, h: f32, r: f32) -> Result<()> {
        for p in ["Offset", "Size"] {
            g.stop(&self.root, p);
        }
        g.stop(&self.body, "Size");
        g.stop(&self.geom, "Size");
        g.stop(&self.geom, "CornerRadius");
        self.root.SetOffset(v3(x, y, 0.0))?;
        self.root.SetSize(v2(w, h))?;
        self.body.SetSize(v2(w, h))?;
        self.geom.SetSize(v2(w, h))?;
        self.geom.SetCornerRadius(v2(r, r))?;
        if let Some(s) = &self.shadow {
            g.stop(s, "Size");
            s.SetSize(v2(w + self.spread * 2.0, h + self.spread * 2.0))?;
        }
        self.w = w;
        self.h = h;
        self.r = r;
        Ok(())
    }
}

/// The rainbow glow that hugs a panel when it reacts.
pub struct Glow {
    pub sprite: SpriteVisual,
    wheel: CompositionSurfaceBrush,
    pad: f32,
    spinning: std::cell::Cell<bool>,
    power: f32,
    always: bool,
}

impl Glow {
    /// `r`: the panel's smallest corner radius (for a pill, half its height).
    pub fn new(g: &Gfx, theme: &Theme, scale: f32, r: f32) -> Result<Glow> {
        // A shape 14 px larger than the panel on every side, blurred 24 px
        // (the fade reaches about 52 px further out). Wider than the first
        // design so the glow is visible from further away.
        const GROW: f32 = 14.0;
        const SIGMA: f32 = 24.0;
        const REACH: f32 = 52.0;
        let pad = GROW + REACH;
        let wheel = g.color_wheel(&theme.glow, scale)?;
        let halo = g.halo_mask(r + GROW, REACH, SIGMA, scale)?;
        let mask = g.mask(&wheel.cast()?, &halo.cast()?)?;
        let sprite = g.c.CreateSpriteVisual()?;
        sprite.SetBrush(&mask)?;
        sprite.SetOpacity(0.0)?;
        // The wheel is a square stretched to cover the glow, then spun. Spun
        // as it is, the corners of a wide glow would leave the square and go
        // blank (a hard cut in the gradient). Enlarged by a bit more than
        // the square root of 2, it covers every corner at every angle. Its
        // centre follows the glow's size live, also while it morphs.
        wheel.SetScale(v2(1.5, 1.5))?;
        let sv: CompositionObject = sprite.cast()?;
        g.expr(&wheel, "CenterPoint", "Vector2(v.Size.X * 0.5, v.Size.Y * 0.5)", &[("v", &sv)])?;
        let gl = Glow { sprite, wheel, pad, spinning: std::cell::Cell::new(false), power: theme.glow_power, always: theme.glow_always };
        if gl.always {
            gl.fade(g, 1.0, 600)?;
        }
        Ok(gl)
    }

    /// Follows a panel's shape.
    pub fn morph(&self, g: &Gfx, x: f32, y: f32, w: f32, h: f32, curve: Curve, dur: u32) -> Result<()> {
        let (gw, gh) = (w + self.pad * 2.0, h + self.pad * 2.0);
        g.anim(&self.sprite, "Offset", To::V3(v3(x - self.pad, y - self.pad, 0.0)), curve, dur)?;
        g.anim(&self.sprite, "Size", To::V2(v2(gw, gh)), curve, dur)
    }

    pub fn place(&self, x: f32, y: f32, w: f32, h: f32) -> Result<()> {
        let (gw, gh) = (w + self.pad * 2.0, h + self.pad * 2.0);
        self.sprite.SetOffset(v3(x - self.pad, y - self.pad, 0.0))?;
        self.sprite.SetSize(v2(gw, gh))
    }

    /// Fades in or out. It only turns while visible, so a hidden glow costs
    /// nothing. With "always on" it never goes below a calm glow.
    pub fn fade(&self, g: &Gfx, to: f32, dur: u32) -> Result<()> {
        let to = if self.always { to.max(0.6) } else { to } * self.power;
        if to > 0.0 && !self.spinning.get() {
            g.spin(&self.wheel, "RotationAngleInDegrees", 5000)?;
            self.spinning.set(true);
        } else if to <= 0.0 && self.spinning.get() {
            g.stop(&self.wheel, "RotationAngleInDegrees");
            self.spinning.set(false);
        }
        g.anim(&self.sprite, "Opacity", To::S(to), Curve::Out, dur)
    }
}

use windows::core::Interface;
