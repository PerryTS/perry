//! Drawing on a Canvas. An argument HTML canvas ignores records nothing here either.

use crate::widgets::canvas::{self, record, Area, DrawCommand};

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_create(width: f64, height: f64) -> i64 {
    canvas::create(width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_clear(handle: i64) {
    canvas::clear(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_begin_path(handle: i64) {
    record(handle, DrawCommand::BeginPath);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_move_to(handle: i64, x: f64, y: f64) {
    record(handle, DrawCommand::MoveTo(x, y));
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_line_to(handle: i64, x: f64, y: f64) {
    record(handle, DrawCommand::LineTo(x, y));
}

/// A non-finite argument records nothing. Nor does a negative radius, on which HTML canvas
/// throws.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_arc(h: i64, x: f64, y: f64, r: f64, start: f64, end: f64) {
    if [x, y, r, start, end].iter().all(|v| v.is_finite()) && r >= 0.0 {
        record(
            h,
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

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_close_path(h: i64) {
    record(h, DrawCommand::ClosePath);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_stroke(
    handle: i64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
    line_width: f64,
) {
    let color = [r, g, b, a];
    record(handle, DrawCommand::Stroke { color, line_width });
}

/// `direction` is 0 for top to bottom and 1 for left to right.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill_gradient(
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
    record(
        handle,
        DrawCommand::FillGradient {
            from: [r1, g1, b1, a1],
            to: [r2, g2, b2, a2],
            horizontal: direction >= 0.5,
        },
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_fill_color(h: i64, r: f64, g: f64, b: f64, a: f64) {
    record(h, DrawCommand::SetFillColor([r, g, b, a]));
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_stroke_color(h: i64, r: f64, g: f64, b: f64, a: f64) {
    record(h, DrawCommand::SetStrokeColor([r, g, b, a]));
}

/// A width that is not finite and positive keeps the previous one.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_line_width(h: i64, w: f64) {
    if w.is_finite() && w > 0.0 {
        record(h, DrawCommand::SetLineWidth(w));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill(h: i64) {
    record(h, DrawCommand::FillPath);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_stroke_path(h: i64) {
    record(h, DrawCommand::StrokePath);
}

fn record_finite(handle: i64, area: Area, command: fn(Area) -> DrawCommand) {
    if [area.x, area.y, area.w, area.h]
        .iter()
        .all(|v| v.is_finite())
    {
        record(handle, command(area));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    record_finite(handle, Area { x, y, w, h }, DrawCommand::FillRect);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_stroke_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    record_finite(handle, Area { x, y, w, h }, DrawCommand::StrokeRect);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_clear_rect(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    record_finite(handle, Area { x, y, w, h }, DrawCommand::ClearRect);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_set_font(h: i64, spec: i64) {
    canvas::set_font(h, spec as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_fill_text(h: i64, text: i64, x: f64, y: f64) {
    canvas::fill_text(h, text as *const u8, x, y);
}

/// Load an image for `drawImage`. Returns a promise.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_load_image(path: i64) -> i64 {
    canvas::load_image(path as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_canvas_draw_image(
    h: i64,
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
    let area = |x, y, w, h| Area { x, y, w, h };
    canvas::draw_image(h, image, area(sx, sy, sw, sh), area(dx, dy, dw, dh));
}
