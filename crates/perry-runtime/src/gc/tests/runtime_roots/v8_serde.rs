//! The class `v8.Serializer` / `v8.Deserializer` keep object identity across
//! JS calls, so across collections.

use super::*;
use crate::child_process::{
    v8_class_deserializer_new, v8_class_deserializer_read_value, v8_class_instance_own,
    v8_class_serializer_new, v8_class_serializer_release, v8_class_serializer_write_uint32,
    v8_class_serializer_write_value,
};
use crate::value::js_nanbox_pointer;

const EMPTY_OBJECT: [u8; 3] = [b'o', b'{', 0];

/// The bytes `ser` appends for `value`.
fn written(ser: usize, value: f64) -> Vec<u8> {
    v8_class_serializer_write_value(ser, value);
    v8_class_serializer_release(ser)
}

#[test]
fn a_serializer_knows_a_moved_object_and_not_a_new_one_at_a_dead_address() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let ser = v8_class_serializer_new();
    let original = crate::object::js_object_alloc(0, 0);
    let live = scope.root_raw_mut_ptr(original);
    let dead = crate::object::js_object_alloc(0, 0);
    assert_eq!(
        written(ser, js_nanbox_pointer(original as i64)),
        EMPTY_OBJECT
    );
    assert_eq!(written(ser, js_nanbox_pointer(dead as i64)), EMPTY_OBJECT);

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_young_collection(&trace);
    let moved = live.get_raw_mut_ptr::<crate::object::ObjectHeader>();
    assert!(
        crate::gc::kept_in_place(moved, original),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert_eq!(written(ser, js_nanbox_pointer(moved as i64)), [b'^', 0]);

    let reused = (0..100_000)
        .map(|_| crate::object::js_object_alloc(0, 0))
        .find(|&obj| obj == dead)
        .expect("fixture must reuse the dead object's address");
    let reused = js_nanbox_pointer(reused as i64);
    assert_eq!(written(ser, reused), EMPTY_OBJECT);
    // Ids 0 and 1 are taken on the wire, the dead object's too.
    assert_eq!(written(ser, reused), [b'^', 2]);
}

#[test]
fn a_serializer_knows_an_array_that_grew_before_a_full_collection() {
    crate::pheap::scan::test_force_scan();
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let ser = v8_class_serializer_new();
    let original = crate::array::js_array_alloc(1);
    written(ser, js_nanbox_pointer(original as i64));
    let mut grown = original;
    while grown == original {
        grown = crate::array::js_array_push_f64(grown, 1.0);
    }
    let grown = scope.root_raw_mut_ptr(grown);
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    let grown = grown.get_raw_mut_ptr::<crate::array::ArrayHeader>();
    assert_eq!(written(ser, js_nanbox_pointer(grown as i64)), [b'^', 0]);
}

#[test]
fn a_deserializer_refers_back_to_a_value_only_it_holds() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    // `[7]`, then a reference to it.
    let de = v8_class_deserializer_new(vec![b'A', 1, b'I', 14, b'$', 0, 1, b'^', 0]);
    let first = v8_class_deserializer_read_value(de).expect("the array");

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_young_collection(&trace);
    let second = v8_class_deserializer_read_value(de).expect("the reference");
    assert!(
        crate::gc::kept_in_place(second.to_bits(), first.to_bits()),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let array = (second.to_bits() & POINTER_MASK) as *const crate::array::ArrayHeader;
    assert_eq!(crate::array::js_array_get_f64(array, 0), 7.0);
}

#[test]
fn an_instance_state_lives_exactly_as_long_as_its_object() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let kept = v8_class_serializer_new();
    let kept_object = crate::object::js_object_alloc(0, 0);
    v8_class_instance_own(true, kept, kept_object as usize);
    let kept_root = scope.root_raw_mut_ptr(kept_object);
    let reading = v8_class_deserializer_new(vec![b'T', b'F']);
    let reading_object = crate::object::js_object_alloc(0, 0);
    v8_class_instance_own(false, reading, reading_object as usize);
    let reading_root = scope.root_raw_mut_ptr(reading_object);
    assert!(v8_class_deserializer_read_value(reading).is_some());
    let dropped = v8_class_serializer_new();
    v8_class_instance_own(true, dropped, crate::object::js_object_alloc(0, 0) as usize);
    let read = v8_class_deserializer_new(vec![b'T', b'F']);
    v8_class_instance_own(false, read, crate::object::js_object_alloc(0, 0) as usize);
    assert!(v8_class_deserializer_read_value(read).is_some());
    v8_class_serializer_write_uint32(kept, 1);
    v8_class_serializer_write_uint32(dropped, 2);

    let trace = collect_minor_trace(GcTriggerKind::Direct);
    assert_young_collection(&trace);
    assert!(
        crate::gc::kept_in_place(
            kept_root.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
            kept_object
        ),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(
            reading_root.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
            reading_object
        ),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    // The dead ids name nothing: no bytes, and the read is the `undefined` of
    // a receiver that is no instance instead of the `F` still in the buffer.
    assert!(v8_class_serializer_release(dropped).is_empty());
    let gone = v8_class_deserializer_read_value(read).expect("no failure");
    assert_eq!(gone.to_bits(), crate::value::TAG_UNDEFINED);

    // The kept state follows its object, and an id is never given out twice.
    gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(v8_class_serializer_release(kept), [1]);
    let rest = v8_class_deserializer_read_value(reading).expect("the second value");
    assert_eq!(rest.to_bits(), crate::value::TAG_FALSE);
    assert!(v8_class_serializer_new() > dropped);
}

#[test]
fn a_revoked_proxy_is_refused_without_a_read() {
    let _guard = CopyingNurseryTestGuard::new(0);
    register_runtime_handle_root_scanner_for_tests();
    let scope = RuntimeHandleScope::new();
    let object = || js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let target = scope.root_nanbox_f64(object());
    let handler = scope.root_nanbox_f64(object());
    let proxy = crate::proxy::js_proxy_new(target.get_nanbox_f64(), handler.get_nanbox_f64());
    let proxy = scope.root_nanbox_f64(proxy);
    crate::proxy::js_proxy_revoke(proxy.get_nanbox_f64());
    let refused = crate::exception::catch_js_throw(|| {
        crate::node_v8::js_v8_serialize(proxy.get_nanbox_f64());
    });
    let error = crate::value::js_nanbox_get_pointer(refused.expect_err("it is refused"));
    let message = crate::error::js_error_get_message(error as *mut crate::error::ErrorHeader);
    let message = crate::value::js_nanbox_string(message as i64);
    assert_eq!(
        crate::builtins::format_jsvalue(message, 0),
        "null could not be cloned."
    );
}
