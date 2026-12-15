//! Reactive state for watchOS: the shared core writing into `NodeData`.

use std::ffi::CString;

use crate::tree;
use perry_ui::reactive::{self, NativeOps, TextfieldSync};

fn set_node_text(handle: i64, text: &str) {
    if let Ok(cstr) = CString::new(text) {
        tree::with_node_mut(handle, |node| {
            node.text = Some(cstr);
        });
    }
}

static OPS: NativeOps = NativeOps {
    set_text: set_node_text,
    set_slider_value: |h, value| {
        tree::with_node_mut(h, |node| node.slider_value = value);
    },
    set_toggle: |h, on| {
        tree::with_node_mut(h, |node| node.toggle_on = on);
    },
    set_textfield_text: |_, _| {},
    set_hidden: tree::set_hidden,
    clear_children: tree::clear_children,
    add_child: tree::add_child,
    insert_child: tree::insert_child,
    remove_child: tree::remove_child,
    closure_ptr: reactive::nanboxed_closure_ptr,
    child_handle: reactive::nanboxed_child_handle,
    defer_foreach: None,
    textfield: TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
};

pub(crate) fn ready() {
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
