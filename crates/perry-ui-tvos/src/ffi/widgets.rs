//! Widgets this system answers in its own way, most of them by doing nothing.

use crate::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(_w: f64, _h: f64, _cb: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_set_string(_h: i64, _t: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_get_string(_h: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_set_html(_h: i64, _html: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_get_html(_h: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_toggle_bold(_h: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_toggle_italic(_h: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_toggle_underline(_h: i64) {}

// Issue #516 — PdfView stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_create(_w: f64, _h: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_load_file(_h: i64, _p: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_page_count(_h: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_go_to_page(_h: i64, _i: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_get_current_page(_h: i64) -> i64 {
    -1
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_pdf_view_set_scale(_h: i64, _s: f64) {}

// Issue #474 — Chart widget stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_create(_kind: i64, _w: f64, _h: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_add_data_point(_h: i64, _l: i64, _v: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_clear_data(_h: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_set_title(_h: i64, _t: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_chart_reload(_h: i64) {}

// Issue #481 — Calendar widget stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_create(_year: i64, _month: i64, _on_change: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_set_date(_h: i64, _y: i64, _m: i64, _d: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_calendar_get_selected_date(_h: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

// Issue #4772 — DatePicker widget stubs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_create(_year: i64, _month: i64, _on_change: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_set_date(_h: i64, _y: i64, _m: i64, _d: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_date_picker_get_selected_date(_h: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

/// TreeView stubs (#480). tvOS — outline-style focus list is future.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_node_create(_id_ptr: i64, _label_ptr: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_node_add_child(_parent: i64, _child: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_create(_root: i64, _on_select: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_expand_all(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_collapse_all(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tree_view_get_selected_id(_handle: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

/// Combobox stub (#475). tvOS focus model + remote-driven picker UI
/// has no native filterable-dropdown; falls back to text field.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_create(initial_ptr: i64, on_change: f64) -> i64 {
    perry_ui_textfield_create(initial_ptr, on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_add_item(_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_set_value(_handle: i64, _value_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_combobox_get_value(_handle: i64) -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_create(on_change: f64) -> i64 {
    widgets::picker::create(std::ptr::null(), on_change, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_add_item(handle: i64, title_ptr: i64) {
    widgets::picker::add_item(handle, title_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_set_selected(handle: i64, index: i64) {
    widgets::picker::set_selected(handle, index);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_wheel_picker_get_selected(handle: i64) -> i64 {
    widgets::picker::get_selected(handle)
}

/// RadioGroup shares Picker's API; the radio buttons exist on the web target only, so
/// this backend shows a picker, which never calls `on_change`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_create(on_change: f64) -> i64 {
    perry_ui_picker_create(on_change)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_add_item(handle: i64, title_ptr: i64) {
    perry_ui_picker_add_item(handle, title_ptr);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_set_selected(handle: i64, index: i64) {
    perry_ui_picker_set_selected(handle, index);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_radio_group_get_selected(handle: i64) -> i64 {
    perry_ui_picker_get_selected(handle)
}

/// A Link is its text: the focus engine never reaches a label, so nothing can activate it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, _href_ptr: i64) -> i64 {
    perry_ui_text_create(text_ptr)
}

/// Rich tooltip stub (issue #479). tvOS has no hover/long-press
/// presentation primitives — focus model is different. Future
/// iteration could surface as a focused-state overlay.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    _handle: i64,
    _content_handle: i64,
    _hover_delay_ms: f64,
) {
}

// QR Code — not available on tvOS (no camera for scanning)
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_qrcode_create(_data_ptr: i64, _size: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_qrcode_set_data(_handle: i64, _data_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_refresh_control(_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_end_refreshing(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_gallery_create(_on_index_change: f64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_gallery_add_image(_handle: i64, _url_ptr: i64, _alt_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_gallery_set_index(_handle: i64, _index: i64) {}

// --- WebView (issue #658) — stub on this platform; link-stability shape
//     matching the macOS / iOS / visionOS surface. v1 returns a 0 handle
//     and the imperative ops are no-ops; user code that imports WebView
//     still compiles and runs but the widget is invisible. Real backend
//     deferred to a later phase per #658's roadmap.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_create(
    _url_ptr: i64,
    _width: f64,
    _height: f64,
    _ephemeral: f64,
) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_set_user_agent(_handle: i64, _ua_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_set_allowed_domains(_handle: i64, _arr_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_set_ephemeral(_handle: i64, _ephemeral: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_set_on_should_navigate(_handle: i64, _closure: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_set_on_loaded(_handle: i64, _closure: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_set_on_error(_handle: i64, _closure: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_load_url(_handle: i64, _url_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_reload(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_go_back(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_go_forward(_handle: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_can_go_back(_handle: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_evaluate_js(_handle: i64, _js_ptr: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_webview_clear_cookies(_handle: i64) {}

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
    0.0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_camera_set_on_tap(_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_show_toast(_msg_ptr: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_create_with_id(text_ptr: i64, _id_ptr: i64) -> i64 {
    perry_ui_text_create(text_ptr)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_set_text(_id_ptr: i64, _value_ptr: i64) {}
