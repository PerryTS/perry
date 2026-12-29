use super::*;

unsafe fn owned_small(input: &[u8]) -> *mut crate::json_tape::LazyArrayHeader {
    let text = crate::js_string_from_bytes(input.as_ptr(), input.len() as u32);
    let mut entries = crate::json_tape::build_tape(input).unwrap().entries;
    // Exercise the ownership branch with a movable, nursery-sized blob.
    entries.reserve(100_000);
    let length = crate::json_tape::count_array_length(&entries, 0);
    let header = crate::json_tape::alloc_lazy_array_from_scratch(&mut entries, 0, length, text);
    assert_eq!(entries.capacity(), 0, "the source must relinquish storage");
    header
}

#[test]
fn json_lazy_growth_resolves_each_cached_array_consumer() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    for width in [0, 1, 2, 8, 17] {
        for consumer in 0..4 {
            let source = format!(
                "[{}]",
                (0..width)
                    .map(|n| n.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            );
            unsafe {
                let lazy = owned_small(source.as_bytes());
                let original = crate::json_tape::force_materialize_lazy(lazy);
                let mut grown = original;
                for index in width..70 {
                    grown =
                        crate::array::js_array_push(grown, crate::JSValue::number(index as f64));
                }
                assert_ne!(grown, original, "exercise a real growth forwarding chain");
                assert_eq!(lazy.cast(), original, "materialization is in place");
                match consumer {
                    0 => assert_eq!(crate::array::js_array_length(lazy.cast()), 70),
                    1 => assert_eq!(crate::json_tape::lazy_get(lazy, 69).as_number(), 69.0),
                    2 => assert_eq!(crate::json_tape::force_materialize_lazy(lazy), grown),
                    _ => {
                        let output = crate::json::js_json_stringify(
                            f64::from_bits(ptr_bits(lazy as usize)),
                            0,
                        );
                        let bytes = std::slice::from_raw_parts(
                            crate::string::string_data(output),
                            (*output).byte_len as usize,
                        );
                        assert_eq!(
                            serde_json::from_slice::<Vec<u32>>(bytes).unwrap(),
                            (0..70).collect::<Vec<_>>()
                        );
                    }
                }
                assert_eq!(crate::array::clean_arr_ptr_mut(lazy.cast()), grown);
                assert_eq!(crate::array::js_array_length(lazy.cast()), 70);
            }
        }
    }
}

#[test]
fn json_lazy_growth_preserves_holes_and_repeated_mutation_through_owner() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    unsafe {
        let lazy = owned_small(b"[0,1]");
        for index in 2..70 {
            // Always pass the original wrapper, ignoring the returned head.
            crate::array::js_array_push(lazy.cast(), crate::JSValue::number(index as f64));
            assert_eq!(
                crate::json_tape::lazy_get(lazy, index).as_number(),
                index as f64
            );
        }
        let length = crate::js_string_from_bytes(b"length".as_ptr(), 6);
        let receiver = f64::from_bits(ptr_bits(lazy as usize));
        let key = f64::from_bits(string_bits(length as usize));
        crate::value::js_dyn_index_set_strict(receiver, key, 2.0, 1);
        crate::value::js_dyn_index_set_strict(receiver, key, 6.0, 1);
        assert_eq!(crate::array::js_array_length(lazy.cast()), 6);
        for index in 2..6 {
            assert_eq!(
                crate::json_tape::lazy_get(lazy, index).bits(),
                crate::JSValue::undefined().bits()
            );
        }
        crate::value::js_dyn_index_set_strict(receiver, 5.0, 42.0, 1);
        assert_eq!(crate::json_tape::lazy_get(lazy, 5).as_number(), 42.0);
        let output = crate::json::js_json_stringify(receiver, 0);
        let bytes = std::slice::from_raw_parts(
            crate::string::string_data(output),
            (*output).byte_len as usize,
        );
        assert_eq!(bytes, b"[0,1,null,null,null,42]");
    }
}

#[test]
fn json_lazy_growth_owner_alone_retains_forwarded_array_and_children_across_minor() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    unsafe {
        let owner = scope.root_raw_mut_ptr(owned_small(br#"["heap child survives growth"]"#));
        let (grown, old_child) =
            owner.with_mut_ptr(|lazy: *mut crate::json_tape::LazyArrayHeader| {
                let original = crate::json_tape::force_materialize_lazy(lazy);
                let mut grown = original;
                for index in 1..70 {
                    grown =
                        crate::array::js_array_push(grown, crate::JSValue::number(index as f64));
                }
                assert!(
 crate::gc::kept_in_place(original, grown),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
                let old_child = crate::array::js_array_get(grown, 0).bits();
                assert_eq!(lazy.cast(), original, "materialization is in place");
                (grown, old_child)
            });
        let before = gc_collection_count();
        let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
        assert!(gc_collection_count() > before);
        owner.with_mut_ptr(|lazy: *mut crate::json_tape::LazyArrayHeader| {
            let moved = crate::json_tape::force_materialize_lazy(lazy);
            assert!(
 crate::gc::kept_in_place(moved, grown),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
            let child = crate::json_tape::lazy_get(lazy, 0);
            assert!(
 crate::gc::kept_in_place(child.bits(), old_child),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
            let text = child.as_string_ptr();
            assert_eq!(
                std::slice::from_raw_parts(
                    crate::string::string_data(text),
                    (*text).byte_len as usize,
                ),
                b"heap child survives growth"
            );
            assert_eq!(crate::array::js_array_length(lazy.cast()), 70);
            assert_eq!(crate::json_tape::lazy_get(lazy, 69).as_number(), 69.0);
        });
    }
}

#[test]
fn json_owned_tape_transfers_exact_storage_and_releases_after_materialization() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let source = format!("[1,{}7]", "0,".repeat(99_998));
    let text = crate::js_string_from_bytes(source.as_ptr(), source.len() as u32);
    let tape = crate::json_tape::build_tape(source.as_bytes()).unwrap();
    let mut entries = tape.entries.into_boxed_slice().into_vec();
    let original = entries.as_ptr();
    let bytes = entries.len() * std::mem::size_of::<crate::json_tape::TapeEntry>();
    assert!(bytes > 1024 * 1024);
    assert_eq!(entries.len(), entries.capacity());
    let before = crate::json_tape_store::registered_bytes();
    let length = crate::json_tape::count_array_length(&entries, 0);
    let lazy =
        unsafe { crate::json_tape::alloc_lazy_array_from_scratch(&mut entries, 0, length, text) };
    assert_eq!(entries.capacity(), 0);
    assert_eq!(unsafe { (*lazy).tape.cast_const() }, original);
    assert_eq!(crate::json_tape_store::registered_bytes(), before + bytes);
    assert!(crate::arena::pointer_in_old_gen(lazy as usize));
    let array = unsafe { crate::json_tape::force_materialize_lazy(lazy) };
    assert_eq!(unsafe { (*array).length }, 100_000);
    assert_eq!(
        crate::array::js_array_get(array, 0).bits(),
        crate::JSValue::number(1.0).bits()
    );
    assert_eq!(
        crate::array::js_array_get(array, 99_999).bits(),
        crate::JSValue::number(7.0).bits()
    );
    assert!(unsafe { !crate::json_tape::is_lazy_array(lazy) });
    assert_eq!(crate::json_tape_store::registered_bytes(), before);
}

#[test]
fn json_small_tape_keeps_reusable_storage_and_copies_its_result() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let source = b"[1,2,3]";
    let text = crate::js_string_from_bytes(source.as_ptr(), source.len() as u32);
    let mut entries = crate::json_tape::build_tape(source).unwrap().entries;
    let original = entries.as_ptr();
    let capacity = entries.capacity();
    let before = crate::json_tape_store::registered_bytes();
    let lazy = unsafe { crate::json_tape::alloc_lazy_array_from_scratch(&mut entries, 0, 3, text) };
    assert_eq!(entries.capacity(), capacity);
    assert_eq!(entries.as_ptr(), original);
    assert_ne!(unsafe { (*lazy).tape.cast_const() }, original);
    let array = unsafe { crate::json_tape::force_materialize_lazy(lazy) };
    assert_eq!(unsafe { (*array).length }, 3);
    assert_eq!(crate::json_tape_store::registered_bytes(), before);
}

#[test]
fn json_owned_tape_roots_its_blob_through_copied_minor_during_construction() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    let source = br#"["owned-alpha-long","owned-beta-long"]"#;
    let text = crate::js_string_from_bytes(source.as_ptr(), source.len() as u32);
    let mut entries = crate::json_tape::build_tape(source).unwrap().entries;
    entries.reserve(100_000);
    let bytes = entries.len() * std::mem::size_of::<crate::json_tape::TapeEntry>();
    let before_bytes = crate::json_tape_store::registered_bytes();
    let before_gc = gc_collection_count();
    let hook =
        JsonTapeSafepointHookGuard::new(crate::json_tape::JsonTapeSafepoint::LazyArrayRooted);
    let lazy = unsafe { crate::json_tape::alloc_lazy_array_from_scratch(&mut entries, 0, 2, text) };
    assert_eq!(entries.capacity(), 0);
    // The header is movable now, so the collection this hook fires inside
    // relocates it: the hook saw the pre-move address and `alloc_lazy_array`
    // returns the refreshed one, read back through its own rooted handle.
    assert!(
        crate::gc::kept_in_place(hook.fired_ptr(), lazy as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { (*lazy).magic },
        crate::json_tape::LAZY_ARRAY_MAGIC,
        "…and the returned address must be the live header"
    );
    assert!(gc_collection_count() > before_gc);
    assert!(
        crate::gc::kept_in_place(unsafe { (*lazy).blob_str }, text),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(
        unsafe { crate::json_tape::LazyArrayHeader::blob_bytes(lazy) },
        source
    );
    assert_eq!(
        crate::json_tape_store::registered_bytes(),
        before_bytes + bytes
    );
    let array = unsafe { crate::json_tape::force_materialize_lazy(lazy) };
    assert_eq!(unsafe { (*array).length }, 2);
    assert_eq!(crate::json_tape_store::registered_bytes(), before_bytes);
}

#[test]
fn json_owned_tapes_remain_independent_and_release_only_dead_owners() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let before = crate::json_tape_store::registered_bytes();
    // Both owners are movable and nursery-resident now, so a raw header read
    // after any collection has to come back through a root. This test's roots
    // are the shadow slots, which the collector rewrites — so re-read them
    // rather than keeping the addresses `owned_small` returned.
    let slot = |i: u32| -> *mut crate::json_tape::LazyArrayHeader {
        (js_shadow_slot_get(i) & 0x0000_FFFF_FFFF_FFFF) as *mut crate::json_tape::LazyArrayHeader
    };
    let first = unsafe { owned_small(b"[1,2,3]") };
    js_shadow_slot_set(0, ptr_bits(first as usize));
    let first_bytes = crate::json_tape_store::registered_bytes() - before;
    let second = unsafe { owned_small(b"[4,5,6,7]") };
    js_shadow_slot_set(1, ptr_bits(second as usize));
    let both = crate::json_tape_store::registered_bytes();
    let (first, second) = (slot(0), slot(1));
    assert_ne!(unsafe { (*first).tape }, unsafe { (*second).tape });
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(crate::json_tape_store::registered_bytes(), both);
    assert_eq!(
        unsafe { crate::json_tape::LazyArrayHeader::blob_bytes(slot(0)) },
        b"[1,2,3]"
    );
    assert_eq!(
        unsafe { crate::json_tape::LazyArrayHeader::blob_bytes(slot(1)) },
        b"[4,5,6,7]"
    );
    js_shadow_slot_set(0, crate::JSValue::undefined().bits());
    // These owners are nursery-resident now, and nursery reclamation belongs to
    // a minor: `finalize_dead_copied_minor_from_space_lazy_tapes` is what gives
    // a dead owner's tape back, the way Map/Set/Error/RegExp give theirs back.
    // A full mark-sweep alone leaves the mark bits of a nursery object to the
    // minor, so it neither clears them nor reclaims here — asserting on a full
    // sweep would be asserting against the wrong pass.
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let _ = gc_collect_minor_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(
        crate::json_tape_store::registered_bytes(),
        both - first_bytes,
        "a dead nursery owner must give its tape back on a minor"
    );
    let array = unsafe { crate::json_tape::force_materialize_lazy(slot(1)) };
    assert_eq!(unsafe { (*array).length }, 4);
    assert_eq!(crate::json_tape_store::registered_bytes(), before);
}

#[test]
fn json_owned_tapes_release_through_thread_teardown_once() {
    std::thread::spawn(|| {
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        assert_eq!(crate::json_tape_store::registered_bytes(), 0);
        let _first = unsafe { owned_small(b"[1,2]") };
        let _second = unsafe { owned_small(b"[3,4,5]") };
        assert!(crate::json_tape_store::registered_bytes() > 0);
        crate::gc::js_gc_release_current_thread_collection_side_allocations();
        assert_eq!(crate::json_tape_store::registered_bytes(), 0);
        crate::gc::js_gc_release_current_thread_collection_side_allocations();
        assert_eq!(crate::json_tape_store::registered_bytes(), 0);
    })
    .join()
    .unwrap();
}

#[test]
fn json_lazy_numeric_assignment_materializes_and_stores() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    for strict in [0, 1] {
        let tape_bytes_before = crate::json_tape_store::registered_bytes();
        let lazy = unsafe { owned_small(b"[1,2,3]") };
        assert!(crate::json_tape_store::registered_bytes() > tape_bytes_before);
        let result = crate::value::js_dyn_index_set_strict(
            f64::from_bits(ptr_bits(lazy as usize)),
            1.0,
            42.0,
            strict,
        );
        assert_eq!(result, 42.0);
        let array = crate::array::clean_arr_ptr_mut(lazy.cast());
        assert!(!array.is_null());
        assert_eq!(
            crate::array::js_array_get(array, 1).bits(),
            crate::JSValue::number(42.0).bits()
        );
        // The store materialized the lazy array in place (no growth for an
        // in-range index) and released its tape at the flip.
        assert_eq!(array as usize, lazy as usize, "materialization is in place");
        assert!(unsafe { !crate::json_tape::is_lazy_array(lazy) });
        assert_eq!(
            crate::json_tape_store::registered_bytes(),
            tape_bytes_before,
            "the flip releases the tape"
        );
    }
}

#[test]
fn json_lazy_assignment_updates_length_through_the_original_alias() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let lazy = unsafe { owned_small(b"[1,2,3]") };
    let receiver = f64::from_bits(ptr_bits(lazy as usize));
    crate::value::js_dyn_index_set_strict(receiver, 5.0, 42.0, 1);
    // The out-of-range store materialized the lazy array in place and then
    // grew it; the original address is the array's growth alias, which every
    // array reader follows (its own length word is no longer the length).
    assert!(unsafe { !crate::json_tape::is_lazy_array(lazy) });
    assert_eq!(crate::array::js_array_length(lazy.cast()), 6);
    assert_eq!(
        unsafe { (*crate::array::clean_arr_ptr_mut(lazy.cast())).length },
        6
    );
    let length = crate::js_string_from_bytes(b"length".as_ptr(), 6);
    crate::value::js_dyn_index_set_strict(
        receiver,
        f64::from_bits(string_bits(length as usize)),
        2.0,
        1,
    );
    assert_eq!(crate::array::js_array_length(lazy.cast()), 2);
    assert!(unsafe { !crate::json_tape::is_lazy_array(lazy) });
}

#[test]
fn json_lazy_assignment_roots_heap_key_and_value_during_materialization() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();
    let lazy = unsafe { owned_small(b"[1,2,3]") };
    // The header is movable now, and this test forces an evacuation through
    // `js_dyn_index_set_strict`. Root it: reading the materialized array off
    // the pre-collection address afterwards reads poisoned from-space and
    // faults on the `0xDEADBEEFBAADF0DE` fill.
    let lazy_scope = RuntimeHandleScope::new();
    let lazy_handle = lazy_scope.root_raw_mut_ptr(lazy);
    let key = crate::js_string_from_bytes(b"1".as_ptr(), 1);
    let bytes = b"owned mutation value survives movement";
    let stored = crate::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    let before = gc_collection_count();
    let hook =
        JsonTapeSafepointHookGuard::new(crate::json_tape::JsonTapeSafepoint::ForceLazyArrayRooted);
    let result = crate::value::js_dyn_index_set_strict(
        f64::from_bits(ptr_bits(lazy as usize)),
        f64::from_bits(string_bits(key as usize)),
        f64::from_bits(string_bits(stored as usize)),
        1,
    );
    hook.fired_ptr();
    assert!(gc_collection_count() > before);
    assert!(
        crate::gc::kept_in_place(result.to_bits(), string_bits(stored as usize)),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    // The header may have moved during the collection above, so read the
    // materialized backing through the handle's scope rather than pinning a
    // raw pointer across it (#7341).
    let array = lazy_handle.with_mut_ptr(|lazy: *mut crate::json_tape::LazyArrayHeader| {
        crate::array::clean_arr_ptr_mut(lazy.cast())
    });
    assert!(!array.is_null());
    let actual = crate::array::js_array_get(array, 1);
    assert_eq!(actual.bits(), result.to_bits());
    assert_eq!(
        unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(actual.as_string_ptr()),
                bytes.len(),
            )
        },
        bytes
    );
}
