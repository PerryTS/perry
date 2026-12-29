use super::*;
use crate::closure::ClosureHeader;
use crate::value::JSValue;

extern "C" fn captured_direction(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    // Model generated capture loads: no forwarding lookup can repair a stale
    // closure argument. The getter changes only the relocated capture.
    let direction = unsafe {
        *((closure as *const u8).add(std::mem::size_of::<ClosureHeader>()) as *const f64)
    };
    direction * (a - b)
}

extern "C" fn collecting_getter(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let getter = scope.root_raw_const_ptr(closure);
    gc_collect_minor();
    getter.with_const_ptr(|current| {
        let comparator = crate::closure::js_closure_get_capture_f64(current, 0);
        crate::closure::js_closure_set_capture_f64(
            (comparator.to_bits() & crate::value::POINTER_MASK) as *mut ClosureHeader,
            0,
            1.0,
        );
    });
    3.0
}

extern "C" fn accept_sorted_value(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

extern "C" fn collecting_index_setter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    gc_collect_minor();
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[test]
fn indexed_accessor_set_returns_the_relocated_receiver() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    for strict in [false, true] {
        let scope = RuntimeHandleScope::new();
        let receiver = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(3));
        let setter = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(collecting_index_setter, 1),
            0,
        ));
        let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        let set_key = crate::js_string_from_bytes(b"set".as_ptr(), 3);
        descriptor.with_mut_ptr(|desc| {
            setter.with_const_ptr(|function: *const ClosureHeader| {
                crate::object::js_object_set_field_by_name(
                    desc,
                    set_key,
                    f64::from_bits(ptr_bits(function as usize)),
                );
            });
        });
        let index_key = crate::js_string_from_bytes(b"0".as_ptr(), 1);
        descriptor.with_const_ptr(|desc: *const u8| {
            receiver.with_const_ptr(|arr: *const crate::array::ArrayHeader| {
                crate::object::js_object_define_property(
                    f64::from_bits(ptr_bits(arr as usize)),
                    f64::from_bits(string_bits(index_key as usize)),
                    f64::from_bits(ptr_bits(desc as usize)),
                );
            });
        });
        let before = receiver.with_const_ptr(|arr: *const crate::array::ArrayHeader| arr as usize);
        assert!(matches!(
            crate::arena::classify_heap_generation(before),
            crate::arena::HeapGeneration::Nursery
        ));
        let (returned, current) = receiver.across_mut::<crate::array::ArrayHeader, _>(|| {
            receiver.with_mut_ptr(|arr| {
                if strict {
                    crate::array::js_array_set_f64_extend_strict(arr, 0, 42.0)
                } else {
                    crate::array::js_array_set_f64_extend(arr, 0, 42.0)
                }
            })
        });
        assert!(
            crate::gc::kept_in_place(current as usize, before),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        // Compare addresses only: even a bad return must never be dereferenced.
        assert_eq!(
            returned, current,
            "strict={strict}: return must follow the root"
        );
    }
}

#[test]
fn sort_collection_getters_relocate_comparator_and_receiver() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    for real_array in [true, false] {
        let scope = RuntimeHandleScope::new();
        let comparator = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(captured_direction, 2),
            1,
        ));
        comparator.with_mut_ptr(|ptr| crate::closure::js_closure_set_capture_f64(ptr, 0, -1.0));
        let recv = if real_array {
            crate::array::js_array_alloc_with_length(3) as *mut u8
        } else {
            crate::object::js_object_alloc(0, 0) as *mut u8
        };
        let receiver = scope.root_nanbox_u64(ptr_bits(recv as usize));
        for (index, value) in [3.0, 1.0, 2.0].into_iter().enumerate() {
            crate::object::js_object_set_index_polymorphic(
                receiver.get_nanbox_u64() as i64,
                index as f64,
                value,
            );
        }
        let getter = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(collecting_getter, 0),
            1,
        ));
        getter.with_mut_ptr(|getter| {
            comparator.with_const_ptr(|cmp: *const ClosureHeader| {
                crate::closure::js_closure_set_capture_f64(
                    getter,
                    0,
                    f64::from_bits(ptr_bits(cmp as usize)),
                );
            });
        });
        let setter = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(accept_sorted_value, 1),
            0,
        ));
        let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        for (name, function) in [(b"get", &getter), (b"set", &setter)] {
            let key = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            descriptor.with_mut_ptr(|desc| {
                function.with_const_ptr(|func: *const ClosureHeader| {
                    crate::object::js_object_set_field_by_name(
                        desc,
                        key,
                        f64::from_bits(ptr_bits(func as usize)),
                    );
                });
            });
        }
        let name: &[u8] = if real_array { b"0" } else { b"length" };
        let key = crate::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        descriptor.with_const_ptr(|desc: *const u8| {
            crate::object::js_object_define_property(
                receiver.get_nanbox_f64(),
                f64::from_bits(string_bits(key as usize)),
                f64::from_bits(ptr_bits(desc as usize)),
            );
        });
        let before_cmp = comparator.with_const_ptr(|ptr: *const ClosureHeader| ptr as usize);
        let before_recv = receiver.get_nanbox_u64();
        let returned = comparator.with_const_ptr(|cmp| {
            crate::array::js_array_sort_with_comparator(
                (receiver.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut _,
                cmp,
            )
        });
        assert!(
            crate::gc::kept_in_place(
                comparator.with_const_ptr(|p: *const ClosureHeader| p as usize),
                before_cmp
            ),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert!(
            crate::gc::kept_in_place(receiver.get_nanbox_u64(), before_recv),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        assert_eq!(ptr_bits(returned as usize), receiver.get_nanbox_u64());
        for (index, expected) in [(1, 2.0), (2, 3.0)] {
            let actual = crate::object::js_object_get_index_polymorphic(
                receiver.get_nanbox_u64() as i64,
                index as f64,
            );
            assert_eq!(
                actual, expected,
                "receiver kind: real_array={real_array}, index={index}"
            );
        }
    }
}

extern "C" fn collecting_compare(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    gc_collect_minor();
    a - b
}

#[test]
fn to_sorted_returns_the_live_copy_after_a_collecting_comparator() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let source = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(3));
    for (index, value) in [3.0, 1.0, 2.0].into_iter().enumerate() {
        source.with_mut_ptr(|array| crate::array::js_array_set_f64(array, index as u32, value));
    }
    let comparator = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
        crate::fn_info!(collecting_compare, 2),
        0,
    ));
    let before_source =
        source.with_const_ptr(|array: *const crate::array::ArrayHeader| array as usize);
    let returned = source.with_const_ptr(|array| {
        comparator.with_const_ptr(|comparator| {
            crate::array::js_array_to_sorted_with_comparator(array, comparator)
        })
    });
    source.with_const_ptr(|array: *const crate::array::ArrayHeader| {
        assert!(
 crate::gc::kept_in_place(array as usize, before_source),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
        assert!(
 crate::gc::kept_in_place(returned.cast_const(), array),
 "page heap: the value must name the same cell after the call, and a collection must have reached it"
);
    });
    // Validate the returned address before reading its payload. A forwarding
    // stub can make generic reads appear correct while leaking a stale return.
    let header = unsafe {
        crate::value::addr_class::try_read_tracked_gc_header_of_type(
            returned as usize,
            GC_TYPE_ARRAY,
        )
    }
    .expect("toSorted must return a live tracked Array");
    assert_eq!(unsafe { header.as_ref().gc_flags } & GC_FLAG_FORWARDED, 0);
    for (index, expected) in [1.0, 2.0, 3.0].into_iter().enumerate() {
        assert_eq!(
            crate::array::js_array_get_f64(returned, index as u32),
            expected
        );
    }
    for (index, expected) in [3.0, 1.0, 2.0].into_iter().enumerate() {
        source.with_const_ptr(|array| {
            assert_eq!(
                crate::array::js_array_get_f64(array, index as u32),
                expected
            );
        });
    }
}

thread_local! {
    static MOVING_SORT_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Capture 0 is the direction; 0 asks for answers that follow no order at all.
/// The raw capture load reads poison if the sort passes a stale closure.
extern "C" fn moving_number_order(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    let number = |v: f64| match JSValue::from_bits(v.to_bits()) {
        v if v.is_bigint() => crate::bigint::js_bigint_to_f64(v.as_bigint_ptr()),
        _ => v,
    };
    let ordered = captured_direction(closure, this, number(a), number(b));
    let direction = captured_direction(closure, this, 1.0, 0.0);
    assert!([-1.0, 0.0, 1.0].contains(&direction), "stale comparator");
    let call = MOVING_SORT_CALLS.with(|calls| calls.replace(calls.get() + 1));
    if call % 97 == 0 {
        gc_collect_minor();
    }
    if direction == 0.0 {
        return (call.wrapping_mul(2_654_435_761) >> 7) as f64 % 3.0 - 1.0;
    }
    ordered
}

/// Comparator sorts of typed arrays hold plain words across the callback and
/// re-read the comparator and the receiver from their roots. The comparator
/// moves during every sort here, and an answer without any order must neither
/// panic nor lose an element (the std slice sort aborted the program).
#[test]
fn typed_array_sorts_survive_moving_and_inconsistent_comparators() {
    use crate::typedarray::*;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    let read = |ta: *const TypedArrayHeader, len: usize| -> Vec<i64> {
        (0..len as i32)
            .map(|i| {
                let v = js_typed_array_get(ta, i);
                match JSValue::from_bits(v.to_bits()) {
                    b if b.is_bigint() => crate::bigint::js_bigint_to_f64(b.as_bigint_ptr()) as i64,
                    _ => v as i64,
                }
            })
            .collect()
    };
    for kind in [
        KIND_FLOAT64,
        KIND_INT32,
        KIND_UINT8,
        KIND_BIGINT64,
        KIND_BIGUINT64,
    ] {
        for (len, direction, in_place) in [
            (40usize, 1.0, true),
            (2000, -1.0, true),
            (2000, 1.0, false),
            (2000, 0.0, true),
            (2000, 0.0, false),
        ] {
            let what = format!("kind {kind} len {len} direction {direction} in place {in_place}");
            let scope = RuntimeHandleScope::new();
            let comparator = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
                crate::fn_info!(moving_number_order, 2),
                1,
            ));
            comparator
                .with_mut_ptr(|p| crate::closure::js_closure_set_capture_f64(p, 0, direction));
            let source = scope.root_raw_mut_ptr(typed_array_alloc(kind, len as u32));
            let values: Vec<i64> = (0..len as i64).map(|i| i * 7919 % 251).collect();
            source.with_mut_ptr(|ta: *mut TypedArrayHeader| {
                for (i, &v) in values.iter().enumerate() {
                    if kind == KIND_BIGINT64 || kind == KIND_BIGUINT64 {
                        assert!(set_bigint_lane_bits(ta, i as i32, v as u64));
                    } else {
                        js_typed_array_set(ta, i as i32, v as f64);
                    }
                }
            });
            let before = comparator.with_const_ptr(|p: *const ClosureHeader| p as usize);
            let out = comparator.with_const_ptr(|cmp| {
                source.with_mut_ptr(|ta| {
                    if in_place {
                        js_typed_array_sort_with_comparator(ta, cmp)
                    } else {
                        js_typed_array_to_sorted_with_comparator(ta, cmp)
                    }
                })
            });
            let after = comparator.with_const_ptr(|p: *const ClosureHeader| p as usize);
            assert!(
                crate::gc::kept_in_place(after, before),
                "page heap: the value must name the same cell after the call, and a collection must have reached it"
            );
            // The BigInt reads allocate, but no automatic collection can run.
            let mut sorted = read(out, len);
            if in_place {
                assert_eq!(
                    out,
                    source.with_mut_ptr(|ta: *mut TypedArrayHeader| ta),
                    "{what}"
                );
            } else {
                assert_eq!(
                    source.with_const_ptr(|ta| read(ta, len)),
                    values,
                    "{what}: toSorted changed its source"
                );
            }
            let mut expected = values;
            expected.sort_unstable();
            if direction == 0.0 {
                sorted.sort_unstable();
            } else if direction < 0.0 {
                expected.reverse();
            }
            assert_eq!(sorted, expected, "{what}");
        }
    }
}

thread_local! {
    static TAGGED_ARGUMENTS_SEEN: std::cell::Cell<(usize, usize)> = const { std::cell::Cell::new((0, 0)) };
}

/// Counts every argument that is not a plain NaN, collects now and then, and
/// answers without any order.
extern "C" fn nan_only_order(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    let (calls, boxed) = TAGGED_ARGUMENTS_SEEN.with(|seen| seen.get());
    let boxed = boxed + usize::from(!a.is_nan()) + usize::from(!b.is_nan());
    TAGGED_ARGUMENTS_SEEN.with(|seen| seen.set((calls + 1, boxed)));
    if calls % 97 == 0 {
        gc_collect_minor();
    }
    (calls.wrapping_mul(2_654_435_761) >> 7) as f64 % 3.0 - 1.0
}

/// A Float64Array lane can hold the bits of a NaN-boxed pointer or string
/// (written through a BigUint64Array view of the same buffer). The sort keeps
/// plain numbers across the callback, so such a lane must reach the
/// comparator as a NaN, never as a reference the collector would follow.
#[test]
fn float64_sort_passes_tagged_lanes_as_plain_nan() {
    use crate::typedarray::*;
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    register_runtime_handle_root_scanner_for_tests();

    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
    for (len, in_place) in [(65usize, true), (65, false), (300, true), (300, false)] {
        TAGGED_ARGUMENTS_SEEN.with(|seen| seen.set((0, 0)));
        let scope = RuntimeHandleScope::new();
        let comparator = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(nan_only_order, 2),
            0,
        ));
        let source = scope.root_raw_mut_ptr(typed_array_alloc(KIND_FLOAT64, len as u32));
        // Payloads that look like live heap addresses: the comparator's own.
        let payload =
            comparator.with_const_ptr(|p: *const ClosureHeader| p as u64) & 0xFFFF_FFFF_FFFF;
        source.with_mut_ptr(|ta: *mut TypedArrayHeader| unsafe {
            let lanes = crate::typedarray_hook_slots::data_ptr_mut(ta) as *mut u64;
            for i in 0..len {
                let tag = if i % 2 == 0 { POINTER_TAG } else { STRING_TAG };
                *lanes.add(i) = tag | (payload + 8 * i as u64);
            }
        });
        let out = comparator.with_const_ptr(|cmp| {
            source.with_mut_ptr(|ta| {
                if in_place {
                    js_typed_array_sort_with_comparator(ta, cmp)
                } else {
                    js_typed_array_to_sorted_with_comparator(ta, cmp)
                }
            })
        });
        let (calls, boxed) = TAGGED_ARGUMENTS_SEEN.with(|seen| seen.get());
        let what = format!("len {len} in place {in_place}");
        assert!(calls > len, "{what}: the comparator must run");
        assert_eq!(boxed, 0, "{what}: a tagged lane reached the comparator");
        for i in 0..len as i32 {
            assert!(js_typed_array_get(out, i).is_nan(), "{what}: element {i}");
        }
    }
}
