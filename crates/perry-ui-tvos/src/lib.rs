#![cfg(target_os = "tvos")]

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::exports::*;
pub use perry_ui_apple::input::{menu, pointer};
pub use perry_ui_apple::system::{background, file_dialog, location, websocket};
#[cfg(feature = "geisterhand")]
pub use perry_ui_apple::uikit::geisterhand_style;
pub use perry_ui_apple::uikit::screenshot;
pub use perry_ui_apple::{state, uikit as widgets, ws_log};

pub mod app;
mod gc;
pub mod keyboard;

mod ffi;
