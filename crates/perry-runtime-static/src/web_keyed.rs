//! Keyed `ForEach` on the web: the reconcile is perry-ui's, driven by the
//! runtime's keyed registry. This file supplies the DOM operations it moves
//! rows with and the web state registry its row states live in.
use perry_runtime::ui_text_registry::{
    js_foreach_keyed_register, js_register_foreach_keyed_handler,
};
use perry_runtime::web_dom::{insert_child, owners, remove_child};
use perry_runtime::web_state;
use perry_ui::reactive::{
    foreach_keyed_handler, forget_host, has_host, nanboxed_child_handle, nanboxed_closure_ptr,
    register_ops, register_state_ops, NativeOps, StateOps, TextfieldSync,
};
use std::sync::atomic::{AtomicBool, Ordering};

fn create_state(initial: f64) -> i64 {
    web_state::perry_ui_state_create(initial)
}

fn get_state(handle: i64) -> f64 {
    web_state::perry_ui_state_get(handle)
}

fn set_state(handle: i64, value: f64) {
    web_state::perry_ui_state_set(handle, value);
}

fn release_state(handle: i64) {
    web_state::perry_web_state_release(handle);
}

// The keyed core drives only the host's children and its rows' states.
static OPS: NativeOps = NativeOps {
    set_text: |_, _| {},
    set_slider_value: |_, _| {},
    set_toggle: |_, _| {},
    set_textfield_text: |_, _| {},
    set_hidden: |_, _| {},
    clear_children: |_| {},
    add_child: |_, _| {},
    insert_child,
    remove_child,
    closure_ptr: nanboxed_closure_ptr,
    child_handle: nanboxed_child_handle,
    defer_foreach: None,
    observe_textfield: None,
    textfield: TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
};

static STATES: StateOps = StateOps {
    create: create_state,
    get: get_state,
    set: set_state,
    release: release_state,
    dispose: owners::dispose,
};

/// A host first painted inside a count-form row ends with that row; perry-ui's own owners
/// cover one painted inside a keyed row.
extern "C" fn handler(container: i64, key: f64, render: f64, items: f64) {
    if !has_host(container) {
        owners::on_cleanup(Box::new(move || forget_host(container)));
    }
    foreach_keyed_handler(container, key, render, items);
}

static INSTALLED: AtomicBool = AtomicBool::new(false);

/// `js_foreach_keyed_register` for the web: installs the keyed core on first
/// use, so a program without a keyed `ForEach` links none of it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_foreach_keyed_register(
    synth_id: f64,
    container: i64,
    key: f64,
    render: f64,
) {
    if !INSTALLED.swap(true, Ordering::Relaxed) {
        register_ops(&OPS);
        register_state_ops(&STATES);
        perry_ui::ensure_gc_scanner_registered();
        js_register_foreach_keyed_handler(handler);
    }
    js_foreach_keyed_register(synth_id, container, key, render);
}
