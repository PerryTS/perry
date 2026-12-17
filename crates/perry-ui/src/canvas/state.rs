//! The drawing state while a frame replays.

use super::font::CanvasFont;
use super::path::{points, subpaths, Point, Subpath};
use super::{Color, DrawCommand};

/// Starts as HTML canvas does: black, one unit wide, no path.
pub struct DrawState<'a> {
    pub stroke: Color,
    pub fill: Color,
    pub line_width: f64,
    pub font: CanvasFont,
    /// The MoveTo, LineTo, Arc and ClosePath since the last BeginPath.
    pub path: Vec<&'a DrawCommand>,
}

impl Default for DrawState<'_> {
    fn default() -> Self {
        const BLACK: Color = [0.0, 0.0, 0.0, 1.0];
        Self {
            stroke: BLACK,
            fill: BLACK,
            line_width: 1.0,
            font: CanvasFont::default(),
            path: Vec::new(),
        }
    }
}

impl<'a> DrawState<'a> {
    /// Take in a command that changes the state. Answers whether it was one, and so draws
    /// nothing.
    pub fn apply(&mut self, command: &'a DrawCommand) -> bool {
        match command {
            DrawCommand::BeginPath => self.path.clear(),
            DrawCommand::SetStrokeColor(color) => self.stroke = *color,
            DrawCommand::SetFillColor(color) => self.fill = *color,
            DrawCommand::SetLineWidth(width) => self.line_width = *width,
            DrawCommand::SetFont(font) => self.font = font.clone(),
            path if path.is_path() => self.path.push(path),
            _ => return false,
        }
        true
    }

    /// The one line `Stroke` draws through every point of the path, when there are two or more.
    pub fn line(&self) -> Option<Vec<Point>> {
        let points = points(&self.path);
        (points.len() >= 2).then_some(points)
    }

    /// The outline `FillGradient` fills: `line` and straight down to `bottom` at both ends.
    pub fn area_above(&self, bottom: f64) -> Option<Vec<Point>> {
        let mut outline = self.line()?;
        let (first, last) = (outline[0].0, outline[outline.len() - 1].0);
        outline.extend([(last, bottom), (first, bottom)]);
        Some(outline)
    }

    pub fn subpaths(&self) -> Vec<Subpath> {
        subpaths(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gradient_fills_from_the_line_to_the_bottom_edge() {
        let commands = [
            DrawCommand::MoveTo(1.0, 2.0),
            DrawCommand::LineTo(5.0, 3.0),
            DrawCommand::FillPath,
        ];
        let mut state = DrawState::default();
        assert!(state.apply(&commands[0]));
        assert_eq!(state.area_above(9.0), None, "one point is no line");
        assert!(state.apply(&commands[1]));
        assert!(!state.apply(&commands[2]));
        assert_eq!(
            state.area_above(9.0).unwrap(),
            [(1.0, 2.0), (5.0, 3.0), (5.0, 9.0), (1.0, 9.0)]
        );
    }
}
