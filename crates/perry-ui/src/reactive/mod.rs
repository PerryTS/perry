//! The reactive state core shared by every native backend.
//!
//! Backends register one [`NativeOps`] table; state cells, binding stores,
//! `forEach` rendering, `onChange` and the GC root scan live here. Everything
//! runs on the UI thread. No `RefCell` borrow is held across a native op or a
//! user closure call: each step snapshots what it needs, releases the borrow,
//! then calls out, so a callee that re-enters state code cannot panic.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use crate::binding::label_text;
use perry_ffi::copy_string_from_raw as str_from_header;

mod exports;
mod handle;
mod keyed;
pub mod owner;
mod persist;
mod runtime_hooks;
mod text_ids;
mod update;
pub use keyed::{
    StateOps, for_each_keyed_init, foreach_keyed_handler, forget_host, has_host, register_state_ops,
};
pub use runtime_hooks::{ShowToast, install_runtime_hooks};
pub use text_ids::{name_text, set_text_by_id};
pub use update::{
    for_each_init, foreach_render_handler, has_deferred_rebuilds, replay_deferred_rebuilds,
    state_set,
};

#[cfg(test)]
pub(crate) mod gc_roots_tests;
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
    /// Put `child` at final child number `index` of `host`: insert it, or
    /// move it when it is already a child, keeping its layout metadata.
    pub insert_child: fn(i64, i64, usize),
    /// Remove a discarded `child` from `host`.
    pub remove_child: fn(i64, i64),
    /// Closure pointer behind a `forEach` render closure value.
    pub closure_ptr: fn(f64) -> *const u8,
    /// Widget handle behind the value a render closure returned.
    pub child_handle: fn(f64) -> i64,
    /// Returns true while `forEach` rebuilds must wait (iOS system modal).
    pub defer_foreach: Option<fn() -> bool>,
    /// Called once a textfield is bound and shows the state's value, for a backend whose
    /// fields report typing to the binding instead of to their own `onChange`.
    pub observe_textfield: Option<fn(i64, Rc<TextFieldBinding>)>,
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
    /// Keyed form: the state holds the items array and the rows live in
    /// `Core::keyed`.
    keyed: bool,
}

/// Bindings of one state, keyed by creation order so `state_set` visits them
/// in the order they were made and a cleanup removes exactly its own.
type Bindings<T> = HashMap<i64, BTreeMap<u64, T>>;

/// The row owners of one `forEach` host.
struct Rows {
    /// Owner current when the host was first painted; rows are its children.
    parent: Option<owner::OwnerId>,
    owners: Vec<owner::OwnerId>,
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
    next_binding: u64,
    text: Bindings<TextBinding>,
    slider: Bindings<i64>,
    toggle: Bindings<i64>,
    textfield: Bindings<Rc<TextFieldBinding>>,
    textfield_by_handle: HashMap<i64, Rc<TextFieldBinding>>,
    multi_text: BTreeMap<u64, MultiTextBinding>,
    multi_text_index: HashMap<i64, BTreeSet<u64>>,
    visibility: Bindings<VisibilityBinding>,
    for_each: Bindings<ForEachBinding>,
    on_change: Bindings<f64>,
    rows: HashMap<i64, Rows>,
    keyed: HashMap<i64, keyed::Host>,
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

/// Add a binding to one of the per-state stores and register its removal
/// with the current owner. Returns the binding's id.
fn add_binding<T: 'static>(
    store: fn(&mut Core) -> &mut Bindings<T>,
    state_handle: i64,
    binding: T,
) -> u64 {
    let id = with_core(|core| {
        let id = core.next_binding;
        core.next_binding += 1;
        store(core)
            .entry(state_handle)
            .or_default()
            .insert(id, binding);
        id
    });
    owner::on_cleanup(move || {
        with_core(|core| {
            let map = store(core);
            if let Some(bindings) = map.get_mut(&state_handle) {
                bindings.remove(&id);
                if bindings.is_empty() {
                    map.remove(&state_handle);
                }
            }
        });
    });
    id
}

const UNDEFINED_BITS: u64 = 0x7FFC_0000_0000_0001;

/// Rewrites the GC-managed slots the core retains: state values, `forEach`
/// render closures, deferred rebuilds and `onChange` callbacks.
pub fn scan_gc_roots(visitor: &mut perry_ffi::GcRootVisitor<'_>) {
    with_core(|core| {
        for value in &mut core.states {
            visitor.visit_nanbox_f64_slot(value);
        }
        for binding in core.for_each.values_mut().flat_map(BTreeMap::values_mut) {
            visitor.visit_nanbox_f64_slot(&mut binding.render_closure);
        }
        for callback in core.on_change.values_mut().flat_map(BTreeMap::values_mut) {
            visitor.visit_nanbox_f64_slot(callback);
        }
        for host in core.keyed.values_mut() {
            keyed::scan(host, visitor);
        }
        for rebuild in &mut core.deferred {
            visitor.visit_nanbox_f64_slot(&mut rebuild.render_closure);
        }
    });
}

/// Create a state cell.
pub fn state_create(initial: f64) -> i64 {
    // A program makes its states before it opens the app window.
    crate::ensure_gc_scanner_registered();
    with_core(|core| {
        let initial = persist::on_create(core.states.len(), initial);
        core.states.push(initial);
        handle::of(core.states.len() - 1)
    })
}

/// Current value of a state cell; `undefined` for an unknown handle.
pub fn state_get(handle: i64) -> f64 {
    with_core(|core| state_value(core, handle))
}

fn state_value(core: &Core, handle: i64) -> f64 {
    handle::index(handle)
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
    add_binding(|core| &mut core.on_change, state_handle, callback);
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
    let binding = TextBinding {
        text_handle,
        prefix,
        suffix,
    };
    add_binding(|core| &mut core.text, state_handle, binding);
}

pub fn bind_slider(state_handle: i64, slider_handle: i64) {
    add_binding(|core| &mut core.slider, state_handle, slider_handle);
}

pub fn bind_toggle(state_handle: i64, toggle_handle: i64) {
    add_binding(|core| &mut core.toggle, state_handle, toggle_handle);
}

/// Bind a textfield to a state cell and write the cell's value into it.
pub fn bind_textfield(state_handle: i64, textfield_handle: i64) -> Rc<TextFieldBinding> {
    let binding = Rc::new(TextFieldBinding {
        textfield_handle,
        suppress: Cell::new(false),
    });
    add_binding(|core| &mut core.textfield, state_handle, binding.clone());
    with_core(|core| {
        core.textfield_by_handle
            .insert(textfield_handle, binding.clone());
    });
    let registered = binding.clone();
    owner::on_cleanup(move || {
        with_core(|core| {
            let current = core.textfield_by_handle.get(&textfield_handle);
            if current.is_some_and(|b| Rc::ptr_eq(b, &registered)) {
                core.textfield_by_handle.remove(&textfield_handle);
            }
        });
    });
    let text = label_text(state_get(state_handle));
    (ops().set_textfield_text)(textfield_handle, &text);
    if let Some(observe) = ops().observe_textfield {
        observe(state_handle, binding.clone());
    }
    binding
}

/// The binding of a textfield, for its change observer's echo suppression.
pub fn textfield_binding(textfield_handle: i64) -> Option<Rc<TextFieldBinding>> {
    with_core(|core| core.textfield_by_handle.get(&textfield_handle).cloned())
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
    let id = with_core(|core| {
        let id = core.next_binding;
        core.next_binding += 1;
        core.multi_text
            .insert(id, MultiTextBinding { text_handle, parts });
        for sh in &state_handles {
            core.multi_text_index.entry(*sh).or_default().insert(id);
        }
        id
    });
    owner::on_cleanup(move || {
        with_core(|core| {
            core.multi_text.remove(&id);
            for sh in state_handles {
                if let Some(ids) = core.multi_text_index.get_mut(&sh) {
                    ids.remove(&id);
                    if ids.is_empty() {
                        core.multi_text_index.remove(&sh);
                    }
                }
            }
        });
    });
}

/// Bind widget visibility to a state cell and apply the current value.
pub fn bind_visibility(state_handle: i64, show_handle: i64, hide_handle: i64) {
    add_binding(
        |core| &mut core.visibility,
        state_handle,
        VisibilityBinding {
            show_handle,
            hide_handle,
        },
    );
    let value = with_core(|core| state_value(core, state_handle));
    let truthy = crate::binding::is_truthy(value);
    let ops = ops();
    (ops.set_hidden)(show_handle, !truthy);
    if hide_handle != 0 {
        (ops.set_hidden)(hide_handle, truthy);
    }
}
