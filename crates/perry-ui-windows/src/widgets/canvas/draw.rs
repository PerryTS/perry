//! Replays a frame with GDI, which has whole pixels and no transparency.

use super::{images, text};
use perry_ui::canvas::path::{Point, Subpath};
use perry_ui::canvas::{Area, Color, DrawCommand, DrawState};
use windows::Win32::Foundation::{COLORREF, POINT, RECT};
use windows::Win32::Graphics::Gdi::*;

/// The window keeps its pixels between frames, so a frame draws over the last one.
pub(super) unsafe fn draw(hdc: HDC, commands: &[DrawCommand], client: RECT) {
    let mut state = DrawState::default();
    for command in commands {
        if state.apply(command) {
            continue;
        }
        match command {
            DrawCommand::Stroke { color, line_width } => {
                if let Some(points) = state.line() {
                    let line = Subpath {
                        points,
                        closed: false,
                    };
                    stroke(hdc, &[line], *color, *line_width);
                }
            }
            DrawCommand::FillGradient {
                from,
                to,
                horizontal,
            } => {
                if let Some(outline) = state.area_above(client.bottom as f64) {
                    gradient(hdc, &outline, client, *from, *to, *horizontal);
                }
            }
            DrawCommand::StrokePath => {
                stroke(hdc, &state.subpaths(), state.stroke, state.line_width)
            }
            DrawCommand::FillPath => fill(hdc, &state.subpaths(), state.fill),
            DrawCommand::FillRect(area) => fill_rect(hdc, &rect(area), state.fill),
            DrawCommand::StrokeRect(Area { x, y, w, h }) => {
                let outline = Subpath {
                    points: vec![(*x, *y), (x + w, *y), (x + w, y + h), (*x, y + h)],
                    closed: true,
                };
                stroke(hdc, &[outline], state.stroke, state.line_width);
            }
            DrawCommand::Clear => fill_rect(hdc, &client, WHITE),
            DrawCommand::ClearRect(area) => fill_rect(hdc, &rect(area), WHITE),
            DrawCommand::FillText {
                text,
                x,
                y,
                centered,
            } => {
                let align = if *centered { TA_CENTER } else { TA_LEFT };
                text::draw(hdc, text, &state.font, state.fill, (*x, *y), align)
            }
            DrawCommand::DrawImage {
                image,
                source,
                target,
            } => images::draw(hdc, *image, *source, *target),
            // `state` took the rest.
            _ => {}
        }
    }
}

const WHITE: Color = [1.0; 4];

pub(super) fn colorref(color: Color) -> COLORREF {
    let [r, g, b, _] = color.map(|part| (part * 255.0) as u8 as u32);
    COLORREF(r | (g << 8) | (b << 16))
}

fn point((x, y): Point) -> POINT {
    POINT {
        x: x.round() as i32,
        y: y.round() as i32,
    }
}

fn rect(area: &Area) -> RECT {
    let [left, top, right, bottom] = area.edges().map(|edge| edge.round() as i32);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

unsafe fn fill_rect(hdc: HDC, rect: &RECT, color: Color) {
    let brush = CreateSolidBrush(colorref(color));
    FillRect(hdc, rect, brush);
    let _ = DeleteObject(brush.into());
}

/// Fills the subpaths as one nonzero-winding region, without an outline.
unsafe fn fill(hdc: HDC, subpaths: &[Subpath], color: Color) {
    let polygons = subpaths.iter().map(|s| &s.points).filter(|p| p.len() >= 2);
    let counts: Vec<i32> = polygons.clone().map(|points| points.len() as i32).collect();
    let points: Vec<POINT> = polygons.flatten().copied().map(point).collect();
    if counts.is_empty() {
        return;
    }
    let brush = CreateSolidBrush(colorref(color));
    let old_brush = SelectObject(hdc, brush.into());
    let old_pen = SelectObject(hdc, GetStockObject(NULL_PEN));
    SetPolyFillMode(hdc, WINDING);
    let _ = PolyPolygon(hdc, points.as_ptr(), &counts);
    SelectObject(hdc, old_pen);
    SelectObject(hdc, old_brush);
    let _ = DeleteObject(brush.into());
}

/// A PS_SOLID pen has round caps and joins.
unsafe fn stroke(hdc: HDC, subpaths: &[Subpath], color: Color, width: f64) {
    let pen = CreatePen(PS_SOLID, width.round() as i32, colorref(color));
    let old_pen = SelectObject(hdc, pen.into());
    for subpath in subpaths.iter().filter(|s| s.points.len() >= 2) {
        let mut line: Vec<POINT> = subpath.points.iter().copied().map(point).collect();
        if subpath.closed {
            line.push(line[0]);
        }
        let _ = Polyline(hdc, &line);
    }
    SelectObject(hdc, old_pen);
    let _ = DeleteObject(pen.into());
}

/// A band of one pixel for each step from `from` to `to`, clipped to `outline`.
unsafe fn gradient(
    hdc: HDC,
    outline: &[Point],
    client: RECT,
    from: Color,
    to: Color,
    horizontal: bool,
) {
    let outline: Vec<POINT> = outline.iter().copied().map(point).collect();
    let clip = CreatePolygonRgn(&outline, WINDING);
    SelectClipRgn(hdc, Some(clip));
    let steps = if horizontal {
        client.right
    } else {
        client.bottom
    };
    for i in 0..steps {
        let t = i as f64 / steps as f64;
        let color = std::array::from_fn(|part| from[part] * (1.0 - t) + to[part] * t);
        let band = if horizontal {
            RECT {
                left: i,
                right: i + 1,
                ..client
            }
        } else {
            RECT {
                top: i,
                bottom: i + 1,
                ..client
            }
        };
        fill_rect(hdc, &band, color);
    }
    SelectClipRgn(hdc, None);
    let _ = DeleteObject(clip.into());
}
