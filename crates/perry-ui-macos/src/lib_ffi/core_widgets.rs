use crate::ffi::js_string_from_bytes;
use crate::*;

/// Opt in to quitting when the final application window closes.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_quit_on_last_window_close(app_handle: i64, value: f64) {
    app::app_set_quit_on_last_window_close(app_handle, value);
}

/// Set the application dock icon from a file path.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(path_ptr: i64) {
    app::app_set_icon(path_ptr as *const u8);
}

/// Poll for pending file-open requests (from macOS Open With or argv).
/// Returns a StringHeader pointer (empty string if none pending).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_poll_open_file() -> i64 {
    let path = app::poll_open_file();
    if path.is_empty() {
        // Return empty string
        unsafe { js_string_from_bytes(std::ptr::null(), 0) as i64 }
    } else {
        unsafe { js_string_from_bytes(path.as_ptr(), path.len() as u32) as i64 }
    }
}

/// Register an external NSView (from a native library) as a Perry widget.
/// Returns widget handle usable with widgetAddChild, widgetSetWidth, etc.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_embed_nsview(nsview_ptr: i64) -> i64 {
    widgets::register_external_nsview(nsview_ptr)
}

/// A caption that also names `field` for a screen reader.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_label_create(text_ptr: i64, field: i64) -> i64 {
    perry_ui_widget_set_accessibility_label(field, text_ptr);
    perry_ui_text_create(text_ptr)
}

/// Set the name a screen reader announces.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_accessibility_label(handle: i64, text_ptr: i64) {
    widgets::set_accessibility_label(handle, text_ptr as *const u8);
}

/// Add a child as a floating overlay (not arranged in stack layout).
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_add_overlay(parent_handle: i64, child_handle: i64) {
    widgets::add_overlay(parent_handle, child_handle);
}

/// Set the frame (position + size) of an overlay child.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_overlay_frame(handle: i64, x: f64, y: f64, w: f64, h: f64) {
    widgets::set_overlay_frame(handle, x, y, w, h);
}

/// Create an AdBanner (#867). `unit_id_ptr` / `size_ptr` are string
/// headers (ad unit id + size key). On macOS this is a layout-only
/// placeholder — Google Mobile Ads ships no macOS SDK — sized to match
/// the real banner slot on iOS/Android. Returns widget handle.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_adbanner_create(unit_id_ptr: i64, size_ptr: i64) -> i64 {
    widgets::adbanner::create(unit_id_ptr as *const u8, size_ptr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_letter_spacing(handle: i64, points: f64) {
    widgets::text::set_letter_spacing(handle, points);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_line_height(handle: i64, multiple: f64) {
    widgets::text::set_line_height(handle, multiple);
}

/// Set a Button's font family, retaining its current point size and weight.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_button_set_font_family(handle: i64, family_ptr: i64) {
    widgets::button::set_font_family(handle, family_ptr as *const u8);
}

/// Fill the available width up to a cap, centering the widget within it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_max_width(handle: i64, max_width: f64) {
    widgets::set_max_width(handle, max_width);
}
