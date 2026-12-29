//! Text styling, insets and scrolling.

use crate::widgets;

unsafe extern "C" {
    fn __android_log_print(prio: i32, tag: *const u8, fmt: *const u8, ...) -> i32;
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_create() -> i64 {
    unsafe {
        __android_log_print(
            3,
            c"PerryJNI".as_ptr().cast(),
            c"perry_ui_scrollview_create: called".as_ptr().cast(),
        );
    }
    let h = widgets::scrollview::create();
    unsafe {
        __android_log_print(
            3,
            c"PerryJNI".as_ptr().cast(),
            c"perry_ui_scrollview_create: returned handle=%lld"
                .as_ptr()
                .cast(),
            h,
        );
    }
    h
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_child(scroll_handle: i64, child_handle: i64) {
    widgets::scrollview::set_child(scroll_handle, child_handle);
}

/// System Back handler (`onBackPressed`); see `crate::back`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_back(callback: f64) {
    crate::back::set_on_back(callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(_path: i64) -> i64 {
    0
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_scroll_to(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_get_offset(scroll_handle: i64) -> f64 {
    widgets::scrollview::get_offset(scroll_handle)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_offset(scroll_handle: i64, _x: f64, y: f64) {
    widgets::scrollview::set_offset(scroll_handle, y);
}
