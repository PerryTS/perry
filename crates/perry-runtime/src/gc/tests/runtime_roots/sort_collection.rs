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

extern "C" fn collecting_compare(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    a: f64,
    b: f64,
) -> f64 {
    gc_collect_minor();
    a - b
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
