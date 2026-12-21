//! R-EXACT-EDGE inside an open full: the exact answer covers only eden and
//! from-survivor children, which `move_young` colours as before; the open
//! full's own logic sits in the arms the exact answer never takes.

use super::*;
use crate::gc::copying_pointer_set::exact_edge_sabotage as sabotage;

#[test]
fn a_tagged_young_edge_takes_the_exact_answer_inside_an_open_full() {
    std::thread::spawn(|| unsafe {
        let _copying = CopyingNurseryTestGuard::new(1);
        let _tenuring = crate::gc::tenuring::set_survivals_for_test(
            crate::gc::tenuring::GC_TENURING_SURVIVALS_MAX,
        );
        let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        let _scan = ConservativeScanDisabledGuard::new();
        reset_global_roots();
        let _roots = ShadowAndGlobalRootResetGuard;
        promote_young_space_for_tests();
        let (old, _) = alloc_old_test_object(0);

        open_budgeted_full_past_snapshot();
        assert!(gc_budgeted_cycle_active(), "premise: the full is open");

        // Born inside the open full: a young parent with a young child and an
        // old one behind tagged words.
        let (parent, fields) = alloc_nursery_test_object(2);
        let child = young_leaf();
        let expected = {
            let s = child as *const crate::StringHeader;
            std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize)
                .to_vec()
        };
        fields.write(string_bits(child));
        fields.add(1).write(ptr_bits(old as usize));
        js_shadow_slot_set(0, ptr_bits(parent as usize));
        assert!(
            gc_budgeted_cycle_active(),
            "premise: the births left it open"
        );

        let minors = minors_in_cycle();
        let hits = sabotage::hits();
        let _ = gc_collect_minor();
        assert_eq!(
            minors_in_cycle(),
            minors + 1,
            "premise: the minor ran inside the open full"
        );
        assert!(gc_budgeted_cycle_active(), "the full is still open");
        assert_eq!(
            sabotage::hits() - hits,
            1,
            "the young child took the exact answer, the old one did not"
        );

        let parent_after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
        assert_ne!(parent_after, parent as usize, "the parent moved");
        let slots = (parent_after as *const u8)
            .add(std::mem::size_of::<crate::object::ObjectHeader>())
            as *const u64;
        let child_after = (slots.read() & POINTER_MASK) as usize;
        assert_ne!(child_after, child, "the child moved");
        let s = child_after as *const crate::StringHeader;
        assert_eq!(
            std::slice::from_raw_parts(crate::string::string_data(s), (*s).byte_len as usize),
            &expected[..]
        );
        assert_eq!(slots.add(1).read(), ptr_bits(old as usize));
    })
    .join()
    .expect("exact-edge open-full test thread must not panic")
}
