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
fn paused_malloc_sweep_revalidates_live_malloc_moved_by_realloc() {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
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
    let old_header = unsafe { header_from_user_ptr(live_malloc as *const u8) };
    unsafe {
        crate::gc::mark_state::set_marked(old_header as *mut GcHeader);
    }
    let mut sweep = IncrementalSweepState::new(false, false, None, true, false);
    assert!(!sweep.step(1), "one unit leaves the malloc sweep paused");
    assert!(tracked_malloc_headers_matching(&dead_headers) > 0);
    live_malloc = realloc_until_header_moves(live_malloc);
    js_shadow_slot_set(0, ptr_bits(live_malloc as usize));
    let new_header = unsafe { header_from_user_ptr(live_malloc as *const u8) };
    assert_ne!(new_header, old_header, "premise: realloc moved the cell");
    unsafe {
        assert_ne!(
            u8::from(crate::gc::mark_state::is_marked(new_header)),
            0,
            "gc_realloc should preserve the mark bit until sweep clears it"
        );
    }

    let _ = complete_incremental_sweep(&mut sweep);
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

/// A full frees a dead young object once: its cell is free afterwards, and the
/// next full neither finalizes it again nor counts its bytes as freed again.
/// (Every full once re-counted the young residue of the earlier ones, and the
/// idle reducer priced an idle heap's fulls by it.)
#[test]
fn full_sweep_frees_a_dead_young_object_once() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let full = || {
        gc_collect_full_mark_sweep_with_trigger(GcTriggerSnapshot::capture(GcTriggerKind::Manual))
            .emit_after_current()
    };
    let _ = full();
    let live = crate::arena::arena_alloc_gc(40, 8, GC_TYPE_STRING) as usize;
    let dead = crate::arena::arena_alloc_gc(4096, 8, GC_TYPE_STRING) as usize;
    let dead_total = unsafe { (*header_from_user_ptr(dead as *const u8)).size as u64 };
    js_shadow_slot_set(0, ptr_bits(live));

    let first = full();
    assert!(
        first >= dead_total,
        "the first full must free the dead object ({first} < {dead_total})"
    );
    assert_eq!(cell_generation(dead), None);
    assert!(collection_reached(live));

    let second = full();
    assert!(
        first.saturating_sub(second) >= dead_total,
        "the second full re-counted the dead object (first {first} second {second} dead {dead_total})"
    );
    assert!(collection_reached(live));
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
