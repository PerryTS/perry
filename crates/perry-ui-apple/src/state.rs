//! State bindings: `perry_ui::reactive` over the UIKit widgets.

use crate::uikit as widgets;
use perry_ui::reactive::{self, NativeOps, TextfieldSync};

static OPS: NativeOps = NativeOps {
    set_text: widgets::text::set_text_str,
    set_slider_value: widgets::slider::set_value,
    set_toggle: |h, on| widgets::toggle::set_state(h, on.into()),
    set_textfield_text: widgets::textfield::set_text_str,
    set_hidden: widgets::set_hidden,
    clear_children: widgets::clear_children,
    add_child: widgets::add_child,
    insert_child: widgets::insert_child,
    remove_child: widgets::remove_child,
    closure_ptr: reactive::nanboxed_closure_ptr,
    child_handle: reactive::nanboxed_child_handle,
    // Only the iOS pump replays the rebuilds it holds back while a modal is up.
    defer_foreach: if cfg!(target_os = "ios") {
        Some(widgets::window::system_modal_presented)
    } else {
        None
    },
    textfield: TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
};

/// Register this backend with `perry_ui::reactive`.
pub fn ready() {
    reactive::register_ops(&OPS);
}

pub fn state_create(initial: f64) -> i64 {
    ready();
    reactive::state_create(initial)
}

pub fn state_get(handle: i64) -> f64 {
    reactive::state_get(handle)
}

pub fn state_set(handle: i64, value: f64) {
    ready();
    reactive::state_set(handle, value);
}

pub fn bind_text_numeric(
    state_handle: i64,
    text_handle: i64,
    prefix_ptr: *const u8,
    suffix_ptr: *const u8,
) {
    unsafe { reactive::bind_text_numeric(state_handle, text_handle, prefix_ptr, suffix_ptr) };
}

pub fn bind_slider(state_handle: i64, slider_handle: i64) {
    reactive::bind_slider(state_handle, slider_handle);
}

pub fn bind_toggle(state_handle: i64, toggle_handle: i64) {
    reactive::bind_toggle(state_handle, toggle_handle);
}

pub fn bind_text_template(
    text_handle: i64,
    num_parts: i32,
    types_ptr: *const i32,
    values_ptr: *const i64,
) {
    unsafe { reactive::bind_text_template(text_handle, num_parts, types_ptr, values_ptr) };
}

pub fn bind_visibility(state_handle: i64, show_handle: i64, hide_handle: i64) {
    ready();
    reactive::bind_visibility(state_handle, show_handle, hide_handle);
}

pub fn for_each_init(container_handle: i64, state_handle: i64, render_closure: f64) {
    ready();
    reactive::for_each_init(container_handle, state_handle, render_closure);
}

pub fn for_each_keyed_init(
    container_handle: i64,
    state_handle: i64,
    key_closure: f64,
    render_closure: f64,
) {
    ready();
    reactive::for_each_keyed_init(container_handle, state_handle, key_closure, render_closure);
}

pub fn state_on_change(state_handle: i64, callback: f64) {
    reactive::state_on_change(state_handle, callback);
}

pub fn bind_textfield(state_handle: i64, textfield_handle: i64) {
    reactive::bind_textfield(state_handle, textfield_handle);
}

pub fn has_deferred_rebuilds() -> bool {
    reactive::has_deferred_rebuilds()
}

pub fn replay_deferred_rebuilds() {
    ready();
    reactive::replay_deferred_rebuilds();
}
