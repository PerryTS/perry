//! A method read off a Buffer is the function its prototype chain holds, never a
//! closure bound to the name: such a closure keeps a pointer into the key
//! string, which a collection can move or free before the call.

use super::support::*;

/// A Buffer reads `hasOwnProperty`, by name and by computed key, as the very
/// function its prototype chain holds: no closure, so no name to capture.
#[test]
fn a_byte_view_method_read_binds_no_name() {
    let _guard = GcTestIsolationGuard::new();

    unsafe {
        let buf = crate::buffer::buffer_alloc(8);
        let view = crate::value::js_nanbox_pointer(buf as i64);
        let key = crate::string::js_string_from_bytes(b"hasOwnProperty".as_ptr(), 14);
        let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());
        let proto = crate::object::js_object_get_prototype_of(view);
        let held = crate::object::method_call::spec_get_value(proto, b"hasOwnProperty");
        let read =
            crate::object::js_object_get_field_by_name(buf as *const crate::ObjectHeader, key);
        assert_eq!(
            read.bits(),
            held.to_bits(),
            "a read by name is the chain's function"
        );
        let computed =
            crate::object::js_object_get_index_polymorphic(view.to_bits() as i64, key_value);
        assert_eq!(
            computed.to_bits(),
            held.to_bits(),
            "so is a computed-key read"
        );
        let addr = crate::value::js_nanbox_get_pointer(computed) as usize;
        assert_ne!(
            (*(addr as *const crate::ClosureHeader)).code(),
            crate::closure::BOUND_METHOD_FUNC_PTR,
            "and it is no closure bound to the name"
        );
    }
}

/// #10527: `Buffer.prototype` methods read off a Buffer instance (both dot
/// access and computed-key access) return the canonical `Buffer.prototype`
/// closure — identical across repeated reads and across instances, with no
/// per-read bound closure or captured key pointer.
#[test]
fn buffer_prototype_method_reads_return_canonical_prototype_closure() {
    crate::typedarray_hook_slots::install();
    let _guard = GcTestIsolationGuard::new();

    let b1 = crate::buffer::buffer_alloc(8);
    let b2 = crate::buffer::buffer_alloc(8);
    let key = crate::string::js_string_from_bytes(b"readUInt8".as_ptr(), 9);
    let key_value = f64::from_bits(crate::value::js_nanbox_string(key as i64).to_bits());

    let proto = crate::value::JSValue::from_bits(
        crate::object::native_module::buffer_original_prototype_value().to_bits(),
    )
    .as_pointer::<crate::ObjectHeader>();
    let proto_fn = crate::object::js_object_get_field_by_name(proto, key);

    let dot1 = crate::object::js_object_get_field_by_name(b1 as *const crate::ObjectHeader, key);
    let dot2 = crate::object::js_object_get_field_by_name(b2 as *const crate::ObjectHeader, key);
    let comp1 = crate::value::JSValue::from_bits(
        crate::object::js_object_get_index_polymorphic(
            crate::value::js_nanbox_pointer(b1 as i64).to_bits() as i64,
            key_value,
        )
        .to_bits(),
    );
    let comp2 = crate::value::JSValue::from_bits(
        crate::object::js_object_get_index_polymorphic(
            crate::value::js_nanbox_pointer(b2 as i64).to_bits() as i64,
            key_value,
        )
        .to_bits(),
    );

    assert!(proto_fn.is_pointer());
    assert_eq!(dot1.bits(), proto_fn.bits());
    assert_eq!(dot2.bits(), proto_fn.bits());
    assert_eq!(comp1.bits(), proto_fn.bits());
    assert_eq!(comp2.bits(), proto_fn.bits());
}
