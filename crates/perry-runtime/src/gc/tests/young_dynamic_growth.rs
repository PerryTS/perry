//! First dynamic-key growth publishes Object -> ObjectMeta -> overflow edges.
//! Both holder generations matter independently; a copying minor must follow
//! and rewrite the whole chain even when young stores skip remembering.
use super::super::*;
use super::support::*;

fn owner() -> *mut crate::object::ObjectHeader {
    (js_shadow_slot_get(0) & POINTER_MASK) as *mut crate::object::ObjectHeader
}

fn check_first_dynamic_key(old_owner: bool, old_meta: bool) {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    let obj = crate::object::js_object_alloc(0, 0);
    js_shadow_slot_set(0, ptr_bits(obj as usize));
    if old_meta {
        unsafe {
            crate::object::object_meta_ensure(
                crate::meta_obj_runtime_born!(obj),
                crate::object::MetaReason::RuntimeHandle,
            )
        };
    }
    if old_owner {
        for _ in 0..8 {
            if crate::pheap::cell_of(owner() as usize)
                .is_some_and(|c| c.generation == crate::pheap::Gen::Old)
            {
                break;
            }
            let _ = collect_minor_trace(GcTriggerKind::Direct);
        }
        assert!(
            crate::pheap::cell_of(owner() as usize)
                .is_some_and(|c| c.generation == crate::pheap::Gen::Old)
        );
    }
    unsafe {
        let obj = owner();
        if old_meta {
            assert!(
                crate::pheap::cell_of((*obj).meta as usize)
                    .is_some_and(|c| c.generation == crate::pheap::Gen::Old)
            );
        } else {
            assert!(
                (*obj).meta.is_null(),
                "the add must install the first meta edge"
            );
        }
        let child = crate::object::js_object_alloc(0, 0);
        assert!(crate::pheap::is_young_cell(child as usize));
        let key = crate::string::js_string_from_bytes(b"dynamicGrowth".as_ptr(), 13);
        let atom = crate::string::property_atom_from_value(crate::JSValue::string_ptr(key).bits());
        reset_remembered_set();
        let slot = crate::object::overflow::insert_key_bits(obj, atom, ptr_bits(child as usize), 0);
        let meta = (*obj).meta;
        let table = (*meta).overflow as usize;
        assert!(crate::pheap::is_young_cell(table));
        if old_owner {
            assert!(
                crate::pheap::remset_len() > 0,
                "the old holder must remember its new young edge"
            );
        } else {
            assert!(crate::pheap::is_young_cell(meta as usize));
        }
        if old_owner {
            // The page heap record names the holder that took the young cell.
            let (parent, kid) = if old_meta {
                (meta as usize, table)
            } else {
                (obj as usize, meta as usize)
            };
            assert_remembered_parent_keeps(parent, kid, "first dynamic key of an old holder");
        } else {
            let _ = collect_minor_trace(GcTriggerKind::Direct);
        }
        let after = owner();
        assert_eq!(after, obj);
        assert_eq!((*after).meta, meta);
        assert!(
            crate::gc::kept_in_place((*(*after).meta).overflow as usize, table),
            "page heap: the value must name the same cell after the call, and a collection must have reached it"
        );
        let child_after = crate::object::overflow::get(after, slot).unwrap() & POINTER_MASK;
        assert_eq!(child_after, child as u64, "the table still names its value");
        assert!(
            crate::gc::collection_reached(child as usize),
            "the young collection must reach the value through the table"
        );
    }
}

#[test]
fn old_receiver_remembers_its_first_metadata_edge() {
    check_first_dynamic_key(true, false);
}

#[test]
fn old_metadata_remembers_its_first_overflow_edge() {
    check_first_dynamic_key(true, true);
}
