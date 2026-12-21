//! The drawing calls of one canvas, grouped into the frames it paints.

use super::font::parse_canvas_font;
use super::{Area, Chart, DrawCommand};

/// The commands recorded between two paints form a frame. A call answers whether the canvas
/// has to be drawn again, and records nothing for an argument HTML canvas ignores.
#[derive(Default)]
pub struct Recording {
    pub(super) pending: Vec<DrawCommand>,
    /// The state in effect after the last frame: a setter lasts until the next one and the
    /// path until the next BeginPath, as on HTML canvas.
    state: Vec<DrawCommand>,
    frame: Vec<DrawCommand>,
    /// Takes the place of the calls.
    chart: Option<Chart>,
}

impl Recording {
    pub fn record(&mut self, command: DrawCommand) -> bool {
        let renders = command.renders();
        self.pending.push(command);
        renders
    }

    /// Forget everything drawn and keep colours, width, font and path.
    pub fn clear(&mut self) -> bool {
        self.carry_state();
        self.pending.clear();
        self.frame.clear();
        self.record(DrawCommand::Clear)
    }

    /// HTML canvas throws on a negative radius; here it records nothing either.
    pub fn arc(&mut self, x: f64, y: f64, r: f64, start: f64, end: f64) -> bool {
        [x, y, r, start, end].iter().all(|v| v.is_finite())
            && r >= 0.0
            && self.record(DrawCommand::Arc {
                x,
                y,
                r,
                start,
                end,
            })
    }

    /// A width that is not finite and positive keeps the previous one.
    pub fn set_line_width(&mut self, width: f64) -> bool {
        width.is_finite() && width > 0.0 && self.record(DrawCommand::SetLineWidth(width))
    }

    /// An invalid font spec keeps the previous font.
    pub fn set_font(&mut self, spec: &str) -> bool {
        parse_canvas_font(spec).is_some_and(|font| self.record(DrawCommand::SetFont(font)))
    }

    /// `command` over `area`.
    pub fn rect(&mut self, area: Area, command: fn(Area) -> DrawCommand) -> bool {
        area.is_finite() && self.record(command(area))
    }

    pub fn fill_text(&mut self, text: String, x: f64, y: f64) -> bool {
        x.is_finite()
            && y.is_finite()
            && self.record(DrawCommand::FillText {
                text,
                x,
                y,
                centered: false,
            })
    }

    pub fn set_chart(&mut self, chart: Chart) -> bool {
        self.chart = Some(chart);
        true
    }

    pub fn change_chart(&mut self, change: impl FnOnce(&mut Chart)) -> bool {
        self.chart.as_mut().map(change).is_some()
    }

    /// The commands to paint now: the pending ones when they draw something, or else the
    /// last frame again. A frame starts with the earlier state, so it replays alone.
    /// `size` is the one that the view has now.
    pub fn next_frame(&mut self, size: (f64, f64)) -> &[DrawCommand] {
        if let Some(chart) = &self.chart {
            self.frame = chart.frame(size);
            return &self.frame;
        }
        if self.pending.iter().any(DrawCommand::renders) {
            self.frame.clone_from(&self.state);
            self.carry_state();
            self.frame.append(&mut self.pending);
        }
        &self.frame
    }

    fn carry_state(&mut self) {
        for command in &self.pending {
            if matches!(command, DrawCommand::BeginPath) {
                self.state.retain(|kept| !kept.is_path());
            } else if command.is_path() {
                self.state.push(command.clone());
            } else if command.is_setter() {
                let kind = std::mem::discriminant(command);
                self.state
                    .retain(|kept| std::mem::discriminant(kept) != kind);
                self.state.push(command.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::DrawCommand::*;
    use super::*;

    const SIZE: (f64, f64) = (10.0, 10.0);
    const RED: [f64; 4] = [1.0, 0.0, 0.0, 1.0];

    fn record(recording: &mut Recording, commands: &[DrawCommand]) {
        for command in commands {
            recording.record(command.clone());
        }
    }

    #[test]
    fn a_setter_carries_into_the_next_frame() {
        let mut canvas = Recording::default();
        record(&mut canvas, &[SetFillColor(RED), FillPath]);
        assert_eq!(canvas.next_frame(SIZE), [SetFillColor(RED), FillPath]);
        canvas.record(StrokePath);
        assert_eq!(canvas.next_frame(SIZE), [SetFillColor(RED), StrokePath]);
    }

    #[test]
    fn the_path_carries_until_the_next_begin_path() {
        let mut canvas = Recording::default();
        let path = [MoveTo(0.0, 0.0), LineTo(10.0, 10.0)];
        record(&mut canvas, &path);
        canvas.record(StrokePath);
        canvas.next_frame(SIZE);
        canvas.record(FillPath);
        assert_eq!(
            canvas.next_frame(SIZE),
            [path[0].clone(), path[1].clone(), FillPath]
        );
        record(&mut canvas, &[BeginPath, StrokePath]);
        canvas.next_frame(SIZE);
        canvas.record(FillPath);
        assert_eq!(canvas.next_frame(SIZE), [FillPath]);
    }

    #[test]
    fn commands_that_draw_nothing_wait_for_one_that_does() {
        let mut canvas = Recording::default();
        assert!(canvas.record(StrokePath));
        canvas.next_frame(SIZE);
        assert!(!canvas.set_line_width(4.0));
        assert_eq!(
            canvas.next_frame(SIZE),
            [StrokePath],
            "the last frame repaints"
        );
        canvas.record(FillPath);
        assert_eq!(canvas.next_frame(SIZE), [SetLineWidth(4.0), FillPath]);
    }

    #[test]
    fn clear_keeps_the_state_only() {
        let mut canvas = Recording::default();
        record(&mut canvas, &[SetFillColor(RED), FillPath]);
        assert!(canvas.clear());
        assert_eq!(canvas.next_frame(SIZE), [SetFillColor(RED), Clear]);
        canvas.record(FillPath);
        assert_eq!(canvas.next_frame(SIZE), [SetFillColor(RED), FillPath]);
    }

    #[test]
    fn an_argument_html_canvas_ignores_records_nothing() {
        let mut canvas = Recording::default();
        let area = Area {
            x: 0.0,
            y: f64::NAN,
            w: 1.0,
            h: 1.0,
        };
        assert!(!canvas.rect(area, FillRect));
        assert!(!canvas.fill_text("a".into(), f64::INFINITY, 0.0));
        canvas.arc(0.0, 0.0, -1.0, 0.0, 1.0);
        canvas.set_line_width(0.0);
        canvas.set_font("nonsense");
        canvas.record(FillPath);
        assert_eq!(canvas.next_frame(SIZE), [FillPath]);
    }
}
