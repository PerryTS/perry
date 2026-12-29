use super::super::*;
use super::support::*;

fn reset_old_reclaim_pressure() {
    let old_in_use = crate::arena::old_gen_in_use_bytes();
    GC_LAST_OLD_RECLAIM_IN_USE_BYTES.with(|bytes| bytes.set(old_in_use));
    GC_OLD_RECLAIM_PENDING.with(|pending| pending.set(false));
}

fn remembered_maintenance_entry_count() -> usize {
    let external_dirty =
        EXTERNAL_DIRTY_SLOT_PAGES.with(|s| s.borrow().values().map(Vec::len).sum::<usize>());
    let fallback = REMEMBERED_SET.with(|s| s.borrow().len());
    external_dirty + fallback
}

fn external_dirty_slot_page_count() -> usize {
    EXTERNAL_DIRTY_SLOT_PAGES.with(|s| s.borrow().len())
}

fn seed_remembered_reclaim_entries() {
    EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
        let mut pages = s.borrow_mut();
        pages.insert(0x3000, vec![0x3010, 0x3020, 0x3030]);
        pages.insert(0x4000, vec![0x4010, 0x4020]);
    });
    REMEMBERED_SET.with(|s| {
        let mut headers = s.borrow_mut();
        headers.insert(0x5010);
        headers.insert(0x5020);
        headers.insert(0x5030);
    });
}

fn seed_external_dirty_slot_page_buckets(count: usize) {
    EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
        let mut pages = s.borrow_mut();
        for index in 0..count {
            let headers = if index % 2 == 0 {
                Vec::new()
            } else {
                vec![0x8000 + index * 0x10]
            };
            pages.insert(0x7000 + index, headers);
        }
    });
}

fn seed_conservative_pins(count: usize) {
    CONS_PINNED.with(|s| {
        let mut pinned = s.borrow_mut();
        for index in 0..count {
            pinned.insert(0x6000 + index * 0x10);
        }
    });
}

fn budgeted_step_until_phase(target: GcCyclePhase) -> JsGcStepResult {
    let mut status = JsGcStepResult::default();
    for _ in 0..500_000 {
        let current = js_gc_step_status(&mut status);
        if current == JS_GC_STEP_STATUS_ACTIVE && status.phase == target.ffi_code() {
            return status;
        }
        let stepped = js_gc_step_work_units(1, &mut status);
        if stepped == JS_GC_STEP_STATUS_ACTIVE && status.phase == target.ffi_code() {
            return status;
        }
        assert_ne!(
            stepped, JS_GC_STEP_STATUS_COMPLETED,
            "budgeted cycle completed before reaching phase {target:?}"
        );
    }
    panic!("budgeted cycle did not reach phase {target:?}");
}

fn complete_incremental_sweep(sweep: &mut IncrementalSweepState) -> SweepTraceStats {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    for _ in 0..500_000 {
        if sweep.step(1) {
            return sweep.stats();
        }
    }
    panic!("incremental sweep did not complete within step limit");
}

fn realloc_until_header_moves(mut ptr: *mut u8) -> *mut u8 {
    let original_header = unsafe { header_from_user_ptr(ptr as *const u8) };
    for payload_size in [
        1024 * 1024,
        4 * 1024 * 1024,
        16 * 1024 * 1024,
        64 * 1024 * 1024,
    ] {
        ptr = gc_realloc(ptr, payload_size);
        let current_header = unsafe { header_from_user_ptr(ptr as *const u8) };
        if current_header != original_header {
            return ptr;
        }
    }
    panic!("test requires gc_realloc to move the malloc header");
}

#[test]
fn malloc_sweep_pauses_mid_list_and_eventually_frees_dead_malloc() {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    // #7056: this exercises the BUDGETED/incremental stepper, which the
    // shipped default now bypasses — scavenge defers alloc-point
    // collections to a precise safepoint instead of starting a cycle here.
    // Pin legacy pacing so the test keeps asserting the path it was written
    // for; the new default's behaviour is asserted by the probe matrix.
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    let live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(live_malloc);
        crate::gc::mark_state::set_marked(
            header_from_user_ptr(live_malloc as *const u8) as *mut GcHeader
        );
    }
    let dead_headers = allocate_dead_malloc_churn_headers(32);

    let mut sweep = IncrementalSweepState::new(false, false, None, true, false);
    assert!(!sweep.step(1));
    assert!(
        tracked_malloc_headers_matching(&dead_headers) > 0,
        "tiny malloc sweep budget should pause before freeing all dead objects"
    );

    for _ in 0..500_000 {
        if sweep.step(1) {
            break;
        }
    }

    assert!(malloc_user_ptr_tracked(live_malloc));
    assert_eq!(tracked_malloc_headers_matching(&dead_headers), 0);
    assert!(sweep.stats().freed_bytes > 0);
}

#[test]
fn budgeted_malloc_sweep_revalidates_live_malloc_moved_by_realloc() {
    // #7056: this exercises the BUDGETED/incremental stepper, which the
    // shipped default now bypasses — scavenge defers alloc-point
    // collections to a precise safepoint instead of starting a cycle here.
    // Pin legacy pacing so the test keeps asserting the path it was written
    // for; the new default's behaviour is asserted by the probe matrix.
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();

    let mut live_malloc = gc_malloc(
        std::mem::size_of::<crate::closure::ClosureHeader>(),
        GC_TYPE_CLOSURE,
    );
    unsafe {
        init_test_closure(live_malloc);
    }
    js_shadow_slot_set(0, ptr_bits(live_malloc as usize));
    // The sweep visits the newest allocation first.
    let dead_headers = allocate_dead_malloc_churn_headers(32);
    GC_NEXT_MALLOC_TRIGGER.with(|trigger| trigger.set(malloc_object_count().saturating_sub(1)));
    gc_check_trigger();

    let mut status = budgeted_step_until_phase(GcCyclePhase::Sweep);
    assert_eq!(status.phase, GcCyclePhase::Sweep.ffi_code());
    assert_eq!(
        js_gc_step_work_units(1, &mut status),
        JS_GC_STEP_STATUS_ACTIVE
    );
    assert_eq!(
        status.phase,
        GcCyclePhase::Sweep.ffi_code(),
        "one host work unit should leave malloc sweep paused"
    );

    let old_header = unsafe { header_from_user_ptr(live_malloc as *const u8) };
    unsafe {
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(old_header)),
            0,
            "live malloc root should be marked before sweep reaches it"
        );
    }
    live_malloc = realloc_until_header_moves(live_malloc);
    js_shadow_slot_set(0, ptr_bits(live_malloc as usize));
    let new_header = unsafe { header_from_user_ptr(live_malloc as *const u8) };
    assert!(
        crate::gc::kept_in_place(new_header, old_header),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    unsafe {
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(new_header)),
            0,
            "gc_realloc should preserve the mark bit until sweep clears it"
        );
    }

    let completed = complete_budgeted_gc_cycle();
    assert_eq!(completed.status, JS_GC_STEP_STATUS_COMPLETED);
    assert!(malloc_user_ptr_tracked(live_malloc));
    assert_eq!(tracked_malloc_headers_matching(&dead_headers), 0);
    assert_eq!(js_shadow_slot_get(0) & POINTER_MASK, live_malloc as u64);
    unsafe {
        assert_eq!(
            u8::from(crate::gc::mark_state::is_marked(new_header)),
            0,
            "resumed sweep must clear the moved malloc header's mark bit"
        );
    }
}

#[test]
fn arena_sweep_pauses_before_block_cleanup_and_preserves_live_objects() {
    // #7056: this exercises the BUDGETED/incremental stepper, which the
    // shipped default now bypasses — scavenge defers alloc-point
    // collections to a precise safepoint instead of starting a cycle here.
    // Pin legacy pacing so the test keeps asserting the path it was written
    // for; the new default's behaviour is asserted by the probe matrix.
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    clear_marks();
    clear_mark_seeds();

    let live = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_STRING) as usize;
    unsafe {
        crate::gc::mark_state::set_marked(header_from_user_ptr(live as *const u8) as *mut GcHeader);
    }
    js_shadow_slot_set(0, ptr_bits(live));

    for _ in 0..8 * crate::arena::BLOCK_SIZE / (8 * 1024) {
        let _ = crate::arena::arena_alloc_gc(8 * 1024, 8, GC_TYPE_STRING);
    }
    let in_use_after_alloc = crate::arena::arena_in_use_bytes();

    let mut sweep = IncrementalSweepState::new(true, false, None, false, true);
    assert!(
        !sweep.step(1),
        "first tiny step should only enter arena sweep"
    );
    assert!(
        !sweep.step(1),
        "arena object sweep should pause before block cleanup"
    );
    assert_eq!(
        crate::arena::arena_in_use_bytes(),
        in_use_after_alloc,
        "partial object sweep must not reset blocks before cleanup"
    );

    let stats = complete_incremental_sweep(&mut sweep);
    assert!(stats.reset_blocks > 0);
    assert!(stats.freed_bytes > 0);
    assert!(
        crate::arena::arena_in_use_bytes() < in_use_after_alloc,
        "completed cleanup should reclaim empty general blocks"
    );
    unsafe {
        let live_header = header_from_user_ptr(live as *const u8);
        assert_eq!((*live_header).obj_type, GC_TYPE_STRING);
        assert_eq!(u8::from(crate::gc::mark_state::is_marked(live_header)), 0);
    }
    assert_eq!(js_shadow_slot_get(0) & POINTER_MASK, live as u64);
}

/// A dead young object stays in its block until a minor or the block cleanup
/// resets the block. The full sweep that finds it dead must retire its header,
/// so the next full neither finalizes it again nor counts its bytes as freed
/// again. Before the fix every full re-counted the young residue of the
/// earlier ones, and the idle reducer priced an idle heap's fulls by it.
#[test]
fn full_sweep_frees_a_dead_young_object_once() {
    let _legacy_pacing = crate::gc::policy::force_legacy_gc_pacing();
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    reset_old_reclaim_pressure();
    clear_marks();
    clear_mark_seeds();

    let live = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_STRING) as usize;
    let dead = crate::arena::arena_alloc_gc(4096, 8, GC_TYPE_STRING) as usize;
    let dead_header = unsafe { header_from_user_ptr(dead as *const u8) };
    let dead_total = unsafe { (*dead_header).size as u64 };
    js_shadow_slot_set(0, ptr_bits(live));
    let mark_live = || unsafe {
        crate::gc::mark_state::set_marked(header_from_user_ptr(live as *const u8) as *mut GcHeader);
    };

    mark_live();
    let first = complete_incremental_sweep(&mut IncrementalSweepState::new(
        false, false, None, false, false,
    ));
    assert!(
        first.freed_bytes >= dead_total,
        "the first full must free the dead object ({} < {dead_total})",
        first.freed_bytes
    );
    unsafe {
        assert_eq!(
            (*dead_header).obj_type,
            0,
            "swept dead header must be retired"
        );
        assert_eq!((*dead_header).gc_flags, 0);
        assert_eq!(
            (*dead_header).size as u64,
            dead_total,
            "a retired header keeps its size so the block stays walkable"
        );
        assert_eq!(
            (*header_from_user_ptr(live as *const u8)).obj_type,
            GC_TYPE_STRING
        );
    }

    mark_live();
    let second = complete_incremental_sweep(&mut IncrementalSweepState::new(
        false, false, None, false, false,
    ));
    // Both fulls see the same unrelated residue of the test thread's heap;
    // only the dead object may separate them.
    assert!(
        first.freed_bytes.saturating_sub(second.freed_bytes) >= dead_total,
        "the second full re-counted the already-swept dead object (first {} second {} dead {dead_total})",
        first.freed_bytes,
        second.freed_bytes
    );
    unsafe {
        assert_eq!(
            (*header_from_user_ptr(live as *const u8)).obj_type,
            GC_TYPE_STRING
        );
    }
    assert_eq!(js_shadow_slot_get(0) & POINTER_MASK, live as u64);
}

/// A full ends with the C allocator's trim. Red control: drop the
/// `run_malloc_trim` call of the `MallocTrim` subphase in `gc/cycle.rs`.
#[test]
fn a_full_collection_trims_the_c_allocator() {
    use crate::gc::cycle_malloc_trim as trim;
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    trim::reset_test_malloc_trim_call_count();
    #[cfg(any(target_env = "gnu", target_os = "macos"))]
    trim::reset_test_malloc_trim_executed_count();
    full_collection_precise();
    assert_eq!(trim::test_malloc_trim_call_count(), 1);
    #[cfg(any(target_env = "gnu", target_os = "macos"))]
    assert_eq!(trim::test_malloc_trim_executed_count(), 1);
}
