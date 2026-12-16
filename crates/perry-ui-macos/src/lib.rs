#![cfg(target_os = "macos")]

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::system::{geolocation, location, network};

pub mod app;
pub mod background;
pub mod clipboard;
pub mod deeplinks;
mod display_link;
pub mod drag_drop;
pub mod ffi;
pub mod file_dialog;
mod gc;
pub mod image_picker;
pub mod keychain;
pub mod memory_pressure;
pub mod menu;
pub mod pointer;
pub mod srgb;
pub mod state;
pub mod tray;
pub mod unsupported;
pub mod widgets;
pub mod window;

pub mod screenshot;

#[cfg(feature = "geisterhand")]
pub mod geisterhand_style;

// =============================================================================
// FFI exports — these are the functions called from codegen-generated code.
// The implementations are split topically across `lib_ffi/*.rs` submodules to
// keep each file under ~600 lines; every `#[unsafe(no_mangle)] pub extern "C" fn
// perry_ui_*` symbol is preserved exactly so cross-module call sites emitted
// by perry-codegen still link by name.
// =============================================================================

mod lib_ffi {
    pub mod advanced_widgets;
    pub mod core_widgets;
    pub mod dialogs_lifecycle;
    pub mod interactivity;
    pub mod shared;
    pub mod style;
    pub mod system;
    pub mod system_aux;
    pub mod window_misc;
}

// Re-export the FFI entry points at the crate root so intra-crate callers
// that referenced the old `super::perry_ui_*` / `super::perry_system_*` paths
// (e.g. `app.rs::perry_system_is_dark_mode` and the `perry_ui_text_create`
// call inside `perry_ui_text_create_with_id`) continue to resolve unchanged.
// Linker-visible `#[unsafe(no_mangle)]` symbols remain unchanged either way; this is
// purely about Rust path resolution inside the crate.
pub use lib_ffi::advanced_widgets::*;
pub use lib_ffi::core_widgets::*;
pub use lib_ffi::dialogs_lifecycle::*;
pub use lib_ffi::interactivity::*;
pub use lib_ffi::shared::*;
pub use lib_ffi::style::*;
pub use lib_ffi::system::*;
pub use lib_ffi::system_aux::*;
pub use lib_ffi::window_misc::*;
