//! The tab bar, layout sizes, text areas and QR codes.

use crate::widgets;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_create(on_select: f64) -> i64 {
    widgets::tabbar::create(on_select)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_add_tab(tabbar_handle: i64, label_ptr: i64, content: i64) {
    widgets::tabbar::add_tab(tabbar_handle, label_ptr as *const u8, content);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_tabbar_set_selected(tabbar_handle: i64, index: i64) {
    widgets::tabbar::set_selected(tabbar_handle, index);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_set_refresh_control(scroll_handle: i64, callback: f64) {
    widgets::scrollview::set_refresh_control(scroll_handle, callback);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_scrollview_end_refreshing(scroll_handle: i64) {
    widgets::scrollview::end_refreshing(scroll_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_icon(_path_ptr: i64) {}
