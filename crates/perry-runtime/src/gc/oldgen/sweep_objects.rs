//! The arena object walk of a sweep, split from `oldgen.rs` for the 2000-line
//! file cap when #10182 added block-granular reclamation to it.

use super::*;

pub(super) struct ArenaSweepObjectsState {
    cursor: crate::arena::ArenaObjectCursor,
    /// R-WORK-COUNTS-SWEEP: the headers budgeted steps have processed, one
    /// work unit each.
    walked: usize,
    /// Dead old headers awaiting one batched page-index removal (see `sweep_batch`).
    pending_old_unregister: super::sweep_batch::PendingOldUnregister,
    /// Page accounting of consecutive single-page old objects, applied once per
    /// page (see `arena::page_meta::sweep_tally`). `usize::MAX` when empty.
    old_page_tally_page: usize,
    old_page_tally: crate::arena::OldPageSweepTally,
    block_snapshots: Vec<crate::arena::ArenaBlockSnapshot>,
    block_has_live: Vec<bool>,
    /// R-SNAPSHOT-INDEX: the region bases of `block_snapshots`, taken with
    /// it. Every consumer of `block_has_live` names a block by them.
    bases: crate::arena::ArenaIndexBases,
    resettable_general_n: usize,
    old_block_start: usize,
    do_age_bump: bool,
    reclaim_dead_old_blocks: bool,
    /// This sweep follows a MINOR trace, whose mark bits say nothing about the
    /// old generation: old-gen parents are black leaves whose slots are only
    /// visited through dirty remembered-set pages, so an object reachable only
    /// from a non-dirty old parent is never marked. "Unmarked" therefore does
    /// NOT imply "dead" for anything in the old generation.
    ///
    /// Two consequences, both handled below:
    ///
    /// * Forwarding stubs must ALL be retained: array growth installs
    ///   PERMANENT stubs (#6228 — stale pre-growth pointers keep resolving for
    ///   reads, references are never rewritten). An old parent (e.g. a
    ///   long-lived Map's entries buffer) whose page is no longer dirty never
    ///   marks the stub its slot points at, so reclaiming it is a
    ///   use-after-free.
    /// * Ordinary old-gen objects must not be reclaimed either (#6892). The
    ///   minor never frees their memory, but `reclaim_dead_object` still runs
    ///   `finalize_dead_arena_payload` on them, which wipes a LIVE object's GC
    ///   slot-layout mask and payload side tables and frees its external
    ///   payload buffers.
    ///
    /// Full traces DO visit every live parent, so mark-based reclaim stays
    /// sound there (and bounds the accumulation).
    minor_sweep: bool,
    /// Old-gen blocks selected for page defrag this cycle. Every indexed
    /// occupant was evacuated out during this same cycle, so what is left
    /// really is reclaimable even in a minor — and the block-level reclaim
    /// needs `block_has_live` to stay false for them.
    targeted_old_blocks: Option<crate::fast_hash::PtrHashSet<usize>>,
    pub(super) freed_bytes: u64,
    pub(super) retained_forwarded_stub_objects: usize,
    pub(super) retained_forwarded_stub_bytes: usize,
    /// #7598 Eden census: see `SweepTraceStats`.
    pub(super) eden_live_bytes: u64,
    pub(super) eden_dead_bytes: u64,
    pub(super) arena_live_bytes: u64,
    /// See `SweepTraceStats::arena_large_live_bytes`.
    pub(super) arena_large_live_bytes: u64,
    /// #7901: see `SweepTraceStats::arena_live_from_space_bytes`.
    pub(super) arena_live_from_space_bytes: u64,
    active_survivor_blocks: std::ops::Range<usize>,
    /// Blocks this sweep reclaims without entering (`skip_dead_blocks`), and
    /// their bump bytes.
    dead_blocks: u64,
    pub(super) dead_block_bytes: u64,
    /// GCCOUNT1: objects `reclaim_dead_object` reclaimed one by one.
    pub(super) dead_objects: u64,
    /// Per block: this sweep parsed every header of it, found no hole and
    /// freed nothing in it, so the hole-list rebuild need not parse it.
    hole_free: Vec<bool>,
    /// The full's dead-owner prune already dropped the side-table entries of
    /// every dead object, so a dead payload skips its own table removals.
    full_dead_owners_pruned: bool,
    /// #10241: a promoted-cohort full armed `promoted_cohort`'s survival
    /// probe, and this is the synchronous full sweep that answers it.
    survival_probe: bool,
}

impl ArenaSweepObjectsState {
    pub(super) fn new(
        do_age_bump: bool,
        reclaim_dead_old_blocks: bool,
        minor_sweep: bool,
        targeted_old_blocks: Option<crate::fast_hash::PtrHashSet<usize>>,
    ) -> Self {
        let n_blocks = crate::arena::arena_block_count();
        let block_snapshots = crate::arena::arena_block_snapshots();
        let bases = crate::arena::arena_index_bases();
        crate::arena::old_pages_reset_sweep_accounting();
        // #11842: no hole may be handed out while this walk runs; the walk's
        // end lists them again (`push_live_block_holes`).
        if reclaim_dead_old_blocks {
            super::old_free_forget_until_rebuild();
        }
        Self {
            cursor: crate::arena::ArenaObjectCursor::new(crate::arena::ArenaWalkOrder::BlockIndex),
            walked: 0,
            pending_old_unregister: Default::default(),
            old_page_tally_page: usize::MAX,
            old_page_tally: Default::default(),
            block_snapshots,
            block_has_live: vec![false; n_blocks],
            bases,
            resettable_general_n: bases.survivor0,
            old_block_start: bases.old,
            do_age_bump,
            reclaim_dead_old_blocks,
            minor_sweep,
            targeted_old_blocks,
            freed_bytes: 0,
            retained_forwarded_stub_objects: 0,
            retained_forwarded_stub_bytes: 0,
            eden_live_bytes: 0,
            eden_dead_bytes: 0,
            arena_live_bytes: 0,
            arena_large_live_bytes: 0,
            arena_live_from_space_bytes: 0,
            active_survivor_blocks: crate::arena::active_survivor_block_index_range(),
            dead_blocks: 0,
            dead_block_bytes: 0,
            dead_objects: 0,
            hole_free: vec![false; n_blocks],
            full_dead_owners_pruned: false,
            // The probe reads the whole-block walk of a full's sweep, whose
            // marks are final; a minor's sweep never feeds it.
            survival_probe: !minor_sweep
                && super::super::promoted_cohort::survival::survival_probe_armed(),
        }
    }

    /// The synchronous full's dead-owner prune ran before this sweep. Its
    /// entries are gone only for a sweep that reclaims every unmarked object
    /// of the heap: not a minor's, a targeted one or a quarantining one. That
    /// sweep also reclaims its wholly dead blocks without visiting them.
    pub(super) fn note_full_dead_owners_pruned(&mut self, synchronous_full_trace: bool) {
        self.full_dead_owners_pruned = synchronous_full_trace
            && !self.minor_sweep
            && !crate::arena::old_sweep_quarantine_enabled()
            && self.reclaim_dead_old_blocks
            && self.targeted_old_blocks.is_none();
        if self.full_dead_owners_pruned {
            self.skip_dead_blocks();
        }
    }

    /// Reclaim every wholly dead block of this synchronous full's snapshot
    /// without visiting its objects. A block qualifies when
    ///
    /// * its mark bitmap is clear: the trace, whose marks are final, reached
    ///   none of its objects, and nothing is born while a synchronous full
    ///   runs;
    /// * no object of it owes per-object work when it dies
    ///   (`MarkBits::sweeps_per_object`): no type with a finalize hook was born
    ///   into it, and nothing in it was pinned (a pinned object is kept
    ///   unmarked) or became a forwarding stub. What any other dead object
    ///   owes, its element-shape and layout records, the dead-owner prune has
    ///   already removed;
    /// * the cleanup that follows resets or releases a block with no live
    ///   object: general blocks outside the recent window, survivor blocks and
    ///   old blocks. The recent general window keeps its dead blocks across a
    ///   sweep and the longlived arena has no dead-block cleanup, so both keep
    ///   the per-object path.
    ///
    /// A reclaimed block contributes nothing to `block_has_live`, which is the
    /// only liveness the cleanup reads.
    fn skip_dead_blocks(&mut self) {
        let survivors = crate::arena::survivor_block_index_range();
        #[cfg(test)]
        let forget = super::dead_blocks::sabotage::get()
            & super::dead_blocks::sabotage::FORGET_PER_OBJECT_SWEEP
            != 0;
        #[cfg(not(test))]
        let forget = false;
        let mut skip = vec![false; self.block_snapshots.len()];
        let mut any = false;
        for (block_idx, snapshot) in self.block_snapshots.iter().enumerate() {
            if snapshot.data == 0 || snapshot.offset == 0 {
                continue;
            }
            let general = block_idx < self.resettable_general_n && !snapshot.large_storage;
            let cleanup_reclaims_dead_block = if general {
                !crate::arena::general_block_in_recent_window(block_idx)
            } else {
                survivors.contains(&block_idx) || block_idx >= self.old_block_start
            };
            if !cleanup_reclaims_dead_block {
                continue;
            }
            let marks = crate::arena::MarkBits::of(snapshot.data);
            // SAFETY: a snapshotted block stays allocated until this sweep's
            // cleanup.
            if unsafe { (marks.sweeps_per_object() && !forget) || marks.any_marked() } {
                continue;
            }
            skip[block_idx] = true;
            any = true;
            let bytes = snapshot.offset as u64;
            if self.survival_probe {
                super::super::promoted_cohort::survival::note_probe_block_swept(
                    snapshot.data,
                    snapshot.offset,
                    0,
                );
            }
            self.freed_bytes = self.freed_bytes.saturating_add(bytes);
            if general {
                self.eden_dead_bytes = self.eden_dead_bytes.saturating_add(bytes);
            }
            self.dead_blocks += 1;
            self.dead_block_bytes = self.dead_block_bytes.saturating_add(bytes);
        }
        #[cfg(test)]
        // SAFETY: as above.
        unsafe {
            super::dead_blocks::check_reclaimed_blocks(&self.block_snapshots, &skip, forget)
        };
        if any {
            self.cursor.set_skip_blocks(skip);
            super::dead_blocks::note_dead_blocks_reclaimed(self.dead_blocks, self.dead_block_bytes);
        }
    }

    /// R-YOUNG-OUT (TRIGFULL1): never enter a young block of this sweep's
    /// snapshot (generation `Nursery`: Eden, survivor spaces, young-large
    /// extents). Its objects read live to the whole budgeted full (TAMS at the
    /// block's start) and the copying minor judges them, so the walk would free
    /// nothing in it. The block counts as live for the cleanup, and its bump
    /// bytes enter the live census exactly as the walk would have counted them.
    /// A budgeted full never takes `skip_dead_blocks` (synchronous fulls only),
    /// so this is the cursor's only skip set.
    pub(super) fn skip_young_blocks(&mut self) {
        debug_assert!(!self.full_dead_owners_pruned);
        let mut skip = vec![false; self.block_snapshots.len()];
        let mut any = false;
        for (block_idx, snapshot) in self.block_snapshots.iter().enumerate() {
            if snapshot.data == 0
                || crate::arena::classify_heap_generation(snapshot.data)
                    != crate::arena::HeapGeneration::Nursery
            {
                continue;
            }
            skip[block_idx] = true;
            any = true;
            if let Some(slot) = self.block_has_live.get_mut(block_idx) {
                *slot = true;
            }
            let bytes = snapshot.offset as u64;
            if bytes == 0 {
                continue;
            }
            self.arena_live_bytes = self.arena_live_bytes.saturating_add(bytes);
            if snapshot.large_storage {
                if bytes >= super::LARGE_LIVE_MIN_BYTES {
                    self.arena_large_live_bytes += bytes;
                }
                continue;
            }
            if block_idx < self.resettable_general_n {
                self.eden_live_bytes = self.eden_live_bytes.saturating_add(bytes);
            }
            if crate::arena::block_in_copying_from_space(
                block_idx,
                self.resettable_general_n,
                &self.active_survivor_blocks,
            ) {
                self.arena_live_from_space_bytes =
                    self.arena_live_from_space_bytes.saturating_add(bytes);
            }
        }
        if any {
            self.cursor.set_skip_blocks(skip);
        }
    }

    /// #7437: rebuild the old-gen hole free list once the object walk
    /// completes — block liveness is final at that point, and the block
    /// cleanup that follows only touches blocks with NO live object, which
    /// the rebuild's filter already skips.
    ///
    /// The rebuild also skips a live block that provably holds no hole, i.e.
    /// no header with `obj_type == 0`: this sweep parsed every header of it
    /// itself (`sweep_whole_block`), found none that does not parse as an
    /// object and freed nothing in it (`hole_free`). On a pacing full that
    /// keeps one promoted JSON tree, the rebuild otherwise re-parses the whole
    /// tree to find no hole.
    pub(super) fn push_live_block_holes(&mut self) {
        if self.reclaim_dead_old_blocks {
            let old_block_start = self.index_bases().old;
            let block_has_live = &self.block_has_live;
            let hole_free = &self.hole_free;
            let mut skipped = 0u64;
            super::old_free_rebuild_from_old_blocks(old_block_start, |block_idx| {
                if block_idx < old_block_start
                    || !block_has_live.get(block_idx).copied().unwrap_or(false)
                {
                    return false;
                }
                if hole_free.get(block_idx).copied().unwrap_or(false) {
                    skipped += 1;
                    return false;
                }
                true
            });
            super::dead_blocks::note_hole_rebuild_blocks_skipped(skipped);
            if crate::gc::diagnostic_hooks::enabled() {
                eprintln!(
                    "[gc-old-free] reusable_bytes={} rebuild_skipped_blocks={skipped}",
                    super::old_free_bytes()
                );
            }
        }
    }

    pub(super) fn step(&mut self, budget: usize) -> bool {
        let mut remaining = budget;
        let mut done = false;
        if budget == usize::MAX && self.cursor.at_block_boundary() {
            while let Some((block_idx, data, offset, size)) = self.cursor.next_whole_block() {
                let live_before = self.arena_live_bytes;
                // SAFETY: the block was snapshotted by this sweep's cursor.
                unsafe { self.sweep_whole_block(block_idx, data, offset, size) };
                if self.survival_probe {
                    super::super::promoted_cohort::survival::note_probe_block_swept(
                        data,
                        offset,
                        self.arena_live_bytes - live_before,
                    );
                }
            }
            remaining = 0;
            done = true;
        }
        while remaining > 0 {
            let Some((header_ptr, block_idx)) = self.cursor.next() else {
                done = true;
                break;
            };
            remaining -= 1;
            self.walked += 1;
            self.process_object(header_ptr as *mut GcHeader, block_idx);
        }
        // Never leave a dead header in the page index, or a page's accounting
        // unapplied, across a step boundary. The tally goes first: the
        // unregister flush zeroes the accounting of pages it empties.
        if self.page_tally_order_kept() {
            self.apply_old_page_tally();
            self.pending_old_unregister.flush();
        } else {
            self.pending_old_unregister.flush();
            self.apply_old_page_tally();
        }
        done
    }

    /// R-WORK-COUNTS-SWEEP: the units this walk has run in budgeted steps.
    pub(super) fn units_walked(&self) -> usize {
        self.walked
    }

    /// What the sweep's walk did not reach: see [`SweepBirthWindow`].
    pub(super) fn birth_window(&self) -> SweepBirthWindow {
        // Quarantine releases no block, so no snapshotted extent is reused.
        let released_live = if crate::arena::old_sweep_quarantine_enabled() {
            vec![true; self.block_has_live.len()]
        } else {
            self.block_has_live.clone()
        };
        SweepBirthWindow {
            snapshots: self.block_snapshots.clone(),
            released_live,
        }
    }

    /// Sweep one whole block in a single pass (#10182). It visits exactly the
    /// headers `ArenaObjectCursor::next_budgeted` yields for the block and
    /// handles each exactly as `process_object` would. The common case — a
    /// marked, unpinned, unforwarded object in a block that does not age-bump —
    /// is `keep_live_object` with the per-block constants (old or general,
    /// from-space membership, age bumping) hoisted out of the loop; every other
    /// header goes through `process_object` unchanged.
    ///
    /// # Safety
    /// `data`/`offset`/`size` are an arena block as this sweep's cursor
    /// snapshotted it.
    unsafe fn sweep_whole_block(
        &mut self,
        block_idx: usize,
        data: usize,
        offset: usize,
        size: usize,
    ) {
        let is_old = block_idx >= self.old_block_start;
        let general = block_idx < self.resettable_general_n && !self.large_block(block_idx);
        let age_bump = self.do_age_bump && general;
        let from_space = general
            && crate::arena::block_in_copying_from_space(
                block_idx,
                self.resettable_general_n,
                &self.active_survivor_blocks,
            );
        #[cfg(test)]
        let record_live = super::dead_blocks::sabotage::get()
            & super::dead_blocks::sabotage::FORGET_WHOLE_BLOCK_LIVE
            == 0;
        #[cfg(not(test))]
        let record_live = true;
        let mut kept_live = false;
        let freed_before = self.freed_bytes;
        let mut clean = true;
        // Every header of the walk is in this block: its mark bits once.
        let marks = Some(crate::arena::MarkBits::of(data));
        let mut cursor = 0usize;
        while cursor < offset {
            let aligned = (cursor + 7) & !7;
            if aligned >= offset {
                break;
            }
            let header = (data + aligned) as *mut GcHeader;
            let total_size = (*header).size as usize;
            if total_size == 0 || total_size > size {
                break;
            }
            cursor = aligned + total_size;
            if !crate::gc::gc_type_is_arena_walkable((*header).obj_type) {
                clean = false;
                continue;
            }
            let flags = crate::gc::mark_state::flags_in(marks, header);
            if age_bump
                || flags & (GC_FLAG_MARKED | GC_FLAG_PINNED | GC_FLAG_FORWARDED) != GC_FLAG_MARKED
            {
                self.process_object_in(marks, header, block_idx);
                continue;
            }
            if is_old {
                self.account_old_object(
                    header,
                    total_size,
                    true,
                    flags & GC_FLAG_SHAPE_SHARED != 0,
                );
            }
            kept_live = true;
            if general {
                self.eden_live_bytes = self.eden_live_bytes.saturating_add(total_size as u64);
            }
            self.arena_live_bytes = self.arena_live_bytes.saturating_add(total_size as u64);
            if total_size as u64 >= super::LARGE_LIVE_MIN_BYTES {
                self.arena_large_live_bytes += total_size as u64;
            }
            if from_space {
                self.arena_live_from_space_bytes = self
                    .arena_live_from_space_bytes
                    .saturating_add(total_size as u64);
            }
            (*header).gc_flags = flags & !GC_FLAG_MARKED;
            crate::gc::mark_state::clear_marked_in(marks, header);
        }
        if kept_live
            && record_live
            && let Some(slot) = self.block_has_live.get_mut(block_idx)
        {
            *slot = true;
        }
        if is_old {
            let whole = (cursor + 7) & !7 >= offset;
            if let Some(slot) = self.hole_free.get_mut(block_idx) {
                *slot = clean && whole && self.freed_bytes == freed_before;
            }
        }
    }

    /// Account one swept old object on its page(s), batching single-page
    /// objects per page.
    #[inline(always)]
    fn account_old_object(
        &mut self,
        header: *mut GcHeader,
        total_size: usize,
        live: bool,
        pinned: bool,
    ) {
        // I1: a live never-move object holds its page like a pinned one
        // (the one-by-one path below applies the same rule).
        let pinned = pinned || (live && unsafe { crate::gc::never_move::is_never_move(header) });
        match crate::arena::old_object_single_page(header as usize, total_size) {
            Some(page) => {
                if page != self.old_page_tally_page {
                    self.apply_old_page_tally();
                    self.old_page_tally_page = page;
                }
                self.old_page_tally.add(total_size, live, pinned);
            }
            None => crate::arena::old_page_account_swept_object(
                header as usize,
                total_size,
                live,
                pinned,
            ),
        }
    }

    fn apply_old_page_tally(&mut self) {
        if self.old_page_tally_page != usize::MAX {
            crate::arena::old_page_account_swept_tally(
                self.old_page_tally_page,
                &self.old_page_tally,
            );
        }
        self.old_page_tally_page = usize::MAX;
        self.old_page_tally = Default::default();
    }

    /// The tally is applied before every page-index flush (always, outside the
    /// sabotaged test).
    #[inline(always)]
    fn page_tally_order_kept(&self) -> bool {
        #[cfg(test)]
        {
            use super::dead_blocks::sabotage;
            sabotage::get() & sabotage::FORGET_PAGE_TALLY_ORDER == 0
        }
        #[cfg(not(test))]
        true
    }

    /// Queue a dead old header's page-index removal, applying the page tally
    /// first when the queue is about to flush.
    unsafe fn defer_old_unregister(&mut self, header: *mut GcHeader, total_size: usize) {
        if self.pending_old_unregister.flushes_on_next_defer() && self.page_tally_order_kept() {
            self.apply_old_page_tally();
        }
        self.pending_old_unregister.defer(header, total_size);
    }

    pub(super) fn block_has_live(&self) -> &[bool] {
        &self.block_has_live
    }

    pub(super) fn block_snapshots(&self) -> &[crate::arena::ArenaBlockSnapshot] {
        &self.block_snapshots
    }

    /// R-SNAPSHOT-INDEX: the bases `block_has_live` and `block_snapshots`
    /// are indexed by, for the hole rebuild and the block cleanup after the
    /// walk. Never the current ones: a budgeted sweep's windows grow the
    /// arenas before the old one.
    pub(super) fn index_bases(&self) -> crate::arena::ArenaIndexBases {
        #[cfg(test)]
        if super::dead_blocks::sabotage::get() & super::dead_blocks::sabotage::CURRENT_INDEX_BASES
            != 0
        {
            return crate::arena::arena_index_bases();
        }
        self.bases
    }

    pub(super) fn maybe_print_diag(&self) {
        if !crate::gc::diagnostic_hooks::enabled() {
            return;
        }
        let live_general = (0..self.resettable_general_n)
            .filter(|&i| self.block_has_live[i])
            .count();
        let live_ll = (self.resettable_general_n..self.block_has_live.len())
            .filter(|&i| self.block_has_live[i])
            .count();
        eprintln!(
            "[gc] blocks: general={} ({} live), non_general={} ({} live, survivors+longlived+old), freed_bytes={} retained_forwarded_stub_bytes={} retained_forwarded_stub_objects={} dead_blocks_reclaimed={} dead_block_bytes_reclaimed={}",
            self.resettable_general_n,
            live_general,
            self.block_has_live.len() - self.resettable_general_n,
            live_ll,
            self.freed_bytes,
            self.retained_forwarded_stub_bytes,
            self.retained_forwarded_stub_objects,
            self.dead_blocks,
            self.dead_block_bytes,
        );
    }

    fn process_object(&mut self, header: *mut GcHeader, block_idx: usize) {
        unsafe { self.process_object_in(crate::gc::mark_state::bits_of(header), header, block_idx) }
    }

    /// [`Self::process_object`] with the mark bits of the header's block
    /// already resolved.
    fn process_object_in(
        &mut self,
        marks: Option<crate::arena::MarkBits>,
        header: *mut GcHeader,
        block_idx: usize,
    ) {
        unsafe {
            let age_bump_this = self.do_age_bump && block_idx < self.resettable_general_n;
            let flags = crate::gc::mark_state::flags_in(marks, header);
            if flags == 0 {
                self.reclaim_dead_object(header, block_idx);
                return;
            }
            if flags & GC_FLAG_PINNED != 0 {
                self.keep_live_object(
                    marks,
                    header,
                    block_idx,
                    LiveObject {
                        flags,
                        age_bump_this,
                        pinned: true,
                    },
                    true,
                );
                return;
            }
            if flags & GC_FLAG_FORWARDED != 0 {
                self.process_forwarded_object(marks, header, block_idx, flags);
                return;
            }
            if flags & GC_FLAG_MARKED == 0 && self.unmarked_is_provably_dead(block_idx) {
                self.reclaim_dead_object(header, block_idx);
            } else {
                self.keep_live_object(
                    marks,
                    header,
                    block_idx,
                    LiveObject {
                        flags,
                        age_bump_this,
                        pinned: false,
                    },
                    true,
                );
            }
        }
    }

    /// Does `flags & MARKED == 0` actually prove this object is garbage?
    ///
    /// Only when the trace that produced the marks covered the object's
    /// generation. A minor trace never marks the old generation (see
    /// `minor_sweep`), so an unmarked old-gen object is merely *unvisited* —
    /// it stays live and must not be finalized. #6892: reclaiming one wiped
    /// the GC slot-layout mask of a live old-gen array, after which the next
    /// `layout_note_slot` rebuilt the mask from a single slot and the
    /// following minor stopped tracing the array's other pointer elements,
    /// sweeping objects that were still referenced.
    ///
    /// The old-page defrag targets are exempt: this cycle evacuated every
    /// indexed occupant, so the remainder is genuinely reclaimable.
    #[inline]
    fn unmarked_is_provably_dead(&self, block_idx: usize) -> bool {
        if !self.minor_sweep || block_idx < self.old_block_start {
            return true;
        }
        self.targeted_old_blocks
            .as_ref()
            .is_some_and(|selected| selected.contains(&block_idx))
    }
}

/// What the sweep knows of an object it keeps.
struct LiveObject {
    flags: u8,
    age_bump_this: bool,
    pinned: bool,
}

impl ArenaSweepObjectsState {
    #[inline(always)]
    fn large_block(&self, block_idx: usize) -> bool {
        self.block_snapshots
            .get(block_idx)
            .is_some_and(|s| s.large_storage)
    }

    unsafe fn keep_live_object(
        &mut self,
        marks: Option<crate::arena::MarkBits>,
        header: *mut GcHeader,
        block_idx: usize,
        LiveObject {
            flags,
            age_bump_this,
            pinned,
        }: LiveObject,
        count_in_live_census: bool,
    ) {
        if block_idx >= self.old_block_start {
            self.account_old_object(
                header,
                (*header).size as usize,
                true,
                pinned || flags & GC_FLAG_SHAPE_SHARED != 0,
            );
        }
        if block_idx < self.block_has_live.len() {
            self.block_has_live[block_idx] = true;
        }
        if block_idx < self.resettable_general_n && !self.large_block(block_idx) {
            self.eden_live_bytes = self.eden_live_bytes.saturating_add((*header).size as u64);
        }
        if count_in_live_census {
            let size = (*header).size as u64;
            self.arena_live_bytes = self.arena_live_bytes.saturating_add(size);
            if size >= super::LARGE_LIVE_MIN_BYTES {
                self.arena_large_live_bytes += size;
            }
            // #7901: the from-space share of the census, so a following copied
            // minor can remove exactly what it replaces.
            // The cheap block-index test first: only a from-space block can
            // hold a young leaf, so old objects never pay the storage lookup.
            if crate::arena::block_in_copying_from_space(
                block_idx,
                self.resettable_general_n,
                &self.active_survivor_blocks,
            ) && !self.large_block(block_idx)
            {
                self.arena_live_from_space_bytes =
                    self.arena_live_from_space_bytes.saturating_add(size);
            }
        }
        if age_bump_this && flags & GC_FLAG_TENURED == 0 {
            // I1: a never-move object tenures at its first survival here too.
            if flags & GC_FLAG_HAS_SURVIVED != 0
                || crate::gc::never_move::promotes_now((*header).obj_type, (*header)._reserved)
            {
                (*header).gc_flags =
                    (flags | GC_FLAG_TENURED) & !GC_FLAG_HAS_SURVIVED & !GC_FLAG_MARKED;
                crate::gc::mark_state::clear_marked_in(marks, header);
            } else {
                (*header).gc_flags = (flags | GC_FLAG_HAS_SURVIVED) & !GC_FLAG_MARKED;
                crate::gc::mark_state::clear_marked_in(marks, header);
            }
        } else {
            (*header).gc_flags = flags & !GC_FLAG_MARKED;
            crate::gc::mark_state::clear_marked_in(marks, header);
        }
    }

    unsafe fn process_forwarded_object(
        &mut self,
        marks: Option<crate::arena::MarkBits>,
        header: *mut GcHeader,
        block_idx: usize,
        flags: u8,
    ) {
        // See `minor_sweep`: a minor cannot prove a stub unreferenced (old-gen
        // parents are black leaves), so it must keep them all; a full trace
        // reclaims the genuinely unreferenced ones.
        let retain_stub = self.minor_sweep
            || flags & GC_FLAG_MARKED != 0
            || (block_idx < self.resettable_general_n
                && crate::arena::general_block_in_recent_window(block_idx));
        if retain_stub {
            // A full collection can leave an unmarked stub in the recent-block
            // safety window. It still pins the block, but it is proven dead and
            // therefore excluded from live-allocation accounting.
            let count_in_live_census = self.minor_sweep || flags & GC_FLAG_MARKED != 0;
            self.keep_live_object(
                marks,
                header,
                block_idx,
                LiveObject {
                    flags,
                    age_bump_this: false,
                    pinned: false,
                },
                count_in_live_census,
            );
            if block_idx < self.resettable_general_n && !self.large_block(block_idx) {
                self.retained_forwarded_stub_objects =
                    self.retained_forwarded_stub_objects.saturating_add(1);
                self.retained_forwarded_stub_bytes = self
                    .retained_forwarded_stub_bytes
                    .saturating_add((*header).size as usize);
            }
            return;
        }

        let total_size = (*header).size as usize;
        let dead_old = block_idx >= self.old_block_start;
        if dead_old {
            self.account_old_object(header, total_size, false, false);
        }
        let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
        self.freed_bytes = self.freed_bytes.saturating_add(total_size as u64);
        layout_clear_for_ptr(user_ptr as usize);
        if self.reclaim_dead_old_blocks && dead_old {
            self.note_invalidated(block_idx);
            self.defer_old_unregister(header, total_size);
        } else if !dead_old {
            invalidate_dead_young_arena_header(header);
        } else {
            (*header).gc_flags = flags & !(GC_FLAG_FORWARDED | GC_FLAG_MARKED);
            crate::gc::mark_state::clear_marked_in(marks, header);
        }
    }

    unsafe fn reclaim_dead_object(&mut self, header: *mut GcHeader, block_idx: usize) {
        let total_size = (*header).size as usize;
        let dead_old = block_idx >= self.old_block_start;
        if dead_old {
            self.account_old_object(header, total_size, false, false);
        }
        let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
        self.freed_bytes = self.freed_bytes.saturating_add(total_size as u64);
        self.dead_objects += 1;
        if block_idx < self.resettable_general_n && !self.large_block(block_idx) {
            self.eden_dead_bytes = self.eden_dead_bytes.saturating_add(total_size as u64);
        }
        // Sliced fulls and minors keep per-object table removal.
        finalize_dead_arena_payload(header, user_ptr, self.full_dead_owners_pruned);
        if crate::arena::old_sweep_quarantine_enabled() {
            self.quarantine_dead_object(header, total_size, block_idx, dead_old);
        }
        if self.reclaim_dead_old_blocks && dead_old {
            self.note_invalidated(block_idx);
            self.defer_old_unregister(header, total_size);
        } else if !dead_old {
            invalidate_dead_young_arena_header(header);
        }
    }

    /// `PERRY_GC_PROTECT_OLD_SWEEP`: retire the object instead of letting its
    /// bytes be reused. Its block counts as live, so it is never reset.
    unsafe fn quarantine_dead_object(
        &mut self,
        header: *mut GcHeader,
        total_size: usize,
        block_idx: usize,
        dead_old: bool,
    ) {
        let kind = if dead_old {
            crate::arena::RetiredKind::Old
        } else {
            crate::arena::RetiredKind::Nursery
        };
        crate::arena::retire_swept_object(header as usize, total_size, kind);
        if let Some(slot) = self.block_has_live.get_mut(block_idx) {
            *slot = true;
        }
        if !(self.reclaim_dead_old_blocks && dead_old) {
            // An old hole's header is invalidated by the page-index flush;
            // invalidate this one the same way so no walker reads its payload.
            (*header).obj_type = 0;
            (*header).gc_flags = 0;
        }
    }

    #[inline]
    fn note_invalidated(&mut self, block_idx: usize) {
        if let Some(slot) = self.hole_free.get_mut(block_idx) {
            *slot = false;
        }
    }
}

/// Retire a dead header in a block below the old generation (eden, the
/// survivor spaces, long-lived), the way `invalidate_dead_old_arena_header`
/// retires an old one: `obj_type = 0` with `size` intact, so the block stays
/// walkable and every walkable-gated walker, the census and address lookups
/// skip it.
///
/// Such a block is reused only when a minor or the block cleanup resets it
/// whole, so until then the dead object's bytes stay where they are. Left as a
/// valid-looking header, the object was swept again by every following full:
/// its payload was finalized a second time and its bytes were counted as
/// freed again, so a full on a heap that had allocated almost nothing priced
/// itself by the residue of every earlier one (measured on the compiled
/// opencode TUI: ~10.5 MB "freed" per idle full with ~0.2 MB allocated
/// between them, so the idle reducer scored every full productive and never
/// backed off). The census also kept it as a member, so a stale word could
/// resolve to a finalized object.
#[inline]
unsafe fn invalidate_dead_young_arena_header(header: *mut GcHeader) {
    (*header).obj_type = 0;
    (*header).gc_flags = 0;
    (*header)._reserved = 0;
}

/// The last leg of a sweep's walk. A budgeted cycle's sweep and reclaim
/// slices interleave with the mutator, so headers are born after the sweep's
/// block snapshot until the cycle completes; the snapshotted cursor never
/// reaches them. They are live by construction and never reclaimed by this
/// cycle. The cycle walks them at its completion, against the sweep's own
/// snapshot and the blocks it released (`released_live`), so the live census
/// it publishes (`record_arena_live_census`, `allocation_pacing::finish_full`)
/// holds everything that survived it.
pub(in crate::gc) struct SweepBirthWindow {
    snapshots: Vec<crate::arena::ArenaBlockSnapshot>,
    released_live: Vec<bool>,
}

impl SweepBirthWindow {
    /// `(live bytes, large live bytes, old bytes below any TAMS)` born after
    /// the sweep's snapshot. The third is R-BASELINE-MARKED's share of them:
    /// old births `arena::old_bytes_above_tams` does not already count.
    pub(in crate::gc) fn walk_births(&self) -> (u64, u64, u64) {
        let (mut live, mut large, mut old) = (0u64, 0u64, 0u64);
        crate::arena::for_each_header_born_after(
            &self.snapshots,
            &self.released_live,
            |header| unsafe {
                if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
                    return;
                }
                let size = (*header).size as u64;
                live += size;
                if size >= super::LARGE_LIVE_MIN_BYTES {
                    large += size;
                }
                let at = header as usize;
                if !crate::arena::MarkBits::of(at).above_tams(at)
                    && crate::arena::classify_heap_generation(at)
                        == crate::arena::HeapGeneration::Old
                {
                    old += size;
                }
            },
        );
        (live, large, old)
    }
}
