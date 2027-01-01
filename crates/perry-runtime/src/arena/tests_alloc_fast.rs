//! Shared generated/runtime Eden bumps must feed the pacer exactly once.
use super::*;
use crate::gc::GC_HEADER_SIZE;

#[test]
fn thread_exit_finalizes_owned_payloads_in_the_pending_runtime_burst() {
    tests::run_with_fresh_arenas(|| unsafe {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let before = crate::map::test_thread_map_side_deallocation_snapshot();
        let map = crate::map::js_map_alloc(8);
        assert!(!map.is_null());
        // The Map is in the open run: nothing has closed it since the birth.
        assert!(
            crate::pheap::cell_of(map as usize)
                .is_some_and(|cell| cell.generation == crate::pheap::Gen::New),
            "fixture must leave owned storage in a pending fast-path burst"
        );
        // Exercise Arena::drop directly, before test TLS destructors remove
        // the per-thread deallocation counter. The thread makes no further
        // JS allocations after taking out its Eden arena.
        let arena = ARENA.with(|cell| {
            std::mem::replace(
                &mut *cell.get(),
                Arena {
                    blocks: Vec::new(),
                    current: 0,
                    generation: HeapGeneration::Nursery,
                    space: HeapSpace::NurseryEden,
                    allocated_bytes: 0,
                    large_allocated_bytes: 0,
                    young_large_bytes: 0,
                },
            )
        });
        drop(arena);
        let after = crate::map::test_thread_map_side_deallocation_snapshot();
        assert_eq!(
            after.0,
            before.0 + 1,
            "Eden owns the header and its young store; its drop finalizes the store"
        );
        assert!(after.1 > before.1);
        let before = after;
        let old = OLD_ARENA.with(|cell| {
            let arena = &mut *cell.get();
            let empty = Arena {
                blocks: Vec::new(),
                current: 0,
                generation: HeapGeneration::Old,
                space: HeapSpace::Old,
                allocated_bytes: 0,
                large_allocated_bytes: 0,
                young_large_bytes: 0,
            };
            std::mem::replace(arena, empty)
        });
        drop(old);
        let after = crate::map::test_thread_map_side_deallocation_snapshot();
        assert_eq!(after, before, "nothing of the Map lives in the old arena");
    });
}

#[test]
fn zero_bound_birth_writes_its_hidden_floor_slots() {
    tests::run_with_fresh_arenas(|| unsafe {
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let proto = crate::object::js_object_alloc(0, 0);
        let proto_value = crate::value::js_nanbox_pointer(proto as i64);
        let mut last = None;
        for _ in 0..64 {
            let value = crate::object::js_object_create(proto_value);
            let obj =
                crate::value::js_nanbox_get_pointer(value) as *mut crate::object::ObjectHeader;
            if crate::object::object_live_slot_count(obj) == 0 {
                last = Some(obj);
                break;
            }
        }
        let last = last.expect("fixture must leave the birth-width tracking period");
        // The next birth of this size takes the next cell of the open run.
        let cell = crate::pheap::cell_of(last as usize).expect("a live object");
        let expected = cell.header.add(cell.bytes + GC_HEADER_SIZE);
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
                crate::value::TAG_UNDEFINED,
                "a birth writes the slots a later key add stores into"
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
