#![cfg(target_os = "visionos")]

pub mod app;
pub mod audio;
#[path = "../../perry-ui-ios/src/audio_playback.rs"]
pub mod audio_playback;
#[path = "../../perry-ui-ios/src/background.rs"]
pub mod background;
#[path = "../../perry-ui-ios/src/camera.rs"]
pub mod camera;
#[path = "../../perry-ui-ios/src/clipboard.rs"]
pub mod clipboard;
#[path = "../../perry-ui-ios/src/crash_log.rs"]
pub mod crash_log;
pub mod deeplinks_stub;
#[path = "../../perry-ui-ios/src/drag_drop.rs"]
pub mod drag_drop;
#[path = "../../perry-ui-ios/src/file_dialog.rs"]
pub mod file_dialog;
mod gc;
#[cfg(feature = "geisterhand")]
#[path = "../../perry-ui-ios/src/geisterhand_style.rs"]
pub mod geisterhand_style;
pub mod issue_552_stub;
#[path = "../../perry-ui-ios/src/location.rs"]
pub mod location;
pub mod media_playback;
#[path = "../../perry-ui-ios/src/menu.rs"]
pub mod menu;
pub mod network_stub;
#[path = "../../perry-ui-ios/src/pointer.rs"]
pub mod pointer;
pub mod screenshot;
pub mod state;
#[path = "../../perry-ui-ios/src/websocket.rs"]
pub mod websocket;
pub mod widgets;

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
mod ffi_media;
mod ffi_misc;
mod ffi_notifications;
mod ffi_system;
mod ffi_widgets_extra;

// The geisterhand modules shared with iOS reach these through the crate root, where iOS keeps them.
#[cfg(feature = "geisterhand")]
use {
    ffi_canvas::{perry_ui_widget_set_background_color, perry_ui_widget_set_corner_radius},
    ffi_core::{perry_ui_set_widget_hidden, perry_ui_state_set},
    ffi_cross::perry_ui_widget_set_enabled,
    ffi_focus_menu::perry_ui_textfield_set_string,
    ffi_layout::perry_ui_text_set_color,
    ffi_system::{
        perry_ui_widget_set_border_color, perry_ui_widget_set_border_width,
        perry_ui_widget_set_edge_insets, perry_ui_widget_set_opacity,
    },
};

/// Debug logging macro that writes to a file (NSLog/eprintln don't work reliably on iOS)
#[macro_export]
macro_rules! ws_log {
    ($($arg:tt)*) => {{
        use std::io::Write;
        let msg = format!($($arg)*);
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/hone-ws-ios.log") {
            let _ = writeln!(f, "{}", msg);
        }
    }};
}

/// Run a closure, catching any Rust panics so they don't abort across the FFI boundary.
/// Clears the crash log since the panic was caught (non-fatal).
pub fn catch_callback_panic<F: FnOnce() + std::panic::UnwindSafe>(label: &str, f: F) {
    if let Err(e) = std::panic::catch_unwind(f) {
        crash_log::clear_crash_log();

        let msg = if let Some(s) = e.downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = e.downcast_ref::<String>() {
            s.clone()
        } else {
            format!("{:?}", e)
        };
        // Log to file since iOS eprintln is invisible
        ws_log!("[perry] panic in {} (caught): {}", label, msg);
    }
}
