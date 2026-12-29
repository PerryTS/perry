use super::*;

pub(super) const MIN_TENURED_NURSERY_BYTES: usize = 16 * 1024 * 1024;
pub(super) const MIN_CANDIDATE_BYTES: usize = 8 * 1024 * 1024;
pub(super) const MIN_CANDIDATE_RATIO_PCT: u64 = 25;
pub(super) const RSS_PRESSURE_BYTES: u64 = 192 * 1024 * 1024;
pub(super) const RSS_HARD_PRESSURE_BYTES: u64 = 256 * 1024 * 1024;
pub(super) const MAX_PREVIOUS_PAUSE_US: u64 = 20_000;

#[derive(Clone, Copy, Default)]
pub(super) struct EvacuationPolicySnapshot {
    pub(super) tenured_still_in_nursery_bytes: usize,
    pub(super) candidate_bytes: usize,
    pub(super) candidate_objects: usize,
    pub(super) reclaimable_candidate_bytes: usize,
    pub(super) reclaimable_candidate_objects: usize,
    pub(super) old_page_candidate_pages: usize,
    pub(super) old_page_selected_pages: usize,
    pub(super) old_page_selected_live_bytes: usize,
    pub(super) old_page_reclaimable_bytes: usize,
    pub(super) old_page_skipped_pinned_pages: usize,
    /// Block/page-granule bytes a defrag would actually release: the
    /// full size of every nursery block whose reset is blocked ONLY by
    /// movable candidates, plus the page granule of every selected old
    /// page. `reclaimable_candidate_bytes` counts the candidate
    /// OBJECTS' own bytes — but memory returns to the OS in whole
    /// blocks/pages, so 500 blocks each pinned by a few hundred bytes
    /// of scattered tenured survivors are ~500 MB of releasable RSS
    /// that the object-bytes metric reports as <1 MB. The policy gate
    /// passes when EITHER metric clears `MIN_CANDIDATE_BYTES`.
    pub(super) releasable_block_bytes: usize,
    pub(super) retained_forwarded_stub_bytes: usize,
    pub(super) retained_forwarded_stub_objects: usize,
    pub(super) conservative_pinned_bytes: usize,
    pub(super) rss_bytes: u64,
    pub(super) previous_pause_us: u64,
    pub(super) pre_evac_pause_us: u64,
}

impl EvacuationPolicySnapshot {
    #[inline]
    pub(super) fn candidate_ratio_pct(self) -> u64 {
        if self.tenured_still_in_nursery_bytes == 0 {
            return 0;
        }
        ((self.candidate_bytes as u128 * 100) / self.tenured_still_in_nursery_bytes as u128) as u64
    }

    #[inline]
    pub(super) fn reclaimable_candidate_ratio_pct(self) -> u64 {
        if self.tenured_still_in_nursery_bytes == 0 {
            return 0;
        }
        ((self.reclaimable_candidate_bytes as u128 * 100)
            / self.tenured_still_in_nursery_bytes as u128) as u64
    }

    #[inline]
    pub(super) fn effective_candidate_bytes(self) -> usize {
        self.candidate_bytes
            .saturating_add(self.old_page_selected_live_bytes)
    }

    #[inline]
    pub(super) fn effective_reclaimable_candidate_bytes(self) -> usize {
        self.reclaimable_candidate_bytes
            .saturating_add(self.old_page_reclaimable_bytes)
    }

    #[inline]
    pub(super) fn effective_reclaimable_candidate_ratio_pct(self) -> u64 {
        let denominator = self
            .tenured_still_in_nursery_bytes
            .saturating_add(self.old_page_selected_live_bytes)
            .saturating_add(self.old_page_reclaimable_bytes);
        if denominator == 0 {
            return 0;
        }
        ((self.effective_reclaimable_candidate_bytes() as u128 * 100) / denominator as u128) as u64
    }
}

#[derive(Clone, Copy)]
pub(super) struct EvacuationPolicyDecision {
    pub(super) allowed: bool,
    pub(super) considered: bool,
    pub(super) force: bool,
    /// This collection is the idle-time compaction (`gc/idle_compact.rs`),
    /// which exempts it from the PAUSE-BUDGET gate below and nothing else.
    pub(super) idle: bool,
    pub(super) enabled: bool,
    pub(super) reason: &'static str,
    pub(super) snapshot: EvacuationPolicySnapshot,
}

impl Default for EvacuationPolicyDecision {
    fn default() -> Self {
        Self {
            allowed: true,
            considered: false,
            force: false,
            idle: false,
            enabled: false,
            reason: "not_evaluated",
            snapshot: EvacuationPolicySnapshot::default(),
        }
    }
}

/// The size from which an arena birth is charged as large (burst) debt
/// (`arena::block` / `arena::allocators` `note_allocation`).
pub(super) const LARGE_LIVE_MIN_BYTES: u64 = 16 * 1024;

#[derive(Clone, Copy, Default)]
// diagnostics: built and read only under perry_diagnostics (the GC cycle-JSON trace)
#[cfg_attr(not(perry_diagnostics), allow(dead_code))]
pub(super) struct SweepTraceStats {
    pub(super) dead_bytes: u64,
    // Compatibility alias for dead_bytes.
    pub(super) freed_bytes: u64,
    pub(super) reusable_bytes: usize,
    pub(super) returned_bytes: usize,
    pub(super) reset_blocks: usize,
    pub(super) removed_blocks: usize,
    pub(super) removed_bytes: usize,
    pub(super) pooled_blocks: usize,
    pub(super) pooled_bytes: usize,
    /// Pooled mappings explicitly deallocated after a critical-pressure or
    /// allocation-failure full cycle. Included in returned/deallocated totals.
    pub(super) pool_drained_blocks: usize,
    pub(super) pool_drained_bytes: usize,
    pub(super) deallocated_blocks: usize,
    // Compatibility alias for returned_bytes.
    pub(super) deallocated_bytes: usize,
    pub(super) retained_forwarded_stub_objects: usize,
    pub(super) retained_forwarded_stub_bytes: usize,
    /// #7598: bytes this walk classified live / dead in the general (Eden)
    /// blocks. Consumed by `tenuring::seed_promote_lock_from_sweep`, which
    /// documents the policy and why the signal is not self-referential.
    pub(super) eden_live_bytes: u64,
    pub(super) eden_dead_bytes: u64,
    /// Header-inclusive bytes this arena walk classified live. Unlike block
    /// offsets, this excludes dead objects stranded beside a tiny survivor.
    pub(super) arena_live_bytes: u64,
    /// The share of `arena_live_bytes` in objects of at least
    /// [`LARGE_LIVE_MIN_BYTES`]: the large births a full found live, which
    /// bound the burst debt it leaves (`allocation_pacing::finish_full`).
    pub(super) arena_large_live_bytes: u64,
    /// #7901: the share of `arena_live_bytes` sitting in the copying
    /// collector's FROM-SPACE (Eden + active survivor). A following copied
    /// minor replaces from-space wholesale and must remove exactly this — see
    /// `arena::arena_live_from_space_bytes` for why the block high-water is the
    /// wrong quantity to subtract.
    pub(super) arena_live_from_space_bytes: u64,
    /// GCCOUNT1: objects this sweep reclaimed one by one (arena walk and
    /// malloc walk). Objects in wholly dead blocks reclaimed unwalked are not
    /// visited; their bytes are `dead_block_bytes`.
    pub(super) dead_objects: u64,
    pub(super) dead_block_bytes: u64,
}

pub(super) fn copied_minor_malloc_sweep_due(trigger_kind: GcTriggerKind) -> bool {
    matches!(trigger_kind, GcTriggerKind::MallocCount)
        || malloc_object_count() >= GC_NEXT_MALLOC_TRIGGER.with(|c| c.get())
}

/// Generational GC (minor collection on every trigger) is now the
/// default model as of Phase D (v0.5.237). Set `PERRY_GEN_GC=0`,
/// `=false`, or `=off` to opt out and fall back to the full
/// mark-sweep — kept as an escape hatch for bisecting GC-related
/// regressions in user programs.
///
/// Why generational is the default now: Phase C (v0.5.222-228) wired
/// the nursery / old-gen split, write barriers, remembered set, and
/// non-moving tenuring; Phase C4b (v0.5.229-236) added forwarding
/// pointer infrastructure, conservative-pinning safety, policy-gated
/// evacuation, reference rewriting,
/// idle-block deallocation, and the trigger ceiling that bounds
/// peak nursery occupancy. The minor-GC path has been the proven-
/// equivalent default in every regression suite (168 unit tests,
/// 9 `test_json_*.ts` × 4 mode combos, 18 memory-stability tests)
/// since C3b landed; flipping the default makes those gains apply

// #854: part of GC full mark-sweep fallback path (PERRY_GEN_GC=0)
#[cfg(test)]
pub(super) fn sweep() -> u64 {
    sweep_with_age_bump(false).freed_bytes
}

/// #7539: is the lazy JSON array at `addr` provably dead at sweep entry?
///
/// Same rule `set.rs` applies to a registered Set: unmarked ∧ not pinned ∧ not
/// forwarded, and — for a MINOR trace, which never traces the old generation —
/// additionally not tenured and physically in the nursery.
unsafe fn registered_lazy_array_is_dead_post_trace(addr: usize, full_trace: bool) -> bool {
    let Some(header) = crate::value::addr_class::try_read_gc_header(addr) else {
        return false;
    };
    if header.obj_type != GC_TYPE_LAZY_ARRAY {
        return false;
    }
    let flags = crate::gc::mark_state::flags(header);
    if flags & (GC_FLAG_MARKED | GC_FLAG_PINNED | GC_FLAG_FORWARDED) != 0 {
        return false;
    }
    if full_trace {
        return true;
    }
    if flags & GC_FLAG_TENURED != 0 {
        return false;
    }
    matches!(
        crate::arena::classify_heap_generation(addr),
        crate::arena::HeapGeneration::Nursery
    )
}

/// The malloc sweep's verdict on a tracked header: it frees exactly the ones
/// neither marked nor pinned. A cycle that sweeps malloc judges every weak
/// reference to a malloc object by this rule too (side-table prunes in
/// `dead_owner`, weak targets in `weakref`): once the sweep has run, the
/// address is untracked and nothing can attribute it again.
pub(crate) unsafe fn malloc_sweep_frees(header: *const GcHeader) -> bool {
    !crate::gc::mark_state::is_marked_or_pinned(header)
}

pub(super) fn sweep_malloc_objects() -> u64 {
    let mut state = MallocSweepCycleState::new(true);
    state.finish_unbounded()
}

pub(super) fn clear_malloc_mark_bits() {
    let mut state = MallocSweepCycleState::new(false);
    state.finish_unbounded();
}

/// The malloc sweep, newest tracked header first, in place over
/// `MallocState::objects`. Between two steps the mutator only appends to that
/// list or replaces an entry where it stands (`gc_realloc`), and a minor whose
/// own malloc sweep is due drains the open cycle first (`minor_in_cycle`). So
/// `objects[..unvisited]` is exactly what the sweep has left, and the entry a
/// `swap_remove` moves down is one already visited or born since the start.
struct MallocSweepCycleState {
    sweep_malloc: bool,
    unvisited: usize,
    visited: usize,
    freed_bytes: u64,
    /// GCCOUNT1: malloc objects this sweep freed.
    dead_objects: u64,
}

impl MallocSweepCycleState {
    fn new(sweep_malloc: bool) -> Self {
        Self {
            sweep_malloc,
            unvisited: MALLOC_STATE.with(|s| s.borrow().objects.len()),
            visited: 0,
            freed_bytes: 0,
            dead_objects: 0,
        }
    }

    fn step(&mut self, budget: usize) -> bool {
        let units = budget.min(self.unvisited);
        for _ in 0..units {
            self.unvisited -= 1;
            self.visited += 1;
            // A minor that could not drain this cycle sweeps the list itself.
            let Some(header) =
                MALLOC_STATE.with(|s| s.borrow().objects.get(self.unvisited).copied())
            else {
                continue;
            };
            unsafe {
                if self.sweep_malloc && malloc_sweep_frees(header) {
                    self.free_at(self.unvisited, header);
                } else if self.sweep_malloc {
                    crate::gc::mark_state::clear_malloc_marks(header);
                } else {
                    // A young collection: the marking cycle's mark stays.
                    crate::gc::mark_state::clear_marked(header);
                }
            }
        }
        self.unvisited == 0
    }

    fn finish_unbounded(&mut self) -> u64 {
        while !self.step(usize::MAX) {}
        self.freed_bytes
    }

    unsafe fn free_at(&mut self, idx: usize, header: *mut GcHeader) {
        let total_size = (*header).size as usize;
        let obj_type = (*header).obj_type;
        let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
        self.freed_bytes = self.freed_bytes.saturating_add(total_size as u64);
        self.dead_objects += 1;
        layout_clear_for_ptr(user_ptr as usize);
        gc_type_finalize_unmarked_payload(obj_type, user_ptr);
        MALLOC_STATE.with(|s| {
            let mut s = s.borrow_mut();
            let removed = s.objects.swap_remove(idx);
            debug_assert_eq!(removed, header, "a finalizer reordered the malloc list");
            if s.malloc_registry_available() {
                s.set.remove(&(header as usize));
            }
            s.record_malloc_free(obj_type, total_size as u64);
        });
        if crate::arena::old_sweep_quarantine_enabled() {
            crate::arena::retire_swept_object(
                header as usize,
                total_size,
                crate::arena::RetiredKind::Malloc,
            );
        } else {
            let layout = Layout::from_size_align(total_size, 8).unwrap();
            crate::gc::heap_generation::debug_assert_heap_change_open();
            dealloc(header as *mut u8, layout);
        }
    }
}

/// Sweep variant that folds the minor-GC age-bump pass into the same arena walk.
///
/// A separate age-bump walk would update HAS_SURVIVED/TENURED on marked young objects
/// in one `arena_walk_objects` pass and free dead objects and compute block_has_live in
/// `sweep` with `arena_walk_objects_with_block_index`, visiting every arena object
/// header twice. With ~1.6M objects per cycle in perf-comprehensive, one walk saves
/// ~10ms/cycle. The age-bump update sits in the sweep walk's "alive" branches, gated on
/// `block_idx < general_n` so only general-arena (nursery) objects age; longlived and
/// old-gen objects are skipped.
#[cfg(test)]
pub(super) fn sweep_with_age_bump(do_age_bump: bool) -> SweepTraceStats {
    sweep_with_age_bump_and_old_reclaim_targets(do_age_bump, false, None, true)
}

pub(crate) unsafe fn finalize_dead_arena_payload(
    header: *mut GcHeader,
    user_ptr: *mut u8,
    full_dead_owners_pruned: bool,
) {
    if full_dead_owners_pruned {
        super::layout::layout_clear_after_full_prune(user_ptr as usize);
    } else {
        layout_clear_for_ptr(user_ptr as usize);
    }
    gc_type_finalize_unmarked_payload((*header).obj_type, user_ptr);
}

pub(super) unsafe fn invalidate_dead_old_arena_header(header: *mut GcHeader, total_size: usize) {
    crate::arena::unregister_old_object_pages(header as usize, total_size);
    retire_dead_old_arena_header(header, total_size);
}

/// A dead old arena object becomes a hole: its header stops parsing as an
/// object (now) and its words stop being slots, so their remembered bits go
/// with it ([`clear_dead_old_bits`]). The per-object sweep above clears at
/// once; the batched sweep (`PendingOldUnregister`) clears a step's dead
/// objects as runs when it flushes, before the step ends and before any
/// hole is handed out.
pub(super) unsafe fn retire_dead_old_arena_header(header: *mut GcHeader, total_size: usize) {
    clear_dead_old_bits(&[(header as usize, total_size)]);
    invalidate_dead_old_header_fields(header);
}

pub(super) unsafe fn invalidate_dead_old_header_fields(header: *mut GcHeader) {
    (*header).obj_type = 0;
    (*header).gc_flags = 0;
    (*header)._reserved = 0;
}

/// The one place the remembered bits of dead old objects are dropped. A bit
/// left behind names a word nothing rewrites any more: the next minor would
/// follow whatever young address it last held, into memory the nursery has
/// since reused. `dead` is in walk order; adjacent objects clear as one run.
pub(super) fn clear_dead_old_bits(dead: &[(usize, usize)]) {
    #[cfg(test)]
    if crate::arena::sabotage::skipping(crate::arena::sabotage::DEATH) {
        return;
    }
    crate::arena::remembered_runs_clear(dead);
}

#[cfg(test)]
pub(super) fn sweep_with_age_bump_and_old_reclaim(
    do_age_bump: bool,
    reclaim_dead_old_blocks: bool,
) -> SweepTraceStats {
    sweep_with_age_bump_and_old_reclaim_targets(do_age_bump, reclaim_dead_old_blocks, None, true)
}

#[cfg(test)]
pub(super) fn sweep_with_age_bump_and_targeted_old_reclaim_and_malloc(
    do_age_bump: bool,
    selected_old_blocks: &crate::fast_hash::PtrHashSet<usize>,
    sweep_malloc: bool,
) -> SweepTraceStats {
    sweep_with_age_bump_and_old_reclaim_targets(
        do_age_bump,
        false,
        Some(selected_old_blocks),
        sweep_malloc,
    )
}

#[cfg(test)]
fn sweep_with_age_bump_and_old_reclaim_targets(
    do_age_bump: bool,
    reclaim_dead_old_blocks: bool,
    targeted_old_blocks: Option<&crate::fast_hash::PtrHashSet<usize>>,
    sweep_malloc: bool,
) -> SweepTraceStats {
    // These synchronous wrappers age-bump exactly when sweeping a MINOR
    // trace, so `do_age_bump` doubles as the minor-ness signal for the
    // old-gen retention rules (see `minor_sweep`).
    let mut state = IncrementalSweepState::new(
        do_age_bump,
        reclaim_dead_old_blocks,
        targeted_old_blocks.cloned(),
        sweep_malloc,
        do_age_bump,
    );
    state.finish_unbounded()
}

// unbounded sweep from before sweeping was sliced into steps; kept as the legacy reference
#[allow(dead_code)]
fn legacy_sweep_with_age_bump_and_old_reclaim_targets(
    do_age_bump: bool,
    reclaim_dead_old_blocks: bool,
    targeted_old_blocks: Option<&crate::fast_hash::PtrHashSet<usize>>,
    sweep_malloc: bool,
) -> SweepTraceStats {
    let mut freed_bytes = if sweep_malloc {
        sweep_malloc_objects()
    } else {
        clear_malloc_mark_bits();
        0
    };
    let mut retained_forwarded_stub_objects: usize = 0;
    let mut retained_forwarded_stub_bytes: usize = 0;
    let mut arena_live_bytes: u64 = 0;

    // Sweep arena objects with per-block live tracking, in ONE walk.
    //
    // Per object: live → set `block_has_live[block_idx]` and clear the mark bit
    // inline; dead → zero its payload so stale pointers cannot retain anything
    // next cycle. Dead objects are deliberately NOT pushed onto the global
    // ARENA_FREE_LIST: the inline bump allocator never reads it (it relies on
    // the per-block reset), and the push cost measured ~420 ms per benchmark
    // (~50 ns × ~700k objects × ~12 cycles) purely for the rare shapes the
    // function-call allocator handles.
    //
    // After the walk, `arena_reset_empty_blocks` resets every block with zero
    // live objects to offset=0 — the load-bearing optimization that lets the
    // inline bump allocator reuse memory instead of page-faulting fresh blocks.
    let n_blocks = crate::arena::arena_block_count();
    let large_snapshots = crate::arena::arena_block_snapshots();
    let mut block_has_live: Vec<bool> = vec![false; n_blocks];
    // Inclusive upper bound on indices that age. `general_block_count()`
    // is the first non-general index; objects with `block_idx < general_n`
    // are nursery-resident and need the age-bump update.
    let resettable_general_n = crate::arena::general_block_count();
    let old_block_start = crate::arena::longlived_end();
    crate::arena::old_pages_reset_sweep_accounting();

    crate::arena::arena_walk_objects_with_block_index(|header_ptr, block_idx| {
        let header = header_ptr as *mut GcHeader;
        unsafe {
            // Age-bump for surviving general-arena (nursery) objects, folded
            // into this walk so the standalone `arena_walk_objects` pass in
            // gc_collect_minor can be eliminated. Mirrors the original
            // age-bump's gate (skip old-gen, skip already-tenured, skip
            // unmarked-and-unpinned) and runs BEFORE the mark bit is
            // cleared so the MARKED check stays meaningful.
            let age_bump_this = do_age_bump && block_idx < resettable_general_n;
            let flags = crate::gc::mark_state::flags(header);
            // Fast path: `flags == 0` means the object is dead (MARKED=0)
            // AND has no special bits (PINNED/FORWARDED/HAS_SURVIVED/
            // TENURED). Fresh allocations from the current cycle that
            // never got marked land here — in perf-comprehensive's hot
            // forEach / commandBuffer loops that's the dominant case.
            // Skipping the four flag-bit branches and the age-bump
            // bookkeeping for this common case shaves a measurable amount
            // off the 1.6 M-object-per-cycle sweep walk.
            if flags == 0 {
                let total_size = (*header).size as usize;
                let dead_old = block_idx >= old_block_start;
                if dead_old {
                    crate::arena::old_page_account_swept_object(
                        header as usize,
                        total_size,
                        false,
                        false,
                    );
                }
                let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
                freed_bytes += total_size as u64;
                finalize_dead_arena_payload(header, user_ptr, false);
                if reclaim_dead_old_blocks && dead_old {
                    invalidate_dead_old_arena_header(header, total_size);
                }
                return;
            }
            if flags & GC_FLAG_PINNED != 0 {
                arena_live_bytes = arena_live_bytes.saturating_add((*header).size as u64);
                if block_idx >= old_block_start {
                    crate::arena::old_page_account_swept_object(
                        header as usize,
                        (*header).size as usize,
                        true,
                        true,
                    );
                }
                if block_idx < block_has_live.len() {
                    block_has_live[block_idx] = true;
                }
                if age_bump_this && flags & GC_FLAG_TENURED == 0 {
                    // I1: a never-move object tenures at its first survival here too.
                    if flags & GC_FLAG_HAS_SURVIVED != 0
                        || crate::gc::never_move::promotes_now(
                            (*header).obj_type,
                            (*header)._reserved,
                        )
                    {
                        (*header).gc_flags =
                            (flags | GC_FLAG_TENURED) & !GC_FLAG_HAS_SURVIVED & !GC_FLAG_MARKED;
                        crate::gc::mark_state::clear_marked(header);
                    } else {
                        (*header).gc_flags = (flags | GC_FLAG_HAS_SURVIVED) & !GC_FLAG_MARKED;
                        crate::gc::mark_state::clear_marked(header);
                    }
                } else {
                    (*header).gc_flags = flags & !GC_FLAG_MARKED;
                    crate::gc::mark_state::clear_marked(header);
                }
                return;
            }
            // Retained FORWARDED objects keep their containing block alive only
            // when the stub itself was reached this cycle, or when it sits in
            // the same recent-block safety window as arena reset. Older
            // unmarked stubs are stale array-growth remnants; retaining all of
            // them pins one object in nearly every JSON-churn block and prevents
            // RSS from falling after sweep.
            if flags & GC_FLAG_FORWARDED != 0 {
                // Parity with ArenaSweepObjectsState::process_forwarded_object:
                // a minor sweep (do_age_bump) cannot prove a stub unreferenced.
                let retain_stub = do_age_bump
                    || flags & GC_FLAG_MARKED != 0
                    || (block_idx < resettable_general_n
                        && crate::arena::general_block_in_recent_window(block_idx));
                if retain_stub {
                    // A full collection can leave an unmarked stub in the
                    // recent-block safety window without mistaking it for a
                    // live object. Keep the block/header, but do not charge
                    // that proven-dead stub to the live census.
                    if do_age_bump || flags & GC_FLAG_MARKED != 0 {
                        arena_live_bytes = arena_live_bytes.saturating_add((*header).size as u64);
                    }
                    if block_idx >= old_block_start {
                        crate::arena::old_page_account_swept_object(
                            header as usize,
                            (*header).size as usize,
                            true,
                            false,
                        );
                    }
                    if block_idx < resettable_general_n {
                        retained_forwarded_stub_objects += 1;
                        retained_forwarded_stub_bytes += (*header).size as usize;
                    }
                    if block_idx < block_has_live.len() {
                        block_has_live[block_idx] = true;
                    }
                    (*header).gc_flags = flags & !GC_FLAG_MARKED;
                    crate::gc::mark_state::clear_marked(header);
                } else {
                    let total_size = (*header).size as usize;
                    let dead_old = block_idx >= old_block_start;
                    if dead_old {
                        crate::arena::old_page_account_swept_object(
                            header as usize,
                            total_size,
                            false,
                            false,
                        );
                    }
                    let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
                    freed_bytes += total_size as u64;
                    layout_clear_for_ptr(user_ptr as usize);
                    if reclaim_dead_old_blocks && dead_old {
                        invalidate_dead_old_arena_header(header, total_size);
                    } else {
                        (*header).gc_flags = flags & !(GC_FLAG_FORWARDED | GC_FLAG_MARKED);
                        crate::gc::mark_state::clear_marked(header);
                    }
                }
                return;
            }
            if flags & GC_FLAG_MARKED == 0 {
                let total_size = (*header).size as usize;
                let dead_old = block_idx >= old_block_start;
                if dead_old {
                    crate::arena::old_page_account_swept_object(
                        header as usize,
                        total_size,
                        false,
                        false,
                    );
                }
                let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
                freed_bytes += total_size as u64;
                finalize_dead_arena_payload(header, user_ptr, false);

                // Note: We deliberately do NOT zero the dead object's
                // payload here. trace_object/trace_array/trace_closure
                // walk objects PRECISELY (only `field_count` /
                // `length` / `capture_count` slots), so unused slots
                // and dead-object payloads are never scanned by the
                // mark phase. The conservative stack scan only walks
                // the C stack, not arbitrary heap memory. So stale
                // pointer-looking bytes inside dead-object payloads
                // can never trigger a false positive — and zeroing
                // them was costing ~2-3ms per `object_create` GC for
                // memory bandwidth (700k × 88 bytes = 62MB written).
                if reclaim_dead_old_blocks && dead_old {
                    invalidate_dead_old_arena_header(header, total_size);
                }
            } else {
                arena_live_bytes = arena_live_bytes.saturating_add((*header).size as u64);
                if block_idx >= old_block_start {
                    crate::arena::old_page_account_swept_object(
                        header as usize,
                        (*header).size as usize,
                        true,
                        flags & GC_FLAG_SHAPE_SHARED != 0,
                    );
                }
                if block_idx < block_has_live.len() {
                    block_has_live[block_idx] = true;
                }
                if age_bump_this && flags & GC_FLAG_TENURED == 0 {
                    // I1: a never-move object tenures at its first survival here too.
                    if flags & GC_FLAG_HAS_SURVIVED != 0
                        || crate::gc::never_move::promotes_now(
                            (*header).obj_type,
                            (*header)._reserved,
                        )
                    {
                        (*header).gc_flags =
                            (flags | GC_FLAG_TENURED) & !GC_FLAG_HAS_SURVIVED & !GC_FLAG_MARKED;
                        crate::gc::mark_state::clear_marked(header);
                    } else {
                        (*header).gc_flags = (flags | GC_FLAG_HAS_SURVIVED) & !GC_FLAG_MARKED;
                        crate::gc::mark_state::clear_marked(header);
                    }
                } else {
                    (*header).gc_flags = flags & !GC_FLAG_MARKED;
                    crate::gc::mark_state::clear_marked(header);
                }
            }
        }
    });

    // Reset every block that ended up with zero live objects.
    // Diagnostic: PERRY_GC_DIAG=1 reports block-level liveness.
    if crate::gc::diagnostic_hooks::enabled() {
        let live_general = (0..resettable_general_n)
            .filter(|&i| block_has_live[i])
            .count();
        let live_ll = (resettable_general_n..n_blocks)
            .filter(|&i| block_has_live[i])
            .count();
        eprintln!(
            "[gc] blocks: general={} ({} live), non_general={} ({} live, survivors+longlived+old), freed_bytes={} retained_forwarded_stub_bytes={} retained_forwarded_stub_objects={}",
            resettable_general_n,
            live_general,
            n_blocks - resettable_general_n,
            live_ll,
            freed_bytes,
            retained_forwarded_stub_bytes,
            retained_forwarded_stub_objects,
        );
    }
    let nursery_reset = crate::arena::arena_reset_empty_blocks(&block_has_live);
    let survivor_reset = if reclaim_dead_old_blocks {
        crate::arena::survivor_arena_reclaim_dead_blocks(&block_has_live)
    } else {
        crate::arena::ArenaResetStats::default()
    };
    let old_reset = if reclaim_dead_old_blocks {
        crate::arena::old_arena_reclaim_dead_blocks(&block_has_live)
    } else if let Some(selected_old_blocks) = targeted_old_blocks {
        crate::arena::old_arena_reclaim_selected_dead_blocks(&block_has_live, selected_old_blocks)
    } else {
        crate::arena::ArenaResetStats::default()
    };
    // #7437: rebuild the old-gen hole free list from the surviving blocks.
    // Runs AFTER the block reclaim above, so a fully-dead block's holes are
    // never recorded — its bytes were recycled wholesale, which is strictly
    // better than hole-by-hole reuse.
    if reclaim_dead_old_blocks {
        old_free_rebuild_from_live_old_blocks(&block_has_live, old_block_start);
        if crate::gc::diagnostic_hooks::enabled() {
            eprintln!("[gc-old-free] reusable_bytes={}", old_free_bytes());
        }
    }
    let old_reset = add_reset_stats(
        old_reset,
        crate::arena::finish_swept_young_large(&large_snapshots, &block_has_live),
    );
    let reset = crate::arena::ArenaResetStats {
        reset_blocks: nursery_reset
            .reset_blocks
            .saturating_add(survivor_reset.reset_blocks)
            .saturating_add(old_reset.reset_blocks),
        reusable_bytes: nursery_reset
            .reusable_bytes
            .saturating_add(survivor_reset.reusable_bytes)
            .saturating_add(old_reset.reusable_bytes),
        removed_blocks: nursery_reset
            .removed_blocks
            .saturating_add(survivor_reset.removed_blocks)
            .saturating_add(old_reset.removed_blocks),
        removed_bytes: nursery_reset
            .removed_bytes
            .saturating_add(survivor_reset.removed_bytes)
            .saturating_add(old_reset.removed_bytes),
        pooled_blocks: nursery_reset
            .pooled_blocks
            .saturating_add(survivor_reset.pooled_blocks)
            .saturating_add(old_reset.pooled_blocks),
        pooled_bytes: nursery_reset
            .pooled_bytes
            .saturating_add(survivor_reset.pooled_bytes)
            .saturating_add(old_reset.pooled_bytes),
        deallocated_blocks: nursery_reset
            .deallocated_blocks
            .saturating_add(survivor_reset.deallocated_blocks)
            .saturating_add(old_reset.deallocated_blocks),
        deallocated_bytes: nursery_reset
            .deallocated_bytes
            .saturating_add(survivor_reset.deallocated_bytes)
            .saturating_add(old_reset.deallocated_bytes),
    };

    SweepTraceStats {
        dead_bytes: freed_bytes,
        freed_bytes,
        reusable_bytes: reset.reusable_bytes,
        returned_bytes: reset.deallocated_bytes,
        reset_blocks: reset.reset_blocks,
        removed_blocks: reset.removed_blocks,
        removed_bytes: reset.removed_bytes,
        pooled_blocks: reset.pooled_blocks,
        pooled_bytes: reset.pooled_bytes,
        pool_drained_blocks: 0,
        pool_drained_bytes: 0,
        deallocated_blocks: reset.deallocated_blocks,
        deallocated_bytes: reset.deallocated_bytes,
        retained_forwarded_stub_objects,
        retained_forwarded_stub_bytes,
        // Legacy unbudgeted path, not reached in production and not wired to
        // the #7598 seed nor to #7901's live census — the cycle stepper's
        // `IncrementalSweepState` is the only publisher of either, so leaving
        // these zero cannot feed a wrong number to `record_arena_live_census`.
        eden_live_bytes: 0,
        eden_dead_bytes: 0,
        arena_live_bytes,
        arena_large_live_bytes: 0,
        arena_live_from_space_bytes: 0,
        dead_objects: 0,
        dead_block_bytes: 0,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SweepCycleSubphase {
    /// #6010: budget-chunked finalization of dead registered Sets whose
    /// external side buffers no ordinary sweep path frees (dead in the ACTIVE
    /// nursery allocation block, or reclaimed by bulk block resets that skip
    /// per-object hooks). The dead lists are collected once at sweep entry
    /// (marks fresh — a cheap flag-check walk of the registries), and each
    /// buffer free consumes one work unit here so budgeted cycles keep their
    /// pause bound. Deadness is stable across the incremental steps: an
    /// unreachable header can't be revived, and interior block space is never
    /// re-allocated before this sweep's own BlockCleanup subphase runs.
    CollectionSideBuffers,
    Malloc,
    ArenaObjects,
    BlockCleanup,
    Done,
}

pub(super) struct IncrementalSweepState {
    subphase: SweepCycleSubphase,
    dead_lazy_arrays: Vec<usize>,
    malloc: MallocSweepCycleState,
    arena: ArenaSweepObjectsState,
    cleanup: Option<ArenaSweepCleanupState>,
    reclaim_dead_old_blocks: bool,
    targeted_old_blocks: Option<crate::fast_hash::PtrHashSet<usize>>,
    stats: SweepTraceStats,
    /// R-YOUNG-OUT: the young blocks are the minor's (see `with_young_out`).
    young_out: bool,
}

impl IncrementalSweepState {
    pub(super) fn new(
        do_age_bump: bool,
        reclaim_dead_old_blocks: bool,
        targeted_old_blocks: Option<crate::fast_hash::PtrHashSet<usize>>,
        sweep_malloc: bool,
        minor_sweep: bool,
    ) -> Self {
        Self {
            subphase: SweepCycleSubphase::Malloc,
            dead_lazy_arrays: Vec::new(),
            malloc: MallocSweepCycleState::new(sweep_malloc),
            arena: ArenaSweepObjectsState::new(
                do_age_bump,
                reclaim_dead_old_blocks,
                minor_sweep,
                targeted_old_blocks.clone(),
            ),
            cleanup: None,
            reclaim_dead_old_blocks,
            targeted_old_blocks,
            stats: SweepTraceStats::default(),
            young_out: false,
        }
    }

    /// R-YOUNG-OUT (TRIGFULL1): a budgeted full held the young space outside
    /// itself (every young block read live to its trace), so its sweep does not
    /// enter a young block, keeps it as live for the cleanup, and leaves the
    /// young-large extents young: the next copying minor frees or promotes
    /// them. The sweep judges a block by its generation in its own snapshot.
    pub(super) fn with_young_out(mut self, young_out: bool) -> Self {
        self.young_out = young_out;
        if young_out {
            self.arena.skip_young_blocks();
        }
        self
    }

    /// #6010: collect the dead registered Sets NOW (marks are fresh at
    /// sweep entry) and finalize their external buffers budget-chunked as the
    /// first sweep subphase. See `SweepCycleSubphase::CollectionSideBuffers`.
    /// Buffers and typed arrays left this pattern in #10694: their brand is
    /// their GC type, so the per-object sweep finds a dead one through its
    /// finalize hook (`ByteStore`) instead of a registry scan.
    pub(super) fn with_dead_collection_finalize(
        mut self,
        full_trace: bool,
        synchronous_full_trace: bool,
    ) -> Self {
        // 2026-07-09 GC audit wave 2: death-prune the object-address-keyed
        // side tables in the same marks-fresh window. Cheap (one flag-check
        // walk over tables the root scanners already walk every cycle), so
        // it runs eagerly here rather than budget-chunked.
        super::dead_owner::prune_dead_owner_side_tables_post_trace(
            full_trace,
            synchronous_full_trace,
            self.malloc.sweep_malloc,
        );
        self.arena
            .note_full_dead_owners_pruned(synchronous_full_trace);
        // #7539: lazy JSON arrays own their tape bytes outside the GC heap.
        // The copying minor has its own from-space pass; this covers the
        // non-copying cycles, including a dead owner sitting in the ACTIVE
        // nursery block that no sweeper ever object-walks.
        self.dead_lazy_arrays = crate::json_tape_store::collect_owners(&|addr| unsafe {
            registered_lazy_array_is_dead_post_trace(addr, full_trace)
        });
        if !self.dead_lazy_arrays.is_empty() {
            self.subphase = SweepCycleSubphase::CollectionSideBuffers;
        }
        self
    }

    pub(super) fn step(&mut self, budget: usize) -> bool {
        match self.subphase {
            SweepCycleSubphase::CollectionSideBuffers => {
                let mut spent = 0usize;
                while spent < budget {
                    if let Some(addr) = self.dead_lazy_arrays.pop() {
                        crate::json_tape_store::release(addr);
                    } else {
                        self.subphase = SweepCycleSubphase::Malloc;
                        break;
                    }
                    spent += 1;
                }
                if self.dead_lazy_arrays.is_empty() {
                    self.subphase = SweepCycleSubphase::Malloc;
                }
                false
            }
            SweepCycleSubphase::Malloc => {
                if self.malloc.step(budget) {
                    self.subphase = SweepCycleSubphase::ArenaObjects;
                }
                false
            }
            SweepCycleSubphase::ArenaObjects => {
                if self.arena.step(budget) {
                    // The old arenas are empty; the page
                    // heap's hook walk and page pass run here, after the
                    // side-table prune, the tape release and the malloc sweep.
                    let paged =
                        super::pheap_cycle::finish_full(self.arena.full_dead_owners_pruned());
                    self.arena.note_paged_full(paged);
                    self.arena.maybe_print_diag();
                    self.arena.push_live_block_holes();
                    // `PERRY_GC_PROTECT_OLD_SWEEP`: no block is reset or released,
                    // so a freed object's bytes are never handed out again.
                    let keep_all;
                    let block_has_live = if crate::arena::old_sweep_quarantine_enabled() {
                        keep_all = vec![true; self.arena.block_has_live().len()];
                        &keep_all[..]
                    } else {
                        self.arena.block_has_live()
                    };
                    self.cleanup = Some(ArenaSweepCleanupState::new(
                        block_has_live,
                        self.arena.block_snapshots(),
                        self.arena.index_bases(),
                        self.reclaim_dead_old_blocks,
                        self.targeted_old_blocks.as_ref(),
                    ));
                    self.subphase = SweepCycleSubphase::BlockCleanup;
                }
                false
            }
            SweepCycleSubphase::BlockCleanup => {
                let cleanup = self.cleanup.as_mut().expect("sweep cleanup state exists");
                if cleanup.step(budget) {
                    let large_reset = if self.young_out {
                        crate::arena::ArenaResetStats::default()
                    } else {
                        crate::arena::finish_swept_young_large(
                            self.arena.block_snapshots(),
                            self.arena.block_has_live(),
                        )
                    };
                    let reset = add_reset_stats(cleanup.stats(), large_reset);
                    let freed_bytes = self
                        .malloc
                        .freed_bytes
                        .saturating_add(self.arena.freed_bytes);
                    self.stats = SweepTraceStats {
                        dead_bytes: freed_bytes,
                        freed_bytes,
                        reusable_bytes: reset.reusable_bytes,
                        returned_bytes: reset.deallocated_bytes,
                        reset_blocks: reset.reset_blocks,
                        removed_blocks: reset.removed_blocks,
                        removed_bytes: reset.removed_bytes,
                        pooled_blocks: reset.pooled_blocks,
                        pooled_bytes: reset.pooled_bytes,
                        pool_drained_blocks: 0,
                        pool_drained_bytes: 0,
                        deallocated_blocks: reset.deallocated_blocks,
                        deallocated_bytes: reset.deallocated_bytes,
                        retained_forwarded_stub_objects: self.arena.retained_forwarded_stub_objects,
                        retained_forwarded_stub_bytes: self.arena.retained_forwarded_stub_bytes,
                        eden_live_bytes: self.arena.eden_live_bytes,
                        eden_dead_bytes: self.arena.eden_dead_bytes,
                        arena_live_bytes: self.arena.arena_live_bytes,
                        arena_large_live_bytes: self.arena.arena_large_live_bytes,
                        arena_live_from_space_bytes: self.arena.arena_live_from_space_bytes,
                        dead_objects: self
                            .malloc
                            .dead_objects
                            .saturating_add(self.arena.dead_objects),
                        dead_block_bytes: self.arena.dead_block_bytes,
                    };
                    self.subphase = SweepCycleSubphase::Done;
                    return true;
                }
                false
            }
            SweepCycleSubphase::Done => true,
        }
    }

    #[cfg(test)]
    pub(super) fn finish_unbounded(&mut self) -> SweepTraceStats {
        let _heap_change = HeapChange::begin(HeapChangeKind::Sweep);
        while !self.step(usize::MAX) {}
        self.stats()
    }

    pub(super) fn stats(&self) -> SweepTraceStats {
        self.stats
    }

    /// R-WORK-COUNTS-SWEEP: the steps this sweep still takes at least: a step
    /// ends at each subphase boundary (malloc, arena objects, then the
    /// cleanup's three).
    pub(super) fn steps_left(&self) -> usize {
        match self.subphase {
            SweepCycleSubphase::CollectionSideBuffers => 6,
            SweepCycleSubphase::Malloc => 5,
            SweepCycleSubphase::ArenaObjects => 4,
            SweepCycleSubphase::BlockCleanup => self
                .cleanup
                .as_ref()
                .map_or(3, ArenaSweepCleanupState::steps_left),
            SweepCycleSubphase::Done => 0,
        }
    }

    /// R-WORK-COUNTS-SWEEP: the units this sweep has run: malloc headers
    /// visited plus arena headers walked (the units `step` spends).
    pub(super) fn units_walked(&self) -> usize {
        self.malloc
            .visited
            .saturating_add(self.arena.units_walked())
    }

    /// See [`SweepBirthWindow`]. Read once the sweep is done.
    pub(super) fn birth_window(&self) -> SweepBirthWindow {
        self.arena.birth_window()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ArenaSweepCleanupSubphase {
    General,
    Survivor,
    Old,
    Done,
}

pub(in crate::gc) mod dead_blocks;
mod sweep_batch;
mod sweep_cleanup;
mod sweep_objects;
#[cfg(test)]
use super::heap_generation::{HeapChange, HeapChangeKind};
use sweep_cleanup::*;
use sweep_objects::ArenaSweepObjectsState;
pub(in crate::gc) use sweep_objects::SweepBirthWindow;

fn add_reset_stats(
    lhs: crate::arena::ArenaResetStats,
    rhs: crate::arena::ArenaResetStats,
) -> crate::arena::ArenaResetStats {
    crate::arena::ArenaResetStats {
        reset_blocks: lhs.reset_blocks.saturating_add(rhs.reset_blocks),
        reusable_bytes: lhs.reusable_bytes.saturating_add(rhs.reusable_bytes),
        removed_blocks: lhs.removed_blocks.saturating_add(rhs.removed_blocks),
        removed_bytes: lhs.removed_bytes.saturating_add(rhs.removed_bytes),
        pooled_blocks: lhs.pooled_blocks.saturating_add(rhs.pooled_blocks),
        pooled_bytes: lhs.pooled_bytes.saturating_add(rhs.pooled_bytes),
        deallocated_blocks: lhs
            .deallocated_blocks
            .saturating_add(rhs.deallocated_blocks),
        deallocated_bytes: lhs.deallocated_bytes.saturating_add(rhs.deallocated_bytes),
    }
}
