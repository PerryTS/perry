//! Windows render handler for `ForEach(state<number>, render)` re-rendering.
//!
//! Mirrors `crates/perry-ui-macos/src/widgets/foreach_registry.rs` —
//! cross-platform contract documented there. Issue #610 / Layer 2 of
//! the state-binding pipeline (#535).
//!
//! 1. The `state_desugar` HIR pass rewrites
//!    `ForEach(stateBinding, render)` into an IIFE that creates a host
//!    VStack and calls `__foreach_register("synth_id", host_handle,
//!    render_closure)`.
//! 2. The runtime FFI `js_foreach_register` records the binding in
//!    `FOREACH_REGISTRY` (`perry-runtime/src/ui_text_registry.rs`) and
//!    invokes our `render_handler` with the current state value to paint
//!    the initial children.
//! 3. When user code calls `state.set(n)` later, the runtime's
//!    `js_state_set` walks `FOREACH_REGISTRY` for the synth_id and fires
//!    `render_handler(host, render_closure, n)` for each binding.
//!
//! `render_handler` clears the host's existing children, then calls
//! `render_closure(i)` for each `i in [0..count)` and adds each returned
//! widget. The closure invocation goes through `js_closure_call1` and
//! returns a NaN-boxed widget handle; we extract the integer handle via
//! `js_nanbox_get_pointer` and call `widgets::add_child`.

unsafe extern "C" {
    fn js_closure_call1(closure: *const u8, this: perry_ffi::JsThis, arg: f64) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
}

/// Cross-platform render-handler entry point. Registered with
/// `js_register_foreach_render_handler` at app startup.
pub extern "C" fn render_handler(container_handle: i64, render_closure: f64, count: f64) {
    let n = if count.is_nan() || count <= 0.0 {
        0i64
    } else {
        count as i64
    };

    super::clear_children(container_handle);

    let closure_ptr = unsafe { js_nanbox_get_pointer(render_closure) } as *const u8;
    if closure_ptr.is_null() {
        return;
    }
    for i in 0..n {
        let child_f64 =
            unsafe { js_closure_call1(closure_ptr, perry_ffi::JsThis::UNDEFINED, i as f64) };
        let child_handle = unsafe { js_nanbox_get_pointer(child_f64) };
        if child_handle != 0 {
            super::add_child(container_handle, child_handle);
        }
    }
}
