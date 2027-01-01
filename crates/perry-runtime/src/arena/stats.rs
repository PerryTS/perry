use super::*;

fn arena_free_bytes() -> usize {
    crate::gc::ARENA_FREE_LIST
        .with(|free| free.borrow().iter().map(|&(_, slot_size)| slot_size).sum())
}

/// Bytes of the heap's cells, header included: what the last collection kept
/// and every birth since (`pheap::used_bytes`). A cell counts with its size
/// class, a large object with its pages. Read from counters that move where a
/// run is opened, so generated births pay nothing for it.
pub fn arena_live_allocated_bytes() -> usize {
    crate::pheap::used_bytes()
}

/// Get arena memory statistics: (heap_used, heap_total).
/// `heap_used` is [`arena_live_allocated_bytes`]; `heap_total` is the mapped
/// size of the heap that holds those cells (`arena_total_bytes`), so
/// `heap_total >= heap_used` always.
#[unsafe(no_mangle)]
pub extern "C" fn js_arena_stats(out_used: *mut u64, out_total: *mut u64) {
    unsafe {
        *out_used = arena_live_allocated_bytes() as u64;
        *out_total = super::arena_total_bytes() as u64;
    }
}

/// Bytes currently allocated in the longlived arena (sum of per-block
/// offsets). Diagnostic-only — used by tests and `PERRY_GC_DIAG=1` output
/// to confirm that long-lived allocations are actually routed into the
/// segregated region.
pub fn longlived_in_use_bytes() -> usize {
    LONGLIVED_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena.blocks.iter().map(|b| b.offset).sum()
    })
}

/// Bytes currently allocated in the old-gen arena (gen-GC Phase C).
/// Read by `gc_budgeted_due_trigger()` on every `gc_check_trigger` —
/// i.e. on every `gc_malloc` and every nursery block fill — so this
/// returns the delta-maintained cache (`OLD_GEN_IN_USE_BYTES`) instead
/// of recomputing an O(old-blocks) sum each time. Debug builds
/// cross-check the cache against the recompute so a missed mutation
/// site fails tests instead of silently skewing the OldReclaim trigger.
pub fn old_gen_in_use_bytes() -> usize {
    // THE TRIGGER INPUT. Only full collections exist,
    // so the reading main's old-growth rule (`old_reclaim_pressure_due`: grown
    // one band past the baseline the last full left) is fed with is the whole
    // page heap: `old_bytes` plus `young_bytes_since_gc`. After a full it is
    // `old_bytes_after_full`, which is the baseline that rule records
    // (`finish_full_old_reclaim_baseline`).
    if !crate::pheap::young_enabled() {
        return crate::pheap::old_bytes() + crate::pheap::young_bytes_since_gc();
    }
    // Young collections exist, so the old-growth rule
    // reads the old cells alone, as on main.
    if crate::pheap::ALL_CELLS_PAGED {
        return crate::pheap::old_bytes();
    }
    let cached = OLD_GEN_IN_USE_BYTES.with(|c| c.get());
    debug_assert_eq!(
        cached,
        old_gen_in_use_bytes_recomputed(),
        "OLD_GEN_IN_USE_BYTES cache drifted from the per-block recompute — \
         an old-arena offset mutation site is missing its delta update \
         (see the mutation-site inventory on OLD_GEN_IN_USE_BYTES in arena/block.rs)"
    );
    cached
}

/// O(blocks) recompute of the old-gen in-use total — the cross-check /
/// resync source of truth for the delta-maintained cache. Not for hot
/// paths.
pub(crate) fn old_gen_in_use_bytes_recomputed() -> usize {
    OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena.blocks.iter().map(|b| b.offset).sum()
    })
}

/// Test-only: force the cache back in sync after a test hand-mutates
/// old-arena block offsets without going through the tracked paths.
#[cfg(test)]
pub(crate) fn old_gen_in_use_bytes_resync() {
    let recomputed = old_gen_in_use_bytes_recomputed();
    OLD_GEN_IN_USE_BYTES.with(|c| c.set(recomputed));
}

/// Gen-GC Phase C: is `addr` inside any nursery (= general
/// `ARENA`) block? Hot-path predicate for the write barrier —
/// "is the child of this store a young-gen pointer?". Backed by
/// range side metadata so the runtime barrier does not scan every
/// arena block on each heap store, while avoiding per-card metadata
/// growth on low-pressure nursery churn.
#[inline(always)]
pub fn pointer_in_nursery(addr: usize) -> bool {
    classify_heap_space(addr).is_nursery()
}

/// [`pointer_in_nursery`] of a known cell: its header answers in two
/// instructions what an address needs the page maps for (`Old ⟺ TENURED`,
/// `pheap::verify`; an image cell or a malloc cell has no `ARENA` flag).
///
/// # Safety
/// `payload` is the payload address of a cell with a `GcHeader`.
#[inline(always)]
pub(crate) unsafe fn cell_in_nursery<T>(payload: *const T) -> bool {
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        return pointer_in_nursery(payload as usize);
    }
    let header = crate::gc::header_from_trusted_user_ptr(payload.cast());
    !crate::gc::parent_flags_may_need_remembering((*header).gc_flags)
}

/// Gen-GC Phase C: is `addr` inside any old-gen arena block?
/// Mirror of `pointer_in_nursery`, also backed by range side
/// metadata.
#[inline]
pub fn pointer_in_old_gen(addr: usize) -> bool {
    matches!(classify_heap_generation(addr), HeapGeneration::Old)
}

/// Bytes sitting on the general arena's free list (`PERRY_GC_CENSUS`).
pub(crate) fn arena_free_list_bytes() -> usize {
    arena_free_bytes()
}

/// [`allocation_totals`] per arena: young, old, longlived, survivor 0, 1
/// (LIFE I2 A reconciliation; instrumented runtime only). The page heap is one
/// arena: its births are the first row.
#[cfg(perry_gc_instruments)]
pub(crate) fn allocation_totals_by_arena() -> [(usize, usize); 5] {
    [allocation_totals(), (0, 0), (0, 0), (0, 0), (0, 0)]
}

/// Cumulative bytes born, and the share of large objects: every cell is a
/// page-heap cell (`pheap::born_bytes`). A reading, not a counter update on
/// the inline allocation path. Collector births are included here and removed
/// by the pacer.
pub(crate) fn allocation_totals() -> (usize, usize) {
    crate::pheap::born_bytes()
}

/// The young occupancy: the bytes handed to the page heap's allocation states
/// (and to young large runs) since the last collection. With young collections
/// switched off (`PHEAP_NO_YOUNG`) the old-growth rule reads those bytes
/// instead (`old_gen_in_use_bytes`), so the nursery arms read nothing.
#[inline]
pub(crate) fn copying_from_space_in_use_bytes() -> usize {
    if crate::pheap::young_enabled() {
        crate::pheap::young_bytes_since_gc()
    } else {
        0
    }
}
