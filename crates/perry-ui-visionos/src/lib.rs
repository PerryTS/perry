#![cfg(target_os = "visionos")]

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::input::{drag_drop, menu, pointer};
pub use perry_ui_apple::system::{background, clipboard, file_dialog, location, websocket};
#[cfg(feature = "geisterhand")]
pub use perry_ui_apple::uikit::geisterhand_style;
pub use perry_ui_apple::uikit::{camera, screenshot};
pub use perry_ui_apple::{uikit as widgets, ws_log};

pub mod app;
mod gc;
pub mod state;

// FFI surface — same `#[unsafe(no_mangle)] perry_ui_*` / `perry_system_*` /
// `perry_media_*` / `hone_*` entry points as the pre-split lib.rs, just
// regrouped by topic so no single file balloons past ~2k LOC. Each
// sub-module starts with `use super::*;` so module references resolve
// against this root.
mod ffi_canvas;
mod ffi_core;
mod ffi_cross;
mod ffi_focus_menu;
mod ffi_hone;
mod ffi_keychain;
mod ffi_layout;
mod ffi_misc;
mod ffi_notifications;
mod ffi_system;
mod ffi_widgets_extra;
