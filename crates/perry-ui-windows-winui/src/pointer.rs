//! Generic pointer callback dispatch for Fluent widgets.

pub fn set_on_mouse_down(handle: i64, callback: f64) {
    perry_ui_windows::pointer::set_on_mouse_down(handle, callback);
}

pub fn set_on_mouse_up(handle: i64, callback: f64) {
    perry_ui_windows::pointer::set_on_mouse_up(handle, callback);
}

pub fn set_on_mouse_move(handle: i64, callback: f64) {
    perry_ui_windows::pointer::set_on_mouse_move(handle, callback);
}
