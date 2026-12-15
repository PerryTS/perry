#![cfg(target_os = "ios")]
// The tvOS, visionOS and watchOS crates compile some of these files through
// `#[path]`: an edit here must still `cargo check` on their `-sim` targets.

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::{uikit as widgets, ws_log};

pub mod adaptive_layout;
pub mod app;
pub mod background;
pub mod camera;
pub mod clipboard;
pub mod deeplinks;
pub mod drag_drop;
pub mod file_dialog;
pub mod foundation_models;
mod gc;
pub mod geolocation;
pub mod image_picker;
pub mod keyboard;
pub mod location;
pub mod menu;
pub mod network;
pub mod notifications;
pub mod pointer;
pub mod screenshot;
pub mod share;
pub mod state;
pub mod websocket;

#[cfg(feature = "geisterhand")]
pub mod geisterhand_style;

// FFI exports — identical signatures to perry-ui-macos. Split into topical
// sub-modules for file-size hygiene (originally inline here, ~2,900 LOC).
mod ffi;

// Re-export the FFI entry points at the crate root so intra-crate callers that
// reference `crate::perry_ui_*` paths resolve — mirroring perry-ui-macos. The
// geisterhand glue (`app.rs` registration + `geisterhand_style.rs` dispatch)
// relies on this; without it the `geisterhand` feature build fails with E0425
// "cannot find ... in the crate root" (issue #1311). Linker-visible
// `#[unsafe(no_mangle)]` symbols are unaffected; this is purely Rust path resolution.
pub use ffi::camera::*;
pub use ffi::comms::*;
pub use ffi::dialogs_lifecycle::*;
pub use ffi::misc::*;
pub use ffi::security_notifications::*;
pub use ffi::system::*;
pub use ffi::widgets_advanced::*;
pub use ffi::widgets_basic::*;
