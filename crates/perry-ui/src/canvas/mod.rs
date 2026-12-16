//! The 2D canvas up to the point where a backend paints it: the calls a program makes, the
//! state they leave behind, the geometry of a path and the images it has loaded.

mod chart;
mod command;
pub mod font;
pub mod images;
pub mod path;
mod recording;
mod state;

pub use crate::color::Color;
pub use chart::Chart;
pub use command::{centered_start, Area, DrawCommand};
pub use recording::Recording;
pub use state::DrawState;

/// The text of a runtime string a call was given.
pub fn text(string: i64) -> String {
    unsafe { perry_ffi::copy_string_from_raw(string as *const u8) }
}
