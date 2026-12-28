//! Shared generated/runtime Eden bumps must feed the pacer exactly once.
use super::*;
use crate::gc::{GC_HEADER_SIZE, GC_TYPE_STRING};

#[test]
fn zero_bound_birth_keeps_hidden_floor_slots_out_of_initialization() {
    tests::run_with_fresh_arenas(|| unsafe {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let proto = crate::object::js_object_alloc(0, 0);
        let proto_value = crate::value::js_nanbox_pointer(proto as i64);
        let mut zero_bound = false;
        for _ in 0..64 {
            let value = crate::object::js_object_create(proto_value);
            let obj =
                crate::value::js_nanbox_get_pointer(value) as *mut crate::object::ObjectHeader;
            if crate::object::object_live_slot_count(obj) == 0 {
                zero_bound = true;
                break;
            }
        }
        assert!(
            zero_bound,
            "fixture must leave the birth-width tracking period"
        );
        let state = js_inline_arena_state();
        sync_inline_arena_state();
        let expected = (*state).data.add((*state).offset + GC_HEADER_SIZE);
        let floor = crate::object::header::object_slot_at(
            expected as *mut crate::object::ObjectHeader,
            crate::object::header::meta_form_alloc_bytes(0) as u32,
        );
        let poison = 0x0123_4567_89ab_cdef;
        for i in 0..crate::object::INLINE_SLOT_FLOOR {
            // GC_STORE_AUDIT(POINTER_FREE): Fixture writes finite numeric poison0x0123456789abcdef into allocation slack before object birth; no JS pointer tag and later asserts slack never becomes a live slot.
            floor.add(i).write(poison);
        }
        let value = crate::object::js_object_create(proto_value);
        let obj = crate::value::js_nanbox_get_pointer(value) as *mut crate::object::ObjectHeader;
        assert_eq!(
            obj as *mut u8, expected,
            "fixture must reach the poisoned birth"
        );
        assert_eq!(crate::object::object_live_slot_count(obj), 0);
        for i in 0..crate::object::INLINE_SLOT_FLOOR {
            assert_eq!(
                floor.add(i).read(),
                poison,
                "zero-bound slack remains hidden"
            );
        }
        let key = crate::string::js_string_from_bytes(b"late".as_ptr(), 4);
        crate::object::js_object_set_field_by_name(obj, key, 73.0);
        assert_eq!(
            crate::object::js_object_get_field_by_name_f64(obj, key),
            73.0
        );
        assert_eq!(
            crate::array::js_array_length(crate::object::js_object_keys(obj)),
            1
        );
    });
}
