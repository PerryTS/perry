//! The geometry of a canvas path, with y growing down.

use super::DrawCommand;
use std::f64::consts::TAU;

pub type Point = (f64, f64);

/// A run of joined lines.
#[derive(Debug, PartialEq)]
pub struct Subpath {
    pub points: Vec<Point>,
    pub closed: bool,
}

/// Where an HTML canvas `arc` starts, within one turn, and how far it goes clockwise: a span of
/// 2π or more is the whole circle, any other span is taken modulo 2π.
pub fn clockwise_sweep(start: f64, end: f64) -> (f64, f64) {
    let span = end - start;
    let sweep = if span >= TAU {
        TAU
    } else {
        span.rem_euclid(TAU)
    };
    (start.rem_euclid(TAU), sweep)
}

/// The points of an HTML canvas `arc`, as chords of about two units, at least 8 per full turn.
fn arc_chords(x: f64, y: f64, r: f64, start: f64, end: f64) -> impl Iterator<Item = Point> {
    let (start, sweep) = clockwise_sweep(start, end);
    let min_steps = (8.0 * sweep / TAU).ceil().max(1.0) as usize;
    let steps = ((sweep * r / 2.0).ceil() as usize).clamp(min_steps, 4096);
    (0..=steps).map(move |i| {
        let angle = start + sweep * i as f64 / steps as f64;
        (x + r * angle.cos(), y + r * angle.sin())
    })
}

pub(super) fn points(path: &[&DrawCommand]) -> Vec<Point> {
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

/// The path as lines only. As on HTML canvas, a LineTo with no current point starts a subpath,
/// an arc joins the current point to its start, and closing a subpath starts the next one at
/// its first point.
pub(super) fn subpaths(path: &[&DrawCommand]) -> Vec<Subpath> {
    let mut subpaths: Vec<Subpath> = Vec::new();
    for command in path {
        if matches!(command, DrawCommand::ClosePath) {
            if let Some(current) = subpaths.last_mut() {
                current.closed = true;
                let points = vec![current.points[0]];
                subpaths.push(Subpath {
                    points,
                    closed: false,
                });
            }
            continue;
        }
        let points = points(&[command]);
        match subpaths.last_mut() {
            Some(current) if !matches!(command, DrawCommand::MoveTo(..)) => {
                current.points.extend(points)
            }
            _ => subpaths.push(Subpath {
                points,
                closed: false,
            }),
        }
    }
    subpaths
}

#[cfg(test)]
mod tests {
    use super::*;
    use DrawCommand::*;
    use std::f64::consts::{FRAC_PI_2, PI};

    fn close(a: Point, b: Point) -> bool {
        (a.0 - b.0).abs() < 1e-9 && (a.1 - b.1).abs() < 1e-9
    }

    fn arc(x: f64, y: f64, r: f64, start: f64, end: f64) -> DrawCommand {
        Arc {
            x,
            y,
            r,
            start,
            end,
        }
    }

    #[test]
    fn arcs_sweep_clockwise_as_html_canvas_does() {
        assert_eq!(clockwise_sweep(0.0, FRAC_PI_2), (0.0, FRAC_PI_2));
        assert_eq!(
            clockwise_sweep(FRAC_PI_2, 0.0),
            (FRAC_PI_2, 3.0 * FRAC_PI_2)
        );
        assert_eq!(clockwise_sweep(0.0, -FRAC_PI_2), (0.0, 3.0 * FRAC_PI_2));
        assert_eq!(clockwise_sweep(0.0, TAU), (0.0, TAU));
        assert_eq!(clockwise_sweep(PI, 4.0 * PI), (PI, TAU));
        assert_eq!(clockwise_sweep(-PI, PI / 2.0), (PI, 3.0 * FRAC_PI_2));
        assert_eq!(clockwise_sweep(1e18, 1e18 + 1024.0).1, TAU);
    }

    #[test]
    fn arc_chords_run_clockwise_from_start_to_end() {
        let points = points(&[&arc(50.0, 50.0, 10.0, 0.0, FRAC_PI_2)]);
        assert!(close(points[0], (60.0, 50.0)), "{:?}", points[0]);
        assert!(
            close(*points.last().unwrap(), (50.0, 60.0)),
            "ends a quarter turn clockwise on screen (y down)"
        );
        assert!(points.len() >= 9, "a quarter circle is several chords");
        assert!(
            points
                .iter()
                .all(|&(x, y)| ((x - 50.0).hypot(y - 50.0) - 10.0).abs() < 1e-9)
        );
    }

    #[test]
    fn subpaths_join_arcs_and_restart_after_close() {
        let subpaths = subpaths(&[
            &MoveTo(0.0, 0.0),
            &LineTo(10.0, 0.0),
            &arc(10.0, 10.0, 10.0, -FRAC_PI_2, 0.0),
            &ClosePath,
            &LineTo(0.0, 30.0),
        ]);
        let [first, second] = subpaths.as_slice() else {
            panic!("{subpaths:?}");
        };
        assert!(first.closed);
        assert!(close(first.points[1], (10.0, 0.0)));
        assert!(
            close(first.points[2], (10.0, 0.0)),
            "the arc starts at its start angle"
        );
        assert!(close(*first.points.last().unwrap(), (20.0, 10.0)));
        assert_eq!(second.points, [(0.0, 0.0), (0.0, 30.0)]);
        assert!(!second.closed);
    }

    #[test]
    fn a_small_full_circle_keeps_its_area() {
        let subpaths = subpaths(&[&arc(0.0, 0.0, 0.6, 0.0, TAU)]);
        assert_eq!(subpaths.len(), 1);
        assert!(
            subpaths[0].points.len() >= 9,
            "at least 8 chords per full turn"
        );
    }

    #[test]
    fn line_to_without_a_current_point_starts_a_subpath() {
        let subpaths = subpaths(&[&LineTo(5.0, 5.0), &LineTo(9.0, 5.0)]);
        assert_eq!(subpaths.len(), 1);
        assert_eq!(subpaths[0].points, [(5.0, 5.0), (9.0, 5.0)]);
    }
}
