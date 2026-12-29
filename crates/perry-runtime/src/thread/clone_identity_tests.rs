use super::clone_write::IDENTITIES_REBUILT;
use super::*;
use crate::array::{ArrayHeader, js_array_alloc, js_array_get_f64, js_array_push_f64};
use crate::gc::{CopyingNurseryTestGuard, GcTriggerThresholdTestGuard, RuntimeHandleScope};
use crate::object::{ObjectHeader, js_object_alloc, js_object_get_field_by_name_f64};
use crate::value::{JSValue, js_nanbox_pointer};

fn text(value: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn key(name: &str) -> *mut crate::string::StringHeader {
    crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn address(value: f64) -> usize {
    (value.to_bits() & POINTER_MASK) as usize
}

fn get(object: f64, name: &str) -> f64 {
    js_object_get_field_by_name_f64(address(object) as *const ObjectHeader, key(name))
}

fn at(array: f64, index: u32) -> f64 {
    js_array_get_f64(address(array) as *const ArrayHeader, index)
}

fn define(target: f64, name: &str, attributes: &[(&str, f64)]) {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let values: crate::gc::RootedSlice<'_> = attributes
        .iter()
        .map(|&(_, value)| scope.root_nanbox_f64(value))
        .collect();
    let descriptor = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    for (&(attribute, _), value) in attributes.iter().zip(&values) {
        crate::object::js_object_set_field_by_name(
            descriptor.get_raw_mut_ptr(),
            key(attribute),
            value.get_nanbox_f64(),
        );
    }
    let name = scope.root_nanbox_f64(text(name));
    crate::object::js_object_define_property(
        target.get_nanbox_f64(),
        name.get_nanbox_f64(),
        js_nanbox_pointer(descriptor.get_raw_mut_ptr::<u8>() as i64),
    );
}

fn push(array: &crate::gc::RuntimeHandle<'_>, value: f64) {
    let grown = js_array_push_f64(array.get_raw_mut_ptr(), value);
    array.set_raw_mut_ptr(grown);
}

fn round_trip<'a>(
    scope: &'a RuntimeHandleScope,
    source: &crate::gc::RuntimeHandle<'_>,
) -> crate::gc::RuntimeHandle<'a> {
    let bits = js_nanbox_pointer(source.get_raw_const_ptr::<u8>() as i64).to_bits();
    let message = unsafe { serialize_message(bits, &[], None).unwrap() };
    scope.root_nanbox_u64(unsafe { deserialize_nanbox_on_current_thread(&message) })
}

#[test]
fn objects_off_the_shared_shape_path_do_not_rebuild_the_identity_maps() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    const COUNT: u32 = 200;
    let array = scope.root_raw_mut_ptr(js_array_alloc(COUNT + 1));
    for i in 0..COUNT {
        let object = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
        let value = js_nanbox_pointer(object.get_raw_const_ptr::<u8>() as i64);
        crate::object::js_object_set_field_by_name(
            object.get_raw_mut_ptr(),
            key("id"),
            f64::from(i),
        );
        // A non-enumerable property keeps the object off the shared-shape path.
        define(value, "hidden", &[("value", 1.0)]);
        push(
            &array,
            js_nanbox_pointer(object.get_raw_const_ptr::<u8>() as i64),
        );
    }
    let first = js_array_get_f64(array.get_raw_const_ptr(), 0);
    push(&array, first);
    IDENTITIES_REBUILT.with(|n| n.set(0));
    let copy = round_trip(&scope, &array);
    assert_eq!(IDENTITIES_REBUILT.with(std::cell::Cell::get), 0);
    let copy = copy.get_nanbox_f64();
    assert_eq!(at(copy, 0).to_bits(), at(copy, COUNT).to_bits());
}

extern "C" fn collect(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::gc::gc_collect_minor();
    1.0
}

/// Grows `this.list` in place of its old storage, without a collection.
extern "C" fn grow(
    _closure: *const crate::closure::ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let list = get(this.as_f64(), "list");
    let list = scope.root_raw_mut_ptr(address(list) as *mut ArrayHeader);
    let before = list.get_raw_const_ptr::<u8>() as usize;
    for i in 0..64 {
        push(&list, f64::from(i));
    }
    assert_ne!(list.get_raw_const_ptr::<u8>() as usize, before);
    1.0
}

/// `[shared, { list: shared.list, get g() }, shared, shared.list, shared]`
/// must keep both identities whatever the getter does to the heap.
fn identities_survive(getter: *const crate::closure::JsFunctionInfo, collects: bool) {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let list = scope.root_raw_mut_ptr(js_array_alloc(0));
    push(&list, 7.0);
    let shared = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    crate::object::js_object_set_field_by_name(
        shared.get_raw_mut_ptr(),
        key("list"),
        js_nanbox_pointer(list.get_raw_const_ptr::<u8>() as i64),
    );
    crate::object::js_object_set_field_by_name(
        shared.get_raw_mut_ptr(),
        key("self"),
        js_nanbox_pointer(shared.get_raw_const_ptr::<u8>() as i64),
    );
    let holder = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    crate::object::js_object_set_field_by_name(
        holder.get_raw_mut_ptr(),
        key("list"),
        js_nanbox_pointer(list.get_raw_const_ptr::<u8>() as i64),
    );
    let getter = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(getter, 0));
    define(
        js_nanbox_pointer(holder.get_raw_const_ptr::<u8>() as i64),
        "g",
        &[
            ("enumerable", f64::from_bits(TAG_TRUE)),
            (
                "get",
                js_nanbox_pointer(getter.get_raw_mut_ptr::<u8>() as i64),
            ),
        ],
    );
    let array = scope.root_raw_mut_ptr(js_array_alloc(5));
    let object = |handle: &crate::gc::RuntimeHandle<'_>| {
        js_nanbox_pointer(handle.get_raw_const_ptr::<u8>() as i64)
    };
    push(&array, object(&shared));
    push(&array, object(&holder));
    push(&array, object(&shared));
    let current = get(object(&shared), "list");
    push(&array, current);
    push(&array, object(&shared));
    let before = crate::gc::testing::collections();
    let source = list.get_raw_const_ptr::<u8>() as usize;
    let copy = round_trip(&scope, &array);
    assert_eq!(crate::gc::testing::collections() > before, collects);
    if collects {
        assert!(
            crate::gc::testing::kept(list.get_raw_const_ptr::<u8>() as usize, source),
            "the collecting getter's collection reached the source graph"
        );
    }
    let copy = copy.get_nanbox_f64();
    let shared = at(copy, 0);
    assert_eq!(at(copy, 2).to_bits(), shared.to_bits());
    assert_eq!(at(copy, 4).to_bits(), shared.to_bits());
    assert_eq!(get(shared, "self").to_bits(), shared.to_bits());
    assert_eq!(get(at(copy, 1), "g"), 1.0);
    let list = get(shared, "list");
    assert_eq!(get(at(copy, 1), "list").to_bits(), list.to_bits());
    assert_eq!(at(copy, 3).to_bits(), list.to_bits());
}

#[test]
fn a_collecting_getter_keeps_identities() {
    identities_survive(crate::fn_info!(collect, 0; with_declared(0)), true);
}

#[test]
fn a_getter_that_grows_a_seen_array_keeps_identities() {
    identities_survive(crate::fn_info!(grow, 0; with_declared(0)), false);
}
