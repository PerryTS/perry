//! Clicks, hover and pointer events.

use gtk4::prelude::*;
use gtk4::{EventControllerMotion, GestureClick};
use perry_ui::callback::Callback;

use crate::widgets::get_widget;

unsafe extern "C" {
    fn js_pointer_event_new(x: f64, y: f64, button: u32, pointer_type: u32) -> f64;
}

const MOUSE: u32 = 0;

fn boolean(value: bool) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_bool(value).bits())
}

/// The buttons of the web count from 0, and the one that goes back is their fourth.
fn web_button(gdk_button: u32) -> u32 {
    match gdk_button {
        8 => 3,
        9 => 4,
        other => other.saturating_sub(1),
    }
}

/// `callback` gets `true` when the pointer enters and `false` when it leaves.
pub fn set_on_hover(handle: i64, callback: f64) {
    let Some(widget) = get_widget(handle) else {
        return;
    };
    let entered = Callback::new(callback);
    let left = entered.clone();
    let motion = EventControllerMotion::new();
    motion.connect_enter(move |_, _, _| entered.call(|| boolean(true)));
    motion.connect_leave(move |_| left.call(|| boolean(false)));
    widget.add_controller(motion);
}

pub fn set_on_click(handle: i64, callback: f64) {
    on_presses(handle, 1, callback);
}

pub fn set_on_double_click(handle: i64, callback: f64) {
    on_presses(handle, 2, callback);
}

fn on_presses(handle: i64, presses: i32, callback: f64) {
    let Some(widget) = get_widget(handle) else {
        return;
    };
    let callback = Callback::new(callback);
    let gesture = GestureClick::new();
    gesture.set_button(1);
    gesture.connect_pressed(move |_, count, _, _| {
        if count == presses {
            callback.run();
        }
    });
    widget.add_controller(gesture);
}

/// A gesture for every button.
fn any_button() -> GestureClick {
    let gesture = GestureClick::new();
    gesture.set_button(0);
    gesture
}

fn call_at(callback: &Callback, gesture: &GestureClick, x: f64, y: f64) {
    let button = web_button(gesture.current_button());
    callback.call(|| unsafe { js_pointer_event_new(x, y, button, MOUSE) });
}

pub fn set_on_mouse_down(handle: i64, callback: f64) {
    if let Some(widget) = get_widget(handle) {
        let callback = Callback::new(callback);
        let gesture = any_button();
        gesture.connect_pressed(move |gesture, _, x, y| call_at(&callback, gesture, x, y));
        widget.add_controller(gesture);
    }
}

pub fn set_on_mouse_up(handle: i64, callback: f64) {
    if let Some(widget) = get_widget(handle) {
        let callback = Callback::new(callback);
        let gesture = any_button();
        gesture.connect_released(move |gesture, _, x, y| call_at(&callback, gesture, x, y));
        widget.add_controller(gesture);
    }
}

/// The event says button 0, as a `mousemove` of the web does.
pub fn set_on_mouse_move(handle: i64, callback: f64) {
    if let Some(widget) = get_widget(handle) {
        let callback = Callback::new(callback);
        let motion = EventControllerMotion::new();
        motion.connect_motion(move |_, x, y| {
            callback.call(|| unsafe { js_pointer_event_new(x, y, 0, MOUSE) });
        });
        widget.add_controller(motion);
    }
}
