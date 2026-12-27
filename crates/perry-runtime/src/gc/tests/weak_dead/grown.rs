//! Weak references to an array that grew after they were made.
//!
//! Growth leaves a stub at the array's old address, and the weak slot still
//! names the stub. The array is judged where it is now, and a kept slot is
//! rewritten to it. Each row runs with the rule and with its twin
//! (`GROWTH_STUB_JUDGED_AT_ITSELF`), which judges the stub.
use super::*;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Holder {
    Map,
    Set,
    Ref,
    Target,
    Token,
}

const HOLDERS: [Holder; 5] = [
    Holder::Map,
    Holder::Set,
    Holder::Ref,
    Holder::Target,
    Holder::Token,
];

/// What the weak slot holds after the cycle.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Seen {
    Cleared,
    /// The array at its current address, answering as before.
    Array,
    /// Still the stub.
    Stub,
    Other,
}

fn bits_f(addr: usize) -> f64 {
    f64::from_bits(ptr_bits(addr))
}

unsafe fn small_array() -> usize {
    let arr = crate::array::js_array_alloc(2);
    crate::array::js_array_set_f64_extend(arr, 0, 42.0);
    arr as usize
}

/// A weak holder of `source`, rooted in shadow slot 0 (a registration's other
/// object in slot 2). A WeakMap value is a string only the entry holds.
unsafe fn hold(holder: Holder, source: usize) -> Vec<u8> {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    match holder {
        Holder::Map => {
            js_shadow_slot_set(0, ptr_bits(crate::weakref::js_weakmap_new() as usize));
            let value = young_leaf();
            let bytes = string_bytes(value);
            crate::weakref::js_weakmap_set(
                f64::from_bits(js_shadow_slot_get(0)),
                bits_f(source),
                f64::from_bits(string_bits(value)),
            );
            return bytes;
        }
        Holder::Set => {
            js_shadow_slot_set(0, ptr_bits(crate::weakref::js_weakset_new() as usize));
            crate::weakref::js_weakset_add(f64::from_bits(js_shadow_slot_get(0)), bits_f(source));
        }
        Holder::Ref => {
            let r = crate::weakref::test_support::weakref_without_realm(bits_f(source));
            js_shadow_slot_set(0, ptr_bits(r as usize));
        }
        Holder::Target => {
            let registry = rooted_registry();
            let held = f64::from_bits(string_bits(young_leaf()));
            crate::weakref::js_finreg_register(registry, bits_f(source), held, undefined);
        }
        Holder::Token => {
            let registry = rooted_registry();
            let target = crate::object::js_object_alloc(0, 0) as usize;
            js_shadow_slot_set(2, ptr_bits(target));
            let held = f64::from_bits(string_bits(young_leaf()));
            crate::weakref::js_finreg_register(registry, bits_f(target), held, bits_f(source));
        }
    }
    Vec::new()
}

unsafe fn seen(holder: Holder, source: usize, grown: usize, value: &[u8]) -> Seen {
    let root = f64::from_bits(js_shadow_slot_get(0));
    let obj = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let word = match holder {
        Holder::Map | Holder::Set => {
            let entries = crate::weakref::weak_collection_entries(obj as *const _);
            match entries.first() {
                None => crate::value::TAG_UNDEFINED,
                Some((key, _)) => key.to_bits(),
            }
        }
        Holder::Ref => field0(obj),
        Holder::Target => crate::weakref::test_support::finreg_cell_target_bits(root, 0),
        Holder::Token => crate::weakref::test_support::finreg_cell_token_bits(root, 0),
    };
    if word == crate::value::TAG_UNDEFINED {
        return Seen::Cleared;
    }
    let addr = (word & POINTER_MASK) as usize;
    if addr == source {
        return Seen::Stub;
    }
    if addr != grown || crate::array::js_array_get_f64(grown as *mut _, 0) != 42.0 {
        return Seen::Other;
    }
    let answers = match holder {
        Holder::Map => {
            let got = crate::weakref::js_weakmap_get(root, bits_f(grown)).to_bits();
            got & crate::value::TAG_MASK == crate::value::STRING_TAG
                && string_bytes((got & POINTER_MASK) as usize) == value
        }
        Holder::Set => {
            crate::weakref::js_weakset_has(root, bits_f(grown)).to_bits() == crate::value::TAG_TRUE
        }
        _ => true,
    };
    if answers { Seen::Array } else { Seen::Other }
}

/// One row: a weak holder of a small young array that then grew into a young
/// large one, and one cycle. Returns what the slot holds, the cleanup jobs the
/// cycle queued, the callbacks delivered after two more fulls, and the edges
/// the old-to-young check misses after the cycle.
fn row(holder: Holder, full: bool, lives: bool, twin: bool) -> (Seen, usize, usize, usize) {
    std::thread::spawn(move || unsafe {
        let _guard = CopyingNurseryTestGuard::new(4);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        crate::weakref::GROWTH_STUB_JUDGED_AT_ITSELF.with(|c| c.set(twin));
        let source = small_array();
        let value = hold(holder, source);
        let grown = crate::array::js_array_grow(source as *mut _, 2 * LARGE_CAPACITY) as usize;
        assert_ne!(grown, source, "premise: the array grew");
        js_shadow_slot_set(1, if lives { ptr_bits(grown) } else { 0 });
        if full {
            full_collection();
        } else {
            let _ = collect_minor_trace(GcTriggerKind::Direct);
        }
        let jobs = crate::weakref::pending_finalization_jobs_count();
        let missing = crate::gc::verify::verify_old_to_young_edges_collect().missing_edges;
        let grown = (js_shadow_slot_get(1) & POINTER_MASK) as usize;
        let result = seen(holder, source, grown, &value);
        let mut delivered = 0;
        if matches!(holder, Holder::Target | Holder::Token) && !twin {
            let _ = deliveries();
            full_collection();
            let _ = deliveries();
            full_collection();
            delivered = deliveries();
        }
        (result, jobs, delivered, missing)
    })
    .join()
    .unwrap()
}

#[test]
fn a_weak_slot_follows_a_live_array_that_grew() {
    for holder in HOLDERS {
        for full in [true, false] {
            let (result, jobs, delivered, missing) = row(holder, full, true, false);
            assert_eq!(
                (result, jobs, delivered, missing),
                (Seen::Array, 0, 0, 0),
                "{holder:?} full={full}"
            );
        }
    }
}

#[test]
fn a_full_that_judges_the_stub_loses_a_live_array() {
    for holder in HOLDERS {
        assert_eq!(row(holder, true, true, true).0, Seen::Cleared, "{holder:?}");
    }
}

#[test]
fn a_weak_slot_of_a_dead_array_that_grew_is_cleared() {
    for holder in HOLDERS {
        for full in [true, false] {
            let (result, jobs, delivered, missing) = row(holder, full, false, false);
            assert_eq!(result, Seen::Cleared, "{holder:?} full={full}");
            assert_eq!(missing, 0, "{holder:?} full={full}");
            if holder == Holder::Target {
                assert_eq!((jobs, delivered), (1, 1), "once, full={full}");
            } else {
                assert_eq!((jobs, delivered), (0, 0), "{holder:?} full={full}");
            }
        }
    }
}

/// A tenured WeakRef whose slot names a younger array (its array grew after
/// the WeakRef was made): the minor does not scan the holder. The young array
/// grows again and one minor runs; with `promote` it promotes the young
/// blocks in place, so the stub stays on its block. Returns what the slot
/// holds and whether the stub's address is still a cell of the heap.
fn tenured_weakref(lives: bool, promote: bool, twin: bool) -> (Seen, bool) {
    std::thread::spawn(move || unsafe {
        let _guard = CopyingNurseryTestGuard::new(4);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        crate::weakref::GROWTH_STUB_JUDGED_AT_ITSELF.with(|c| c.set(twin));
        let first = small_array();
        let holder = crate::weakref::test_support::weakref_without_realm(bits_f(first));
        js_shadow_slot_set(0, ptr_bits(holder as usize));
        js_shadow_slot_set(2, ptr_bits(first));
        {
            let _promote = InPlacePromotionTestGuard::enabled(1000);
            traced_promoting_minor();
        }
        let holder = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        assert!(crate::arena::pointer_in_old_gen(holder), "premise: tenured");
        let source = small_array();
        crate::weakref::test_support::set_weakref_target(holder as *mut _, ptr_bits(source));
        let grown = crate::array::js_array_grow(source as *mut _, 2 * LARGE_CAPACITY) as usize;
        js_shadow_slot_set(1, if lives { ptr_bits(grown) } else { 0 });
        let _promote = promote.then(|| InPlacePromotionTestGuard::enabled(1000));
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert!(
            !promote || trace.copying_nursery.in_place_promotion,
            "premise: promoted in place"
        );
        let stub_is_a_cell =
            crate::arena::classify_heap_space(source) != crate::arena::HeapSpace::Unknown;
        let grown = (js_shadow_slot_get(1) & POINTER_MASK) as usize;
        (seen(Holder::Ref, source, grown, &[]), stub_is_a_cell)
    })
    .join()
    .unwrap()
}

#[test]
fn a_minor_makes_a_tenured_weakref_current() {
    for promote in [false, true] {
        assert_eq!(
            tenured_weakref(true, promote, false).0,
            Seen::Array,
            "promote={promote}"
        );
        assert_eq!(
            tenured_weakref(false, promote, false).0,
            Seen::Cleared,
            "promote={promote}"
        );
    }
}

/// Twin: the slot keeps naming the stub, whose array the minor freed.
#[test]
fn a_minor_that_judges_the_stub_leaves_a_tenured_weakref_on_it() {
    for promote in [false, true] {
        for lives in [false, true] {
            let (result, stub_is_a_cell) = tenured_weakref(lives, promote, true);
            eprintln!(
                "PROBE tenured twin promote={promote} lives={lives}: {result:?} stub_is_a_cell={stub_is_a_cell}"
            );
            assert_eq!(result, Seen::Stub, "promote={promote} lives={lives}");
        }
    }
}

/// A table old, its key's stub old and the array young (the state an array
/// chain promoted in place reaches once a read compresses it), then a full
/// and a minor that moves the array. Returns the edges missing after the full
/// and whether the slot and a lookup find the array where the minor put it.
fn old_stub_of_a_young_array(set: bool, budgeted: bool, unrecorded: bool) -> (usize, bool, bool) {
    std::thread::spawn(move || unsafe {
        let _guard = CopyingNurseryTestGuard::new(4);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        // The twin plants the unrecorded edge: keep the debug check after the
        // minor from stopping the run before the stale slot is read.
        let _verify_off = unrecorded.then(crate::gc::verify::PostCollectionVerifyOff::new);
        let first = small_array();
        js_shadow_slot_set(1, ptr_bits(first));
        let holder = if set { Holder::Set } else { Holder::Map };
        let _ = hold(holder, first);
        {
            let _promote = InPlacePromotionTestGuard::enabled(1000);
            traced_promoting_minor();
        }
        let source = (js_shadow_slot_get(1) & POINTER_MASK) as usize;
        let map = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        let table = crate::weakref::storage::owned_storage(map as *const _) as usize;
        assert!(crate::arena::pointer_in_old_gen(source), "premise: old key");
        assert!(
            crate::arena::pointer_in_old_gen(table),
            "premise: old table"
        );
        // The young array takes the old one's identity, then its place.
        let young = small_array();
        (*(young as *mut crate::array::ArrayHeader)).named =
            (*(source as *const crate::array::ArrayHeader)).named;
        let stub = header_from_user_ptr(source as *const u8);
        set_forwarding_address(stub, young as *mut u8);
        crate::gc::remember_rewritten_growth_stub(stub);
        js_shadow_slot_set(1, ptr_bits(young));
        crate::gc::ephemeron::KEY_REWRITE_UNRECORDED.with(|c| c.set(unrecorded));
        if budgeted {
            let mut state = GcCycleState::new_full(GcTriggerSnapshot {
                kind: GcTriggerKind::ArenaBytes,
                steps_before: Some(GcStepSnapshot::current()),
            });
            let mut steps = 0;
            while state.phase() != GcCyclePhase::Complete {
                state.step(GcWorkBudget::bounded(1));
                steps += 1;
                assert!(steps < 1_000_000, "the budgeted full completes");
            }
        } else {
            // An explicit full: only it is not repaired from the snapshot a
            // budgeted kind takes before the clear.
            let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(
                GcTriggerKind::Manual,
            ));
        }
        assert!(
            !crate::gc::ephemeron::Ephemerons::default().has_pending_work(),
            "the cycle leaves no table queued"
        );
        assert!(
            crate::arena::pointer_in_nursery(young),
            "premise: still young"
        );
        let missing = crate::gc::verify::verify_old_to_young_edges_collect().missing_edges;
        let _ = collect_minor_trace(GcTriggerKind::Direct);
        let moved = (js_shadow_slot_get(1) & POINTER_MASK) as usize;
        assert_ne!(moved, young, "premise: the minor moved the array");
        let root = f64::from_bits(js_shadow_slot_get(0));
        let entries = crate::weakref::weak_collection_entries(map as *const _);
        let slot = entries.first().map(|(key, _)| key.to_bits()) == Some(ptr_bits(moved));
        let found = if set {
            crate::weakref::js_weakset_has(root, bits_f(moved))
        } else {
            crate::weakref::js_weakmap_has(root, bits_f(moved))
        };
        (missing, slot, found.to_bits() == crate::value::TAG_TRUE)
    })
    .join()
    .unwrap()
}

#[test]
fn a_rewritten_key_of_an_old_table_is_found_by_the_next_minor() {
    for set in [false, true] {
        for budgeted in [false, true] {
            assert_eq!(
                old_stub_of_a_young_array(set, budgeted, false),
                (0, true, true),
                "set={set} budgeted={budgeted}"
            );
        }
    }
}

/// Twin: a synchronous full restores only what it recorded itself.
#[test]
fn an_unrecorded_key_rewrite_goes_stale_at_the_next_minor() {
    for set in [false, true] {
        // The edge count after the full does not see the unrecorded slot (the
        // full has cleared the marks); the next minor leaves it stale.
        let (_, slot, _) = old_stub_of_a_young_array(set, false, true);
        assert!(!slot, "set={set}");
    }
}

/// A WeakMap value that is pinned and young, under a key whose array lives:
/// the minor must see the pin before it starts to copy. `grow`: the capacity
/// the key array grows to after it was added (0: a young large key that never
/// grew).
fn pinned_value_reason(grow: u32, twin: bool) -> CopiedMinorFallbackReason {
    std::thread::spawn(move || unsafe {
        let _guard = CopyingNurseryTestGuard::new(4);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        crate::weakref::GROWTH_STUB_JUDGED_AT_ITSELF.with(|c| c.set(twin));
        let source = if grow == 0 {
            young_large_array()
        } else {
            small_array()
        };
        js_shadow_slot_set(0, ptr_bits(crate::weakref::js_weakmap_new() as usize));
        let value = young_leaf();
        crate::weakref::js_weakmap_set(
            f64::from_bits(js_shadow_slot_get(0)),
            bits_f(source),
            f64::from_bits(string_bits(value)),
        );
        let key = if grow == 0 {
            source
        } else {
            crate::array::js_array_grow(source as *mut _, grow) as usize
        };
        js_shadow_slot_set(1, ptr_bits(key));
        crate::gc::pin_object(header_from_user_ptr(value as *const u8));
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        trace.copying_nursery.fallback_reason
    })
    .join()
    .unwrap()
}

#[test]
fn a_pinned_value_under_a_key_that_grew_is_seen_before_the_copy() {
    let pinned = CopiedMinorFallbackReason::PinnedYoungTransitive;
    for grow in [64, 2 * LARGE_CAPACITY, 0] {
        assert_eq!(pinned_value_reason(grow, false), pinned, "grow={grow}");
    }
    assert_ne!(pinned_value_reason(64, true), pinned, "twin");
}

/// A stub whose word names nothing is dead for a minor as for a full.
#[test]
fn a_weak_slot_on_a_stub_that_names_nothing_is_cleared() {
    for full in [true, false] {
        let result = std::thread::spawn(move || unsafe {
            let _guard = CopyingNurseryTestGuard::new(4);
            let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
            let source = small_array();
            let _ = hold(Holder::Ref, source);
            let _ = crate::array::js_array_grow(source as *mut _, 64);
            set_forwarding_address(
                header_from_user_ptr(source as *const u8),
                std::ptr::null_mut(),
            );
            if full {
                full_collection();
            } else {
                let _ = collect_minor_trace(GcTriggerKind::Direct);
            }
            seen(Holder::Ref, source, 0, &[])
        })
        .join()
        .unwrap();
        assert_eq!(result, Seen::Cleared, "full={full}");
    }
}

/// A Node-API reference at count 0 to an array that grew, and one cycle.
/// Returns what the reference reads.
fn node_api_reference(full: bool, lives: bool, twin: bool) -> Seen {
    std::thread::spawn(move || unsafe {
        use crate::node_api_host::*;
        let _guard = CopyingNurseryTestGuard::new(4);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        crate::weakref::GROWTH_STUB_JUDGED_AT_ITSELF.with(|c| c.set(twin));
        crate::feature_hooks::js_runtime_install_node_api_host();
        reset_env_for_test();
        let env = current_env();
        let source = small_array();
        let mut scope = std::ptr::null_mut();
        assert_eq!(napi_open_handle_scope(env, &mut scope), NapiStatus::Ok);
        let handle = add_handle(env, ptr_bits(source)).unwrap();
        let mut reference = std::ptr::null_mut();
        assert_eq!(
            napi_create_reference(env, handle, 0, &mut reference),
            NapiStatus::Ok
        );
        assert_eq!(napi_close_handle_scope(env, scope), NapiStatus::Ok);
        let grown = crate::array::js_array_grow(source as *mut _, 2 * LARGE_CAPACITY) as usize;
        js_shadow_slot_set(1, if lives { ptr_bits(grown) } else { 0 });
        if full {
            full_collection();
        } else {
            let _ = collect_minor_trace(GcTriggerKind::Direct);
        }
        assert_eq!(napi_open_handle_scope(env, &mut scope), NapiStatus::Ok);
        let mut read = std::ptr::null_mut();
        assert_eq!(
            napi_get_reference_value(env, reference, &mut read),
            NapiStatus::Ok
        );
        if read.is_null() {
            return Seen::Cleared;
        }
        let addr = (value_bits(env, read).unwrap() & POINTER_MASK) as usize;
        let grown = (js_shadow_slot_get(1) & POINTER_MASK) as usize;
        if addr == source {
            Seen::Stub
        } else if addr == grown {
            Seen::Array
        } else {
            Seen::Other
        }
    })
    .join()
    .unwrap()
}

#[test]
fn a_weak_node_api_reference_follows_an_array_that_grew() {
    for full in [true, false] {
        assert_eq!(node_api_reference(full, true, false), Seen::Array);
        assert_eq!(node_api_reference(full, false, false), Seen::Cleared);
    }
    // Twin: a full keeps the reference on the stub it frees.
    for lives in [true, false] {
        assert_eq!(node_api_reference(true, lives, true), Seen::Stub);
    }
}
