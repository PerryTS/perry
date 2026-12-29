//! Generic pointer callback dispatch for Fluent widgets.

// Wheel, pointer lock, pointer deltas and resize are not wired on Windows: these only keep the
// callback or give false, without an HWND, so both backends use them.
pub use perry_ui_windows::pointer::{
    lock_pointer, set_on_pointer_delta, set_on_resize, set_on_wheel, unlock_pointer,
};

pub fn set_on_mouse_down(handle: i64, callback: f64) {
    perry_ui_windows::pointer::set_on_mouse_down(handle, callback);
}

pub fn set_on_mouse_up(handle: i64, callback: f64) {
    perry_ui_windows::pointer::set_on_mouse_up(handle, callback);
}

pub fn set_on_mouse_move(handle: i64, callback: f64) {
    perry_ui_windows::pointer::set_on_mouse_move(handle, callback);
}
