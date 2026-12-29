use super::super::*;
use super::support::*;

#[test]
fn test_gc_collect_minor_runs_without_panic() {
    // Smoke test: minor GC over an arena with a mix of nursery
    // and old-gen objects must complete without panic. Real
    // correctness is checked by the broader regression suite
    // (test_json_*.ts under PERRY_GEN_GC=1).
    let _y1 = crate::arena::arena_alloc_gc(64, 8, GC_TYPE_OBJECT);
    let _y2 = crate::arena::arena_alloc_gc(32, 8, GC_TYPE_STRING);
    let _o1 = crate::arena::arena_alloc_gc_old(64, 8, GC_TYPE_OBJECT);
    let _o2 = crate::arena::arena_alloc_gc_old(48, 8, GC_TYPE_ARRAY);
    let _ = gc_collect_minor();
    // Following collection runs interleave nicely (cleared marks).
    let _ = gc_collect_minor();
    let _ = gc_collect_minor();
}

#[test]
fn test_remembered_set_restores_live_old_young_after_full_gc() {
    reset_remembered_set();
    // Set up an old→young edge to populate the RS.
    let young = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_OBJECT) as usize;
    let (old, fields) = unsafe { alloc_old_test_object(1) };
    unsafe {
        *fields = POINTER_TAG | young as u64;
    }
    js_write_barrier_slot(
        POINTER_TAG | old as u64,
        fields as u64,
        POINTER_TAG | young as u64,
    );
    assert!(parent_remembered(old as usize));
    register_runtime_handle_root_scanner_for_tests();
    let scope = crate::gc::RuntimeHandleScope::new();
    let _rooted = scope.root_raw_mut_ptr(old);
    let twin = young_leaf();
    // `gc_collect_inner` answers with a young collection; ask for the full.
    let _ =
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Direct));
    assert_eq!(
        cell_generation(twin),
        None,
        "the full frees an unrooted twin"
    );
    assert_eq!(unsafe { *fields }, POINTER_TAG | young as u64);
    assert_eq!(
        cell_generation(young),
        Some(crate::pheap::Gen::Old),
        "a full leaves no young cell, so the live edge needs no listing"
    );
    assert_parent_not_remembered(old as usize, "after the full");
}

#[test]
fn test_clear_marks_resets_all() {
    // Allocate and mark some objects
    let ptr1 = gc_malloc(32, GC_TYPE_STRING);
    let ptr2 = gc_malloc(64, GC_TYPE_CLOSURE);

    unsafe {
        init_test_closure(ptr2);
        crate::gc::mark_state::set_marked(header_from_user_ptr(ptr1) as *mut GcHeader);
        crate::gc::mark_state::set_marked(header_from_user_ptr(ptr2) as *mut GcHeader);
    }

    clear_marks();

    unsafe {
        assert_eq!(
            crate::gc::mark_state::flags(header_from_user_ptr(ptr1)) & GC_FLAG_MARKED,
            0,
            "mark should be cleared on ptr1"
        );
        assert_eq!(
            crate::gc::mark_state::flags(header_from_user_ptr(ptr2)) & GC_FLAG_MARKED,
            0,
            "mark should be cleared on ptr2"
        );
    }
}

/// Issue #856: `mark_stack_roots` performs a `setjmp` into a `u64` register-snapshot
/// buffer, and `promise.rs` does a `setjmp` into an `i32` trap buffer. Both go through
/// `crate::ffi::setjmp::setjmp` with a libc-matching `*mut c_int` signature, so there is
/// one extern declaration; this test makes sure the GC stack-scan path keeps running
/// without crashing with it shared.
///
/// `gc_collect_inner` invokes `mark_stack_roots`, which is the
/// real production setjmp call site. The matching promise.rs
/// trap path is exercised by `crate::ffi::setjmp::tests` and by
/// any test that drains microtasks; the regression here is
/// specifically the GC half of the pair.
#[test]
fn test_issue_856_setjmp_stack_scan_does_not_crash() {
    // A few allocations so `mark_stack_roots` actually has
    // pointers to consider; the test is about the setjmp not
    // crashing, not about a specific mark outcome.
    let _ptr1 = gc_malloc(32, GC_TYPE_STRING);
    let ptr2 = gc_malloc(48, GC_TYPE_CLOSURE);
    let _ptr3 = gc_malloc(16, GC_TYPE_BIGINT);
    unsafe {
        init_test_closure(ptr2);
    }

    // Should complete cleanly. If the shared `_setjmp` extern is
    // mis-sized, libc will scribble past the 256-byte buffer in
    // `mark_stack_roots` and corrupt this frame's stack — the
    // test would crash long before reaching the assert.
    gc_collect_inner();

    // Sanity: GC ran (count advanced). We don't assert anything
    // about WHICH allocations survived — that's covered by other
    // tests.
    let count = GC_STATS.with(|s| s.borrow().collection_count);
    assert!(count > 0, "gc_collect_inner should bump collection_count");
}
