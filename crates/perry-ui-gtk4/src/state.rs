use gtk4::prelude::*;

use crate::widgets;
use perry_ui::reactive::{self, NativeOps, TextFieldBinding, TextfieldSync};
use std::rc::Rc;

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
                widgets::input::quietly(|| entry.set_text(text));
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
    observe_textfield: Some(write_back),
    textfield: TextfieldSync {
        suppress: true,
        after_callbacks: true,
    },
};

perry_ui::export_state_bindings!(OPS);

/// Write what the user types in the field into the state.
fn write_back(state_handle: i64, binding: Rc<TextFieldBinding>) {
    let Some(widget) = widgets::get_widget(binding.textfield_handle) else {
        return;
    };
    let Some(entry) = widget.downcast_ref::<gtk4::Entry>() else {
        return;
    };
    entry.connect_changed(move |entry| {
        if binding.suppress.get() {
            return;
        }
        let text = entry.text().to_string();
        let bytes = text.as_bytes();
        let str_ptr = unsafe { js_string_from_bytes(bytes.as_ptr(), bytes.len() as i64) };
        let nanboxed = unsafe { js_nanbox_string(str_ptr as i64) };
        binding.suppress.set(true);
        perry_ui_state_set(state_handle, nanboxed);
        binding.suppress.set(false);
    });
}
