//! VMARK1: the `PERRY_GC_VERIFY_MARK` probe of a copied minor counts an
//! unmarked child as about to be freed only where the minor frees unmarked
//! objects. A survivor naming an old object is a live edge: the minor neither
//! marks nor frees old objects.
use super::*;
use crate::gc::copying::copied_minor_reclaims;
use crate::gc::verify::{
    verify_marked_object_child_marks, verify_marked_object_child_marks_reclaimed_by,
    MarkInvariantVerifyStats,
};

#[test]
fn copied_minor_mark_probe_counts_young_children_not_old_ones() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let (old, _) = unsafe { alloc_old_test_object(0) };
    let old = old as usize;
    let young = young_leaf();
    let arr = crate::array::js_array_alloc(4);
    let arr = crate::array::js_array_push_f64(arr, f64::from_bits(ptr_bits(old)));
    let arr = crate::array::js_array_push_f64(arr, f64::from_bits(string_bits(young)));
    js_shadow_slot_set(0, ptr_bits(arr as usize));
    assert!(
        crate::arena::pointer_in_old_gen(old),
        "fixture: an old child"
    );
    assert!(
        crate::arena::pointer_in_nursery(young),
        "fixture: a young child"
    );
    let ptrs = CopyingPointerSet::new();
    assert!(
        !copied_minor_reclaims(&ptrs, old),
        "a minor never frees an old object"
    );
    assert!(
        copied_minor_reclaims(&ptrs, young),
        "a minor frees an unmarked young object"
    );
    unsafe {
        let parent = header_from_user_ptr(arr as *const u8);
        let young_header = header_from_user_ptr(young as *const u8);
        crate::gc::mark_state::set_marked(parent);
        let probe = |stats: &mut MarkInvariantVerifyStats| {
            verify_marked_object_child_marks_reclaimed_by(stats, parent, |child| {
                copied_minor_reclaims(&ptrs, child)
            })
        };

        // Both children unmarked: only the young one is about to be freed.
        let mut stats = MarkInvariantVerifyStats::default();
        probe(&mut stats);
        assert_eq!(stats.checked_edges, 2);
        assert_eq!(
            stats.missing_edges, 1,
            "the unmarked young child is a swept-live edge"
        );
        assert_eq!(stats.first_missing.map(|m| m.child), Some(young));
        assert_eq!(
            stats.unreclaimed_children, 1,
            "the old child is counted, not reported"
        );

        // The minor reached the young child: nothing is about to be freed.
        crate::gc::mark_state::set_marked(young_header);
        let mut stats = MarkInvariantVerifyStats::default();
        probe(&mut stats);
        assert_eq!(stats.missing_edges, 0);
        assert_eq!(stats.unreclaimed_children, 1);

        // Twin: a cycle that frees every unmarked object (a full) still reports
        // the unmarked old child.
        let mut stats = MarkInvariantVerifyStats::default();
        verify_marked_object_child_marks(&mut stats, parent);
        assert_eq!(stats.missing_edges, 1);
        assert_eq!(stats.first_missing.map(|m| m.child), Some(old));

        crate::gc::mark_state::clear_marked(young_header);
        crate::gc::mark_state::clear_marked(parent);
    }
}
