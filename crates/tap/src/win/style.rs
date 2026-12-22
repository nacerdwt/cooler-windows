//! Restyles the taskbar's XAML parts. Runs only on the taskbar's thread.
//!
//! Floating: the bar's own background (`BackgroundFill` and its edge line
//! `BackgroundStroke`) gets rounded corners and space around it.
//!
//! Pill, Dock, Island: the full-width background goes see-through, and we add
//! our own rounded rectangles behind the app buttons and the tray, painted
//! with Windows' own taskbar material. They follow the buttons on every
//! layout pass.
//!
//! Everything we change is saved first (the part's own local value) and put
//! back exactly on restore. Our added rectangles are removed.

use super::xaml::*;
use super::bindings::{DwmGetWindowAttribute, FindWindowW, DWMWA_SYSTEMBACKDROP_TYPE};
use super::{diag, request_restyle, status, WANTED};
use crate::geo::{self, Bx, Shape, Wanted};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU32, Ordering};

/// Restyle attempts that found the taskbar still being built. The helper's
/// background thread retries while this is above zero; after `MAX_WAITS`
/// tries we give up and say why.
pub static WAITING: AtomicU32 = AtomicU32::new(0);
const MAX_WAITS: u32 = 40;
use windows_core::{IInspectable, IUnknown, Interface, HSTRING};

/// One taskbar (one per monitor).
struct Frame {
    handle: u64,
    /// The look currently applied, `None` = Windows' own.
    applied: Option<Wanted>,
    /// Original values: part, property, value. Put back in reverse order.
    saved: Vec<(DependencyObject, DependencyProperty, IInspectable)>,
    /// Our rectangles, in the order they sit in `root`.
    pills: Vec<Rectangle>,
    root: Option<Panel>,
    repeater: Option<FrameworkElement>,
    tray: Option<FrameworkElement>,
    layout_token: Option<i64>,
    brush: Option<Brush>,
    stroke: Option<Brush>,
    last: Vec<geo::Pill>,
}

thread_local! {
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
    /// Windows rebuilt a part we style: apply again from scratch.
    static DIRTY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Called when Windows (re)builds a part we restyle.
pub fn invalidate() {
    DIRTY.with(|d| d.set(true));
}

type Res<T> = Result<T, String>;

fn err(what: &str) -> impl Fn(windows_core::Error) -> String + '_ {
    move |e| format!("{what} ({e})")
}

pub fn add_frame(handle: u64) {
    FRAMES.with(|f| {
        let Ok(mut frames) = f.try_borrow_mut() else { return };
        if !frames.iter().any(|fr| fr.handle == handle) {
            frames.push(Frame {
                handle,
                applied: None,
                saved: Vec::new(),
                pills: Vec::new(),
                root: None,
                repeater: None,
                tray: None,
                layout_token: None,
                brush: None,
                stroke: None,
                last: Vec::new(),
            });
        }
    });
}

/// The taskbar went away (monitor unplugged, Explorer rebuilding it).
pub fn remove_frame(handle: u64) {
    FRAMES.with(|f| {
        if let Ok(mut frames) = f.try_borrow_mut() {
            frames.retain(|fr| fr.handle != handle);
        }
    });
}

/// Applies the wanted look to every taskbar.
pub fn restyle() {
    let want = WANTED.lock().ok().and_then(|w| w.clone()).unwrap_or_default();
    let mut problem = None;
    let mut waiting = None;
    let mut count = 0;
    FRAMES.with(|f| {
        let Ok(mut frames) = f.try_borrow_mut() else {
            request_restyle(); // busy right now; try again shortly
            return;
        };
        let dirty = DIRTY.with(|d| d.replace(false));
        for frame in frames.iter_mut() {
            if dirty {
                frame.applied = None; // our saved parts may be gone; re-check everything
            }
            match apply(frame, &want) {
                Ok(()) => count += 1,
                Err(e) => {
                    restore(frame); // applied = None, so the next restyle tries again
                    match e.strip_prefix("wait:") {
                        Some(why) => waiting = Some(why.to_string()),
                        None => {
                            frame.applied = Some(want.clone()); // a real failure: don't loop
                            problem = Some(e);
                        }
                    }
                }
            }
        }
    });
    if let Some(why) = waiting {
        let n = WAITING.fetch_add(1, Ordering::Relaxed) + 1;
        if n >= MAX_WAITS {
            WAITING.store(0, Ordering::Relaxed);
            FRAMES.with(|f| {
                if let Ok(mut frames) = f.try_borrow_mut() {
                    for fr in frames.iter_mut() {
                        fr.applied = Some(want.clone()); // stop retrying
                    }
                }
            });
            problem = Some(format!("{why}. Windows may have changed the taskbar"));
        } else if problem.is_none() {
            if want.on {
                status("loading: waiting for the taskbar's parts");
            }
            return;
        }
    } else {
        WAITING.store(0, Ordering::Relaxed);
    }
    if !want.on {
        return; // the engine writes "off"
    }
    match problem {
        Some(e) => status(&format!("failed: couldn't restyle the taskbar: {e}")),
        None if count == 0 => status("loading: waiting for the taskbar"),
        None => status(&match want.shape {
            Shape::Full => "on: ready. Full keeps the Windows look".to_string(),
            s => format!("on: {} on your taskbar", shape_name(s)),
        }),
    }
}

fn shape_name(s: Shape) -> &'static str {
    match s {
        Shape::Full => "Full",
        Shape::Floating => "Floating",
        Shape::Pill => "Pill",
        Shape::Dock => "Dock",
        Shape::Island => "Island",
    }
}

/// Called by XAML after every layout pass: keep the pills on the buttons.
fn on_layout() {
    FRAMES.with(|f| {
        let Ok(mut frames) = f.try_borrow_mut() else { return };
        for frame in frames.iter_mut() {
            let _ = place_pills(frame);
        }
    });
}

fn apply(frame: &mut Frame, want: &Wanted) -> Res<()> {
    let wanted_look = want.on && want.shape != Shape::Full;
    if frame.applied.as_ref() == Some(want) {
        return Ok(()); // already looks right; pills follow via layout events
    }
    restore(frame);
    frame.applied = Some(want.clone());
    if !wanted_look {
        return Ok(());
    }

    let diag = diag().ok_or("lost the connection to the taskbar")?;
    let top: DependencyObject = unsafe { diag.GetIInspectableFromHandle(frame.handle) }
        .map_err(err("the taskbar went away"))?
        .cast()
        .map_err(err("the taskbar isn't a XAML part"))?;

    let root = find(&top, "RootGrid").ok_or("wait:the taskbar's layout (RootGrid) is missing")?;
    let fill: Rectangle = find(&top, "BackgroundFill")
        .ok_or("wait:the taskbar background is missing")?
        .cast()
        .map_err(err("the background isn't a rectangle"))?;
    let stroke: Rectangle = find(&top, "BackgroundStroke")
        .ok_or("wait:the taskbar edge line is missing")?
        .cast()
        .map_err(err("the edge line isn't a rectangle"))?;
    let edge = find(&top, "ScreenEdgeStroke");

    // Any container between the background and the window may paint its own
    // faint layer across the full width: make those see-through too.
    let fill_obj: DependencyObject = fill.cast().map_err(err("background"))?;
    clear_containers(frame, &fill_obj)?;

    // The thin line along the screen edge doesn't fit a floating shape.
    if let Some(edge) = &edge {
        set_visibility(frame, edge, Visibility::Collapsed)?;
    }

    if want.shape == Shape::Floating {
        let (l, t, r, b) = geo::floating_margin();
        let margin = Thickness { Left: l, Top: t, Right: r, Bottom: b };
        for rect in [&fill, &stroke] {
            save(frame, rect, FrameworkElement::MarginProperty())?;
            rect.SetMargin(margin).map_err(err("couldn't move the background"))?;
            save(frame, rect, Rectangle::RadiusXProperty())?;
            save(frame, rect, Rectangle::RadiusYProperty())?;
            rect.SetRadiusX(geo::floating_radius()).map_err(err("couldn't round the background"))?;
            rect.SetRadiusY(geo::floating_radius()).map_err(err("couldn't round the background"))?;
        }
        if !want.glass {
            save(frame, &fill, Shape_FillProperty())?;
            fill.SetFill(&solid(want.light)?).map_err(err("couldn't paint the background"))?;
        }
        if want.opacity < 1.0 {
            save(frame, &fill, UIElement::OpacityProperty())?;
            fill.SetOpacity(want.opacity).map_err(err("couldn't fade the background"))?;
        }
        return Ok(());
    }

    // Pill, Dock, Island: our own rectangles, painted like the taskbar.
    let native = fill.Fill().ok();
    frame.brush = Some(if want.glass { native.ok_or("the taskbar has no background paint")? } else { solid(want.light)?.cast().map_err(err("brush"))? });
    frame.stroke = stroke.Stroke().ok();

    save(frame, &fill, Shape_FillProperty())?;
    fill.SetFill(&clear()?).map_err(err("couldn't clear the background"))?;
    set_visibility(frame, &stroke, Visibility::Collapsed)?;

    let panel: Panel = root.cast().map_err(err("the taskbar layout isn't a panel"))?;
    frame.root = Some(panel);
    frame.repeater = Some(find(&top, "TaskbarFrameRepeater").ok_or("wait:the app buttons are missing")?);
    frame.tray = find(&top, "SystemTrayFrameGrid");

    let repeater = frame.repeater.clone().ok_or("the app buttons are missing")?;
    let token = repeater
        .LayoutUpdated(&EventHandler::<IInspectable>::new(|_, _| {
            on_layout();
            Ok(())
        }))
        .map_err(err("couldn't follow the buttons"))?;
    frame.layout_token = Some(token);
    frame.applied = Some(want.clone());
    place_pills(frame)
}

/// Moves, adds or removes our rectangles to sit behind the buttons.
fn place_pills(frame: &mut Frame) -> Res<()> {
    let Some(want) = frame.applied.clone() else { return Ok(()) };
    let (Some(panel), Some(repeater)) = (frame.root.clone(), frame.repeater.clone()) else { return Ok(()) };
    let root: UIElement = panel.cast().map_err(err("layout"))?;
    let root_fe: FrameworkElement = panel.cast().map_err(err("layout"))?;
    let bar_w = root_fe.ActualWidth().unwrap_or(0.0);
    let bar_h = root_fe.ActualHeight().unwrap_or(0.0);

    // Where the app buttons are (the tray sits in the same row; skip it).
    let mut apps = Vec::new();
    let rep_obj: DependencyObject = repeater.cast().map_err(err("buttons"))?;
    let n = VisualTreeHelper::GetChildrenCount(&rep_obj).unwrap_or(0);
    for i in 0..n {
        let Ok(child) = VisualTreeHelper::GetChild(&rep_obj, i) else { continue };
        let class = child.cast::<IInspectable>().and_then(|c| c.GetRuntimeClassName()).map(|s| s.to_string()).unwrap_or_default();
        if class == "Taskbar.TaskbarExtensionElement" {
            continue;
        }
        if let Some(b) = bounds(&child, &root, bar_w) {
            apps.push(b);
        }
    }
    let tray = frame.tray.as_ref().and_then(|t| t.cast::<DependencyObject>().ok()).and_then(|t| bounds(&t, &root, bar_w));

    let wanted = geo::pills(want.shape, &apps, tray, bar_h);
    if wanted == frame.last {
        return Ok(()); // nothing moved
    }

    // Same number of rectangles as pills.
    let children = panel.Children().map_err(err("layout"))?;
    while frame.pills.len() < wanted.len() {
        let r = new_pill(frame, &want)?;
        // Right after the background (index 0), behind the buttons.
        children.InsertAt(1, &r).map_err(err("couldn't add a pill"))?;
        frame.pills.push(r);
    }
    while frame.pills.len() > wanted.len() {
        if let Some(r) = frame.pills.pop() {
            remove_child(&children, &r);
        }
    }
    for (r, p) in frame.pills.iter().zip(&wanted) {
        let _ = r.SetMargin(Thickness { Left: p.b.x, Top: p.b.y, Right: 0.0, Bottom: 0.0 });
        let _ = r.SetWidth(p.b.w.max(0.0));
        let _ = r.SetHeight(p.b.h.max(0.0));
        let _ = r.SetRadiusX(p.radius);
        let _ = r.SetRadiusY(p.radius);
    }
    frame.last = wanted;
    Ok(())
}

fn new_pill(frame: &Frame, want: &Wanted) -> Res<Rectangle> {
    let r = Rectangle::new().map_err(err("couldn't make a pill"))?;
    let _ = r.SetName(&HSTRING::from("CoolerWindowsPill"));
    let _ = r.SetHorizontalAlignment(HorizontalAlignment::Left);
    let _ = r.SetVerticalAlignment(VerticalAlignment::Top);
    let _ = r.SetIsHitTestVisible(false);
    if let Some(b) = &frame.brush {
        let _ = r.SetFill(b);
    }
    if let Some(s) = &frame.stroke {
        let _ = r.SetStroke(s);
        let _ = r.SetStrokeThickness(1.0);
    }
    let _ = r.SetOpacity(want.opacity);
    Ok(r)
}

/// A part's box inside the taskbar, or None if it's hidden or off to the side
/// (the button list keeps a few recycled buttons out of sight).
fn bounds(part: &DependencyObject, root: &UIElement, bar_w: f64) -> Option<Bx> {
    let ui: UIElement = part.cast().ok()?;
    if ui.Visibility().ok()? != Visibility::Visible {
        return None;
    }
    let fe: FrameworkElement = part.cast().ok()?;
    let (w, h) = (fe.ActualWidth().ok()?, fe.ActualHeight().ok()?);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = ui
        .TransformToVisual(root)
        .ok()?
        .TransformBounds(Rect { X: 0.0, Y: 0.0, Width: w as f32, Height: h as f32 })
        .ok()?;
    let b = Bx { x: r.X as f64, y: r.Y as f64, w: r.Width as f64, h: r.Height as f64 };
    if b.x + b.w <= 0.0 || b.x >= bar_w {
        return None;
    }
    Some(b)
}

/// Puts the taskbar back exactly as Windows had it.
fn restore(frame: &mut Frame) {
    if let (Some(rep), Some(token)) = (&frame.repeater, frame.layout_token.take()) {
        let _ = rep.RemoveLayoutUpdated(token);
    }
    if let Some(panel) = &frame.root {
        if let Ok(children) = panel.Children() {
            for r in frame.pills.drain(..) {
                remove_child(&children, &r);
            }
        }
    }
    frame.pills.clear();
    let unset = DependencyProperty::UnsetValue().ok().and_then(|u| u.cast::<IUnknown>().ok());
    for (obj, dp, value) in frame.saved.drain(..).rev() {
        let was_unset = match (&unset, value.cast::<IUnknown>()) {
            (Some(u), Ok(v)) => u.as_raw() == v.as_raw(),
            _ => false,
        };
        let _ = if was_unset { obj.ClearValue(&dp) } else { obj.SetValue(&dp, &value) };
    }
    frame.root = None;
    frame.repeater = None;
    frame.tray = None;
    frame.brush = None;
    frame.stroke = None;
    frame.last.clear();
    frame.applied = None;
}

fn remove_child(children: &UIElementCollection, r: &Rectangle) {
    let Ok(el) = r.cast::<UIElement>() else { return };
    let mut i = 0u32;
    if children.IndexOf(&el, &mut i).unwrap_or(false) {
        let _ = children.RemoveAt(i);
    }
}

/// Remembers a part's own value of a property before we change it (once).
fn save<T: Interface>(frame: &mut Frame, part: &T, dp: windows_core::Result<DependencyProperty>) -> Res<()> {
    let dp = dp.map_err(err("a taskbar property is missing"))?;
    let obj: DependencyObject = part.cast().map_err(err("part"))?;
    let same = |a: &DependencyObject, b: &DependencyObject| {
        a.cast::<IUnknown>().ok().map(|x| x.as_raw()) == b.cast::<IUnknown>().ok().map(|x| x.as_raw())
    };
    let dp_same = |a: &DependencyProperty| a.as_raw() == dp.as_raw();
    if frame.saved.iter().any(|(o, d, _)| same(o, &obj) && dp_same(d)) {
        return Ok(());
    }
    let value = obj.ReadLocalValue(&dp).map_err(err("couldn't read a taskbar property"))?;
    frame.saved.push((obj, dp, value));
    Ok(())
}

fn set_visibility<T: Interface>(frame: &mut Frame, part: &T, v: Visibility) -> Res<()> {
    save(frame, part, UIElement::VisibilityProperty())?;
    let ui: UIElement = part.cast().map_err(err("part"))?;
    ui.SetVisibility(v).map_err(err("couldn't hide a part"))
}

#[allow(non_snake_case)]
fn Shape_FillProperty() -> windows_core::Result<DependencyProperty> {
    super::xaml::Shape::FillProperty()
}

fn clear() -> Res<SolidColorBrush> {
    SolidColorBrush::CreateInstanceWithColor(Color { A: 0, R: 0, G: 0, B: 0 }).map_err(err("couldn't make a clear brush"))
}

/// Plain taskbar colour when Glass is off.
fn solid(light: bool) -> Res<SolidColorBrush> {
    let c = if light { Color { A: 255, R: 0xF3, G: 0xF3, B: 0xF3 } } else { Color { A: 255, R: 0x1C, G: 0x1C, B: 0x1C } };
    SolidColorBrush::CreateInstanceWithColor(c).map_err(err("couldn't make a brush"))
}

/// Finds a named part below `start` (breadth-first, bounded).
fn find(start: &DependencyObject, name: &str) -> Option<FrameworkElement> {
    let mut queue = std::collections::VecDeque::from([start.clone()]);
    let mut seen = 0;
    while let Some(node) = queue.pop_front() {
        seen += 1;
        if seen > 4000 {
            return None;
        }
        if let Ok(fe) = node.cast::<FrameworkElement>() {
            if fe.Name().map(|n| n == name).unwrap_or(false) {
                return Some(fe);
            }
        }
        let n = VisualTreeHelper::GetChildrenCount(&node).unwrap_or(0);
        for i in 0..n {
            if let Ok(c) = VisualTreeHelper::GetChild(&node, i) {
                queue.push_back(c);
            }
        }
    }
    None
}

/// Walks up from the taskbar background to the window and makes every
/// container's own background see-through (a clear brush, not none, so empty
/// parts of the taskbar still take clicks). Writes what it found to
/// `taskbar-debug.txt`.
fn clear_containers(frame: &mut Frame, start: &DependencyObject) -> Res<()> {
    let mut report = String::from("# Cooler Windows: taskbar layers, bottom to top\n");
    let clear = clear()?;
    let mut node = VisualTreeHelper::GetParent(start).ok();
    let mut depth = 0;
    while let Some(n) = node {
        depth += 1;
        if depth > 24 {
            break;
        }
        let class = n.cast::<IInspectable>().and_then(|c| c.GetRuntimeClassName()).map(|c| c.to_string()).unwrap_or_default();
        let name = n.cast::<FrameworkElement>().and_then(|f| f.Name()).map(|x| x.to_string()).unwrap_or_default();
        let found = if let Ok(p) = n.cast::<Panel>() {
            p.Background().ok().map(|b| (b, Panel::BackgroundProperty()))
        } else if let Ok(c) = n.cast::<Control>() {
            c.Background().ok().map(|b| (b, Control::BackgroundProperty()))
        } else if let Ok(b) = n.cast::<Border>() {
            b.Background().ok().map(|br| (br, Border::BackgroundProperty()))
        } else {
            None
        };
        let line = match found {
            Some((brush, dp)) => {
                let what = describe(&brush);
                let dp = dp.map_err(err("a background property is missing"))?;
                save(frame, &n, Ok(dp.clone()))?;
                let _ = n.SetValue(&dp, &clear);
                format!("{class} #{name}: background {what} -> cleared")
            }
            None => format!("{class} #{name}: no background"),
        };
        report.push_str(&line);
        report.push('\n');
        node = VisualTreeHelper::GetParent(&n).ok();
    }
    let backdrop = unsafe {
        let mut v: i32 = -1;
        match FindWindowW(windows_core::w!("Shell_TrayWnd"), windows_core::PCWSTR::null()) {
            Ok(h) => {
                let _ = DwmGetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mut v as *mut i32 as *mut _, 4);
                v
            }
            Err(_) => -2,
        }
    };
    report.push_str(&format!("window backdrop type: {backdrop}\n"));
    let _ = std::fs::write(super::dir().join("taskbar-debug.txt"), report);
    Ok(())
}

/// "SolidColorBrush #AARRGGBB at 100%" and the like.
fn describe(b: &Brush) -> String {
    let class = b.cast::<IInspectable>().and_then(|c| c.GetRuntimeClassName()).map(|c| c.to_string()).unwrap_or_default();
    let class = class.rsplit('.').next().unwrap_or("").to_string();
    let opacity = b.Opacity().unwrap_or(1.0);
    match b.cast::<SolidColorBrush>().and_then(|s| s.Color()) {
        Ok(c) => format!("{class} #{:02X}{:02X}{:02X}{:02X} at {:.0}%", c.A, c.R, c.G, c.B, opacity * 100.0),
        Err(_) => format!("{class} at {:.0}%", opacity * 100.0),
    }
}
