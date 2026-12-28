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
fn a_serializer_knows_an_array_that_grew_before_a_full_collection() {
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
