#![cfg(target_os = "tvos")]

pub use perry_ui_apple::crash_log::{self, catch_callback_panic};
pub use perry_ui_apple::input::{menu, pointer};
pub use perry_ui_apple::system::{background, file_dialog, location, websocket};
#[cfg(feature = "geisterhand")]
pub use perry_ui_apple::uikit::geisterhand_style;
pub use perry_ui_apple::uikit::screenshot;
pub use perry_ui_apple::{uikit as widgets, ws_log};

pub mod app;
pub mod clipboard;
mod gc;
pub mod keyboard;
pub mod state;

// =============================================================================
// FFI exports — identical signatures to perry-ui-macos
//
// The bulk of the FFI surface is split topically under `ffi/`; only the few
// thunks that don't belong to any one widget group are inlined below. Every
// `#[unsafe(no_mangle)] pub extern "C" fn perry_ui_*` signature is preserved exactly
// — the split is purely organizational, no behavior changes.
// =============================================================================

pub mod ffi;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::app_create(title_ptr as *const u8, width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(app_handle: i64) {
    app::app_run(app_handle);
}

/// Register an external UIView (from a native library) as a Perry widget.
/// Alias of perry_ui_embed_nsview so cross-platform Perry code works unchanged on iOS.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_embed_nsview(uiview_ptr: i64) -> i64 {
    use objc2::rc::Retained;
    use objc2_ui_kit::UIView;
    if uiview_ptr == 0 {
        return 0;
    }
    match unsafe { Retained::retain(uiview_ptr as *mut UIView) } {
        Some(view) => {
            // Disable autoresizing mask → Auto Layout constraint translation.
            // Without this, the embedded view's autoresizing mask conflicts with
            // UIStackView layout constraints, causing black screen in HStack.
            let _: () = unsafe {
                objc2::msg_send![&*view, setTranslatesAutoresizingMaskIntoConstraints: false]
            };
            widgets::register_widget(view)
        }
        None => 0,
    }
}
