//! FFI exports: websocket, attributed text
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

use crate::*;

// =============================================================================
// Native iOS WebSocket (bypasses tokio which doesn't work on iOS)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn hone_ws_connect(url_ptr: i64) -> f64 {
    // Log to file for debugging (Perry GUI apps don't show stderr)
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/hone-ws-debug.log")
    {
        let _ = writeln!(f, "hone_ws_connect called, url_ptr={}", url_ptr);
        let ptr = url_ptr as *const u8;
        if !ptr.is_null() && url_ptr > 0x1000 {
            // SAFETY: the FFI contract supplies a runtime string.
            let url = unsafe { perry_ffi::copy_string_from_raw(ptr) };
            let preview: String = url.chars().take(200).collect();
            let _ = writeln!(f, "  url_str={}", preview);
        }
    }
    websocket::connect(url_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_ws_connect(url_nanboxed: f64) -> f64 {
    // Wrapper called with f64 NaN-boxed string — extract pointer
    let ptr = perry_runtime::js_get_string_pointer_unified(url_nanboxed);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/hone-ws-debug.log")
    {
        use std::io::Write;
        let _ = writeln!(
            f,
            "__wrapper_hone_ws_connect called, nanboxed={}, extracted_ptr={}",
            url_nanboxed, ptr
        );
    }
    hone_ws_connect(ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_ws_is_open(handle: f64) -> f64 {
    websocket::is_open(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_ws_is_open(handle: f64) -> f64 {
    websocket::is_open(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_ws_send(handle: f64, msg_ptr: i64) {
    websocket::send(handle, msg_ptr as *const u8)
}
#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_ws_send(handle: f64, msg_nanboxed: f64) {
    let ptr = perry_runtime::js_get_string_pointer_unified(msg_nanboxed);
    hone_ws_send(handle, ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_ws_receive(handle: f64) -> f64 {
    websocket::receive(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_ws_receive(handle: f64) -> f64 {
    websocket::receive(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_ws_message_count(handle: f64) -> f64 {
    websocket::message_count(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_ws_message_count(handle: f64) -> f64 {
    websocket::message_count(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn hone_ws_close(handle: f64) {
    websocket::close(handle)
}
#[unsafe(no_mangle)]
pub extern "C" fn __wrapper_hone_ws_close(handle: f64) {
    websocket::close(handle)
}

// --- Cross-platform toast + reactive setText stubs (Phase 2 v3.3) ---
// Full GTK4 implementation in perry-ui-gtk4. Present here so cross-platform
// code that calls showToast / setText links on iOS targets.

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_show_toast(_msg_ptr: i64) {}

/// `Text(content, id)`: register the label under `id` so `state.set(...)`
/// (lowered to `setText(id, …)`) can find it. Port of the macOS fix for
/// #599; the iOS stub ignored the id, so no state-bound text ever updated.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_create_with_id(text_ptr: i64, id_ptr: i64) -> i64 {
    let handle = crate::ffi::widgets_basic::perry_ui_text_create(text_ptr);
    if id_ptr != 0 {
        // SAFETY: the FFI contract supplies a runtime string.
        let id = unsafe { perry_ffi::copy_string_from_raw(id_ptr as *const u8) };
        crate::widgets::text_registry::register_text_id_handler(handle, id.as_ptr(), id.len());
    }
    handle
}

/// `setText(id, value)`: direct C-ABI entry point (port of macOS).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_text(id_ptr: i64, value_ptr: i64) {
    if id_ptr == 0 {
        return;
    }
    // SAFETY: non-null FFI arguments point to runtime strings.
    let id = unsafe { perry_ffi::copy_string_from_raw(id_ptr as *const u8) };
    let value = (value_ptr != 0)
        .then(|| unsafe { perry_ffi::copy_string_from_raw(value_ptr as *const u8) });
    let (value_data, value_len) = value
        .as_ref()
        .map_or((std::ptr::null(), 0), |value| (value.as_ptr(), value.len()));
    crate::widgets::text_registry::set_text_handler(id.as_ptr(), id.len(), value_data, value_len);
}

// =============================================================================
// AttributedText (Issue #710)
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_attributed_text_create() -> i64 {
    widgets::attributed_text::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_attributed_text_append(
    handle: i64,
    text_ptr: i64,
    bold: i64,
    italic: i64,
    underline: i64,
    font_size: f64,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    widgets::attributed_text::append(
        handle,
        text_ptr as *const u8,
        bold,
        italic,
        underline,
        font_size,
        r,
        g,
        b,
        a,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_attributed_text_clear(handle: i64) {
    widgets::attributed_text::clear(handle);
}
