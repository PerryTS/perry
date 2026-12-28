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
