//! The reactive state core shared by every native backend.
//!
//! Backends register one [`NativeOps`] table; state cells, binding stores,
//! `forEach` rendering, `onChange` and the GC root scan live here. Everything
//! runs on the UI thread. No `RefCell` borrow is held across a native op or a
//! user closure call: each step snapshots what it needs, releases the borrow,
//! then calls out, so a callee that re-enters state code cannot panic.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::binding::label_text;
use perry_ffi::copy_string_from_raw as str_from_header;

mod update;
pub use update::{
    for_each_init, foreach_render_handler, has_deferred_rebuilds, replay_deferred_rebuilds,
    state_set,
};

#[cfg(test)]
mod tests;

/// How a backend writes into its native widgets.
pub struct NativeOps {
    pub set_text: fn(i64, &str),
    pub set_slider_value: fn(i64, f64),
    pub set_toggle: fn(i64, bool),
    pub set_textfield_text: fn(i64, &str),
    pub set_hidden: fn(i64, bool),
    pub clear_children: fn(i64),
    pub add_child: fn(i64, i64),
    /// Closure pointer behind a `forEach` render closure value.
    pub closure_ptr: fn(f64) -> *const u8,
    /// Widget handle behind the value a render closure returned.
    pub child_handle: fn(f64) -> i64,
    /// Returns true while `forEach` rebuilds must wait (iOS system modal).
    pub defer_foreach: Option<fn() -> bool>,
    pub textfield: TextfieldSync,
}

/// How `state_set` writes bound textfields.
#[derive(Clone, Copy)]
pub struct TextfieldSync {
    /// Skip and set the binding's `suppress` flag around each write (#1198).
    pub suppress: bool,
    /// Write textfields after the `onChange` callbacks, not before visibility.
    pub after_callbacks: bool,
}

/// `closure_ptr` for backends whose render closures are NaN-boxed pointers.
pub fn nanboxed_closure_ptr(closure: f64) -> *const u8 {
    unsafe { update::js_nanbox_get_pointer(closure) as *const u8 }
}

/// `child_handle` for backends whose render closures return NaN-boxed handles.
pub fn nanboxed_child_handle(value: f64) -> i64 {
    unsafe { update::js_nanbox_get_pointer(value) }
}

/// A textfield bound to a state cell.
pub struct TextFieldBinding {
    pub textfield_handle: i64,
    /// True while `state_set` is writing this textfield, or while the
    /// textfield's own change observer runs user code that may call
    /// `state.set`. The state-to-textfield write is skipped then, so the
    /// cursor and selection do not reset on every keystroke (#1198).
    pub suppress: Cell<bool>,
}

/// A part of a multi-state text template.
pub enum TextPart {
    Literal(String),
    StateRef(i64),
}

struct TextBinding {
    text_handle: i64,
    prefix: String,
    suffix: String,
}

struct MultiTextBinding {
    text_handle: i64,
    parts: Vec<TextPart>,
}

struct VisibilityBinding {
    show_handle: i64,
    /// 0 = no widget to hide.
    hide_handle: i64,
}

struct ForEachBinding {
    container_handle: i64,
    render_closure: f64,
}

/// A `forEach` rebuild postponed by `NativeOps::defer_foreach`, coalesced per
/// container so repeated triggers replay once with the freshest state.
struct DeferredRebuild {
    container_handle: i64,
    render_closure: f64,
    state_handle: i64,
}

#[derive(Default)]
struct Core {
    states: Vec<f64>,
    text: HashMap<i64, Vec<TextBinding>>,
    slider: HashMap<i64, Vec<i64>>,
    toggle: HashMap<i64, Vec<i64>>,
    textfield: HashMap<i64, Vec<Rc<TextFieldBinding>>>,
    textfield_by_handle: HashMap<i64, Rc<TextFieldBinding>>,
    multi_text: Vec<MultiTextBinding>,
    multi_text_index: HashMap<i64, Vec<usize>>,
    visibility: HashMap<i64, Vec<VisibilityBinding>>,
    for_each: HashMap<i64, Vec<ForEachBinding>>,
    on_change: HashMap<i64, Vec<f64>>,
    deferred: Vec<DeferredRebuild>,
}

thread_local! {
    static CORE: RefCell<Core> = RefCell::new(Core::default());
    static OPS: Cell<Option<&'static NativeOps>> = const { Cell::new(None) };
}

/// Install the calling thread's native ops. Idempotent; backends call it from
/// every entry point so no startup ordering is assumed.
pub fn register_ops(ops: &'static NativeOps) {
    OPS.with(|o| o.set(Some(ops)));
}

fn ops() -> &'static NativeOps {
    OPS.with(Cell::get)
        .expect("perry-ui reactive core used before register_ops")
}

fn with_core<R>(f: impl FnOnce(&mut Core) -> R) -> R {
    CORE.with(|c| f(&mut c.borrow_mut()))
}

const UNDEFINED_BITS: u64 = 0x7FFC_0000_0000_0001;

/// Rewrites the GC-managed slots the core retains: state values, `forEach`
/// render closures, deferred rebuilds and `onChange` callbacks.
pub fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    with_core(|core| {
        for value in &mut core.states {
            visitor.visit_nanbox_f64_slot(value);
        }
        for binding in core.for_each.values_mut().flatten() {
            visitor.visit_nanbox_f64_slot(&mut binding.render_closure);
        }
        for callback in core.on_change.values_mut().flatten() {
            visitor.visit_nanbox_f64_slot(callback);
        }
        for rebuild in &mut core.deferred {
            visitor.visit_nanbox_f64_slot(&mut rebuild.render_closure);
        }
    });
}

/// Create a state cell. Handles are 1-based.
pub fn state_create(initial: f64) -> i64 {
    with_core(|core| {
        core.states.push(initial);
        core.states.len() as i64
    })
}

/// Current value of a state cell; `undefined` for an unknown handle.
pub fn state_get(handle: i64) -> f64 {
    with_core(|core| state_value(core, handle))
}

fn state_value(core: &Core, handle: i64) -> f64 {
    usize::try_from(handle - 1)
        .ok()
        .and_then(|idx| core.states.get(idx).copied())
        .unwrap_or(f64::from_bits(UNDEFINED_BITS))
}

fn multi_text(core: &Core, parts: &[TextPart]) -> String {
    let mut result = String::new();
    for part in parts {
        match part {
            TextPart::Literal(s) => result.push_str(s),
            TextPart::StateRef(handle) => result.push_str(&label_text(state_value(core, *handle))),
        }
    }
    result
}

/// Register an `onChange` callback (a NaN-boxed closure).
pub fn state_on_change(state_handle: i64, callback: f64) {
    with_core(|core| {
        core.on_change
            .entry(state_handle)
            .or_default()
            .push(callback)
    });
}

/// Bind a text widget to a state cell with prefix and suffix strings.
///
/// # Safety
/// `prefix_ptr` and `suffix_ptr` must be valid string header pointers.
pub unsafe fn bind_text_numeric(
    state_handle: i64,
    text_handle: i64,
    prefix_ptr: *const u8,
    suffix_ptr: *const u8,
) {
    let prefix = unsafe { str_from_header(prefix_ptr) }.to_string();
    let suffix = unsafe { str_from_header(suffix_ptr) }.to_string();
    with_core(|core| {
        core.text
            .entry(state_handle)
            .or_default()
            .push(TextBinding {
                text_handle,
                prefix,
                suffix,
            });
    });
}

pub fn bind_slider(state_handle: i64, slider_handle: i64) {
    with_core(|core| {
        core.slider
            .entry(state_handle)
            .or_default()
            .push(slider_handle)
    });
}

pub fn bind_toggle(state_handle: i64, toggle_handle: i64) {
    with_core(|core| {
        core.toggle
            .entry(state_handle)
            .or_default()
            .push(toggle_handle)
    });
}

/// Bind a textfield to a state cell. Seeding the field with the current value
/// is a separate step ([`seed_textfield`]) because backends differ on whether
/// and when they do it.
pub fn bind_textfield(state_handle: i64, textfield_handle: i64) -> Rc<TextFieldBinding> {
    let binding = Rc::new(TextFieldBinding {
        textfield_handle,
        suppress: Cell::new(false),
    });
    with_core(|core| {
        core.textfield
            .entry(state_handle)
            .or_default()
            .push(binding.clone());
        core.textfield_by_handle
            .insert(textfield_handle, binding.clone());
    });
    binding
}

/// The binding of a textfield, for its change observer's echo suppression.
pub fn textfield_binding(textfield_handle: i64) -> Option<Rc<TextFieldBinding>> {
    with_core(|core| core.textfield_by_handle.get(&textfield_handle).cloned())
}

/// Write the state's current value into the textfield, without suppression.
pub fn seed_textfield(state_handle: i64, textfield_handle: i64) {
    let text = label_text(state_get(state_handle));
    (ops().set_textfield_text)(textfield_handle, &text);
}

/// Bind a text widget to several states with a template.
///
/// # Safety
/// `types_ptr` and `values_ptr` must point to `num_parts` entries; a part of
/// type 0 holds a string header pointer, any other a state handle.
pub unsafe fn bind_text_template(
    text_handle: i64,
    num_parts: i32,
    types_ptr: *const i32,
    values_ptr: *const i64,
) {
    let mut parts = Vec::new();
    let mut state_handles = Vec::new();
    for i in 0..num_parts as usize {
        let part_type = unsafe { *types_ptr.add(i) };
        let part_value = unsafe { *values_ptr.add(i) };
        if part_type == 0 {
            let s = unsafe { str_from_header(part_value as *const u8) }.to_string();
            parts.push(TextPart::Literal(s));
        } else {
            state_handles.push(part_value);
            parts.push(TextPart::StateRef(part_value));
        }
    }
    with_core(|core| {
        let idx = core.multi_text.len();
        core.multi_text
            .push(MultiTextBinding { text_handle, parts });
        for sh in state_handles {
            core.multi_text_index.entry(sh).or_default().push(idx);
        }
    });
}

/// Bind widget visibility to a state cell and apply the current value.
pub fn bind_visibility(state_handle: i64, show_handle: i64, hide_handle: i64) {
    let value = with_core(|core| {
        core.visibility
            .entry(state_handle)
            .or_default()
            .push(VisibilityBinding {
                show_handle,
                hide_handle,
            });
        state_value(core, state_handle)
    });
    let truthy = crate::binding::is_truthy(value);
    let ops = ops();
    (ops.set_hidden)(show_handle, !truthy);
    if hide_handle != 0 {
        (ops.set_hidden)(hide_handle, truthy);
    }
}
