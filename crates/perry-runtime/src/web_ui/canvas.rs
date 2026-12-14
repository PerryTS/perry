//! `perry/ui` Canvas and `loadImage` over the browser's 2D context, which keeps
//! the drawing and its state as HTML canvas does.
use super::dom::{rgba, Dom};
use super::{with_text, Host};
use crate::object::js_object_get_field_by_name_f64;
use crate::{gc, promise, string, value, StringHeader};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::f64::consts::TAU;

#[cfg(test)]
use self::sink::*;

// Each `(ptr, len)` is a UTF-8 slice; each `(args, count)` a slice of numbers.
#[cfg(not(test))]
#[link(wasm_import_module = "env")]
unsafe extern "C" {
    /// Calls the context method `name` with `text`, if any, and the numbers,
    /// or assigns the property `name` when it is not a method.
    fn perry_dom_canvas(
        node: i32,
        name: *const u8,
        name_len: usize,
        text: *const u8,
        text_len: usize,
        args: *const f64,
        count: usize,
    );
    /// Fills the polygon after the four gradient ends in `args`; `colors` is
    /// two CSS colours separated by `;`.
    fn perry_dom_canvas_gradient(
        node: i32,
        args: *const f64,
        count: usize,
        colors: *const u8,
        colors_len: usize,
    );
    /// `args` are the nine-argument `drawImage`'s eight numbers.
    fn perry_dom_canvas_image(node: i32, image: i32, args: *const f64, count: usize);
    /// Suspends until the image decodes; 0 when it cannot.
    fn perry_dom_load_image(node: i32, url: *const u8, url_len: usize) -> i32;
}

#[derive(Default)]
struct Canvas {
    /// The size in CSS pixels, known before the canvas has a box.
    width: f64,
    height: f64,
    /// The current path's points, which `fillGradient` closes to the bottom
    /// edge; the context cannot be asked for them.
    path: Vec<f64>,
}

crate::perry_thread_local! {
    static CANVASES: RefCell<BTreeMap<i64, Canvas>> = RefCell::default();
    /// Loaded images by URL: the node and its natural size.
    static IMAGES: RefCell<BTreeMap<Vec<u8>, (i64, f64, f64)>> = RefCell::default();
}

fn canvas<T>(node: i64, f: impl FnOnce(&mut Canvas) -> T) -> Option<T> {
    CANVASES.with(|all| all.borrow_mut().get_mut(&node).map(f))
}

fn op(node: i64, name: &str, text: &[u8], args: &[f64]) {
    unsafe {
        perry_dom_canvas(
            node as i32,
            name.as_ptr(),
            name.len(),
            text.as_ptr(),
            text.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

/// A call on a widget that is not a canvas does nothing, as natively.
fn draw(node: i64, name: &str, args: &[f64]) {
    if canvas(node, |_| ()).is_some() {
        op(node, name, b"", args);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_create(width: f64, height: f64) -> i64 {
    let node = Dom::element("canvas");
    Dom::set_property(node, "width", width);
    Dom::set_property(node, "height", height);
    Dom::set_style(node, "width", &format!("{width}px"));
    Dom::set_style(node, "height", &format!("{height}px"));
    Dom::set_style(node, "flex", "0 0 auto");
    CANVASES.with(|all| {
        let state = Canvas {
            width,
            height,
            path: Vec::new(),
        };
        all.borrow_mut().insert(node, state)
    });
    // Round caps and joins, as macOS and GTK stroke a path.
    op(node, "lineCap", b"round", &[]);
    op(node, "lineJoin", b"round", &[]);
    node
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_set_fill_color(node: i64, r: f64, g: f64, b: f64, a: f64) {
    if canvas(node, |_| ()).is_some() {
        op(node, "fillStyle", rgba([r, g, b, a]).as_bytes(), &[]);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_set_stroke_color(node: i64, r: f64, g: f64, b: f64, a: f64) {
    if canvas(node, |_| ()).is_some() {
        op(node, "strokeStyle", rgba([r, g, b, a]).as_bytes(), &[]);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_set_line_width(node: i64, width: f64) {
    draw(node, "lineWidth", &[width]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_fill_rect(node: i64, x: f64, y: f64, w: f64, h: f64) {
    draw(node, "fillRect", &[x, y, w, h]);
}

/// A rectangle keeps mitred corners, as natively.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_stroke_rect(node: i64, x: f64, y: f64, w: f64, h: f64) {
    if canvas(node, |_| ()).is_some() {
        op(node, "lineJoin", b"miter", &[]);
        op(node, "strokeRect", b"", &[x, y, w, h]);
        op(node, "lineJoin", b"round", &[]);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_clear_rect(node: i64, x: f64, y: f64, w: f64, h: f64) {
    draw(node, "clearRect", &[x, y, w, h]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_begin_path(node: i64) {
    canvas(node, |c| c.path.clear());
    draw(node, "beginPath", &[]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_move_to(node: i64, x: f64, y: f64) {
    canvas(node, |c| c.path.extend([x, y]));
    draw(node, "moveTo", &[x, y]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_line_to(node: i64, x: f64, y: f64) {
    canvas(node, |c| c.path.extend([x, y]));
    draw(node, "lineTo", &[x, y]);
}

/// The arc as short chords, clockwise on screen, about 2pt each and at least 8
/// per turn: what `fillGradient` shades under.
fn chords(x: f64, y: f64, r: f64, start: f64, end: f64) -> impl Iterator<Item = [f64; 2]> {
    let sweep = if end - start >= TAU {
        TAU
    } else {
        (end - start).rem_euclid(TAU)
    };
    let steps = ((sweep * r / 2.0).ceil() as usize)
        .clamp((8.0 * sweep / TAU).ceil().max(1.0) as usize, 4096);
    (0..=steps).map(move |i| {
        let a = start + sweep * i as f64 / steps as f64;
        [x + r * a.cos(), y + r * a.sin()]
    })
}

/// A non-finite argument or a negative radius draws nothing, as natively.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_arc(node: i64, x: f64, y: f64, r: f64, start: f64, end: f64) {
    if [x, y, r, start, end].iter().all(|v| v.is_finite()) && r >= 0.0 {
        canvas(node, |c| {
            c.path.extend(chords(x, y, r, start, end).flatten())
        });
        draw(node, "arc", &[x, y, r, start, end]);
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_close_path(node: i64) {
    draw(node, "closePath", &[]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_fill(node: i64) {
    draw(node, "fill", &[]);
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_stroke_path(node: i64) {
    draw(node, "stroke", &[]);
}

/// Shades between the path and the bottom edge; a `direction` below 0.5 runs top
/// to bottom, any other left to right, across the whole canvas.
#[cfg_attr(not(test), unsafe(no_mangle))]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn perry_ui_canvas_fill_gradient(
    node: i64,
    r1: f64,
    g1: f64,
    b1: f64,
    a1: f64,
    r2: f64,
    g2: f64,
    b2: f64,
    a2: f64,
    direction: f64,
) {
    let Some(args) = canvas(node, |c| {
        let [first, .., last, _] = c.path[..] else {
            return None;
        };
        if c.path.len() < 4 {
            return None;
        }
        let mut args = if direction < 0.5 {
            vec![0.0, 0.0, 0.0, c.height]
        } else {
            vec![0.0, 0.0, c.width, 0.0]
        };
        args.extend_from_slice(&c.path);
        args.extend([last, c.height, first, c.height]);
        Some(args)
    })
    .flatten() else {
        return;
    };
    let colors = format!("{};{}", rgba([r1, g1, b1, a1]), rgba([r2, g2, b2, a2]));
    unsafe {
        perry_dom_canvas_gradient(
            node as i32,
            args.as_ptr(),
            args.len(),
            colors.as_ptr(),
            colors.len(),
        )
    }
}

#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_fill_text(node: i64, text: i64, x: f64, y: f64) {
    if canvas(node, |_| ()).is_none() {
        return;
    }
    let scope = gc::RuntimeHandleScope::new();
    let text = scope.root_string_ptr(text as *const StringHeader);
    with_text(&text, |text| {
        if !text.is_empty() {
            op(node, "fillText", text, &[x, y]);
        }
    });
}

/// An invalid spec keeps the previous font: the context ignores it.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_canvas_set_font(node: i64, spec: i64) {
    if canvas(node, |_| ()).is_none() {
        return;
    }
    let scope = gc::RuntimeHandleScope::new();
    let spec = scope.root_string_ptr(spec as *const StringHeader);
    with_text(&spec, |spec| op(node, "font", spec, &[]));
}

/// The resolved promise of `{ width, height, ready }`, or a rejected one.
#[cfg_attr(not(test), unsafe(no_mangle))]
pub extern "C" fn perry_ui_load_image(url: i64) -> i64 {
    let mut bytes = Vec::new();
    {
        let scope = gc::RuntimeHandleScope::new();
        let url = scope.root_string_ptr(url as *const StringHeader);
        with_text(&url, |url| bytes.extend_from_slice(url));
    }
    let known = IMAGES.with(|all| all.borrow().get(&bytes).copied());
    let (node, width, height) = match known {
        Some(image) => image,
        None => {
            let node = Dom::element("img");
            // SAFETY: the URL is an owned copy, so nothing moves while suspended.
            if unsafe { perry_dom_load_image(node as i32, bytes.as_ptr(), bytes.len()) } == 0 {
                let message = b"loadImage: the image could not be loaded";
                let message = string::js_string_from_builder_bytes(message);
                let reason = value::js_nanbox_string(message as i64);
                return promise::js_promise_rejected(reason) as i64;
            }
            let image = (
                node,
                Dom::property(node, "naturalWidth"),
                Dom::property(node, "naturalHeight"),
            );
            IMAGES.with(|all| all.borrow_mut().insert(bytes, image));
            image
        }
    };
    crate::object::runtime_layouts::perry_runtime_image_result(node, width, height)
}

/// Lowering passes all nine `drawImage` arguments; a size that is not positive
/// means the image's own.
#[cfg_attr(not(test), unsafe(no_mangle))]
#[allow(clippy::too_many_arguments)]
pub extern "C" fn perry_ui_canvas_draw_image(
    node: i64,
    image: i64,
    sx: f64,
    sy: f64,
    sw: f64,
    sh: f64,
    dx: f64,
    dy: f64,
    dw: f64,
    dh: f64,
) {
    if canvas(node, |_| ()).is_none() || image == 0 {
        return;
    }
    // The key's allocation can move the image record.
    let scope = gc::RuntimeHandleScope::new();
    let image = scope.root_nanbox_f64(value::js_nanbox_pointer(image));
    let key = string::js_string_from_builder_bytes(b"__perryImageHandle");
    let image = value::js_nanbox_get_pointer(image.get_nanbox_f64());
    let source = js_object_get_field_by_name_f64(image as *const _, key);
    let Some((source, width, height)) = IMAGES.with(|all| {
        all.borrow()
            .values()
            .find(|(node, ..)| *node as f64 == source)
            .copied()
    }) else {
        return;
    };
    let or = |size: f64, natural: f64| if size > 0.0 { size } else { natural };
    let (sw, sh) = (or(sw, width), or(sh, height));
    let args = [sx, sy, sw, sh, dx, dy, or(dw, sw), or(dh, sh)];
    unsafe { perry_dom_canvas_image(node as i32, source as i32, args.as_ptr(), args.len()) }
}

#[cfg(test)]
mod sink {
    pub(super) unsafe fn perry_dom_canvas(
        _: i32,
        _: *const u8,
        _: usize,
        _: *const u8,
        _: usize,
        _: *const f64,
        _: usize,
    ) {
    }
    pub(super) unsafe fn perry_dom_canvas_gradient(
        _: i32,
        _: *const f64,
        _: usize,
        _: *const u8,
        _: usize,
    ) {
    }
    pub(super) unsafe fn perry_dom_canvas_image(_: i32, _: i32, _: *const f64, _: usize) {}
    pub(super) unsafe fn perry_dom_load_image(_: i32, _: *const u8, _: usize) -> i32 {
        0
    }
}
