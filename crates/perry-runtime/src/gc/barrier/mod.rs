use super::hot_tls::{
    hot_birth_extra_flags, hot_incremental_mark_minor_only, hot_incremental_mark_valid_ptrs,
};
use super::*;

/// Snapshot the remembered dirty ranges before the collection clears them.
#[derive(Default)]
pub(super) struct RememberedDirtySnapshot {
    pub(super) external_dirty_entries: Vec<(usize, usize)>,
    pub(super) dirty_pages: crate::fast_hash::PtrHashSet<usize>,
    pub(super) fallback_headers: Vec<usize>,
}

/// The collector read boundary for the remembered set.
///
/// Every collector obtains dirty ranges here: the budgeted/minor cycle's
/// `RememberedSetRootMarkState::new`, the copying nursery fast path and its
/// preflight, the cycle's pre-clear coverage snapshot, and the evacuation
/// verifier. A full root scan needs only `remembered_dirty_counts`, which
/// preserves the same lazy-arming boundary without copying unused ranges.
/// The barrier *writes* the slot bits /
/// `EXTERNAL_DIRTY_SLOT_PAGES` / `REMEMBERED_SET`; `remembered_set_clear`
/// empties them; nothing else reads them for collection decisions. That is
/// what lets #7187's lazy arming be sound by construction rather than by
/// audit: arming the barrier here means no collector can observe an unarmed,
/// and therefore empty, log.
///
/// If a future collector reads those thread-locals directly instead of coming
/// through here, it must call
/// [`arm_and_reconstruct_remembered_set_if_unarmed`] itself.
pub(super) fn remembered_dirty_snapshot<const DIAGNOSTICS: bool>() -> RememberedDirtySnapshot {
    arm_and_reconstruct_remembered_set_if_unarmed::<DIAGNOSTICS>();
    let external_dirty_entries: Vec<(usize, usize)> = EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
        s.borrow()
            .iter()
            .flat_map(|(&page, headers)| headers.iter().copied().map(move |header| (page, header)))
            .collect()
    });
    let mut dirty_pages = crate::fast_hash::new_ptr_hash_set();
    for (page, _) in &external_dirty_entries {
        dirty_pages.insert(*page);
    }
    let fallback_headers = REMEMBERED_SET.with(|s| s.borrow().iter().copied().collect());

    RememberedDirtySnapshot {
        external_dirty_entries,
        dirty_pages,
        fallback_headers,
    }
}

/// Full root scans arm the barrier and report the log, but do not root its
/// children. Count existing entries without constructing a slot snapshot.
pub(super) fn remembered_dirty_counts<const DIAGNOSTICS: bool>() -> (usize, usize) {
    arm_and_reconstruct_remembered_set_if_unarmed::<DIAGNOSTICS>();
    let entries = crate::arena::remembered_slot_count()
        + EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
            s.borrow()
                .values()
                .map(|owners| owners.len())
                .sum::<usize>()
        })
        + REMEMBERED_SET.with(|s| s.borrow().len());
    (entries, remembered_dirty_page_count())
}

/// Gen-GC Phase C3: mark the remembered set as roots. Old-gen
/// dirty pages may hold pointers to young-gen objects that would
/// otherwise be missed by a minor GC. This is Perry's compact
/// equivalent of MMTk's modbuf / ProcessModBuf: barriers log old
/// pages, this phase scans those bounded regions, and the clear at
/// collection end gives the log consumed semantics.
#[cfg(test)]
pub(super) fn mark_remembered_set_roots(valid_ptrs: &ValidPointerSet) -> RememberedSetTraceStats {
    let mut state = RememberedSetRootMarkState::new();
    while !state.step(valid_ptrs, usize::MAX) {}
    state.stats()
}

pub(super) fn scan_remembered_dirty_slot_ranges(
    snapshot: &RememberedDirtySnapshot,
    valid_ptrs: &ValidPointerSet,
    stats: &mut RememberedSetTraceStats,
    visit_slot: &mut dyn FnMut(GcMutableSlot, &mut RememberedSetTraceStats),
) {
    // Old in-body slots: the recorded bits, read without consuming them.
    for_each_remembered_slot(|slot| {
        stats.dirty_slots_scanned += 1;
        visit_slot(GcMutableSlot::new(slot, None), stats);
    });
    if snapshot.external_dirty_entries.is_empty() {
        return;
    }
    let mut seen_headers = crate::fast_hash::new_ptr_hash_set();
    for &(_, header_addr) in &snapshot.external_dirty_entries {
        if !seen_headers.insert(header_addr) {
            continue;
        }
        unsafe {
            scan_dirty_header_once::<{ cfg!(test) }>(
                header_addr as *mut GcHeader,
                &snapshot.dirty_pages,
                valid_ptrs,
                stats,
                visit_slot,
            );
        }
    }
}

pub(super) unsafe fn scan_dirty_header_once<const DIAGNOSTICS: bool>(
    header: *mut GcHeader,
    dirty_pages: &crate::fast_hash::PtrHashSet<usize>,
    valid_ptrs: &ValidPointerSet,
    stats: &mut RememberedSetTraceStats,
    visit_slot: &mut dyn FnMut(GcMutableSlot, &mut RememberedSetTraceStats),
) {
    let total_size = (*header).size as usize;
    if total_size == 0 {
        return;
    }
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        return;
    }
    let user_ptr = (header as *mut u8).add(GC_HEADER_SIZE);
    if !valid_ptrs.contains(&(user_ptr as usize)) {
        return;
    }
    stats.old_objects_considered += 1;
    stats.valid_roots += 1;
    stats.dirty_objects_scanned += 1;
    let _ = scan_dirty_object_slots::<DIAGNOSTICS>(
        header,
        dirty_pages,
        stats,
        &mut |slot, _, stats| {
            visit_slot(slot, stats);
        },
    );
}

#[inline]
pub(super) fn dirty_pages_contains_addr(
    dirty_pages: &crate::fast_hash::PtrHashSet<usize>,
    addr: usize,
) -> bool {
    dirty_pages.contains(&crate::arena::generation_page_for_addr(addr))
}

/// Scan the slots of `header` that lie on `dirty_pages`.
///
/// Returns whether the scan was COMPLETE for the object (#9754): every pointer
/// slot it owns lies on a dirty page AND inside its own allocation. For such
/// an object the per-slot re-remembering the copying minor does in
/// `visit_remembered_slot` is exactly what the post-cycle
/// `restore_surviving_dirty_coverage` re-derives — the same child predicate on
/// the same post-visit value, and the same `external` verdict (an in-body slot
/// of an old parent is not external under either the page rule used here or
/// the containment rule used there) — so the restore may skip it. An object
/// with a slot on a clean page (a multi-page array) or outside its body (a
/// lazy array's sparse cache, #7538) is reported incomplete and the restore
/// walks it as before.
pub(super) unsafe fn scan_dirty_object_slots<const DIAGNOSTICS: bool>(
    header: *mut GcHeader,
    dirty_pages: &crate::fast_hash::PtrHashSet<usize>,
    stats: &mut RememberedSetTraceStats,
    visit_slot: &mut dyn FnMut(GcMutableSlot, bool, &mut RememberedSetTraceStats),
) -> bool {
    let body_start = header as usize;
    let body_end = body_start.saturating_add((*header).size as usize);
    let in_body = |slot: *mut u64| {
        let addr = slot as usize;
        addr >= body_start && addr < body_end
    };
    // Custody belongs to the parent and descriptor, not to each child store.
    // An old in-body slot is described by its page. Every other slot needs
    // the owner entry, including a separate buffer that happens to be old.
    let parent_old = crate::arena::pointer_in_old_gen(body_start + GC_HEADER_SIZE);
    super::ephemeron::discover(header);
    let mut complete = true;
    visit_gc_rewrite_slot_descriptors_shared::<DIAGNOSTICS>(header, &mut |descriptor| unsafe {
        match descriptor {
            GcMutableSlotDescriptor::Slot(slot) => {
                if crate::weakref::is_weak_target_trace_slot(header, slot.slot) {
                    return;
                }
                let contained = in_body(slot.slot);
                let dirty = dirty_pages_contains_addr(dirty_pages, slot.slot as usize);
                complete &= contained && dirty;
                if dirty {
                    if DIAGNOSTICS {
                        slot.record_layout_read();
                    }
                    stats.dirty_slots_scanned += 1;
                    visit_slot(slot, !parent_old || !contained, stats);
                }
            }
            GcMutableSlotDescriptor::Range { range, layout_kind } => {
                // A range belongs to one allocation. Read its custody and
                // weak-holder fact once; batch old-page accounting across all
                // descriptors of this parent, including individual slots.
                let parent_has_weak_slots =
                    crate::weakref::header_may_hold_weak_target_slots(header);
                let count = range.slot_count();
                let contained =
                    count == 0 || (in_body(range.slot(0)) && in_body(range.slot(count - 1)));
                complete &= contained;
                let external = !parent_old || !contained;
                let mut visited_slots = 0usize;
                for (start, end) in dirty_slot_ranges_for(range, dirty_pages, stats) {
                    visited_slots += end - start;
                    stats.dirty_slot_ranges_scanned += 1;
                    for i in start..end {
                        let slot = range.slot(i);
                        if let Some(ahead) = (i + super::prefetch::PREFETCH_DISTANCE < end)
                            .then(|| range.slot(i + super::prefetch::PREFETCH_DISTANCE))
                        {
                            super::prefetch::prefetch_boxed_child(*ahead);
                        }
                        if parent_has_weak_slots
                            && crate::weakref::is_weak_target_trace_slot(header, slot)
                        {
                            continue;
                        }
                        if let Some(layout_kind) = layout_kind
                            && DIAGNOSTICS
                        {
                            record_layout_child_slot_read(layout_kind);
                        }
                        stats.dirty_slots_scanned += 1;
                        visit_slot(GcMutableSlot::new(slot, layout_kind), external, stats);
                    }
                }
                complete &= visited_slots == count;
            }
            GcMutableSlotDescriptor::PointerFreeRange(_) => {}
        }
    });
    complete
}

/// Visit every recorded old in-body slot, in address order, without consuming
/// the bits (preflights, rewrites, verifiers, leaf service).
pub(in crate::gc) fn for_each_remembered_slot(mut visit: impl FnMut(*mut u64)) {
    for bits in crate::arena::old_block_bits() {
        unsafe {
            bits.for_each_summary_word(|word| {
                let mut set = bits.peek_word(word);
                while set != 0 {
                    let b = set.trailing_zeros();
                    set &= set - 1;
                    visit(bits.slot_addr(word, b) as *mut u64);
                }
            });
        }
    }
}

/// The address of the first word covered by every remembered word that has a
/// bit set, in address order, without consuming the bits. One remembered word
/// covers 512 bytes of one block, so it never straddles a 4 KiB page: a
/// caller that asks only which pages hold recorded slots pays per word, not
/// per slot.
pub(in crate::gc) fn for_each_remembered_word(mut visit: impl FnMut(usize)) {
    for bits in crate::arena::old_block_bits() {
        unsafe {
            bits.for_each_summary_word(|word| {
                if bits.peek_word(word) != 0 {
                    visit(bits.slot_addr(word, 0));
                }
            });
        }
    }
}

/// Set bits of a remembered word whose child [`visit_minor_remembered_slots`]
/// requests ahead of the visit.
const REMEMBERED_AHEAD: usize = 4;

/// Prefetch the header of the child named by the lowest set bit of `set`.
#[inline(always)]
unsafe fn prefetch_remembered_child(bits: crate::arena::RememberedBits, word: usize, set: u64) {
    let slot = bits.slot_addr(word, set.trailing_zeros()) as *const u64;
    super::prefetch::prefetch_boxed_child(*slot);
}

/// Visit the recorded old in-body slots for a minor. With `consume`, each
/// remembered word is taken (zeroed) before its slots are visited, and `visit`
/// re-records the slots that still name a child a minor must keep. Without
/// it the bits are only read: a cycle that may still roll back (a speculative
/// in-place promotion, `skip_remembering`) re-records nothing, so it must take
/// nothing either, or the retry after a rollback finds the old parents'
/// slots unrecorded and leaves them naming the young objects it moves.
/// Returns the slots visited.
///
/// The walk only visits: the children it copies wait on the copying minor's
/// grey list, which is drained once after the walk (R-WALK-ONE-DRAIN).
pub(in crate::gc) fn visit_minor_remembered_slots(
    consume: bool,
    mut visit: impl FnMut(crate::arena::RememberedBits, *mut u64),
) -> usize {
    let mut visited = 0usize;
    for bits in crate::arena::old_block_bits() {
        unsafe {
            bits.for_each_summary_word(|word| {
                let mut set = if consume {
                    bits.take_word(word)
                } else {
                    bits.peek_word(word)
                };
                // The slots of one word are 8 bytes apart, but their children
                // are anywhere: each visit opens with a cold read of the child
                // it copies. Request the child of the slot REMEMBERED_AHEAD set
                // bits later before each visit, so its line is in flight while
                // this one is copied.
                let mut ahead = set;
                for _ in 0..REMEMBERED_AHEAD {
                    if ahead == 0 {
                        break;
                    }
                    prefetch_remembered_child(bits, word, ahead);
                    ahead &= ahead - 1;
                }
                while set != 0 {
                    let b = set.trailing_zeros();
                    set &= set - 1;
                    if ahead != 0 {
                        prefetch_remembered_child(bits, word, ahead);
                        ahead &= ahead - 1;
                    }
                    visited += 1;
                    visit(bits, bits.slot_addr(word, b) as *mut u64);
                }
                if consume {
                    bits.settle_word(word);
                }
            });
        }
    }
    visited
}

// ---------------------------------------------------------------------------
// Phase C — write barrier + remembered set
// ---------------------------------------------------------------------------
//
// Generational GC needs to know which old-gen regions hold
// references to young-gen objects, so a minor GC can scan just
// those dirty pages instead of the entire old-gen.
//
// The write barrier fires on every heap store. Semantics:
//   if parent is OLD and child points to YOUNG, dirty the page
//   containing the written slot.
//
// Bounded false-positive policy: dirty pages are allowed to scan
// extra slots on the same 4 KiB page; false negatives would skip a
// live young-gen object and break correctness. `REMEMBERED_SET` is
// retained only as a test fallback for the previous object-level
// HashSet behavior.

// The three declarations below stay raw: they are NAMED `HotTls` fields
// (`incremental_mark_valid_ptrs`, `birth_extra_flags`,
// `incremental_mark_minor_only`), one dependent load cheaper than a claimed
// slot. Everything after them was simply never migrated.
thread_local! {
    /// Active incremental mark barrier state (Full AND budgeted Minor
    /// cycles — a Minor cycle sliced across mutator turns has exactly the
    /// same lost-store hazard as a Full one; see the #6224 pacing fix, which
    /// made budgeted minors actually complete and thereby exposed it).
    ///
    /// The valid pointer set is owned by the current `GcCycleState`. This raw
    /// pointer is installed only after that set has been built and is cleared
    /// before sweep/reclaim or if the cycle is dropped.
    pub(super) static INCREMENTAL_MARK_BARRIER_VALID_PTRS: Cell<*const ValidPointerSet> =
        const { Cell::new(std::ptr::null()) };

    /// Extra GcHeader flags stamped by ALL allocators at birth:
    /// `GC_FLAG_MARKED` throughout cycle marking (including barrier-disabled
    /// build windows), 0 after the sweep snapshot. A budgeted sweep only collects
    /// what its own trace could have seen; an object born mid-cycle and
    /// installed via a runtime-internal RAW store (a grown array's elements
    /// buffer, a map entry node, a string builder's data — none of which pass
    /// through the nanboxed value-barrier path) would otherwise sit unmarked
    /// and be freed live. Measured: 2,890 of 32,000 live graph nodes silently
    /// lost (checksum mismatch) the moment #6224's pacing made budgeted
    /// cycles complete; escalates to a swept-live-key SIGSEGV with manual
    /// `gc()` mixed in. Born-marked objects survive to the NEXT cycle —
    /// bounded floating garbage, already priced by the debt pacer.
    ///
    /// Runtime and generated inline allocations read this SAME live cell at
    /// each birth. Generated non-leaf births seed after their slots are valid;
    /// no collector step may see an incompletely initialized runtime birth
    /// either. Root stores need no shade, including after FinalRootRemark.
    /// The runtime choke points below cover every raw-install allocation.
    pub(crate) static GC_BIRTH_EXTRA_FLAGS: Cell<u8> = const { Cell::new(0) };

    /// True while the active barrier belongs to a MINOR cycle: the barrier
    /// must then shade only NURSERY children. Marking an old-gen child during
    /// a minor would leave a stray mark bit that the minor's sweep never
    /// clears (minors don't walk the old gen), and the next full cycle would
    /// read that stale MARKED as "already traced" and skip the object's
    /// children — unmarking-by-omission, i.e. a live-object sweep one cycle
    /// later. Old children need no shading in a minor anyway: minors never
    /// collect live old-gen objects.
    pub(super) static INCREMENTAL_MARK_BARRIER_MINOR_ONLY: Cell<bool> = const { Cell::new(false) };
}

crate::perry_thread_local! {
    /// Dirty non-arena slot pages owned by old-generation parents.
    /// `Map.entries` lives in a malloc buffer behind an old MapHeader,
    /// so its slot page cannot be discovered from the old-arena page
    /// index. Key by external page and retain the owning old headers.
    pub(crate) static EXTERNAL_DIRTY_SLOT_PAGES: std::cell::RefCell<crate::fast_hash::PtrHashMap<usize, Vec<usize>>> =
        std::cell::RefCell::new(crate::fast_hash::new_ptr_hash_map());

    /// Test-only object-level fallback remembered set. Production
    /// barriers record slot bits (`arena::remembered_slots`); tests keep this path available
    /// for parity checks and rollback coverage without a user-facing
    /// runtime mode.
    pub(crate) static REMEMBERED_SET: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::new(std::collections::HashSet::new());

    /// Gen-GC Phase C4b: set of GcHeader addresses pinned this
    /// collection cycle because they may be referenced by the
    /// conservative C-stack scan. Conservative scan finds candidate
    /// pointers by bit-pattern matching memory words; we cannot
    /// safely rewrite those words after evacuation because they
    /// might not actually be pointers (false positives). Therefore
    /// any object discovered conservatively is excluded from the
    /// evacuation candidate set.
    ///
    /// Populated by `pin_currently_marked_as_conservative` after
    /// `mark_stack_roots` runs in `gc_collect_minor`. Cleared at
    /// the end of every collection so the next cycle starts fresh.
    pub(crate) static CONS_PINNED: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::new(std::collections::HashSet::new());

    pub(super) static WRITE_BARRIER_TRACE_COUNTERS: Cell<BarrierTraceCounters> =
        const { Cell::new(BarrierTraceCounters::zero()) };
}

per_test_global! {
    /// #7672, fifth instance. Two test guards own this flag under two DIFFERENT
    /// locks — `CopyingNurseryTestGuard` sets it to 1 under the copying-nursery
    /// isolation lock, `GeneratedWriteBarrierTestGuard` swaps it under
    /// `GENERATED_BARRIER_TEST_LOCK` — and `generated_write_barriers_emitted()`
    /// is read by tests holding neither. A `GeneratedWriteBarrierTestGuard::
    /// inactive()` on one libtest thread therefore silences the runtime barrier
    /// under another thread's test, whose store then dirties no page.
    ///
    /// Observed, not theoretical: `sabotaged_parent_gate_strands_a_young_child_
    /// the_shipped_gate_keeps` failed 1 run in 22 with
    /// `missing_edges=1 ... slot_page_ever_dirty=false` — the barrier did not
    /// fire, which is a wrong VALUE and not a timing symptom.
    pub(super) static GENERATED_WRITE_BARRIERS_EMITTED: AtomicUsize = AtomicUsize::new(0);
}

per_test_global! {
    /// Set by `js_gc_write_barriers_omitted`, never cleared.
    static GENERATED_WRITE_BARRIERS_OMITTED: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
}

/// Number of threads whose incremental mark barrier is currently active.
///
/// Generated code reads this before calling a root barrier from a persistent
/// shadow-slot update. Zero is authoritative: the current thread cannot have
/// an active incremental cycle, so a root store needs no shading and can skip
/// the Rust/TLS call entirely. A non-zero value is deliberately conservative:
/// another thread's cycle may be active while this thread's is not, in which
/// case the ordinary barrier call observes its null thread-local pointer and
/// returns. The count (rather than a bool) prevents one worker disabling its
/// cycle from hiding another worker's still-active cycle.
#[unsafe(no_mangle)]
pub static PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT: std::sync::atomic::AtomicU32 =
    std::sync::atomic::AtomicU32::new(0);

pub(super) fn incremental_mark_barrier_enable(valid_ptrs: &ValidPointerSet, minor_only: bool) {
    INCREMENTAL_MARK_BARRIER_MINOR_ONLY.with(|cell| cell.set(minor_only));
    // Arm the global count BEFORE installing the thread-local pointer, and
    // (in `disable`) decrement it AFTER clearing the pointer. Both halves keep
    // the count conservatively armed across the whole window in which the
    // pointer is live.
    //
    // #7469 made this ordering load-bearing rather than merely tidy:
    // `incremental_mark_barrier_value` now treats a zero count as proof that
    // no shading is needed, so a window where the pointer is installed but the
    // count is not yet bumped would be a window where a store silently skips
    // its insertion barrier — a lost mark, i.e. a live object swept.
    let newly_active = INCREMENTAL_MARK_BARRIER_VALID_PTRS.with(|cell| cell.get().is_null());
    if newly_active {
        super::instruments::note_mark_barrier_armed();
        PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.fetch_add(1, Ordering::SeqCst);
    }
    INCREMENTAL_MARK_BARRIER_VALID_PTRS.with(|cell| cell.set(valid_ptrs as *const ValidPointerSet));
    // A full cycle's mark owes the SATB log; a minor's trace stops at the
    // old generation and owes none. Armed after the shading pointer, so a
    // logged word always finds a shade to drain into.
    if !minor_only {
        satb::satb_arm();
    }
}

pub(super) fn incremental_mark_barrier_disable() {
    // cmark: the log of a full marking cycle outlives the young collections
    // inside it; `cmark::close` closes it.
    if !crate::pheap::cmark::owns_log() {
        satb::satb_disarm();
    }
    let was_active = INCREMENTAL_MARK_BARRIER_VALID_PTRS.with(|cell| {
        let was_active = !cell.get().is_null();
        cell.set(std::ptr::null());
        was_active
    });
    if was_active {
        super::instruments::note_mark_barrier_disarmed();
        let _ = PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.try_update(
            Ordering::SeqCst,
            Ordering::SeqCst,
            |count| count.checked_sub(1),
        );
    }
    INCREMENTAL_MARK_BARRIER_MINOR_ONLY.with(|cell| cell.set(false));
    // Keep allocate-black aligned with the barrier (see enable). Sweep-phase
    // births need no mark either: both the arena cursor and the malloc sweep
    // are snapshot-bounded at sweep-state construction, so the in-flight
    // sweep can never visit them — while a birth mark they carry would leak
    // into the next cycle as "already traced" (post-snapshot objects are
    // exactly the ones this sweep never visits and never unmarks).
    set_birth_extra_flags(0);
}

/// R-YOUNG-ROOT (GCCONC slice 3, phase 4): the young space is a root region of
/// the snapshot. Called in the snapshot pause of a budgeted full cycle, right
/// after the barrier and the SATB log are armed and before any mutator store
/// (a synchronous full has no mutator window, so no store to cover).
///
/// The inline store gate skips every untenured arena parent, also while a
/// cycle marks, so a store into such a parent logs nothing. That is sound only
/// because their snapshot contents are covered here, once: every object of the
/// young space and every untenured one of the longlived arena has its slots traced
/// one level with the mark's own visitor (heap words shaded and pushed as mark
/// seeds, handle words offered, weak storage discovered, weak slots left
/// weak). The objects themselves are not marked: each stays live only if the
/// mark reaches it, so a full keeps reclaiming young garbage and weak-only
/// young targets. Any object reachable at the snapshot has its last edge in a
/// root (root scan), an old parent (the SATB log) or an untenured parent
/// (shaded here), so nothing a young-parent store drops is owed to the cycle.
pub(super) fn shade_young_root_region(valid_ptrs: &ValidPointerSet) {
    #[cfg(test)]
    if YOUNG_ROOT_REGION_SABOTAGED.with(std::cell::Cell::get) {
        return;
    }
    let mut seeds: Vec<*mut GcHeader> = Vec::new();
    crate::arena::for_each_young_region_header(|header, _| unsafe {
        let flags = (*header).gc_flags;
        // A tenured header in a young block (promoted in place) is outside the
        // cycle like its block (R-YOUNG-OUT): the full never traces it, so only
        // one the full does trace may skip the shade.
        if super::barrier_store::parent_flags_may_need_remembering(flags)
            && crate::arena::classify_heap_generation(header as usize)
                != crate::arena::HeapGeneration::Nursery
        {
            return;
        }
        if flags & GC_FLAG_FORWARDED != 0 {
            let target = forwarding_address(header) as u64;
            incremental_mark_barrier_value_with_valid_ptrs(
                crate::value::POINTER_TAG | target,
                valid_ptrs,
            );
            return;
        }
        super::mark::trace_heap_rewrite_slots::<false>(header, valid_ptrs, &mut seeds);
    });
    for seed in seeds {
        push_mark_seed(seed);
    }
}

#[cfg(test)]
thread_local! {
    /// Sabotage switch for the R-YOUNG-ROOT fixture: the region is not scanned.
    pub(in crate::gc) static YOUNG_ROOT_REGION_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// True when no thread anywhere has an incremental mark barrier installed.
///
/// The same authority `PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT` already
/// gives generated code (see its doc comment): zero proves *this* thread's
/// `INCREMENTAL_MARK_BARRIER_VALID_PTRS` is null, because a thread arming its
/// own barrier increments the count before any store can observe the armed
/// pointer. Non-zero is conservative and falls through to the thread-local
/// read, which then finds its own null and returns.
///
/// `Relaxed` is sufficient here. The counter publishes no accompanying data:
/// it only decides whether to pay for a thread-local read and barrier call.
/// Atomic coherence ensures that a thread which has incremented the counter
/// before installing its own pointer cannot later observe a value preceding
/// that increment; while its pointer remains installed, later counter values
/// also remain non-zero because that thread has not removed its contribution.
/// A zero observed by a thread with a null pointer merely skips a call that
/// would have returned immediately. No acquire/release relationship with
/// `ValidPointerSet` is required because that pointer is thread-local.
///
/// #7469: the point is to skip the *thread-local* read. On Darwin that read is
/// an out-of-line `_tlv_get_addr` call on every heap-pointer store, and it was
/// 91 of the 653 attributed `_tlv_get_addr` samples on `churn.ts` — all of them
/// spent proving a null pointer was still null. This is a relaxed load of a
/// static: `adrp` + `ldr` and a perfectly-predicted branch.
#[inline(always)]
pub fn incremental_mark_barrier_globally_idle() -> bool {
    PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT.load(Ordering::Relaxed) == 0
}

/// Change the live color and the existing allocator permission atomically
/// with respect to this thread's mutator (no allocation/safepoint intervenes).
pub(crate) fn set_birth_extra_flags(flags: u8) {
    GC_BIRTH_EXTRA_FLAGS.with(|cell| cell.set(flags));
    // Layout areas (`PERRY_EXP_LAYAREA`): a chunk carved before the color change is below TAMS.
    crate::arena::layarea::retire_all();
    crate::arena::refresh_inline_allocation_limit();
}

/// Allocate-black birth flags for all allocations — see
/// `GC_BIRTH_EXTRA_FLAGS`.
#[inline(always)]
pub fn gc_birth_extra_flags() -> u8 {
    hot_birth_extra_flags().get()
}

/// A birth while a cycle marks (GCCONC slice 3). It is not traced: under the
/// snapshot rule every value it can hold was reachable at the snapshot or born
/// after it. An arena birth at or above its block's TAMS is live with no bit;
/// one below (a hole, a block the inline bump never entered) takes its bit. A
/// malloc birth keeps the header colour its allocator wrote. GC leaf.
#[inline]
pub(crate) fn gc_note_cycle_birth(header: *mut GcHeader) {
    gc_note_cycle_birth_of(header, hot_birth_extra_flags().get());
}

/// [`gc_note_cycle_birth`] for a birth that already read the live birth
/// colour `birth_flags` (`gc_birth_extra_flags`) into its header image: the
/// same byte decides, in line, whether a cycle marks; only a birth during a
/// cycle calls out.
#[inline(always)]
pub(crate) fn gc_note_cycle_birth_of(header: *mut GcHeader, birth_flags: u8) {
    if birth_flags & GC_FLAG_MARKED != 0 {
        gc_cycle_birth_to_block_bits(header);
    }
}

/// The marking half of [`gc_note_cycle_birth`]: an arena birth's colour moves
/// from its header to its block's mark bits. No seed: the snapshot rule needs
/// no trace of a birth.
#[cold]
#[inline(never)]
fn gc_cycle_birth_to_block_bits(header: *mut GcHeader) {
    unsafe {
        let flags = (*header).gc_flags;
        if flags & GC_FLAG_ARENA != 0 {
            (*header).gc_flags = flags & !GC_FLAG_MARKED;
            // A cell born while the full collection
            // runs (a finalize hook, a weak pass) takes its mark on its page;
            // the page pass then keeps it as an old cell. Without the mark the
            // pass would free it. Outside a collection the colour is dropped.
            if crate::pheap::collecting() {
                crate::pheap::set_mark(header as *mut u8);
            }
        }
    }
}

crate::perry_thread_local! {
    /// R-BASELINE-MARKED (TRIGFULL1): old bytes born below TAMS (taking a mark
    /// bit) since the open full's snapshot. Reset when a full begins
    /// (`take_cycle_old_bit_birth_bytes`), read once at its publish.
    static CYCLE_OLD_BIT_BIRTH_BYTES: Cell<usize> = const { Cell::new(0) };
}

/// Add `bytes` of old births that took a mark bit as one run (a copying
/// minor's promoted copies inside an open full, `copying::OpenFullScan`).
pub(in crate::gc) fn note_cycle_old_bit_birth_bytes(bytes: usize) {
    CYCLE_OLD_BIT_BIRTH_BYTES.with(|c| c.set(c.get().saturating_add(bytes)));
}

/// Read and reset the old bit-birth count (`gc_note_cycle_birth`).
pub(in crate::gc) fn take_cycle_old_bit_birth_bytes() -> usize {
    CYCLE_OLD_BIT_BIRTH_BYTES.with(|c| c.replace(0))
}

/// Is an incremental mark cycle in progress **on this thread**, or is this
/// thread currently birthing objects black?
///
/// #7888 uses this to refuse the untraced promotion path. An allocate-black
/// birth puts `GC_FLAG_MARKED` on a NURSERY object, and a cycle that neither
/// reads nor clears marks would carry that bit into old-gen, where a stale
/// mark reads as "live" to the next full sweep. The untraced path makes no
/// liveness claim, so it must not be running while anything else is making one
/// through the mark bit.
///
/// ★ #7946: **this thread's**, not "anywhere". `!incremental_mark_barrier_globally_idle()`
/// is the deliberately-conservative cross-thread approximation
/// [`PERRY_INCREMENTAL_MARK_BARRIER_ACTIVE_COUNT`] exists to give the write
/// barrier's fast path — where a false positive costs one call that returns.
/// Here a false positive costs a *policy decision*, and it is unfounded:
/// arenas are per-thread, `hot_birth_extra_flags` is per-thread, and only the
/// thread holding the barrier's `valid_ptrs` pointer can shade anything, so
/// another agent's cycle cannot put a mark on this thread's nursery. Single
/// threaded the two are identical ([`incremental_mark_barrier_active`]
/// short-circuits on the same global load); with `perry/thread` agents the global
/// form would let one agent's cycle disable another's promotion policy outright.
#[inline]
pub(super) fn incremental_mark_in_progress_on_this_thread() -> bool {
    incremental_mark_barrier_active() || gc_birth_extra_flags() != 0
}

#[inline]
pub(super) fn incremental_mark_barrier_active() -> bool {
    if incremental_mark_barrier_globally_idle() {
        return false;
    }
    !hot_incremental_mark_valid_ptrs().get().is_null()
}

#[inline]
/// The address an incremental-mark barrier must shade for a stored word,
/// NaN-boxed or bare.
///
/// Shares [`decode_root_word`] with the mark and rewrite paths (#6910): a
/// word form the barrier shades but root marking skips (or vice versa) is
/// exactly the kind of drift that module exists to prevent.
pub(super) fn heap_word_candidate_addr(bits: u64) -> Option<usize> {
    decode_root_word(bits).map(RootWord::addr)
}

/// The gate [`plausible_arena_user_ptr_header`] and
/// [`plausible_forwarded_arena_stub`] share, evaluated once for a header that
/// is not null: alignment, a known `obj_type`, a size in range and
/// `GC_FLAG_ARENA`. `Some(flags)` when it holds; the two tests differ only in
/// what they ask of `GC_FLAG_FORWARDED` in those flags.
#[inline(always)]
pub(super) unsafe fn plausible_arena_header_flags(header: *mut GcHeader) -> Option<u8> {
    if !(header as usize).is_multiple_of(std::mem::align_of::<GcHeader>()) {
        return None;
    }
    let obj_type = (*header).obj_type;
    let size = (*header).size as usize;
    let flags = (*header).gc_flags;
    if gc_type_info(obj_type).is_none()
        || size < GC_HEADER_SIZE
        || size as u64 > (1u64 << 34)
        || flags & GC_FLAG_ARENA == 0
    {
        None
    } else {
        Some(flags)
    }
}

#[inline]
pub(super) unsafe fn plausible_arena_user_ptr_header(
    header: *mut GcHeader,
) -> Option<*mut GcHeader> {
    if header.is_null() {
        return None;
    }
    if !(header as usize).is_multiple_of(std::mem::align_of::<GcHeader>()) {
        return None;
    }
    let obj_type = (*header).obj_type;
    let size = (*header).size as usize;
    if gc_type_info(obj_type).is_none()
        || size < GC_HEADER_SIZE
        || size as u64 > (1u64 << 34)
        || (*header).gc_flags & GC_FLAG_ARENA == 0
        || (*header).gc_flags & GC_FLAG_FORWARDED != 0
    {
        None
    } else {
        Some(header)
    }
}

/// A plausible ARENA object whose header carries `GC_FLAG_FORWARDED` — i.e. an
/// array-growth forwarding stub (#6228: growth installs a PERMANENT stub at the
/// pre-grow address, and a live slot can keep pointing directly at it because
/// references are never rewritten).
///
/// This is [`plausible_arena_user_ptr_header`] with the FORWARDED test
/// inverted: same alignment / `obj_type` / size / `GC_FLAG_ARENA` gate, but the
/// header MUST be forwarded. `GC_FLAG_ARENA` is what separates a genuine stub
/// from an off-heap region whose bytes coincidentally set FORWARDED (#8040) —
/// the census (`ValidPointerSetBuilder::record_arena_header`) admits exactly
/// these real arena allocations, so the classifier must too (#9717). The
/// forwarding TARGET is deliberately NOT validated here: the caller follows it
/// through `trace_one_worklist_header`, which re-checks membership before
/// marking it, so a garbage target simply stops the walk.
#[inline]
pub(super) unsafe fn plausible_forwarded_arena_stub(
    header: *mut GcHeader,
) -> Option<*mut GcHeader> {
    if header.is_null() {
        return None;
    }
    if !(header as usize).is_multiple_of(std::mem::align_of::<GcHeader>()) {
        return None;
    }
    let obj_type = (*header).obj_type;
    let size = (*header).size as usize;
    if gc_type_info(obj_type).is_none()
        || size < GC_HEADER_SIZE
        || size as u64 > (1u64 << 34)
        || (*header).gc_flags & GC_FLAG_ARENA == 0
        || (*header).gc_flags & GC_FLAG_FORWARDED == 0
    {
        None
    } else {
        Some(header)
    }
}

pub(super) fn current_heap_header_for_user_ptr(
    user_ptr: usize,
    valid_ptrs: Option<&ValidPointerSet>,
) -> Option<*mut GcHeader> {
    if user_ptr < GC_HEADER_SIZE + 0x1000 {
        return None;
    }
    if valid_ptrs.is_some_and(|ptrs| ptrs.contains(&user_ptr)) {
        return Some(unsafe { header_from_user_ptr(user_ptr as *const u8) });
    }

    match crate::arena::classify_heap_generation(user_ptr) {
        crate::arena::HeapGeneration::Unknown => {
            let header = unsafe { header_from_user_ptr(user_ptr as *const u8) };
            gc_malloc_header_is_tracked(header).then_some(header)
        }
        _ => unsafe {
            plausible_arena_user_ptr_header(header_from_user_ptr(user_ptr as *const u8))
        },
    }
}

pub(super) fn current_heap_header_for_heap_word(
    bits: u64,
    valid_ptrs: Option<&ValidPointerSet>,
) -> Option<(usize, *mut GcHeader)> {
    let addr = heap_word_candidate_addr(bits)?;
    let header = current_heap_header_for_user_ptr(addr, valid_ptrs)?;
    Some((addr, header))
}

fn incremental_mark_barrier_value_with_valid_ptrs(
    value_bits: u64,
    valid_ptrs: &ValidPointerSet,
) -> bool {
    if crate::gc::full_trace::handle_trace_active()
        && crate::gc::full_trace::observe_handle(value_bits, valid_ptrs)
    {
        return false;
    }
    let Some((addr, header)) = current_heap_header_for_heap_word(value_bits, Some(valid_ptrs))
    else {
        return false;
    };
    // Minor cycles shade only nursery children (see the
    // INCREMENTAL_MARK_BARRIER_MINOR_ONLY doc: stray old-gen marks survive a
    // minor's sweep and poison the next full cycle's trace).
    if hot_incremental_mark_minor_only().get() && !crate::arena::pointer_in_nursery(addr) {
        return false;
    }
    unsafe {
        let flags = crate::gc::mark_state::flags(header);
        if flags & (GC_FLAG_MARKED | GC_FLAG_FORWARDED) != 0
            || crate::gc::pin::pinned_counts_as_marked(flags)
        {
            return false;
        }
        crate::gc::mark_state::set_marked(header);
        push_mark_seed(header);
    }
    true
}

#[inline(always)]
pub(super) fn incremental_mark_barrier_value(value_bits: u64) -> bool {
    // #7469: the overwhelmingly common case is "no cycle anywhere", and
    // proving it must not cost a thread-local resolution — this runs on every
    // heap-pointer store in compiled code. Inlined into every entry point so
    // that proof is one static load and a branch there, not a call.
    if incremental_mark_barrier_globally_idle() {
        return false;
    }
    incremental_mark_barrier_value_active(value_bits)
}

/// [`incremental_mark_barrier_value`] once a cycle is known to be active.
#[inline(never)]
fn incremental_mark_barrier_value_active(value_bits: u64) -> bool {
    let ptr = hot_incremental_mark_valid_ptrs().get();
    if ptr.is_null() {
        return false;
    }
    let valid_ptrs = unsafe { &*ptr };
    incremental_mark_barrier_value_with_valid_ptrs(value_bits, valid_ptrs)
}

/// Weak-to-strong READ barrier (#7900): shade a value word that a weak slot is
/// about to hand the mutator as a strong reference.
///
/// This is the same shade-and-seed the store barrier performs, exposed to
/// `crate::weakref` because the *read* side of a weak edge is the one
/// white-to-strong transition neither the store barrier nor allocate-black
/// birth accounting can observe — and budgeted cycles keep opening mutator
/// windows AFTER `FinalRootRemark`, i.e. after the last root observation that
/// could otherwise have discovered the new reference. See
/// `crate::weakref::read_barrier` for the full argument.
///
/// Returns `true` when a previously-white object was marked.
#[inline]
pub(crate) fn gc_weak_read_shade(value_bits: u64) -> bool {
    // cmark: a weak slot is no edge of the snapshot, so its target can be
    // white while the full marker runs, and no collection's barrier is up
    // between the young collections of that cycle. The read hands the marker
    // the value, as a store that dropped it would.
    if crate::pheap::cmark::weak_read(value_bits) {
        satb::satb_log_value(value_bits);
    }
    incremental_mark_barrier_value(value_bits)
}

#[cfg(test)]
pub(super) fn drain_incremental_mark_barrier_seeds(valid_ptrs: &ValidPointerSet) {
    loop {
        let mut worklist = take_mark_seeds();
        if worklist.is_empty() {
            return;
        }
        drain_trace_worklist::<{ cfg!(test) }>(&mut worklist, valid_ptrs);
    }
}

crate::cteval!(static);
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_write_barriers_emitted(active: u32) {
    if active != 0 {
        GENERATED_WRITE_BARRIERS_EMITTED.fetch_add(1, Ordering::AcqRel);
    } else {
        let _ = GENERATED_WRITE_BARRIERS_EMITTED.try_update(
            Ordering::AcqRel,
            Ordering::Acquire,
            |count| count.checked_sub(1),
        );
    }
}

/// The entry of a module compiled without write barriers calls this before any
/// of its stores. Those stores record no old-to-young edge, so no young
/// collection may run from here on, also not in a host whose own code has
/// barriers.
#[unsafe(no_mangle)]
pub extern "C" fn js_gc_write_barriers_omitted() {
    GENERATED_WRITE_BARRIERS_OMITTED.store(true, Ordering::Release);
}

#[inline]
pub(super) fn generated_write_barriers_emitted() -> bool {
    GENERATED_WRITE_BARRIERS_EMITTED.load(Ordering::Acquire) > 0
}

pub(crate) fn write_barriers_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&CACHED, || {
        super::env_default_on_enabled("PERRY_WRITE_BARRIERS")
    })
}

/// Has a module compiled without write barriers been entered?
#[inline]
pub(super) fn generated_write_barriers_omitted() -> bool {
    GENERATED_WRITE_BARRIERS_OMITTED.load(Ordering::Acquire)
}

#[inline]
pub(super) fn bump_write_barrier_trace_counter(counter: BarrierTraceCounter) {
    if !gc_trace_enabled() {
        return;
    }
    WRITE_BARRIER_TRACE_COUNTERS.with(|cell| {
        let mut counters = cell.get();
        match counter {
            BarrierTraceCounter::Calls => counters.calls += 1,
            BarrierTraceCounter::NonPointerParentSkips => counters.non_pointer_parent_skips += 1,
            BarrierTraceCounter::NonPointerChildSkips => counters.non_pointer_child_skips += 1,
            BarrierTraceCounter::ParentNotOldSkips => counters.parent_not_old_skips += 1,
            BarrierTraceCounter::ChildNotYoungSkips => counters.child_not_young_skips += 1,
            BarrierTraceCounter::OldToYoungSlowHits => counters.old_to_young_slow_hits += 1,
            BarrierTraceCounter::RememberedSetInsertAttempts => {
                counters.remembered_set_insert_attempts += 1;
            }
            BarrierTraceCounter::NewInserts => counters.new_inserts += 1,
            BarrierTraceCounter::DirtyPageMarkAttempts => counters.dirty_page_mark_attempts += 1,
            BarrierTraceCounter::NewDirtyPages => counters.new_dirty_pages += 1,
            BarrierTraceCounter::ConservativeParentSpanMarks => {
                counters.conservative_parent_span_marks += 1;
            }
            BarrierTraceCounter::UnarmedSkips => counters.unarmed_skips += 1,
        }
        cell.set(counters);
    });
}

pub(super) fn take_write_barrier_trace_counters() -> BarrierTraceCounters {
    WRITE_BARRIER_TRACE_COUNTERS.with(|cell| {
        let counters = cell.get();
        cell.set(BarrierTraceCounters::zero());
        counters
    })
}

/// Gen-GC Phase C4b: walk the current arena+malloc marked set and
/// record every header address as conservatively pinned. Returns the
/// count/bytes inserted by this stack-scan snapshot only; later
/// legacy copy-only scanner pins share CONS_PINNED for evacuation
/// safety but are reported separately in GC trace output. Called
/// after `mark_stack_roots` (the conservative scan) and before
/// mutable roots, registered scanners, and RS scan — so only the
/// conservative-scan results are captured. Subsequently-marked
/// objects from rewriteable precise sources stay out of CONS_PINNED,
/// and copy-only scanner roots are pinned directly by their callback
/// path when evacuation is enabled.
///
/// Called only from the minor-GC path. The full GC path
#[unsafe(no_mangle)]
pub extern "C" fn js_write_barrier(parent: u64, child: u64) {
    js_write_barrier_slot(parent, 0, child);
}

/// [`write_barrier_slot_inner`] for a caller that already holds the parent as
/// a plain GC user pointer — see [`write_barrier_decoded_parent`] for why the
/// `u64` round-trip is worth avoiding (#7187).
pub(super) fn write_barrier_slot_decoded(
    parent_addr: usize,
    slot_addr: usize,
    child: u64,
    external_slot: bool,
) {
    let Some(child_addr) = barrier_child_prologue(child) else {
        return;
    };
    if !barrier_remembering_active() {
        return;
    }
    // The NaN-box round-trip this replaces was also FILTERING, not just
    // decoding, and dropping the filter is a segfault rather than a wrong
    // answer: `barrier_parent_needs_remembering` reaches
    // `malloc_gc_parent_addr`, which dereferences. Two filters were in play
    // and both are reproduced here, explicitly:
    //
    //   * bare-`u64` callers (`runtime_write_barrier_slot`) took
    //     `decode_heap_addr`'s raw-pointer arm: 48-bit, above `0x10000`,
    //     8-aligned, then an arena classification.
    //   * NaN-boxing callers (`runtime_write_barrier_external_slot`) were
    //     filtered by ACCIDENT — a parent address with high bits set ORs into
    //     something that is no longer `POINTER_TAG`, so `decode_heap_addr`
    //     returned 0. `closure/dynamic_props.rs` parks props under
    //     non-address owner keys and relies on this (its unit test uses
    //     `0xC10C_AB1E_0000_1803`).
    //
    // [`barrier_parent_addr_is_dereferenceable`] subsumes both. A real GC user
    // pointer — arena block or malloc — satisfies every clause, so no genuine
    // old→young edge is filtered here.
    if !barrier_parent_addr_is_dereferenceable(parent_addr) {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerParentSkips);
        return;
    }
    let external_slot = external_slot || child_may_name_pointer_field(child);
    write_barrier_decoded_parent(parent_addr, slot_addr, child_addr, external_slot);
}

/// May the barrier treat `parent_addr` as a GC user pointer — classify it and,
/// on the external-slot path, read its `GcHeader`?
///
/// The canonical magnitude predicate plus the 8-alignment that
/// `decode_heap_addr`'s raw-pointer arm checked and `addr_class` does not: a
/// misaligned `GcHeader` read is UB before it is a wrong answer.
///
/// This is a *plausibility* test, not a validity test. Its contract is the one
/// [`crate::value::addr_class::try_read_gc_header`] documents — an aligned,
/// in-range, but stale or unmapped address is still dereferenced, and the
/// `obj_type` / registry checks layered above are what catch reuse.
#[inline]
pub(super) fn barrier_parent_addr_is_dereferenceable(parent_addr: usize) -> bool {
    crate::value::addr_class::is_plausible_heap_addr(parent_addr) && parent_addr.is_multiple_of(8)
}

/// The store of `child_addr` into the in-body slot `slot_addr` of the owned
/// old arena parent `parent_addr`, whose block bitmap is `bits`. A slot whose
/// bit is already set owes the remembered set nothing more: the next minor
/// visits it and keeps or drops the bit by what it names then. The escape
/// probe runs first, as before every barrier exit.
#[inline(always)]
pub(in crate::gc) fn old_arena_parent_store(
    bits: crate::arena::RememberedBits,
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
) {
    if unsafe { bits.is_recorded(slot_addr) } {
        return;
    }
    old_arena_slot_unrecorded(
        parent_addr,
        slot_addr,
        child_addr,
        bits.base(),
        bits.words(),
        bits.rs(),
    );
}

/// [`old_arena_parent_store`] for a slot without its bit: only a child the
/// minor must keep sets it. The bitmap comes as its three words in registers
/// (a by-reference struct would make the hit path spill it to the stack).
///
/// Its body is the insert itself, a leaf like the hit test: an old or
/// longlived child returns, a nursery child stored into a slot that takes a
/// bit sets it. A malloc candidate child (the registry lookup), the owner
/// form, the trace counters and the evacuation verifier's page note take
/// [`old_arena_slot_unrecorded_general`].
#[inline(never)]
pub(in crate::gc) fn old_arena_slot_unrecorded(
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
    base: usize,
    words: usize,
    rs: *mut u64,
) {
    if !super::policy::gc_trace_known_off() {
        return old_arena_slot_unrecorded_general(
            parent_addr,
            slot_addr,
            child_addr,
            base,
            words,
            rs,
        );
    }
    match crate::arena::classify_heap_generation(child_addr) {
        crate::arena::HeapGeneration::Nursery => {}
        crate::arena::HeapGeneration::Old | crate::arena::HeapGeneration::Longlived => return,
        crate::arena::HeapGeneration::Unknown => {
            return old_arena_slot_unrecorded_general(
                parent_addr,
                slot_addr,
                child_addr,
                base,
                words,
                rs,
            );
        }
    }
    let header = (parent_addr - GC_HEADER_SIZE) as *mut GcHeader;
    #[cfg(test)]
    let sabotaged = crate::arena::sabotage::skipping(crate::arena::sabotage::BARRIER);
    #[cfg(not(test))]
    let sabotaged = false;
    // `slot_takes_remembered_bit` without its weak-holder slot lookup (a
    // call): a weak holder parent takes the general path, which asks it.
    let start = header as usize;
    let in_body = slot_addr >= start + GC_HEADER_SIZE
        && slot_addr < start + unsafe { (*header).size } as usize;
    if slot_addr == 0 || sabotaged || unsafe { crate::weakref::is_weak_holder_header(header) } {
        return old_arena_slot_unrecorded_general(
            parent_addr,
            slot_addr,
            child_addr,
            base,
            words,
            rs,
        );
    }
    if !in_body || !unsafe { parent_type_takes_remembered_bits(header) } {
        // `remember_old_arena_slot`'s owner form, the child already classified.
        remember_old_to_young_external_slot(parent_addr, slot_addr);
        return;
    }
    // SAFETY: the parts of the `RememberedBits` the hit test just used.
    let bits = unsafe { crate::arena::RememberedBits::from_parts(base, words, rs) };
    if unsafe { bits.set(slot_addr) } && !ever_dirty_tracking_known_off() {
        ever_dirty_note(crate::arena::generation_page_for_addr(slot_addr));
    }
}

/// [`old_arena_slot_unrecorded`] for an array element slot
/// (`js_write_barrier_slot_array_element`): the parent is an old `GC_TYPE_ARRAY` and
/// the slot an inline element, an in-body strong word of a hook-free parent
/// that is never a weak holder, so the parent questions of the general insert
/// have their answer by type. The hit test already sent a traced store to
/// the general path. What is left is the child's generation and the bit.
#[inline(never)]
pub(in crate::gc) fn old_arena_array_slot_unrecorded(
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
    base: usize,
    words: usize,
    rs: *mut u64,
) {
    match crate::arena::classify_heap_generation(child_addr) {
        crate::arena::HeapGeneration::Nursery => {}
        crate::arena::HeapGeneration::Old | crate::arena::HeapGeneration::Longlived => return,
        crate::arena::HeapGeneration::Unknown => {
            return old_arena_slot_unrecorded_general(
                parent_addr,
                slot_addr,
                child_addr,
                base,
                words,
                rs,
            );
        }
    }
    #[cfg(test)]
    {
        let header = (parent_addr - GC_HEADER_SIZE) as *mut GcHeader;
        assert!(
            unsafe {
                crate::gc_type_is_array!((*header).obj_type)
                    && slot_takes_remembered_bit(header, slot_addr)
            },
            "js_write_barrier_slot_array_element: slot {slot_addr:#x} is not an element of the array {parent_addr:#x}"
        );
        if crate::arena::sabotage::skipping(crate::arena::sabotage::BARRIER) {
            return;
        }
    }
    // SAFETY: the parts of the `RememberedBits` the hit test just used.
    let bits = unsafe { crate::arena::RememberedBits::from_parts(base, words, rs) };
    if unsafe { bits.set(slot_addr) } && !ever_dirty_tracking_known_off() {
        ever_dirty_note(crate::arena::generation_page_for_addr(slot_addr));
    }
}

/// [`old_arena_slot_unrecorded`] outside its insert: the full classification
/// of the child, the owner form and the trace counters. Cold and out of line.
#[cold]
#[inline(never)]
fn old_arena_slot_unrecorded_general(
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
    base: usize,
    words: usize,
    rs: *mut u64,
) {
    // SAFETY: the parts of the `RememberedBits` the hit test just used.
    let bits = unsafe { crate::arena::RememberedBits::from_parts(base, words, rs) };
    if !remembered_child_needs_tracking(child_addr) {
        bump_write_barrier_trace_counter(BarrierTraceCounter::ChildNotYoungSkips);
        return;
    }
    bump_write_barrier_trace_counter(BarrierTraceCounter::OldToYoungSlowHits);
    if remember_old_arena_slot(bits, parent_addr, slot_addr) {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NewInserts);
    }
}

/// The store of `child_addr` into the slot `slot_addr` of a page-heap parent,
/// answered from the two headers: only an old parent owes a record, only for a
/// young child, and once per parent (large run: once per page). False: the
/// parent or the child lies outside this thread's page heap, or the store is
/// one the general path counts, and nothing was done.
///
/// A header with TENURED is old now or after the running collection
/// (`pheap::set_mark`). A child address that is no cell start names no edge,
/// so either answer serves it.
#[inline(always)]
pub(in crate::gc) fn paged_parent_store(
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
) -> bool {
    let probe = crate::arena::PagedProbe::read();
    let parent = parent_addr.wrapping_sub(GC_HEADER_SIZE);
    if probe.paged_base(parent).is_none() || slot_addr == 0 || !super::policy::gc_trace_known_off()
    {
        return false;
    }
    #[cfg(test)]
    if crate::arena::sabotage::skipping(crate::arena::sabotage::BARRIER) {
        return false;
    }
    crate::pheap::check_barrier_parent(parent);
    let flags = unsafe { (*(parent as *const GcHeader)).gc_flags };
    if flags & GC_FLAG_ARENA == 0 {
        return false;
    }
    if flags & GC_FLAG_TENURED == 0 || crate::pheap::reads_slot(parent as *mut u8, slot_addr) {
        return true;
    }
    let child = child_addr.wrapping_sub(GC_HEADER_SIZE);
    if probe.paged_base(child).is_none() {
        return false;
    }
    if unsafe { (*(child as *const GcHeader)).gc_flags } & GC_FLAG_TENURED == 0
        && !crate::pheap::collection_off()
    {
        crate::pheap::remember(parent as *mut u8, slot_addr);
    }
    true
}

/// The remembered-set half of the barrier, entered with the parent address
/// **already decoded**.
///
/// #7187: every Rust-side barrier caller holds the parent as a plain `usize` GC user
/// pointer, so it enters here rather than [`write_barrier_slot_inner`], which would
/// re-encode the address as a bare `u64` for [`decode_heap_addr`] to re-derive, paying a
/// full `classify_heap_generation` immediately before [`barrier_parent_needs_remembering`]
/// classifies the same address again.
///
/// A malloc-GC parent classifies `Unknown` and reaches [`barrier_remembering_parent`],
/// which remembers its young edges in the external form whatever `external_slot` the caller
/// passed — a malloc parent owes the remembered set the same entries an old one does
/// (see [`RememberingParent`]).
///
/// Callers must pass a real GC user pointer. `decode_heap_addr`'s shape
/// pre-filter (48-bit, above the handle band, 8-aligned) is not applied
/// here, because the Rust callers derive `parent_addr` from a live
/// `*mut ArrayHeader` / `*mut ObjectHeader` / … rather than from JS value
/// bits.
#[inline(never)]
pub(super) fn write_barrier_decoded_parent(
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
    external_slot: bool,
) {
    // Old → young check. Runtime-owned malloc GC objects are outside the
    // nursery and owe the remembered set exactly what an old parent owes,
    // always in the external `(page, owner)` form (`RememberingParent`).
    // An old arena parent's in-body slot is recorded as one bit, reached from
    // the parent's own block descriptor (`arena::remembered_slots`). A slot
    // whose bit is already set (a repeated store into one old slot) answers
    // from the bit alone, before the child's classification.
    if !external_slot {
        if paged_parent_store(parent_addr, slot_addr, child_addr) {
            return;
        }
        if let Some(bits) = crate::arena::remembered_bits_for_old(parent_addr) {
            old_arena_parent_store(bits, parent_addr, slot_addr, child_addr);
            return;
        }
    }
    write_barrier_parent_without_bits(parent_addr, slot_addr, child_addr, external_slot);
}

/// [`write_barrier_decoded_parent`] for a parent that has no remembered
/// bitmap of this thread's (or a slot that takes the owner form): young,
/// malloc, image, foreign, or old without block metadata.
#[inline(never)]
pub(super) fn write_barrier_parent_without_bits(
    parent_addr: usize,
    slot_addr: usize,
    child_addr: usize,
    external_slot: bool,
) {
    let Some(parent_kind) = barrier_remembering_parent(parent_addr) else {
        bump_write_barrier_trace_counter(BarrierTraceCounter::ParentNotOldSkips);
        return;
    };
    if parent_kind == RememberingParent::Image {
        // Any collectable child, not only a young one (`gc::image_cells`).
        if super::image_cells::remember_image_parent(parent_addr, child_addr) {
            bump_write_barrier_trace_counter(BarrierTraceCounter::NewInserts);
        }
        return;
    }
    if !remembered_child_needs_tracking(child_addr) {
        bump_write_barrier_trace_counter(BarrierTraceCounter::ChildNotYoungSkips);
        return;
    }

    bump_write_barrier_trace_counter(BarrierTraceCounter::OldToYoungSlowHits);
    bump_write_barrier_trace_counter(BarrierTraceCounter::RememberedSetInsertAttempts);
    let inserted = if external_slot || parent_kind == RememberingParent::Malloc {
        remember_old_to_young_external_slot(parent_addr, slot_addr)
    } else {
        remember_old_to_young_slot(parent_addr, slot_addr)
    };
    if inserted {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NewInserts);
    }
}

/// Re-establish the old→young remembered-set invariant over a contiguous run
/// of `count` slots belonging to the single old-gen parent `parent_addr`.
///
/// This is the array-growth barrier replay (`replay_array_growth_write_barriers`)
/// and it is the one barrier caller that is a LOOP over one parent, so three
/// things the per-store entry point must re-derive every call are loop
/// invariants here:
///
/// * the incremental-shading decision (one static probe, hoisted into a
///   separate pass so the common "no cycle anywhere" case pays nothing per
///   slot),
/// * `barrier_parent_addr_is_dereferenceable` + `barrier_parent_needs_remembering`,
///   which is a page-map classification of the same address `count` times,
/// * and — the big one — the remembered set is PAGE granular, so once a page
///   has been dirtied the remaining ~511 slots on it can be skipped outright.
///   The invariant they would each re-assert ("this slot's page is dirty") is
///   already true.
///
/// Measured motivation: `gc-handoff/bench/retain.ts` grows one array to 3 M
/// elements, so the geometric growth replays ~6 M barriers, and the replay was
/// 2.6× the cost of the `memcpy` it follows (11% of the whole program in a
/// symbolicated profile).
///
/// The skip costs trace-counter fidelity: `calls` / `child_not_young_skips` /
/// `old_to_young_slow_hits` no longer count the slots this proves redundant.
/// That is a diagnostic, not a semantic — the remembered set built is the same
/// set of pages.
pub(super) fn replay_old_parent_slot_range(parent_addr: usize, slots: *mut u64, count: usize) {
    if slots.is_null() || count == 0 {
        return;
    }
    if !write_barriers_enabled() || !barrier_remembering_active() {
        return;
    }
    if !barrier_parent_addr_is_dereferenceable(parent_addr) {
        bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerParentSkips);
        return;
    }
    let Some(parent_kind) = barrier_remembering_parent(parent_addr) else {
        bump_write_barrier_trace_counter(BarrierTraceCounter::ParentNotOldSkips);
        return;
    };
    if parent_kind == RememberingParent::Image {
        for i in 0..count {
            let child_addr = decode_heap_addr(unsafe { *slots.add(i) });
            if child_addr != 0 && super::image_cells::remember_image_parent(parent_addr, child_addr)
            {
                bump_write_barrier_trace_counter(BarrierTraceCounter::NewInserts);
                break;
            }
        }
        return;
    }
    if replay_paged_parent(parent_addr, slots as usize, count) {
        return;
    }
    // The remembered set is slot precise: recorded runs are read a bitmap word
    // at a time, every other element is tested on its own.
    let bits = (parent_kind == RememberingParent::Old)
        .then(|| crate::arena::remembered_bits_for_old(parent_addr))
        .flatten();
    let mut i = 0;
    while i < count {
        let slot_addr = slots as usize + i * std::mem::size_of::<u64>();
        // A run of words whose bits are already set (a move inside one old
        // array) owes nothing but each value's escape probe: one bitmap word
        // answers up to 64 of them.
        if let Some(bits) = bits {
            let run = unsafe { bits.recorded_run(slot_addr, count - i) };
            if run != 0 {
                i += run;
                continue;
            }
        }
        i += 1;
        let child = unsafe { *(slot_addr as *const u64) };

        let child_addr = decode_heap_addr(child);
        bump_write_barrier_trace_counter(BarrierTraceCounter::Calls);
        if child_addr == 0 {
            bump_write_barrier_trace_counter(BarrierTraceCounter::NonPointerChildSkips);
            continue;
        }
        if !remembered_child_needs_tracking(child_addr) {
            bump_write_barrier_trace_counter(BarrierTraceCounter::ChildNotYoungSkips);
            continue;
        }
        bump_write_barrier_trace_counter(BarrierTraceCounter::OldToYoungSlowHits);
        bump_write_barrier_trace_counter(BarrierTraceCounter::RememberedSetInsertAttempts);
        #[cfg(test)]
        if crate::arena::sabotage::skipping(crate::arena::sabotage::REPLAY) {
            continue;
        }
        let inserted = match bits {
            Some(bits) => remember_old_arena_slot(bits, parent_addr, slot_addr),
            None if parent_kind == RememberingParent::Malloc => {
                remember_old_to_young_external_slot(parent_addr, slot_addr)
            }
            None => remember_old_to_young_slot(parent_addr, slot_addr),
        };
        if inserted {
            bump_write_barrier_trace_counter(BarrierTraceCounter::NewInserts);
        }
    }
}

/// [`replay_old_parent_slot_range`] for an old page-heap parent. Its record is
/// one per page of a large run and one per small cell, so after a young child,
/// or on a page that has its record, the walk goes on at the next page, and a
/// small parent is done. False: not such a parent, or the replay is counted.
fn replay_paged_parent(parent_addr: usize, slots: usize, count: usize) -> bool {
    let probe = crate::arena::PagedProbe::read();
    let header = parent_addr - GC_HEADER_SIZE;
    if probe.paged_base(header).is_none()
        || unsafe { (*(header as *const GcHeader)).gc_flags } & GC_FLAG_ARENA == 0
        || !super::policy::gc_trace_known_off()
    {
        return false;
    }
    if crate::pheap::collection_off() {
        return true;
    }
    #[cfg(test)]
    if crate::arena::sabotage::skipping(crate::arena::sabotage::REPLAY) {
        return true;
    }
    let parent = header as *mut u8;
    let end = slots + count * std::mem::size_of::<u64>();
    let large = crate::pheap::is_large_cell(parent);
    let mut slot = slots;
    while slot < end {
        let next_page = (slot & !(crate::pheap::PAGE - 1)) + crate::pheap::PAGE;
        let stop = if large { next_page.min(end) } else { end };
        if crate::pheap::reads_slot(parent, slot) {
            slot = stop;
            continue;
        }
        while slot < stop {
            let child = decode_heap_addr(unsafe { *(slot as *const u64) });
            let young = child != 0
                && if probe
                    .paged_base(child.wrapping_sub(GC_HEADER_SIZE))
                    .is_some()
                {
                    let flags =
                        unsafe { (*((child - GC_HEADER_SIZE) as *const GcHeader)).gc_flags };
                    flags & GC_FLAG_TENURED == 0
                } else {
                    remembered_child_needs_tracking(child)
                };
            if young {
                crate::pheap::remember(parent, slot);
                break;
            }
            slot += std::mem::size_of::<u64>();
        }
        #[cfg(test)]
        if slot < stop && crate::arena::sabotage::skipping(crate::arena::sabotage::REPLAY_PAGES) {
            break;
        }
        slot = stop;
    }
    true
}

/// Carry an old-gen object's remembered slots across a verbatim relocation.
///
/// `js_array_grow` allocates a new backing store and `memcpy`s the old one into
/// it at offset 0, then has to re-establish the remembered set at the new
/// address. The copy preserves every value at its byte offset, so a recorded
/// source word maps to the destination word at the same offset: the bits are
/// copied (O(bytes / 512) words plus one step per set bit), not re-derived from
/// the values.
///
/// Returns `false` when an incremental cycle requires the copied values to be
/// shaded, or the source has no bits to donate (it is not old: a young parent's
/// children are found by the trace, so its empty bitmap proves nothing), or the
/// destination parent records its slots in the owner form. The caller then
/// re-derives from the values.
pub(crate) fn relocate_copied_old_object_remembered_slots(
    new_parent_addr: usize,
    old_base: usize,
    new_base: usize,
    copied_bytes: usize,
) -> bool {
    if !incremental_mark_barrier_globally_idle() {
        return false;
    }
    relocate_old_object_remembered_slots(new_parent_addr, old_base, new_base, copied_bytes)
}

/// Move remembered bits for a no-safepoint slot move within one parent (shift,
/// unshift, splice, copyWithin). The parent-child edge set survives unchanged,
/// so incremental marking owes no survivor shading; callers separately barrier
/// genuinely inserted values.
pub(crate) fn relocate_moved_old_object_remembered_slots(
    parent_addr: usize,
    old_base: usize,
    new_base: usize,
    copied_bytes: usize,
) -> bool {
    relocate_old_object_remembered_slots(parent_addr, old_base, new_base, copied_bytes)
}

fn relocate_old_object_remembered_slots(
    new_parent_addr: usize,
    old_base: usize,
    new_base: usize,
    copied_bytes: usize,
) -> bool {
    if copied_bytes == 0 {
        return true;
    }
    if !write_barriers_enabled() || !barrier_remembering_active() {
        return true;
    }
    if !barrier_parent_addr_is_dereferenceable(new_parent_addr) {
        return true;
    }
    if super::image_cells::is_image_cell(new_parent_addr) {
        // An image parent's coverage is its cell, not slots (`gc::image_cells`).
        super::image_cells::remember_image_cell(new_parent_addr);
        return true;
    }
    // One block lookup for the parent: its bitmap is the destination's.
    let Some(dst_bits) = crate::arena::remembered_bits_for_old(new_parent_addr) else {
        return !barrier_parent_needs_remembering(new_parent_addr);
    };
    let header = (new_parent_addr - GC_HEADER_SIZE) as *const GcHeader;
    let span_end = new_parent_addr - GC_HEADER_SIZE + unsafe { (*header).size as usize };
    if !unsafe { parent_type_takes_remembered_bits(header) }
        || new_base < new_parent_addr
        || new_base + copied_bytes > span_end
    {
        return false;
    }
    crate::arena::remembered_range_copy(dst_bits, old_base, new_base, copied_bytes)
}

/// Which stored children must an old parent's slot be remembered for?
/// Minor GCs sweep BOTH the nursery and the malloc registry, and old
/// parents are black leaves in minors — so an unremembered old→nursery OR
/// old→malloc edge leaves the child unmarked: the nursery sweep or the
/// malloc sweep frees it while live (and a malloc child's own nursery
/// children die with it, since marked malloc objects are the only path
/// that traces them). Longlived and old children need no remembering:
/// longlived is never swept individually and old is reclaimed only by
/// full cycles that trace everything.
#[inline]
pub(crate) fn remembered_child_needs_tracking(child_addr: usize) -> bool {
    match crate::arena::classify_heap_generation(child_addr) {
        crate::arena::HeapGeneration::Nursery => true,
        crate::arena::HeapGeneration::Old | crate::arena::HeapGeneration::Longlived => false,
        crate::arena::HeapGeneration::Unknown => {
            // Non-arena child: candidate malloc-GC object (RegExp, Symbol,
            // hook-mode Promise, grown string, large-capture closure).
            // EXACT malloc-registry membership — deliberately not a header
            // sniff: barrier child values can be uninitialized slot
            // contents (array-growth barrier replay passes raw slot bits),
            // and a plausibility sniff on garbage dirtied pages whose
            // dirty-scan then treated neighboring garbage slots as movable
            // young pointers. Band ids and foreign pointers are never in
            // the registry, so this also needs no pre-deref band guard.
            child_addr > GC_HEADER_SIZE
                && super::malloc::gc_malloc_header_is_tracked(
                    (child_addr - GC_HEADER_SIZE) as *const GcHeader,
                )
        }
    }
}

/// Which kind of parent owes the remembered set an entry for a young (or
/// malloc) child it holds.
///
/// The remembered set has one job: keep every word a minor can neither
/// reclaim nor is guaranteed to trace valid across that minor. A nursery
/// parent is reclaimed or traced by every minor. Two kinds of parent are
/// neither:
///
///   * an **old** parent is a black leaf in a minor;
///   * a **malloc** parent is traced only when the minor reaches it, and freed
///     only by a minor whose malloc sweep is due. A dead one survives every
///     other minor untraced, and the conservative stack scan can reach it
///     again afterwards (exact registry membership is its only test), so an
///     unremembered young word in it goes stale exactly like one in a dead
///     old parent.
///
/// Every slot of a malloc parent lies outside the old arena — the same answer
/// `GcMutableSlot::external` gives the collector — so a malloc parent's
/// entries always take the `(page, owner)` external form; a dirty page there
/// would name memory no old-arena walk can find. Whether the CALLER called its
/// slot external does not enter into it: the store sites that pass
/// `external_slot = false` (`js_write_barrier_slot`, the bare runtime slot
/// barrier) reach malloc parents too, and gating the malloc clause on that
/// flag left their edges unremembered.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum RememberingParent {
    Old,
    Malloc,
    /// A realm image cell (WRT): never traced, so its edges are roots kept
    /// in the image's own remembered set (`gc::image_cells`), never in the
    /// page-granular one below.
    Image,
}

#[inline]
pub(crate) fn barrier_remembering_parent(parent_addr: usize) -> Option<RememberingParent> {
    // A parent in this thread's page heap is a cell
    // start (the record below writes its header: `paged_remember`), and its
    // header answers: TENURED = old now or after the running collection
    // (`pheap::set_mark`), exactly what `pheap::remember` tests. No page lookup.
    if crate::pheap::ALL_CELLS_PAGED
        && parent_addr >= GC_HEADER_SIZE
        && crate::arena::paged_span(parent_addr - GC_HEADER_SIZE).is_some()
    {
        let header = parent_addr - GC_HEADER_SIZE;
        crate::pheap::check_barrier_parent(header);
        let flags = unsafe { (*(header as *const GcHeader)).gc_flags };
        if flags & GC_FLAG_ARENA != 0 {
            return (flags & GC_FLAG_TENURED != 0).then_some(RememberingParent::Old);
        }
    }
    match crate::arena::classify_heap_generation(parent_addr) {
        // #7511: generated code skips the barrier call when the parent's header
        // is neither TENURED nor outside the arenas
        // (`emit_parent_may_need_remembering_check`), which is sound only
        // while `Old ⟹ TENURED` — and nothing in the allocator enforces that,
        // so it is pinned by `gc::tests::inline_generation_gate_contract` over
        // the production birth paths instead.
        //
        // A `debug_assert!` here was tried and REVERTED: it is the right
        // enforcement point in principle, but dozens of tests build old-gen
        // fixtures straight from `arena_alloc_gc_old` without the bit
        // (`alloc_old_test_object`, `alloc_old_test_promise`, the
        // `gc/tests/oldgen.rs` family), some deliberately. It fired on those,
        // not on a defect. Reinstating it means fixing those fixtures first.
        crate::arena::HeapGeneration::Old => Some(RememberingParent::Old),
        // Before the malloc arm: an image cell's header passes the structural
        // malloc test (known type, no ARENA flag) but is no malloc cell.
        crate::arena::HeapGeneration::Unknown if super::image_cells::is_image_cell(parent_addr) => {
            Some(RememberingParent::Image)
        }
        crate::arena::HeapGeneration::Unknown if malloc_gc_parent_addr(parent_addr) => {
            Some(RememberingParent::Malloc)
        }
        _ => None,
    }
}

/// Does a store into `parent_addr` owe the remembered set an entry? See
/// [`RememberingParent`].
#[inline]
pub(crate) fn barrier_parent_needs_remembering(parent_addr: usize) -> bool {
    // The page-granular set's question. An image parent remembers through the
    // barrier's image arm instead; collectors never meet one (no collector
    // traces or walks an image cell).
    matches!(
        barrier_remembering_parent(parent_addr),
        Some(RememberingParent::Old | RememberingParent::Malloc)
    )
}

/// #7187: this DEREFERENCES `parent_addr - GC_HEADER_SIZE`, so it classifies the magnitude
/// FIRST, then dereferences. A bare `< GC_HEADER_SIZE + 0x1000` floor admits every
/// handle-band id and every out-of-range garbage word, and leaning on callers to filter
/// first is the "raw address deref behind an accidental guard" class `addr_class` exists
/// to end.
#[inline]
pub(super) fn malloc_gc_parent_addr(parent_addr: usize) -> bool {
    if !barrier_parent_addr_is_dereferenceable(parent_addr) {
        return false;
    }
    unsafe {
        let header = header_from_user_ptr(parent_addr as *const u8);
        let obj_type = (*header).obj_type;
        let size = (*header).size as usize;
        gc_type_info(obj_type).is_some()
            && size >= GC_HEADER_SIZE
            && size as u64 <= (1u64 << 34)
            && (*header).gc_flags & GC_FLAG_ARENA == 0
            && (*header).gc_flags & GC_FLAG_FORWARDED == 0
    }
}

/// Decode a NaN-boxed value into a heap address. Returns 0 for
/// non-pointer values (numbers / booleans / undefined / null).
/// Accepts what [`crate::value::is_heap_ref_bits`] accepts; an inline string
/// returns 0, because it is data and not a pointer.
#[inline(always)]
pub(super) fn decode_heap_addr(bits: u64) -> usize {
    let tag = bits & TAG_MASK;
    if crate::value::is_heap_ref_bits(bits) {
        crate::value::heap_ref_addr(bits)
    } else if tag < 0x7FF8_0000_0000_0000 {
        // Possible raw pointer. Cheap shape pre-filter first (#6011): a real
        // heap address is 48-bit, above the handle band, and 8-aligned — an
        // ordinary f64 payload (e.g. 100.5 = 0x4059_4000_…) has non-zero
        // high bits and is rejected here without paying the page-map
        // classification, which dominated tight numeric store loops. Only
        // the (rare) subnormal doubles whose bits look address-shaped fall
        // through to the authoritative arena lookup — out of line, so the
        // tag test above inlines into every barrier entry as a leaf.
        let addr = bits as usize;
        if (bits >> 48) != 0 || addr < 0x10000 || addr & 0x7 != 0 {
            return 0;
        }
        super::root_words::decode_raw_pointer_candidate(addr)
    } else {
        // SHORT_STRING_TAG (0x7FF9), INTERNAL_WORD_TAG (0x7FFE),
        // primitive (0x7FFC), JS_HANDLE (0x7FFB) — none are
        // young-gen pointers.
        0
    }
}

/// May slots of this old arena parent carry remembered bits at all? Owners
/// whose slots need the owner after a rewrite (a rewrite hook: Map, Set) and
/// weak storage keep the owner form (`EXTERNAL_DIRTY_SLOT_PAGES`), whose scan
/// runs the hook and skips weak slots.
#[inline(always)]
pub(super) unsafe fn parent_type_takes_remembered_bits(header: *const GcHeader) -> bool {
    let obj_type = (*header).obj_type;
    obj_type != GC_TYPE_WEAK_STORAGE
        && matches!(
            super::types::gc_type_rewrite_hook_kind(obj_type),
            super::types::GcRewriteHookKind::None
        )
}

/// May `slot` of the old arena parent `header` carry a remembered bit? Only a
/// strong in-body word of a parent without a rewrite hook: a set bit is
/// visited by the minor with no owner, decoded as a JSValue word, so it must
/// never name a weak target (a WeakRef referent, a finalization record's
/// target) or a slot whose owner needs a hook.
#[inline(always)]
pub(super) unsafe fn slot_takes_remembered_bit(header: *mut GcHeader, slot: usize) -> bool {
    let start = header as usize;
    slot >= start + GC_HEADER_SIZE
        && slot < start + (*header).size as usize
        && parent_type_takes_remembered_bits(header)
        && !crate::weakref::is_weak_target_trace_slot(header, slot as *mut u64)
}

/// [`slot_takes_remembered_bit`] for a slot whose descriptor is known. A bit
/// is read back as an eight-byte JS value, so a four-byte wasm32 pointer field
/// (`ObjectHeader::meta`, `ClosureHeader::props`, a Map's `store`, …) never
/// takes one: it takes the owner form, whose descriptor walk reads each field
/// at its own width.
#[inline(always)]
pub(in crate::gc) unsafe fn mutable_slot_takes_remembered_bit(
    header: *mut GcHeader,
    slot: GcMutableSlot,
) -> bool {
    slot.is_word() && slot_takes_remembered_bit(header, slot.slot as usize)
}

/// [`mutable_slot_takes_remembered_bit`] for a barrier that sees only the slot
/// address: a pointer field holds a raw address, so on a 32-bit target an
/// untagged child may name one and takes the owner form. A value-slot store of
/// an untagged word takes it too, which costs speed, never correctness.
#[inline(always)]
pub(in crate::gc) fn child_may_name_pointer_field(child: u64) -> bool {
    cfg!(target_pointer_width = "32") && child & crate::value::TAG_MASK == 0
}

/// Record the old→young slot `slot_addr` of the old ARENA parent `parent_addr`
/// whose block bitmaps are `bits`: one bit for an eligible in-body slot, the
/// owner form otherwise. `slot_addr == 0` (the opaque `js_write_barrier`) has
/// no slot to name: the owner entry covers the parent's whole span.
#[inline]
pub(super) fn remember_old_arena_slot(
    bits: crate::arena::RememberedBits,
    parent_addr: usize,
    slot_addr: usize,
) -> bool {
    let header = (parent_addr - GC_HEADER_SIZE) as *mut GcHeader;
    if slot_addr != 0 && unsafe { slot_takes_remembered_bit(header, slot_addr) } {
        #[cfg(test)]
        if crate::arena::sabotage::skipping(crate::arena::sabotage::BARRIER) {
            return false;
        }
        let new = unsafe { bits.set(slot_addr) };
        if new {
            ever_dirty_note(crate::arena::generation_page_for_addr(slot_addr));
        }
        return new;
    }
    if slot_addr == 0 {
        bump_write_barrier_trace_counter(BarrierTraceCounter::ConservativeParentSpanMarks);
        return remember_parent_span_owner(parent_addr);
    }
    remember_old_to_young_external_slot(parent_addr, slot_addr)
}

/// [`remember_old_arena_slot`] for a caller that has not classified the
/// parent's block yet. A parent outside the old arena (malloc, image) has no
/// bitmap: its slots take the owner form.
pub(super) fn remember_old_to_young_slot(parent_addr: usize, slot_addr: usize) -> bool {
    if let Some(recorded) = paged_remember(parent_addr, slot_addr) {
        return recorded;
    }
    match crate::arena::remembered_bits_for_old(parent_addr) {
        Some(bits) => remember_old_arena_slot(bits, parent_addr, slot_addr),
        None if slot_addr != 0 => remember_old_to_young_external_slot(parent_addr, slot_addr),
        None => remember_parent_span_owner(parent_addr),
    }
}

/// THE OLD-TO-YOUNG RECORD. Every runtime barrier that
/// has decided "this parent owes an entry for this child" ends in one of the
/// three functions around this one; on the page heap they record the PARENT
/// in the page heap's list (`pheap::remember`: deduplicated by the REMEMBERED
/// header bit; a large run also gets the slot's page dirty). The old
/// structures (slot bitmaps of old blocks, `EXTERNAL_DIRTY_SLOT_PAGES`) take
/// no entry. `None`: an image parent, which keeps its own record.
#[inline]
fn paged_remember(parent_addr: usize, slot_addr: usize) -> Option<bool> {
    if !crate::pheap::ALL_CELLS_PAGED || super::image_cells::is_image_cell(parent_addr) {
        return None;
    }
    // Tests: the barrier's record switched off (`arena::sabotage::BARRIER`). The arms in the
    // slot-bit paths are not reached on the page heap, whose record is made here.
    #[cfg(test)]
    if crate::arena::sabotage::skipping(crate::arena::sabotage::BARRIER) {
        return Some(false);
    }
    if crate::pheap::collection_off() {
        return Some(true);
    }
    if !(crate::pheap::contains(parent_addr) || malloc_gc_parent_addr(parent_addr)) {
        return Some(false);
    }
    let header = (parent_addr - GC_HEADER_SIZE) as *mut u8;
    if slot_addr == 0 {
        crate::pheap::remember_all(header);
    } else {
        crate::pheap::remember(header, slot_addr);
    }
    Some(true)
}

/// Owner entries for every page of the parent's span: the opaque barrier
/// (`js_write_barrier`, no slot address) names the parent, not a slot.
pub(super) fn remember_parent_span_owner(parent_addr: usize) -> bool {
    if parent_addr < GC_HEADER_SIZE {
        return false;
    }
    if let Some(recorded) = paged_remember(parent_addr, 0) {
        return recorded;
    }
    let header_addr = parent_addr - GC_HEADER_SIZE;
    let header = header_addr as *const GcHeader;
    let total_size = unsafe { (*header).size as usize };
    if total_size == 0 {
        return false;
    }
    let first_page = crate::arena::generation_page_for_addr(header_addr);
    let last_page = crate::arena::generation_page_for_addr(header_addr + total_size - 1);
    let mut inserted_any = false;
    for page in first_page..=last_page {
        inserted_any |= mark_dirty_external_slot_page(header_addr, page);
    }
    inserted_any
}

pub(super) fn remember_old_to_young_external_slot(parent_addr: usize, slot_addr: usize) -> bool {
    if slot_addr == 0 || parent_addr < GC_HEADER_SIZE {
        return false;
    }
    if let Some(recorded) = paged_remember(parent_addr, slot_addr) {
        return recorded;
    }
    let header_addr = parent_addr - GC_HEADER_SIZE;
    mark_dirty_external_slot_page(
        header_addr,
        crate::arena::generation_page_for_addr(slot_addr),
    )
}

crate::perry_thread_local! {
    /// PERRY_GC_VERIFY_EVACUATION diagnostic only: every old page EVER marked
    /// dirty over the process lifetime (never cleared). Lets the verifier's
    /// missing-edge report say whether the slot's page was recorded at some
    /// point (edge recorded-then-LOST by a clear/restore gap) or never recorded
    /// at all (a store path that skips the barrier) — the decisive split for the
    /// missing old→young edge bug. Empty/unused unless the verifier env is set.
    pub(super) static EVER_DIRTY_OLD_PAGES: std::cell::RefCell<crate::fast_hash::PtrHashSet<usize>> =
        std::cell::RefCell::new(crate::fast_hash::new_ptr_hash_set());
}

static EVER_DIRTY_TRACKING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();

/// Is the ever-dirty page note known to be off? One load, no resolution: an
/// unresolved knob reads as not off, and [`ever_dirty_note`] resolves it.
#[inline(always)]
fn ever_dirty_tracking_known_off() -> bool {
    matches!(EVER_DIRTY_TRACKING.get(), Some(false))
}

fn ever_dirty_tracking_enabled() -> bool {
    *crate::once_init::get_or_init(&EVER_DIRTY_TRACKING, || {
        // #7991: value-parsed, not presence-parsed. This site read the same
        // knob as `gc::gc_verify_evacuation_enabled()` but with the opposite
        // convention, so `PERRY_GC_VERIFY_EVACUATION=0` switched the verifier
        // off while leaving its side table being populated on every barrier.
        super::env_flag_enabled("PERRY_GC_VERIFY_EVACUATION")
    })
}

#[cold]
#[inline(never)]
fn ever_dirty_note(page: usize) {
    if !ever_dirty_tracking_enabled() {
        return;
    }
    EVER_DIRTY_OLD_PAGES.with(|s| {
        s.borrow_mut().insert(page);
    });
}

/// Was `page` ever dirtied over the process lifetime? (Diagnostic; only
/// meaningful when PERRY_GC_VERIFY_EVACUATION is set.)
pub(super) fn ever_dirty_old_page(page: usize) -> bool {
    EVER_DIRTY_OLD_PAGES.with(|s| s.borrow().contains(&page))
}

pub(super) fn mark_dirty_external_slot_page(header_addr: usize, page: usize) -> bool {
    bump_write_barrier_trace_counter(BarrierTraceCounter::DirtyPageMarkAttempts);
    // One-entry cache over the (page → headers) table, the external-slot
    // twin of `dirty_page_cache`: a `Map`'s entries buffer is an external
    // slot span, so `map.set(k, v)` on one map stores into the same page
    // under the same header again and again, and each store paid the
    // thread-local table probe plus a linear scan of that page's header list
    // (which grows with every map whose buffer shares the page). The pair is
    // recorded only after the table holds it and cleared wherever the table
    // drops a pair (`clear_one_external_dirty_slot_header`), so a hit means
    // exactly what the probe would have found.
    {
        let hot = crate::tls_hot::hot();
        if hot.last_external_dirty_page.get() == page
            && hot.last_external_dirty_header.get() == header_addr
        {
            return false;
        }
    }
    let header_was_new = EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
        let mut pages = s.borrow_mut();
        let page_was_new = !pages.contains_key(&page);
        let headers = pages.entry(page).or_insert_with(Vec::new);
        let header_was_new = if headers.contains(&header_addr) {
            false
        } else {
            headers.push(header_addr);
            true
        };
        if page_was_new {
            bump_write_barrier_trace_counter(BarrierTraceCounter::NewDirtyPages);
        }
        header_was_new
    });
    let hot = crate::tls_hot::hot();
    hot.last_external_dirty_page.set(page);
    hot.last_external_dirty_header.set(header_addr);
    header_was_new
}

/// Drop the external-slot pair cache. Called from every path that removes a
/// pair from `EXTERNAL_DIRTY_SLOT_PAGES` — see `mark_dirty_external_slot_page`.
pub(super) fn invalidate_external_dirty_slot_cache() {
    let hot = crate::tls_hot::hot();
    hot.last_external_dirty_page.set(usize::MAX);
    hot.last_external_dirty_header.set(usize::MAX);
}

/// GCCONC slice 3: a root store owes nothing. The cycle shades every root in
/// its starting pause (and again at the final remark), and under the snapshot
/// rule a value that reaches a root later was reachable at the snapshot or was
/// born after it. The `runtime_store_root_*` helpers below are plain stores
/// into root-owned slots.
#[inline]
pub(crate) unsafe fn runtime_store_root_nanbox_f64_raw_slot(slot: *mut f64, value: f64) {
    std::ptr::write(slot, value);
}

#[inline]
pub(crate) unsafe fn runtime_store_root_raw_mut_ptr_slot<T>(slot: *mut *mut T, value: *mut T) {
    std::ptr::write(slot, value);
}

#[inline]
pub(crate) unsafe fn runtime_store_root_usize_slot(slot: *mut usize, value: usize) {
    std::ptr::write(slot, value);
}

#[inline]
pub(crate) fn runtime_store_root_atomic_nanbox_u64(
    slot: &std::sync::atomic::AtomicU64,
    value_bits: u64,
    ordering: std::sync::atomic::Ordering,
) {
    slot.store(value_bits, ordering);
}

#[inline]
pub(crate) fn runtime_store_root_atomic_raw_i64(
    slot: &std::sync::atomic::AtomicI64,
    value: i64,
    ordering: std::sync::atomic::Ordering,
) {
    slot.store(value, ordering);
}

#[inline]
pub(crate) fn runtime_compare_exchange_root_atomic_raw_i64(
    slot: &std::sync::atomic::AtomicI64,
    current: i64,
    new: i64,
    success: std::sync::atomic::Ordering,
    failure: std::sync::atomic::Ordering,
) -> Result<i64, i64> {
    slot.compare_exchange(current, new, success, failure)
}

mod runtime_stores;
pub(crate) use runtime_stores::*;

// GCCONC slice 3: the SATB log (flag, per-thread chunk, drain).
pub(crate) mod satb;
pub(crate) use satb::{satb_log_range, satb_marking, satb_pre_store, satb_pre_store_ptr};
/// Gen-GC Phase C: read the current remembered set size — used
/// by tests and `PERRY_GC_DIAG=1` output to confirm barrier
/// activity. Returns 0 in Phase C1 since no codegen-emitted
/// barrier has fired yet.
// Remembered-set inspection and drain/maintenance helpers live in a sibling
// module purely for the 2000-line file-size gate; same module tree, same
// visibility semantics (the statics they read are pub(super)/pub(crate)).
mod maintenance;
// Remembered-set root marking (dirty-slot work + `RememberedSetRootMarkState`)
// lives in a sibling module for the 2000-line file-size gate (#10750).
mod remembered_mark;
pub(super) use remembered_mark::{RememberedSetRootMarkState, dirty_slot_ranges_for};

pub(super) use super::barrier_store::{barrier_child_prologue, barrier_remembering_active};
pub use maintenance::*;

pub(crate) mod census_rows;
