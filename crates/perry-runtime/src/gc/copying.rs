mod preflight;
use super::copying_parent_facts::{ParentRemembering, weak_holder_fact};
use super::copying_phase::{
    CopyingMinorPhase as Phase, CopyingMinorPhaseDiag as PhaseDiag,
    finalize_dead_copied_minor_from_space_side_allocations,
};
use super::*;
pub(super) use preflight::CopyingNurseryPreflight;

/// Largest object `move_young` will relocate. See its use site for the
/// corruption-guard rationale; it doubles as the hard ceiling every
/// birth-generation threshold in `gc::types` has to stay under, because an
/// object the allocator admits to the nursery but this refuses to move would
/// silently be left behind in from-space.
pub(crate) const MAX_YOUNG_MOVE_BYTES: usize = 1 << 20; // 1 MiB, >> any real young object

/// R-HEAP-CONTEXT: what every drain worker of one copying minor shares and
/// only reads while the drain runs. Built once on the mutator thread before
/// the first root is visited: the classifier (with the heap owner's identity
/// and the malloc set it borrows), the promotion policy, the remembering
/// proof.
pub(super) struct MinorHeap {
    pub(super) ptrs: CopyingPointerSet,
    /// Immutable per-cycle age and parent-probe policy. Decisions depend on
    /// this snapshot and the object's authoritative GC type, never on an
    /// evolving copy budget or root traversal order (#7432).
    pub(super) promotion_policy: super::tenuring::PromotionPolicy,
    /// #7742: every remembered-set insertion this cycle could make is provably
    /// impossible, so the passes that make them are skipped.
    ///
    /// A remembered-set entry is only ever created when
    /// `remembered_child_needs_tracking(child)` says yes, and that is yes for
    /// exactly two child populations: nursery-generation objects, and
    /// malloc-registry objects. On a whole-block promoting cycle the first
    /// population is EMPTY by construction — `retag_young_for_in_place_promotion`
    /// takes every in-use Eden and survivor block, so after the retag nothing in
    /// the heap classifies as `Nursery`. When the malloc registry was also empty
    /// at cycle start the second population is empty too, and no mutator runs
    /// mid-cycle to create one.
    ///
    /// So this is a proof, not a heuristic: three whole passes over the
    /// surviving cohort's slots (`visit_slot_with_parent`'s re-decode +
    /// remember, `rebuild_evacuated_old_to_young_remembered_set`, and
    /// `restore_surviving_dirty_coverage`) can only insert nothing, and are
    /// skipped. `debug_assert_no_remembering_possible` re-derives the premise at
    /// runtime in debug builds.
    ///
    /// R-PROBE-DISCARDS: the second premise is a cycle that never commits. A
    /// bounded probe always rolls back (finished under its cap or at it), so
    /// no entry it could create is kept, and every remembered bit it reads
    /// must still be there for its retry. With young-large objects in use it
    /// could create entries (old to young-large edges); it skips them all the
    /// same, and it reads the bits without consuming them. The retry decides
    /// its own remembering from scratch.
    pub(super) skip_remembering: bool,
    /// R-ENTER-OLD-LIVE (TRIGFULL1): this minor runs inside an open budgeted
    /// full whose mark births objects coloured, so a promoted copy keeps the
    /// mark the minor gave it (see `OpenFullScan`). Read once at the start.
    pub(super) open_full_colour: bool,
    /// R-LEAF-NO-SCAN may leave leaf objects unqueued: neither a full trace
    /// (whose walk notes every carrier) nor a layout-scan trace (which counts
    /// every slot) is in progress. Read once at the start.
    pub(super) skip_leaves: bool,
    /// R-EXACT-EDGE: the diagnostic collector under
    /// `PERRY_GC_VERIFY_EVACUATION` re-derives every exact classification
    /// with the full classifier, as test and debug builds always do. Read
    /// once at the start.
    pub(super) verify_exact_edges: bool,
}

/// One copying minor: the shared [`MinorHeap`] and the state of the worker
/// that drains it (R-WORKER-STATE). Every field below `heap` is per-worker
/// state: a grey stack, the in-place marks, the copy runs, the counters,
/// the weak slots met, the memo. A parallel drain gives each worker its own
/// set and the coordinator sums them after the drain; the serial minor is
/// worker 0 alone.
///
/// R-ONE-SOURCE: the drain is one source generic over `PAR`, like
/// `DIAGNOSTICS`. `false` is the serial instantiation (plain mark and
/// forwarding stores), the only one built today and the default the rest of
/// the collector names; `true` is reserved for the parallel drain (claimed
/// forwarding, test-and-set marks), chosen per minor once its work warrants
/// helpers.
pub(super) struct CopyingNurseryCollector<const PAR: bool = false> {
    pub(super) heap: MinorHeap,
    /// Grey objects, scanned first in, first out from `scan_from` (see
    /// [`Self::drain_grey`]).
    pub(super) worklist: Vec<*mut GcHeader>,
    scan_from: usize,
    /// Objects marked in place: longlived, malloc and young large. Their
    /// marks are cleared one by one; everything that moved is cleared by
    /// range (R-RANGE-CLEAR, see `copy_runs`).
    pub(super) marked_headers: Vec<*mut GcHeader>,
    /// Every object that moved or was promoted in place, for the old→young
    /// coverage probe of test and debug builds only. Release builds keep no
    /// per-survivor list.
    #[cfg(any(test, debug_assertions))]
    pub(super) moved_headers: Vec<*mut GcHeader>,
    /// R-RANGE-CLEAR: the copies of this minor as address runs `[start, end)`,
    /// objects back to back in one block. Survivor copies and promoted copies
    /// each bump through their own space, so each has an open run
    /// (`survivor_run`, `promoted_run`); a copy that does not extend its run
    /// closes it into this list. Outside an open cycle the only marks in
    /// these ranges are this minor's own, so clearing the ranges clears
    /// exactly the copies' marks.
    copy_runs: Vec<(usize, usize)>,
    survivor_run: (usize, usize),
    promoted_run: (usize, usize),
    /// `(base, size)` of the blocks promoted in place: their whole data
    /// bitmap holds only this minor's marks.
    pub(super) in_place_blocks: Vec<(usize, usize)>,
    pub(super) large_excluded_headers: crate::fast_hash::PtrHashSet<usize>,
    pub(super) sticky: StickyRememberedSet,
    pub(super) stats: CopyingNurseryTraceStats,
    pub(super) live_from_bytes: usize,
    /// R-PROBE-BOUNDED: the byte cap of a bounded probe
    /// (`promote_in_place::bounded_probe_cap_bytes`), `usize::MAX` on every
    /// other minor. The probe is the promoting cycle's own mark; once
    /// `live_from_bytes` reaches the cap it has proven what the untraced
    /// promotion needs to know (the cohort is not dying), so the drain and
    /// the remembered walk stop and the cycle rolls back (see
    /// [`Self::probe_capped`]).
    pub(super) probe_cap: usize,
    /// `PERRY_GC_DIAG=1`: per-minor survival attribution (gc/survival_diag.rs).
    pub(super) survival: Option<Box<super::survival_diag::SurvivalDiag>>,
    /// Weak target slots (WeakRef referent / WeakMap-WeakSet entry key /
    /// FinalizationRegistry record target) seen during the copy scan. The
    /// scan must NOT evacuate through them (that would strengthen the weak
    /// edge), but a target moved via some strong edge AFTER the slot was
    /// scanned still needs its address repaired — `repair_weak_slots` runs
    /// them once more after the final drain. Slots are stable: they live in
    /// to-space copies or non-moving objects, which don't move again within
    /// the cycle.
    pub(super) weak_slots: Vec<*mut u64>,
    /// Weak-storage objects the drain handed to the ephemeron fixed point.
    /// Their scan remembers no edge, so the post-drain remembered-set pass
    /// walks exactly these (see `run_copied_minor_attempt`).
    pub(super) weak_storage_scanned: Vec<*mut GcHeader>,
    pub(super) ephemerons: super::ephemeron::Ephemerons,
    /// One-entry memo for [`CopyingNurseryCollector::mark_addr`]: the last
    /// address it classified successfully, and the address it returned.
    ///
    /// `mark_addr` is idempotent with a stable result for the whole cycle —
    /// a second call finds `GC_FLAG_MARKED` (or `GC_FLAG_FORWARDED`) already
    /// set and returns the same address — so replaying the answer is exact,
    /// not approximate. What it buys: an object's SHAPE-SHARED children are
    /// the same addresses for every instance, so the mark drain classifies
    /// one `keys_array` pointer once per surviving object. On
    /// `gc-handoff/bench/retain.ts` that is ~750 k classifications of a
    /// single address per cycle, each a page-map lookup plus a
    /// `plausible_gc_header` read.
    ///
    /// `0` is the empty state: `classify_arena` rejects every address below
    /// `GC_HEADER_SIZE`, so it can never be a memoized key.
    memo_addr: usize,
    memo_result: usize,
    /// R-MINOR-IN-CYCLE (TRIGFULL1): this minor runs inside an open budgeted
    /// full (`gc::minor_in_cycle`). `None` on every other minor.
    pub(super) open_full: Option<Box<OpenFullScan>>,
    /// R-COPY-BUMP (a): this worker's survivor bump cursor
    /// (`arena::copy_bump`), loaded at its first survivor copy.
    pub(super) survivor_cursor: crate::arena::SurvivorCursor,
    /// This thread's old arena, for the promoted copies' bumps.
    pub(super) old_arena: *mut crate::arena::Arena,
}

/// What a minor inside an open budgeted full owes that full.
///
/// * The longlived arena and the malloc objects are the full's: their mark
///   state carries the full's marks, its post-snapshot births (above TAMS,
///   born marked) and the minor's own. A longlived or malloc object the minor
///   finds already marked is scanned once anyway (`scanned`): its young
///   children are the minor's to forward, whatever the full has done with it.
///   The minor's own marks are cleared at its end as always, so the full's
///   marks are exactly what they were.
/// * A copy promoted into old while the full marks is born coloured
///   (R-ENTER-OLD-LIVE). The minor marked each copy when it moved it, and
///   that mark is the birth colour: a promoted run closed while the full
///   marks (`MinorHeap::open_full_colour`) goes to `coloured_runs`, not to
///   the cleared `copy_runs`, so `clear_marks` leaves its bits as they are.
///
/// Worker state (R-WORKER-STATE): a parallel drain gives each worker its own.
pub(super) struct OpenFullScan {
    scanned: crate::fast_hash::PtrHashSet<usize>,
    coloured_runs: Vec<(usize, usize)>,
}

impl OpenFullScan {
    fn new() -> Self {
        Self {
            scanned: crate::fast_hash::new_ptr_hash_set(),
            coloured_runs: Vec::new(),
        }
    }
}

/// Survivor count of the previous copying minor, used only to pre-size this
/// one's `worklist` / `moved_headers`.
///
/// Both grow to one entry per survivor — 750 k on a fully-live nursery — from
/// `Vec::new()`, so each cycle paid ~20 reallocations whose `memmove` and
/// `mi_malloc` were visible in a symbolicated profile of the MARK loop. A
/// nursery's survivor count is strongly autocorrelated between adjacent cycles
/// (it is the same program in the same phase), so the previous count is a good
/// estimate; over-estimating costs only untouched reserved bytes, and
/// under-estimating just falls back to the ordinary growth.
static PREVIOUS_SURVIVOR_ESTIMATE: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// Cap the pre-size so a one-off huge cycle cannot make every later cycle
/// reserve 100 MB of pointers.
const SURVIVOR_ESTIMATE_CAP: usize = 1 << 21;

pub(super) fn note_survivor_count_for_presizing(count: usize) {
    PREVIOUS_SURVIVOR_ESTIMATE.store(
        count.min(SURVIVOR_ESTIMATE_CAP),
        std::sync::atomic::Ordering::Relaxed,
    );
}

impl CopyingNurseryCollector {
    pub(super) fn new<const DIAGNOSTICS: bool>(ptrs: CopyingPointerSet) -> Self {
        let promotion_policy = super::tenuring::PromotionPolicy::snapshot();
        let tenuring_survivals = promotion_policy.survivals();
        let estimate = PREVIOUS_SURVIVOR_ESTIMATE.load(std::sync::atomic::Ordering::Relaxed);
        Self {
            heap: MinorHeap {
                ptrs,
                promotion_policy,
                skip_remembering: false,
                open_full_colour: super::minor_in_cycle::active()
                    && super::gc_birth_extra_flags() & GC_FLAG_MARKED != 0,
                skip_leaves: !super::full_trace::full_trace_active()
                    && !super::telemetry::layout_scan_trace_active(),
                verify_exact_edges: DIAGNOSTICS && gc_verify_evacuation_enabled(),
            },
            worklist: Vec::with_capacity(estimate),
            scan_from: 0,
            marked_headers: Vec::new(),
            #[cfg(any(test, debug_assertions))]
            moved_headers: Vec::new(),
            copy_runs: Vec::new(),
            survivor_run: (0, 0),
            promoted_run: (0, 0),
            in_place_blocks: Vec::new(),
            large_excluded_headers: crate::fast_hash::new_ptr_hash_set(),
            sticky: StickyRememberedSet::default(),
            stats: CopyingNurseryTraceStats {
                eligible: true,
                fallback_reason: CopiedMinorFallbackReason::None,
                tenuring_survivals,
                ..CopyingNurseryTraceStats::default()
            },
            live_from_bytes: 0,
            probe_cap: usize::MAX,
            survival: (DIAGNOSTICS && crate::gc::gc_diag_enabled())
                .then(|| Box::new(super::survival_diag::SurvivalDiag::new())),
            weak_slots: Vec::new(),
            weak_storage_scanned: Vec::new(),
            ephemerons: super::ephemeron::Ephemerons::default(),
            memo_addr: 0,
            memo_result: 0,
            open_full: super::minor_in_cycle::active().then(|| Box::new(OpenFullScan::new())),
            survivor_cursor: crate::arena::SurvivorCursor::new(),
            old_arena: crate::arena::old_arena_cell(),
        }
    }
}

impl<const PAR: bool> CopyingNurseryCollector<PAR> {
    pub(super) unsafe fn record_large_excluded(&mut self, header: *mut GcHeader) {
        if header.is_null() {
            return;
        }
        let total = (*header).size as usize;
        if !is_large_object_total_size(total) {
            return;
        }
        if self.large_excluded_headers.insert(header as usize) {
            self.stats.large_excluded_objects = self.stats.large_excluded_objects.saturating_add(1);
            self.stats.large_excluded_bytes = self.stats.large_excluded_bytes.saturating_add(total);
        }
    }

    pub(super) fn visit_raw_addr<const DIAGNOSTICS: bool>(&mut self, addr: usize) -> Option<usize> {
        let new_addr = self.mark_addr::<DIAGNOSTICS>(addr)?;
        (new_addr != addr).then_some(new_addr)
    }

    pub(super) fn rewrite_value_bits(&self, bits: u64) -> Option<u64> {
        let (addr, is_nanbox) = self.heap.ptrs.decode_bits(bits)?;
        let new_addr = self.rewrite_raw_addr(addr)?;
        Some(if is_nanbox {
            crate::value::with_heap_ref_addr(bits, new_addr)
        } else {
            new_addr as u64
        })
    }

    /// Follow the forwarding chain for a raw metadata key/address the SAME
    /// way the evacuation verifier does (`rewrite::try_rewrite_raw_addr`), so
    /// the post-copy rewrite pass and the verifier never DISAGREE about a
    /// moved address (#scavenge-cause).
    ///
    /// The old body classified `addr` via `self.heap.ptrs.classify()` and bailed to
    /// `None` whenever that returned `None`. But the verifier follows the
    /// forwarding pointer gated only by its live census, so any from-space key
    /// the classifier rejected stayed *un-rekeyed* in a runtime mutable
    /// metadata table (e.g. `shapes.entries`, keyed by keys-array heap address)
    /// — and the verifier then aborted on that still-stale forwarded key
    /// (`slot=0x0 ... in runtime mutable root scanner`). Because
    /// `rewrite_raw_addr` is the single shared path for every metadata scanner
    /// (shapes, map/set, symbol, proxy, weakref, descriptor/class registries,
    /// …), the disagreement is fixed for all of them at once.
    ///
    /// Gate on a heap-region check instead of `classify`: `GC_FLAG_FORWARDED`
    /// is set ONLY by `set_forwarding_address`, and during this rewrite pass
    /// the from-space is still intact and page-registered
    /// (`copying_reset_from_spaces_and_flip` runs strictly later — after both
    /// this rewrite pass and the verify pass), so any address in a known heap
    /// region carrying that flag IS genuinely forwarded. Mirrors
    /// `try_rewrite_raw_addr`'s 64-hop cap and `next == 0 || next == current`
    /// stops, returning `rewrote.then_some(current)` (Some only when the
    /// address actually moved).
    ///
    /// #8174: the heap-region gate answers "could this address carry a
    /// forwarding header", NOT "is this a live object" — mid-cycle there is no
    /// census to ask, which is why `self.heap.ptrs.classify()` cannot be used here.
    /// So a DEAD key whose address the arena recycled reaches the header read,
    /// and the recycled payload bytes can carry `GC_FLAG_FORWARDED` by
    /// coincidence (#8040: `gc_flags = 0x86`, `obj_type = 104`). What made that
    /// corrupt rather than merely useless was the *target*: the walk accepted a
    /// NaN-boxed word as a forwarding pointer, stopped one hop later because it
    /// did not classify, and RETURNED it — after which
    /// `visit_metadata_nanbox_key` masked it to 48 bits and named a live,
    /// unrelated survivor.
    ///
    /// Two discriminators close that, at both ends of the hop:
    ///
    /// * [`forwarding_walk_header`] refuses to read a forwarding pointer out of
    ///   an address that does not read back as a real arena object header.
    ///   #8040's recycled bytes carried `obj_type = 104`, which no `GcTypeInfo`
    ///   entry exists for, so the walk now stops before the flag test. This is
    ///   NOT the `self.heap.ptrs.classify()` gate rejected above — that one narrows
    ///   on SPACE as well, which is what un-rekeyed legitimate `shapes.entries`
    ///   keys; the header test carries none of that.
    /// * [`accept_forwarding_target`] refuses a target that is not the start of
    ///   a heap object, so a bogus word cannot become the answer by virtue of
    ///   the walk merely stopping at it.
    ///
    /// The in-loop `current < GC_HEADER_SIZE` guard went with them: every value
    /// `current` can take has passed one of the two checks on the way in.
    pub(super) fn rewrite_raw_addr(&self, addr: usize) -> Option<usize> {
        if addr < GC_HEADER_SIZE {
            return None;
        }
        let mut current = addr;
        let mut rewrote = false;
        for _ in 0..64 {
            let Some(header) = forwarding_walk_header(current) else {
                return rewrote.then_some(current);
            };
            unsafe {
                if (*header).gc_flags & GC_FLAG_FORWARDED == 0 {
                    return rewrote.then_some(current);
                }
                let next = forwarding_address(header) as usize;
                if next == 0 || next == current {
                    return rewrote.then_some(current);
                }
                if !accept_forwarding_target(next) {
                    return None;
                }
                current = next;
                rewrote = true;
            }
        }
        rewrote.then_some(current)
    }

    pub(super) fn mark_addr<const DIAGNOSTICS: bool>(&mut self, addr: usize) -> Option<usize> {
        // See `memo_addr`: replaying the previous answer is exact. Only
        // successful classifications are memoized — a `None` must stay a
        // `None`, and re-deriving it costs one page-map probe.
        if addr == self.memo_addr {
            return Some(self.memo_result);
        }
        let ptr = self.heap.ptrs.classify_inline(addr)?;
        Some(self.mark_classified::<DIAGNOSTICS>(addr, ptr))
    }

    /// The memo's answer for `addr`, if `addr` is the last address a mark
    /// classified successfully this cycle. See `memo_addr`.
    #[inline(always)]
    pub(super) fn memo_hit(&self, addr: usize) -> Option<usize> {
        (addr == self.memo_addr).then_some(self.memo_result)
    }

    /// [`mark_addr`](Self::mark_addr) for an address the caller has already
    /// classified: the memo, then the mark, without classifying again.
    #[inline]
    pub(super) fn mark_classified_addr<const DIAGNOSTICS: bool>(
        &mut self,
        addr: usize,
        ptr: CopyingPointer,
    ) -> usize {
        if addr == self.memo_addr {
            return self.memo_result;
        }
        self.mark_classified::<DIAGNOSTICS>(addr, ptr)
    }

    fn mark_classified<const DIAGNOSTICS: bool>(
        &mut self,
        addr: usize,
        ptr: CopyingPointer,
    ) -> usize {
        let result = match ptr.kind {
            CopyingPointerKind::Eden | CopyingPointerKind::FromSurvivor => unsafe {
                self.move_young::<DIAGNOSTICS>(ptr)
            },
            CopyingPointerKind::ToSurvivor => addr,
            CopyingPointerKind::YoungLarge
                if unsafe { (*ptr.header).gc_flags } & GC_FLAG_FORWARDED != 0 =>
            unsafe {
                // A young large array that grew: as for an Eden stub, the slot
                // is rewritten to the current array and the stub, unmarked,
                // is freed with its extent.
                let forwarded = forwarding_address(ptr.header) as usize;
                self.mark_addr::<DIAGNOSTICS>(forwarded)
                    .unwrap_or(forwarded)
            },
            CopyingPointerKind::YoungLarge
            | CopyingPointerKind::Longlived
            | CopyingPointerKind::Malloc => {
                unsafe {
                    let bits = crate::gc::mark_state::bits_of(ptr.header);
                    let flags = crate::gc::mark_state::flags_in(bits, ptr.header);
                    if flags & GC_FLAG_MARKED == 0 && !super::pin::pinned_counts_as_marked(flags) {
                        crate::gc::mark_state::set_marked_in(bits, ptr.header);
                        self.queue_child_scan::<DIAGNOSTICS>(ptr.header, false);
                        self.marked_headers.push(ptr.header);
                    } else if flags & GC_FLAG_MARKED != 0
                        && !matches!(ptr.kind, CopyingPointerKind::YoungLarge)
                        && self
                            .open_full
                            .as_mut()
                            .is_some_and(|open| open.scanned.insert(ptr.header as usize))
                    {
                        // Marked by the open full, not by this minor: see
                        // `OpenFullScan`.
                        self.queue_child_scan::<DIAGNOSTICS>(ptr.header, false);
                    }
                }
                addr
            }
            CopyingPointerKind::Old => {
                unsafe {
                    self.record_large_excluded(ptr.header);
                }
                addr
            }
            CopyingPointerKind::PromotedYoung => unsafe {
                self.mark_promoted_young::<DIAGNOSTICS>(ptr)
            },
        };
        self.memo_addr = addr;
        self.memo_result = result;
        result
    }

    /// #7742: the object's block is being promoted whole, in place. It does not
    /// move, so this is a pure mark — the address it is already at is its final
    /// address, and every slot in the heap that points at it is already
    /// correct.
    ///
    /// It still goes on the worklist, and on `moved_headers`: it was young when
    /// the cycle began, so it owes exactly one field scan (to evacuate any
    /// child that is NOT on a promoted block, and to record the old→young and
    /// old→malloc remembered-set edges its new generation implies), and the
    /// mark has to be cleared at the end like any other.
    pub(super) unsafe fn mark_promoted_young<const DIAGNOSTICS: bool>(
        &mut self,
        ptr: CopyingPointer,
    ) -> usize {
        let header = ptr.header;
        let user = (header as *mut u8).add(GC_HEADER_SIZE) as usize;
        let bits = crate::gc::mark_state::bits_of(header);
        let flags = crate::gc::mark_state::flags_in(bits, header);
        if flags & GC_FLAG_FORWARDED != 0 {
            // Array growth leaves a forwarding stub at the pre-grow address;
            // follow it exactly as `move_young` does.
            let forwarded = forwarding_address(header) as usize;
            return self
                .mark_addr::<DIAGNOSTICS>(forwarded)
                .unwrap_or(forwarded);
        }
        if flags & GC_FLAG_MARKED == 0 {
            crate::gc::mark_state::set_marked_in(bits, header);
            let total = (*header).size as usize;
            self.queue_child_scan::<DIAGNOSTICS>(header, false);
            #[cfg(perry_gc_instruments)]
            if DIAGNOSTICS {
                super::diagnostic_hooks::life_reached(user, user);
            }
            if let Some(d) = self.survival.as_mut().filter(|_| DIAGNOSTICS) {
                d.record((*header).obj_type, total, true);
            }
            #[cfg(any(test, debug_assertions))]
            self.moved_headers.push(header);
            self.stats.promoted_objects += 1;
            self.stats.promoted_bytes += total;
            self.stats.in_place_promoted_objects += 1;
            self.stats.in_place_promoted_bytes += total;
            self.live_from_bytes += total;
            // Survivor-influx accounting: an in-place promotion consumes the
            // whole young generation at once, so the split the adaptive
            // tenuring loop reads has no meaning here. Everything is credited
            // as Eden influx, which is what keeps `tenuring_survivals` pinned
            // low for the workloads this path fires on.
            self.stats.eden_live_bytes += total;
        }
        user
    }

    pub(super) unsafe fn move_young<const DIAGNOSTICS: bool>(
        &mut self,
        ptr: CopyingPointer,
    ) -> usize {
        crate::gc::heap_generation::debug_assert_heap_change_open();
        let header = ptr.header;
        let old_user = (header as *mut u8).add(GC_HEADER_SIZE);
        let flags = (*header).gc_flags;
        if flags & GC_FLAG_FORWARDED != 0 {
            let forwarded = forwarding_address(header) as usize;
            // Array growth also uses GC_FLAG_FORWARDED to leave a stable
            // forwarding stub at the pre-grow address. A root may still point
            // at that stub when copied-minor starts; following it is not
            // enough because the current array can still be in from-space and
            // must itself be marked, moved, and scanned.
            return self
                .mark_addr::<DIAGNOSTICS>(forwarded)
                .unwrap_or(forwarded);
        }

        // #7645: on a cycle that skipped the eligibility preflight, this is the
        // exact instant an incomplete young-pin latch turns into a
        // use-after-move: the collector is about to relocate a pinned object
        // whose holder (the cross-thread promise queue, an AppKit string
        // return) keeps a raw address no scanner will rewrite. `flags` is
        // already loaded, so the check is one `and` and a never-taken branch.
        // It is deliberately NOT applied when the preflight ran: that path is
        // unchanged from before this issue, and a divergence between the
        // preflight's traversal and the copier's is a separate bug that should
        // not newly abort a program.
        if self.stats.preflight_skipped && flags & GC_FLAG_PINNED != 0 {
            pinned_young_move_under_skipped_preflight(header);
        }

        let total = (*header).size as usize;
        // Safety net (partial mitigation, NOT a full fix): a genuine
        // young/survivor object is always small — large objects are allocated
        // old-gen/malloc, never in the copying nursery — so a "young" object
        // whose size is out of range is a corrupt/mis-classified header (e.g. an
        // off-heap pointer whose preceding bytes coincidentally pass
        // `plausible_gc_header`). Refuse to memmove through such a garbage size:
        // that turns the worst outcome (a wild out-of-bounds copy → SIGSEGV)
        // into a no-op, and surfaces it under PERRY_GC_DIAG. It does NOT catch a
        // plausible-but-wrong *small* size; the root fix is stronger arena
        // classification / page unregistration so off-heap addresses never
        // reach here. See the copying-minor relocation issue.
        //
        // It is also a hard ceiling on the birth-generation thresholds in
        // `gc::types`: an object the allocator admits to the nursery but this
        // refuses to move would silently stay in from-space across a copying
        // minor. `pointer_bearing_large_object_threshold_is_movable` pins that.
        if !(GC_HEADER_SIZE..=MAX_YOUNG_MOVE_BYTES).contains(&total) {
            if DIAGNOSTICS && crate::gc::gc_diag_enabled() {
                eprintln!(
                    "[gc-move-guard] refusing wild young move user={:#x} obj_type={} size={}",
                    old_user as usize,
                    (*header).obj_type,
                    total
                );
            }
            return old_user as usize;
        }
        let payload = total - GC_HEADER_SIZE;
        let obj_type = (*header).obj_type;
        let reserved = (*header)._reserved;
        let prior_age = copied_survival_age(reserved, flags);
        let next_age = prior_age.saturating_add(1);
        // Adaptive tenuring (gc/tenuring.rs): the survivals threshold is
        // re-derived from survivor influx after every cycle. The decision is
        // purely per-object (flags + age) so the copied/promoted split stays
        // deterministic regardless of root traversal order.
        // I1: a never-move object is promoted at its first survival, so the
        // memos that ask for it are admitted after this minor.
        let promote = flags & GC_FLAG_TENURED != 0
            || next_age >= self.heap.promotion_policy.for_type(obj_type)
            || super::never_move::promotes_now(obj_type, reserved);
        // R-COPY-BUMP (b): the copy's header is the source word with its flags
        // and age patched, written once by `place_copy`.
        let word = GcHeader {
            obj_type,
            gc_flags: GC_FLAG_ARENA
                | flags & (GC_FLAG_SHAPE_SHARED | GC_FLAG_INTERNED | GC_FLAG_PINNED)
                | if promote {
                    GC_FLAG_TENURED
                } else {
                    GC_FLAG_HAS_SURVIVED
                },
            _reserved: reserved_with_copied_survival_age(
                reserved,
                if promote {
                    GC_COPY_PROMOTION_SURVIVALS
                } else {
                    next_age
                },
            ),
            size: (*header).size,
        };
        // The promotion's live page accounting rides on the allocation's
        // deferred page registration (one page lookup per run, applied by the
        // same flush).
        let new_user = self.place_copy(promote, word, payload, || {
            flags & GC_FLAG_PINNED != 0
                || super::never_move::header_is_never_move(obj_type, reserved)
        });
        super::copy_place::copy_payload(old_user, new_user, payload);

        let new_header = header_from_user_ptr(new_user);
        // Only an array's element-shape proof is keyed by address; every other
        // layout fact arrived with the header word. Every build takes this one
        // gate, so the tests run the release path; test and debug builds check
        // the funnel's precondition on the copies the gate skips.
        if super::layout::layout_transfer_moves_a_record(obj_type, reserved) {
            layout_transfer(old_user, new_user);
        } else {
            #[cfg(any(test, debug_assertions))]
            super::layout::assert_no_record_to_move(old_user, new_user);
        }
        crate::gc::mark_state::set_marked(new_header);

        set_forwarding_address(header, new_user);
        crate::gc::mark_state::clear_marked(header);
        // The move hook, for the types that have one (one bit of the type
        // table), out of line.
        #[cfg(test)]
        let skip_hook = super::copy_place::sabotage::skips_move_hook();
        #[cfg(not(test))]
        let skip_hook = false;
        if super::types::gc_type_has_move_hook(obj_type) && !skip_hook {
            gc_type_after_payload_move(obj_type, old_user as usize, new_user as usize);
        }

        // #10362: an object that provably yields no child slot is marked and
        // moved, but not QUEUED — the drain would build an iterator and find
        // nothing. See `gc_object_yields_no_child_slots` for what "no child
        // slot" has to mean for this to be sound; the copying minor needs no
        // proxy term because it ignores `PointerFreeRange`.
        //
        // `moved_headers` below is NOT part of this and must keep EVERY
        // survivor: `clear_marks` walks it, so a header missing from it carries
        // GC_FLAG_MARKED past the end of the cycle and reads as live to the
        // next full sweep. Only the worklist push is skipped.
        self.queue_child_scan::<DIAGNOSTICS>(new_header, !promote);
        #[cfg(perry_gc_instruments)]
        if DIAGNOSTICS {
            super::diagnostic_hooks::life_reached(old_user as usize, new_user as usize);
        }
        if let Some(d) = self.survival.as_mut().filter(|_| DIAGNOSTICS) {
            d.record((*new_header).obj_type, total, promote);
        }
        #[cfg(any(test, debug_assertions))]
        self.moved_headers.push(new_header);
        self.note_copy(promote, new_header as usize, total);
        self.live_from_bytes += total;
        if promote {
            self.stats.promoted_objects += 1;
            self.stats.promoted_bytes += total;
        } else {
            self.stats.copied_objects += 1;
            self.stats.copied_bytes += total;
        }
        // Survivor-influx accounting for the adaptive tenuring feedback loop:
        // live bytes moved out of Eden this cycle, split from re-copies of
        // survivor-space residents. Threshold-invariant (live Eden bytes get
        // moved somewhere at any threshold), which is what makes the loop's
        // fixed point stable.
        match ptr.kind {
            CopyingPointerKind::Eden => {
                self.stats.eden_live_bytes += total;
                // #9851 follow-up: the fresh half of `copied_bytes`. The
                // survival-rate lock's denominator must be the intake of ONE
                // cohort; `copied_bytes` also carries survivor residents being
                // re-copied, which at a threshold above 2 is most of it.
                if !promote {
                    self.stats.eden_copied_bytes += total;
                }
            }
            _ => {
                self.stats.survivor_live_bytes += total;
                // ...and the matching numerator. A from-survivor object whose
                // stored age is 1 entered from Eden on the previous cycle, so
                // it is a member of exactly the cohort `eden_copied_bytes`
                // counted then. Ages above 1 have already survived a round and
                // are a population selected for longevity; including them is
                // what made the ratio drift above the lock's bar as the
                // threshold rose.
                if prior_age == 1 {
                    self.stats.survivor_first_round_live_bytes += total;
                }
            }
        }
        new_user as usize
    }

    /// Objects reached so far this minor: moved, promoted (copied or in
    /// place) and marked in place. The ephemeron fixed point's progress test.
    #[inline]
    fn reached_objects(&self) -> usize {
        self.stats.copied_objects + self.stats.promoted_objects + self.marked_headers.len()
    }

    /// Extend the open run of `promote`'s space by the copy at `header`, or
    /// close it and open a new one (R-RANGE-CLEAR).
    #[inline(always)]
    fn note_copy(&mut self, promote: bool, header: usize, total: usize) {
        let run = if promote {
            &mut self.promoted_run
        } else {
            &mut self.survivor_run
        };
        if run.1 != header {
            let closed = *run;
            *run = (header, header + total);
            if closed.1 != closed.0 {
                self.close_run(promote, closed);
            }
            return;
        }
        run.1 = header + total;
    }

    /// File a closed copy run: cleared at the minor's end, unless it is a
    /// promoted run born coloured into an open full (`OpenFullScan`).
    #[inline]
    fn close_run(&mut self, promote: bool, run: (usize, usize)) {
        if promote
            && self.heap.open_full_colour
            && let Some(open) = self.open_full.as_mut()
        {
            open.coloured_runs.push(run);
            return;
        }
        self.copy_runs.push(run);
    }

    /// Scan grey objects until none is left, first in, first out, from
    /// `scan_from`; then empty the list. Breadth first (a depth-first order
    /// cost deltablue +2.5% instructions in mark_addr). No ephemeron work:
    /// that is [`Self::drain`]'s fixed point.
    #[inline]
    pub(super) unsafe fn drain_grey<const DIAGNOSTICS: bool>(&mut self) {
        #[cfg(test)]
        if super::pin::copying_walk_phase() == Some("remembered_set") {
            TEST_WALK_DRAINS.with(|n| n.set(n.get() + 1));
        }
        // A capped probe stops here: the rest of its grey list is rolled back
        // unscanned with the marks (R-PROBE-BOUNDED).
        while self.scan_from < self.worklist.len() && !self.probe_capped() {
            if let Some(&ahead) = self
                .worklist
                .get(self.scan_from + super::prefetch::PREFETCH_DISTANCE)
            {
                super::prefetch::prefetch_read(ahead as usize);
            }
            let header = self.worklist[self.scan_from];
            if let Some(d) = self.survival.as_mut().filter(|_| DIAGNOSTICS) {
                d.begin_drain_entry(self.scan_from);
            }
            self.scan_from += 1;
            if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
                continue;
            }
            self.scan_grey::<DIAGNOSTICS>(header);
        }
        self.worklist.clear();
        self.scan_from = 0;
        if let Some(d) = self.survival.as_mut().filter(|_| DIAGNOSTICS) {
            d.end_drain();
        }
    }

    pub(super) unsafe fn drain<const DIAGNOSTICS: bool>(&mut self) {
        loop {
            self.drain_grey::<DIAGNOSTICS>();
            if self.probe_capped() {
                break;
            }
            let before = self.reached_objects();
            self.shade_ephemerons::<DIAGNOSTICS>();
            if self.worklist.is_empty() && before == self.reached_objects() {
                break;
            }
        }
    }

    /// Second pass over the weak target slots collected during the scan:
    /// a weak target evacuated via a strong edge AFTER its slot was
    /// visited still points at the from-space original — rewrite it to
    /// the forwarding address so weak processing (and the mutator) read the
    /// live copy. Targets never forwarded are
    /// either old-gen/pinned live (no rewrite needed) or dead (left for
    /// the after-mark tombstone pass).
    pub(super) unsafe fn repair_weak_slots(&mut self) {
        let slots = std::mem::take(&mut self.weak_slots);
        for slot in slots {
            if let Some(new_bits) = self.rewrite_value_bits(*slot) {
                *slot = new_bits;
            }
        }
    }

    #[inline(always)]
    unsafe fn scan_grey<const DIAGNOSTICS: bool>(&mut self, header: *mut GcHeader) {
        #[cfg(target_family = "wasm")]
        if !DIAGNOSTICS && !PAR {
            // SAFETY: `PAR` is false here, so the two types are the same.
            let serial = &mut *(self as *mut Self).cast::<CopyingNurseryCollector>();
            return super::object_support::copy_scan(serial, header);
        }
        self.scan_object_fields::<DIAGNOSTICS>(header);
    }

    pub(super) unsafe fn scan_object_fields<const DIAGNOSTICS: bool>(
        &mut self,
        header: *mut GcHeader,
    ) {
        if (*header).obj_type == GC_TYPE_WEAK_STORAGE {
            super::ephemeron::discover(header);
            self.weak_storage_scanned.push(header);
            return; // Conditional tracing/repair is performed by the fixed point.
        }
        // The common case, written out (#11549): see `gc/copying_object_scan.rs`.
        if self.scan_plain_object::<DIAGNOSTICS>(header) {
            return;
        }
        // Arrays, the same way: gc/copying_array_scan.rs (R-SLOT-LOOP).
        if self.scan_plain_array::<DIAGNOSTICS>(header) {
            return;
        }
        let mut changed = false;
        // LAZY, not eager. Reading the fact once per traced OBJECT regressed
        // all six fixtures (+0.88 % to +5.09 % instructions): a great many
        // traced objects — strings, pointer-free arrays — have no slot to
        // visit at all, and paid for an answer nobody then asked for.
        let mut weak_holder: Option<bool> = None;
        // Same laziness as the weak fact, and the same per-object shape: see
        // `ParentRemembering`.
        let mut remembering: Option<ParentRemembering> = None;
        let skip_remembering = self.heap.skip_remembering;
        visit_gc_rewrite_slots_inline::<DIAGNOSTICS>(header, |slot| unsafe {
            if DIAGNOSTICS {
                slot.record_layout_read();
            }
            let before = slot.read();
            let weak = *weak_holder.get_or_insert_with(|| weak_holder_fact(header));
            let remembering =
                *remembering.get_or_insert_with(|| ParentRemembering::of(header, skip_remembering));
            self.visit_slot_with_parent_facts::<DIAGNOSTICS>(slot, header, weak, remembering);
            changed |= slot.read() != before;
        });
        if changed {
            let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
            run_gc_rewrite_hook((*header).obj_type, user_ptr as usize);
        }
    }

    /// R-PROBE-BOUNDED: has this cycle's bounded probe marked its cap? Never
    /// true on a cycle that is not a probe (`probe_cap` is `usize::MAX`).
    #[inline(always)]
    pub(super) fn probe_capped(&self) -> bool {
        self.live_from_bytes >= self.probe_cap
    }

    /// Clear every mark this minor set. Objects marked in place (few) one
    /// by one; copies and in-place promoted blocks by address range
    /// (R-RANGE-CLEAR): one bitmap word per 512 bytes of copies instead of a
    /// cold read-modify-write per survivor. Takes the lists, so a second call
    /// clears nothing twice.
    pub(super) unsafe fn clear_marks(&mut self) {
        clear_marks_in(&std::mem::take(&mut self.marked_headers));
        for (promote, run) in [(false, self.survivor_run), (true, self.promoted_run)] {
            if run.1 != run.0 {
                self.close_run(promote, run);
            }
        }
        self.survivor_run = (0, 0);
        self.promoted_run = (0, 0);
        for (start, end) in std::mem::take(&mut self.copy_runs).into_iter().chain(
            std::mem::take(&mut self.in_place_blocks)
                .into_iter()
                .map(|(b, s)| (b, b + s)),
        ) {
            crate::arena::MarkBits::of(start).clear_range(start, end);
        }
        if let Some(open) = self.open_full.as_mut() {
            let coloured = std::mem::take(&mut open.coloured_runs);
            #[cfg(test)]
            if super::minor_in_cycle::RECOLOUR_SABOTAGED.with(std::cell::Cell::get) {
                for &(start, end) in &coloured {
                    crate::arena::MarkBits::of(start).clear_range(start, end);
                }
                return;
            }
            // R-BASELINE-MARKED: the copies below their block's TAMS took a
            // mark bit like any old birth in the cycle; the full's baseline
            // leaves them out (those above TAMS count in
            // `arena::old_bytes_above_tams`).
            let mut below_tams = 0usize;
            for &(start, end) in &coloured {
                let tams = crate::arena::MarkBits::of(start).tams();
                below_tams += if tams == 0 {
                    end
                } else {
                    tams.clamp(start, end)
                } - start;
            }
            super::barrier::note_cycle_old_bit_birth_bytes(below_tams);
        }
    }
}

/// Does a copied minor free `child` when it ends the cycle unmarked?
///
/// Every space the cycle classifies but old: an unmarked nursery object is
/// left behind in from-space, a young large or malloc one is swept, and
/// longlived objects are marked like them (`mark_classified`). An old object
/// is never marked or freed by a minor, only by a full cycle, so a survivor
/// naming an unmarked old object names a live one. The mark verifier asks
/// this, with the cycle's own classification, which unmarked children are
/// about to be freed.
pub(super) fn copied_minor_reclaims(ptrs: &CopyingPointerSet, child: usize) -> bool {
    !matches!(
        ptrs.classify(child).map(|ptr| ptr.kind),
        Some(CopyingPointerKind::Old)
    )
}

/// Clear `GC_FLAG_MARKED` across a header list, prefetching ahead.
unsafe fn clear_marks_in(headers: &[*mut GcHeader]) {
    for (i, &header) in headers.iter().enumerate() {
        if let Some(&ahead) = headers.get(i + super::prefetch::PREFETCH_DISTANCE) {
            super::prefetch::prefetch_read(ahead as usize);
        }
        crate::gc::mark_state::clear_marked(header);
    }
}

/// Is a stress or verification instrument armed that an untraced promotion
/// would silently stop exercising?
///
/// Each of these instruments takes the trace itself as its subject:
/// `PERRY_GC_VERIFY_EVACUATION` checks the old→young edge coverage the scan
/// records and the rewrite the drain performs; `PERRY_GC_FROMSPACE_SCAN` walks
/// for stale from-space pointers the trace should have rewritten;
/// `PERRY_GC_VERIFY_MARK` reads the marks. A cycle that produces no marks and
/// rewrites nothing would let all three report success having examined
/// nothing — the exact failure mode CLAUDE.md's "a gate must assert its
/// subject was live" rule names. `PERRY_GC_FORCE_EVACUATE` (and every mode
/// that implies it) is not listed because it already vetoes in-place promotion
/// outright, which is a precondition here.
///
/// Returns the NAME of the armed instrument rather than a bool (#7946): the
/// veto is the only input to the untraced decision that another thread can
/// move, so when `an_untraced_promotion_indexes_the_objects_it_could_not_prove_
/// live` fails with `cycles=0, objects=0` the first question is always which of
/// these was on. Same short-circuit order and cost as the bool it replaced.
fn untraced_promotion_instrument_veto<const DIAGNOSTICS: bool>() -> Option<&'static str> {
    if DIAGNOSTICS && gc_verify_evacuation_enabled() {
        return Some("verify_evacuation");
    }
    if DIAGNOSTICS && super::fromspace_scan::fromspace_scan_enabled() {
        return Some("fromspace_scan");
    }
    if DIAGNOSTICS && crate::gc::gc_verify_mark_enabled() {
        return Some("verify_mark");
    }
    // The life claims (check mode, lifetime measurement) read the copy and
    // promotion points of the trace: untraced, every claim reads as freed.
    #[cfg(perry_gc_instruments)]
    if DIAGNOSTICS && super::diagnostic_hooks::life_hooks_armed() {
        return Some("life_claims");
    }
    if super::barrier::incremental_mark_in_progress_on_this_thread() {
        return Some("incremental_mark_in_progress");
    }
    None
}

/// The veto as the cycle sees it, for
/// `gc::tests::promote_in_place::another_agents_incremental_cycle_does_not_veto_
/// this_threads_untraced_promotion`.
#[cfg(test)]
pub(super) fn test_untraced_promotion_instrument_veto() -> Option<&'static str> {
    untraced_promotion_instrument_veto::<true>()
}

#[cfg(test)]
thread_local! {
    /// Why the last copying minor on this thread did NOT take the untraced
    /// promotion path. `""` while it did. Read by
    /// `gc::tests::promote_in_place`; see
    /// [`untraced_promotion_instrument_veto`].
    static UNTRACED_DECLINE_REASON: std::cell::Cell<&'static str> = const {
        std::cell::Cell::new("no copying minor has run on this thread")
    };
    /// Sabotage for the R-OPEN-JUDGED fixture: the opening minor may skip its
    /// trace with young-large containers in use.
    pub(in crate::gc) static OPEN_JUDGED_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// Sabotage for the R-PROBE-BOUNDED fixtures: `NO_PROBE` skips the probe
    /// (an untraced promotion on faith, as before the rule), `UNCAPPED` runs
    /// it without a cap.
    pub(in crate::gc) static BOUNDED_PROBE_SABOTAGE: std::cell::Cell<u8> =
        const { std::cell::Cell::new(0) };
}
/// Sabotage for the R-PROBE-BOUNDED fixtures: a bounded probe's rollback keeps
/// its marks. Always false outside tests.
#[inline(always)]
fn probe_rollback_keeps_marks(bounded_probe: bool) -> bool {
    #[cfg(test)]
    {
        bounded_probe
            && BOUNDED_PROBE_SABOTAGE.with(std::cell::Cell::get)
                == bounded_probe_sabotage::KEEP_MARKS
    }
    #[cfg(not(test))]
    {
        let _ = bounded_probe;
        false
    }
}

/// See the call: false outside the sabotaged fixture.
#[inline(always)]
fn probe_rollback_keeps_weak_tables() -> bool {
    #[cfg(test)]
    {
        probe_sabotage() == bounded_probe_sabotage::KEEP_WEAK_TABLES
    }
    #[cfg(not(test))]
    {
        false
    }
}

#[cfg(test)]
fn probe_sabotage() -> u8 {
    BOUNDED_PROBE_SABOTAGE.with(std::cell::Cell::get)
}

#[cfg(test)]
pub(in crate::gc) mod bounded_probe_sabotage {
    pub(in crate::gc) const NO_PROBE: u8 = 1;
    pub(in crate::gc) const UNCAPPED: u8 = 2;
    /// The probe's rollback keeps its marks.
    pub(in crate::gc) const KEEP_MARKS: u8 = 3;
    /// R-PROBE-DISCARDS: the probe remembers as a committing cycle does
    /// (records entries, consumes bits) when young-large objects are in use.
    pub(in crate::gc) const PROBE_REMEMBERS: u8 = 4;
    /// R-PROBE-DISCARDS: the probe also requires the commit terms (no young
    /// large bytes, no young store holder), as before the rule.
    pub(in crate::gc) const COMMIT_TERMS: u8 = 5;
    /// R-PROBE-DISCARDS: the probe drops the opener term.
    pub(in crate::gc) const NO_OPENER_TERM: u8 = 6;
    /// A capped probe's rollback leaves the weak tables it discovered queued.
    pub(in crate::gc) const KEEP_WEAK_TABLES: u8 = 7;

    /// Arms one sabotage on this thread until dropped.
    pub(in crate::gc) struct Guard;
    impl Guard {
        pub(in crate::gc) fn arm(sabotage: u8) -> Self {
            super::BOUNDED_PROBE_SABOTAGE.with(|c| c.set(sabotage));
            Guard
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            super::BOUNDED_PROBE_SABOTAGE.with(|c| c.set(0));
        }
    }
}

#[cfg(test)]
pub(super) fn last_untraced_decline_reason() -> &'static str {
    UNTRACED_DECLINE_REASON.with(std::cell::Cell::get)
}

mod remembered_scan;
mod root_preflight;
pub(super) use remembered_scan::*;

pub(super) struct CopiedMinorEligibility {
    pub(super) eligible: bool,
    pub(super) fallback_reason: CopiedMinorFallbackReason,
    pub(super) malloc_sweep_due: bool,
    pub(super) malloc_validation_lookups: usize,
    pub(super) malloc_registry_rebuilds: u64,
    pub(super) legacy_root_stats: LegacyRootTraceStats,
    /// #7645: both eligibility preflight walks were provably no-ops and were
    /// skipped. Carried into the collector so `move_young` can abort rather
    /// than relocate a pinned object on a cycle that took the unproven path.
    pub(super) preflight_skipped: bool,
    pub(super) ptrs: Option<CopyingPointerSet>,
}

impl CopiedMinorEligibility {
    pub(super) fn evaluate<const DIAGNOSTICS: bool>(trigger_kind: GcTriggerKind) -> Self {
        Self::evaluate_with_stack_decision::<DIAGNOSTICS>(
            trigger_kind,
            conservative_stack_scan_decision(),
        )
    }

    pub(super) fn evaluate_with_stack_decision<const DIAGNOSTICS: bool>(
        trigger_kind: GcTriggerKind,
        stack_decision: ConservativeStackScanDecision,
    ) -> Self {
        let malloc_sweep_due = copied_minor_malloc_sweep_due(trigger_kind);
        if !old_to_young_tracking_complete() {
            return Self::fallback(
                CopiedMinorFallbackReason::BarriersInactive,
                malloc_sweep_due,
            );
        }
        if matches!(stack_decision, ConservativeStackScanDecision::Scan) {
            return Self::fallback(
                CopiedMinorFallbackReason::ConservativeStack,
                malloc_sweep_due,
            );
        }
        let ptrs = CopyingPointerSet::new();
        let (copy_only_reason, legacy_root_stats) = Self::copy_only_root_preflight_reason(&ptrs);
        if let Some(reason) = copy_only_reason {
            return Self::fallback_with_ptrs_and_legacy(
                reason,
                malloc_sweep_due,
                ptrs,
                legacy_root_stats,
            );
        }
        // #7645: both walks below are a transitive traversal of the whole live
        // young graph that answers two booleans and produces no collection
        // result. When both booleans are already decided the traversal is
        // provably a no-op, so skip it — see `preflight_walks_decided`.
        let preflight_skipped = Self::preflight_walks_decided(&ptrs);
        if preflight_skipped {
            // The ONE side effect the skipped walks carried, kept at its
            // original point in the cycle. `dirty_slot_preflight_reason` took
            // a `remembered_dirty_snapshot()`, whose first call on a thread
            // arms the barrier and rebuilds the remembered set from the heap
            // — a walk that assumes "nothing is marked yet". Letting it fall
            // through to the copy phase's snapshot would run it AFTER
            // `visit_mutable_root_slots` had already evacuated root-reachable
            // young objects, i.e. against a half-moved heap. It is a one-shot
            // per thread (`REMEMBERED_SET_RECONSTRUCTED`), so on every later
            // cycle this is a thread-local flag read.
            arm_and_reconstruct_remembered_set_if_unarmed::<DIAGNOSTICS>();
            note_preflight_skipped();
        } else {
            note_preflight_walked();
            if let Some(reason) = Self::mutable_root_preflight_reason::<DIAGNOSTICS>(&ptrs) {
                return Self::fallback_with_ptrs_and_legacy(
                    reason,
                    malloc_sweep_due,
                    ptrs,
                    legacy_root_stats,
                );
            }
            if let Some(reason) = Self::dirty_slot_preflight_reason::<DIAGNOSTICS>(&ptrs) {
                return Self::fallback_with_ptrs_and_legacy(
                    reason,
                    malloc_sweep_due,
                    ptrs,
                    legacy_root_stats,
                );
            }
        }

        Self {
            eligible: true,
            fallback_reason: CopiedMinorFallbackReason::None,
            malloc_sweep_due,
            malloc_validation_lookups: ptrs.malloc_validation_lookups(),
            malloc_registry_rebuilds: ptrs.malloc_registry_rebuilds(),
            legacy_root_stats,
            preflight_skipped,
            ptrs: Some(ptrs),
        }
    }

    /// Are both of the preflight walks' outputs already known?
    ///
    /// The walks can only produce three verdicts, and each has an O(1) proof
    /// of absence:
    ///
    /// * `PinnedYoungRoot` / `PinnedYoungDirtySlot` / `PinnedYoungTransitive`
    ///   come from `CopyingNurseryPreflight::check_ptr_with_reason`, which
    ///   trips only on an `Eden`/`FromSurvivor` object carrying
    ///   `GC_FLAG_PINNED`. `gc::pin` records every creation of such a pin in a
    ///   monotone latch, so a clear latch means no such object exists — which
    ///   is strictly stronger than "none is reachable".
    /// * `MallocRegistryUnavailable` comes from
    ///   `CopyingPointerSet::classify_for_preflight`, which returns it only
    ///   when a non-arena candidate is met while the malloc registry is both
    ///   unavailable *and* was non-empty at cycle start. If the registry is
    ///   available, or was empty at start, no candidate can produce it.
    ///
    /// When either proof is unavailable the walk runs exactly as before, so
    /// the decision this function guards is never *changed* — only skipped
    /// when its outcome is already determined.
    fn preflight_walks_decided(ptrs: &CopyingPointerSet) -> bool {
        if young_pin_latch_armed() {
            return false;
        }
        ptrs.malloc_registry_available.get() || ptrs.malloc_registry_empty_at_start
    }

    pub(super) fn fallback(reason: CopiedMinorFallbackReason, malloc_sweep_due: bool) -> Self {
        Self {
            eligible: false,
            fallback_reason: reason,
            malloc_sweep_due,
            malloc_validation_lookups: 0,
            malloc_registry_rebuilds: 0,
            legacy_root_stats: LegacyRootTraceStats::default(),
            preflight_skipped: false,
            ptrs: None,
        }
    }

    pub(super) fn fallback_with_ptrs_and_legacy(
        reason: CopiedMinorFallbackReason,
        malloc_sweep_due: bool,
        ptrs: CopyingPointerSet,
        legacy_root_stats: LegacyRootTraceStats,
    ) -> Self {
        Self {
            eligible: false,
            fallback_reason: reason,
            malloc_sweep_due,
            malloc_validation_lookups: ptrs.malloc_validation_lookups(),
            malloc_registry_rebuilds: ptrs.malloc_registry_rebuilds(),
            legacy_root_stats,
            preflight_skipped: false,
            ptrs: Some(ptrs),
        }
    }

    pub(super) fn trace_stats(&self) -> CopyingNurseryTraceStats {
        CopyingNurseryTraceStats {
            eligible: self.eligible,
            fallback_reason: self.fallback_reason,
            malloc_sweep_due: self.malloc_sweep_due,
            malloc_validation_lookups: self.malloc_validation_lookups,
            malloc_registry_rebuilds: self.malloc_registry_rebuilds,
            preflight_skipped: self.preflight_skipped,
            ..CopyingNurseryTraceStats::default()
        }
    }
}

/// Re-derive `skip_remembering`'s premise from the heap itself, in debug
/// builds: no in-use young block survived the retag, and the malloc registry is
/// empty. Either being false would make three skipped passes non-empty and turn
/// a dropped remembered-set entry into a swept-live-object crash a cycle later,
/// so it is worth re-deriving rather than trusting the argument.
fn debug_assert_no_remembering_possible() {
    #[cfg(debug_assertions)]
    {
        let young_in_use = crate::arena::young_in_use_bytes_after_retag();
        debug_assert_eq!(
            young_in_use, 0,
            "in-place promotion left {young_in_use} bytes of young generation in use; \
             `skip_remembering` would drop real old->young remembered-set entries"
        );
        let malloc_objects = MALLOC_STATE.with(|s| s.borrow().objects.len());
        debug_assert_eq!(
            malloc_objects, 0,
            "malloc registry is non-empty; `skip_remembering` would drop old->malloc edges"
        );
    }
}

/// `opens_full`: this minor opens a budgeted full (`FallbackMoves::LowPause`),
/// whose snapshot shades the young space (R-YOUNG-ROOT); see R-OPEN-JUDGED at
/// the `untraced` binding.
pub(super) fn gc_collect_minor_copying_fast_path<const DIAGNOSTICS: bool>(
    trace: &mut Option<GcCycleTrace>,
    start: Instant,
    trigger_kind: GcTriggerKind,
    opens_full: bool,
) -> Option<CopiedMinorFastPathOutcome> {
    let eligibility = CopiedMinorEligibility::evaluate::<DIAGNOSTICS>(trigger_kind);
    gc_collect_minor_copying_fast_path_with_eligibility::<DIAGNOSTICS>(
        trace,
        start,
        eligibility,
        trigger_kind,
        opens_full,
    )
}

/// `PERRY_GC_DIAG`: what one minor's remembered-slot walk met, per slot.
/// `young` slots named a young child not yet moved, `moved` ones a young
/// child an earlier slot or root already moved, `other` anything else (an
/// old, longlived or malloc child, or no pointer). The parent counts say
/// whose slots were walked: distinct parents, slots of a parent that is
/// itself forwarded (a grown array's retired storage), slots of an unmarked
/// parent, slots of arrays.
#[derive(Default)]
struct RememberedWalkDiag {
    slots: usize,
    young: usize,
    moved: usize,
    other: usize,
    parents: usize,
    on_forwarded_parent: usize,
    on_unmarked_parent: usize,
    on_array_parent: usize,
    parent: (usize, usize),
    parent_header: usize,
}

impl RememberedWalkDiag {
    unsafe fn record(&mut self, ptrs: &CopyingPointerSet, slot: *mut u64) {
        use super::copying_pointer_set::CopyingPointerKind as K;
        self.slots += 1;
        match ptrs
            .decode_bits(*slot)
            .and_then(|(addr, _)| ptrs.classify(addr))
        {
            Some(p) if matches!(p.kind, K::Eden | K::FromSurvivor | K::YoungLarge) => {
                if (*p.header).gc_flags & GC_FLAG_FORWARDED != 0 {
                    self.moved += 1;
                } else {
                    self.young += 1;
                }
            }
            _ => self.other += 1,
        }
        let addr = slot as usize;
        if !(addr >= self.parent.0 && addr < self.parent.1) {
            let Some((_, base, starts, large)) =
                crate::arena::classify_heap_storage_in_range_by(addr, ptrs.owner)
            else {
                // No arena storage: remember the miss for this page.
                self.parent = (addr & !4095, (addr | 4095) + 1);
                self.parent_header = 0;
                return;
            };
            // A large extent holds one object, at its start; elsewhere the
            // nearest object start below the slot, read from the object-start
            // bitmap a word (64 granules) at a time (bounded: diagnostics only).
            let floor = base.max((addr & !7).saturating_sub(1 << 20));
            let found = if large {
                Some(base)
            } else {
                crate::arena::arena_object_start_at_or_below(addr & !7, floor, base, starts)
            };
            let Some(h) = found else {
                self.parent = (floor, (addr | 4095) + 1);
                self.parent_header = 0;
                return;
            };
            let size = ((*(h as *const GcHeader)).size as usize).max(GC_HEADER_SIZE);
            self.parent = (h, h + size);
            self.parent_header = h;
            self.parents += 1;
        }
        if self.parent_header == 0 {
            return;
        }
        let header = self.parent_header as *const GcHeader;
        if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
            self.on_forwarded_parent += 1;
        }
        if !crate::gc::mark_state::is_marked(header) {
            self.on_unmarked_parent += 1;
        }
        if crate::gc_type_is_array!((*header).obj_type) {
            self.on_array_parent += 1;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Grey-list drains this thread ran inside a remembered walk
    /// (R-WALK-ONE-DRAIN fixture).
    pub(super) static TEST_WALK_DRAINS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn run_copied_minor_attempt<const DIAGNOSTICS: bool>(
    trace: &mut Option<GcCycleTrace>,
    start: Instant,
    eligibility: CopiedMinorEligibility,
    _trigger_kind: GcTriggerKind,
    may_speculate: bool,
    opens_full: bool,
) -> CopiedMinorAttempt {
    crate::snap_funnel!(Gc);
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::CopyingMinor,
    );
    if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
        trace.copying_nursery = eligibility.trace_stats();
        trace.legacy_copy_only_scanner_pinned = eligibility.legacy_root_stats;
        let decision = conservative_stack_scan_decision();
        trace.root_sources.native_stack_fallback.decision = decision;
        trace.root_sources.native_stack_fallback.scanned =
            matches!(decision, ConservativeStackScanDecision::Scan);
    }
    if DIAGNOSTICS && crate::gc::gc_diag_enabled() {
        let reason = match eligibility.fallback_reason {
            CopiedMinorFallbackReason::None => "none",
            CopiedMinorFallbackReason::NotAttempted => "not_attempted",
            CopiedMinorFallbackReason::BarriersInactive => "barriers_inactive",
            CopiedMinorFallbackReason::ConservativeStack => "conservative_stack",
            CopiedMinorFallbackReason::CopyOnlyRoots => "copy_only_roots",
            CopiedMinorFallbackReason::MallocRegistryUnavailable => "malloc_registry_unavailable",
            CopiedMinorFallbackReason::PinnedYoungRoot => "pinned_young_root",
            CopiedMinorFallbackReason::PinnedYoungDirtySlot => "pinned_young_dirty_slot",
            CopiedMinorFallbackReason::PinnedYoungTransitive => "pinned_young_transitive",
            CopiedMinorFallbackReason::IdleCompaction => "idle_compaction",
        };
        eprintln!(
            "[gc-copy-minor] eligible={} fallback={} preflight_skipped={} (skips={} walks={})",
            eligibility.eligible,
            reason,
            eligibility.preflight_skipped,
            super::copied_minor_preflight_skips(),
            super::copied_minor_preflight_walks(),
        );
    }
    if !eligibility.eligible {
        return CopiedMinorAttempt::Done(None);
    }
    let preflight_skipped = eligibility.preflight_skipped;
    // R-MINOR-IN-CYCLE: the malloc objects are the open full's; a minor
    // inside it never sweeps them (a due sweep drains the full first, see
    // `gc::minor_in_cycle::enter`).
    let malloc_sweep_due = eligibility.malloc_sweep_due && !super::minor_in_cycle::active();
    let ptrs = eligibility
        .ptrs
        .expect("eligible copied-minor decision must carry pointer classifier");
    ptrs.malloc_swept.set(malloc_sweep_due);
    let mut phase_diag = if DIAGNOSTICS {
        PhaseDiag::enabled()
    } else {
        None
    };

    let phase_start = if DIAGNOSTICS {
        trace_phase_start(trace)
    } else {
        None
    };
    let from_space_bytes = crate::arena::moving_from_space_in_use_bytes();
    let young_large_bytes = crate::arena::young_large_in_use_bytes();
    let entry_survivor_bytes = crate::arena::copying_active_survivor_in_use_bytes();
    let eden_allocated_bytes = from_space_bytes.saturating_sub(entry_survivor_bytes);
    let entry_nursery_cap = super::tenuring::scavenge_nursery_cap_effective_bytes();
    let entry_eden_budget =
        super::tenuring::eden_allocation_window_bytes(entry_nursery_cap, entry_survivor_bytes);
    let pre_collection_live_bytes = crate::arena::arena_live_allocated_bytes();
    // #7901: the LIVE share of from-space inside `pre_collection_live_bytes`.
    // Captured here, before anything moves or resets.
    let pre_from_space_live_bytes = crate::arena::arena_live_from_space_bytes();
    // #7742: decide BEFORE anything classifies, then retag the young blocks so
    // every classification for the rest of this cycle already reads the
    // generation those objects will have when it ends. The eligibility
    // preflight above ran against the pre-retag labels, which is correct — it
    // answers "may this cycle move objects at all", a question the retag does
    // not change.
    // #7937: the FIRST copying minor has no previous cycle to read, so the
    // steady-state policy above always declines. It may instead ATTEMPT the
    // promotion and decide from its own trace — see
    // `should_attempt_first_cycle_promotion` for why, and for why both extra
    // preconditions here are about making the ROLLBACK's obligations provably
    // empty rather than about liveness.
    // A young Map/Set store or context-snapshot holder owns native buffers
    // that only the copying walk of from-space releases when it dies, and the
    // retag leaves no from-space to walk: a speculative promotion would carry
    // every dead holder's buffers into old-gen until the next full sweep. That
    // is the retention `malloc_registry_empty_at_start` already rules out for
    // malloc-owned payloads, so both preconditions read the same way.
    // The parent probe has the same rollback obligations as the first-cycle
    // attempt: no malloc payloads or young native-buffer owners, no instrument
    // requiring movement, and no previous rollback in this collection.
    // R-PROBE-DISCARDS: those terms are of two kinds. `can_roll_back` holds
    // what any attempt needs to be undone: no previous rollback, no malloc
    // payload, no instrument requiring movement. The other two are commit
    // terms: a kept speculation needs remembering for young-large objects
    // (`skip_remembering`), and would carry dead store holders into old-gen.
    // A speculation that may commit needs both kinds; one that never commits
    // (the bounded probe) needs only the first.
    let can_roll_back = may_speculate
        && ptrs.malloc_registry_empty_at_start
        && untraced_promotion_instrument_veto::<DIAGNOSTICS>().is_none();
    let can_speculate =
        can_roll_back && young_large_bytes == 0 && !crate::arena::young_owned_stores_may_exist();
    let speculate_first_cycle = can_speculate && super::should_attempt_first_cycle_promotion();
    let speculate_parent_probe = can_speculate
        && !super::should_promote_young_in_place()
        && super::should_attempt_parent_probe_promotion(
            super::tenuring::PromotionPolicy::snapshot(),
        );
    // An untraced run that spent its budget measured nothing, so this cycle
    // traces, and it does not commit a promotion on the reading the run was
    // admitted on: where it can roll back it decides from its own trace
    // (a probe), and where it cannot (a young large object, a malloc payload)
    // it evacuates. A program that turned from live to churn then keeps no
    // garbage nursery of its own here, only the run's.
    let measure_after_untraced = super::untraced_run_spent();
    let promote_on_reading = super::should_promote_young_in_place() && !measure_after_untraced;
    let speculate_after_untraced =
        can_speculate && measure_after_untraced && super::should_promote_young_in_place();
    // R-PROBE-BOUNDED: a cycle that would promote untraced first probes, where
    // it can roll back. The untraced path only has to rule out a dying cohort,
    // and a dying cohort is exactly one whose mark from the roots and the
    // remembered set ends under a small cap; a live one reaches the cap after
    // a small, bounded fraction of a full trace. So the probe marks up to the
    // cap: finished under it, the cohort is measured (the predictor is fed and
    // the cycle evacuates); at the cap, it rolls back and promotes untraced as
    // before. The gates are the untraced binding's below: `can_roll_back`
    // holds the malloc registry and the instrument veto, the opener term is
    // `opener_must_judge` (such a cycle is traced anyway, and the untraced
    // retry after a capped probe would be refused), and the reading that
    // admits `promote_on_reading` is the one `should_promote_young_untraced`
    // reads. R-PROBE-DISCARDS: the probe never commits, so it carries no
    // commit term. Young-large objects and young store holders do not stop
    // it: it records and consumes nothing (`skip_remembering`), and a dead
    // holder is finalized by the retry, after the rollback point. Exclusive
    // with the other probes: those need no reading, a reading below the
    // promotion threshold, or a spent run.
    let probe_opener_term = !(opens_full && young_large_bytes != 0);
    #[cfg(test)]
    let probe_opener_term =
        probe_opener_term || probe_sabotage() == bounded_probe_sabotage::NO_OPENER_TERM;
    let speculate_bounded_probe = can_roll_back
        && probe_opener_term
        && promote_on_reading
        && !crate::weakref::weak_target_holders_allocated()
        && super::should_promote_young_untraced();
    #[cfg(test)]
    let speculate_bounded_probe = speculate_bounded_probe
        && match probe_sabotage() {
            bounded_probe_sabotage::NO_PROBE => false,
            bounded_probe_sabotage::COMMIT_TERMS => can_speculate,
            _ => true,
        };
    let speculate = speculate_first_cycle
        || speculate_parent_probe
        || speculate_after_untraced
        || speculate_bounded_probe;
    let promotion_phase_start = PhaseDiag::start(&phase_diag);
    let promotion = if promote_on_reading || speculate {
        crate::arena::retag_young_for_in_place_promotion(speculate)
    } else {
        crate::arena::InPlacePromotion::default()
    };
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::Promotion, promotion_phase_start);
    }
    // An empty plan (nothing in use to promote) falls back to the ordinary
    // path, so the from-space reset still runs.
    let promoting_in_place = !promotion.is_empty();
    // MINORPAUSE1 R3: this minor's promotions bump through whole old-gen
    // holes; the scope lists the last extent's rest when the minor ends.
    let _promotion_extent = super::old_free::PromotionExtentScope::open();
    let mut collector = CopyingNurseryCollector::<false>::new::<DIAGNOSTICS>(ptrs);
    if speculate_bounded_probe && promoting_in_place {
        collector.probe_cap = super::bounded_probe_cap_bytes(from_space_bytes);
        #[cfg(test)]
        if BOUNDED_PROBE_SABOTAGE.with(std::cell::Cell::get) == bounded_probe_sabotage::UNCAPPED {
            collector.probe_cap = usize::MAX;
        }
    }
    collector.stats.eligible = true;
    collector.stats.fallback_reason = CopiedMinorFallbackReason::None;
    collector.stats.malloc_sweep_due = malloc_sweep_due;
    collector.stats.preflight_skipped = preflight_skipped;
    collector.stats.in_place_promotion = promoting_in_place;
    // A retry still has the previous survival measurement: None identifies
    // a first-cycle rollback, while a parent-probe rollback has a measurement.
    // Keep these first-cycle counters specific to their original subject.
    let first_cycle_rollback = !may_speculate && super::last_young_survival_permille().is_none();
    collector.stats.first_cycle_promotion_attempted = speculate_first_cycle || first_cycle_rollback;
    collector.stats.first_cycle_promotion_rolled_back = first_cycle_rollback;
    collector.stats.in_place_promoted_blocks = promotion.block_count();
    // See `CopyingNurseryCollector::skip_remembering` for the proof: no entry
    // can be created (no young large object), or none is kept (R-PROBE-DISCARDS:
    // the bounded probe never commits).
    let probe_discards = speculate_bounded_probe;
    #[cfg(test)]
    let probe_discards =
        probe_discards && probe_sabotage() != bounded_probe_sabotage::PROBE_REMEMBERS;
    collector.heap.skip_remembering = promoting_in_place
        && (young_large_bytes == 0 || probe_discards)
        && collector.heap.ptrs.malloc_registry_empty_at_start;
    if collector.heap.skip_remembering {
        debug_assert_no_remembering_possible();
    }
    collector.stats.remembering_skipped = collector.heap.skip_remembering;
    // #7888: the cycle promotes the WHOLE young generation in place, so the
    // trace has no products left worth its cost — skip it too.
    //
    // What the trace does on a promoting cycle, exhaustively, and why each is
    // covered:
    //
    // * **Nothing moves.** `retag_young_for_in_place_promotion` takes every
    //   in-use Eden and survivor block, so after it no address in the heap
    //   classifies as `Nursery` and `move_young` is unreachable. Every root
    //   walk, slot rewrite and forwarding repair is therefore a provable no-op,
    //   not an approximation.
    // * **No remembered-set entry can be created** — that is `skip_remembering`'s
    //   existing proof, which this reuses verbatim (it is a precondition here).
    //   With no young generation left, `remembered_set_clear()` is exact.
    // * **No object dies in it.** The weak passes, the address-keyed death
    //   prunes and the from-space finalizers all ask `gc::died_in_this_minor`,
    //   which is false for every object of an untraced cycle
    //   (`CopyingPointerSet::traced`); the finalizers and prunes do not run.
    // * **Weak semantics need marks**, so a cycle with any weak-target holder
    //   registered is excluded outright.
    // * **The malloc sweep and `Longlived` marking need marks**, so this reuses
    //   `malloc_registry_empty_at_start`.
    // * **The stress/verify instruments need a trace to instrument**, so any of
    //   them being armed excludes this path — an instrument that silently stops
    //   exercising its subject is the failure mode CLAUDE.md's "a gate must
    //   assert its subject was live" rule is about.
    //
    // That leaves liveness for the old-gen page index (answered by
    // `PromotionLiveness::AssumeAllLive`) and the survival ratio itself, which
    // is what `should_promote_young_untraced`'s budget bounds.
    let instrument_veto = untraced_promotion_instrument_veto::<DIAGNOSTICS>();
    // R-OPEN-JUDGED (IDLEFULL1): the minor that opens a budgeted full judges
    // the whole young generation. An untraced promotion takes every Eden and
    // survivor block to old-gen, where the full judges it, but leaves the
    // young-large containers as they are, unjudged; the full's snapshot then
    // shades every child of each of them (R-YOUNG-ROOT), dead or alive, and a
    // dropped burst's container keeps its whole burst live through the cycle
    // that should pay it (gcstress bursts_2000ms: 621k children, +77 MB
    // live_after_full). Traced, the dead containers are freed here and every
    // object the snapshot shades was proven live in the same pause.
    let opener_must_judge = opens_full && young_large_bytes != 0;
    #[cfg(test)]
    let opener_must_judge = opener_must_judge && !OPEN_JUDGED_SABOTAGED.with(std::cell::Cell::get);
    let untraced = promoting_in_place
        && !speculate
        && !opener_must_judge
        && collector.heap.ptrs.malloc_registry_empty_at_start
        && !crate::weakref::weak_target_holders_allocated()
        && instrument_veto.is_none()
        && super::should_promote_young_untraced();
    collector.heap.ptrs.traced.set(!untraced);
    if !untraced {
        collector.in_place_blocks = promotion.block_ranges().collect();
    }
    #[cfg(test)]
    UNTRACED_DECLINE_REASON.with(|slot| {
        // `instrument_veto` is the CAPTURED answer, not a re-evaluation: it is
        // the racy one, and asking again after the fact would report whatever
        // the other thread is doing now instead of what decided this cycle.
        slot.set(if untraced {
            ""
        } else if !promoting_in_place {
            "not promoting in place"
        } else if opener_must_judge {
            "opens a budgeted full with young-large containers (R-OPEN-JUDGED)"
        } else if !collector.heap.skip_remembering {
            "remembering not skipped (malloc registry non-empty at start)"
        } else if crate::weakref::weak_target_holders_allocated() {
            "a weak-target holder is registered on this thread"
        } else if let Some(instrument) = instrument_veto {
            instrument
        } else {
            "policy (should_promote_young_untraced)"
        })
    });
    let reset_phase_start = PhaseDiag::start(&phase_diag);
    collector.stats.reset_blocks += crate::arena::copying_prepare_to_space();
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::BlockResetFlip, reset_phase_start);
    }

    let root_scan_phase_start = PhaseDiag::start(&phase_diag);
    let native_stack_walk = if untraced {
        Default::default()
    } else {
        let _phase = super::pin::CopyingWalkPhaseGuard::enter("mutable_root_slots");
        visit_mutable_root_slots(|slot| unsafe {
            let bits = slot.read();
            if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
                let pointer_root = collector.heap.ptrs.decode_bits(bits).is_some();
                root_source_for_mutable_slot(&mut trace.root_sources, slot.kind)
                    .record_scan(bits != 0, pointer_root);
                if matches!(slot.kind, MutableRootSlotKind::ShadowStack) {
                    trace.shadow_roots.record_scan(bits);
                }
            }
            if bits == 0 {
                return;
            }
            if let Some(new_bits) = slot
                .pointer_word(bits)
                .and_then(|word| collector.visit_root_word::<DIAGNOSTICS>(word))
            {
                slot.write(new_bits);
                if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
                    root_source_for_mutable_slot(&mut trace.root_sources, slot.kind)
                        .record_rewrite();
                    if matches!(slot.kind, MutableRootSlotKind::ShadowStack) {
                        trace.shadow_roots.record_rewrite();
                    }
                }
            }
        })
    };
    let mut root_sources = trace
        .as_mut()
        .filter(|_| DIAGNOSTICS)
        .map(|trace| &mut trace.root_sources);
    record_native_stack_walk_source(native_stack_walk, &mut root_sources);

    let scanners: Vec<MutableRootScannerEntry> = if untraced {
        Vec::new()
    } else {
        MUTABLE_ROOT_SCANNERS.with(|s| s.borrow().to_vec())
    };
    {
        let mut root_sources = trace
            .as_mut()
            .filter(|_| DIAGNOSTICS)
            .map(|trace| &mut trace.root_sources);
        if let Some(sources) = &mut root_sources {
            sources.runtime_handles.record_registered_scanners(
                scanners
                    .iter()
                    .filter(|entry| entry.source == MutableRootScannerSource::RuntimeHandles)
                    .count(),
            );
            sources.runtime_mutable_scanners.record_registered_scanners(
                scanners
                    .iter()
                    .filter(|entry| entry.source == MutableRootScannerSource::RuntimeMutableScanner)
                    .count(),
            );
        }
        let mut visitor = RuntimeRootVisitor::for_copying_mark::<DIAGNOSTICS>(&mut collector);
        for entry in scanners {
            let stats = match &mut root_sources {
                Some(sources) => match entry.source {
                    MutableRootScannerSource::RuntimeHandles => {
                        Some(&mut sources.runtime_handles as *mut RootSourceSlotTraceStats)
                    }
                    MutableRootScannerSource::RuntimeMutableScanner => {
                        Some(&mut sources.runtime_mutable_scanners as *mut RootSourceSlotTraceStats)
                    }
                },
                None => None,
            };
            let before = if DIAGNOSTICS {
                super::scanner_profile::snapshot_stats(stats)
            } else {
                (0, 0, 0)
            };
            let previous = visitor.set_root_source_stats(stats);
            let _phase = super::pin::CopyingWalkPhaseGuard::enter(entry.name);
            let (_, nanos) = if DIAGNOSTICS {
                super::scanner_profile::record_scanner(|| {
                    (entry.scanner)(&mut visitor);
                })
            } else {
                (
                    {
                        (entry.scanner)(&mut visitor);
                    },
                    0,
                )
            };
            visitor.set_root_source_stats(previous);
            if DIAGNOSTICS {
                super::scanner_profile::note_stats_delta(entry.name, nanos, before, stats)
            };
        }
        visit_ffi_mutable_registered_roots_with_sources(&mut visitor, root_sources);
    }
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::RootScan, root_scan_phase_start);
    }

    // On an untraced promotion the dirty SCAN is where the whole per-object
    // mark pass lived: `retain`'s array store has a young child in every page
    // of its backing store, so the scan walks all three million slots and marks
    // the record behind each one. With nothing to mark and nothing to rewrite,
    // it has no product left — `remembered_set_clear()` below is exact once the
    // young generation is empty.
    //
    // The SNAPSHOT is still taken: it is O(dirty pages), and it is the sole
    // read path for the remembered set, which is where #7187's lazy barrier
    // arming happens. Skipping it would leave the barrier unarmed for the next
    // cycle — a missing-edge bug one collection later.
    let remembered_phase_start = PhaseDiag::start(&phase_diag);
    let snapshot = remembered_dirty_snapshot::<DIAGNOSTICS>();
    // #10241: a cohort full at this safepoint asks whether a dead parent in
    // this remembered set held what this minor promotes. Only a promoting
    // minor records blocks for it to ask about.
    if promoting_in_place {
        super::promoted_cohort::survival::note_minor_remembered_parents(&snapshot);
    }
    // #9754: objects whose every slot the dirty scan visited in-body — the
    // post-cycle coverage restore skips them (see `scan_dirty_object_slots`).
    // The scan reserves from its current owner snapshot. This avoids the
    // growth ladder without carrying an estimate between unrelated cycles.
    let mut dirty_scan_covered = crate::fast_hash::new_ptr_hash_set();
    let mut remembered_entries = 0usize;
    let mut remembered_slots = 0usize;
    let mut rem_diag = RememberedWalkDiag::default();
    if !untraced && !collector.probe_capped() {
        let _phase = super::pin::CopyingWalkPhaseGuard::enter("remembered_set");
        let remembered_stats = scan_remembered_dirty_slots_copying::<DIAGNOSTICS>(
            &snapshot,
            Some(&mut dirty_scan_covered),
            |slot, header, external, stats| unsafe {
                if collector.probe_capped() {
                    return;
                }
                if let Some(d) = collector.survival.as_mut().filter(|_| DIAGNOSTICS) {
                    d.remembered_parent_type = (*header).obj_type;
                }
                let before = slot.read();
                collector.visit_remembered_slot::<DIAGNOSTICS>(slot, header, external);
                if slot.read() != before {
                    stats.newly_marked += 1;
                }
            },
        );
        if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.remembered_set = remembered_stats;
        }
        remembered_entries = remembered_stats.entries_scanned;
        remembered_slots = remembered_stats.dirty_slots_scanned;
        // The slot remembered set: every recorded old in-body slot, in time
        // proportional to the recorded slots (plus one summary word per 32 KiB
        // of old blocks). The visit keeps a slot's bit only while it names a
        // child a minor must keep.
        let consume = !collector.heap.skip_remembering;
        // R-WALK-ONE-DRAIN: the walk only visits; the children it copies are
        // scanned by the one drain after it, timed as every drain is
        // (`note_fixed_cost_drain`). Draining inside the walk timed each
        // drain on its own (an ordered `rdtsc` that waits for the walk's
        // in-flight child loads) and made the minors after a full slower.
        let bit_slots = visit_minor_remembered_slots(consume, |bits, slot| unsafe {
            if collector.probe_capped() {
                return;
            }
            if DIAGNOSTICS {
                rem_diag.record(&collector.heap.ptrs, slot);
            }
            collector.visit_remembered_bit_slot::<DIAGNOSTICS>(bits, slot);
            #[cfg(test)]
            if crate::arena::sabotage::skipping(crate::arena::sabotage::WALK_DRAIN) {
                collector.drain_grey::<DIAGNOSTICS>();
            }
        });
        remembered_slots += bit_slots;
        if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.remembered_set.dirty_slots_scanned += bit_slots;
        }
        // WRT: remembered realm-image cells are roots (`gc::image_cells`).
        let _phase = super::pin::CopyingWalkPhaseGuard::enter("image_cells");
        if let Some(visit) = crate::object_value_doors::object_door!(
            in crate::gc::object_support, IMAGE_COPY,
            super::image_cells::visit_image_roots_copying::<DIAGNOSTICS>
        ) {
            unsafe { visit(&mut collector) };
        }
    }
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::RememberedSetYoungLogs, remembered_phase_start);
    }
    let copy_phase_start = PhaseDiag::start(&phase_diag);
    let drain_started = super::tenuring::thread_cpu_ns();
    unsafe {
        let _phase = super::pin::CopyingWalkPhaseGuard::enter("worklist_drain");
        collector.drain::<DIAGNOSTICS>();
    }
    super::tenuring::note_fixed_cost_drain(drain_started);
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::CopyEvacuation, copy_phase_start);
    }
    // R-PROBE-BOUNDED: the probe reached its cap, which proves the cohort is
    // not dying. Roll back exactly as the decision point below does (the
    // retag and the minor's own marks are the whole commitment; every other
    // step so far is a no-op on a promoting cycle, see there), and let the
    // retry promote untraced: it cannot speculate, so it takes the untraced
    // branch on the same reading. Nothing is measured, so nothing is fed.
    if collector.probe_capped() {
        super::note_bounded_probe(true, collector.live_from_bytes);
        if DIAGNOSTICS && crate::gc::gc_diag_enabled() {
            eprintln!(
                "[gc-bounded-probe] capped=true young_bytes={} cap_bytes={} marked_bytes={}",
                from_space_bytes, collector.probe_cap, collector.live_from_bytes
            );
        }
        if !probe_rollback_keeps_marks(true) {
            unsafe {
                collector.clear_marks();
            }
        }
        // The capped drain stops before the weak pass takes the tables the probe
        // discovered. The untraced retry sets and clears no marks, so its drain
        // must find no table.
        if !probe_rollback_keeps_weak_tables() {
            super::ephemeron::clear_seeds();
        }
        crate::arena::undo_in_place_promotion_retag(&promotion);
        return CopiedMinorAttempt::ProbeCapped;
    }
    let rewrite_root_scan_phase_start = PhaseDiag::start(&phase_diag);
    {
        let scanners: Vec<MutableRootScannerEntry> = if untraced {
            Vec::new()
        } else {
            MUTABLE_ROOT_SCANNERS.with(|s| s.borrow().to_vec())
        };
        let mut root_sources = trace
            .as_mut()
            .filter(|_| DIAGNOSTICS)
            .map(|trace| &mut trace.root_sources);
        let mut visitor = RuntimeRootVisitor::for_copying_rewrite(&collector);
        for entry in scanners {
            let stats = match &mut root_sources {
                Some(sources) => match entry.source {
                    MutableRootScannerSource::RuntimeHandles => {
                        Some(&mut sources.runtime_handles as *mut RootSourceSlotTraceStats)
                    }
                    MutableRootScannerSource::RuntimeMutableScanner => {
                        Some(&mut sources.runtime_mutable_scanners as *mut RootSourceSlotTraceStats)
                    }
                },
                None => None,
            };
            let before = if DIAGNOSTICS {
                super::scanner_profile::snapshot_stats(stats)
            } else {
                (0, 0, 0)
            };
            let previous = visitor.set_root_source_stats(stats);
            let _phase = super::pin::CopyingWalkPhaseGuard::enter(entry.name);
            let (_, nanos) = if DIAGNOSTICS {
                super::scanner_profile::record_scanner(|| {
                    (entry.scanner)(&mut visitor);
                })
            } else {
                (
                    {
                        (entry.scanner)(&mut visitor);
                    },
                    0,
                )
            };
            visitor.set_root_source_stats(previous);
            if DIAGNOSTICS {
                super::scanner_profile::note_stats_delta(entry.name, nanos, before, stats)
            };
        }
        visit_ffi_mutable_registered_roots_with_sources(&mut visitor, root_sources);
    }
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::RootScan, rewrite_root_scan_phase_start);
    }
    // #7803: rebuild the promoted-object remembered set AFTER the last phase that can move an
    // object, not before the drain. `moved_headers` holds everything the DRAIN promotes (every
    // transitively-reachable object, which is most of the heap) only after it. A parent
    // promoted to Old mid-drain whose child stays young needs an entry: the collector's own
    // drain rewrote its slots (the mutator barrier never fires for collector writes, so its
    // page is never dirty), and the next minor would move the child again without tracing the
    // parent.
    //
    // Down here `moved_headers` is complete and every slot has been
    // rewritten to its final address, so the young-pointer classification
    // the rebuild performs is exact rather than a from-space
    // over-approximation. Headers still carry GC_FLAG_MARKED (clear_marks
    // runs later), which the per-object gate requires.
    //
    // The drain itself remembers every promoted parent's young and malloc
    // children: it scans each parent once, in its old copy, after moving
    // every child the parent names to the child's final address (an object
    // moves at most once per cycle), and asks the same tracking question of
    // the same decoded child. So the pass over all of `moved_headers` would
    // only repeat it. Weak storage is the exception: its drain visit hands
    // the object to the ephemeron fixed point and remembers nothing, so only
    // those parents are walked here. Test and debug builds still walk every
    // moved header and require its pages to be covered already.
    let forwarding_phase_start = PhaseDiag::start(&phase_diag);
    if !collector.heap.skip_remembering {
        let promoted_sticky = rebuild_evacuated_old_to_young_remembered_set::<DIAGNOSTICS>(
            &collector.weak_storage_scanned,
        );
        #[cfg(any(test, debug_assertions))]
        probe_evacuated_old_to_young_remembered_set::<DIAGNOSTICS>(&collector.moved_headers)
            .assert_covered_by(&collector.sticky, &promoted_sticky);
        collector.sticky.extend(promoted_sticky);
        collector.sticky.restore();
    }
    let old_young_edges = if DIAGNOSTICS && gc_verify_evacuation_enabled() {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(trace)
        } else {
            None
        };
        let old_young_edge_verifier = verify_old_to_young_edges_covered();
        let checked_edges = old_young_edge_verifier.checked_old_to_young_edges;
        if DIAGNOSTICS {
            trace_phase_record(trace, "old_young_edge_verify", phase_start)
        };
        if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
            trace.old_young_edge_verifier = old_young_edge_verifier;
        }
        checked_edges
    } else {
        0
    };
    // #7803: PERRY_GC_NATIVE_SLOT_VERIFY=1 — abort on the cycle that leaves a
    // native slot naming from-space, instead of many cycles later at the
    // pin-latch. Placed after every rewrite pass, before the from-space flip.
    super::roots::stack_maps_publish_rewrite_walk_stats(&native_stack_walk);
    if DIAGNOSTICS {
        super::roots::stack_maps_native_slot_verify(untraced, &|addr| {
            format!(
                "{:?}",
                collector.heap.ptrs.classify(addr).map(|ptr| ptr.kind)
            )
        })
    };
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(Phase::ForwardingFixups, forwarding_phase_start);
    }
    if DIAGNOSTICS {
        trace_phase_record(trace, "copying_nursery", phase_start)
    };

    // #7937: the attempt's own trace has finished, so the ratio it was missing
    // now exists. Nothing has been handed to old-gen yet, so rolling back
    // restores the pre-cycle state, and the list is exactly two long: the retag
    // (the only physical commitment) and the marks. Everything else the attempt
    // did is a PROVABLE no-op on a promoting cycle — after the retag no address
    // classifies as `Nursery`, so `move_young` is unreachable and every root
    // and slot rewrite is a no-op, and `skip_remembering` (a precondition of
    // attempting) means no remembered-set entry was created or consumed.
    // `remembered_set_clear()` and the from-space reset are both below here.
    if speculate && promoting_in_place {
        // A bounded probe that finished under its cap measured a dying cohort:
        // it never keeps the promotion.
        let holds_up = if speculate_bounded_probe {
            false
        } else if speculate_first_cycle {
            super::first_cycle_promotion_holds_up(from_space_bytes, collector.live_from_bytes)
        } else {
            super::parent_probe_promotion_holds_up(from_space_bytes, collector.live_from_bytes)
        };
        if speculate_first_cycle {
            super::note_first_cycle_promotion(!holds_up);
        }
        if DIAGNOSTICS && speculate_parent_probe && crate::gc::gc_diag_enabled() {
            eprintln!(
                "[gc-parent-probe] committed={} young_bytes={} live_bytes={}",
                holds_up, from_space_bytes, collector.live_from_bytes
            );
        }
        if !holds_up {
            // The probe after an untraced promotion is the measurement that
            // cohort was waiting for; record it before the retry decides, or the
            // retry reads the stale ratio and promotes this young generation
            // anyway.
            // The bounded probe's finished mark is the same kind of measurement.
            if speculate_after_untraced || speculate_bounded_probe {
                super::note_young_survival(from_space_bytes, collector.live_from_bytes);
            }
            if speculate_bounded_probe {
                super::note_bounded_probe(false, collector.live_from_bytes);
                if DIAGNOSTICS && crate::gc::gc_diag_enabled() {
                    eprintln!(
                        "[gc-bounded-probe] capped=false young_bytes={} cap_bytes={} marked_bytes={}",
                        from_space_bytes, collector.probe_cap, collector.live_from_bytes
                    );
                }
            }
            if !probe_rollback_keeps_marks(speculate_bounded_probe) {
                unsafe {
                    collector.clear_marks();
                }
            }
            crate::arena::undo_in_place_promotion_retag(&promotion);
            return CopiedMinorAttempt::RolledBack;
        }
    }

    // Weak semantics for the copied-minor fast path. This path bypasses cycle.rs's
    // `WeakProcessing` subphase entirely, so this block tombstones dead weak targets. The scan
    // records weak slots without evacuating (evacuating THROUGH them would keep the targets
    // alive forever: WeakMap entries never tombstoned, FinalizationRegistry never fired);
    // here we repair any whose target was moved via a strong edge after the slot was
    // visited, then run the registry-scoped tombstone pass. Must run
    // BEFORE `copying_reset_from_spaces_and_flip` below: liveness is
    // MARKED|PINNED on pre-flip headers (to-space copies carry MARKED
    // until `clear_marks`), and dead holders' from-space headers are still
    // intact/classifiable before the flip. Gated on the weak-holder latch
    // ("registry non-empty") so programs that never allocate — or that
    // once did but whose holders have all died — skip the pass entirely.
    //
    // 2026-07-09 GC audit (#6182): `process_weak_targets_from_registry` walks only the
    // registered holders and classifies targets with the O(1) page-metadata classifier the
    // copy already built (`collector.heap.ptrs`), with no full-heap BTreeSet and no arena
    // walk. The full-cycle path (cycle.rs `WeakProcessing`) uses the same registry, with its
    // existing valid-pointer set for liveness.
    unsafe {
        collector.repair_weak_slots();
        collector.finish_ephemerons();
    }
    if crate::weakref::weak_target_holders_allocated() {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(trace)
        } else {
            None
        };
        // Enqueue FinalizationRegistry cleanup jobs on every trigger kind —
        // see the matching WeakProcessing comment in cycle.rs (2026-07-09 GC audit).
        #[cfg(target_family = "wasm")]
        use super::object_support::process_weak_targets;
        #[cfg(not(target_family = "wasm"))]
        use crate::weakref::process_weak_targets_from_registry as process_weak_targets;
        process_weak_targets(&collector.heap.ptrs, /* enqueue_callbacks = */ true);
        if DIAGNOSTICS {
            trace_phase_record(trace, "weak_processing", phase_start)
        };
    }

    if DIAGNOSTICS && gc_verify_evacuation_enabled() {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(trace)
        } else {
            None
        };
        let valid_ptrs = build_valid_pointer_set();
        let context = begin_evacuation_verify_cycle(_trigger_kind, Some(&snapshot));
        let stats = verify_evacuated_no_stale_forwarded_refs(
            EvacuationVerifier::copying_minor(&valid_ptrs).with_context(context),
        );
        report_evacuation_success(context, stats, old_young_edges);
        if DIAGNOSTICS {
            trace_phase_record(trace, "evacuation_verify", phase_start)
        };
    }

    // Diagnostic (PERRY_GC_VERIFY_MARK): before from-space reset frees the dead
    // young objects, check that no MARKED (survived) object references an
    // UNMARKED (about-to-be-freed) child — i.e. a live parent whose child is
    // being swept. Non-fatal; logs parent/child obj_types.
    if DIAGNOSTICS && crate::gc::gc_verify_mark_enabled() {
        if DIAGNOSTICS {
            super::verify::verify_marked_heap_report_nonfatal("copying-minor", |child| {
                copied_minor_reclaims(&collector.heap.ptrs, child)
            })
        };
        #[cfg(any(test, perry_check_contracts))]
        if DIAGNOSTICS {
            super::verify_honest::verify_honest_pointers("copying-minor");
        };
        // #9261: the copied minor is the OPERATIVE cycle on every workload that
        // reaches this path, and it was the one collector with no sweep-live-
        // child probe — `verify_minor_unmarked_young_children_report` was wired
        // only into `cycle.rs`'s non-copying minor. So the direct signature of a
        // dropped old→young edge (a live old parent naming a young child that is
        // about to be swept) was invisible here, and the first thing anyone saw
        // was a garbage `GcHeader` hundreds of collections later. Both probes
        // report their own subject counts, so a cycle on which they had nothing
        // to check says so rather than reading as a clean bill.
        if DIAGNOSTICS {
            super::verify::verify_minor_unmarked_young_children_report("copying-minor")
        };
        if DIAGNOSTICS {
            super::verify::verify_array_pointer_slots_enumerated_report("copying-minor")
        };
    }

    // #7035: whole-heap from-space scan. MUST run here — after the rewrite
    // pass, before from-space is reset — and it is deliberately independent of
    // the root enumeration the rewrite pass and the evacuation verifier share.
    if DIAGNOSTICS {
        super::fromspace_scan::run_fromspace_scan(&snapshot)
    };

    // #8220 diagnostic: scan the native (Rust) stack for stale from-space
    // pointers — raw pointers held in Rust frame locals that the precise root
    // map can't see and the conservative scan is disabled in production. MUST
    // run here, same window as fromspace_scan (after rewrite, before reset).
    if DIAGNOSTICS {
        super::native_stack_scan::run_native_stack_scan()
    };

    let finalization = if untraced {
        super::copying_phase::CopiedMinorFinalizationDiag::default()
    } else {
        finalize_dead_copied_minor_from_space_side_allocations::<DIAGNOSTICS>(
            malloc_sweep_due,
            collector.heap.ptrs.traced(),
        )
    };
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.add_nanos(Phase::DeadOwnerSideTablePruning, finalization.dead_owner_ns);
        diag.add_nanos(
            Phase::FromSpaceFinalization,
            finalization
                .total_ns
                .saturating_sub(finalization.dead_owner_ns),
        );
    }
    // #7742: on a promoting cycle the young blocks are handed to old-gen
    // instead of being reset. This MUST stay before `clear_marks` — the finish
    // walk reads `GC_FLAG_MARKED` to decide which objects to index — and it
    // takes the place of, never runs alongside, the from-space reset: the
    // blocks the reset would recycle are the blocks this keeps.
    // A promoted young large container keeps its address; its young and
    // malloc children are remembered into the sticky set the rebuild below
    // restores after the remembered-set clear.
    let large_reset = if untraced {
        crate::arena::ArenaResetStats::default()
    } else {
        let sticky = &mut collector.sticky;
        crate::arena::finish_copied_young_large(|header| unsafe {
            super::leaf_service::remember_promoted_large_container_into::<DIAGNOSTICS>(
                sticky, header,
            )
        })
    };
    let large_live_bytes = young_large_bytes.saturating_sub(large_reset.reusable_bytes);
    let (reset, promotion_stats) = if promoting_in_place {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(trace)
        } else {
            None
        };
        let promotion_phase_start = PhaseDiag::start(&phase_diag);
        super::note_promoted_young_capacity(promotion.reserved_bytes());
        let promotion_stats = crate::arena::finish_in_place_promotion(
            promotion,
            if untraced {
                crate::arena::PromotionLiveness::AssumeAllLive
            } else {
                crate::arena::PromotionLiveness::Marked
            },
        );
        if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
            diag.record(Phase::Promotion, promotion_phase_start);
        }
        if DIAGNOSTICS {
            trace_phase_record(trace, "in_place_promotion", phase_start)
        };
        (
            crate::arena::ArenaResetStats {
                reset_blocks: 0,
                reusable_bytes: 0,
                ..crate::arena::ArenaResetStats::default()
            },
            promotion_stats,
        )
    } else {
        let reset_phase_start = PhaseDiag::start(&phase_diag);
        let reset = crate::arena::copying_reset_from_spaces_and_flip();
        if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
            diag.record(Phase::BlockResetFlip, reset_phase_start);
        }
        (reset, crate::arena::InPlacePromotionStats::default())
    };
    collector.stats.reset_blocks += reset.reset_blocks;
    if untraced {
        // The finish walk is the only census an untraced cycle has, and it is
        // an exact one for everything except liveness: it parsed every object
        // on every promoted block. Promotion counters come from it so the trace
        // and the `[gc-copy-minor]` line stay comparable across both paths —
        // ns-per-promoted-object is the acceptance measurement, and a path that
        // reported zero promotions would read as infinitely fast.
        collector.stats.promoted_objects = promotion_stats.objects;
        collector.stats.in_place_promoted_objects = promotion_stats.objects;
        collector.stats.promoted_bytes = promotion_stats.bytes;
        collector.stats.in_place_promoted_bytes = promotion_stats.bytes;
        collector.stats.eden_live_bytes = promotion_stats.bytes;
        collector.live_from_bytes = promotion_stats.bytes;
    }
    collector.stats.in_place_dead_bytes = promotion_stats
        .bytes
        .saturating_sub(promotion_stats.live_bytes);
    collector.stats.in_place_sparse_blocks = promotion_stats.sparse_blocks;
    collector.stats.in_place_dead_blocks = promotion_stats.dead_blocks;
    collector.stats.in_place_dead_block_bytes = promotion_stats.dead_block_bytes;
    if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
        trace.old_pages = crate::arena::old_page_summary();
    }
    let remembered_restore_phase_start = PhaseDiag::start(&phase_diag);
    let clear_start = if DIAGNOSTICS {
        trace_phase_start(trace)
    } else {
        None
    };
    if !(untraced && young_large_bytes != 0) {
        remembered_set_clear();
        if untraced || collector.heap.skip_remembering {
            // The whole young generation was promoted in place and the attempt
            // committed: no recorded slot names a child a minor must keep (a
            // promotion that skips remembering has no tracked malloc child
            // either). Such an attempt read the bits without consuming them
            // (it could still have rolled back), so they are dropped here.
            crate::arena::remembered_clear_all();
        }
    }
    if DIAGNOSTICS {
        trace_phase_record(trace, "remembered_set_clear", clear_start)
    };
    let restore_start = if DIAGNOSTICS {
        trace_phase_start(trace)
    } else {
        None
    };
    collector.sticky.restore();
    if !untraced && !collector.heap.skip_remembering {
        restore_surviving_dirty_coverage::<DIAGNOSTICS>(
            &snapshot,
            &dirty_scan_covered,
            "copying_minor",
        );
        // Per minor, not at exit: the rig SIGKILLs cc. Cumulative counters, so
        // the last line before the kill is the answer.
        crate::arena::page_class_table_report();
    }
    if DIAGNOSTICS {
        trace_phase_record(trace, "remembered_set_restore", restore_start)
    };
    if let Some(diag) = phase_diag.as_mut().filter(|_| DIAGNOSTICS) {
        diag.record(
            Phase::RememberedSetYoungLogs,
            remembered_restore_phase_start,
        );
    }
    // The scan reserves from its current owner snapshot, so the exact set
    // grows at most once instead of following the previous cycle's estimate.
    if DIAGNOSTICS && crate::gc::gc_diag_enabled() {
        eprintln!(
            "[gc-dirty-covered] len={} capacity={}",
            dirty_scan_covered.len(),
            dirty_scan_covered.capacity(),
        );
    }
    {}
    let malloc_freed_bytes = if malloc_sweep_due {
        let phase_start = if DIAGNOSTICS {
            trace_phase_start(trace)
        } else {
            None
        };
        let freed = sweep_malloc_objects();
        if DIAGNOSTICS {
            trace_phase_record(trace, "malloc_sweep", phase_start)
        };
        freed
    } else {
        0
    };
    unsafe {
        collector.clear_marks();
    }

    CONS_PINNED.with(|s| s.borrow_mut().clear());
    // #7742: feed the policy its measurement. This runs on every copying minor
    // that TRACED — promoting ones included, which is why a promoting cycle
    // still traces once its untraced budget is spent — so the ratio the next
    // decision reads is never stale.
    //
    // #7888: an untraced cycle measured nothing. Recording its own assumption
    // as a measurement would make the predictor a mirror — permanently 1000‰,
    // permanently armed, and unable to notice the workload changing. It charges
    // the untraced budget instead, and the cycle that spends that budget is the
    // one that measures.
    if untraced {
        super::note_untraced_promotion(promotion_stats.bytes, promotion_stats.objects);
    } else if from_space_bytes != 0 {
        super::note_young_survival(from_space_bytes, collector.live_from_bytes);
    }
    if !untraced {
        // An untraced cycle marked nothing, so its `moved_headers` is empty and
        // says nothing about the next cycle's survivor count. Leave the last
        // real observation in place rather than resetting the estimate to zero.
        note_survivor_count_for_presizing(
            collector.stats.copied_objects + collector.stats.promoted_objects,
        );
    }
    collector.stats.young_survival_permille =
        super::last_young_survival_permille().unwrap_or_default();
    // A promoting cycle frees NOTHING: the dead young bytes were promoted
    // along with the live ones and are reclaimable only by a full collection.
    // Reporting them as freed would tell the pacer it had made progress it had
    // not made.
    let nursery_freed_bytes = if promoting_in_place {
        super::note_in_place_promotion(
            from_space_bytes,
            collector.live_from_bytes,
            collector.stats.in_place_promoted_objects,
        );
        0
    } else {
        from_space_bytes.saturating_sub(collector.live_from_bytes) as u64
    };
    let freed_bytes = nursery_freed_bytes
        .saturating_add(malloc_freed_bytes)
        .saturating_add(large_reset.reusable_bytes as u64);
    collector.stats.malloc_validation_lookups = collector.heap.ptrs.malloc_validation_lookups();
    collector.stats.malloc_registry_rebuilds = collector.heap.ptrs.malloc_registry_rebuilds();
    if let Some(trace) = trace.as_mut().filter(|_| DIAGNOSTICS) {
        trace.copying_nursery = collector.stats;
        trace.sweep = SweepTraceStats {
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
            retained_forwarded_stub_objects: 0,
            retained_forwarded_stub_bytes: 0,
            // The copying minor's Eden census is `stats.eden_live_bytes`, fed
            // to `retune_after_scavenge` directly; the #7598 sweep seed covers
            // the collections that run NO copying minor.
            eden_live_bytes: 0,
            eden_dead_bytes: 0,
            // The copied minor publishes its census directly (below), not
            // through these sweep fields.
            arena_live_bytes: 0,
            arena_large_live_bytes: 0,
            arena_live_from_space_bytes: 0,
            dead_objects: 0,
            dead_block_bytes: 0,
        };
        trace.pause_us = start.elapsed().as_micros() as u64;
        trace.capture_layout_scans();
    }
    // #7592: this is the promotion the survivor-promotion handoff exists to
    // enable, so it releases the latch that suppressed a repeat handoff.
    note_copying_minor_completed();
    super::instruments::note_copying_minor_pause_us(start.elapsed().as_micros() as u64);
    // #7604: the process-wide liveness counters. A copying minor ran, and this
    // is how much it actually relocated -- the only evidence that distinguishes
    // "the instrument was armed" from "the instrument fired".
    super::instruments::note_copying_minor_moved(
        collector.stats.copied_objects,
        collector.stats.promoted_objects,
    );
    // #7592: credit the bytes this minor moved into old-gen to the old-reclaim
    // baseline BEFORE the pressure check below, or the check reads a stale
    // baseline and schedules a full that is guaranteed to free nothing (see
    // `credit_promoted_bytes_to_old_baseline`).
    //
    // #7965: UNCONDITIONAL, including for an untraced promotion — see
    // `credit_promoted_bytes_to_old_baseline`, which carries the argument. In
    // one line: the baseline is the base of a GROWTH measurement, not a
    // liveness claim, and withholding it pins that base at 0 on exactly the
    // workloads that reach this path.
    credit_promoted_bytes_to_old_baseline(
        collector
            .stats
            .promoted_bytes
            .saturating_add(if untraced { 0 } else { large_live_bytes }),
    );
    // #10241: the promoted cohort counts in-place promotions only; bytes this
    // minor tenured by copy survived a minor already (`promoted_cohort`).
    super::promoted_cohort::note_minor_promotion(
        collector.stats.promoted_bytes,
        collector.stats.in_place_promoted_bytes,
    );
    // Everything outside from-space retains its pre-minor accounting. Remove
    // the from-space share of that accounting, then add back exactly the
    // objects that survived by copy or promotion. This also preserves objects
    // promoted by an EARLIER minor: old-page cycle summaries do not retain a
    // complete allocated-byte census across later cycles (#7879 A/B caught
    // `12_large_live_set` dropping ~38 MiB of prior promotions from heapUsed).
    //
    // #7901: subtract the LIVE from-space share, not `from_space_bytes` (the
    // block high-water captured above for fragmentation telemetry). After a
    // non-moving sweep the high-water still covers dead holes beside surviving
    // objects — holes the exact census already excluded — so subtracting it
    // charges the same garbage twice, and `saturating_sub` then quietly eats
    // unrelated old-gen occupancy out of `heapUsed` and major-GC pacing.
    debug_assert!(
        pre_from_space_live_bytes <= from_space_bytes,
        "live from-space bytes ({pre_from_space_live_bytes}) exceeded the from-space \
         high-water ({from_space_bytes}) — the census split is inconsistent"
    );
    debug_assert!(
        pre_from_space_live_bytes <= pre_collection_live_bytes,
        "a from-space subtraction ({pre_from_space_live_bytes}) larger than the whole \
         live census ({pre_collection_live_bytes}) would consume unrelated generations"
    );
    let arena_live_bytes = pre_collection_live_bytes
        .saturating_sub(pre_from_space_live_bytes)
        .saturating_sub(young_large_bytes)
        .saturating_add(large_live_bytes)
        .saturating_add(collector.stats.copied_bytes)
        .saturating_add(collector.stats.promoted_bytes);
    // `None`: to-space is compacted by construction — Eden is empty after the
    // flip and the new active survivor holds only the copies, so from-space
    // live == from-space high-water.
    crate::arena::record_arena_live_census(arena_live_bytes, None);
    note_collection_finished_arena_occupancy(false);
    // The same argument one trigger over: a young generation that did not die
    // is a heap growing by LIVE data, so arena-growth pacing must not read that
    // growth as garbage accumulating. Fed after publishing the census so the
    // re-baseline sees post-collection live allocation rather than high-water.
    // An untraced cycle measured nothing: its `young_survival_permille` is the
    // previous cycle's reading. Fed as a measurement it would ratchet the
    // live-after-full baseline over the bytes it just promoted blind.
    if !untraced {
        note_copying_minor_young_survival(collector.stats.young_survival_permille);
    }
    maybe_schedule_old_reclaim_after_copied_minor();
    // #7929: the object denomination of the nursery constant band, fed BEFORE
    // the tenuring loop so every number `retune_after_scavenge` derives from
    // the effective cap (desired survivor occupancy, the cap-scale band) reads
    // one consistent factor. Both tenuring ratios are representation-invariant
    // by cancellation, so this only re-denominates the constant band itself.
    super::tenuring::note_surviving_object_census(
        collector
            .stats
            .copied_bytes
            .saturating_add(collector.stats.promoted_bytes),
        collector
            .stats
            .copied_objects
            .saturating_add(collector.stats.promoted_objects),
    );
    // #9851 follow-up: the survival-rate lock is fed the FRESH cohort's intake
    // and that same cohort's survival, not the whole survivor space's. See
    // `retune_after_scavenge`.
    #[cfg(test)]
    test_record_cohort_split(
        collector.stats.copied_bytes,
        collector.stats.eden_copied_bytes,
        collector.stats.survivor_live_bytes,
        collector.stats.survivor_first_round_live_bytes,
    );
    // F4: price this minor's fixed cost before the influx retune reads the cap.
    super::tenuring::note_minor_fixed_cost(
        entry_nursery_cap,
        from_space_bytes != 0 && eden_allocated_bytes >= entry_eden_budget,
    );
    if from_space_bytes != 0 {
        retune_after_scavenge(
            collector.stats.eden_live_bytes,
            collector.stats.eden_copied_bytes,
            collector.stats.survivor_first_round_live_bytes,
            eden_allocated_bytes >= entry_eden_budget,
        );
    }
    if let Some(d) = collector.survival.as_ref().filter(|_| DIAGNOSTICS) {
        d.report(super::survival_diag::next_minor_seq());
    }
    #[cfg(perry_gc_instruments)]
    if DIAGNOSTICS && crate::arena::alloc_life::on() {
        crate::arena::alloc_life::copied(
            collector.stats.promoted_bytes,
            collector.stats.copied_bytes,
            collector.stats.in_place_promoted_bytes,
        );
    }
    if DIAGNOSTICS {
        crate::arena::alloc_sample::report("minor")
    };
    super::diagnostic_hooks::site_report_primitive_dispatch("minor");
    if DIAGNOSTICS {
        crate::object::shapes::id_list_report()
    };
    if DIAGNOSTICS {
        report_forwarding_refusals("copying_minor")
    };
    let scan_us = if DIAGNOSTICS {
        super::scanner_profile::report_and_reset("copying_minor")
    } else {
        0
    };
    if DIAGNOSTICS && crate::gc::gc_diag_enabled() {
        super::tenuring::report_nursery_policy(collector.stats.eden_live_bytes);
        // This is intentionally the last diagnostic action before returning to
        // the mutator: `pause_us` prices the whole copied-minor path, including
        // finalization, pruning, policy feedback and the diagnostic work above.
        let pause_ns = start.elapsed().as_nanos() as u64;
        let pause_us = pause_ns / 1000;
        let phases = phase_diag
            .as_ref()
            .expect("PERRY_GC_DIAG phase accounting must be enabled")
            .render(
                pause_ns,
                scan_us,
                collector.stats.copied_objects,
                collector.stats.copied_bytes,
                collector.stats.promoted_objects,
                collector.stats.promoted_bytes,
                remembered_entries,
                remembered_slots,
                &finalization,
            );
        eprintln!(
            "[gc-copy-minor] ran pause_us={} scan_us={} phases: {} in_place={} parent_probe={} eden_allocated_bytes={} entry_nursery_cap={} entry_survivor_bytes={} entry_eden_budget={} untraced={} untraced_cycles={} untraced_objects={} in_place_blocks={} in_place_dead_bytes={} sparse_blocks={} survival_permille={} copied_objects={} copied_bytes={} promoted_objects={} promoted_bytes={} freed_bytes={} tenuring_survivals={} eden_live_bytes={} eden_copied_bytes={} survivor_live_bytes={} survivor_first_round_live_bytes={} trigger={:?} declared_safepoint={} rem_slots={} rem_young={} rem_moved={} rem_other={} rem_parents={} rem_on_forwarded={} rem_on_unmarked={} rem_on_array={}",
            pause_us,
            scan_us,
            phases,
            collector.stats.in_place_promotion,
            collector.heap.promotion_policy.parent_probe_active(),
            eden_allocated_bytes,
            entry_nursery_cap,
            entry_survivor_bytes,
            entry_eden_budget,
            untraced,
            super::untraced_promotion_cycles(),
            super::untraced_promoted_objects(),
            collector.stats.in_place_promoted_blocks,
            collector.stats.in_place_dead_bytes,
            collector.stats.in_place_sparse_blocks,
            collector.stats.young_survival_permille,
            collector.stats.copied_objects,
            collector.stats.copied_bytes,
            collector.stats.promoted_objects,
            collector.stats.promoted_bytes,
            freed_bytes,
            collector.stats.tenuring_survivals,
            collector.stats.eden_live_bytes,
            collector.stats.eden_copied_bytes,
            collector.stats.survivor_live_bytes,
            collector.stats.survivor_first_round_live_bytes,
            _trigger_kind,
            super::policy::GC_AT_DECLARED_SAFEPOINT.with(std::cell::Cell::get),
            rem_diag.slots,
            rem_diag.young,
            rem_diag.moved,
            rem_diag.other,
            rem_diag.parents,
            rem_diag.on_forwarded_parent,
            rem_diag.on_unmarked_parent,
            rem_diag.on_array_parent,
        );
    }
    CopiedMinorAttempt::Done(Some(CopiedMinorFastPathOutcome {
        freed_bytes,
        malloc_swept: malloc_sweep_due,
        counts: super::telemetry::CollectionCounts {
            copied_objects: collector.stats.copied_objects as u64,
            copied_bytes: collector.stats.copied_bytes as u64,
            promoted_objects: collector.stats.promoted_objects as u64,
            promoted_bytes: collector.stats.promoted_bytes as u64,
            rem_slots: remembered_slots as u64,
            ..Default::default()
        },
    }))
}

#[cfg(test)]
mod cohort_test_state;
#[cfg(test)]
pub(super) use cohort_test_state::test_last_cohort_split;
#[cfg(test)]
use cohort_test_state::test_record_cohort_split;
