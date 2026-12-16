//! A chart is a canvas whose frame follows from its data and the size of its view.

use super::font::CanvasFont;
use super::{Area, Color, DrawCommand, Recording};
use std::f64::consts::{FRAC_PI_2, TAU};

const PADDING: f64 = 24.0;
const TITLE_HEIGHT: f64 = 22.0;
const TITLE_BASELINE: f64 = 18.0;
const WHITE: Color = [1.0, 1.0, 1.0, 1.0];
const AXIS: Color = [0.7, 0.7, 0.7, 1.0];
const TEXT: Color = [0.1, 0.1, 0.1, 1.0];
const PALETTE: [Color; 8] = [
    [0.20, 0.55, 0.92, 1.0],
    [0.94, 0.38, 0.40, 1.0],
    [0.32, 0.78, 0.42, 1.0],
    [0.95, 0.69, 0.20, 1.0],
    [0.62, 0.42, 0.86, 1.0],
    [0.18, 0.74, 0.78, 1.0],
    [0.86, 0.40, 0.62, 1.0],
    [0.55, 0.55, 0.55, 1.0],
];

enum Kind {
    Line,
    Bar,
    Pie,
}

pub struct Chart {
    kind: Kind,
    title: String,
    values: Vec<f64>,
}

impl Chart {
    /// 0 is line, 1 bar and 2 pie.
    pub fn new(kind: i64) -> Self {
        Self {
            kind: match kind {
                1 => Kind::Bar,
                2 => Kind::Pie,
                _ => Kind::Line,
            },
            title: String::new(),
            values: Vec::new(),
        }
    }

    pub fn set_title(&mut self, title: String) {
        self.title = title;
    }

    /// A value that is not finite has no place in the plot.
    pub fn add(&mut self, value: f64) {
        if value.is_finite() {
            self.values.push(value);
        }
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    pub(super) fn frame(&self, (width, height): (f64, f64)) -> Vec<DrawCommand> {
        let mut frame = Recording::default();
        fill(&mut frame, WHITE, [0.0, 0.0, width, height]);
        let mut top = PADDING;
        if !self.title.is_empty() {
            top += TITLE_HEIGHT;
            frame.record(DrawCommand::SetFillColor(TEXT));
            frame.record(DrawCommand::SetFont(CanvasFont {
                size: 14.0,
                ..CanvasFont::default()
            }));
            frame.record(DrawCommand::FillText {
                text: self.title.clone(),
                x: width / 2.0,
                y: TITLE_BASELINE,
                centered: true,
            });
        }
        let plot = Area {
            x: PADDING,
            y: top,
            w: (width - 2.0 * PADDING).max(1.0),
            h: (height - PADDING - top).max(1.0),
        };
        if !self.values.is_empty() {
            match self.kind {
                Kind::Line => line(&mut frame, plot, &self.values),
                Kind::Bar => bars(&mut frame, plot, &self.values),
                Kind::Pie => pie(&mut frame, plot, &self.values),
            }
        }
        frame.pending
    }
}

fn line(frame: &mut Recording, plot: Area, values: &[f64]) {
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let range = if max - min < 1e-9 { 1.0 } else { max - min };
    let step = plot.w / (values.len() as f64 - 1.0).max(1.0);
    let bottom = plot.y + plot.h;
    let axis = [(plot.x, bottom), (plot.x + plot.w, bottom)];
    stroke(frame, AXIS, 1.0, axis.into_iter());
    let points = values.iter().enumerate().map(|(i, value)| {
        let height = (value - min) / range * plot.h;
        (plot.x + i as f64 * step, bottom - height)
    });
    stroke(frame, PALETTE[0], 2.0, points);
}

fn stroke(
    frame: &mut Recording,
    color: Color,
    line_width: f64,
    points: impl Iterator<Item = (f64, f64)>,
) {
    frame.record(DrawCommand::BeginPath);
    for (x, y) in points {
        frame.record(DrawCommand::LineTo(x, y));
    }
    frame.record(DrawCommand::Stroke { color, line_width });
}

/// A value that is not positive has no bar.
fn bars(frame: &mut Recording, plot: Area, values: &[f64]) {
    let max = values.iter().copied().fold(0.0, f64::max);
    if max <= 0.0 {
        return;
    }
    let slot = plot.w / values.len() as f64;
    for (i, value) in values.iter().enumerate().filter(|(_, value)| **value > 0.0) {
        let height = value / max * plot.h;
        let x = plot.x + (i as f64 + 0.15) * slot;
        fill(
            frame,
            PALETTE[i % PALETTE.len()],
            [x, plot.y + plot.h - height, slot * 0.7, height],
        );
    }
}

fn fill(frame: &mut Recording, color: Color, [x, y, w, h]: [f64; 4]) {
    frame.record(DrawCommand::SetFillColor(color));
    frame.record(DrawCommand::FillRect(Area { x, y, w, h }));
}

/// Slices run clockwise from 12 o'clock. A value that is not positive has none.
fn pie(frame: &mut Recording, plot: Area, values: &[f64]) {
    let total: f64 = values.iter().filter(|value| **value > 0.0).sum();
    let (x, y) = (plot.x + plot.w / 2.0, plot.y + plot.h / 2.0);
    let r = (plot.w.min(plot.h) / 2.0 - 4.0).max(0.0);
    let mut start = -FRAC_PI_2;
    for (i, value) in values.iter().enumerate().filter(|(_, value)| **value > 0.0) {
        let end = start + value / total * TAU;
        frame.record(DrawCommand::SetFillColor(PALETTE[i % PALETTE.len()]));
        frame.record(DrawCommand::BeginPath);
        if *value < total {
            frame.record(DrawCommand::MoveTo(x, y));
        }
        // A whole turn that rounds down would otherwise leave a slice out.
        let end = if *value < total {
            end
        } else {
            start + 2.0 * TAU
        };
        frame.record(DrawCommand::Arc {
            x,
            y,
            r,
            start,
            end,
        });
        frame.record(DrawCommand::ClosePath);
        frame.record(DrawCommand::FillPath);
        start = end;
    }
}

/// The `chart` module of a backend, over the canvas module that it already has.
#[macro_export]
macro_rules! canvas_chart {
    ($($canvas:ident)::+) => {
        use $($canvas)::+::{create as create_canvas, update};
        use $crate::canvas::{text, Chart};

        pub fn create(kind: i64, width: f64, height: f64) -> i64 {
            let handle = create_canvas(width.max(40.0), height.max(40.0));
            update(handle, |canvas| canvas.set_chart(Chart::new(kind)));
            handle
        }

        // shortcut: the label is not drawn, keep it in `Chart` when charts get axis labels.
        pub fn add_data_point(handle: i64, _label_ptr: *const u8, value: f64) {
            update(handle, |canvas| canvas.change_chart(|chart| chart.add(value)));
        }

        pub fn clear_data(handle: i64) {
            update(handle, |canvas| canvas.change_chart(Chart::clear));
        }

        pub fn set_title(handle: i64, title_ptr: *const u8) {
            let title = text(title_ptr as i64);
            update(handle, |canvas| canvas.change_chart(|chart| chart.set_title(title)));
        }

        pub fn reload(handle: i64) {
            update(handle, |canvas| canvas.change_chart(|_| {}));
        }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chart(kind: i64, values: &[f64]) -> Vec<DrawCommand> {
        let mut chart = Chart::new(kind);
        values.iter().for_each(|value| chart.add(*value));
        // The plot is 100 by 100.
        chart.frame((148.0, 148.0))
    }

    #[test]
    fn a_bar_has_seven_tenths_of_its_slot_and_stands_on_the_bottom() {
        let bars: Vec<[f64; 4]> = chart(1, &[1.0, 4.0, -2.0, 0.0])
            .iter()
            .filter_map(|command| match command {
                DrawCommand::FillRect(Area { x, y, w, h }) => Some([*x, *y, *w, *h]),
                _ => None,
            })
            .skip(1)
            .collect();
        assert_eq!(
            bars,
            [[27.75, 99.0, 17.5, 25.0], [52.75, 24.0, 17.5, 100.0]]
        );
    }

    #[test]
    fn a_line_goes_from_the_lowest_value_to_the_highest() {
        let points = |values: &[f64]| -> Vec<(f64, f64)> {
            chart(0, values)
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::LineTo(x, y) => Some((*x, *y)),
                    _ => None,
                })
                .skip(2)
                .collect()
        };
        assert_eq!(
            points(&[5.0, 7.0, 6.0]),
            [(24.0, 124.0), (74.0, 24.0), (124.0, 74.0)]
        );
        assert_eq!(
            points(&[3.0, f64::NAN, 3.0]),
            [(24.0, 124.0), (124.0, 124.0)]
        );
    }

    #[test]
    fn a_pie_shares_one_turn_between_the_positive_values() {
        let slices = |values: &[f64]| -> Vec<(f64, f64)> {
            chart(2, values)
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::Arc { start, end, .. } => Some((*start, *end)),
                    _ => None,
                })
                .collect()
        };
        let quarter = FRAC_PI_2;
        assert_eq!(
            slices(&[1.0, -2.0, 0.0, 3.0]),
            [(-quarter, 0.0), (0.0, 3.0 * quarter)]
        );
        let [(start, end)] = slices(&[0.1])[..] else {
            panic!("one slice")
        };
        assert!(end - start >= TAU, "one value is the whole circle");
        assert_eq!(slices(&[0.0, -1.0]), []);
    }

    #[test]
    fn a_chart_fits_the_size_of_each_frame_and_a_title_lowers_its_plot() {
        let mut canvas = Recording::default();
        assert!(!canvas.change_chart(Chart::clear), "a canvas has no chart");
        assert!(canvas.set_chart(Chart::new(1)));
        assert!(canvas.change_chart(|chart| chart.add(1.0)));
        let bar = |canvas: &mut Recording, size| match canvas.next_frame(size).last() {
            Some(DrawCommand::FillRect(area)) => (area.y, area.h),
            other => panic!("{other:?}"),
        };
        assert_eq!(bar(&mut canvas, (148.0, 148.0)), (24.0, 100.0));
        assert_eq!(bar(&mut canvas, (148.0, 248.0)), (24.0, 200.0));
        canvas.change_chart(|chart| chart.set_title("Visits".into()));
        assert_eq!(bar(&mut canvas, (148.0, 170.0)), (46.0, 100.0));
    }
}
