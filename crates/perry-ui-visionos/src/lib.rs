#![cfg(target_os = "visionos")]

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::exports::*;
pub use perry_ui_apple::input::{drag_drop, menu, pointer};
pub use perry_ui_apple::system::{background, clipboard, file_dialog, location, websocket};
#[cfg(feature = "geisterhand")]
pub use perry_ui_apple::uikit::geisterhand_style;
pub use perry_ui_apple::uikit::{camera, screenshot};
pub use perry_ui_apple::{state, uikit as widgets, ws_log};

pub mod app;
mod gc;

mod ffi;
