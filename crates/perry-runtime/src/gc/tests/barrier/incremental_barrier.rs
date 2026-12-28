//! Incremental-mark write-barrier tests: stores into an already-marked
//! parent (object field, array element, closure capture/prototype, Map/Set
//! external slots) must mark the child, plus the mark-invariant verifier and
//! the barrier-inactive fallback. Split out of `gc/tests/barrier.rs` to stay
//! under the 2,000-line cap (#10750).

use super::*;

fn mark_user_ptr(ptr: usize) {
    unsafe {
        let header = header_from_user_ptr(ptr as *const u8);
        crate::gc::mark_state::set_marked(header);
    }
}

fn clear_mark_user_ptr(ptr: usize) {
    unsafe {
        let header = header_from_user_ptr(ptr as *const u8);
        crate::gc::mark_state::clear_marked(header);
    }
}

#[test]
fn test_store_outside_incremental_mark_keeps_generational_behavior_only() {
    let _guard = GcTestIsolationGuard::new();
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    clear_marks();
    assert!(!incremental_mark_barrier_active());
    let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (obj, fields) = unsafe { alloc_old_test_object(1) };

    runtime_store_jsvalue_slot(obj as usize, fields as usize, 0, ptr_bits(child));

    unsafe {
        let child_header = header_from_user_ptr(child as *const u8);
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(child_header)),
            0,
            "inactive incremental barrier must not mark the stored child"
        );
    }
    assert_remembered_parent_keeps(
        obj as usize,
        child,
        "a store outside a marking window keeps the generational record",
    );
    clear_marks();
}
