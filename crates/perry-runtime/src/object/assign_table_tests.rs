//! `Object.assign` into a target whose keys are in an overflow table: which
//! targets the copy by position takes, and what it leaves in them.

use super::super::object_ops::{js_object_define_property, js_object_set_prototype_of};
use super::super::*;
use super::{PositionalPlan, js_object_assign_one, positional_assign_target_is_safe};
use super::{positional_source_plan, stores_by_layout};
use crate::value::js_nanbox_pointer;

unsafe fn key(name: &str) -> f64 {
    let string = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    f64::from_bits(crate::JSValue::string_ptr(string).bits())
}

unsafe fn object_ptr(object: f64) -> *mut ObjectHeader {
    crate::value::js_nanbox_get_pointer(object) as *mut ObjectHeader
}

/// `o[key] = value` with a key made at run time.
unsafe fn put(object: f64, name: &str, value: f64) {
    let dir = shapes::ordinary_dir_addr();
    property_ops::put_value::js_put_value_set_dynamic(dir, object, key(name), value, 1);
}

/// An object that got `entries` one by one under run-time keys.
unsafe fn filled(entries: &[(&str, f64)]) -> f64 {
    let object = js_nanbox_pointer(js_object_alloc_plain(0) as i64);
    for (name, value) in entries {
        put(object, name, *value);
    }
    object
}

/// A plain source: its layout names every key.
unsafe fn listed(entries: &[(&str, f64)]) -> f64 {
    let object = js_object_alloc_plain(entries.len() as u32);
    for (name, value) in entries {
        let name = crate::value::js_get_string_pointer_unified(key(name));
        js_object_set_field_by_name(object, name as *const crate::StringHeader, *value);
    }
    js_nanbox_pointer(object as i64)
}

unsafe fn get(object: f64, name: &str) -> f64 {
    let name = crate::value::js_get_string_pointer_unified(key(name));
    let value = js_object_get_field_by_name(object_ptr(object), name as *const _);
    f64::from_bits(value.bits())
}

unsafe fn names(object: f64) -> Vec<String> {
    let keys = js_object_keys(object_ptr(object));
    (0..crate::array::js_array_length(keys))
        .map(|at| {
            let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let key = crate::array::js_array_get(keys, at);
            let bytes = crate::string::js_string_key_bytes(key, &mut short).unwrap();
            String::from_utf8(bytes.to_vec()).unwrap()
        })
        .collect()
}

/// What the copy by position answers for `target` and `source`.
unsafe fn answer(target: f64, source: f64) -> Option<u64> {
    let plan = positional_source_plan(object_ptr(source));
    assert!(
        matches!(plan, PositionalPlan::Keys(..)),
        "premise: a source read by position"
    );
    assert!(
        overflow::has_overflow(object_ptr(target)),
        "premise: a target with a table"
    );
    positional_assign_target_is_safe(object_ptr(target), false, plan)
}

unsafe fn describe(value: Option<f64>, set: Option<f64>, writable: bool) -> f64 {
    let yes = f64::from_bits(crate::value::TAG_TRUE);
    let flag = f64::from_bits(if writable {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    });
    let mut bag = vec![("enumerable", yes), ("configurable", yes)];
    if let Some(value) = value {
        bag.extend([("value", value), ("writable", flag)]);
    }
    if let Some(set) = set {
        bag.push(("set", set));
    }
    listed(&bag)
}

extern "C" fn setter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    _value: f64,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

unsafe fn setter_value() -> f64 {
    let closure = crate::closure::js_closure_alloc(crate::fn_info!(setter, 1), 0);
    js_nanbox_pointer(closure as i64)
}

fn run(test: impl FnOnce()) {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::initialize_runtime_fixture();
    let _suppress = crate::gc::GcSuppressScope::new();
    test();
}

/// Held keys keep their place and new ones follow in the order of the source.
/// Every bit is set: no key goes by the layout of the target, which does not
/// name it.
#[test]
fn a_target_with_a_table_takes_a_plain_source_by_position() {
    run(|| unsafe {
        let target = filled(&[("tbl_b", 1.0), ("tbl_z", 2.0), ("tbl_c", 3.0)]);
        let source = listed(&[("tbl_a", 4.0), ("tbl_z", 5.0), ("tbl_d", 6.0)]);
        assert_eq!(answer(target, source), Some(u64::MAX));
        assert!(!stores_by_layout(
            object_ptr(target),
            key("tbl_a").to_bits()
        ));
        assert_eq!(
            js_object_assign_one(target, source).to_bits(),
            target.to_bits()
        );
        assert_eq!(names(target), ["tbl_b", "tbl_z", "tbl_c", "tbl_a", "tbl_d"]);
        for (name, value) in [("tbl_b", 1.0), ("tbl_z", 5.0), ("tbl_a", 4.0)] {
            assert_eq!(get(target, name), value, "{name}");
        }
        assert_eq!(get(source, "tbl_z"), 5.0);
    });
}

/// A key whose own entry is an accessor or read-only is not such a store. An
/// entry that is not enumerable is.
#[test]
fn an_entry_that_is_not_plain_data_refuses_the_copy_by_position() {
    run(|| unsafe {
        let source = listed(&[("tbl_a", 4.0), ("tbl_b", 5.0)]);
        let base = [("tbl_x", 1.0), ("tbl_b", 2.0)];
        let target = filled(&base);
        js_object_define_property(target, key("tbl_b"), describe(Some(7.0), None, false));
        assert_eq!(answer(target, source), None, "read-only");
        let target = filled(&base);
        let bag = describe(None, Some(setter_value()), true);
        js_object_define_property(target, key("tbl_b"), bag);
        assert_eq!(answer(target, source), None, "a setter");
        // The same entries under a name the source does not have.
        js_object_define_property(target, key("tbl_x"), describe(Some(7.0), None, false));
        let other = listed(&[("tbl_a", 4.0), ("tbl_c", 5.0)]);
        assert_eq!(answer(target, other), Some(u64::MAX), "another key");
    });
}

/// A key the table does not hold is looked for in the prototypes, as for any
/// other target; a deleted entry counts as not held.
#[test]
fn a_key_that_is_not_in_the_table_asks_the_prototypes() {
    run(|| unsafe {
        let source = listed(&[("tbl_a", 4.0), ("tbl_b", 5.0)]);
        let proto = listed(&[("tbl_q", 1.0)]);
        js_object_define_property(
            proto,
            key("tbl_b"),
            describe(None, Some(setter_value()), true),
        );
        let target = filled(&[("tbl_x", 1.0), ("tbl_b", 2.0)]);
        js_object_set_prototype_of(target, proto);
        assert_eq!(answer(target, source), Some(u64::MAX), "an own key");
        assert!(overflow::delete(object_ptr(target), b"tbl_b"));
        assert_eq!(answer(target, source), None, "deleted: the setter answers");
        let harmless = listed(&[("tbl_b", 1.0)]);
        js_object_set_prototype_of(target, harmless);
        assert_eq!(answer(target, source), Some(u64::MAX), "inherited data");
        let closed = filled(&[("tbl_x", 1.0)]);
        js_object_prevent_extensions(closed);
        assert_eq!(answer(closed, source), None, "not extensible");
        // `__proto__`, as an own key of the source.
        let own = listed(&[("tbl_a", 4.0)]);
        assert!(crate::proxy::create_data_property(
            own,
            key("__proto__"),
            5.0
        ));
        assert_eq!(answer(filled(&[("tbl_x", 1.0)]), own), None, "`__proto__`");
    });
}

/// An instance has the prototype of its class, which its layout names by the
/// class only: the copy by position does not take it, with or without a table.
/// With a prototype the program gave it, it is a target like any other.
#[test]
fn an_instance_with_a_table_is_taken_only_with_a_recorded_prototype() {
    run(|| unsafe {
        let source = listed(&[("tbl_a", 4.0), ("tbl_b", 5.0)]);
        let instance = js_nanbox_pointer(js_object_alloc_with_parent(0x5131, 0, 4) as i64);
        overflow::ensure(object_ptr(instance));
        put(instance, "tbl_b", 1.0);
        assert_eq!(answer(instance, source), None, "the class prototype");
        js_object_set_prototype_of(instance, listed(&[("tbl_a", 1.0)]));
        assert_eq!(answer(instance, source), Some(u64::MAX), "inherited data");
        let proto = listed(&[("tbl_q", 1.0)]);
        let bag = describe(None, Some(setter_value()), true);
        js_object_define_property(proto, key("tbl_a"), bag);
        js_object_set_prototype_of(instance, proto);
        assert_eq!(answer(instance, source), None, "an inherited setter");
    });
}

/// More keys than the answer has bits, and more than one growth of the table.
#[test]
fn a_long_copy_into_a_table_keeps_each_key_once() {
    run(|| unsafe {
        let all: Vec<String> = (0..1500).map(|at| format!("tbl_long_{at}")).collect();
        let odd: Vec<(&str, f64)> = all.iter().step_by(3).map(|n| (n.as_str(), -1.0)).collect();
        let target = filled(&odd);
        let entries: Vec<(&str, f64)> = all[..1000]
            .iter()
            .enumerate()
            .map(|(at, name)| (name.as_str(), at as f64))
            .collect();
        let source = listed(&entries);
        if matches!(
            positional_source_plan(object_ptr(source)),
            PositionalPlan::Keys(..)
        ) {
            assert_eq!(answer(target, source), Some(u64::MAX));
        }
        js_object_assign_one(target, source);
        let mut expected: Vec<&str> = odd.iter().map(|(name, _)| *name).collect();
        expected.extend(
            (0..1000)
                .filter(|at| at % 3 != 0)
                .map(|at| all[at].as_str()),
        );
        assert_eq!(names(target), expected);
        for (at, name) in all.iter().enumerate() {
            let value = get(target, name);
            if at < 1000 {
                assert_eq!(value, at as f64);
            } else if at % 3 == 0 {
                assert_eq!(value, -1.0);
            }
        }
    });
}
