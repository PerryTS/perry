//! The birth of an array from a spread, a slice or a concat reads its operands
//! after the collection that its own allocation runs, and its elements are
//! followed by the collections after it.
use super::*;
use crate::array::{ArrayHeader, js_array_alloc, js_array_push_f64};

fn words(array: *const ArrayHeader) -> Vec<u64> {
    unsafe {
        let elements = crate::array::array_elements_ptr(array) as *const u64;
        (0..(*array).length as usize)
            .map(|i| *elements.add(i))
            .collect()
    }
}

/// An array of 100 numbers and two strings, which nothing else holds.
fn mixed_source() -> *mut ArrayHeader {
    let mut array = js_array_alloc(102);
    for i in 0..100 {
        array = js_array_push_f64(array, f64::from(i));
    }
    for _ in 0..2 {
        let child = f64::from_bits(string_bits(young_leaf()));
        array = js_array_push_f64(array, child);
    }
    array
}

type Copy = fn(source: *mut ArrayHeader, empty: *mut ArrayHeader) -> *mut ArrayHeader;

/// Every way to copy a whole array, by name.
const COPIES: [(&str, Copy); 4] = [
    ("spread", |source, _| {
        crate::array::js_array_clone_for_spread(f64::from_bits(ptr_bits(source as usize)))
    }),
    ("slice", |source, _| {
        crate::array::js_array_slice(source, 0, i32::MAX)
    }),
    ("concat of the receiver", |source, _| {
        crate::array::js_array_concat_variadic(source, std::ptr::null(), 0)
    }),
    ("concat of an argument", |source, empty| {
        let argument = f64::from_bits(ptr_bits(source as usize));
        crate::array::js_array_concat_variadic(empty, &argument, 1)
    }),
];

#[test]
fn a_birth_that_collects_reads_its_source_after_the_collection() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::gc::testing::poison();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    for (name, copy) in &COPIES {
        let source = mixed_source();
        let before = words(source);
        js_shadow_slot_set(0, ptr_bits(source as usize));
        let empty = js_array_alloc(0);
        force_next_general_arena_alloc_slow();
        arm_birth_collection(&triggers);
        let born = copy(source, empty);
        let kept = (js_shadow_slot_get(0) & POINTER_MASK) as *const ArrayHeader;
        assert!(
            crate::gc::kept_in_place(kept, source as *const _),
            "{name}: the birth must collect, and the source must stay"
        );
        let after = words(kept);
        assert!(
            crate::gc::kept_in_place(&after[100..], &before[100..]),
            "{name}: the strings must stay too"
        );
        assert_eq!(after[..100], before[..100], "{name}");
        assert_eq!(words(born), after, "{name}");
    }
}

/// `count` young arrays that hold their index, which nothing else holds.
fn young_arrays(count: u32) -> *mut ArrayHeader {
    let mut array = js_array_alloc(count);
    for i in 0..count {
        let child = js_array_push_f64(js_array_alloc(1), f64::from(i));
        array = js_array_push_f64(array, f64::from_bits(ptr_bits(child as usize)));
    }
    array
}

fn assert_holds_its_arrays(array: *const ArrayHeader, count: u32, when: &str) {
    for (i, word) in words(array).into_iter().enumerate() {
        let child = (word & POINTER_MASK) as usize;
        assert!(
            crate::gc::cell_generation(child).is_some(),
            "{when}: element {i} is no live object"
        );
        let held = crate::array::js_array_get_f64(child as *const ArrayHeader, 0);
        assert_eq!(held, i as f64, "{when}");
    }
    assert_eq!(words(array).len(), count as usize, "{when}");
}

/// The copy is too large for the nursery blocks, so its birth takes the rooted
/// path; its elements are young and only the copy holds them.
#[test]
fn a_large_copy_keeps_its_young_elements_through_minors_and_a_full() {
    const COUNT: u32 = 20_000;
    for (name, copy) in &COPIES {
        let _guard = CopyingNurseryTestGuard::new(1);
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        register_runtime_handle_root_scanner_for_tests();
        let born = copy(young_arrays(COUNT), js_array_alloc(0));
        let address = born as usize;
        assert!(crate::arena::is_large_storage(address), "{name}");
        // The header the barrier reads and the generation by address agree.
        let old = crate::arena::pointer_in_old_gen(address);
        assert_eq!(
            unsafe { newborn_parent_needs_barrier(address) },
            old,
            "{name}"
        );
        js_shadow_slot_set(0, ptr_bits(address));
        let first = words(born)[0];
        for minor in ["the first minor", "the second minor"] {
            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert_young_collection(&trace);
            assert_holds_its_arrays(born, COUNT, &format!("{name}, {minor}"));
        }
        assert!(
            crate::gc::kept_in_place(words(born)[0], first),
            "{name}: the minors must reach the elements"
        );
        assert!(crate::arena::pointer_in_old_gen(address), "{name}");
        let _ = gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot {
            kind: GcTriggerKind::Direct,
            steps_before: Some(GcStepSnapshot::current()),
        });
        assert_holds_its_arrays(born, COUNT, &format!("{name}, the full"));
    }
}

/// An array of `JSON.parse` is built when `slice` or `concat` reads it. The
/// collection inside that must keep the other sources.
#[test]
fn a_copy_reads_its_sources_after_an_unbuilt_one_is_built() {
    let _guard = CopyingNurseryTestGuard::new(3);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::gc::testing::poison();
    register_runtime_handle_root_scanner_for_tests();
    let unbuilt = || {
        let input = b"[0.5,1.5,2.5,3.5]";
        let text = crate::string::js_string_from_bytes(input.as_ptr(), input.len() as u32);
        let array = crate::json_tape::with_built_tape(input, |tape| unsafe {
            crate::json_tape::alloc_lazy_array(tape, 0, 4, text)
        });
        f64::from_bits(ptr_bits(array.expect("valid JSON") as usize))
    };
    let numbers = [0.5f64, 1.5, 2.5, 3.5].map(f64::to_bits);
    // The place of the unbuilt array: the receiver, the first or last argument.
    for place in 0..3 {
        let mut sources = [0.0; 3];
        for (i, source) in sources.iter_mut().enumerate() {
            *source = if i == place {
                unbuilt()
            } else {
                f64::from_bits(ptr_bits(young_arrays(2) as usize))
            };
            js_shadow_slot_set(i as u32, source.to_bits());
        }
        let hook = JsonTapeSafepointHookGuard::new(
            crate::json_tape::JsonTapeSafepoint::ForceLazyHeaderRooted,
        );
        let recv = (sources[0].to_bits() & POINTER_MASK) as *const ArrayHeader;
        let joined = crate::array::js_array_concat_variadic(recv, sources[1..].as_ptr(), 2);
        hook.fired_ptr();
        let mut expected = Vec::new();
        for i in 0..3 {
            let now = js_shadow_slot_get(i as u32);
            if i == place {
                expected.extend(numbers);
            } else {
                assert!(
                    crate::gc::kept_in_place(now, sources[i].to_bits()),
                    "source {i}: the building must collect, and the source must stay"
                );
                expected.extend(words((now & POINTER_MASK) as *const ArrayHeader));
            }
        }
        assert_eq!(words(joined), expected, "place {place}");
    }
    let source = unbuilt();
    js_shadow_slot_set(0, source.to_bits());
    let hook =
        JsonTapeSafepointHookGuard::new(crate::json_tape::JsonTapeSafepoint::ForceLazyHeaderRooted);
    let part = crate::array::js_array_slice(
        (source.to_bits() & POINTER_MASK) as *const ArrayHeader,
        1,
        3,
    );
    hook.fired_ptr();
    assert_eq!(words(part), numbers[1..3]);
}

/// A concat that cannot copy all sources in one run appends one after the
/// other. Its result is born before the first: with an object among the
/// arguments, with nine of them, and with a hole that a prototype may fill.
#[test]
fn a_concat_source_by_source_reads_them_after_the_birth_of_its_result() {
    let _latch = crate::test_support::ArrayPrototypeLatchGuard::new();
    let _guard = CopyingNurseryTestGuard::new(3);
    let _pacing = crate::gc::policy::force_alloc_point_minor_pacing();
    let _scan = ConservativeScanDisabledGuard::new();
    crate::gc::testing::poison();
    let triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    for (case, count) in [("object", 2), ("nine", 9), ("hole", 1)] {
        crate::object::prototype_chain::test_swap_array_static_proto_recorded(case == "hole");
        let object = crate::object::js_object_alloc(0, 1) as usize;
        js_shadow_slot_set(0, ptr_bits(object));
        let (mut receiver, last) = (young_arrays(2), young_arrays(3));
        if case == "hole" {
            receiver = crate::array::js_array_push_hole(receiver);
        }
        js_shadow_slot_set(1, ptr_bits(receiver as usize));
        js_shadow_slot_set(2, ptr_bits(last as usize));
        let mut args = vec![0.5; count];
        if case == "object" {
            args[0] = f64::from_bits(ptr_bits(object));
        }
        args[count - 1] = f64::from_bits(ptr_bits(last as usize));
        force_next_general_arena_alloc_slow();
        arm_birth_collection(&triggers);
        let joined = crate::array::js_array_concat_variadic(receiver, args.as_ptr(), count as i32);
        let now = |slot| (js_shadow_slot_get(slot) & POINTER_MASK) as *const ArrayHeader;
        assert!(
            crate::gc::kept_in_place(now(1), receiver.cast_const()),
            "{case}: the birth must collect, and the receiver must stay"
        );
        assert!(
            crate::gc::kept_in_place(now(2), last.cast_const()),
            "{case}: the argument must stay"
        );
        let mut expected = words(now(1));
        match case {
            "object" => expected.push(js_shadow_slot_get(0)),
            "nine" => expected.extend([0.5f64.to_bits(); 8]),
            _ => assert_eq!(expected[2], crate::value::TAG_HOLE),
        }
        expected.extend(words(now(2)));
        assert_eq!(words(joined), expected, "{case}");
    }
}
