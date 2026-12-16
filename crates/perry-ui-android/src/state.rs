use crate::widgets;
use perry_ui::reactive::{self, NativeOps, TextfieldSync};

static OPS: NativeOps = NativeOps {
    set_text: widgets::text::set_text_str,
    set_slider_value: widgets::slider::set_value,
    set_toggle: |h, on| widgets::toggle::set_state(h, on.into()),
    set_textfield_text: widgets::textfield::set_string_str,
    set_hidden: widgets::set_hidden,
    clear_children: widgets::clear_children,
    add_child: widgets::add_child,
    insert_child: |h, c, i| {
        widgets::remove_child(h, c);
        widgets::add_child_at(h, c, i as i64);
    },
    remove_child: widgets::remove_child,
    closure_ptr: reactive::nanboxed_closure_ptr,
    child_handle: reactive::nanboxed_child_handle,
    defer_foreach: None,
    observe_textfield: None,
    textfield: TextfieldSync {
        suppress: false,
        after_callbacks: true,
    },
};

perry_ui::export_state_bindings!(OPS);
