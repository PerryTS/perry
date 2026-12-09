//! Incremental-mark write-barrier tests: stores into an already-marked
//! parent (object field, array element, closure capture/prototype, Map/Set
//! external slots) must mark the child, plus the mark-invariant verifier and
//! the barrier-inactive fallback. Split out of `gc/tests/barrier.rs` to stay
//! under the 2,000-line cap (#10750).

use super::*;

fn assert_marked_user_ptr(ptr: usize, label: &str) {
    unsafe {
        let header = header_from_user_ptr(ptr as *const u8);
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(header)),
            0,
            "{label} should be marked by the active incremental barrier"
        );
    }
}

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

/// SATB form of the closure-capture barrier test: no insertion half shades the
/// stored child; overwriting a capture while a full cycle marks logs the word
/// the capture drops, so a child held only there at the snapshot survives.
#[test]
fn test_incremental_barrier_marks_closure_capture_store() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let old_child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let new_child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let closure = js_closure_alloc(crate::fn_info!(test_captured_singleton_func, 0), 1);
    crate::closure::js_closure_set_capture_ptr(closure, 0, old_child as i64);
    mark_user_ptr(closure as usize);
    let valid_ptrs = build_valid_pointer_set();
    {
        let _barrier = IncrementalMarkBarrierTestGuard::new(&valid_ptrs);
        assert!(crate::gc::barrier::satb::satb_marking());
        crate::closure::js_closure_set_capture_ptr(closure, 0, new_child as i64);
        let logged = crate::gc::barrier::satb::satb_logged_for_tests();
        assert!(
            logged
                .iter()
                .any(|&w| w & crate::value::POINTER_MASK == old_child as u64),
            "the capture store logs the child it drops"
        );
        assert!(
            !logged
                .iter()
                .any(|&w| w & crate::value::POINTER_MASK == new_child as u64),
            "SATB has no insertion half: the stored child is not logged"
        );
    }
    clear_mark_user_ptr(closure as usize);
    clear_marks();
    remembered_set_clear();
}

#[test]
fn test_mark_invariant_verifier_rejects_incremental_barrier_bypass() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
    clear_marks();
    let child = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (obj, fields) = unsafe { alloc_old_test_object(1) };
    mark_user_ptr(obj as usize);
    unsafe {
        *fields = ptr_bits(child);
    }

    let result = crate::test_support::child_unwind(verify_marked_heap_no_unmarked_children);

    assert!(
        result.is_err(),
        "raw pointer-capable stores into marked parents must fail the mark verifier"
    );
    clear_mark_user_ptr(obj as usize);
    clear_marks();
    remembered_set_clear();
}

#[test]
fn test_store_outside_incremental_mark_keeps_generational_behavior_only() {
    let _guard = GcTestIsolationGuard::new();
    reset_remembered_set();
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
    assert!(
        remembered_set_size() > 0,
        "inactive incremental barrier must leave old-to-young remembered-set behavior intact"
    );
    clear_marks();
    remembered_set_clear();
}
