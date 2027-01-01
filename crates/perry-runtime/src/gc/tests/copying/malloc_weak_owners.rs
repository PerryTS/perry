//! WEAKKEY2: a minor that sweeps malloc frees every unmarked, unpinned
//! tracked malloc object, so a weak entry naming such an object must be
//! judged by the same rule in that cycle. Once the sweep has run the address
//! is untracked and no later pass can attribute it, so a missed entry is
//! never pruned and the allocator hands its address to the next object.

use super::*;
use crate::string::{js_string_char_code_at, js_string_from_str, test_utf16_index_entries};

/// A malloc-tracked copy of `text` (the storage JSON.stringify uses for its
/// large results).
unsafe fn malloc_string(text: &str) -> *mut crate::StringHeader {
    let young = js_string_from_str(text);
    let total = std::mem::size_of::<crate::StringHeader>() + (*young).byte_len as usize;
    let raw = gc_malloc(total, GC_TYPE_STRING);
    std::ptr::copy_nonoverlapping(young as *const u8, raw, total);
    (*(raw as *mut crate::StringHeader)).capacity = (*young).byte_len;
    raw as *mut crate::StringHeader
}

fn collect_malloc_sweeping_minor(trigger_guard: &GcTriggerThresholdTestGuard) {
    trigger_guard.make_malloc_sweep_due();
    // Page heap: a young collection sweeps no malloc object, so a minor
    // request whose malloc sweep is due is answered by a full collection, and
    // that collection judges the weak entries of the objects it frees.
    let _no_stack = ConservativeScanDisabledGuard::new();
    let trace = collect_minor_trace(GcTriggerKind::ArenaBytes);
    assert!(
        matches!(trace.collection_kind, GcCollectionKind::Full),
        "a minor request with the malloc sweep due must be a full collection"
    );
}

#[test]
fn a_malloc_sweeping_minor_clears_a_weakref_to_its_dead_malloc_target() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let target = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(target);
    }
    let wr = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(target as usize)));
    js_shadow_slot_set(0, ptr_bits(wr as usize));

    collect_malloc_sweeping_minor(&trigger_guard);

    assert!(
        !malloc_user_ptr_tracked(target),
        "premise: the weak-only malloc target is swept"
    );
    let wr_now = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let deref = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(wr_now))).to_bits();
    assert_eq!(
        deref,
        crate::value::TAG_UNDEFINED,
        "the cycle that frees a malloc target must clear the WeakRef naming it"
    );
}

#[test]
fn a_malloc_sweeping_minor_keeps_a_weakref_to_its_live_malloc_target() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let target = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(target);
    }
    let wr = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(target as usize)));
    js_shadow_slot_set(0, ptr_bits(wr as usize));
    js_shadow_slot_set(1, ptr_bits(target as usize));

    collect_malloc_sweeping_minor(&trigger_guard);

    assert!(malloc_user_ptr_tracked(target));
    let wr_now = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let deref = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(wr_now))).to_bits();
    assert_eq!(deref & POINTER_MASK, target as u64);
}

#[test]
fn a_malloc_sweeping_minor_prunes_the_utf16_index_of_a_dead_malloc_string() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::string::scan_utf16_index_roots_mut);
    activate_malloc_registry_for_tests();
    let live = unsafe { malloc_string(&"ä中😀Ö".repeat(256)) };
    let dead = unsafe { malloc_string(&"界🦀".repeat(256)) };
    js_shadow_slot_set(0, STRING_TAG | live as u64);
    assert_eq!(js_string_char_code_at(live, 1279), 214.0);
    assert_eq!(js_string_char_code_at(dead, 767), 0xdd80 as f64);
    assert!(
        test_utf16_index_entries()
            .iter()
            .any(|&(owner, _)| owner == dead as usize)
    );

    collect_malloc_sweeping_minor(&trigger_guard);

    assert!(
        !malloc_user_ptr_tracked(dead.cast()),
        "premise: the unrooted malloc string is swept"
    );
    assert!(malloc_user_ptr_tracked(live.cast()));
    let entries = test_utf16_index_entries();
    assert!(
        !entries.iter().any(|&(owner, _)| owner == dead as usize),
        "the cycle that frees a malloc string must drop its UTF-16 index"
    );
    assert!(
        entries.iter().any(|&(owner, _)| owner == live as usize),
        "a live malloc string keeps its index"
    );
}

/// WEAKKEY3: the fallback (non-copying) minor sweeps malloc too when it is due
/// (the cycle's `sweep_malloc`), so its weak judges follow the same rule.
fn collect_malloc_sweeping_fallback_minor(trigger_guard: &GcTriggerThresholdTestGuard) {
    let _barrier_guard = GeneratedWriteBarrierTestGuard::inactive();
    trigger_guard.make_malloc_sweep_due();
    // Page heap: the barriers are off, so the request is answered by a full
    // collection before the malloc-sweep rule is even asked.
    let _no_stack = ConservativeScanDisabledGuard::new();
    let trace = collect_minor_trace(GcTriggerKind::ArenaBytes);
    assert!(
        matches!(trace.collection_kind, GcCollectionKind::Full),
        "a minor request with the barriers off must be a full collection"
    );
}

fn malloc_test_closure() -> *mut u8 {
    let target = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(target);
    }
    target
}

#[test]
fn a_malloc_sweeping_fallback_minor_clears_a_weakref_to_its_dead_malloc_target() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let target = malloc_test_closure();
    let wr = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(target as usize)));
    js_shadow_slot_set(0, ptr_bits(wr as usize));

    collect_malloc_sweeping_fallback_minor(&trigger_guard);

    assert!(
        !malloc_user_ptr_tracked(target),
        "premise: the weak-only malloc target is swept"
    );
    let wr_now = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let deref = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(wr_now))).to_bits();
    assert_eq!(
        deref,
        crate::value::TAG_UNDEFINED,
        "the fallback minor that frees a malloc target must clear the WeakRef naming it"
    );
}

#[test]
fn a_malloc_sweeping_fallback_minor_keeps_a_weakref_to_its_live_malloc_target() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let target = malloc_test_closure();
    let wr = crate::weakref::js_weakref_new(f64::from_bits(ptr_bits(target as usize)));
    js_shadow_slot_set(0, ptr_bits(wr as usize));
    js_shadow_slot_set(1, ptr_bits(target as usize));

    collect_malloc_sweeping_fallback_minor(&trigger_guard);

    assert!(malloc_user_ptr_tracked(target));
    let wr_now = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let deref = crate::weakref::js_weakref_deref(f64::from_bits(ptr_bits(wr_now))).to_bits();
    assert_eq!(deref & POINTER_MASK, target as u64);
}

#[test]
fn a_malloc_sweeping_fallback_minor_drops_the_weakmap_entry_of_its_dead_malloc_key() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let map = crate::weakref::js_weakmap_new();
    js_shadow_slot_set(0, ptr_bits(map as usize));
    let dead = malloc_test_closure();
    let live = malloc_test_closure();
    js_shadow_slot_set(1, ptr_bits(live as usize));
    let map_v = f64::from_bits(js_shadow_slot_get(0));
    crate::weakref::js_weakmap_set(map_v, f64::from_bits(ptr_bits(dead as usize)), 1.0);
    crate::weakref::js_weakmap_set(map_v, f64::from_bits(ptr_bits(live as usize)), 2.0);

    collect_malloc_sweeping_fallback_minor(&trigger_guard);

    assert!(
        !malloc_user_ptr_tracked(dead),
        "premise: the weak-only malloc key is swept"
    );
    assert!(malloc_user_ptr_tracked(live));
    let map_now = (js_shadow_slot_get(0) & POINTER_MASK) as *const crate::ObjectHeader;
    let storage = unsafe { crate::weakref::storage::owned_storage(map_now) };
    assert!(
        // Compared as bits: `find` would read the freed key's header.
        unsafe {
            let entries = (*storage).entries();
            (0..(*storage).len as usize)
                .all(|slot| (*entries.add(slot)).key != ptr_bits(dead as usize))
        },
        "the fallback minor that frees a malloc key must drop its WeakMap entry"
    );
    assert_eq!(
        crate::weakref::js_weakmap_get(
            f64::from_bits(js_shadow_slot_get(0)),
            f64::from_bits(js_shadow_slot_get(1))
        ),
        2.0
    );
}

extern "C" fn weakkey3_finreg_callback(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _held: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn a_malloc_sweeping_fallback_minor_enqueues_cleanup_for_its_dead_malloc_target() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    activate_malloc_registry_for_tests();
    let cb = crate::closure::js_closure_alloc(crate::fn_info!(weakkey3_finreg_callback, 1), 0);
    let reg = crate::weakref::js_finreg_new(f64::from_bits(ptr_bits(cb as usize)));
    js_shadow_slot_set(0, ptr_bits(reg as usize));
    let target = malloc_test_closure();
    crate::weakref::js_finreg_register(
        f64::from_bits(js_shadow_slot_get(0)),
        f64::from_bits(ptr_bits(target as usize)),
        f64::from_bits(crate::value::TAG_TRUE),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    assert_eq!(crate::weakref::pending_finalization_jobs_count(), 0);

    collect_malloc_sweeping_fallback_minor(&trigger_guard);

    assert!(
        !malloc_user_ptr_tracked(target),
        "premise: the registered malloc target is swept"
    );
    assert_eq!(
        crate::weakref::pending_finalization_jobs_count(),
        1,
        "the fallback minor that frees a registered malloc target must enqueue its cleanup"
    );
}
