//! Formulas in articles (`tdr_math`): laid out once per size, drawn as images
//! in the text's color. A formula is known by a number, so that it can stand
//! in a text as an emoji does.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use gpui::{Bounds, Corners, Hsla, Pixels, Window, point, px, size};
use tdr_math::Formula;

use crate::scale;

/// `displayMathMaxRenderWidth` and `Height` for text of 16 px.
const CAP: (f32, f32) = (1600., 1200.);
const CAP_TEXT: f32 = 16.;

type Laid = Option<Arc<Formula>>;

#[derive(Default)]
struct State {
    sources: Vec<Arc<str>>,
    ids: HashMap<Arc<str>, u32>,
    /// By the formula, the text's size in device pixels and whether it has a
    /// line of its own.
    laid: HashMap<(u32, u32, bool), Laid>,
}

static STATE: LazyLock<Mutex<State>> = LazyLock::new(Default::default);

/// The size of a formula in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Metrics {
    pub width: f32,
    pub ascent: f32,
    pub descent: f32,
}

pub fn id(tex: &str) -> u32 {
    let mut s = STATE.lock().unwrap();
    if let Some(id) = s.ids.get(tex) {
        return *id;
    }
    let id = s.sources.len() as u32;
    let source: Arc<str> = tex.into();
    s.sources.push(source.clone());
    s.ids.insert(source, id);
    id
}

pub fn source(id: u32) -> Arc<str> {
    let s = STATE.lock().unwrap();
    s.sources.get(id as usize).cloned().unwrap_or_default()
}

/// Laid out for a text of `text` logical pixels; `None`: it has an error, or
/// is too large.
fn laid(id: u32, text: f32, display: bool) -> Laid {
    let device = (text * scale::get()).round().max(1.);
    let key = (id, device as u32, display);
    if let Some(done) = STATE.lock().unwrap().laid.get(&key) {
        return done.clone();
    }
    let k = device / CAP_TEXT;
    let cap = ((CAP.0 * k).ceil() as u32, (CAP.1 * k).ceil() as u32);
    let formula = tdr_math::layout(&source(id), device, display, cap).map(Arc::new);
    STATE.lock().unwrap().laid.insert(key, formula.clone());
    formula
}

/// Its place in a line of text.
pub fn inline(id: u32, text: f32) -> Option<Metrics> {
    let f = laid(id, text, false)?;
    let to = |v: u32| v as f32 / scale::get();
    Some(Metrics {
        width: to(f.width),
        ascent: to(f.ink.0),
        descent: to(f.ink.1),
    })
}

/// Its width and height on a line of its own.
pub fn display_size(tex: &str, text: f32) -> Option<(f32, f32)> {
    let f = laid(id(tex), text, true)?;
    let to = |v: u32| v as f32 / scale::get();
    Some((to(f.width), to(f.height)))
}

fn paint(
    formula: &Formula,
    key: (u32, u32, bool),
    at: gpui::Point<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let c = gpui::Rgba::from(color);
    let to = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let rgba = [to(c.r), to(c.g), to(c.b), to(c.a)];
    if rgba[3] == 0 {
        return;
    }
    let Some(image) = crate::vector::cached_drawing(&(key, rgba), || formula.draw(rgba)) else {
        return;
    };
    let k = window.scale_factor();
    let snap = |v: Pixels| px((f32::from(v) * k).round() / k);
    let area = Bounds::new(
        point(snap(at.x), snap(at.y)),
        size(px(formula.width as f32 / k), px(formula.height as f32 / k)),
    );
    let _ = window.paint_image(area, Corners::default(), image, 0, false);
}

/// In a line of text, from `x` on its `baseline`.
pub fn paint_inline(
    id: u32,
    text: f32,
    (x, baseline): (Pixels, Pixels),
    color: Hsla,
    window: &mut Window,
) {
    if let Some(f) = laid(id, text, false) {
        let device = (text * scale::get()).round().max(1.) as u32;
        let top = baseline - px(f.ascent as f32 / scale::get());
        paint(&f, (id, device, false), point(x, top), color, window);
    }
}

/// On a line of its own, from its top left.
pub fn paint_display(
    tex: &str,
    text: f32,
    at: gpui::Point<Pixels>,
    color: Hsla,
    window: &mut Window,
) {
    let id = id(tex);
    if let Some(f) = laid(id, text, true) {
        let device = (text * scale::get()).round().max(1.) as u32;
        paint(&f, (id, device, true), at, color, window);
    }
}
