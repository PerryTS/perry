//! #7963 — `Object.defineProperty`'s own receiver / key / descriptor-field
//! window (the one #6949's scope note names and defers, and the one #7949
//! deliberately left open).
//!
//! ## The window
//!
//! `js_object_define_property` resolves the receiver's `ObjectHeader` and
//! coerces the key to a `StringHeader` once, near the top, and then keeps both
//! as bare Rust locals for the rest of the function — past
//! `enforce_define_property_invariants`, `obj_value_has_own_key`,
//! `ensure_key_in_keys_array`, `clone_closure_rebind_this`,
//! `define_property_force_store_value` and every `desc_has_field` /
//! `desc_read_field`. Those last two allocate a field-name string per probe
//! and, on a descriptor whose fields are accessors, run USER JS. A raw Rust
//! local is neither a shadow slot nor a temp root nor reachable from any
//! registered scanner, so an evacuating minor could neither keep it alive nor
//! rewrite it — and `scripts/gc_root_dominance_check.py` reads emitted LLVM IR,
//! so it is structurally blind to the whole class.
//!
//! The receiver is the worse half: `obj as usize` is the OWNER KEY of the
//! per-property descriptor side tables, so a stale receiver files the property
//! attributes and accessors under a dead address, where the matching read can
//! never find them. That is a silent wrong answer, not a crash.
//!
//! ## What these tests have to prove
//!
//! Not "the call didn't crash". Each test asserts, in this order, that the
//! cycle **actually moved the receiver** (`copied_objects > 0` AND the rooted
//! address changed) before believing anything about survival — a cycle that
//! moved nothing would satisfy the survival assertions vacuously, which is the
//! shape CLAUDE.md calls a presence check rather than a proof.
//!
//! `unrooted_receiver_copy_still_names_from_space` is the sabotage arm and is
//! what makes the rest non-vacuous: the identical address held in a plain Rust
//! `usize` — which is exactly what pre-fix `js_object_define_property` held —
//! keeps naming its pre-collection value in the same cycle in which the rooted
//! one moves. If the instrument could not tell the two apart, that test would
//! fail.

use super::super::*;
use super::support::*;

use crate::gc::RuntimeHandleScope;

thread_local! {
    /// Objects relocated by the collections forced from inside the descriptor
    /// getter. A run that never moved anything proves nothing, so every test
    /// gates on this being non-zero.
    static GETTER_COPIED_OBJECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn register_handle_scanner() {
    gc_register_mutable_root_scanner_with_source(
        scan_runtime_handle_roots_mut,
        MutableRootScannerSource::RuntimeHandles,
    );
}

fn register_descriptor_cache_scanners() {
    // CopyingNurseryTestGuard clears production scanner registration and
    // suppresses lazy gc_init. These fixtures build ordinary shapes and fresh
    // reflection records; their shared keys caches and authoritative shape
    // descriptors must mark/rewrite their raw array edges, just as in gc_init.
    // A handle keeps the receiver live but cannot refresh a cache's key pointer.
    gc_register_mutable_root_scanner(crate::object::scan_object_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
}

fn string_value(text: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(string_bits(ptr as usize))
}

unsafe fn string_ptr_of(value: f64) -> *const crate::StringHeader {
    (value.to_bits() & POINTER_MASK) as *const crate::StringHeader
}

fn object_value(obj: *mut crate::object::ObjectHeader) -> f64 {
    f64::from_bits(ptr_bits(obj as usize))
}

fn addr_of(value: f64) -> usize {
    (value.to_bits() & POINTER_MASK) as usize
}

/// The descriptor's `value` getter: forces a copying minor — which relocates the
/// receiver `js_object_define_property` is holding — and then allocates the
/// payload string, so the retired from-space bytes are reused before the caller
/// reads its locals again.
extern "C" fn moving_value_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    GETTER_COPIED_OBJECTS.with(|c| c.set(c.get() + trace.copying_nursery.copied_objects));
    string_value("payload")
}

/// Build `{ get value() { …forces a moving minor…; return "payload" } }`.
///
/// Installing the field as an ACCESSOR is what forces
/// `js_object_define_property` down its spec-general per-field path
/// (`try_decode_descriptor` refuses any descriptor carrying accessor-backed
/// fields), so `desc_read_field(descriptor, b"value")` runs the getter — user
/// JS, mid-define, exactly the window the issue names.
unsafe fn descriptor_bag_with_moving_value_getter(scope: &RuntimeHandleScope) -> f64 {
    let bag = scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 0)));
    let inner = scope.root_nanbox_f64(object_value(crate::object::js_object_alloc(0, 0)));
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(moving_value_getter, 0), 0);
    let getter_value = f64::from_bits(ptr_bits(getter as usize));

    let get_key = crate::string::js_string_from_bytes(b"get".as_ptr(), 3);
    crate::object::js_object_set_field_by_name(
        addr_of(inner.get_nanbox_f64()) as *mut crate::object::ObjectHeader,
        get_key,
        getter_value,
    );
    crate::object::js_object_define_property(
        bag.get_nanbox_f64(),
        string_value("value"),
        inner.get_nanbox_f64(),
    );
    bag.get_nanbox_f64()
}

/// Read `target[key]` back through the ordinary `[[Get]]`.
unsafe fn read_property(target: f64, key: &str) -> f64 {
    crate::value::js_get_property(target, key.as_ptr() as i64, key.len() as i64)
}

extern "C" fn moving_writable_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    GETTER_COPIED_OBJECTS.with(|c| c.set(c.get() + trace.copying_nursery.copied_objects));
    f64::from_bits(crate::value::TAG_TRUE)
}

extern "C" fn snapshot_accessor_body(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    42.0
}
extern "C" fn snapshot_late_moving_getter(
    closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    unsafe {
        let scope = RuntimeHandleScope::new();
        let first = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
        let accessor =
            scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 1));
        let result = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 2));
        crate::object::js_object_set_property_key(
            first.get_nanbox_f64(),
            string_value("value"),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        crate::object::js_object_set_property_key(
            accessor.get_nanbox_f64(),
            string_value("get"),
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        GETTER_COPIED_OBJECTS
            .with(|count| count.set(count.get() + trace.copying_nursery.copied_objects));
        result.get_nanbox_f64()
    }
}

/// Public descriptor entries admit the historical raw object ABI. A collecting
/// ToPropertyKey must see normalized roots before it can move either operand.
extern "C" fn descriptor_key_with_copying(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    GETTER_COPIED_OBJECTS
        .with(|count| count.set(count.get() + trace.copying_nursery.copied_objects));
    string_value("normalized_key")
}

/// An object operand of `Object.defineProperty` / `defineProperties`. The
/// raw spelling (the bare address, top 16 bits clear) is no longer an object
/// operand: in value context that word is a Number, so the callers below pass
/// `raw = false` only.
fn admitted_object_operand(handle: &crate::gc::RuntimeHandle<'_>, raw: bool) -> f64 {
    if raw {
        f64::from_bits(addr_of(handle.get_nanbox_f64()) as u64)
    } else {
        handle.get_nanbox_f64()
    }
}

#[path = "rooted_array_accessors.rs"]
mod array_rebind;
