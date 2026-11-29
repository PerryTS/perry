// Canvas widget — custom drawing via GTK4 DrawingArea + Cairo
//
// Stores a command buffer that replays on each draw callback.
// Commands: BeginPath, MoveTo, LineTo, Stroke, FillGradient, Clear.

use gtk4::prelude::*;
use gtk4::DrawingArea;

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicI64, Ordering};

use super::register_widget;
use perry_ui::canvas_font::{parse_canvas_font, CanvasFont};

/// Drawing commands stored in command buffer.
#[derive(Clone)]
enum DrawCommand {
    BeginPath,
    MoveTo(f64, f64),
    LineTo(f64, f64),
    Stroke {
        r: f64,
        g: f64,
        b: f64,
        a: f64,
        line_width: f64,
    },
    FillGradient {
        r1: f64,
        g1: f64,
        b1: f64,
        a1: f64,
        r2: f64,
        g2: f64,
        b2: f64,
        a2: f64,
        direction: f64,
    },
    ClearRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    SetFillColor {
        r: f64,
        g: f64,
        b: f64,
        a: f64,
    },
    SetStrokeColor {
        r: f64,
        g: f64,
        b: f64,
        a: f64,
    },
    SetLineWidth(f64),
    FillRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    StrokeRect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    },
    Arc {
        x: f64,
        y: f64,
        r: f64,
        start: f64,
        end: f64,
    },
    ClosePath,
    FillPath,
    StrokePath,
    SetFont(CanvasFont),
    FillText {
        text: String,
        x: f64,
        y: f64,
    },
    DrawImage {
        image: i64,
        sx: f64,
        sy: f64,
        sw: f64,
        sh: f64,
        dx: f64,
        dy: f64,
        dw: f64,
        dh: f64,
    },
}

fn command_batch_renders(commands: &[DrawCommand]) -> bool {
    commands.iter().any(|cmd| {
        matches!(
            cmd,
            DrawCommand::Stroke { .. }
                | DrawCommand::FillGradient { .. }
                | DrawCommand::DrawImage { .. }
                | DrawCommand::ClearRect { .. }
                | DrawCommand::FillText { .. }
                | DrawCommand::FillRect { .. }
                | DrawCommand::StrokeRect { .. }
                | DrawCommand::FillPath
                | DrawCommand::StrokePath
        )
    })
}

/// Prefixes `commands` with the drawing state earlier batches left set, so a saved batch
/// replays alone and the state lasts as in HTML canvas: a setter until the next one, the
/// current path until the next BeginPath. Records the state `commands` leave into `state`.
fn carry_state(state: &mut Vec<DrawCommand>, commands: Vec<DrawCommand>) -> Vec<DrawCommand> {
    let mut batch = state.clone();
    let is_path = |cmd: &DrawCommand| {
        matches!(
            cmd,
            DrawCommand::MoveTo(..)
                | DrawCommand::LineTo(..)
                | DrawCommand::Arc { .. }
                | DrawCommand::ClosePath
        )
    };
    for cmd in &commands {
        if matches!(cmd, DrawCommand::BeginPath) {
            state.retain(|kept| !is_path(kept));
        } else if is_path(cmd) {
            state.push(cmd.clone());
        } else if matches!(
            cmd,
            DrawCommand::SetFillColor { .. }
                | DrawCommand::SetStrokeColor { .. }
                | DrawCommand::SetLineWidth(_)
                | DrawCommand::SetFont(_)
        ) {
            state.retain(|kept| std::mem::discriminant(kept) != std::mem::discriminant(cmd));
            state.push(cmd.clone());
        }
    }
    batch.extend(commands);
    batch
}

thread_local! {
    /// Pending canvas commands, keyed by widget handle
    static CANVAS_COMMANDS: RefCell<HashMap<i64, Vec<DrawCommand>>> = RefCell::new(HashMap::new());
    /// Last rendered command batch, used for native repaints that arrive before new commands.
    static CANVAS_LAST_FRAME: RefCell<HashMap<i64, Vec<DrawCommand>>> = RefCell::new(HashMap::new());
    /// Drawing state in effect after the last taken batch; see `carry_state`.
    static CANVAS_STATE: RefCell<HashMap<i64, Vec<DrawCommand>>> = RefCell::new(HashMap::new());
    /// Canvas sizes (width, height), keyed by widget handle
    static CANVAS_SIZES: RefCell<HashMap<i64, (f64, f64)>> = RefCell::new(HashMap::new());
    static CANVAS_IMAGES: RefCell<HashMap<i64, gtk4::gdk_pixbuf::Pixbuf>> = RefCell::new(HashMap::new());
    static IMAGE_CACHE: RefCell<HashMap<String, i64>> = RefCell::new(HashMap::new());
}

static NEXT_IMAGE_HANDLE: AtomicI64 = AtomicI64::new(1);

const JS_TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

unsafe extern "C" {
    fn js_object_alloc(class_id: u32, field_count: u32) -> *mut c_void;
    fn js_object_set_field_by_name(obj: *mut c_void, key: *const c_void, value: f64);
    fn js_object_get_field_by_name_f64(obj: *mut c_void, key: *const c_void) -> f64;
    fn js_string_from_bytes(data: *const u8, len: u32) -> *mut c_void;
    fn js_nanbox_pointer(ptr: i64) -> f64;
    fn js_nanbox_string(ptr: i64) -> f64;
    fn js_promise_resolved(value: f64) -> *mut c_void;
    fn js_promise_rejected(reason: f64) -> *mut c_void;
}

fn js_key(name: &[u8]) -> *mut c_void {
    unsafe { js_string_from_bytes(name.as_ptr(), name.len() as u32) }
}

fn resolved_image_promise(handle: i64, width: f64, height: f64) -> i64 {
    perry_ffi::runtime_layouts::image_result(handle, width, height)
}

fn rejected_image_promise(message: &str) -> i64 {
    unsafe {
        let reason =
            js_nanbox_string(js_string_from_bytes(message.as_ptr(), message.len() as u32) as i64);
        js_promise_rejected(reason) as i64
    }
}

fn image_handle_from_arg(image: i64) -> i64 {
    if image <= 0 {
        return image;
    }
    let key = js_key(b"__perryImageHandle");
    let value = unsafe { js_object_get_field_by_name_f64(image as *mut c_void, key) };
    if value.is_finite() && value > 0.0 {
        value as i64
    } else {
        image
    }
}

/// Create a Canvas widget with given dimensions.
pub fn create(width: f64, height: f64) -> i64 {
    crate::app::ensure_gtk_init();
    let area = DrawingArea::new();
    area.set_content_width(width as i32);
    area.set_content_height(height as i32);

    // Register early so we have the handle for the command buffer key
    let widget = area.clone().upcast::<gtk4::Widget>();
    let handle = register_widget(widget);

    CANVAS_COMMANDS.with(|cmds| {
        cmds.borrow_mut().insert(handle, Vec::new());
    });
    CANVAS_LAST_FRAME.with(|last| {
        last.borrow_mut().insert(handle, Vec::new());
    });
    CANVAS_SIZES.with(|s| {
        s.borrow_mut().insert(handle, (width, height));
    });

    // Set the draw function — replays the command buffer using Cairo
    area.set_draw_func(move |_area, cr, _w, _h| {
        let (canvas_w, canvas_h) =
            CANVAS_SIZES.with(|s| s.borrow().get(&handle).copied().unwrap_or((0.0, 0.0)));

        let commands = CANVAS_COMMANDS
            .with(|cmds| {
                let mut cmds = cmds.borrow_mut();
                cmds.get_mut(&handle).and_then(|pending| {
                    if pending.is_empty() || !command_batch_renders(pending) {
                        None
                    } else {
                        let commands = CANVAS_STATE.with(|s| {
                            carry_state(
                                s.borrow_mut().entry(handle).or_default(),
                                std::mem::take(pending),
                            )
                        });
                        CANVAS_LAST_FRAME.with(|last| {
                            last.borrow_mut().insert(handle, commands.clone());
                        });
                        Some(commands)
                    }
                })
            })
            .or_else(|| CANVAS_LAST_FRAME.with(|last| last.borrow().get(&handle).cloned()));

        if let Some(commands) = commands {
            // Track current path points for gradient fill
            let mut path_points: Vec<(f64, f64)> = Vec::new();
            let mut cur_fill = (0.0, 0.0, 0.0, 1.0);
            let mut cur_stroke = (0.0, 0.0, 0.0, 1.0);
            let mut cur_width = 1.0;
            let mut cur_font = CanvasFont::default();
            // The path the stateful fill()/stroke() render: its MoveTo, LineTo, Arc and ClosePath.
            let mut path: Vec<&DrawCommand> = Vec::new();

            for cmd in commands.iter() {
                match cmd {
                    DrawCommand::BeginPath => {
                        path_points.clear();
                        path.clear();
                    }
                    DrawCommand::MoveTo(x, y) => {
                        // GTK4/Cairo origin is top-left — same as TypeScript expects.
                        // No Y-flip needed (unlike macOS which is bottom-left).
                        path_points.push((*x, *y));
                        path.push(cmd);
                    }
                    DrawCommand::LineTo(x, y) => {
                        path_points.push((*x, *y));
                        path.push(cmd);
                    }
                    DrawCommand::Arc {
                        x,
                        y,
                        r,
                        start,
                        end,
                    } => {
                        path_points.extend(arc_chords(*x, *y, *r, *start, *end));
                        path.push(cmd);
                    }
                    DrawCommand::ClosePath => path.push(cmd),
                    DrawCommand::SetStrokeColor { r, g, b, a } => {
                        cur_stroke = (*r, *g, *b, *a);
                    }
                    DrawCommand::SetLineWidth(w) => cur_width = *w,
                    DrawCommand::FillRect { x, y, w, h } => {
                        cr.save().ok();
                        cr.set_source_rgba(cur_fill.0, cur_fill.1, cur_fill.2, cur_fill.3);
                        cr.rectangle(*x, *y, *w, *h);
                        cr.fill().ok();
                        cr.restore().ok();
                    }
                    DrawCommand::StrokeRect { x, y, w, h } => {
                        cr.save().ok();
                        cr.set_source_rgba(cur_stroke.0, cur_stroke.1, cur_stroke.2, cur_stroke.3);
                        cr.set_line_width(cur_width);
                        cr.rectangle(*x, *y, *w, *h);
                        cr.stroke().ok();
                        cr.restore().ok();
                    }
                    DrawCommand::FillPath => {
                        cr.save().ok();
                        cr.set_source_rgba(cur_fill.0, cur_fill.1, cur_fill.2, cur_fill.3);
                        add_path(cr, &path);
                        cr.fill().ok();
                        cr.restore().ok();
                    }
                    DrawCommand::StrokePath => {
                        cr.save().ok();
                        cr.set_source_rgba(cur_stroke.0, cur_stroke.1, cur_stroke.2, cur_stroke.3);
                        cr.set_line_width(cur_width);
                        add_path(cr, &path);
                        cr.stroke().ok();
                        cr.restore().ok();
                    }
                    DrawCommand::Stroke {
                        r,
                        g,
                        b,
                        a,
                        line_width,
                    } => {
                        if path_points.len() >= 2 {
                            cr.save().ok();
                            cr.set_source_rgba(*r, *g, *b, *a);
                            cr.set_line_width(*line_width);
                            cr.set_line_cap(gtk4::cairo::LineCap::Round);
                            cr.set_line_join(gtk4::cairo::LineJoin::Round);
                            cr.new_path();
                            cr.move_to(path_points[0].0, path_points[0].1);
                            for pt in &path_points[1..] {
                                cr.line_to(pt.0, pt.1);
                            }
                            cr.stroke().ok();
                            cr.restore().ok();
                        }
                    }
                    DrawCommand::FillGradient {
                        r1,
                        g1,
                        b1,
                        a1,
                        r2,
                        g2,
                        b2,
                        a2,
                        direction,
                    } => {
                        if path_points.len() >= 2 {
                            cr.save().ok();

                            // Build closed path for clipping — area under/beside the line
                            cr.new_path();
                            cr.move_to(path_points[0].0, path_points[0].1);
                            for pt in &path_points[1..] {
                                cr.line_to(pt.0, pt.1);
                            }
                            // Close to bottom edge (top-left origin, so canvas_h is bottom)
                            let last_x = path_points[path_points.len() - 1].0;
                            let first_x = path_points[0].0;
                            cr.line_to(last_x, canvas_h);
                            cr.line_to(first_x, canvas_h);
                            cr.close_path();
                            cr.clip();

                            // Draw linear gradient
                            let gradient = if *direction < 0.5 {
                                // Vertical: top to bottom
                                gtk4::cairo::LinearGradient::new(0.0, 0.0, 0.0, canvas_h)
                            } else {
                                // Horizontal: left to right
                                gtk4::cairo::LinearGradient::new(0.0, 0.0, canvas_w, 0.0)
                            };
                            gradient.add_color_stop_rgba(0.0, *r1, *g1, *b1, *a1);
                            gradient.add_color_stop_rgba(1.0, *r2, *g2, *b2, *a2);
                            cr.set_source(&gradient).ok();
                            cr.paint().ok();

                            cr.restore().ok();
                        }
                    }
                    DrawCommand::SetFillColor { r, g, b, a } => {
                        cur_fill = (*r, *g, *b, *a);
                    }
                    DrawCommand::SetFont(font) => {
                        cur_font = font.clone();
                    }
                    DrawCommand::FillText { text, x, y } => {
                        cr.save().ok();
                        cr.set_source_rgba(cur_fill.0, cur_fill.1, cur_fill.2, cur_fill.3);
                        // Cairo's toy API takes one family; fontconfig substitutes a missing one.
                        let family = match cur_font.families[0].to_ascii_lowercase().as_str() {
                            "system-ui" => "sans-serif".to_string(),
                            _ => cur_font.families[0].clone(),
                        };
                        cr.select_font_face(
                            &family,
                            if cur_font.italic {
                                gtk4::cairo::FontSlant::Italic
                            } else {
                                gtk4::cairo::FontSlant::Normal
                            },
                            if cur_font.bold {
                                gtk4::cairo::FontWeight::Bold
                            } else {
                                gtk4::cairo::FontWeight::Normal
                            },
                        );
                        cr.set_font_size(cur_font.size);
                        // show_text starts at the current point, on the alphabetic baseline.
                        cr.move_to(*x, *y);
                        cr.show_text(text).ok();
                        cr.restore().ok();
                    }
                    DrawCommand::ClearRect { x, y, w, h } => {
                        cr.save().ok();
                        cr.set_operator(gtk4::cairo::Operator::Clear);
                        cr.rectangle(*x, *y, *w, *h);
                        cr.fill().ok();
                        cr.restore().ok();
                    }
                    DrawCommand::DrawImage {
                        image,
                        sx,
                        sy,
                        sw,
                        sh,
                        dx,
                        dy,
                        dw,
                        dh,
                    } => {
                        CANVAS_IMAGES.with(|images| {
                            if let Some(pixbuf) = images.borrow().get(image) {
                                let src_w = if *sw > 0.0 {
                                    *sw
                                } else {
                                    pixbuf.width() as f64
                                };
                                let src_h = if *sh > 0.0 {
                                    *sh
                                } else {
                                    pixbuf.height() as f64
                                };
                                let dst_w = if *dw > 0.0 { *dw } else { src_w };
                                let dst_h = if *dh > 0.0 { *dh } else { src_h };
                                if src_w <= 0.0 || src_h <= 0.0 || dst_w <= 0.0 || dst_h <= 0.0 {
                                    return;
                                }
                                let src = pixbuf.new_subpixbuf(
                                    (*sx).max(0.0) as i32,
                                    (*sy).max(0.0) as i32,
                                    src_w as i32,
                                    src_h as i32,
                                );
                                let scaled = src
                                    .scale_simple(
                                        dst_w as i32,
                                        dst_h as i32,
                                        gtk4::gdk_pixbuf::InterpType::Bilinear,
                                    )
                                    .unwrap_or(src);
                                cr.save().ok();
                                // gdk4's `GdkCairoContextExt::set_source_pixbuf` (in scope via
                                // `gtk4::prelude::*`) — a method on the cairo Context, not a free
                                // function under `gtk4::gdk::cairo`.
                                cr.set_source_pixbuf(&scaled, *dx, *dy);
                                cr.paint().ok();
                                cr.restore().ok();
                            }
                        });
                    }
                }
            }
        }
    });

    handle
}

/// The end angle HTML canvas `arc` reaches from `start` going clockwise: a span of 2π or
/// more is the whole circle, any other span is taken modulo 2π.
fn clockwise_end(start: f64, end: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    if end - start >= tau {
        start + tau
    } else {
        start + (end - start).rem_euclid(tau)
    }
}

/// The points of an HTML canvas `arc`, as chords of about two units, at least 8 per full turn,
/// for the point list the colored stroke() and fillGradient read.
fn arc_chords(x: f64, y: f64, r: f64, start: f64, end: f64) -> impl Iterator<Item = (f64, f64)> {
    let sweep = clockwise_end(start, end) - start;
    let min_steps = (8.0 * sweep / std::f64::consts::TAU).ceil().max(1.0) as usize;
    let steps = ((sweep * r / 2.0).ceil() as usize).clamp(min_steps, 4096);
    (0..=steps).map(move |i| {
        let angle = start + sweep * i as f64 / steps as f64;
        (x + r * angle.cos(), y + r * angle.sin())
    })
}

/// Makes `path` cairo's current path. Cairo already treats a line_to with no current point as
/// a move_to and joins the current point to an arc's start, as HTML canvas does; its
/// increasing angles run clockwise in the top-left-origin space.
fn add_path(cr: &gtk4::cairo::Context, path: &[&DrawCommand]) {
    cr.new_path();
    for cmd in path {
        match **cmd {
            DrawCommand::MoveTo(x, y) => cr.move_to(x, y),
            DrawCommand::LineTo(x, y) => cr.line_to(x, y),
            DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            } => cr.arc(x, y, r, start, clockwise_end(start, end)),
            DrawCommand::ClosePath => cr.close_path(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use gtk4::prelude::*;

    const CHILD_ENV: &str = "PERRY_GTK4_CANVAS_FIRST_CALL_CHILD";

    /// A canvas can be a program's first GTK call, so `create` initializes GTK
    /// before constructing its `DrawingArea` (#7995). The body runs in a
    /// re-executed child so no other test has initialized GTK first. Without a
    /// display the child runs under `xvfb-run`; with neither, the test fails
    /// rather than passing without exercising GTK.
    #[test]
    fn create_as_first_gtk_call_returns_a_drawing_area() {
        if std::env::var_os(CHILD_ENV).is_some() {
            let handle = super::create(64.0, 32.0);
            let widget = super::super::get_widget(handle).expect("create returned no widget");
            assert!(widget.is::<gtk4::DrawingArea>());
            return;
        }
        let exe = std::env::current_exe().unwrap();
        let has_display =
            std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
        let mut child = if has_display {
            std::process::Command::new(&exe)
        } else {
            let mut xvfb = std::process::Command::new("xvfb-run");
            xvfb.arg("-a").arg(&exe);
            xvfb
        };
        let status = child
            .args([
                "--exact",
                "widgets::canvas::tests::create_as_first_gtk_call_returns_a_drawing_area",
                "--test-threads=1",
                "--nocapture",
            ])
            .env(CHILD_ENV, "1")
            .status()
            .unwrap_or_else(|e| {
                panic!("this test needs a display: no DISPLAY or WAYLAND_DISPLAY, and xvfb-run failed to start ({e})")
            });
        assert!(
            status.success(),
            "canvas create as the first GTK call failed: {status}"
        );
    }
}

/// Clear all drawing commands.
pub fn clear(handle: i64) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            CANVAS_STATE.with(|s| {
                carry_state(
                    s.borrow_mut().entry(handle).or_default(),
                    std::mem::take(commands),
                )
            });
        }
    });
    CANVAS_LAST_FRAME.with(|last| {
        if let Some(commands) = last.borrow_mut().get_mut(&handle) {
            commands.clear();
        }
    });
    // Trigger redraw
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}

/// Clear a rectangle to transparent, keeping what earlier commands drew outside it.
pub fn clear_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::ClearRect { x, y, w, h });
        }
    });
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}

fn push_cmd(handle: i64, cmd: DrawCommand) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(cmd);
        }
    });
}

fn redraw(handle: i64) {
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}

pub fn set_fill_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    push_cmd(handle, DrawCommand::SetFillColor { r, g, b, a });
}

pub fn set_stroke_color(handle: i64, r: f64, g: f64, b: f64, a: f64) {
    push_cmd(handle, DrawCommand::SetStrokeColor { r, g, b, a });
}

pub fn set_line_width(handle: i64, w: f64) {
    push_cmd(handle, DrawCommand::SetLineWidth(w));
}

pub fn fill_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    push_cmd(handle, DrawCommand::FillRect { x, y, w, h });
    redraw(handle);
}

pub fn stroke_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    push_cmd(handle, DrawCommand::StrokeRect { x, y, w, h });
    redraw(handle);
}

/// A non-finite argument or a negative radius records nothing; HTML canvas ignores the first
/// and throws on the second.
pub fn arc(handle: i64, x: f64, y: f64, r: f64, start: f64, end: f64) {
    if [x, y, r, start, end].iter().all(|v| v.is_finite()) && r >= 0.0 {
        push_cmd(
            handle,
            DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            },
        );
    }
}

pub fn close_path(handle: i64) {
    push_cmd(handle, DrawCommand::ClosePath);
}

pub fn fill(handle: i64) {
    push_cmd(handle, DrawCommand::FillPath);
    redraw(handle);
}

pub fn stroke_path(handle: i64) {
    push_cmd(handle, DrawCommand::StrokePath);
    redraw(handle);
}

/// An invalid font spec keeps the previous font, as HTML canvas does.
pub fn set_font(handle: i64, spec_ptr: *const u8) {
    let spec = unsafe { crate::widgets::image::str_from_header(spec_ptr) };
    if let Some(font) = parse_canvas_font(&spec) {
        push_cmd(handle, DrawCommand::SetFont(font));
    }
}

pub fn fill_text(handle: i64, text_ptr: *const u8, x: f64, y: f64) {
    if !(x.is_finite() && y.is_finite()) {
        return;
    }
    // cairo's show_text panics on an interior NUL.
    let text = unsafe { crate::widgets::image::str_from_header(text_ptr) }.replace('\0', "");
    push_cmd(handle, DrawCommand::FillText { text, x, y });
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}

/// Begin a new path.
pub fn begin_path(handle: i64) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::BeginPath);
        }
    });
}

/// Move pen to point.
pub fn move_to(handle: i64, x: f64, y: f64) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::MoveTo(x, y));
        }
    });
}

/// Line to point.
pub fn line_to(handle: i64, x: f64, y: f64) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::LineTo(x, y));
        }
    });
}

/// Stroke the current path.
pub fn stroke(handle: i64, r: f64, g: f64, b: f64, a: f64, line_width: f64) {
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::Stroke {
                r,
                g,
                b,
                a,
                line_width,
            });
        }
    });
    // Trigger redraw
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}

/// Fill the current path area with a gradient.
pub fn fill_gradient(
    handle: i64,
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
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::FillGradient {
                r1,
                g1,
                b1,
                a1,
                r2,
                g2,
                b2,
                a2,
                direction,
            });
        }
    });
    // Trigger redraw
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}

pub fn load_image(path_ptr: *const u8) -> i64 {
    crate::app::ensure_gtk_init();
    let raw = unsafe { crate::widgets::image::str_from_header(path_ptr) };
    let path = raw.split('\0').next().unwrap_or(&raw);
    let resolved = crate::ffi::layout::resolve_asset_path(path);
    let key = resolved.to_string_lossy().to_string();
    if let Some(handle) = IMAGE_CACHE.with(|c| c.borrow().get(&key).copied()) {
        if let Some((width, height)) = CANVAS_IMAGES.with(|images| {
            images
                .borrow()
                .get(&handle)
                .map(|pixbuf| (pixbuf.width() as f64, pixbuf.height() as f64))
        }) {
            return resolved_image_promise(handle, width, height);
        }
        return rejected_image_promise("Cached Canvas image handle was missing");
    }
    let pixbuf = match gtk4::gdk_pixbuf::Pixbuf::from_file(&resolved) {
        Ok(p) => p,
        Err(_) => return rejected_image_promise(&format!("Failed to load image: {}", key)),
    };
    let width = pixbuf.width() as f64;
    let height = pixbuf.height() as f64;
    let handle = NEXT_IMAGE_HANDLE.fetch_add(1, Ordering::Relaxed);
    CANVAS_IMAGES.with(|images| images.borrow_mut().insert(handle, pixbuf));
    IMAGE_CACHE.with(|cache| cache.borrow_mut().insert(key, handle));
    resolved_image_promise(handle, width, height)
}

pub fn draw_image(
    handle: i64,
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
    let image = image_handle_from_arg(image);
    CANVAS_COMMANDS.with(|cmds| {
        if let Some(commands) = cmds.borrow_mut().get_mut(&handle) {
            commands.push(DrawCommand::DrawImage {
                image,
                sx,
                sy,
                sw,
                sh,
                dx,
                dy,
                dw,
                dh,
            });
        }
    });
    if let Some(widget) = super::get_widget(handle) {
        if let Some(area) = widget.downcast_ref::<DrawingArea>() {
            area.queue_draw();
        }
    }
}
