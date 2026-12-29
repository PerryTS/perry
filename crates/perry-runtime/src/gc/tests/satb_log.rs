//! GCCONC slice 3: the SATB log. A store logs the word it drops only while a
//! full cycle marks, and the log keeps an object whose last snapshot path is
//! cut after the mark passed its new holder (the lost-object case).

use super::super::barrier::satb::{SATB_LOG_SABOTAGED, satb_logged_for_tests};
use super::super::*;
use super::support::*;

fn trace_snapshot() -> GcTriggerSnapshot {
    GcTriggerSnapshot {
        kind: GcTriggerKind::Manual,
        steps_before: Some(GcStepSnapshot::current()),
    }
}

fn is_marked(user: usize) -> bool {
    unsafe { crate::gc::mark_state::is_marked(header_from_user_ptr(user as *const u8)) }
}

const NUMBER: u64 = 0x4045_0000_0000_0000; // 42.0

#[test]
fn a_store_logs_the_dropped_word_only_while_a_full_cycle_marks() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let (parent, fields) = alloc_old_test_object(2);
        let (child, _) = alloc_old_test_object(0);
        let child_bits = ptr_bits(child as usize);
        fields.write(child_bits);
        fields.add(1).write(child_bits);

        // No cycle: neither the runtime store nor the compiled entry logs.
        assert!(!satb_marking());
        runtime_store_jsvalue_slot(parent as usize, fields as usize, 0, NUMBER);
        js_write_barrier_slot(ptr_bits(parent as usize), fields.add(1) as u64, NUMBER);
        assert!(satb_logged_for_tests().is_empty(), "logged with no cycle");
        fields.write(child_bits);

        let valid_ptrs = ValidPointerSet::new();
        {
            let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
            assert!(satb_marking());
            // A number over a pointer drops the pointer: logged, before the write.
            runtime_store_jsvalue_slot(parent as usize, fields as usize, 0, NUMBER);
            assert_eq!(satb_logged_for_tests(), vec![child_bits]);
            assert_eq!(fields.read(), NUMBER);
            // A pointer over a number drops nothing.
            runtime_store_jsvalue_slot(parent as usize, fields as usize, 0, child_bits);
            assert_eq!(satb_logged_for_tests(), vec![child_bits]);
            // The compiled entry runs before its store and logs the slot's word.
            js_write_barrier_slot(ptr_bits(parent as usize), fields.add(1) as u64, NUMBER);
            assert_eq!(satb_logged_for_tests(), vec![child_bits, child_bits]);
            satb_log_range(fields, 2);
            assert_eq!(
                satb_logged_for_tests().len(),
                4,
                "a range logs each pointer word"
            );
        }
        // The cycle's end closes and empties the log.
        assert!(!satb_marking());
        assert!(satb_logged_for_tests().is_empty());
    }
}

/// The marking byte is process-wide: a store on a thread that marks nothing
/// must log nothing, or its next mark starts from a word that a minor has made
/// stale since.
#[test]
fn a_store_logs_nothing_while_only_another_thread_marks() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    let valid_ptrs = ValidPointerSet::new();
    let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
    std::thread::spawn(|| unsafe {
        let (parent, fields) = alloc_old_test_object(1);
        let (child, _) = alloc_old_test_object(0);
        fields.write(ptr_bits(child as usize));
        assert!(satb_marking(), "premise: the other thread marks");
        runtime_store_jsvalue_slot(parent as usize, fields as usize, 0, NUMBER);
        assert!(satb_logged_for_tests().is_empty());
    })
    .join()
    .unwrap();
}

#[test]
fn a_minor_trace_does_not_open_the_log() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    let valid_ptrs = ValidPointerSet::new();
    incremental_mark_barrier_enable(&valid_ptrs, /* minor_only = */ true);
    assert!(!satb_marking());
    incremental_mark_barrier_disable();
}

/// Old objects: `a` (rooted) holds `y`; a chain of `CHAIN` objects (rooted at
/// its head) ends in `b`, which holds `x`. The mark traces `a` long before it
/// reaches `b`. In that window `x` moves from `b` (unscanned) to `a`
/// (scanned): the store into `a` takes no barrier (the insertion half that
/// SATB retires), the store over `b`'s slot takes the compiled barrier before
/// it. Returns whether `x` is marked when the sweep starts, and the
/// marked→unmarked edges the mark verifier finds from `a`.
fn rewire_during_mark(sabotaged: bool) -> (bool, usize) {
    std::thread::spawn(move || unsafe {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        const CHAIN: usize = 64;
        let (x, _) = alloc_old_test_object(0);
        let (y, _) = alloc_old_test_object(0);
        let (b, b_fields) = alloc_old_test_object(1);
        b_fields.write(ptr_bits(x as usize));
        let mut next = ptr_bits(b as usize);
        for _ in 0..CHAIN {
            let (c, c_fields) = alloc_old_test_object(1);
            c_fields.write(next);
            next = ptr_bits(c as usize);
        }
        let chain_root = Box::into_raw(Box::new(next));
        let (a, a_fields) = alloc_old_test_object(2);
        a_fields.write(ptr_bits(y as usize));
        a_fields.add(1).write(NUMBER);
        let a_root = Box::into_raw(Box::new(ptr_bits(a as usize)));
        js_gc_register_global_root(chain_root as i64);
        js_gc_register_global_root(a_root as i64);

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        let mut window = false;
        for _ in 0..100_000 {
            if is_marked(y as usize) && !is_marked(b as usize) {
                window = true;
                break;
            }
            if state.phase() != GcCyclePhase::RootScan
                && state.phase() != GcCyclePhase::MarkPropagation
                && state.phase() != GcCyclePhase::BuildValidPointerSet
            {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert!(window, "premise: `a` is traced while `b` is still white");
        assert!(!is_marked(x as usize), "premise: `x` is white");
        assert!(satb_marking());

        SATB_LOG_SABOTAGED.with(|s| s.set(sabotaged));
        // x moves into the scanned holder: a raw store, no barrier.
        a_fields.add(1).write(ptr_bits(x as usize));
        // ... and its unscanned path is cut: barrier first, then the store.
        js_write_barrier_slot(ptr_bits(b as usize), b_fields as u64, NUMBER);
        b_fields.write(NUMBER);
        SATB_LOG_SABOTAGED.with(|s| s.set(false));

        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep);
        let kept = is_marked(x as usize);
        let mut stats = crate::gc::verify::MarkInvariantVerifyStats::default();
        crate::gc::verify::verify_marked_object_child_marks(
            &mut stats,
            header_from_user_ptr(a as *const u8),
        );
        // Do not leave a dangling edge for the sweep in the sabotaged twin.
        a_fields.add(1).write(NUMBER);
        let _ = state.run_to_completion();
        drop(Box::from_raw(chain_root));
        drop(Box::from_raw(a_root));
        (kept, stats.missing_edges)
    })
    .join()
    .expect("satb fixture thread must not panic")
}

#[test]
fn an_object_moved_from_an_unscanned_to_a_scanned_slot_survives_the_mark() {
    let (kept, missing) = rewire_during_mark(false);
    assert!(kept, "the SATB log must keep the moved object");
    assert_eq!(missing, 0);
}

#[test]
fn sabotaged_log_loses_the_moved_object_and_the_mark_verifier_sees_it() {
    let (kept, missing) = rewire_during_mark(true);
    assert!(
        !kept,
        "with the log dropped nothing else keeps the moved object"
    );
    assert!(
        missing > 0,
        "PERRY_GC_VERIFY_MARK's probe must report the edge"
    );
}

/// Weak storage grown during a cycle: the fresh storage is born above TAMS
/// (implicitly marked, never traced), so the ephemeron pass reaches it only
/// through the store barrier's discovery. A dead key copied into it must be
/// cleared by WeakProcessing; with the discovery sabotaged it stays behind.
fn weak_grow_during_mark(sabotaged: bool) -> bool {
    std::thread::spawn(move || unsafe {
        use crate::gc::ephemeron::EPHEMERON_DISCOVER_SABOTAGED;
        const TRUE_BITS: u64 = 0x7FFC_0000_0000_0004;
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        let map = crate::weakref::js_weakmap_new();
        let map_f = f64::from_bits(ptr_bits(map as usize));
        let map_root = Box::into_raw(Box::new(ptr_bits(map as usize)));
        js_gc_register_global_root(map_root as i64);
        let mut keys = Vec::new();
        for _ in 0..64 {
            let (k, _) = alloc_old_test_object(0);
            let bits = ptr_bits(k as usize);
            js_gc_register_global_root(Box::into_raw(Box::new(bits)) as i64);
            keys.push(bits);
        }
        // The dead key and its value: unrooted, reachable only via the map.
        let (dead, _) = alloc_old_test_object(0);
        let (dead_value, _) = alloc_old_test_object(0);
        let dead_f = f64::from_bits(ptr_bits(dead as usize));
        let _ = crate::weakref::js_weakmap_set(
            map_f,
            dead_f,
            f64::from_bits(ptr_bits(dead_value as usize)),
        );
        let _ =
            crate::weakref::js_weakmap_set(map_f, f64::from_bits(keys[0]), f64::from_bits(NUMBER));

        let mut state = GcCycleState::new_full(trace_snapshot());
        state.set_progress_kind(GcProgressKind::NormalIncremental);
        state.step(GcWorkBudget::bounded(1));
        assert!(
            satb_marking(),
            "premise: the first step takes the snapshot, the cycle marks"
        );

        let before = crate::weakref::storage::owned_storage(map);
        EPHEMERON_DISCOVER_SABOTAGED.with(|s| s.set(sabotaged));
        let mut grown = false;
        for k in &keys[1..] {
            let _ =
                crate::weakref::js_weakmap_set(map_f, f64::from_bits(*k), f64::from_bits(NUMBER));
            if crate::weakref::storage::owned_storage(map) != before {
                grown = true;
                break;
            }
        }
        EPHEMERON_DISCOVER_SABOTAGED.with(|s| s.set(false));
        assert!(grown, "premise: the storage grows during the mark");
        assert!(!is_marked(dead as usize), "premise: the dead key is white");

        for _ in 0..100_000 {
            if state.phase() == GcCyclePhase::Sweep {
                break;
            }
            state.step(GcWorkBudget::bounded(1));
        }
        assert_eq!(state.phase(), GcCyclePhase::Sweep);
        assert!(!is_marked(dead as usize), "nothing keeps the dead key");
        let cleared = crate::weakref::js_weakmap_has(map_f, dead_f).to_bits() != TRUE_BITS;
        assert_eq!(
            crate::weakref::js_weakmap_has(map_f, f64::from_bits(keys[0])).to_bits(),
            TRUE_BITS,
            "live entries stay"
        );
        if !cleared {
            // Do not leave a dangling pair for the sweep in the sabotaged twin.
            let _ = crate::weakref::js_weakmap_delete(map_f, dead_f);
        }
        let _ = state.run_to_completion();
        drop(Box::from_raw(map_root));
        cleared
    })
    .join()
    .expect("weak growth fixture thread must not panic")
}

#[test]
fn weak_storage_grown_during_mark_reaches_the_ephemeron_pass() {
    assert!(
        weak_grow_during_mark(false),
        "the dead key's pair must be cleared"
    );
}

#[test]
fn sabotaged_discovery_leaves_the_dead_pair_in_grown_storage() {
    assert!(
        !weak_grow_during_mark(true),
        "without discovery the grown table is never processed"
    );
}

/// The strict element store's number lane admits a tag-scanned (UNKNOWN
/// layout) array, whose slot may hold a pointer: a number over it drops that
/// pointer, so the lane logs it before the write.
#[test]
fn a_strict_number_store_over_a_pointer_element_logs_the_dropped_word() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let (child, _) = alloc_old_test_object(0);
        let child_bits = ptr_bits(child as usize);
        let mut arr = crate::array::js_array_alloc(4);
        arr = crate::array::js_array_push_f64(arr, 1.0);
        arr = crate::array::js_array_push_f64(arr, f64::from_bits(child_bits));
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        assert!(
            crate::array::test_strict_dense_number_store(arr, 1, 42.0),
            "the lane admits the pointer slot"
        );
        assert_eq!(crate::array::js_array_get_f64(arr, 1), 42.0);
        assert_eq!(satb_logged_for_tests(), vec![child_bits]);
    }
}

/// The array of `[...a]` is born over memory that no one cleared. What an
/// earlier object left there is no dropped edge, and may point to freed memory.
#[test]
fn a_spread_birth_does_not_log_what_its_memory_held() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    unsafe {
        let mut source = crate::array::js_array_alloc(3);
        for value in [1.0, 2.0, 3.0] {
            source = crate::array::js_array_push_f64(source, value);
        }
        let source = f64::from_bits(ptr_bits(source as usize));
        let first = crate::array::js_array_clone_for_spread(source) as *mut u8;
        let size = (*header_from_user_ptr(first)).size as usize;
        let next = first.add(size);
        let (stale, _) = alloc_old_test_object(0);
        let slots = next.sub(GC_HEADER_SIZE).cast::<u64>();
        for i in 0..size / 8 {
            slots.add(i).write(ptr_bits(stale as usize));
        }
        let valid_ptrs = ValidPointerSet::new();
        let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        let born = crate::array::js_array_clone_for_spread(source);
        assert_eq!(born as *mut u8, next, "premise: born over the stale words");
        assert_eq!(crate::array::js_array_get_f64(born, 2), 3.0);
        assert!(satb_logged_for_tests().is_empty());
    }
}

/// A class identity word names its prototype holder; a full mark reaches the
/// holder through it only when it traces a carrier. Replacing the word
/// (`write_identity_word`) or forgetting it (`clear_class_identity_word`)
/// while the mark is open logs the holder it drops.
#[test]
fn replacing_or_clearing_a_class_identity_word_logs_the_old_holder() {
    let _guard = GcTestIsolationGuard::new();
    incremental_mark_barrier_disable();
    let class_id = 4093u32;
    let proto_id = crate::object::shapes::PROTO_ID_CLASS | u64::from(class_id);
    unsafe {
        let (a, _) = alloc_old_test_object(0);
        let (b, _) = alloc_old_test_object(0);
        let (a, b) = (ptr_bits(a as usize), ptr_bits(b as usize));
        crate::object::shapes::write_identity_word(proto_id, a);
        assert_eq!(
            crate::object::shapes::identity_word_slot(proto_id).map(|s| *s),
            Some(a),
            "fixture: the word names the first holder"
        );
        let valid_ptrs = ValidPointerSet::new();
        {
            let _marking = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
            crate::object::shapes::write_identity_word(proto_id, b);
            assert_eq!(
                satb_logged_for_tests(),
                vec![a],
                "replacement logs the old holder"
            );
            crate::object::clear_class_identity_word(class_id);
            assert_eq!(
                satb_logged_for_tests(),
                vec![a, b],
                "clearing logs the holder"
            );
        }
        crate::object::shapes::write_identity_word(proto_id, 0);
    }
}
