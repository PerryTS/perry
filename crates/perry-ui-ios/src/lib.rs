#![cfg(target_os = "ios")]

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::input::{drag_drop, menu, pointer};
pub use perry_ui_apple::system::{
    background, clipboard, file_dialog, geolocation, location, network, websocket,
};
#[cfg(feature = "geisterhand")]
pub use perry_ui_apple::uikit::geisterhand_style;
pub use perry_ui_apple::uikit::{camera, screenshot};
pub use perry_ui_apple::{uikit as widgets, ws_log};

pub mod adaptive_layout;
pub mod app;
pub mod deeplinks;
pub mod foundation_models;
mod gc;
pub mod image_picker;
pub mod keyboard;
pub mod notifications;
pub mod share;
pub mod state;

// FFI exports — identical signatures to perry-ui-macos. Split into topical
// sub-modules for file-size hygiene (originally inline here, ~2,900 LOC).
mod ffi;

// `app.rs` hands some of these to the Geisterhand registry as `crate::perry_ui_*`.
pub use ffi::camera::*;
pub use ffi::comms::*;
pub use ffi::dialogs_lifecycle::*;
pub use ffi::misc::*;
pub use ffi::security_notifications::*;
pub use ffi::system::*;
pub use ffi::widgets_advanced::*;
pub use ffi::widgets_basic::*;
