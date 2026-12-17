//! Replays a frame into a CoreGraphics context whose origin is the top left corner.

use super::{image, text};
use crate::widgets::graphics::{color_space, set_fill_color, set_stroke_color};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use perry_ui::canvas::path::{clockwise_sweep, Point};
use perry_ui::canvas::{Area, DrawCommand, DrawState};
use std::ffi::c_void;

unsafe extern "C" {
    fn CGContextSaveGState(c: *mut c_void);
    fn CGContextRestoreGState(c: *mut c_void);
    fn CGContextBeginPath(c: *mut c_void);
    fn CGContextMoveToPoint(c: *mut c_void, x: f64, y: f64);
    fn CGContextAddLineToPoint(c: *mut c_void, x: f64, y: f64);
    fn CGContextAddArc(
        c: *mut c_void,
        x: f64,
        y: f64,
        radius: f64,
        start: f64,
        end: f64,
        clockwise: i32,
    );
    fn CGContextClosePath(c: *mut c_void);
    fn CGContextStrokePath(c: *mut c_void);
    fn CGContextFillPath(c: *mut c_void);
    fn CGContextClip(c: *mut c_void);
    fn CGContextSetLineWidth(c: *mut c_void, width: f64);
    fn CGContextSetLineCap(c: *mut c_void, cap: i32);
    fn CGContextSetLineJoin(c: *mut c_void, join: i32);
    fn CGContextFillRect(c: *mut c_void, rect: CGRect);
    fn CGContextStrokeRect(c: *mut c_void, rect: CGRect);
    fn CGContextClearRect(c: *mut c_void, rect: CGRect);
    fn CGContextDrawLinearGradient(
        c: *mut c_void,
        gradient: *mut c_void,
        start: CGPoint,
        end: CGPoint,
        options: u32,
    );
    fn CGGradientCreateWithColorComponents(
        space: *mut c_void,
        components: *const f64,
        locations: *const f64,
        count: usize,
    ) -> *mut c_void;
    fn CGGradientRelease(gradient: *mut c_void);
}

pub(super) fn rect(area: Area) -> CGRect {
    CGRect::new(CGPoint::new(area.x, area.y), CGSize::new(area.w, area.h))
}

/// # Safety
/// `ctx` must be the current graphics context.
pub(super) unsafe fn draw(ctx: *mut c_void, commands: &[DrawCommand], size: CGSize) {
    let mut state = DrawState::default();
    for command in commands {
        if state.apply(command) {
            continue;
        }
        // Each command starts from the same context; what outlives one is in `state`.
        CGContextSaveGState(ctx);
        match command {
            DrawCommand::Stroke { color, line_width } => {
                if let Some(line) = state.line() {
                    add_line(ctx, &line);
                    set_pen(ctx, *color, *line_width);
                    CGContextStrokePath(ctx);
                }
            }
            DrawCommand::FillGradient {
                from,
                to,
                horizontal,
            } => {
                if let Some(outline) = state.area_above(size.height) {
                    add_line(ctx, &outline);
                    CGContextClip(ctx);
                    let end = if *horizontal {
                        CGPoint::new(size.width, 0.0)
                    } else {
                        CGPoint::new(0.0, size.height)
                    };
                    let gradient = CGGradientCreateWithColorComponents(
                        color_space(),
                        [*from, *to].as_ptr().cast(),
                        [0.0, 1.0].as_ptr(),
                        2,
                    );
                    CGContextDrawLinearGradient(ctx, gradient, CGPoint::new(0.0, 0.0), end, 0);
                    CGGradientRelease(gradient);
                }
            }
            DrawCommand::StrokePath => {
                set_pen(ctx, state.stroke, state.line_width);
                add_path(ctx, &state.path);
                CGContextStrokePath(ctx);
            }
            DrawCommand::FillPath => {
                set_fill_color(ctx, state.fill);
                add_path(ctx, &state.path);
                CGContextFillPath(ctx);
            }
            DrawCommand::FillRect(area) => {
                set_fill_color(ctx, state.fill);
                CGContextFillRect(ctx, rect(*area));
            }
            DrawCommand::StrokeRect(area) => {
                set_stroke_color(ctx, state.stroke);
                CGContextSetLineWidth(ctx, state.line_width);
                CGContextStrokeRect(ctx, rect(*area));
            }
            DrawCommand::ClearRect(area) => CGContextClearRect(ctx, rect(*area)),
            DrawCommand::FillText {
                text,
                x,
                y,
                centered,
            } => {
                let origin = CGPoint::new(*x, *y);
                text::draw(text, &state.font, state.fill, origin, *centered)
            }
            DrawCommand::DrawImage {
                image,
                source,
                target,
            } => image::draw(ctx, *image, *source, *target),
            // The view starts every frame blank, and `state` took the rest.
            _ => {}
        }
        CGContextRestoreGState(ctx);
    }
}

/// A stroke with round caps and joins.
unsafe fn set_pen(ctx: *mut c_void, color: [f64; 4], line_width: f64) {
    const ROUND: i32 = 1;
    set_stroke_color(ctx, color);
    CGContextSetLineWidth(ctx, line_width);
    CGContextSetLineCap(ctx, ROUND);
    CGContextSetLineJoin(ctx, ROUND);
}

/// Makes `path` the context's current path. A LineTo with no current point starts a subpath,
/// and an Arc joins the current point to its start, as on HTML canvas.
unsafe fn add_path(ctx: *mut c_void, path: &[&DrawCommand]) {
    CGContextBeginPath(ctx);
    let mut has_point = false;
    for command in path {
        match **command {
            DrawCommand::MoveTo(x, y) => CGContextMoveToPoint(ctx, x, y),
            DrawCommand::LineTo(x, y) if has_point => CGContextAddLineToPoint(ctx, x, y),
            DrawCommand::LineTo(x, y) => CGContextMoveToPoint(ctx, x, y),
            // The flipped axis turns CoreGraphics' counterclockwise (0) into clockwise.
            DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            } => {
                let (start, sweep) = clockwise_sweep(start, end);
                CGContextAddArc(ctx, x, y, r, start, start + sweep, 0);
            }
            DrawCommand::ClosePath if has_point => CGContextClosePath(ctx),
            _ => continue,
        }
        has_point = true;
    }
}

/// Makes one line through `points` the current path.
unsafe fn add_line(ctx: *mut c_void, points: &[Point]) {
    CGContextBeginPath(ctx);
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            CGContextMoveToPoint(ctx, x, y);
        } else {
            CGContextAddLineToPoint(ctx, x, y);
        }
    }
}
