mod atomic_finalize;
use super::barrier::{ConservativePinClearState, RememberedSetClearState};
use super::cycle_malloc_trim::{
    block_persist_always_enabled, run_allocator_purge, run_malloc_trim,
};
use super::*;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum GcCyclePhase {
    BuildValidPointerSet,
    RootScan,
    MarkPropagation,
    BlockPersistence,
    AtomicFinalize,
    Sweep,
    Reclaim,
    Complete,
}

impl GcCyclePhase {
    #[cfg(any(perry_diagnostics, test))]
    #[inline]
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::BuildValidPointerSet => "build_valid_pointer_set",
            Self::RootScan => "root_scan",
            Self::MarkPropagation => "mark_propagation",
            Self::BlockPersistence => "block_persistence",
            Self::AtomicFinalize => "atomic_finalize",
            Self::Sweep => "sweep",
            Self::Reclaim => "reclaim",
            Self::Complete => "complete",
        }
    }

    #[inline]
    pub(super) const fn ffi_code(self) -> u32 {
        match self {
            Self::BuildValidPointerSet => 1,
            Self::RootScan => 2,
            Self::MarkPropagation => 3,
            Self::BlockPersistence => 4,
            Self::AtomicFinalize => 5,
            Self::Sweep => 6,
            Self::Reclaim => 7,
            Self::Complete => 8,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct GcWorkBudget {
    work_units: usize,
}

impl GcWorkBudget {
    #[inline]
    pub(super) const fn bounded(work_units: usize) -> Self {
        Self { work_units }
    }

    #[inline]
    pub(super) const fn unbounded() -> Self {
        Self {
            work_units: usize::MAX,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct GcCycleStepResult {
    pub(super) phase: GcCyclePhase,
    pub(super) completed: bool,
}

struct TraceWorklistCycleState {
    worklist: Vec<*mut GcHeader>,
    cursor: usize,
    minor_only: bool,
}

impl TraceWorklistCycleState {
    fn new(minor_only: bool) -> Self {
        Self {
            worklist: take_mark_seeds(),
            cursor: 0,
            minor_only,
        }
    }

    fn step<const DIAGNOSTICS: bool>(
        &mut self,
        valid_ptrs: &ValidPointerSet,
        budget: usize,
        mut sticky: Option<&mut StickyRememberedSet>,
        ephemerons: &mut super::ephemeron::Ephemerons,
    ) -> bool {
        self.absorb_mark_seeds();
        let before = self.cursor;
        let mut done = drain_trace_worklist_step_remembering::<DIAGNOSTICS>(
            &mut self.worklist,
            &mut self.cursor,
            valid_ptrs,
            self.minor_only,
            budget,
            sticky.as_deref_mut(),
        );
        let used = self.cursor.saturating_sub(before).min(budget);
        if self.cursor != before {
            ephemerons.note_strong_progress();
        }
        if done {
            let (ready, _) = ephemerons.shade_ready_step(
                valid_ptrs,
                self.minor_only,
                sticky,
                budget.saturating_sub(used),
            );
            done = ready;
        }
        self.absorb_mark_seeds();
        done && self.cursor >= self.worklist.len()
    }

    fn absorb_mark_seeds(&mut self) {
        super::barrier::satb::satb_drain();
        let mut seeds = take_mark_seeds();
        if !seeds.is_empty() {
            self.worklist.append(&mut seeds);
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum BlockPersistSubphase {
    StartIteration,
    ScanLiveBlocks,
    MarkLiveBlockObjects,
    DrainMarkedObjects,
    Done,
}

struct BlockPersistCycleState {
    subphase: BlockPersistSubphase,
    stats: BlockPersistTraceStats,
    worklist: Vec<*mut GcHeader>,
    worklist_cursor: usize,
    arena_cursor: Option<crate::arena::ArenaObjectCursor>,
    block_has_live: Vec<bool>,
    general_n: usize,
    persist_low: usize,
    newly_marked: usize,
}

impl BlockPersistCycleState {
    fn new() -> Self {
        Self {
            subphase: BlockPersistSubphase::StartIteration,
            stats: BlockPersistTraceStats::default(),
            worklist: Vec::new(),
            worklist_cursor: 0,
            arena_cursor: None,
            block_has_live: Vec::new(),
            general_n: 0,
            persist_low: 0,
            newly_marked: 0,
        }
    }

    fn step<const DIAGNOSTICS: bool>(
        &mut self,
        valid_ptrs: &ValidPointerSet,
        budget: usize,
        mut sticky: Option<&mut StickyRememberedSet>,
    ) -> bool {
        let mut remaining = budget;
        loop {
            match self.subphase {
                BlockPersistSubphase::StartIteration => {
                    self.begin_iteration();
                }
                BlockPersistSubphase::ScanLiveBlocks => {
                    if !self.scan_live_blocks(&mut remaining) {
                        return false;
                    }
                    self.finish_live_block_scan();
                    self.arena_cursor = Some(crate::arena::ArenaObjectCursor::new(
                        crate::arena::ArenaWalkOrder::BlockIndex,
                    ));
                    self.newly_marked = 0;
                    self.subphase = BlockPersistSubphase::MarkLiveBlockObjects;
                }
                BlockPersistSubphase::MarkLiveBlockObjects => {
                    if !self.mark_live_block_objects(&mut remaining) {
                        return false;
                    }
                    self.stats.marked_objects =
                        self.stats.marked_objects.saturating_add(self.newly_marked);
                    super::mark::note_block_persist_force_marks(self.newly_marked);
                    if self.newly_marked == 0 {
                        self.subphase = BlockPersistSubphase::Done;
                        return true;
                    }
                    self.worklist_cursor = 0;
                    self.subphase = BlockPersistSubphase::DrainMarkedObjects;
                }
                BlockPersistSubphase::DrainMarkedObjects => {
                    if remaining == 0 {
                        return false;
                    }
                    let before = self.worklist_cursor;
                    let done = drain_trace_worklist_step_remembering::<DIAGNOSTICS>(
                        &mut self.worklist,
                        &mut self.worklist_cursor,
                        valid_ptrs,
                        false,
                        remaining,
                        sticky.as_deref_mut(),
                    );
                    let consumed = self.worklist_cursor.saturating_sub(before);
                    remaining = remaining.saturating_sub(consumed);
                    if !done {
                        return false;
                    }
                    self.subphase = BlockPersistSubphase::StartIteration;
                }
                BlockPersistSubphase::Done => return true,
            }
        }
    }

    fn begin_iteration(&mut self) {
        self.stats.iterations = self.stats.iterations.saturating_add(1);
        let n_blocks = crate::arena::arena_block_count();
        self.general_n = crate::arena::general_block_count();
        self.persist_low = self.general_n.saturating_sub(BLOCK_PERSIST_WINDOW);
        self.block_has_live.clear();
        self.block_has_live.resize(n_blocks, false);
        self.arena_cursor = Some(crate::arena::ArenaObjectCursor::new(
            crate::arena::ArenaWalkOrder::BlockIndex,
        ));
        self.newly_marked = 0;
        self.subphase = BlockPersistSubphase::ScanLiveBlocks;
    }

    fn scan_live_blocks(&mut self, remaining: &mut usize) -> bool {
        while *remaining > 0 {
            let next = self
                .arena_cursor
                .as_mut()
                .and_then(crate::arena::ArenaObjectCursor::next);
            let Some((header_ptr, block_idx)) = next else {
                self.arena_cursor = None;
                return true;
            };
            *remaining -= 1;
            if block_idx < self.persist_low
                || block_idx >= self.general_n
                || block_idx >= self.block_has_live.len()
            {
                continue;
            }
            let header = header_ptr as *mut GcHeader;
            unsafe {
                if crate::gc::mark_state::is_marked(header) {
                    self.block_has_live[block_idx] = true;
                }
            }
        }
        false
    }

    fn finish_live_block_scan(&mut self) {
        let live_blocks_this = self.block_has_live.iter().filter(|&&live| live).count();
        let candidate_blocks_this = (self.persist_low..self.general_n)
            .filter(|&block_idx| self.block_has_live.get(block_idx).copied().unwrap_or(false))
            .count();
        self.stats.live_blocks = self.stats.live_blocks.saturating_add(live_blocks_this);
        self.stats.candidate_blocks = self
            .stats
            .candidate_blocks
            .saturating_add(candidate_blocks_this);
    }

    fn mark_live_block_objects(&mut self, remaining: &mut usize) -> bool {
        while *remaining > 0 {
            let next = self
                .arena_cursor
                .as_mut()
                .and_then(crate::arena::ArenaObjectCursor::next);
            let Some((header_ptr, block_idx)) = next else {
                self.arena_cursor = None;
                return true;
            };
            *remaining -= 1;
            if block_idx < self.persist_low
                || block_idx >= self.general_n
                || !self.block_has_live.get(block_idx).copied().unwrap_or(false)
            {
                continue;
            }
            let header = header_ptr as *mut GcHeader;
            unsafe {
                let flags = crate::gc::mark_state::flags(header);
                if flags & GC_FLAG_MARKED == 0 && !super::pin::pinned_counts_as_marked(flags) {
                    crate::gc::mark_state::set_marked(header);
                    self.worklist.push(header);
                    self.newly_marked = self.newly_marked.saturating_add(1);
                }
            }
        }
        false
    }

    fn stats(&self) -> BlockPersistTraceStats {
        self.stats
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum RootScanSubphase {
    ConservativeStack,
    MutableSlots,
    MutableRegisteredScanners,
    LegacyRegisteredScanners,
    RememberedSet,
    /// WRT: remembered realm-image cells are root objects in every cycle
    /// (`gc::image_cells`). After `RememberedSet`, whose snapshot arms the
    /// barrier and so runs the image reconstruct first.
    ImageCells,
    Done,
}

mod registered_root_scan;
use registered_root_scan::{LegacyRegisteredRootScanState, MutableRegisteredRootScanState};

struct RootScanCycleState {
    subphase: RootScanSubphase,
    mutable_slot_cursor: MutableRootSlotScanCursor,
    mutable_registered: Option<MutableRegisteredRootScanState>,
    legacy_registered: Option<LegacyRegisteredRootScanState>,
    remembered_set: Option<RememberedSetRootMarkState>,
    /// #9629: whether this cycle's trace stops at the old generation. Only a
    /// minor needs the remembered set marked as roots; see the
    /// `RememberedSet` subphase.
    minor_only: bool,
    /// The stack scan of this cycle runs after the trace of the other roots
    /// (`GcCycleState::life_split`).
    #[cfg(perry_gc_instruments)]
    stack_after_trace: bool,
}

impl RootScanCycleState {
    fn new(minor_only: bool) -> Self {
        Self {
            #[cfg(perry_gc_instruments)]
            stack_after_trace: false,
            subphase: RootScanSubphase::ConservativeStack,
            mutable_slot_cursor: MutableRootSlotScanCursor::default(),
            mutable_registered: None,
            legacy_registered: None,
            remembered_set: None,
            minor_only,
        }
    }

    fn life_why_name(&self) -> &'static str {
        match self.subphase {
            RootScanSubphase::ConservativeStack => "conservative_stack",
            RootScanSubphase::MutableSlots => "mutable_slots",
            RootScanSubphase::MutableRegisteredScanners => "mutable_registered_scanners",
            RootScanSubphase::LegacyRegisteredScanners => "legacy_registered_scanners",
            RootScanSubphase::RememberedSet => "remembered_set",
            RootScanSubphase::ImageCells => "image_cells",
            RootScanSubphase::Done => "root_done",
        }
    }

    fn trace_phase_name(&self) -> &'static str {
        match self.subphase {
            RootScanSubphase::RememberedSet => "remembered_set_marking",
            _ => "root_marking",
        }
    }

    fn step_current_subphase<const DIAGNOSTICS: bool>(
        &mut self,
        valid_ptrs: &ValidPointerSet,
        trace: &mut Option<GcCycleTrace>,
        budget: usize,
        allow_synchronous_scanners: bool,
        pin_only_old_conservative: bool,
    ) -> bool {
        match self.subphase {
            RootScanSubphase::ConservativeStack => {
                if budget == 0 {
                    return false;
                }
                // In compare mode the scan runs after the precise trace.
                let conservative_scan_decision =
                    super::noroots::scan_decision(conservative_stack_scan_decision());
                // `PHEAP_ROOTS=scan`: the scan is the stack root
                // source of every collection.
                #[cfg(perry_gc_instruments)]
                let scan_now = !self.stack_after_trace;
                #[cfg(not(perry_gc_instruments))]
                let scan_now = true;
                if scan_now && crate::pheap::scan::scanning() {
                    super::noroots::scan_roots(valid_ptrs);
                }
                // #5029: minors retain old-gen conservative discoveries
                // pin-only (no trace) — see try_mark_conservative_word.
                let conservative_root_stats = mark_stack_roots_for_decision(
                    valid_ptrs,
                    conservative_scan_decision,
                    pin_only_old_conservative,
                );
                // Nothing moves, so no conservative discovery needs a pin.
                let conservative_pin_stats = ConservativePinTraceStats::default();
                if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
                    trace.conservative_root_count = conservative_root_stats.root_count;
                    trace.conservative_pinned = conservative_pin_stats.pinned_roots;
                    trace.conservative_pinned_bytes = conservative_pin_stats.pinned_bytes;
                    trace.root_sources.native_stack_fallback.decision = conservative_scan_decision;
                    trace.root_sources.native_stack_fallback.scanned = matches!(
                        conservative_scan_decision,
                        ConservativeStackScanDecision::Scan
                    );
                    trace.root_sources.native_stack_fallback.roots_found =
                        conservative_root_stats.root_count;
                    trace.root_sources.native_stack_fallback.pinned_roots =
                        conservative_pin_stats.pinned_roots;
                    trace.root_sources.native_stack_fallback.pinned_bytes =
                        conservative_pin_stats.pinned_bytes;
                }
                self.subphase = RootScanSubphase::MutableSlots;
                false
            }
            RootScanSubphase::MutableSlots => {
                let done = match trace.as_mut().filter(|_| DIAGNOSTICS) {
                    Some(trace) => mark_mutable_root_slots_step(
                        valid_ptrs,
                        Some(&mut trace.shadow_roots),
                        Some(&mut trace.root_sources),
                        &mut self.mutable_slot_cursor,
                        budget,
                    ),
                    None => mark_mutable_root_slots_step(
                        valid_ptrs,
                        None,
                        None,
                        &mut self.mutable_slot_cursor,
                        budget,
                    ),
                };
                if done {
                    self.subphase = RootScanSubphase::MutableRegisteredScanners;
                }
                false
            }
            RootScanSubphase::MutableRegisteredScanners => {
                let state = self
                    .mutable_registered
                    .get_or_insert_with(MutableRegisteredRootScanState::new);
                let done = match trace.as_mut().filter(|_| DIAGNOSTICS) {
                    Some(trace) => state.step(
                        valid_ptrs,
                        Some(&mut trace.root_sources),
                        budget,
                        allow_synchronous_scanners,
                        self.minor_only,
                    ),
                    None => state.step(
                        valid_ptrs,
                        None,
                        budget,
                        allow_synchronous_scanners,
                        self.minor_only,
                    ),
                };
                if done {
                    self.subphase = RootScanSubphase::LegacyRegisteredScanners;
                }
                false
            }
            RootScanSubphase::LegacyRegisteredScanners => {
                let state = self
                    .legacy_registered
                    .get_or_insert_with(LegacyRegisteredRootScanState::new);
                if state.step(
                    valid_ptrs,
                    /* consider_evacuation = */ false,
                    budget,
                    allow_synchronous_scanners,
                ) {
                    if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
                        trace.legacy_copy_only_scanner_pinned = state.stats();
                    }
                    self.subphase = RootScanSubphase::RememberedSet;
                }
                false
            }
            RootScanSubphase::RememberedSet => {
                // #9629: only a MINOR needs old->young edges as roots; a full
                // trace reaches them through the live old objects themselves,
                // and marking from the set additionally retains whatever only
                // DEAD old objects point at. The snapshot is still taken (it
                // arms the write barrier) — see `new_with_marking`.
                let mark_from_set = self.minor_only;
                if self.minor_only && self.remembered_set.is_none() {
                    // Pinned young cells and the page
                    // heap's remembered parents are roots of a young collection.
                    super::pheap_cycle::young_roots(valid_ptrs);
                }
                let state = self.remembered_set.get_or_insert_with(|| {
                    RememberedSetRootMarkState::new_for_cycle::<DIAGNOSTICS>(mark_from_set)
                });
                if state.step_with::<DIAGNOSTICS>(valid_ptrs, budget) {
                    if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
                        trace.remembered_set = state.stats();
                    }
                    self.subphase = RootScanSubphase::ImageCells;
                }
                false
            }
            RootScanSubphase::ImageCells => {
                if let Some(mark) = crate::object_value_doors::object_door!(
                    in crate::gc::object_support, IMAGE_MARK,
                    super::image_cells::mark_image_roots
                ) {
                    mark(valid_ptrs, self.minor_only);
                }
                self.subphase = RootScanSubphase::Done;
                false
            }
            RootScanSubphase::Done => true,
        }
    }
}

struct MinorCycleContext {
    prev_in_alloc: u8,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReclaimSubphase {
    RememberedSet,
    ConservativePins,
    MallocTrim,
    Publish,
    Done,
}

struct ReclaimCycleState {
    subphase: ReclaimSubphase,
    remembered_set_clear: Option<RememberedSetClearState>,
    conservative_pin_clear: Option<ConservativePinClearState>,
}

impl ReclaimCycleState {
    fn new() -> Self {
        Self {
            subphase: ReclaimSubphase::RememberedSet,
            remembered_set_clear: None,
            conservative_pin_clear: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum AtomicFinalizeSubphase {
    WeakProcessing,
    EphemeronClear,
    MinorPrelude,
    BarrierSeedDrain,
    /// Budgeted cycles only: the final root re-scan (remark). The snapshot is
    /// atomic (pointer set + RootScan in one pause) and every overwrite logs
    /// its old value (SATB), so a pointer that migrated from a heap slot into
    /// a stack local after the snapshot is already covered by the log drain.
    /// The remark is therefore BOUNDED: roots can only reveal objects that
    /// were in the snapshot (reachable, so traced through the log) or that
    /// were born after it (above TAMS, implicitly marked) or in a hole below
    /// TAMS (mark bit set at birth). It re-scans the roots (shadow stack +
    /// globals + registered scanners; root-set size, not heap size) and drains
    /// the SATB log first, so WeakProcessing and Sweep read a complete mark
    /// set. It is the LAST root observation of the cycle; WeakProcessing on
    /// both paths still opens mutator windows, so every white-to-strong
    /// transition there must stay covered: overwrites (SATB log), births
    /// (TAMS / birth bit) and weak reads (#7900).
    FinalRootRemark,
    RememberedSetReady,
    DisableBarrier,
    Done,
}

struct AtomicFinalizeCycleState {
    subphase: AtomicFinalizeSubphase,
    barrier_drain: Option<TraceWorklistCycleState>,
    weak_processing: Option<crate::weakref::FullWeakProcessingState>,
    weak_closure: Option<TraceWorklistCycleState>,
    /// Budgeted cycles insert FinalRootRemark after BarrierSeedDrain;
    /// synchronous cycles have no mutator windows and skip it.
    remark: bool,
}

impl AtomicFinalizeCycleState {
    fn new(_collection_kind: GcCollectionKind, remark: bool) -> Self {
        // Both kinds start by draining the incremental-mark-barrier seeds:
        // minors run the barrier too now (see step_build_valid_pointer_set),
        // and the drain must precede WeakProcessing so weak/finalization
        // decisions read the final marks. The post-drain order stays
        // kind-specific: Minor → WeakProcessing → MinorPrelude →
        // RememberedSetReady(→Sweep); Full → RememberedSetReady →
        // WeakProcessing → DisableBarrier(→Sweep). Full entries have already
        // been buffered by the mark drains when RememberedSetReady is reached.
        Self {
            subphase: AtomicFinalizeSubphase::BarrierSeedDrain,
            barrier_drain: None,
            weak_processing: None,
            weak_closure: None,
            remark,
        }
    }
}

pub(super) struct GcCycleState {
    collection_kind: GcCollectionKind,
    // captured trigger classification retained alongside collection_kind/progress_kind for cycle diagnostics
    trigger_kind: GcTriggerKind,
    trigger_snapshot: GcTriggerSnapshot,
    progress_kind: GcProgressKind,
    phase: GcCyclePhase,
    trace: Option<GcCycleTrace>,
    step_impl: fn(&mut Self, GcWorkBudget) -> GcCycleStepResult,
    active_elapsed: Duration,
    active_step_start: Option<Instant>,
    valid_ptrs: Option<ValidPointerSet>,
    root_scan: Option<RootScanCycleState>,
    trace_worklist: Option<TraceWorklistCycleState>,
    /// A lifetime check is armed (`wpfacts_check/life.rs`) and this cycle runs
    /// in one pause: the root scan leaves the native stack out, and the end of
    /// the trace shows the check the marks, scans the stack and traces again.
    /// What is marked at the end is what the usual order marks.
    #[cfg(perry_gc_instruments)]
    life_split: bool,
    ephemerons: super::ephemeron::Ephemerons,
    block_persist: Option<BlockPersistCycleState>,
    atomic_finalize: Option<AtomicFinalizeCycleState>,
    minor: Option<MinorCycleContext>,
    /// Full mark drains accumulate here through sweep entry. Restored after
    /// the remembered-set clear; stores into already-traced parents remain
    /// covered by the existing pre-clear dirty snapshot repair.
    live_old_to_young_sticky: Option<StickyRememberedSet>,
    /// Dirty snapshot captured just before this cycle's remembered_set_clear
    /// begins, for the post-restore coverage repair (#5029).
    pre_clear_dirty_snapshot: Option<super::barrier::RememberedDirtySnapshot>,
    sweep_state: Option<IncrementalSweepState>,
    reclaim_state: Option<ReclaimCycleState>,
    sweep: Option<SweepTraceStats>,
    freed_bytes: u64,
    /// GCCOUNT1: what the `[gc-log]` line reports beyond pause and bytes freed.
    counts: super::telemetry::CollectionCounts,
    outcome: Option<GcCollectOutcome>,
    /// GCCONC slice 3: a step returned to its caller while the snapshot was
    /// open, so the mutator may have allocated receivers the trace never
    /// visits (births above TAMS are live without being traced). The trace
    /// is then no census of every live receiver, and nothing that reads it as
    /// one (the uncarried-shape prune) may run, whatever the progress kind.
    mutator_window_after_snapshot: bool,
    /// The finished sweep's snapshot, for the births its walk did not reach
    /// (`SweepBirthWindow`), walked when the cycle publishes its census.
    sweep_birth_window: Option<super::oldgen::SweepBirthWindow>,
    /// R-WORK-COUNTS-SWEEP: the units the finished sweep walked.
    sweep_units_walked_final: usize,
    /// R-YOUNG-OUT (TRIGFULL1): this budgeted full holds the young space
    /// outside itself. Set in the snapshot pause, where every young block took
    /// its first object as TAMS (`arena::young_out_of_cycle`): young objects
    /// read live to the whole cycle, its sweep skips young blocks and does not
    /// promote young-large extents, and its end drops the young blocks' marks
    /// (R-YOUNG-CLEAN-END). The copying minor judges the young space.
    young_out: bool,
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the R-YOUNG-OUT fixtures: a young-out cycle judges the
    /// young space after all. Its trace still skips young objects, but the
    /// young TAMS is dropped when the trace ends (AtomicFinalize entry, before
    /// the remark and the weak passes) and its sweep walks young blocks.
    pub(in crate::gc) static YOUNG_JUDGED_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Sabotage for the R-RS-ONE-STEP fixture: the remembered-set clear of a
    /// young-out cycle is sliced like any other subphase.
    pub(in crate::gc) static RS_ONE_STEP_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the census witnesses: read the trace as a complete
    /// receiver census even after a mutator window (the pre-fix rule).
    pub(super) static RECEIVER_CENSUS_SABOTAGED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

impl GcCycleState {
    pub(super) fn new_full(trigger: GcTriggerSnapshot) -> Self {
        crate::snap_funnel!(Gc);
        super::allocation_pacing::begin_full();
        crate::closure::forget_captured_singletons();
        // R-BASELINE-MARKED: old bit-births are counted from this snapshot on.
        let _ = super::barrier::take_cycle_old_bit_birth_bytes();
        // Build the lazy stack-map index HERE, not only at the entry points.
        //
        // #9191 made the index lazy and wired the four collection entries by
        // hand; #9231 then found that budgeted cycles construct this state
        // directly and bypass all four, so the first root-scan step hit
        // #9182's fail-closed guard and aborted. #9233 wired those two sites
        // too — by hand again. That is five hand-wired sites for one
        // invariant, and the file next door already records where that leads:
        // `arena_growth_full_escalation_due` carries a note that #7726 wired
        // two sites and missed the third, "which is the site the shipped
        // safepoint path actually takes."
        //
        // Every cycle passes through this constructor, so doing it here makes
        // a future entry point correct by construction. `ensure_built` is an
        // Acquire load and a return once the index exists, so the entries that
        // still call it earlier — while allocation is unambiguously legal —
        // keep their ordering and pay nothing for the overlap.
        super::roots::ensure_stack_maps_built();
        let trigger_kind = trigger.kind;
        let trace = None;
        let start = Instant::now();
        crate::arena::discard_previously_idle_eden_pages();
        crate::arena::old_pages_begin_gc_cycle();
        // The page heap closes its runs, clears every
        // mark and forgets its remembered parents. From here to the page pass
        // (`pheap_cycle::finish_full`, in the sweep step) a mark bit means
        // "reached by this trace".
        let seeds = if crate::pheap::cmark::ends_by_row() {
            crate::pheap::cmark::begin_end()
        } else {
            super::pheap_cycle::finish_pending_sweep();
            crate::pheap::begin_full();
            Vec::new()
        };
        // #10182: promoted page runs are NOT expanded here any more. The sweep
        // expands a run only on a page where it is about to invalidate a dead
        // header (`PendingOldUnregister::defer`), and a block it reclaims whole
        // drops its runs unexpanded (`unregister_old_block_pages`). A page on
        // which every object survives keeps its run: nothing reshapes it.
        clear_mark_seeds();
        for header in seeds {
            super::mark::push_mark_seed(header as *mut GcHeader);
        }
        // Allocate-black for the WHOLE cycle, from the first build slice on:
        // the mark barrier only engages at the END of BuildValidPointerSet
        // (the longest phase), so an object born during a build slice and
        // installed via a runtime-internal raw store would be swept live
        // (measured: identical 2,890-node loss with barrier-window-only
        // birth flags). Cleared when the barrier disables at sweep entry
        // (post-snapshot births cannot be reached by the in-flight sweep,
        // and a mark they carried would leak into the next cycle as
        // "already traced"). Every black birth is also pushed as a mark
        // seed — see `gc_note_black_birth`.
        super::barrier::set_birth_extra_flags(GC_FLAG_MARKED);
        Self {
            collection_kind: GcCollectionKind::Full,
            trigger_kind,
            trigger_snapshot: trigger,
            progress_kind: trigger_kind.progress_kind(GcCollectionKind::Full),
            phase: GcCyclePhase::BuildValidPointerSet,
            trace,
            step_impl: Self::start_step,
            active_elapsed: start.elapsed(),
            active_step_start: None,
            valid_ptrs: None,
            root_scan: None,
            trace_worklist: None,
            #[cfg(perry_gc_instruments)]
            life_split: false,
            ephemerons: super::ephemeron::Ephemerons::default(),
            block_persist: None,
            atomic_finalize: None,
            minor: None,
            // Every survivor of a full is old, so no
            // old-to-young edge exists after it (the page heap's remembered
            // list is emptied by the pass).
            live_old_to_young_sticky: None,
            pre_clear_dirty_snapshot: None,
            sweep_state: None,
            reclaim_state: None,
            sweep: None,
            freed_bytes: 0,
            counts: Default::default(),
            outcome: None,
            mutator_window_after_snapshot: false,
            sweep_birth_window: None,
            sweep_units_walked_final: 0,
            young_out: false,
        }
    }

    pub(super) fn new_minor_fallback(
        trigger: GcTriggerSnapshot,
        trace: Option<GcCycleTrace>,
        start: Instant,
        progress_kind: GcProgressKind,
        prev_in_alloc: u8,
    ) -> Self {
        // Same invariant as `new_full`; see the note there.
        super::roots::ensure_stack_maps_built();
        // THE YOUNG COLLECTION BEGINS HERE. The page
        // heap closes its runs; from here to `pheap_cycle::finish_full` (the
        // sweep step, which runs `pheap::finish_young`) an old cell is a
        // marked leaf and a mark on any other cell means "reached". A young
        // collection never sweeps malloc objects (their marks are cleared).
        super::pheap_cycle::verify_remembered();
        super::pheap_cycle::sweep_before_young();
        crate::pheap::begin_young();
        let trigger_kind = trigger.kind;
        // Allocate-black for the WHOLE cycle — see `new_full` above for why the
        // barrier window alone is not enough, and `gc_note_black_birth` for why
        // every black birth is also seeded.
        super::barrier::set_birth_extra_flags(GC_FLAG_MARKED);
        Self {
            collection_kind: GcCollectionKind::Minor,
            trigger_kind,
            trigger_snapshot: trigger,
            progress_kind,
            phase: GcCyclePhase::BuildValidPointerSet,
            trace,
            step_impl: Self::start_step,
            active_elapsed: start.elapsed(),
            active_step_start: None,
            valid_ptrs: None,
            root_scan: None,
            trace_worklist: None,
            #[cfg(perry_gc_instruments)]
            life_split: false,
            ephemerons: super::ephemeron::Ephemerons::default(),
            block_persist: None,
            atomic_finalize: None,
            minor: Some(MinorCycleContext { prev_in_alloc }),
            live_old_to_young_sticky: None,
            pre_clear_dirty_snapshot: None,
            sweep_state: None,
            reclaim_state: None,
            sweep: None,
            freed_bytes: 0,
            counts: Default::default(),
            outcome: None,
            mutator_window_after_snapshot: false,
            sweep_birth_window: None,
            sweep_units_walked_final: 0,
            young_out: false,
        }
    }

    #[cfg(test)]
    pub(super) fn full_mark_remembered_for_tests(&self) -> Option<&StickyRememberedSet> {
        self.live_old_to_young_sticky.as_ref()
    }

    pub(super) fn phase(&self) -> GcCyclePhase {
        self.phase
    }

    #[cfg(test)]
    pub(super) fn atomic_finalize_subphase_for_tests(&self) -> Option<&'static str> {
        let subphase = self.atomic_finalize.as_ref()?.subphase;
        Some(match subphase {
            AtomicFinalizeSubphase::WeakProcessing => "weak_processing",
            AtomicFinalizeSubphase::EphemeronClear => "ephemeron_clear",
            AtomicFinalizeSubphase::MinorPrelude => "minor_prelude",
            AtomicFinalizeSubphase::BarrierSeedDrain => "barrier_seed_drain",
            AtomicFinalizeSubphase::FinalRootRemark => "final_root_remark",
            AtomicFinalizeSubphase::RememberedSetReady => "remembered_set_ready",
            AtomicFinalizeSubphase::DisableBarrier => "disable_barrier",
            AtomicFinalizeSubphase::Done => "done",
        })
    }

    pub(super) fn collection_kind(&self) -> GcCollectionKind {
        self.collection_kind
    }

    pub(super) fn set_progress_kind(&mut self, progress_kind: GcProgressKind) {
        self.progress_kind = progress_kind;
        if let Some(trace) = self.trace.as_mut() {
            trace.progress_kind = progress_kind;
        }
    }

    pub(super) fn continue_with_diagnostics<const DIAGNOSTICS: bool>(&mut self) {
        self.step_impl = Self::step_with_diagnostics::<DIAGNOSTICS>;
    }

    fn start_step(&mut self, budget: GcWorkBudget) -> GcCycleStepResult {
        // This is the cycle's continuation, selected once, never a per-edge
        // installer lookup. Both continuations execute the same collector body.
        self.step_impl = super::diagnostic_hooks::cycle_step();
        (self.step_impl)(self, budget)
    }

    pub(super) fn start_diagnostic_step(&mut self, budget: GcWorkBudget) -> GcCycleStepResult {
        self.step_impl = Self::step_with_diagnostics::<true>;
        if self.trace.is_none() {
            self.trace = GcCycleTrace::new(self.collection_kind, self.trigger_snapshot);
        }
        self.step_with_diagnostics::<true>(budget)
    }

    pub(super) fn step(&mut self, budget: GcWorkBudget) -> GcCycleStepResult {
        let result = (self.step_impl)(self, budget);
        if self.phase != GcCyclePhase::Complete && super::barrier::satb_marking() {
            self.mutator_window_after_snapshot = true;
        }
        result
    }

    /// The trace visited every live receiver: a full trace whose snapshot
    /// never stayed open across a return to the mutator.
    /// The young space is the minor's for this cycle (R-YOUNG-OUT).
    fn young_out_judged_by_minor(&self) -> bool {
        #[cfg(test)]
        if YOUNG_JUDGED_SABOTAGED.with(std::cell::Cell::get) {
            return false;
        }
        self.young_out
    }

    /// R-WORK-COUNTS-SWEEP: the steps this cycle still takes at least. A step
    /// never crosses a phase or sweep-subphase boundary, so each boundary left
    /// is one step: the phases before the sweep, the sweep's subphases (five
    /// from its start), and the reclaim.
    pub(super) fn steps_left(&self) -> usize {
        let reclaim = 1;
        let sweep_from_start = 5;
        match self.phase {
            GcCyclePhase::Complete => 0,
            GcCyclePhase::Reclaim => reclaim,
            GcCyclePhase::Sweep => {
                reclaim
                    + self
                        .sweep_state
                        .as_ref()
                        .map_or(sweep_from_start, IncrementalSweepState::steps_left)
            }
            phase => {
                reclaim
                    + sweep_from_start
                    + (GcCyclePhase::Sweep.ffi_code() - phase.ffi_code()) as usize
            }
        }
    }

    /// R-WORK-COUNTS-SWEEP: the units this cycle's sweep has walked (0 until
    /// its walk state is built; the final count once it is done).
    pub(super) fn sweep_units_walked(&self) -> usize {
        self.sweep_state
            .as_ref()
            .map_or(self.sweep_units_walked_final, |sweep| sweep.units_walked())
    }

    /// The young space is outside this cycle (R-YOUNG-OUT): a copying minor
    /// may run between its steps (R-MINOR-IN-CYCLE).
    pub(in crate::gc) fn holds_young_out(&self) -> bool {
        self.young_out
    }

    fn trace_is_receiver_census(&self, full_trace: bool) -> bool {
        #[cfg(test)]
        if RECEIVER_CENSUS_SABOTAGED.with(std::cell::Cell::get) {
            return full_trace && !self.progress_kind.is_budgeted();
        }
        full_trace && !self.progress_kind.is_budgeted() && !self.mutator_window_after_snapshot
    }

    /// Whether a return to the mutator happened with the snapshot open.
    pub(super) fn mutator_window_opened(&self) -> bool {
        self.mutator_window_after_snapshot
    }

    /// A drain runs its steps back to back in one pause: the step returns
    /// between them open no mutator window, so the drain restores the answer
    /// it found (`gc_drain_active_budgeted_cycle`).
    pub(super) fn drain_step_opened_no_window(&mut self, before: bool) {
        self.mutator_window_after_snapshot = before;
    }

    /// GCCONC slice 3: no mutator window before the snapshot is complete. A
    /// full cycle's pointer-set build and root scan run in the starting pause
    /// (the snapshot: roots shaded, TAMS recorded, SATB armed); a minor marks
    /// in one pause. Later phases keep their budget.
    fn phase_is_atomic(&self) -> bool {
        match self.phase {
            GcCyclePhase::BuildValidPointerSet | GcCyclePhase::RootScan => true,
            GcCyclePhase::MarkPropagation
            | GcCyclePhase::BlockPersistence
            | GcCyclePhase::AtomicFinalize => self.minor.is_some(),
            _ => false,
        }
    }

    pub(super) fn step_with_diagnostics<const DIAGNOSTICS: bool>(
        &mut self,
        budget: GcWorkBudget,
    ) -> GcCycleStepResult {
        if !self.phase_is_atomic() {
            return self.step_slice::<DIAGNOSTICS>(budget);
        }
        loop {
            let step = self.step_slice::<DIAGNOSTICS>(GcWorkBudget::unbounded());
            if step.completed || !self.phase_is_atomic() {
                return step;
            }
        }
    }

    fn step_slice<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) -> GcCycleStepResult {
        crate::snap_funnel!(Gc);
        let _allocation_guard = super::allocation_pacing::CollectorStepGuard::enter();
        let phase_before = self.phase;
        if self.phase == GcCyclePhase::Complete {
            return GcCycleStepResult {
                phase: phase_before,
                completed: true,
            };
        }

        let debt_before = self
            .trace
            .as_ref()
            .filter(|_| DIAGNOSTICS)
            .map(|_| GcDebtSnapshot::current());
        let step_start = Instant::now();
        self.active_step_start = Some(step_start);
        match self.phase {
            GcCyclePhase::BuildValidPointerSet => {
                self.step_build_valid_pointer_set::<DIAGNOSTICS>(budget)
            }
            GcCyclePhase::RootScan => self.step_root_scan::<DIAGNOSTICS>(budget),
            GcCyclePhase::MarkPropagation => {
                // A young collection's trace is survivor
                // work, not fixed cost (`tenuring::note_fixed_cost_drain`, as
                // the copying minor times its drain).
                let drain_started = if crate::pheap::young_collecting()
                    && super::tenuring::fixed_cost_has_reader()
                {
                    super::tenuring::thread_cpu_ns()
                } else {
                    None
                };
                let done = self.step_mark_propagation::<DIAGNOSTICS>(budget);
                super::tenuring::note_fixed_cost_drain(drain_started);
                done
            }
            GcCyclePhase::BlockPersistence => self.step_block_persistence::<DIAGNOSTICS>(budget),
            GcCyclePhase::AtomicFinalize => self.step_atomic_finalize::<DIAGNOSTICS>(budget),
            GcCyclePhase::Sweep => {
                let _heap_change = crate::gc::heap_generation::HeapChange::begin(
                    crate::gc::heap_generation::HeapChangeKind::Sweep,
                );
                self.step_sweep::<DIAGNOSTICS>(budget)
            }
            GcCyclePhase::Reclaim => {
                let _heap_change = crate::gc::heap_generation::HeapChange::begin(
                    crate::gc::heap_generation::HeapChangeKind::Reclaim,
                );
                self.step_reclaim::<DIAGNOSTICS>(budget)
            }
            GcCyclePhase::Complete => {}
        }
        self.active_step_start = None;
        let step_elapsed = step_start.elapsed();
        self.active_elapsed = self.active_elapsed.saturating_add(step_elapsed);
        if let Some(debt_before) = debt_before {
            let debt_after = GcDebtSnapshot::current();
            if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
                trace.record_pause_step(
                    phase_before,
                    self.phase,
                    budget.work_units,
                    step_elapsed,
                    debt_before,
                    debt_after,
                );
            } else if let Some(trace) = self
                .outcome
                .as_mut()
                .and_then(|outcome| outcome.trace.as_mut().filter(|_| DIAGNOSTICS))
            {
                trace.record_pause_step(
                    phase_before,
                    self.phase,
                    budget.work_units,
                    step_elapsed,
                    debt_before,
                    debt_after,
                );
            }
        }
        GcCycleStepResult {
            phase: phase_before,
            completed: self.phase == GcCyclePhase::Complete,
        }
    }

    #[cfg(test)]
    pub(super) fn set_weak_holder_order_for_tests(&mut self, holders: Vec<usize>) {
        assert_eq!(self.phase(), GcCyclePhase::AtomicFinalize);
        let state = self
            .atomic_finalize
            .get_or_insert_with(|| AtomicFinalizeCycleState::new(self.collection_kind, true));
        let mut weak = crate::weakref::FullWeakProcessingState::new();
        weak.set_holder_order_for_tests(holders);
        state.weak_processing = Some(weak);
    }

    pub(super) fn run_to_completion(mut self) -> GcCollectOutcome {
        // One call: the mutator never runs between these steps.
        while self.phase != GcCyclePhase::Complete {
            (self.step_impl)(&mut self, GcWorkBudget::unbounded());
        }
        self.outcome
            .take()
            .expect("completed GC cycle must produce an outcome")
    }

    pub(super) fn take_outcome(&mut self) -> Option<GcCollectOutcome> {
        self.outcome.take()
    }

    fn active_elapsed(&self) -> Duration {
        match self.active_step_start {
            Some(start) => self.active_elapsed.saturating_add(start.elapsed()),
            None => self.active_elapsed,
        }
    }

    fn active_elapsed_us(&self) -> u64 {
        self.active_elapsed().as_micros() as u64
    }

    fn step_build_valid_pointer_set<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(&self.trace)
        } else {
            None
        };
        let _ = budget;
        // No census: membership is the page classifier for every cycle
        // (`ValidPointerSet`). Earlier frames of the allocation path that
        // triggered this cycle can still leave heap addresses in the stack
        // region the root scan's frames are about to occupy; zero it so a
        // conservative scan does not read them as roots (#10182).
        scrub_dead_stack_below();
        // A minor whose sweep frees malloc judges weak references to malloc
        // objects by that sweep (`sweep_malloc` below); a full sweeps by marks.
        // No minor sweeps malloc (that was the copying minor's sweep): constant.
        let malloc_swept = false;
        self.valid_ptrs = Some(ValidPointerSet::for_cycle(malloc_swept));
        if self.minor.is_none() {
            begin_full_trace();
            if crate::pheap::sweep::judging() {
                // The ids the marker met: this trace does not read the old
                // cells that hold them.
                let valid_ptrs = self.valid_ptrs.as_ref().expect("valid pointer set built");
                for id in crate::pheap::cmark::take_ids() {
                    super::full_trace::observe_handle(id, valid_ptrs);
                }
            }
        }
        if DIAGNOSTICS {
            trace_phase_record(&mut self.trace, "build_valid_pointer_set", phase_start)
        };
        // Enable the incremental mark barrier for BOTH kinds. A budgeted
        // MINOR cycle sliced across mutator turns has the same lost-store
        // hazard as a Full one: a store into an already-traced object after
        // its slot was scanned would leave the stored child unmarked, and
        // the minor sweep frees it live (measured as a property-key UAF the
        // moment #6224's pacing made budgeted minors actually complete).
        // Minor barriers shade nursery children only — see
        // INCREMENTAL_MARK_BARRIER_MINOR_ONLY.
        {
            let valid_ptrs = self.valid_ptrs.as_ref().expect("valid pointer set built");
            // R-YOUNG-OUT, in the same pause and before the barrier arms and the
            // region shade runs: the young space reads live to this budgeted
            // full, so the shade below pushes only old referents and the trace,
            // the SATB drain and the weak passes never take a young object.
            if self.minor.is_none() && self.progress_kind.is_budgeted() {
                crate::arena::young_out_of_cycle();
                self.young_out = true;
            }
            incremental_mark_barrier_enable(valid_ptrs, self.minor.is_some());
            // R-YOUNG-ROOT: in the same pause, the young space's snapshot
            // contents are covered, so young parents owe no SATB log. Only a
            // budgeted cycle opens mutator windows; a synchronous full sees no
            // store and keeps reclaiming young garbage.
            if self.minor.is_none() && self.progress_kind.is_budgeted() {
                super::barrier::shade_young_root_region(valid_ptrs);
            }
        }

        self.phase = GcCyclePhase::RootScan;
    }

    fn step_root_scan<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) {
        let valid_ptrs = self.valid_ptrs.as_ref().expect("valid pointer set built");

        let minor_only = matches!(self.collection_kind, GcCollectionKind::Minor);
        #[cfg(perry_gc_instruments)]
        if self.root_scan.is_none() {
            // Decided once, before the first root. A cycle that returns to the
            // program before its marks are final keeps the usual order.
            self.life_split = super::diagnostic_hooks::life_armed()
                && budget.work_units == usize::MAX
                && !self.progress_kind.is_budgeted()
                && !self.mutator_window_after_snapshot
                && crate::pheap::collecting()
                && !crate::pheap::scan::comparing()
                && !crate::pheap::scan::deferred();
        }
        #[cfg(perry_gc_instruments)]
        let stack_after_trace = self.life_split;
        let _root_scan = self
            .root_scan
            .get_or_insert_with(|| RootScanCycleState::new(minor_only));
        #[cfg(perry_gc_instruments)]
        {
            _root_scan.stack_after_trace = stack_after_trace;
        }
        // Phase 4 (incremental old-gen, gated): allow the initial root-scan step
        // of a budgeted cycle to run unbudgeted scanners synchronously (a
        // bounded initial-mark pause), so the stepper can start on programs that
        // register unbudgeted mutable scanners. Marking still proceeds
        // incrementally in later steps (they don't consult this flag).
        let allow_synchronous_scanners =
            !self.progress_kind.is_budgeted() || super::gc_incremental_enabled();
        loop {
            let phase_name = self
                .root_scan
                .as_ref()
                .expect("root scan state exists")
                .trace_phase_name();
            #[cfg(perry_gc_instruments)]
            super::life_why::phase(self.root_scan.as_ref().map_or("", |r| r.life_why_name()));
            if crate::pheap::cmark::checking() || crate::pheap::cmark::starting_anywhere() {
                crate::pheap::cmark::ctx_phase(
                    self.root_scan.as_ref().map_or("", |r| r.life_why_name()),
                );
            }
            let phase_start = if DIAGNOSTICS {
                trace_phase_start(&self.trace)
            } else {
                None
            };
            let done = self
                .root_scan
                .as_mut()
                .expect("root scan state exists")
                .step_current_subphase::<DIAGNOSTICS>(
                    valid_ptrs,
                    &mut self.trace,
                    budget.work_units,
                    allow_synchronous_scanners,
                    self.minor.is_some(),
                );
            if DIAGNOSTICS {
                trace_phase_record(&mut self.trace, phase_name, phase_start)
            };
            if done {
                self.root_scan = None;
                if crate::pheap::sweep::judging() {
                    crate::pheap::cmark::lap("roots");
                }
                self.phase = GcCyclePhase::MarkPropagation;
                break;
            }
            if budget.work_units != usize::MAX {
                break;
            }
        }
    }

    fn step_mark_propagation<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) {
        #[cfg(perry_gc_instruments)]
        super::life_why::phase("propagation");
        if crate::pheap::cmark::checking() || crate::pheap::cmark::starting_anywhere() {
            crate::pheap::cmark::ctx_phase("propagation");
        }
        let valid_ptrs = self.valid_ptrs.as_ref().expect("valid pointer set built");
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(&self.trace)
        } else {
            None
        };
        let minor_only = matches!(self.collection_kind, GcCollectionKind::Minor);
        let trace_worklist = self
            .trace_worklist
            .get_or_insert_with(|| TraceWorklistCycleState::new(minor_only));
        let mut traced = trace_worklist.step::<DIAGNOSTICS>(
            valid_ptrs,
            budget.work_units,
            self.live_old_to_young_sticky.as_mut(),
            &mut self.ephemerons,
        );
        // `PHEAP_ROOTS=compare`: the precise trace is complete;
        // scan, compare, and trace once more what only the scan names.
        if traced && (crate::pheap::scan::comparing() || crate::pheap::scan::deferred()) {
            traced = super::noroots::after_trace(valid_ptrs);
        }
        #[cfg(perry_gc_instruments)]
        if traced && std::mem::take(&mut self.life_split) {
            super::diagnostic_hooks::life_roots_marked(self.minor.is_some());
            if crate::pheap::scan::scanning() {
                super::life_why::phase("conservative_stack");
                super::noroots::scan_roots(valid_ptrs);
                traced = false;
            }
        }
        if traced {
            // GCCOUNT1: the drain advances its cursor once per object it
            // traces, so the final cursor is the marked-object count.
            self.counts.marked_objects = self
                .counts
                .marked_objects
                .saturating_add(trace_worklist.cursor as u64);
            self.trace_worklist = None;
            if crate::pheap::sweep::judging() {
                crate::pheap::cmark::lap("trace");
            }
            self.phase = GcCyclePhase::BlockPersistence;
            // `PERRY_GC_CENSUS` pass 1: reachability is complete for a
            // synchronous full cycle (block persistence has not run yet).
            if self.minor.is_none() && self.trace_is_receiver_census(true) {
                super::census::census_pass1_if_armed();
                #[cfg(perry_gc_instruments)]
                super::diagnostic_hooks::life_full_marked();
            }
        }
        if DIAGNOSTICS {
            trace_phase_record(&mut self.trace, "trace_worklist", phase_start)
        };
    }

    /// Is the block-persistence pass redundant for THIS cycle? (#9628)
    ///
    /// The pass exists for one hazard, stated at
    /// `mark::mark_block_persisting_arena_objects`: an object that the
    /// mutator still holds **in a register** and will store somewhere after
    /// the collection returns, which the root scan cannot see. Its arena block
    /// survives (block reset is all-or-nothing and a neighbour is reachable),
    /// so the object's own memory is intact — but its individually-swept
    /// malloc children are freed under it, and the mutator then reads freed
    /// memory. Issues #43/#44.
    ///
    /// So the question the pass should ask is "can a root-invisible register
    /// hold a live object here?". A register or runtime-helper local can only
    /// hold an unrooted object where the collection runs INSIDE runtime code at
    /// an allocation point, and every such site asks for the conservative
    /// stack+register scan (`ManualGcScanGuard::force_full_scan`: the old-reclaim
    /// and nursery-churn valves, emergency reclaim, `perry/gc` `minor()`; see
    /// `scan_fallback::ConservativeScanSite`). A collection that does not ask for
    /// the scan is at a precise point (a safepoint poll, the pump boundary, an
    /// explicit `gc()`): every value live in a generated frame is rooted there
    /// (statepoint map or shadow slot, the two lowerings of one root-set
    /// analysis) and runtime-helper locals are rooted by handle scopes. The
    /// copying minor already MOVES objects at exactly these points, which is
    /// only sound because the root set there is complete.
    ///
    /// So the window substitutes for the scan exactly where the scan was
    /// requested and cannot run: a `Scan` decision on a target with no stack
    /// walk (wasm32, `roots::conservative_scan_is_effective`). Where the scan
    /// ran, it pinned those objects itself; where none was requested, there are
    /// none. Native never runs the pass (its scan is effective).
    ///
    /// The pass does not run merely because a shadow frame is live: on wasm that is the whole
    /// program (the event loop runs inside the generated main's frame), so every precise
    /// safepoint and pump-boundary cycle would force-mark its recent window. The pass pushes
    /// each resurrected object onto the trace worklist, so it also retains everything reachable
    /// FROM the dead objects.
    ///
    /// `PERRY_GC_BLOCK_PERSIST_ALWAYS=1` runs the pass on every cycle, for bisection.
    fn block_persistence_is_redundant(&self) -> bool {
        if block_persist_always_enabled() {
            return false;
        }
        super::roots::collection_point_is_precise()
    }

    fn step_block_persistence<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) {
        // #6010: block persistence exists to protect REGISTER-HELD recent
        // objects that precise (shadow-stack) roots can't see (#43/#44). A
        // cycle whose root scan ran the FULL conservative stack+register
        // scan (`ManualGcScanGuard::force_full_scan` — every automatic
        // direct-arm collection in a compiled program, and explicit `gc()`)
        // has already pinned exactly those objects, so resurrecting every
        // dead neighbor in the recent-block window is pure over-retention.
        // Low-allocation workloads never rotate the active block out of the
        // window, which made garbage there immortal — dead Maps/Sets kept
        // multi-MB external buffers for the life of the process (#6010:
        // 1.4 GB RSS on a Map-churn benchmark whose live heap was ~1 MB).
        // No block, no persistence window.
        if crate::pheap::full_only() || self.block_persistence_is_redundant() {
            if DIAGNOSTICS {
                self.log_block_persistence(false)
            };
            self.phase = GcCyclePhase::AtomicFinalize;
            return;
        }
        let valid_ptrs = self.valid_ptrs.as_ref().expect("valid pointer set built");
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(&self.trace)
        } else {
            None
        };
        let block_persist = if budget.work_units == usize::MAX && self.block_persist.is_none() {
            mark_block_persisting_arena_objects_remembering::<DIAGNOSTICS>(
                valid_ptrs,
                self.live_old_to_young_sticky.as_mut(),
            )
        } else {
            let block_persist = self
                .block_persist
                .get_or_insert_with(BlockPersistCycleState::new);
            if !block_persist.step::<DIAGNOSTICS>(
                valid_ptrs,
                budget.work_units,
                self.live_old_to_young_sticky.as_mut(),
            ) {
                if DIAGNOSTICS {
                    trace_phase_record(&mut self.trace, "block_persistence", phase_start)
                };
                return;
            }
            self.block_persist
                .take()
                .expect("block-persist state exists")
                .stats()
        };
        // GCCOUNT1: objects block persistence force-marked.
        self.counts.marked_objects = self
            .counts
            .marked_objects
            .saturating_add(block_persist.marked_objects as u64);
        if DIAGNOSTICS {
            trace_phase_record(&mut self.trace, "block_persistence", phase_start)
        };
        if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.block_persist = block_persist;
        }
        if DIAGNOSTICS {
            self.log_block_persistence(true)
        };
        self.phase = GcCyclePhase::AtomicFinalize;
    }

    /// `PERRY_GC_DIAG`: one line per collection saying whether the
    /// block-persistence window ran, under which scan decision, and the
    /// cumulative count of objects it has force-marked (`window=`).
    fn log_block_persistence(&self, ran: bool) {
        if !super::diagnostic_hooks::enabled() {
            return;
        }
        eprintln!(
            "[gc-block-persist] scan={} effective={} frame={} ran={} trigger={:?} window={}",
            u8::from(matches!(
                super::roots::conservative_stack_scan_decision(),
                super::roots::ConservativeStackScanDecision::Scan
            )),
            u8::from(super::roots::conservative_scan_is_effective()),
            u8::from(super::roots::shadow_stack_has_active_frame()),
            u8::from(ran),
            self.trigger_kind,
            super::block_persist_force_mark_count(),
        );
    }

    fn step_sweep<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(&self.trace)
        } else {
            None
        };
        if self.sweep_state.is_none() {
            let full_trace = self.minor.is_none();
            // Close the finalize->sweep gap: the barrier stayed enabled across
            // the mutator windows since AtomicFinalize ended. Trace whatever
            // it shaded there (so gap-born objects' children are live too),
            // then disable it — in the SAME slice that builds the sweep
            // state's block/fill snapshot below, so no mutator window exists
            // between barrier-off and snapshot.
            if incremental_mark_barrier_active() {
                let valid_ptrs = self.valid_ptrs.as_ref().expect("valid pointer set built");
                let mut gap_drain = TraceWorklistCycleState::new(!full_trace);
                while !gap_drain.step::<DIAGNOSTICS>(
                    valid_ptrs,
                    usize::MAX,
                    self.live_old_to_young_sticky.as_mut(),
                    &mut self.ephemerons,
                ) {}
                incremental_mark_barrier_disable();
            }
            if full_trace {
                finish_full_trace();
            }
            if crate::pheap::sweep::judging() {
                crate::pheap::cmark::lap("weak");
                super::pheap_cycle::verify_malloc_marks_at_end();
            }
            if self.trace_is_receiver_census(full_trace) {
                // `PERRY_GC_CENSUS` pass 2: marks are final and nothing is
                // swept yet; only synchronous full cycles are exact.
                super::census::census_take_if_armed_at_full_sweep_start();
                // Charter step 3 (`shape-fact-audit` only; nothing otherwise):
                // every live object's store facts agree with its shape.
                crate::object::shapes::store_kind::audit_heap_at_full_sweep_start();
            }

            crate::arena::note_sweep_started(self.progress_kind.is_budgeted());
            let (do_age_bump, reclaim_dead_old_blocks, targeted_old_blocks, sweep_malloc) =
                if self.minor.is_some() {
                    // Budgeted cycles must NOT age-bump: whole-cycle
                    // allocate-black (#6224 soundness) marks every mid-cycle
                    // birth, and the age-bump reads MARKED as "survived" —
                    // dead churn then tenures into old-gen two cycles later,
                    // where minors never reclaim it (measured: ~700 MB of
                    // tenured garbage on a churn loop, 928 MB RSS vs the
                    // synchronous collector's 524 MB with identical arena
                    // block counts). Promotion under incremental happens via
                    // the copied-minor path, which runs between budgeted
                    // cycles and ages genuinely-surviving objects only.
                    let age_bump = !self.progress_kind.is_budgeted();
                    // A young collection never sweeps malloc objects and no
                    // old block is a move's source.
                    (age_bump, false, None, false)
                } else {
                    (false, true, None, true)
                };
            self.sweep_state = Some(
                IncrementalSweepState::new(
                    do_age_bump,
                    reclaim_dead_old_blocks,
                    targeted_old_blocks,
                    sweep_malloc,
                    // Minor sweeps must retain every forwarding stub: old-gen
                    // parents are black leaves, so an unmarked stub can still
                    // be referenced (see ArenaSweepObjectsState docs).
                    !full_trace,
                )
                // #6010: dead Maps'/Sets' external side buffers are freed as
                // the first sweep subphase, budget-chunked — no ordinary
                // sweep path reaches collections that die inside the ACTIVE
                // nursery allocation block, and bulk block resets skip
                // per-object finalizers. Minor traces never mark the old
                // generation, so deadness there is only trusted for
                // untenured nursery headers.
                .with_dead_collection_finalize(
                    full_trace,
                    self.trace_is_receiver_census(full_trace),
                )
                // R-YOUNG-OUT: young blocks are the minor's; this full's sweep
                // neither walks, releases nor promotes them.
                .with_young_out(self.young_out_judged_by_minor()),
            );
        }
        let done = self
            .sweep_state
            .as_mut()
            .expect("sweep state exists")
            .step(budget.work_units);
        if DIAGNOSTICS {
            trace_phase_record(&mut self.trace, "sweep", phase_start)
        };
        if !done {
            return;
        }

        let sweep_state = self.sweep_state.take().expect("sweep state exists");
        self.sweep_units_walked_final = sweep_state.units_walked();
        self.sweep_birth_window = Some(sweep_state.birth_window());
        let sweep = sweep_state.stats();
        self.freed_bytes = sweep.freed_bytes;
        self.counts.marked_bytes = sweep.arena_live_bytes;
        self.counts.dead_objects = sweep.dead_objects;
        self.counts.dead_block_bytes = sweep.dead_block_bytes;
        if self.minor.is_some() {
            let young = crate::pheap::young_outcome();
            self.counts.promoted_objects = young.promoted_cells as u64;
            self.counts.promoted_bytes = young.promoted_bytes as u64;
            self.counts.rem_slots = young.remset_len as u64;
        }

        if self.minor.is_some() {
            if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
                trace.evacuation.retained_forwarded_stub_objects =
                    sweep.retained_forwarded_stub_objects;
                trace.evacuation.retained_forwarded_stub_bytes =
                    sweep.retained_forwarded_stub_bytes;
            }
        }
        if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.sweep = sweep;
            trace.old_pages = crate::arena::old_page_summary();
        }
        self.sweep = Some(sweep);
        // #7598: seed promote-on-first-copy from THIS completed collection.
        // Every cycle reaching here is a full or a non-copying minor — the two
        // blind spots of `retune_after_scavenge`, which only copying minors
        // feed. Policy, the self-reference argument and the two exclusions
        // below all live in `tenuring.rs`: allocate-black makes a budgeted
        // cycle's Eden read as ~100% live, and a conservative-scan cycle's
        // mark set is not a sound liveness measurement.
        if !self.progress_kind.is_budgeted()
            && matches!(
                super::roots::conservative_stack_scan_decision(),
                super::roots::ConservativeStackScanDecision::SkipDisabled
            )
        {
            super::tenuring::seed_promote_lock_from_sweep(
                sweep.eden_live_bytes as usize,
                sweep.eden_dead_bytes as usize,
            );
        }
        self.phase = GcCyclePhase::Reclaim;
    }

    fn step_reclaim<const DIAGNOSTICS: bool>(&mut self, budget: GcWorkBudget) {
        self.reclaim_state
            .get_or_insert_with(ReclaimCycleState::new);
        let mut remaining = budget.work_units;
        while remaining > 0 {
            let subphase = self
                .reclaim_state
                .as_ref()
                .expect("reclaim state exists")
                .subphase;
            match subphase {
                ReclaimSubphase::RememberedSet => {
                    let reclaim_start = if DIAGNOSTICS {
                        trace_phase_start(&self.trace)
                    } else {
                        None
                    };
                    let phase_start = if DIAGNOSTICS {
                        trace_phase_start(&self.trace)
                    } else {
                        None
                    };
                    let clear = {
                        let reclaim_state =
                            self.reclaim_state.as_mut().expect("reclaim state exists");
                        if reclaim_state.remembered_set_clear.is_none()
                            && self.pre_clear_dirty_snapshot.is_none()
                            && (self.minor.is_some() || self.progress_kind.is_budgeted())
                        {
                            // Minors leave untraced old parents alive; sliced
                            // fulls allow stores after a parent's mark visit.
                            // Both need pre-clear repair (#5029). A synchronous
                            // full has neither gap: its completed mark visits
                            // already fold every surviving parent's edges into
                            // live_old_to_young_sticky, and sweep retires the
                            // others. Do not visit those same slots twice.
                            self.pre_clear_dirty_snapshot =
                                Some(super::barrier::remembered_dirty_snapshot::<DIAGNOSTICS>());
                        }
                        // R-RS-ONE-STEP (TRIGFULL1): with the young space out,
                        // minors run between this cycle's steps; one that ran
                        // between the dirty snapshot and the restore would
                        // trace from a half-cleared remembered set and lose the
                        // entries its promotions record. Snapshot, clear and
                        // restore are one step (~0.1-0.15 ms measured).
                        #[cfg(test)]
                        let one_step =
                            self.young_out && !RS_ONE_STEP_SABOTAGED.with(std::cell::Cell::get);
                        #[cfg(not(test))]
                        let one_step = self.young_out;
                        reclaim_state
                            .remembered_set_clear
                            .get_or_insert_with(RememberedSetClearState::new)
                            .step_counted(if one_step { usize::MAX } else { remaining })
                    };
                    remaining = remaining.saturating_sub(clear.work_units);
                    if DIAGNOSTICS {
                        trace_phase_record(&mut self.trace, "remembered_set_clear", phase_start)
                    };
                    if clear.done {
                        let restore_start = if DIAGNOSTICS {
                            trace_phase_start(&self.trace)
                        } else {
                            None
                        };

                        if let Some(sticky) = self.live_old_to_young_sticky.as_ref() {
                            sticky.restore();
                        }
                        if let Some(snapshot) = self.pre_clear_dirty_snapshot.take() {
                            // No coverage set: a budgeted cycle interleaves
                            // with the mutator, and a store into an already
                            // dirty page leaves no trace, so nothing scanned
                            // earlier can be declared covered here.
                            restore_surviving_dirty_coverage::<DIAGNOSTICS>(
                                &snapshot,
                                &crate::fast_hash::new_ptr_hash_set(),
                                "budgeted_cycle",
                            );
                        }
                        let reclaim_state =
                            self.reclaim_state.as_mut().expect("reclaim state exists");
                        reclaim_state.remembered_set_clear = None;
                        reclaim_state.subphase = ReclaimSubphase::ConservativePins;
                        if DIAGNOSTICS {
                            trace_phase_record(
                                &mut self.trace,
                                "remembered_set_restore",
                                restore_start,
                            )
                        };
                    }
                    if DIAGNOSTICS {
                        trace_phase_record(&mut self.trace, "reclaim", reclaim_start)
                    };
                    if !clear.done {
                        break;
                    }
                }
                ReclaimSubphase::ConservativePins => {
                    let reclaim_start = if DIAGNOSTICS {
                        trace_phase_start(&self.trace)
                    } else {
                        None
                    };
                    let phase_start = if DIAGNOSTICS {
                        trace_phase_start(&self.trace)
                    } else {
                        None
                    };
                    let done = if self.minor.is_some() {
                        let clear = {
                            let reclaim_state =
                                self.reclaim_state.as_mut().expect("reclaim state exists");
                            reclaim_state
                                .conservative_pin_clear
                                .get_or_insert_with(ConservativePinClearState::new)
                                .step_counted(remaining)
                        };
                        remaining = remaining.saturating_sub(clear.work_units);
                        clear.done
                    } else {
                        true
                    };
                    if DIAGNOSTICS {
                        trace_phase_record(&mut self.trace, "conservative_pin_clear", phase_start)
                    };
                    if DIAGNOSTICS {
                        trace_phase_record(&mut self.trace, "reclaim", reclaim_start)
                    };
                    if done {
                        let reclaim_state =
                            self.reclaim_state.as_mut().expect("reclaim state exists");
                        reclaim_state.conservative_pin_clear = None;
                        reclaim_state.subphase = ReclaimSubphase::MallocTrim;
                    } else {
                        break;
                    }
                }
                ReclaimSubphase::MallocTrim => {
                    let reclaim_start = if DIAGNOSTICS {
                        trace_phase_start(&self.trace)
                    } else {
                        None
                    };
                    // Whether this full owes the memory back NOW: somebody
                    // asked for it (`gc()`, an emergency full) or memory
                    // pressure / idle reclaim requested the pool drain below.
                    // An ordinary full leaves freed pages to the allocator's
                    // own delayed purge; see `run_allocator_purge`.
                    let mut memory_owed = matches!(
                        self.progress_kind,
                        GcProgressKind::ExplicitSynchronous
                            | GcProgressKind::ExplicitFull
                            | GcProgressKind::EmergencyFull
                    );
                    // #7875: a critical-pressure / allocation-failure request
                    // drains only after a FULL sweep has released all idle
                    // arena blocks, and before allocator pressure relief so
                    // the newly-deallocated mappings participate in the trim.
                    let drained = if self.minor.is_none() {
                        crate::arena::drain_block_pool_if_requested()
                    } else {
                        None
                    };
                    if let Some(drained) = drained {
                        memory_owed = true;
                        if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
                            trace.sweep.pool_drained_blocks = drained.blocks;
                            trace.sweep.pool_drained_bytes = drained.bytes;
                            trace.sweep.returned_bytes =
                                trace.sweep.returned_bytes.saturating_add(drained.bytes);
                            trace.sweep.deallocated_blocks = trace
                                .sweep
                                .deallocated_blocks
                                .saturating_add(drained.blocks);
                            trace.sweep.deallocated_bytes =
                                trace.sweep.deallocated_bytes.saturating_add(drained.bytes);
                        }
                    }
                    if matches!(self.collection_kind, GcCollectionKind::Full) {
                        // The empty regions of the page heap: all of them where
                        // the memory is owed now or the program is idle, else
                        // those the next window cannot reach.
                        let all =
                            memory_owed || matches!(self.trigger_kind, GcTriggerKind::IdleReclaim);
                        crate::pheap::release_empty(
                            (!all).then(|| super::tenuring::scavenge_nursery_cap_effective_bytes()),
                        );
                    }
                    // #9612: release the capacity pruning left behind BEFORE
                    // purging, so the freed table pages are part of what the
                    // purge below hands back to the OS.
                    if self.minor.is_none() {
                        if let Some(shrink) = crate::object_value_doors::object_door!(
                            SHRINK_SHAPES,
                            crate::object::shapes::shrink_shape_tables
                        ) {
                            shrink();
                        }
                        super::shrink_malloc_registry();
                        crate::arena::shrink_page_tables();
                    }
                    let trim = run_malloc_trim(self.progress_kind);
                    // #9612: and purge the allocator the process actually uses.
                    // `run_malloc_trim` above addresses glibc / the macOS malloc
                    // zones; mimalloc is the `#[global_allocator]`, so without
                    // this a full collection frees objects the OS never gets
                    // back. Major-only, at the same point, outside the atomic
                    // tail.
                    let purge = run_allocator_purge(self.minor.is_none(), memory_owed);
                    if self.minor.is_none() && !memory_owed {
                        // R-COMPLETION-OWES-PURGE: the pages wait for the
                        // allocator's delayed purge; the next park forces it.
                        super::cycle_malloc_trim::note_park_purge_owed();
                    }
                    if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
                        trace.record_allocator_purge_maintenance(
                            purge.status,
                            purge.reason,
                            purge.elapsed_us,
                        );
                        if purge.status == AllocatorMaintenanceStatus::Executed {
                            trace.record_phase(
                                "allocator_purge",
                                Duration::from_micros(purge.elapsed_us),
                            );
                        }
                        if trim.status == AllocatorMaintenanceStatus::Executed {
                            trace.record_phase(
                                "malloc_trim",
                                Duration::from_micros(trim.elapsed_us),
                            );
                        }
                        trace.record_malloc_trim_maintenance(
                            trim.status,
                            trim.reason,
                            trim.elapsed_us,
                        );
                    }
                    if DIAGNOSTICS {
                        trace_phase_record(&mut self.trace, "reclaim", reclaim_start)
                    };
                    self.reclaim_state
                        .as_mut()
                        .expect("reclaim state exists")
                        .subphase = ReclaimSubphase::Publish;
                    remaining -= 1;
                }
                ReclaimSubphase::Publish => {
                    let reclaim_start = if DIAGNOSTICS {
                        trace_phase_start(&self.trace)
                    } else {
                        None
                    };
                    self.publish_reclaim_outcome::<DIAGNOSTICS>();
                    // #9754: per-table young-log rows for this cycle's root
                    // scans (initial + final remark), labelled by cycle kind.
                    if DIAGNOSTICS {
                        super::young_log::report_and_reset(if self.minor.is_some() {
                            "budgeted_minor"
                        } else {
                            "budgeted_full"
                        });
                    }
                    if DIAGNOSTICS {
                        trace_phase_record(&mut self.trace, "reclaim", reclaim_start)
                    };
                    self.reclaim_state
                        .as_mut()
                        .expect("reclaim state exists")
                        .subphase = ReclaimSubphase::Done;
                    self.phase = GcCyclePhase::Complete;
                    break;
                }
                ReclaimSubphase::Done => {
                    self.phase = GcCyclePhase::Complete;
                    break;
                }
            }
        }
    }

    fn publish_reclaim_outcome<const DIAGNOSTICS: bool>(&mut self) {
        #[cfg(any(test, debug_assertions))]
        super::verify::verify_remembered_set_after_collection(self.minor.is_some());
        crate::arena::advance_block_pool_reuse_window();
        let elapsed_us = self.active_elapsed_us();
        GC_STATS.with(|stats| {
            stats
                .borrow_mut()
                .record_collection(self.freed_bytes, elapsed_us);
        });
        // Every collection is logged, full ones included: a full runs with
        // DIAGNOSTICS off (run_to_completion), and PERRY_GC_LOG missed all of them.
        super::diagnostic_hooks::collection_log(
            self.minor.is_none(),
            self.trigger_kind,
            self.freed_bytes,
            elapsed_us,
            &self.counts,
        );

        if let Some(minor) = self.minor.as_ref() {
            restore_minor_in_alloc(minor.prev_in_alloc);
        }
        if let Some(trace) = self.trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.pause_us = elapsed_us;
            trace.capture_layout_scans();
        }
        // Births since the sweep's snapshot are live at completion too.
        let (born_live, born_large, born_old_late) = self
            .sweep_birth_window
            .take()
            .map_or((0, 0, 0), |window| window.walk_births());
        let (arena_live_bytes, arena_large_live) = match self.sweep {
            Some(sweep) => (
                sweep.arena_live_bytes.saturating_add(born_live) as usize,
                Some(sweep.arena_large_live_bytes.saturating_add(born_large) as usize),
            ),
            None => (crate::arena::arena_live_allocated_bytes(), None),
        };
        // #7865: arena-growth pacing tests a POST-collection occupancy, which
        // is the same kind of quantity as its post-full baseline. Recorded here
        // rather than per-kind because this is the one site both kinds reach.
        super::policy::note_collection_finished_arena_occupancy(self.minor.is_none());
        if self.minor.is_none() {
            // R-BASELINE-MARKED (TRIGFULL1): the baseline is what the snapshot
            // held and the mark kept, not the occupancy at completion. Old
            // bytes born since the snapshot (above a TAMS, below one with a
            // bit, after the sweep's snapshot) are growth toward the next band.
            // A marking cycle's snapshot is its t0.
            let (cycle_old, cycle_external) = crate::pheap::cmark::take_growth();
            let born_old =
                born_old_since_snapshot(born_old_late as usize).saturating_add(cycle_old);
            finish_full_old_reclaim_baseline(born_old, cycle_external);
            super::allocation_pacing::finish_full(
                arena_live_bytes.saturating_add(super::policy::external_side_live_bytes()),
                self.freed_bytes as usize,
                arena_large_live,
                born_old.saturating_add(cycle_external),
            );
        }

        let malloc_swept = self.minor.is_none();

        super::barrier::set_birth_extra_flags(0);
        crate::arena::clear_cycle_tams(self.young_out);
        self.outcome = Some(GcCollectOutcome {
            freed_bytes: self.freed_bytes,
            malloc_swept,
            trace: self.trace.take(),
        });
    }
}

/// R-BASELINE-MARKED: old bytes born since the open full's snapshot, read from
/// the mark state at publish (before the TAMS are dropped): above a TAMS, with
/// a bit below one (`gc_note_cycle_birth`), and `late` past the sweep's snapshot.
pub(super) fn born_old_since_snapshot(late: usize) -> usize {
    let bits = super::barrier::take_cycle_old_bit_birth_bytes();
    #[cfg(test)]
    if BASELINE_OCCUPANCY_SABOTAGED.with(std::cell::Cell::get) {
        return 0;
    }
    crate::arena::old_bytes_above_tams()
        .saturating_add(bits)
        .saturating_add(late)
}

#[cfg(test)]
thread_local! {
    /// Sabotage for the R-BASELINE-MARKED fixture: the baseline is the
    /// occupancy at completion again.
    pub(in crate::gc) static BASELINE_OCCUPANCY_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

impl Drop for GcCycleState {
    fn drop(&mut self) {
        // Both kinds enable the barrier now (minor cycles too); never let the
        // raw valid-ptrs pointer dangle past the cycle that owns the set.
        if self.phase != GcCyclePhase::Complete {
            // A page-heap collection has to reach its
            // page pass; see `pheap::close_abandoned`.
            crate::pheap::close_abandoned();
            if self.minor.is_none() {
                super::full_trace::abort_full_trace();
            }
            incremental_mark_barrier_disable();
            super::barrier::set_birth_extra_flags(0);
            crate::arena::clear_cycle_tams(self.young_out);
            clear_mark_seeds();
        }
    }
}

/// Zero `DEAD_STACK_SCRUB_WORDS` words of the stack immediately below the
/// caller's frame. The region is dead (below the stack pointer of every live
/// frame), so writing it cannot change program state; it only erases what
/// frames that already returned left there.
#[inline(never)]
pub(super) fn scrub_dead_stack_below() {
    let mut words = [0u64; DEAD_STACK_SCRUB_WORDS];
    // Force the zeros to be materialized in this frame.
    std::hint::black_box(&mut words);
}

/// 16 KiB: deeper than the census walk's frames.
const DEAD_STACK_SCRUB_WORDS: usize = 2048;

mod alloc_flag;
pub(super) use alloc_flag::restore_minor_in_alloc;

#[path = "cycle/weak_ephemerons.rs"]
mod weak_ephemerons;
