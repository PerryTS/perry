use crate::ffi::js_string_from_bytes;
use crate::*;

/// Create a new window. Returns window handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::window_create(title_ptr as *const u8, width, height)
}

/// Set the root widget of a window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_set_body(window_handle: i64, widget_handle: i64) {
    app::window_set_body(window_handle, widget_handle);
}

/// Show a window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_show(window_handle: i64) {
    app::window_show(window_handle);
}

/// Close a window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_close(window_handle: i64) {
    app::window_close(window_handle);
}

/// Hide a window without destroying it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_hide(window_handle: i64) {
    app::window_hide(window_handle);
}

/// Set window size.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_set_size(window_handle: i64, width: f64, height: f64) {
    app::window_set_size(window_handle, width, height);
}

/// Register a callback for when the window loses focus.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_window_on_focus_lost(window_handle: i64, callback: f64) {
    app::window_on_focus_lost(window_handle, callback);
}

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

/// Create a Table with row_count rows, col_count columns, and a render closure.
/// row_count and col_count arrive as f64 (JS numbers) — cast to i64 internally.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_create(row_count: f64, col_count: f64, render: f64) -> i64 {
    widgets::table::create(row_count as i64, col_count as i64, render)
}

/// Set the header title of column col (0-based). title_ptr is a StringHeader pointer.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_header(handle: i64, col: i64, title_ptr: i64) {
    widgets::table::set_column_header(handle, col, title_ptr as *const u8)
}

/// Set the width of column col (0-based).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_width(handle: i64, col: i64, width: f64) {
    widgets::table::set_column_width(handle, col, width)
}

/// Update the total row count and reload the table view.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_update_row_count(handle: i64, count: i64) {
    widgets::table::update_row_count(handle, count)
}

/// Register a selection callback (row: number) => void.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_row_select(handle: i64, callback: f64) {
    widgets::table::set_on_row_select(handle, callback)
}

/// Return the index of the currently selected row, or -1 if none.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row(handle: i64) -> i64 {
    widgets::table::get_selected_row(handle)
}

// ---- Issue #473 — sort + filter + multi-select extensions ----

/// Register a `(colIndex, ascending) => void` callback that fires when
/// the user clicks a column header. Installing the callback also turns
/// on per-column sort indicators.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_sort_change(handle: i64, callback: f64) {
    widgets::table::set_on_sort_change(handle, callback)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_allows_multiple_selection(handle: i64, allow: i64) {
    widgets::table::set_allows_multiple_selection(handle, allow != 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_rows_count(handle: i64) -> i64 {
    widgets::table::get_selected_rows_count(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row_at(handle: i64, n: i64) -> i64 {
    widgets::table::get_selected_row_at(handle, n)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_filter_text(handle: i64, text_ptr: i64) {
    widgets::table::set_filter_text(handle, text_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_filter_text(handle: i64) -> i64 {
    widgets::table::get_filter_text(handle) as i64
}

// =============================================================================
// SplitView — NSSplitView with a draggable vertical divider.
// The dispatch table calls `SplitView()` with no arguments and
// `splitViewAddChild(parent, child)` with two, so `_left_width` / `_index`
// carry whatever is left in those registers and are ignored.
// =============================================================================

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_create(_left_width: f64) -> i64 {
    widgets::splitview::create()
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_splitview_add_child(parent: i64, child: i64, _index: i64) {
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
pub extern "C" fn perry_ui_tabbar_add_tab(_handle: i64, _label_ptr: i64) {}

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

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_create() -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_start(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_stop(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_freeze(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_unfreeze(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_sample_color(_x: f64, _y: f64) -> f64 {
    -1.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_set_on_tap(_handle: i64, _callback: f64) {}

/// `showToast` compiles to the runtime's `perry_arkts_show_toast`, not to this.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_show_toast(_msg_ptr: i64) {}
