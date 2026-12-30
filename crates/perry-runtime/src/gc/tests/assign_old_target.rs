//! `Object.assign` onto an old object that takes the keys through its layout
//! (`object::assign::copy_positional_source`): the slots of the added keys
//! remember the target, so a copying minor keeps the young values and rewrites
//! the slots. The key the target holds already gets a number, which remembers
//! nothing.

use super::super::*;
use super::support::*;
use crate::object::{ObjectHeader, js_object_alloc_plain, js_object_set_field_by_name};
use crate::string::intern_ascii_literal;

// Of 6 to 8 bytes: a learned step names such a key by its bytes, a longer one
// by the address of its string, and is dropped when a collection moves that.
const KEYS: [&[u8]; 3] = [b"asgOldA", b"asgOldB", b"asgOldC"];

unsafe fn array_holding(value: f64) -> f64 {
    let array = crate::array::js_array_push_f64(crate::array::js_array_alloc(1), value);
    f64::from_bits(ptr_bits(array as usize))
}

unsafe fn plain(values: &[f64]) -> *mut ObjectHeader {
    let object = js_object_alloc_plain(4);
    for (key, value) in KEYS.iter().zip(values) {
        js_object_set_field_by_name(object, intern_ascii_literal(key), *value);
    }
    object
}

/// The slots of `target` that hold a young value, and those of them that the
/// next minor would not visit.
unsafe fn young_slots(target: usize) -> OldYoungEdgeVerifyStats {
    let mut stats = OldYoungEdgeVerifyStats::default();
    let snapshot = remembered_dirty_snapshot::<true>();
    let header = header_from_user_ptr(target as *const u8) as *mut GcHeader;
    verify_old_young_parent_slots_covered(&snapshot, &mut stats, header, true);
    stats
}

#[test]
fn an_old_target_keeps_the_young_values_an_assignment_gives_it() {
    let _guard = CopyingNurseryTestGuard::new(3);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    unsafe {
        // The layouts of the target and of the source and the steps between
        // them are old too when the assignment runs.
        let held = [1.0, 2.0, 3.0].map(|value| array_holding(value));
        js_shadow_slot_set(1, ptr_bits(plain(&held) as usize));
        js_shadow_slot_set(2, ptr_bits(plain(&[10.0, held[1], held[2]]) as usize));
        js_shadow_slot_set(0, ptr_bits(plain(&held[..1]) as usize));
        promote_young_space_for_tests();
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert!(trace.copying_nursery.eligible, "premise: a minor copies");
        let target_bits = js_shadow_slot_get(0);
        let target = (target_bits & POINTER_MASK) as usize;
        assert_eq!(
            crate::arena::classify_heap_generation(target),
            crate::arena::HeapGeneration::Old,
            "premise: an old target"
        );
        let source = plain(&[10.0, array_holding(20.0), array_holding(30.0)]);
        let read = |at: usize| {
            crate::object::js_object_get_field_by_name(
                target as *const ObjectHeader,
                intern_ascii_literal(KEYS[at]),
            )
            .bits()
        };
        assert_eq!(remembered_set_size(), 0, "premise: nothing is remembered");
        let hits = crate::object::test_transition_fast_hits();
        crate::object::js_object_assign_one(
            f64::from_bits(target_bits),
            f64::from_bits(ptr_bits(source as usize)),
        );
        assert_eq!(
            crate::object::test_transition_fast_hits() - hits,
            2,
            "premise: both added keys take the target's layout"
        );
        assert_eq!(f64::from_bits(read(0)), 10.0);
        let before = [1, 2].map(read);
        let young = young_slots(target);
        assert_eq!(young.checked_old_to_young_edges, 2, "premise: two values");
        let fields = target + std::mem::size_of::<ObjectHeader>();
        assert_eq!(
            young.missing_edges,
            0,
            "slots of added keys the target is not remembered for, the first is slot {:?}",
            young.first_missing.map(|edge| (edge.slot - fields) / 8)
        );
        let trace = collect_minor_trace(GcTriggerKind::Direct);
        assert!(trace.copying_nursery.eligible, "premise: a copying minor");
        assert_eq!(js_shadow_slot_get(0), target_bits, "the target stays");
        for (at, value) in [20.0, 30.0].into_iter().enumerate() {
            let bits = read(at + 1);
            assert_ne!(bits, before[at], "premise: value {at} was copied");
            let array = (bits & POINTER_MASK) as *const crate::array::ArrayHeader;
            let header = header_from_user_ptr(array.cast());
            assert_eq!((*header).gc_flags & GC_FLAG_FORWARDED, 0, "a live array");
            assert_eq!(crate::array::js_array_get_f64(array, 0), value);
        }
    }
}

/// The same onto an old object whose keys are in an overflow table: the held
/// key's word and the added entries belong to the table, which may be another
/// one after the copy.
#[test]
fn an_old_table_keeps_the_young_values_an_assignment_gives_it() {
    let _guard = CopyingNurseryTestGuard::new(3);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    gc_register_mutable_root_scanner(crate::object::scan_transition_cache_roots_mut);
    unsafe {
        // Room in the table for the added keys, or none.
        for full in [false, true] {
            js_shadow_slot_set(0, ptr_bits(js_object_alloc_plain(0) as usize));
            let free = || {
                let object = (js_shadow_slot_get(0) & POINTER_MASK) as *const ObjectHeader;
                let table = crate::object::overflow::table(object);
                (*table).capacity - (*table).length
            };
            for at in 0..64 {
                if at > 0 && (!full || free() == 0) {
                    break;
                }
                let name = if at == 0 {
                    KEYS[0].to_vec()
                } else {
                    format!("asgTab{at}").into_bytes()
                };
                crate::object::property_ops::put_value::js_put_value_set_dynamic(
                    crate::object::shapes::ordinary_dir_addr(),
                    f64::from_bits(js_shadow_slot_get(0)),
                    f64::from_bits(
                        crate::JSValue::string_ptr(crate::string::js_string_from_bytes(
                            name.as_ptr(),
                            name.len() as u32,
                        ))
                        .bits(),
                    ),
                    at as f64,
                    1,
                );
            }
            assert_eq!(free() == 0, full, "premise: the room in the table");
            js_shadow_slot_set(2, ptr_bits(plain(&[1.0, 2.0, 3.0]) as usize));
            promote_young_space_for_tests();
            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert!(trace.copying_nursery.eligible, "premise: a minor copies");
            let target_bits = js_shadow_slot_get(0);
            let target = (target_bits & POINTER_MASK) as usize;
            let old = |at: usize| {
                crate::arena::classify_heap_generation(at) == crate::arena::HeapGeneration::Old
            };
            let table = || crate::object::overflow::table(target as *const ObjectHeader) as usize;
            assert!(old(target), "premise: an old target");
            assert!(
                table() != 0 && old(table()),
                "premise: an old overflow table"
            );
            let source = plain(&[
                array_holding(10.0),
                array_holding(20.0),
                array_holding(30.0),
            ]);
            let read = |at: usize| {
                crate::object::js_object_get_field_by_name(
                    target as *const ObjectHeader,
                    intern_ascii_literal(KEYS[at]),
                )
                .bits()
            };
            let first = table();
            crate::object::js_object_assign_one(
                f64::from_bits(target_bits),
                f64::from_bits(ptr_bits(source as usize)),
            );
            let grown = table() != first;
            assert_eq!(grown, full, "premise: the table that grows");
            let before = [0, 1, 2].map(read);
            if !grown {
                let young = young_slots(table());
                assert_eq!(young.checked_old_to_young_edges, 3, "premise: three");
                assert_eq!(young.missing_edges, 0, "an entry is not remembered");
            } else {
                // The new table is young: its entries owe nothing, and the
                // record of the object that names the table is remembered.
                assert!(!old(table()), "premise: a young table");
                let object = target as *const ObjectHeader;
                let meta = crate::meta_read!(crate::meta_obj_runtime_born!(object as *mut _));
                assert!(old(meta as usize), "premise: an old record");
                let young = young_slots(meta as usize);
                assert_eq!(young.checked_old_to_young_edges, 1, "premise: the table");
                assert_eq!(young.missing_edges, 0, "the new table is not remembered");
            }
            let trace = collect_minor_trace(GcTriggerKind::Direct);
            assert!(trace.copying_nursery.eligible, "premise: a copying minor");
            assert_eq!(js_shadow_slot_get(0), target_bits, "the target stays");
            for (at, value) in [10.0, 20.0, 30.0].into_iter().enumerate() {
                let bits = read(at);
                assert_ne!(bits, before[at], "premise: value {at} was copied");
                let array = (bits & POINTER_MASK) as *const crate::array::ArrayHeader;
                let header = header_from_user_ptr(array.cast());
                assert_eq!((*header).gc_flags & GC_FLAG_FORWARDED, 0, "a live array");
                assert_eq!(crate::array::js_array_get_f64(array, 0), value);
            }
        }
    }
}
