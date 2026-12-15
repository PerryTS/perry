use gtk4::prelude::*;

use crate::widgets;
use perry_ui::reactive::{self, NativeOps, TextfieldSync};

unsafe extern "C" {
    fn js_string_from_bytes(ptr: *const u8, len: i64) -> *const u8;
    fn js_nanbox_string(ptr: i64) -> f64;
}

static OPS: NativeOps = NativeOps {
    set_text: widgets::text::set_text_str,
    set_slider_value: widgets::slider::set_value,
    set_toggle: |h, on| widgets::toggle::set_state(h, on.into()),
    set_textfield_text: |h, text| {
        if let Some(widget) = widgets::get_widget(h) {
            if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
                entry.set_text(text);
            }
        }
    },
    set_hidden: widgets::set_hidden,
    clear_children: widgets::clear_children,
    add_child: widgets::add_child,
    insert_child: |h, c, i| widgets::add_child_at(h, c, i as i64),
    remove_child: widgets::remove_child,
    closure_ptr: reactive::nanboxed_closure_ptr,
    child_handle: reactive::nanboxed_child_handle,
    defer_foreach: None,
    textfield: TextfieldSync {
        suppress: true,
        after_callbacks: true,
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

pub fn on_change(state_handle: i64, callback: f64) {
    reactive::state_on_change(state_handle, callback);
}

pub fn bind_textfield(state_handle: i64, textfield_handle: i64) {
    ready();
    let binding = reactive::bind_textfield(state_handle, textfield_handle);
    if let Some(widget) = widgets::get_widget(textfield_handle) {
        if let Some(entry) = widget.downcast_ref::<gtk4::Entry>() {
            entry.connect_changed(move |entry| {
                if binding.suppress.get() {
                    return;
                }
                let text = entry.text().to_string();
                let bytes = text.as_bytes();
                let str_ptr = unsafe { js_string_from_bytes(bytes.as_ptr(), bytes.len() as i64) };
                let nanboxed = unsafe { js_nanbox_string(str_ptr as i64) };
                binding.suppress.set(true);
                state_set(state_handle, nanboxed);
                binding.suppress.set(false);
            });
        }
    }
    reactive::seed_textfield(state_handle, textfield_handle);
}
