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
    observe_textfield: None,
    textfield: TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
};

perry_ui::export_state_bindings!(OPS);
