//! `Object.assign` onto an old object that takes the keys through its layout
//! (`object::assign::copy_positional_source`): the stores of the added keys
//! remember the target, so a young collection keeps the young values. The key
//! the target holds already gets a number, which remembers nothing.

use super::super::*;
use super::support::*;
use crate::object::{ObjectHeader, js_object_alloc_plain, js_object_set_field_by_name};
use crate::string::intern_ascii_literal;

// Of 6 to 8 bytes: a learned step names such a key by its bytes, a longer one
// by the address of its string.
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
        assert_parent_not_remembered(target, "premise: before the assignment");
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
        assert_remembered_parent_keeps(target, before, "the slots of the added keys");
        assert_eq!(js_shadow_slot_get(0), target_bits, "the target stays");
        for (at, value) in [20.0, 30.0].into_iter().enumerate() {
            let bits = read(at + 1);
            assert_eq!(bits, before[at], "value {at} stays");
            let array = (bits & POINTER_MASK) as *const crate::array::ArrayHeader;
            assert_eq!(crate::array::js_array_get_f64(array, 0), value);
        }
    }
}
