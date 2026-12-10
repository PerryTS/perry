//! #15159: the generic `Array.prototype` mutators over a plain-object
//! receiver keep it rooted across its `length` getter. The getter runs a
//! copying minor, so a mutator that keeps the pre-call receiver writes into
//! retired from-space and the relocated object never sees the mutation.

use super::*;
use crate::closure::ClosureHeader;

extern "C" fn collecting_length(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    2.0
}

extern "C" fn accept_length(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn index(recv: u64, k: usize) -> f64 {
    crate::object::js_object_get_index_polymorphic(recv as i64, k as f64)
}

const HOLE: u64 = crate::value::TAG_UNDEFINED;

#[test]
fn object_mutators_follow_the_receiver_across_a_collecting_length_getter() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    // (method, args, returned value or None for "the receiver", final elements)
    let cases: [(&str, &[f64], Option<f64>, &[u64]); 6] = [
        ("pop", &[], Some(20.0), &[10f64.to_bits(), HOLE]),
        ("shift", &[], Some(10.0), &[20f64.to_bits(), HOLE]),
        (
            "push",
            &[30.0],
            Some(3.0),
            &[10f64.to_bits(), 20f64.to_bits(), 30f64.to_bits()],
        ),
        (
            "unshift",
            &[5.0],
            Some(3.0),
            &[5f64.to_bits(), 10f64.to_bits(), 20f64.to_bits()],
        ),
        ("reverse", &[], None, &[20f64.to_bits(), 10f64.to_bits()]),
        ("splice", &[0.0, 1.0], None, &[20f64.to_bits(), HOLE]),
    ];
    for (method, args, expected, elements) in cases {
        let scope = RuntimeHandleScope::new();
        let receiver =
            scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        for (k, v) in [10.0, 20.0].into_iter().enumerate() {
            crate::object::js_object_set_index_polymorphic(
                receiver.get_nanbox_u64() as i64,
                k as f64,
                v,
            );
        }
        define_accessor(
            &receiver,
            b"length",
            crate::closure::js_closure_alloc(crate::fn_info!(collecting_length, 0), 0),
        );
        let before = receiver.get_nanbox_u64();
        let returned = crate::array::array_proto_mutator(
            receiver.get_nanbox_f64(),
            method,
            args.as_ptr(),
            args.len(),
        );
        let current = receiver.get_nanbox_u64();
        assert_ne!(
            current, before,
            "{method}: the getter must relocate the receiver"
        );
        match expected {
            Some(v) => assert_eq!(returned, v, "{method}: returned value"),
            None if method == "splice" => {
                assert_eq!(
                    index(returned.to_bits(), 0),
                    10.0,
                    "splice: removed element"
                )
            }
            None => assert_eq!(
                returned.to_bits(),
                current,
                "{method}: must return the live receiver"
            ),
        }
        for (k, bits) in elements.iter().enumerate() {
            assert_eq!(index(current, k).to_bits(), *bits, "{method}: element {k}");
        }
    }
}

/// Defines a configurable accessor `name` on `receiver` with `getter` and an
/// accepting setter; `@@isConcatSpreadable` names the well-known symbol.
fn define_accessor(
    receiver: &crate::gc::RuntimeHandle<'_>,
    name: &[u8],
    getter: *mut ClosureHeader,
) {
    let scope = RuntimeHandleScope::new();
    let getter = scope.root_raw_mut_ptr(getter);
    let setter = crate::closure::js_closure_alloc(crate::fn_info!(accept_length, 1), 0);
    getter.with_mut_ptr(|getter| define_accessor_with_setter(receiver, name, getter, setter));
}

/// [`define_accessor`] with a caller-supplied `setter`.
fn define_accessor_with_setter(
    receiver: &crate::gc::RuntimeHandle<'_>,
    name: &[u8],
    getter: *mut ClosureHeader,
    setter: *mut ClosureHeader,
) {
    let scope = RuntimeHandleScope::new();
    let getter = scope.root_raw_mut_ptr(getter);
    let setter = scope.root_raw_mut_ptr(setter);
    let descriptor = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    for (field, value) in [
        (&b"get"[..], Some(&getter)),
        (b"set", Some(&setter)),
        (b"configurable", None),
    ] {
        let key = crate::js_string_from_bytes(field.as_ptr(), field.len() as u32);
        let bits = match value {
            Some(function) => {
                function.with_const_ptr(|func: *const ClosureHeader| ptr_bits(func as usize))
            }
            None => crate::value::TAG_TRUE,
        };
        descriptor.with_mut_ptr(|desc| {
            crate::object::js_object_set_field_by_name(desc, key, f64::from_bits(bits));
        });
    }
    let key = match name {
        b"@@isConcatSpreadable" => {
            ptr_bits(crate::symbol::well_known_symbol("isConcatSpreadable") as usize)
        }
        _ => string_bits(crate::js_string_from_bytes(name.as_ptr(), name.len() as u32) as usize),
    };
    descriptor.with_const_ptr(|desc: *const u8| {
        crate::object::js_object_define_property(
            receiver.get_nanbox_f64(),
            f64::from_bits(key),
            f64::from_bits(ptr_bits(desc as usize)),
        );
    });
}

extern "C" fn collecting_index(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    gc_collect_minor();
    7.0
}

/// A saved element, an inserted argument and the receiver all move under the
/// mutator: each must land where the live copies are.
#[test]
fn object_mutators_follow_object_values_across_a_collection() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    // shift: element 0 is an object; reading element 1 collects.
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    let element = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    crate::object::js_object_set_index_polymorphic(
        receiver.get_nanbox_u64() as i64,
        0.0,
        element.get_nanbox_f64(),
    );
    define_accessor(
        &receiver,
        b"1",
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
    );
    let length = crate::js_string_from_bytes(b"length".as_ptr(), 6);
    crate::object::js_object_set_field_by_name(
        (receiver.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut _,
        length,
        2.0,
    );
    let before = (receiver.get_nanbox_u64(), element.get_nanbox_u64());
    let returned =
        crate::array::array_proto_mutator(receiver.get_nanbox_f64(), "shift", std::ptr::null(), 0);
    assert_ne!(
        receiver.get_nanbox_u64(),
        before.0,
        "shift: the getter must relocate the receiver"
    );
    assert_ne!(
        element.get_nanbox_u64(),
        before.1,
        "shift: the getter must relocate the element"
    );
    assert_eq!(
        returned.to_bits(),
        element.get_nanbox_u64(),
        "shift: must return the live element"
    );
    assert_eq!(index(receiver.get_nanbox_u64(), 0), 7.0, "shift: element 0");

    // unshift: the inserted argument is an object; the length getter collects.
    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    let argument = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    define_accessor(
        &receiver,
        b"length",
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_length, 0), 0),
    );
    let before = argument.get_nanbox_u64();
    let args = [argument.get_nanbox_f64()];
    crate::array::array_proto_mutator(receiver.get_nanbox_f64(), "unshift", args.as_ptr(), 1);
    assert_ne!(
        argument.get_nanbox_u64(),
        before,
        "unshift: the getter must relocate the argument"
    );
    assert_eq!(
        index(receiver.get_nanbox_u64(), 0).to_bits(),
        argument.get_nanbox_u64(),
        "unshift: must insert the live argument"
    );
}

/// #15217: a non-extensible real Array takes the spec path of `reverse` and
/// `splice`; the accessor at index 0 collects, so the receiver each returns
/// (or reports through `out_arr`) must be the relocated one.
#[test]
fn restricted_array_mutators_return_the_live_receiver() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    fn restricted(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
        let mut arr = crate::array::js_array_alloc(0);
        for v in [10.0, 20.0] {
            arr = crate::array::js_array_push_f64(arr, v);
        }
        let receiver = scope.root_nanbox_u64(ptr_bits(arr as usize));
        define_accessor(
            &receiver,
            b"0",
            crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
        );
        crate::object::js_object_prevent_extensions(receiver.get_nanbox_f64());
        receiver
    }
    let raw = |bits: u64| (bits & crate::value::POINTER_MASK) as *mut crate::array::ArrayHeader;

    let scope = RuntimeHandleScope::new();
    let receiver = restricted(&scope);
    let before = receiver.get_nanbox_u64();
    let returned = crate::array::js_array_reverse(raw(before));
    let current = receiver.get_nanbox_u64();
    assert_ne!(
        current, before,
        "reverse: the getter must relocate the receiver"
    );
    assert_eq!(
        returned as usize,
        raw(current) as usize,
        "reverse: must return the live receiver"
    );

    let scope = RuntimeHandleScope::new();
    let receiver = restricted(&scope);
    let before = receiver.get_nanbox_u64();
    let mut out: *mut crate::array::ArrayHeader = std::ptr::null_mut();
    crate::array::js_array_splice(raw(before), 0, 1, std::ptr::null(), 0, &mut out);
    let current = receiver.get_nanbox_u64();
    assert_ne!(
        current, before,
        "splice: the getter must relocate the receiver"
    );
    assert_eq!(
        out as usize,
        raw(current) as usize,
        "splice: must report the live receiver"
    );

    // `Array.prototype.reverse.call(arr)` reaches the same path through the
    // dense-array branch of `array_proto_mutator`.
    let scope = RuntimeHandleScope::new();
    let receiver = restricted(&scope);
    let before = receiver.get_nanbox_u64();
    let returned = crate::array::array_proto_mutator(
        receiver.get_nanbox_f64(),
        "reverse",
        std::ptr::null(),
        0,
    );
    let current = receiver.get_nanbox_u64();
    assert_ne!(
        current, before,
        "proto reverse: the getter must relocate the receiver"
    );
    assert_eq!(
        returned.to_bits(),
        current,
        "proto reverse: must return the live receiver"
    );
}

/// `concat` over a real Array and over a plain object: the first argument's
/// `@@isConcatSpreadable` getter collects (and makes it a spread of nothing),
/// so the second argument must be appended from its root, not from the
/// caller's raw buffer.
#[test]
fn concat_appends_the_live_arguments() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    let receivers: [(&str, fn() -> usize); 2] = [
        ("array", || crate::array::js_array_alloc(0) as usize),
        ("object", || crate::object::js_object_alloc(0, 0) as usize),
    ];
    for (kind, alloc) in receivers {
        let scope = RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_u64(ptr_bits(alloc()));
        let spread = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        define_accessor(
            &spread,
            b"@@isConcatSpreadable",
            crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
        );
        let argument =
            scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        let before = argument.get_nanbox_u64();
        let args = [spread.get_nanbox_f64(), argument.get_nanbox_f64()];
        let result = crate::array::array_proto_mutator(
            receiver.get_nanbox_f64(),
            "concat",
            args.as_ptr(),
            2,
        );
        let result = scope.root_nanbox_f64(result);
        assert_ne!(
            argument.get_nanbox_u64(),
            before,
            "{kind}: the getter must relocate the argument"
        );
        let last = if kind == "array" { 0 } else { 1 };
        assert_eq!(
            index(result.get_nanbox_u64(), last).to_bits(),
            argument.get_nanbox_u64(),
            "{kind}: must append the live argument"
        );
    }
}

/// `[first, <hole>, last, last]` whose own prototype carries a collecting
/// index-1 getter returning 7. The getter sits on the array's own prototype,
/// not `Array.prototype`, so these tests do not touch state shared with the
/// tests running beside them.
fn holey_array_with_collecting_hole<'s>(
    scope: &'s RuntimeHandleScope,
    first: &crate::gc::RuntimeHandle<'_>,
    last: &crate::gc::RuntimeHandle<'_>,
) -> crate::gc::RuntimeHandle<'s> {
    let source = scope.root_raw_mut_ptr(crate::array::js_array_alloc(4));
    for value in [first, last, last, last] {
        let grown = source.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| {
            crate::array::js_array_push_f64(arr, value.get_nanbox_f64())
        });
        source.set_raw_mut_ptr(grown);
    }
    source.with_mut_ptr(|arr: *mut crate::array::ArrayHeader| unsafe {
        let slots = crate::array::array_elements_ptr(arr as *const _) as *mut u64;
        slots.add(1).write(crate::value::TAG_HOLE);
        crate::array::rebuild_array_layout_exact(arr);
    });
    let proto = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    define_accessor(
        &proto,
        b"1",
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
    );
    crate::object::js_object_set_prototype_of(array_value(&source), proto.get_nanbox_f64());
    source
}

/// The live array held by a raw-pointer `handle`, as a JS value.
fn array_value(handle: &crate::gc::RuntimeHandle<'_>) -> f64 {
    f64::from_bits(ptr_bits(handle.get_raw_mut_ptr::<u8>() as usize))
}

/// Asserts `result` is `[first, 7, last, last]` at the live addresses.
fn assert_filled_hole(
    kind: &str,
    result: &crate::gc::RuntimeHandle<'_>,
    first: &crate::gc::RuntimeHandle<'_>,
    last: &crate::gc::RuntimeHandle<'_>,
) {
    assert_eq!(
        index(result.get_nanbox_u64(), 0).to_bits(),
        first.get_nanbox_u64(),
        "{kind}: index 0 must be the live element"
    );
    assert_eq!(
        index(result.get_nanbox_u64(), 1),
        7.0,
        "{kind}: the hole must read the inherited getter"
    );
    for k in [2, 3] {
        assert_eq!(
            index(result.get_nanbox_u64(), k).to_bits(),
            last.get_nanbox_u64(),
            "{kind}: index {k} must be the live element"
        );
    }
}

/// `concat` over a holey source, as the receiver and as an argument: the
/// hole is filled from `Get(E, 1)` (ECMA-262 §23.1.3.5 step 5.c.iii), whose
/// getter runs a copying minor that moves the result, the source, its
/// materialized clone and the elements still to be appended.
#[test]
fn concat_fills_a_hole_from_a_collecting_inherited_getter() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    // concat births realm intrinsics lazily inside the window
    // (%TypedArray%.prototype, prototype chain records): the production
    // scanner set, handles included, rewrites that runtime state as it does
    // after program start.
    crate::gc::gc_init();

    for as_receiver in [true, false] {
        let kind = if as_receiver { "receiver" } else { "argument" };
        let scope = RuntimeHandleScope::new();
        let first = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        let last = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        let source = holey_array_with_collecting_hole(&scope, &first, &last);
        let before = last.get_nanbox_u64();
        let (receiver, args) = if as_receiver {
            (array_value(&source), Vec::new())
        } else {
            let empty = f64::from_bits(ptr_bits(crate::array::js_array_alloc(0) as usize));
            (empty, vec![array_value(&source)])
        };
        let result =
            crate::array::array_proto_mutator(receiver, "concat", args.as_ptr(), args.len());
        let result = scope.root_nanbox_f64(result);
        assert_ne!(
            last.get_nanbox_u64(),
            before,
            "{kind}: the getter must relocate the elements"
        );
        assert_filled_hole(kind, &result, &first, &last);
    }
}

/// `indexOf` / `includes` / `lastIndexOf` over the same holey source,
/// searching for the element at index 2: the walk passes the hole first
/// (index 3 first for `lastIndexOf` from index 2), its getter moves the
/// array and the searched value, and the element must still be found.
#[test]
fn searches_find_the_live_value_past_a_collecting_inherited_getter() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    for method in ["indexOf", "includes", "lastIndexOf"] {
        let scope = RuntimeHandleScope::new();
        let first = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        let last = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
        let source = holey_array_with_collecting_hole(&scope, &first, &last);
        let before = first.get_nanbox_u64();
        // indexOf/includes look for `last` (index 2, after the hole);
        // lastIndexOf looks for `first` (index 0, before the hole).
        let found = source.with_const_ptr(|arr: *const crate::array::ArrayHeader| match method {
            "indexOf" => crate::array::js_array_indexOf_jsvalue(arr, last.get_nanbox_f64(), 0.0, 0),
            "includes" => {
                crate::array::js_array_includes_jsvalue(arr, last.get_nanbox_f64(), 0.0, 0) as i64
            }
            _ => crate::array::js_array_last_index_of_jsvalue(arr, first.get_nanbox_f64(), 0.0, 0),
        });
        assert_ne!(
            first.get_nanbox_u64(),
            before,
            "{method}: the getter must relocate the elements"
        );
        let expected = match method {
            "indexOf" => 2,
            "includes" => 1,
            _ => 0,
        };
        assert_eq!(found, expected, "{method}: must find the live element");
    }
}

thread_local! {
    static SET_VALUE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A setter that records the value it was handed.
extern "C" fn recording_setter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    SET_VALUE.with(|slot| slot.set(value.to_bits()));
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// A setter that runs a copying minor.
extern "C" fn collecting_setter(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    gc_collect_minor();
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `js_array_reverse_value` over a plain object whose index 1 collects when
/// read: the reversal must keep working on, and return, the relocated object,
/// and the element it read from index 0 before the collection must be written
/// to index 1 at its live address.
#[test]
fn reverse_value_follows_the_receiver_across_a_collection() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    let element = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    crate::object::js_object_set_index_polymorphic(
        receiver.get_nanbox_u64() as i64,
        0.0,
        element.get_nanbox_f64(),
    );
    define_accessor_with_setter(
        &receiver,
        b"1",
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
        crate::closure::js_closure_alloc(crate::fn_info!(recording_setter, 1), 0),
    );
    let length = crate::js_string_from_bytes(b"length".as_ptr(), 6);
    crate::object::js_object_set_field_by_name(
        (receiver.get_nanbox_u64() & crate::value::POINTER_MASK) as *mut _,
        length,
        2.0,
    );
    SET_VALUE.with(|slot| slot.set(0));
    let before = (receiver.get_nanbox_u64(), element.get_nanbox_u64());
    let returned = crate::array::js_array_reverse_value(receiver.get_nanbox_f64());
    assert_ne!(
        receiver.get_nanbox_u64(),
        before.0,
        "reverse: the getter must relocate the receiver"
    );
    assert_ne!(
        element.get_nanbox_u64(),
        before.1,
        "reverse: the getter must relocate the element"
    );
    assert_eq!(
        returned.to_bits(),
        receiver.get_nanbox_u64(),
        "reverse: must return the live receiver"
    );
    assert_eq!(
        index(receiver.get_nanbox_u64(), 0),
        7.0,
        "reverse: element 0"
    );
    assert_eq!(
        SET_VALUE.with(|slot| slot.get()),
        element.get_nanbox_u64(),
        "reverse: must write the live element to index 1"
    );
}

/// `Array.prototype.push.call(arr, 1, obj)`: the first push lands on an
/// inherited index-0 setter that collects, so `obj` must be pushed from its
/// root, not from the caller's raw buffer.
#[test]
fn push_appends_the_live_arguments() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _evacuation = ForcedEvacuationTestGuard::on();
    let _protection =
        crate::arena::ProtectionModeGuard::set(crate::arena::FromSpaceProtection::PoisonOnly);
    register_runtime_handle_root_scanner_for_tests();

    let scope = RuntimeHandleScope::new();
    let proto = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    define_accessor_with_setter(
        &proto,
        b"0",
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_index, 0), 0),
        crate::closure::js_closure_alloc(crate::fn_info!(collecting_setter, 1), 0),
    );
    let receiver = scope.root_nanbox_u64(ptr_bits(crate::array::js_array_alloc(4) as usize));
    crate::object::js_object_set_prototype_of(receiver.get_nanbox_f64(), proto.get_nanbox_f64());
    let argument = scope.root_nanbox_u64(ptr_bits(crate::object::js_object_alloc(0, 0) as usize));
    let before = argument.get_nanbox_u64();
    let args = [1.0, argument.get_nanbox_f64()];
    let length =
        crate::array::array_proto_mutator(receiver.get_nanbox_f64(), "push", args.as_ptr(), 2);
    assert_ne!(
        argument.get_nanbox_u64(),
        before,
        "push: the setter must relocate the argument"
    );
    assert_eq!(length, 2.0, "push: returned length");
    assert_eq!(
        index(receiver.get_nanbox_u64(), 1).to_bits(),
        argument.get_nanbox_u64(),
        "push: must append the live argument"
    );
}
