//! The styles whose parts a widget takes together.

use crate::color::Color;

/// A drop shadow. A positive `offset_y` moves it down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shadow {
    pub color: Color,
    pub blur: f64,
    pub offset_x: f64,
    pub offset_y: f64,
}

/// A gradient of two colours. Below 0.5 `direction` goes from top to bottom,
/// otherwise from left to right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gradient {
    pub from: Color,
    pub to: Color,
    pub direction: f64,
}

/// The style of one run of an `AttributedText`. A `font_size` of 0 is the
/// system's, and a colour without alpha is the label's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextRun {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub font_size: f64,
    pub color: Color,
}

/// The border of a widget, whose colour and width the program sets one by one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Border {
    pub color: Option<Color>,
    pub width: Option<f64>,
}
