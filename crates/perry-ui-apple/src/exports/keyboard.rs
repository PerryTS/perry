//! Hardware keyboards. visionOS has no hook for them.

use crate::input::keyboard;

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_down(handle: i64, cb: f64) {
    keyboard::set_on_key_down(handle, cb);
    keyboard::make_first_responder();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_widget_set_on_key_up(handle: i64, cb: f64) {
    keyboard::set_on_key_up(handle, cb);
    keyboard::make_first_responder();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_down(cb: f64) {
    keyboard::set_on_key_down(0, cb);
    keyboard::make_first_responder();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_app_set_on_key_up(cb: f64) {
    keyboard::set_on_key_up(0, cb);
    keyboard::make_first_responder();
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_focus_widget(handle: i64) {
    keyboard::focus_widget(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_blur_widget(handle: i64) {
    keyboard::blur_widget(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_is_key_down(code: f64) -> i32 {
    let raw = code as i32;
    if !(0..=u16::MAX as i32).contains(&raw) {
        return 0;
    }
    if keyboard::is_key_down(raw as u16) {
        1
    } else {
        0
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_ui_current_modifiers() -> i32 {
    keyboard::current_modifiers() as i32
}
