//! Replays a frame into a CoreGraphics context whose origin is the top left corner.

use super::command::{Area, DrawCommand};
use super::{image, text};
use crate::widgets::graphics::{color_space, set_fill_color, set_stroke_color};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use perry_ui::canvas_font::CanvasFont;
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

impl From<Area> for CGRect {
    fn from(area: Area) -> Self {
        CGRect::new(CGPoint::new(area.x, area.y), CGSize::new(area.w, area.h))
    }
}

/// # Safety
/// `ctx` must be the current graphics context.
pub(super) unsafe fn draw(ctx: *mut c_void, commands: &[DrawCommand], size: CGSize) {
    const BLACK: [f64; 4] = [0.0, 0.0, 0.0, 1.0];
    let (mut stroke, mut fill, mut line_width) = (BLACK, BLACK, 1.0);
    let mut font = CanvasFont::default();
    let mut path: Vec<&DrawCommand> = Vec::new();

    for command in commands {
        // Each command starts from the same context; what outlives one is in the locals above.
        CGContextSaveGState(ctx);
        match command {
            DrawCommand::BeginPath => path.clear(),
            DrawCommand::MoveTo(..)
            | DrawCommand::LineTo(..)
            | DrawCommand::Arc { .. }
            | DrawCommand::ClosePath => path.push(command),
            DrawCommand::SetStrokeColor(color) => stroke = *color,
            DrawCommand::SetFillColor(color) => fill = *color,
            DrawCommand::SetLineWidth(width) => line_width = *width,
            DrawCommand::SetFont(new) => font = new.clone(),
            DrawCommand::Stroke { color, line_width } => {
                if add_points(ctx, &path).is_some() {
                    set_pen(ctx, *color, *line_width);
                    CGContextStrokePath(ctx);
                }
            }
            DrawCommand::FillGradient {
                from,
                to,
                horizontal,
            } => {
                if let Some((first, last)) = add_points(ctx, &path) {
                    CGContextAddLineToPoint(ctx, last.0, size.height);
                    CGContextAddLineToPoint(ctx, first.0, size.height);
                    CGContextClosePath(ctx);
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
                set_pen(ctx, stroke, line_width);
                add_path(ctx, &path);
                CGContextStrokePath(ctx);
            }
            DrawCommand::FillPath => {
                set_fill_color(ctx, fill);
                add_path(ctx, &path);
                CGContextFillPath(ctx);
            }
            DrawCommand::FillRect(area) => {
                set_fill_color(ctx, fill);
                CGContextFillRect(ctx, (*area).into());
            }
            DrawCommand::StrokeRect(area) => {
                set_stroke_color(ctx, stroke);
                CGContextSetLineWidth(ctx, line_width);
                CGContextStrokeRect(ctx, (*area).into());
            }
            DrawCommand::ClearRect(area) => CGContextClearRect(ctx, (*area).into()),
            DrawCommand::FillText { text, x, y } => {
                text::draw(text, &font, fill, CGPoint::new(*x, *y))
            }
            DrawCommand::DrawImage {
                image,
                source,
                target,
            } => image::draw(ctx, *image, *source, *target),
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
            } => CGContextAddArc(ctx, x, y, r, start, clockwise_end(start, end), 0),
            DrawCommand::ClosePath if has_point => CGContextClosePath(ctx),
            _ => continue,
        }
        has_point = true;
    }
}

type Point = (f64, f64);

/// Makes one line through every point of `path` the current path and returns its ends, or
/// `None` when there is no line to draw.
unsafe fn add_points(ctx: *mut c_void, path: &[&DrawCommand]) -> Option<(Point, Point)> {
    let points = points(path);
    let [first, rest @ .., last] = points.as_slice() else {
        return None;
    };
    CGContextBeginPath(ctx);
    CGContextMoveToPoint(ctx, first.0, first.1);
    for (x, y) in rest.iter().chain([last]) {
        CGContextAddLineToPoint(ctx, *x, *y);
    }
    Some((*first, *last))
}

fn points(path: &[&DrawCommand]) -> Vec<Point> {
    let mut points = Vec::new();
    for command in path {
        match **command {
            DrawCommand::MoveTo(x, y) | DrawCommand::LineTo(x, y) => points.push((x, y)),
            DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            } => points.extend(arc_chords(x, y, r, start, end)),
            _ => {}
        }
    }
    points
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

/// The points of an HTML canvas `arc`, as chords of about two units, at least 8 per full turn.
fn arc_chords(x: f64, y: f64, r: f64, start: f64, end: f64) -> impl Iterator<Item = Point> {
    let sweep = clockwise_end(start, end) - start;
    let min_steps = (8.0 * sweep / std::f64::consts::TAU).ceil().max(1.0) as usize;
    let steps = ((sweep * r / 2.0).ceil() as usize).clamp(min_steps, 4096);
    (0..=steps).map(move |i| {
        let angle = start + sweep * i as f64 / steps as f64;
        (x + r * angle.cos(), y + r * angle.sin())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_chords_run_clockwise_from_start_to_end() {
        let points: Vec<_> =
            arc_chords(50.0, 50.0, 10.0, 0.0, std::f64::consts::FRAC_PI_2).collect();
        let close = |(x, y): Point, (ex, ey): Point| (x - ex).abs() < 1e-9 && (y - ey).abs() < 1e-9;
        assert!(close(points[0], (60.0, 50.0)), "{:?}", points[0]);
        assert!(
            close(*points.last().unwrap(), (50.0, 60.0)),
            "ends a quarter turn clockwise on screen (y down)"
        );
        assert!(points.len() >= 9, "a quarter circle is several chords");
        assert!(points
            .iter()
            .all(|&(x, y)| ((x - 50.0).hypot(y - 50.0) - 10.0).abs() < 1e-9));
    }
}
