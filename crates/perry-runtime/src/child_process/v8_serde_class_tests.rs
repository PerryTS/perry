//! The class `Serializer` / `Deserializer` state behind `transferArrayBuffer`
//! and `getWireFormatVersion` (#15227).

use super::*;

fn array_buffer(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::ArrayBuffer, bytes)
}

#[test]
fn a_transferred_array_buffer_is_written_as_its_id_and_read_as_the_given_buffer() {
    let _gc = GcSuppressGuard::new();
    let source = array_buffer(&[1, 2, 3]);
    let ser = v8_class_serializer_new();
    v8_class_serializer_write_header(ser);
    v8_class_serializer_transfer_array_buffer(ser, 7, source);
    v8_class_serializer_write_value(ser, source);
    let bytes = v8_class_serializer_release(ser);
    // Header, then kArrayBufferTransfer and the id: none of the source bytes.
    assert_eq!(bytes, [TAG_VERSION, 15, TAG_ARRAY_BUFFER_TRANSFER, 7]);

    let target = array_buffer(&[9, 8, 7]);
    let de = v8_class_deserializer_new(bytes);
    assert_eq!(v8_class_deserializer_wire_format_version(de), 0);
    v8_class_deserializer_read_header(de);
    assert_eq!(v8_class_deserializer_wire_format_version(de), 15);
    v8_class_deserializer_transfer_array_buffer(de, 7, target);
    assert_eq!(
        v8_class_deserializer_read_value(de).map(f64::to_bits),
        Some(target.to_bits())
    );
    // A transfer id the receiving side never registered fails the read.
    let unregistered =
        v8_class_deserializer_new(vec![TAG_VERSION, 15, TAG_ARRAY_BUFFER_TRANSFER, 9]);
    v8_class_deserializer_read_header(unregistered);
    assert_eq!(v8_class_deserializer_read_value(unregistered), None);
}

#[test]
fn release_hands_the_bytes_over_and_keeps_the_references() {
    let _gc = GcSuppressGuard::new();
    let object = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let ser = v8_class_serializer_new();
    v8_class_serializer_write_value(ser, object);
    assert_eq!(v8_class_serializer_release(ser), [b'o', b'{', 0]);
    assert!(v8_class_serializer_release(ser).is_empty());
    v8_class_serializer_write_value(ser, object);
    assert_eq!(v8_class_serializer_release(ser), [b'^', 0]);
}

#[test]
fn reads_past_the_end_report_failure() {
    let de = v8_class_deserializer_new(Vec::new());
    assert_eq!(v8_class_deserializer_read_uint32(de), None);
    assert_eq!(v8_class_deserializer_read_uint64(de), None);
    assert_eq!(v8_class_deserializer_read_double(de), None);
    assert_eq!(v8_class_deserializer_read_raw_bytes(de, 1), None);
    assert_eq!(
        v8_class_deserializer_read_raw_bytes(de, 0),
        Some(Vec::new())
    );
}

#[test]
fn a_deserializer_drops_its_values_once_it_read_everything() {
    let _gc = GcSuppressGuard::new();
    let held = |id: usize| DESERIALIZERS.with(|d| d.borrow().get(id).unwrap().id_table.len());
    let de = v8_class_deserializer_new(vec![TAG_BEGIN_JS_OBJECT, TAG_END_JS_OBJECT, 0, b'^', 0]);
    assert!(v8_class_deserializer_read_value(de).is_some());
    assert_eq!(held(de), 1);
    assert!(v8_class_deserializer_read_value(de).is_some());
    assert_eq!(held(de), 0);
}
