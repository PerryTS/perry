//! #10509: reads against an elided Arguments object.
//!
//! Codegen keeps the caller's argument bundle in a function's `arguments` slot
//! when every use is a `.length` or `[k]` read. `js_arguments_bundle_index_get`
//! answers own elements from the bundle and `TAG_HOLE` for everything else;
//! `js_arguments_bundle_get_slow` answers those from the object
//! `js_arguments_object_alloc` would have built. The two together must agree
//! with a `[[Get]]` on that object for every key, which is what these pin.

use super::arguments::{THROWER_FROZEN_FLAGS, thrower_closure_value};
use super::*;

fn bundle(values: &[f64]) -> f64 {
    let mut arr = crate::array::js_array_alloc(values.len() as u32);
    for v in values {
        arr = crate::array::js_array_push_f64(arr, *v);
    }
    crate::array::js_array_mark_arguments_object(arr);
    crate::value::js_nanbox_pointer(arr as i64)
}

fn string(s: &str) -> f64 {
    crate::value::js_nanbox_string(
        crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32) as i64,
    )
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn is_hole(v: f64) -> bool {
    v.to_bits() == crate::value::TAG_HOLE
}

/// What the unelided program reads: a `[[Get]]` on the materialized object.
fn materialized_get(raw_args: f64, key: f64, restricted: i32) -> f64 {
    let obj = js_arguments_object_alloc(raw_args, undefined(), restricted);
    crate::value::js_dyn_index_get(crate::value::js_nanbox_pointer(obj as i64), key)
}

#[test]
fn own_elements_read_from_the_bundle() {
    let raw = bundle(&[10.0, 20.0, 30.0]);
    assert_eq!(js_arguments_bundle_index_get(raw, 0.0), 10.0);
    assert_eq!(js_arguments_bundle_index_get(raw, 2.0), 30.0);
    // ToPropertyKey(-0) is "0".
    assert_eq!(js_arguments_bundle_index_get(raw, -0.0), 10.0);
    let s = string("own");
    let raw = bundle(&[s]);
    assert_eq!(
        js_arguments_bundle_index_get(raw, 0.0).to_bits(),
        s.to_bits()
    );
}

#[test]
fn a_shifted_bundle_reads_its_logical_elements() {
    let raw = bundle(&[10.0, 20.0, 30.0]);
    let arr = crate::value::js_nanbox_get_pointer(raw) as *mut crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_shift_f64(arr), 10.0);
    assert_eq!(js_arguments_bundle_index_get(raw, 0.0), 20.0);
    assert_eq!(js_arguments_bundle_index_get(raw, 1.0), 30.0);
    assert!(is_hole(js_arguments_bundle_index_get(raw, 2.0)));
}

#[test]
fn a_forwarded_bundle_uses_the_live_header() {
    let _stable = crate::gc::GcSuppressScope::new();
    let raw = bundle(&[10.0, 20.0]);
    let arr = crate::value::js_nanbox_get_pointer(raw) as *mut crate::array::ArrayHeader;
    crate::array::js_array_set_length(arr, 40.0);
    let live = crate::array::clean_arr_ptr(arr);
    assert_ne!(
        arr as usize, live as usize,
        "the fixture must really forward"
    );
    assert_eq!(js_arguments_bundle_index_get(raw, 0.0), 10.0);
    assert_eq!(js_arguments_bundle_index_get(raw, 1.0), 20.0);
    assert_eq!(
        js_arguments_bundle_index_get(raw, 39.0).to_bits(),
        crate::value::TAG_UNDEFINED
    );
    assert!(is_hole(js_arguments_bundle_index_get(raw, 40.0)));
}

extern "C" fn bundle_getter(
    _callee: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    42.0
}

#[test]
fn a_descriptor_bearing_bundle_uses_its_getter() {
    let _stable = crate::gc::GcSuppressScope::new();
    let raw = bundle(&[10.0]);
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(bundle_getter, 0), 0);
    crate::object::js_object_define_accessor(
        raw,
        string("0"),
        crate::value::js_nanbox_pointer(getter as i64),
        undefined(),
    );
    assert_eq!(js_arguments_bundle_index_get(raw, 0.0), 42.0);
}

#[test]
fn every_non_element_key_declines() {
    let raw = bundle(&[10.0, 20.0]);
    for key in [
        2.0,
        3.0,
        -1.0,
        1.5,
        f64::NAN,
        f64::INFINITY,
        u32::MAX as f64,
        4294967296.0,
        string("0"),
        string("length"),
        string("callee"),
        undefined(),
    ] {
        assert!(
            is_hole(js_arguments_bundle_index_get(raw, key)),
            "key bits {:#x} must take the materializing path",
            key.to_bits()
        );
    }
    // A receiver that is not an array at all declines too.
    assert!(is_hole(js_arguments_bundle_index_get(undefined(), 0.0)));
}

#[test]
fn declined_keys_answer_what_the_object_answers() {
    let raw = bundle(&[10.0, 20.0]);
    for key in [
        2.0,
        -1.0,
        1.5,
        string("0"),
        string("1"),
        string("01"),
        string("length"),
        string("map"),
    ] {
        let slow = js_arguments_bundle_get_slow(raw, key, undefined(), std::ptr::null(), 1);
        let expected = materialized_get(raw, key, 1);
        assert_eq!(
            slow.to_bits(),
            expected.to_bits(),
            "key bits {:#x}",
            key.to_bits()
        );
    }
    assert_eq!(
        js_arguments_bundle_get_slow(raw, string("length"), undefined(), std::ptr::null(), 1),
        2.0
    );
    assert_eq!(
        js_arguments_bundle_get_slow(raw, string("1"), undefined(), std::ptr::null(), 1),
        20.0
    );
    // Out-of-range stays undefined: the bundle is an Array, the object is not,
    // so `Array.prototype` never participates.
    assert_eq!(
        js_arguments_bundle_get_slow(raw, 5.0, undefined(), std::ptr::null(), 1).to_bits(),
        crate::value::TAG_UNDEFINED
    );
}

#[test]
fn a_bundle_fills_the_words_of_a_body_that_takes_values() {
    let s = string("own");
    let mut words = [7.0; 4];
    unsafe { js_arguments_bundle_values(bundle(&[s, 20.0]), 3, words.as_mut_ptr()) };
    let expected = [2.0, s, 20.0, undefined()].map(f64::to_bits);
    assert_eq!(words.map(f64::to_bits), expected);
    // The count is the call's, also past the words.
    unsafe { js_arguments_bundle_values(bundle(&[1.0, 2.0, 3.0]), 1, words.as_mut_ptr()) };
    assert_eq!(words[..2], [3.0, 1.0]);
}

#[test]
fn a_sloppy_fallback_sees_the_callee_it_was_given() {
    let raw = bundle(&[1.0]);
    let callee = string("stand-in callee");
    let got = js_arguments_bundle_get_slow(raw, string("callee"), callee, std::ptr::null(), 0);
    assert_eq!(got.to_bits(), callee.to_bits());
}

#[test]
fn the_strict_thrower_is_configured_once_per_singleton() {
    let first = thrower_closure_value();
    let second = thrower_closure_value();
    assert_eq!(
        first.to_bits(),
        second.to_bits(),
        "one singleton per thread"
    );
    let closure = crate::value::js_nanbox_get_pointer(first) as usize;
    let header = unsafe { crate::value::addr_class::try_read_tracked_gc_header(closure) }
        .expect("the thrower is a tracked closure");
    assert_eq!(
        unsafe { (*header.as_ptr())._reserved } & THROWER_FROZEN_FLAGS,
        THROWER_FROZEN_FLAGS,
        "the configure-once marker must be set by the first call"
    );
    // The early return must hand back a fully configured accessor, not just
    // the same pointer: its own-property attributes are still frozen.
    for name in ["name", "length"] {
        let attrs = get_property_attrs(closure, name).expect("configured attribute");
        assert!(!attrs.writable() && !attrs.enumerable() && !attrs.configurable());
    }
}

/// `Function.prototype.arguments` / `.caller`: four distinct accessor halves
/// with node's names and lengths, none of them the strict `callee` thrower.
#[test]
fn function_prototype_restricted_accessors_are_four_named_functions() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _ = js_get_global_this();
    let fp = crate::value::js_nanbox_pointer(crate::array::function_prototype_addr() as i64);
    let field = |obj: f64, key: &str| {
        js_object_get_field_by_name_f64(
            crate::value::js_nanbox_get_pointer(obj) as *const ObjectHeader,
            crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32),
        )
    };
    let thrower = thrower_closure_value().to_bits();
    let mut halves = Vec::new();
    for key in ["arguments", "caller"] {
        let desc = js_object_get_own_property_descriptor(fp, string(key));
        for (half, length) in [("get", 0.0), ("set", 1.0)] {
            let f = field(desc, half);
            assert_ne!(f.to_bits(), thrower, "{half} {key} is %ThrowTypeError%");
            let name = super::property_ops::set::key_to_rust_string(field(f, "name"));
            assert_eq!(name.as_deref(), Some(format!("{half} {key}").as_str()));
            assert_eq!(field(f, "length"), length, "{half} {key} length");
            halves.push(f.to_bits());
        }
    }
    halves.sort_unstable();
    halves.dedup();
    assert_eq!(halves.len(), 4, "the four halves are distinct functions");
}
