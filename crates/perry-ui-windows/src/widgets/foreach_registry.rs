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

/// Cross-platform render-handler entry point. Registered with
/// `js_register_foreach_render_handler` at app startup.
pub extern "C" fn render_handler(container_handle: i64, render_closure: f64, count: f64) {
    crate::state::ready();
    perry_ui::reactive::foreach_render_handler(container_handle, render_closure, count);
}

/// Keyed counterpart of [`render_handler`]; registered with
/// `js_register_foreach_keyed_handler`.
pub extern "C" fn keyed_handler(
    container_handle: i64,
    key_closure: f64,
    render_closure: f64,
    items: f64,
) {
    crate::state::ready();
    perry_ui::reactive::foreach_keyed_handler(container_handle, key_closure, render_closure, items);
}
