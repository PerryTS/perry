//! Replays a frame into a cairo context whose origin is the top left corner.

use super::images;
use gtk4::cairo::{Context, FontSlant, FontWeight, LineCap, LineJoin, LinearGradient, Operator};
use perry_ui::canvas::font::CanvasFont;
use perry_ui::canvas::path::{clockwise_sweep, Point};
use perry_ui::canvas::{centered_start, Area, Color, DrawCommand, DrawState};

pub(super) fn draw(cr: &Context, commands: &[DrawCommand], (width, height): (f64, f64)) {
    let mut state = DrawState::default();
    for command in commands {
        if state.apply(command) {
            continue;
        }
        // Each command starts from the same context; what outlives one is in `state`.
        cr.save().ok();
        match command {
            DrawCommand::Stroke { color, line_width } => {
                if let Some(line) = state.line() {
                    set_pen(cr, *color, *line_width);
                    add_line(cr, &line);
                    cr.stroke().ok();
                }
            }
            DrawCommand::FillGradient {
                from,
                to,
                horizontal,
            } => {
                if let Some(outline) = state.area_above(height) {
                    add_line(cr, &outline);
                    cr.clip();
                    let (x, y) = if *horizontal {
                        (width, 0.0)
                    } else {
                        (0.0, height)
                    };
                    let gradient = LinearGradient::new(0.0, 0.0, x, y);
                    for (offset, [r, g, b, a]) in [(0.0, *from), (1.0, *to)] {
                        gradient.add_color_stop_rgba(offset, r, g, b, a);
                    }
                    cr.set_source(&gradient).ok();
                    cr.paint().ok();
                }
            }
            DrawCommand::StrokePath => {
                set_pen(cr, state.stroke, state.line_width);
                add_path(cr, &state.path);
                cr.stroke().ok();
            }
            DrawCommand::FillPath => {
                set_color(cr, state.fill);
                add_path(cr, &state.path);
                cr.fill().ok();
            }
            DrawCommand::FillRect(area) => {
                set_color(cr, state.fill);
                rectangle(cr, area);
                cr.fill().ok();
            }
            DrawCommand::StrokeRect(area) => {
                set_color(cr, state.stroke);
                cr.set_line_width(state.line_width);
                rectangle(cr, area);
                cr.stroke().ok();
            }
            DrawCommand::ClearRect(area) => {
                cr.set_operator(Operator::Clear);
                rectangle(cr, area);
                cr.fill().ok();
            }
            DrawCommand::FillText {
                text,
                x,
                y,
                centered,
            } => {
                set_color(cr, state.fill);
                set_font(cr, &state.font);
                // show_text starts at the current point, on the alphabetic baseline, and
                // panics on a NUL.
                let text = text.replace('\0', "");
                let x = if *centered {
                    let width = cr.text_extents(&text).map_or(0.0, |size| size.x_advance());
                    centered_start(*x, width)
                } else {
                    *x
                };
                cr.move_to(x, *y);
                cr.show_text(&text).ok();
            }
            DrawCommand::DrawImage {
                image,
                source,
                target,
            } => images::draw(cr, *image, *source, *target),
            // The area starts every frame blank, and `state` took the rest.
            _ => {}
        }
        cr.restore().ok();
    }
}

fn set_color(cr: &Context, [r, g, b, a]: Color) {
    cr.set_source_rgba(r, g, b, a);
}

/// A stroke with round caps and joins.
fn set_pen(cr: &Context, color: Color, line_width: f64) {
    set_color(cr, color);
    cr.set_line_width(line_width);
    cr.set_line_cap(LineCap::Round);
    cr.set_line_join(LineJoin::Round);
}

fn rectangle(cr: &Context, area: &Area) {
    cr.rectangle(area.x, area.y, area.w, area.h);
}

/// Cairo's toy API takes one family; fontconfig substitutes a missing one.
fn set_font(cr: &Context, font: &CanvasFont) {
    let family = match font.families[0].as_str() {
        generic if generic.eq_ignore_ascii_case("system-ui") => "sans-serif",
        family => family,
    };
    let slant = if font.italic {
        FontSlant::Italic
    } else {
        FontSlant::Normal
    };
    let weight = if font.bold {
        FontWeight::Bold
    } else {
        FontWeight::Normal
    };
    cr.select_font_face(family, slant, weight);
    cr.set_font_size(font.size);
}

/// Makes one line through `points` the current path.
fn add_line(cr: &Context, points: &[Point]) {
    cr.new_path();
    for &(x, y) in points {
        cr.line_to(x, y);
    }
}

/// Makes `path` the current path. Cairo already treats a line_to with no current point as a
/// move_to and joins the current point to an arc's start, as HTML canvas does; its increasing
/// angles run clockwise with the origin at the top left.
fn add_path(cr: &Context, path: &[&DrawCommand]) {
    cr.new_path();
    for command in path {
        match **command {
            DrawCommand::MoveTo(x, y) => cr.move_to(x, y),
            DrawCommand::LineTo(x, y) => cr.line_to(x, y),
            DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            } => {
                let (start, sweep) = clockwise_sweep(start, end);
                cr.arc(x, y, r, start, start + sweep);
            }
            DrawCommand::ClosePath => cr.close_path(),
            _ => {}
        }
    }
}
