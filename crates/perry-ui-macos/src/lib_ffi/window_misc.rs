use crate::ffi::js_string_from_bytes;
use crate::*;

/// Create a LazyVStack with row count and render closure. Returns handle.
/// count arrives as f64 from codegen — cast to i64 internally.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_create(count: f64, render_closure: f64) -> i64 {
    widgets::lazyvstack::create(count as i64, render_closure)
}

/// Update the row count of a LazyVStack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_update(handle: i64, count: i64) {
    widgets::lazyvstack::update_count(handle, count);
}

/// Set the uniform row height on a virtualized LazyVStack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_row_height(handle: i64, height: f64) {
    widgets::lazyvstack::set_row_height(handle, height);
}

// =============================================================================
// SplitView — NSSplitView with a draggable vertical divider.
// The dispatch table calls `SplitView()` with no arguments and
// `splitViewAddChild(parent, child)` with two, so `_left_width` / `_index`
// carry whatever is left in those registers and are ignored.
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_create() -> i64 {
    widgets::splitview::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_add_child(parent: i64, child: i64) {
    widgets::splitview::add_child(parent, child);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vbox_create() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vbox_add_child(_parent: i64, _child: i64, _slot: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vbox_finalize(_parent: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_frame_split_create(_left_width: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_frame_split_add_child(_parent: i64, _child: i64) {}

// =============================================================================
// Screen detection stubs — iOS-only, macOS uses desktop defaults in TS.
// Return 0/NaN so the TS validation rejects them and falls back to defaults.
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_width() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_screen_height() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_scale_factor() -> f64 {
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_orientation() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_on_layout_change(_callback: f64) {}

/// perry_get_device_idiom() → "mac" — the device form-factor string for
/// macOS per the perry/system contract ("phone" / "pad" / "mac" / "tv" /
/// "watch" / "vision" / "desktop"). Returns a raw `*mut StringHeader`
/// (i64); the dispatch row is `ReturnKind::Str`, so codegen NaN-boxes it
/// with STRING_TAG. Not a screen-detection stub: this used to return the
/// numeric phone code (0.0) here, which both violated the string contract
/// and misreported a Mac as a phone.
#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    unsafe { js_string_from_bytes(b"mac".as_ptr(), 3) as i64 }
}

// --- TabBar stubs (not yet implemented for macOS) ---

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_create(_on_change: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_add_tab(_handle: i64, _label_ptr: i64, _content: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_set_selected(_handle: i64, _index: i64) {}

// --- ScrollView refresh control stubs (macOS has no native pull-to-refresh idiom) ---

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_refresh_control(_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_end_refreshing(_handle: i64) {}

// --- Issue #553: ScrollView + LazyVStack onScrollEnd, LazyVStack pull-to-refresh ---

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_refresh_control(handle: i64, callback: f64) {
    widgets::lazyvstack::set_refresh_control(handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_end_refreshing(handle: i64) {
    widgets::lazyvstack::end_refreshing(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_scroll_end_callback(
    handle: i64,
    callback: f64,
    threshold_items: i64,
) {
    widgets::lazyvstack::set_scroll_end_callback(handle, callback, threshold_items);
}

// --- Camera stubs (issue #191) ---
// Real implementations live in `perry-ui-ios` (AVCaptureSession) and
// `perry-ui-android` (Camera2). macOS has working AVFoundation but the
// preview-layer plumbing isn't wired through perry-ui-macos yet — these
// no-ops let cross-platform user code link cleanly today and can be
// replaced incrementally.

/// `showToast` compiles to the runtime's `perry_arkts_show_toast`, not to this.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_show_toast(_msg_ptr: i64) {}
