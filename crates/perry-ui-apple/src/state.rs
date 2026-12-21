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
    observe_textfield: None,
    textfield: TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
};

perry_ui::export_state_bindings!(OPS);
