//! The drawing calls a canvas records and the state they leave behind.

use crate::widgets::graphics::Color;
use perry_ui::canvas_font::CanvasFont;

/// Coordinates grow right and down from the top left corner.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::widgets) enum DrawCommand {
    BeginPath,
    MoveTo(f64, f64),
    LineTo(f64, f64),
    Arc {
        x: f64,
        y: f64,
        r: f64,
        start: f64,
        end: f64,
    },
    ClosePath,
    /// The path's points joined by lines, in a colour and width of its own.
    Stroke {
        color: Color,
        line_width: f64,
    },
    /// The area between the path's points and the bottom edge.
    FillGradient {
        from: Color,
        to: Color,
        horizontal: bool,
    },
    SetStrokeColor(Color),
    SetFillColor(Color),
    SetLineWidth(f64),
    SetFont(CanvasFont),
    StrokePath,
    FillPath,
    FillRect(Area),
    StrokeRect(Area),
    ClearRect(Area),
    FillText {
        text: String,
        x: f64,
        y: f64,
    },
    DrawImage {
        image: i64,
        source: Area,
        target: Area,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::widgets) struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl DrawCommand {
    fn is_path(&self) -> bool {
        matches!(
            self,
            Self::MoveTo(..) | Self::LineTo(..) | Self::Arc { .. } | Self::ClosePath
        )
    }

    fn is_setter(&self) -> bool {
        matches!(
            self,
            Self::SetStrokeColor(_)
                | Self::SetFillColor(_)
                | Self::SetLineWidth(_)
                | Self::SetFont(_)
        )
    }

    pub(super) fn renders(&self) -> bool {
        !(matches!(self, Self::BeginPath) || self.is_path() || self.is_setter())
    }
}

/// The commands of one canvas. Those recorded between two paints form a frame.
#[derive(Default)]
pub(super) struct Recording {
    pending: Vec<DrawCommand>,
    /// The state in effect after the last frame: a setter lasts until the next one and the
    /// path until the next BeginPath, as on HTML canvas.
    state: Vec<DrawCommand>,
    frame: Vec<DrawCommand>,
}

impl Recording {
    pub(super) fn push(&mut self, command: DrawCommand) {
        self.pending.push(command);
    }

    /// Forget everything drawn and keep the state.
    pub(super) fn clear(&mut self) {
        self.carry_state();
        self.pending.clear();
        self.frame.clear();
    }

    /// The commands to paint now: the pending ones when they draw something, or else the
    /// last frame again. A frame starts with the earlier state, so it replays alone.
    pub(super) fn next_frame(&mut self) -> &[DrawCommand] {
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

    const RED: Color = [1.0, 0.0, 0.0, 1.0];

    fn record(recording: &mut Recording, commands: &[DrawCommand]) {
        commands.iter().for_each(|c| recording.push(c.clone()));
    }

    #[test]
    fn a_setter_carries_into_the_next_frame() {
        let mut canvas = Recording::default();
        record(&mut canvas, &[SetFillColor(RED), FillPath]);
        assert_eq!(canvas.next_frame(), [SetFillColor(RED), FillPath]);
        canvas.push(StrokePath);
        assert_eq!(canvas.next_frame(), [SetFillColor(RED), StrokePath]);
    }

    #[test]
    fn the_path_carries_until_the_next_begin_path() {
        let mut canvas = Recording::default();
        let path = [MoveTo(0.0, 0.0), LineTo(10.0, 10.0)];
        record(&mut canvas, &path);
        canvas.push(StrokePath);
        canvas.next_frame();
        canvas.push(FillPath);
        assert_eq!(
            canvas.next_frame(),
            [path[0].clone(), path[1].clone(), FillPath]
        );
        record(&mut canvas, &[BeginPath, StrokePath]);
        canvas.next_frame();
        canvas.push(FillPath);
        assert_eq!(canvas.next_frame(), [FillPath]);
    }

    #[test]
    fn commands_that_draw_nothing_wait_for_one_that_does() {
        let mut canvas = Recording::default();
        record(&mut canvas, &[StrokePath]);
        canvas.next_frame();
        canvas.push(SetLineWidth(4.0));
        assert_eq!(canvas.next_frame(), [StrokePath], "the last frame repaints");
        canvas.push(FillPath);
        assert_eq!(canvas.next_frame(), [SetLineWidth(4.0), FillPath]);
    }

    #[test]
    fn clear_keeps_the_state_only() {
        let mut canvas = Recording::default();
        record(&mut canvas, &[SetFillColor(RED), FillPath]);
        canvas.clear();
        assert_eq!(canvas.next_frame(), []);
        canvas.push(FillPath);
        assert_eq!(canvas.next_frame(), [SetFillColor(RED), FillPath]);
    }
}
