use crate::*;

/// Create an Image whose bytes are fetched from a URL (or `data:` URI)
/// asynchronously and applied on the main thread (#635). `alt`, when
/// non-empty, becomes the view's accessibility label.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_image_create_url(url_ptr: i64, alt_ptr: i64) -> i64 {
    widgets::image::create_url(url_ptr as *const u8, alt_ptr as *const u8)
}

/// Create a QR code image view. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_qrcode_create(data_ptr: i64, size: f64) -> i64 {
    widgets::qrcode::create(data_ptr as *const u8, size)
}

/// Update QR code content.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_qrcode_set_data(handle: i64, data_ptr: i64) {
    widgets::qrcode::set_data(handle, data_ptr as *const u8);
}

// AppKit has no persistent wheel control; NSPopUpButton supplies a native,
// scrollable menu for long lists while retaining the WheelPicker API.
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

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_rich_text_create(width: f64, height: f64, on_change: f64) -> i64 {
    widgets::rich_text::create(width, height, on_change)
}

// ---- Command palette (issue #477) ----

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_register(
    id_ptr: i64,
    label_ptr: i64,
    subtitle_ptr: i64,
    on_run: f64,
) {
    widgets::command_palette::register(
        id_ptr as *const u8,
        label_ptr as *const u8,
        subtitle_ptr as *const u8,
        on_run,
    );
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_unregister(id_ptr: i64) {
    widgets::command_palette::unregister(id_ptr as *const u8);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_clear() {
    widgets::command_palette::clear();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_show() {
    widgets::command_palette::show();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_command_palette_hide() {
    widgets::command_palette::hide();
}

/// Create a Form container. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_form_create() -> i64 {
    widgets::form::form_create()
}

/// Set the enabled state of a widget. enabled: 0=disabled, 1=enabled.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_enabled(handle: i64, enabled: i64) {
    widgets::set_enabled(handle, enabled != 0);
}

/// Set a rich tooltip on a widget. The tooltip body is `content_handle`
/// (any pre-built widget tree) and is presented in a borderless NSPanel
/// after `hover_delay_ms` of mouse hover. See issue #479.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_rich_tooltip(
    handle: i64,
    content_handle: i64,
    hover_delay_ms: f64,
) {
    let delay = if hover_delay_ms.is_nan() || hover_delay_ms < 0.0 {
        500
    } else {
        hover_delay_ms as u32
    };
    widgets::rich_tooltip::set_rich_tooltip(handle, content_handle, delay);
}

/// Set a tooltip on a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_tooltip(handle: i64, text_ptr: i64) {
    use perry_ffi::copy_string_from_raw as str_from_header;
    widgets::set_tooltip(handle, &unsafe { str_from_header(text_ptr as *const u8) });
}

/// Set the control size of a widget. 0=regular, 1=small, 2=mini, 3=large.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_control_size(handle: i64, size: i64) {
    widgets::set_control_size(handle, size);
}

/// Set an on-hover callback for a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_hover(handle: i64, callback: f64) {
    widgets::set_on_hover(handle, callback);
}

/// Set a double-click/tap handler for a widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_double_click(handle: i64, callback: f64) {
    widgets::set_on_double_click(handle, callback);
}

/// Set a single-click handler for any widget.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_click(handle: i64, callback: f64) {
    widgets::set_on_click(handle, callback);
}

/// Set an onMouseDown handler. Callback receives a `PointerEvent`
/// `{ x, y, button, pointerType }`. Issue #1868.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_down(handle: i64, callback: f64) {
    crate::pointer::set_on_mouse_down(handle, callback);
}

/// Set an onMouseUp handler. See `perry_ui_widget_set_on_mouse_down`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_up(handle: i64, callback: f64) {
    crate::pointer::set_on_mouse_up(handle, callback);
}

/// Set an onMouseMove handler. Fires while the pointer is over the
/// widget (with or without a button pressed). See
/// `perry_ui_widget_set_on_mouse_down`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_mouse_move(handle: i64, callback: f64) {
    crate::pointer::set_on_mouse_move(handle, callback);
}

/// Animate the opacity of a widget. `duration_secs` is in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_animate_opacity(handle: i64, target: f64, duration_secs: f64) {
    widgets::animate_opacity(handle, target, duration_secs);
}

/// Animate the position of a widget by delta. `duration_secs` is in seconds.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_animate_position(
    handle: i64,
    dx: f64,
    dy: f64,
    duration_secs: f64,
) {
    widgets::animate_position(handle, dx, dy, duration_secs);
}
