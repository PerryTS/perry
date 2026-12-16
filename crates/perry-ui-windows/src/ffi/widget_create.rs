//! Widget constructors.

use crate::{app, widgets};

/// Create a Text label.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_create(text_ptr: i64) -> i64 {
    widgets::text::create(text_ptr as *const u8)
}

/// No accessible name is set on Windows, so a Label is only its text.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, _field: i64) -> i64 {
    perry_ui_text_create(text_ptr)
}

/// No-op: a window's name needs UI Automation, which this backend does not use.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(_handle: i64, _text_ptr: i64) {}

/// Create an AdBanner placeholder (#867). `unit_id_ptr` / `size_ptr` are
/// string pointers per the `AdBanner(unitId, size)` dispatch row. This
/// symbol was previously absent from the Windows staticlib, so any TS
/// program using AdBanner failed at link time.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_adbanner_create(unit_id_ptr: i64, size_ptr: i64) -> i64 {
    widgets::ad_banner::create(unit_id_ptr as *const u8, size_ptr as *const u8)
}

/// Create a Button.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_create(label_ptr: i64, on_press: f64) -> i64 {
    widgets::button::create(label_ptr as *const u8, on_press)
}

/// A Link is its text; a click opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    let href = unsafe { perry_ffi::copy_string_from_raw(href_ptr as *const u8) };
    let handle = perry_ui_text_create(text_ptr);
    let open = perry_ui::link::open_link_callback(href, super::system::perry_system_open_url);
    crate::pointer::set_on_click(handle, open);
    handle
}
/// Create a VStack container (spacing DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create(spacing: f64) -> i64 {
    widgets::vstack::create(spacing * app::get_dpi_scale())
}

/// Create an HStack container (spacing DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create(spacing: f64) -> i64 {
    widgets::hstack::create(spacing * app::get_dpi_scale())
}

/// Create a BloomView render-surface host (issue #2395). Returns a widget
/// handle; pair with `perry_ui_bloomview_get_hwnd` to embed an external GPU
/// renderer (the Bloom engine) into the reserved child window.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_bloomview_create(width: f64, height: f64) -> i64 {
    widgets::bloomview::create(width, height)
}

/// Return the raw HWND value for a BloomView handle (as an integer), so user
/// TypeScript can hand it to the Bloom package's `attachToHwnd`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_bloomview_get_hwnd(handle: i64) -> i64 {
    widgets::bloomview::get_hwnd_value(handle)
}

/// Create a Form container.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_form_create() -> i64 {
    widgets::form::create()
}

/// Create a LazyVStack.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_create(count: f64, render_closure: f64) -> i64 {
    widgets::lazyvstack::create(count, render_closure)
}

/// Update a LazyVStack with a new item count.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_update(handle: i64, count: i64) {
    widgets::lazyvstack::update(handle, count);
}

/// Advisory on Windows — eager-render path doesn't consult row_height yet.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_lazyvstack_set_row_height(_handle: i64, _height: f64) {}

// Table (stub — not yet implemented on Windows)
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_create(row_count: f64, col_count: f64, render: f64) -> i64 {
    widgets::table::create(row_count, col_count, render)
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_header(handle: i64, col: i64, title_ptr: i64) {
    widgets::table::set_column_header(handle, col, title_ptr as *const u8);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_column_width(handle: i64, col: i64, width: f64) {
    widgets::table::set_column_width(handle, col, width);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_update_row_count(handle: i64, count: i64) {
    widgets::table::update_row_count(handle, count);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_set_on_row_select(handle: i64, callback: f64) {
    widgets::table::set_on_row_select(handle, callback);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_table_get_selected_row(handle: i64) -> i64 {
    widgets::table::get_selected_row(handle)
}

/// Create a VStack with custom insets (DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_vstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    let s = app::get_dpi_scale();
    widgets::vstack::create_with_insets(spacing * s, top * s, left * s, bottom * s, right * s)
}

/// Create an HStack with custom insets (DPI-scaled).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_hstack_create_with_insets(
    spacing: f64,
    top: f64,
    left: f64,
    bottom: f64,
    right: f64,
) -> i64 {
    let s = app::get_dpi_scale();
    widgets::hstack::create_with_insets(spacing * s, top * s, left * s, bottom * s, right * s)
}

// The macOS-only accessibility properties (role, value, hint, hidden, identifier,
// announcements) link as no-ops here so a program using them still builds.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_role(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_value(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hint(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_hidden(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_identifier(_handle: i64, _arg: i64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_accessibility_announce(_text: i64) {}
