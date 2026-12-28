//! The stamp funnel keeps admission, proof retirement and carrier publication live.

use super::super::*;
use super::support::{CopyingNurseryTestGuard, collect_minor_trace, ptr_bits};
use crate::object::shapes;

#[test]
fn locked_prototype_stamp_refuses_before_the_header_changes() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_collect = crate::gc::GcSuppressScope::new();
    unsafe {
        let proto = crate::object::js_object_alloc(0, 2);
        let donor = crate::object::js_object_alloc(0, 2);
        let key = crate::string::js_string_from_bytes(b"stamp_guard".as_ptr(), 11);
        let added = crate::string::js_string_from_bytes(b"stamp_added".as_ptr(), 11);
        for obj in [proto, donor] {
            crate::object::js_object_set_field_by_name(obj, key, 1.0);
        }
        crate::object::js_object_set_field_by_name(donor, added, 2.0);
        let target = shapes::object_shape_stamp(donor);
        crate::object::builtin_proto::seal_object(proto, perry_abi::BuiltinProto::Object);
        assert!(crate::object::proto_validity::object_is_marked_prototype(
            proto as usize
        ));
        let before = (*proto).parent_class_id;
        assert_ne!(before, target.0, "premise: the stamp changes the key set");
        let result = crate::exception::catch_js_throw(|| {
            shapes::stamp_object_shape_id_with_carrier_note(proto, target);
        });
        assert!(
            result.is_err(),
            "the locked prototype must refuse the stamp"
        );
        assert_eq!(
            (*proto).parent_class_id,
            before,
            "refusal precedes publication"
        );
        assert_eq!(crate::object::object_keys(proto).count(), 1);
    }
}
