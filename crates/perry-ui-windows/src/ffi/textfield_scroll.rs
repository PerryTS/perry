// FFI: TextField + ScrollView property setters.
use crate::widgets;

// The input type selects a browser keyboard (web only); a native field keeps its own.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_input_type(_handle: i64, _input_type: i64) {}

// Selection control is currently macOS-specific; retain the shared UI ABI.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_selection_range(_handle: i64, _start: f64, _end: f64) {}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_start(_handle: i64) -> f64 {
    0.0
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_selection_end(_handle: i64) -> f64 {
    0.0
}

/// Scroll to a content offset. Windows ScrollView is vertical-only.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

/// Set scroll offset.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_text_set_wraps(_handle: i64, _max_width: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_get_string(handle: i64) -> i64 {
    widgets::textfield::get_string(handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_submit(_handle: i64, _callback: f64) {
    #[cfg(feature = "geisterhand")]
    {
        unsafe extern "C" {
            fn perry_geisterhand_register(h: i64, wt: u8, ck: u8, cb: f64, lbl: *const u8);
        }
        unsafe {
            perry_geisterhand_register(_handle, 1, 2, _callback, std::ptr::null());
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // Win32 handles tab navigation via WS_TABSTOP style (set by default)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_on_focus(_handle: i64, _callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_blur_all() {}
