//! FFI exports: core widgets, reactive bindings, text mutation, scrollview, styling, focus/scroll, context menu, tray
//!
//! Extracted from `lib.rs` for file-size hygiene. No behavior changes.

use crate::*;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_create(title_ptr: i64, width: f64, height: f64) -> i64 {
    app::app_create(title_ptr as *const u8, width, height)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_body(app_handle: i64, root_handle: i64) {
    app::app_set_body(app_handle, root_handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_run(app_handle: i64) {
    app::app_run(app_handle);
}

/// A Link is its text; a click opens its URL.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_link_create(text_ptr: i64, href_ptr: i64) -> i64 {
    let href = unsafe { perry_ffi::copy_string_from_raw(href_ptr as *const u8) };
    let handle = perry_ui_text_create(text_ptr);
    let open = perry_ui::link::open_link_callback(href, perry_system_open_url);
    widgets::set_on_click(handle, open);
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_add_keyboard_shortcut(key_ptr: i64, modifiers: f64, callback: f64) {
    app::add_keyboard_shortcut(key_ptr as *const u8, modifiers, callback);
}

// Continuous keyboard events (issue #1864) — real iOS impl via UIPress/UIKey.
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_down(handle: i64, cb: f64) {
    crate::keyboard::set_on_key_down(handle, cb);
    crate::keyboard::make_first_responder();
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_up(handle: i64, cb: f64) {
    crate::keyboard::set_on_key_up(handle, cb);
    crate::keyboard::make_first_responder();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_down(cb: f64) {
    crate::keyboard::set_on_key_down(0, cb);
    crate::keyboard::make_first_responder();
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_up(cb: f64) {
    crate::keyboard::set_on_key_up(0, cb);
    crate::keyboard::make_first_responder();
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_focus_widget(handle: i64) {
    crate::keyboard::focus_widget(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_blur_widget(handle: i64) {
    crate::keyboard::blur_widget(handle);
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_is_key_down(code: f64) -> i32 {
    let raw = code as i32;
    if !(0..=u16::MAX as i32).contains(&raw) {
        return 0;
    }
    if crate::keyboard::is_key_down(raw as u16) {
        1
    } else {
        0
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_current_modifiers() -> i32 {
    crate::keyboard::current_modifiers() as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_min_size(app_handle: i64, w: f64, h: f64) {
    app::set_min_size(app_handle, w, h);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_max_size(app_handle: i64, w: f64, h: f64) {
    app::set_max_size(app_handle, w, h);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_textfield_set_next_key_view(_handle: i64, _next_handle: i64) {
    // iOS handles tab navigation automatically
}
