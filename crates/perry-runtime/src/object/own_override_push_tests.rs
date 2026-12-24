//! #11021: `js_array_push_f64_spec_or_own`, the push every `Expr::ArrayPush`
//! slow arm calls — its absence proof, its precise probe, and both exits.

use super::own_override::{
    array_owning_push_for_test, js_array_push_f64_spec_or_method, js_array_push_f64_spec_or_own,
};
use crate::array::{js_array_alloc, js_array_length, js_array_push_f64, ArrayHeader};

fn pushed(values: &[f64]) -> *mut ArrayHeader {
    let mut arr = js_array_alloc(values.len() as u32);
    for &v in values {
        arr = js_array_push_f64(arr, v);
    }
    arr
}

unsafe fn set_named(arr: *mut ArrayHeader, name: &str, value: f64) -> *mut ArrayHeader {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::array::js_array_set_string_key(arr, key, value)
}

/// The builtin exit: `(new head, own = 0)`.
unsafe fn push_or_own(arr: *mut ArrayHeader, value: f64) -> (u64, u32) {
    let mut own = u32::MAX;
    let bits = js_array_push_f64_spec_or_own(arr, value, &mut own);
    (bits, own)
}

extern "C" fn own_push_fixture(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    x: f64,
) -> f64 {
    x * 10.0
}

#[test]
fn a_plain_array_takes_the_builtin_exit() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let arr = pushed(&[1.0]);
        assert!(!crate::array::array_has_named_layout(arr));
        assert!(array_owning_push_for_test(arr).is_none());
        let (bits, own) = push_or_own(arr, 2.0);
        assert_eq!(own, 0, "a plain array must take the builtin exit");
        assert_eq!(js_array_length(bits as *const ArrayHeader), 2);
    }
}

/// The flag is "some named property", not "an own push": an unrelated one
/// arms it and must still push.
#[test]
fn an_unrelated_named_property_arms_the_flag_and_still_pushes() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let arr = set_named(pushed(&[1.0]), "foo", 1.0);
        assert!(
            crate::array::array_has_named_layout(arr),
            "the absence proof: installing a named property gives the array its named layout"
        );
        assert!(array_owning_push_for_test(arr).is_none());
        let (bits, own) = push_or_own(arr, 2.0);
        assert_eq!(own, 0);
        assert_eq!(js_array_length(bits as *const ArrayHeader), 2);
    }
}

/// A named property takes the push off the plain arm; it must refuse a
/// non-extensible receiver there too.
#[test]
fn a_named_array_that_is_not_extensible_refuses_the_push() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let arr = set_named(pushed(&[1.0]), "foo", 1.0);
        crate::object::js_object_prevent_extensions(crate::value::js_nanbox_pointer(arr as i64));
        crate::exception::catch_js_throw(|| push_or_own(arr, 2.0))
            .expect_err("a push onto a non-extensible array is a TypeError");
        crate::exception::catch_js_throw(|| crate::array::js_array_push_f64_spec(arr, 2.0))
            .expect_err("a push onto a non-extensible array is a TypeError");
        assert_eq!(js_array_length(arr), 1);
    }
}

/// Both storages of an array's own named properties arm the bit the inline
/// admission mask tests, and both are found by the probe: a FULL literal
/// (the address-keyed fallback table) and one with room (the pairs reserve).
#[test]
fn an_own_push_is_seen_in_both_named_property_storages() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let full = pushed(&[1.0]);
        let full = set_named(full, "push", 5.0);
        let mut roomy = js_array_alloc(8);
        roomy = js_array_push_f64(roomy, 1.0);
        let roomy = set_named(roomy, "push", 5.0);
        for (label, arr) in [("full", full), ("roomy", roomy)] {
            assert!(
                crate::array::array_has_named_layout(arr),
                "{label}: an own `push` lives in the array's named layout"
            );
            assert!(
                array_owning_push_for_test(arr).is_some(),
                "{label}: the probe must find the own `push`"
            );
        }
    }
}

/// A pre-growth alias is a forwarding stub whose own header predates the
/// install: the probe must answer from the live head.
#[test]
fn a_forwarded_alias_answers_from_the_live_head() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let alias = pushed(&[1.0]);
        let mut live = alias;
        while live == alias {
            live = js_array_push_f64(live, 0.0);
        }
        set_named(live, "push", 5.0);
        assert!(
            array_owning_push_for_test(alias).is_some(),
            "an own `push` installed after growth must be seen through the old head"
        );
    }
}

/// The own exit: the METHOD's return, `own = 1`, nothing appended.
#[test]
fn an_own_user_method_takes_the_own_exit_with_its_return_value() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let method = crate::closure::js_closure_alloc(
            crate::fn_info!(own_push_fixture, 1; with_declared(1)),
            0,
        );

        let arr = set_named(
            pushed(&[1.0]),
            "push",
            crate::value::js_nanbox_pointer(method as i64),
        );
        let (bits, own) = push_or_own(arr, 7.0);
        assert_eq!(own, 1, "an own user `push` must take the own exit");
        assert_eq!(
            f64::from_bits(bits),
            70.0,
            "the value is the method's return"
        );
        assert_eq!(
            js_array_length(arr),
            1,
            "the own method replaced the append"
        );
    }
}

/// `Get` then `Call`: an own value that is not callable throws before
/// anything is appended.
#[test]
fn a_non_callable_own_push_throws_before_appending() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let arr = set_named(pushed(&[1.0]), "push", 5.0);
        let threw = crate::exception::catch_js_throw(|| {
            let _ = push_or_own(arr, 2.0);
        })
        .is_err();
        assert!(threw, "a non-callable own `push` must throw TypeError");
        assert_eq!(js_array_length(arr), 1);
    }
}

/// An object with an own `push` behind an Array annotation
/// (`const a: number[] = obj as any`): the entry of the default lowering
/// performs the `Get` and takes the own exit; the Array-only entry
/// (`PERRY_PUSH_METHOD_TIERS=0`) keeps the builtin's array-like append.
#[test]
fn an_object_receiver_runs_its_own_push_through_the_method_entry_only() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let method = crate::closure::js_closure_alloc(
            crate::fn_info!(own_push_fixture, 1; with_declared(1)),
            0,
        );
        let obj = crate::object::js_object_alloc(0, 0);
        let key = crate::string::js_string_from_bytes("push".as_ptr(), 4);
        crate::object::js_object_set_field_by_name(
            obj,
            key,
            crate::value::js_nanbox_pointer(method as i64),
        );
        let recv = obj as *mut ArrayHeader;

        let mut own = u32::MAX;
        let bits = js_array_push_f64_spec_or_method(recv, 7.0, &mut own);
        assert_eq!(own, 1, "the object's own `push` must take the own exit");
        assert_eq!(
            f64::from_bits(bits),
            70.0,
            "the value is the method's return"
        );

        let (_, own) = push_or_own(recv, 7.0);
        assert_eq!(
            own, 0,
            "the Array-only entry never reads an object's `push`"
        );
    }
}

/// The method entry answers an Array exactly as the Array-only entry does:
/// the plain append, and an Array's own `push` through the own exit.
#[test]
fn the_method_entry_answers_an_array_like_the_own_entry() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let arr = pushed(&[1.0]);
        let mut own = u32::MAX;
        let bits = js_array_push_f64_spec_or_method(arr, 2.0, &mut own);
        assert_eq!(own, 0, "a plain array must take the builtin exit");
        assert_eq!(js_array_length(bits as *const ArrayHeader), 2);

        let method = crate::closure::js_closure_alloc(
            crate::fn_info!(own_push_fixture, 1; with_declared(1)),
            0,
        );
        let owner = set_named(
            pushed(&[1.0]),
            "push",
            crate::value::js_nanbox_pointer(method as i64),
        );
        let mut own = u32::MAX;
        let bits = js_array_push_f64_spec_or_method(owner, 7.0, &mut own);
        assert_eq!(own, 1);
        assert_eq!(f64::from_bits(bits), 70.0);
        assert_eq!(js_array_length(owner), 1);
    }
}
