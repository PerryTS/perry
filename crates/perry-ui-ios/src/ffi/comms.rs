//! FFI exports: websocket, attributed text
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

/// `showToast` compiles to the runtime's `perry_arkts_show_toast`, not to this.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_show_toast(_msg_ptr: i64) {}
