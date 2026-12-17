use crate::widgets::{get_widget, host_view};
use objc2::rc::Retained;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_bloomview_create(width: f64, height: f64) -> i64 {
    host_view::create_bloom_view(width, height)
}

/// The `NSView` or `UIView`, for the engine to attach to. The widget keeps owning it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_bloomview_get_hwnd(handle: i64) -> i64 {
    get_widget(handle).map_or(0, |view| Retained::as_ptr(&view) as i64)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_adbanner_create(_unit_id_ptr: i64, size_ptr: i64) -> i64 {
    host_view::create_ad_banner(&unsafe { perry_ffi::copy_string_from_raw(size_ptr as *const u8) })
}
