//! What a canvas can be told to draw.

use super::font::CanvasFont;

/// Red, green, blue and alpha in sRGB, from 0 to 1.
pub type Color = [f64; 4];

/// Coordinates grow right and down from the top left corner.
#[derive(Clone, Debug, PartialEq)]
pub enum DrawCommand {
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
    /// Erases everything. It comes first in its frame, so a backend whose frames start blank
    /// does nothing for it.
    Clear,
    ClearRect(Area),
    FillText {
        text: String,
        /// Where the text starts, or its middle when it is centered.
        x: f64,
        /// The baseline.
        y: f64,
        centered: bool,
    },
    DrawImage {
        image: i64,
        source: Area,
        target: Area,
    },
}

/// Where a centered text of this width starts. One that is wider than its view keeps its start.
pub fn centered_start(middle: f64, width: f64) -> f64 {
    (middle - width / 2.0).max(0.0)
}

impl DrawCommand {
    pub(super) fn is_path(&self) -> bool {
        matches!(
            self,
            Self::MoveTo(..) | Self::LineTo(..) | Self::Arc { .. } | Self::ClosePath
        )
    }

    pub(super) fn is_setter(&self) -> bool {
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Area {
    /// Left, top, right and bottom. A negative width or height extends the area the other way.
    pub fn edges(&self) -> [f64; 4] {
        [
            self.x.min(self.x + self.w),
            self.y.min(self.y + self.h),
            self.x.max(self.x + self.w),
            self.y.max(self.y + self.h),
        ]
    }

    pub(super) fn is_finite(&self) -> bool {
        [self.x, self.y, self.w, self.h]
            .iter()
            .all(|v| v.is_finite())
    }
}
