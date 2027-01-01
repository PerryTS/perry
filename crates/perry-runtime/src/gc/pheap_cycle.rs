//! The page heap's part of a full collection.
//!
//! A full collection is main's synchronous full cycle (`GcCycleState::new_full`
//! run to completion): `pheap::begin_full` in the constructor, the root scan
//! and the trace through `mark_state` (a page-heap cell's mark is a bit of its
//! page), AtomicFinalize (weak references, ephemerons), then the sweep step.
//! The sweep step keeps main's order, and this module is its last part:
//!
//! 1. `dead_owner::prune_dead_owner_side_tables_post_trace` and the atom
//!    table prune: every address-keyed table drops the entries of unmarked
//!    owners while all headers are still intact;
//! 2. the lazy-array tape release (`json_tape_store::release`, by registry);
//! 3. the malloc sweep (its own list; liveness = the header mark the trace set);
//! 4. HERE: the finalize hook of every dead cell on a FINALIZE page
//!    (`pheap::for_each_dead_finalizable`, which zeroes the header word after
//!    the hook so the cell is never reported again), then
//! 5. the page pass (`pheap::finish_full`): every marked cell is old, every
//!    other cell is free, empty pages go to the pool. The cycle's trim step
//!    then unmaps empty regions (`pheap::release_empty`).
//!
//! Why hooks come after the prune: the hook releases what the dead object
//! owns outside the heap, and the tables hold what is keyed BY its address. A
//! table entry removed in 1 is gone when the hook runs, so the hook's own
//! table removal (`layout_clear_after_full_prune`) only clears header bits;
//! run the other way round, the prune would probe a header the hook walk has
//! already zeroed, read it as "not an object" and keep the entry for the next
//! object born at that address. Each owner is released once: 1 never frees
//! owned memory, 2 removes the tape from its registry (the hook then finds
//! none), 4 runs once per cell because the header word is zero afterwards.

use super::trace_list::TraceList;
use super::{GC_HEADER_SIZE, GcHeader};

/// What the page pass did, in the sweep's units.
pub(in crate::gc) struct PagedFullStats {
    pub(in crate::gc) freed_bytes: u64,
    pub(in crate::gc) live_bytes: u64,
    /// The large objects among `live_bytes`; a full collection's reading.
    pub(in crate::gc) large_live_bytes: u64,
    pub(in crate::gc) dead_objects: u64,
}

/// Steps 4 and 5 above. `full_dead_owners_pruned`: step 1 ran its complete
/// fan-out (a synchronous full trace).
pub(super) fn finish_full(full_dead_owners_pruned: bool) -> PagedFullStats {
    if !crate::pheap::collecting() {
        return PagedFullStats {
            freed_bytes: 0,
            live_bytes: 0,
            large_live_bytes: 0,
            dead_objects: 0,
        };
    }
    if crate::pheap::young_collecting() {
        return finish_young(full_dead_owners_pruned);
    }
    if crate::pheap::verify_enabled() {
        verify_marks_after_trace();
    }
    // cmark: the equality check, on the exact marks, before a pin is marked or a cell freed.
    crate::pheap::cmark::check_after_trace();
    keep_unmarked_pins();
    #[cfg(perry_gc_instruments)]
    super::diagnostic_hooks::life_sweep(false);
    let mut dead_objects = 0u64;
    crate::pheap::for_each_dead_finalizable(&mut |cell| unsafe {
        #[cfg(feature = "pheap-audit")]
        crate::pheap::audit::note_dead(cell);
        super::oldgen::finalize_dead_arena_payload(
            cell as *mut GcHeader,
            cell.add(GC_HEADER_SIZE),
            full_dead_owners_pruned,
        );
        dead_objects += 1;
    });
    let before = crate::pheap::used_bytes();
    if crate::pheap::sweep::judging() {
        crate::pheap::cmark::lap("tables_and_hooks");
        crate::pheap::sweep::finish_end();
        crate::pheap::cmark::lap("lists");
        // The verifier reads the rows of every page.
        if crate::pheap::verify_enabled() {
            finish_pending_sweep();
        }
    } else {
        #[cfg(feature = "pheap-audit")]
        crate::pheap::audit::before_page_pass("full");
        crate::pheap::finish_full();
    }
    #[cfg(feature = "pheap-audit")]
    super::noroots::collection_ended();
    crate::pheap::verify_after_collection();
    let live = crate::pheap::used_bytes();
    crate::pheap::reopen_runs();
    PagedFullStats {
        freed_bytes: before.saturating_sub(live) as u64,
        live_bytes: live as u64,
        large_live_bytes: crate::pheap::large_bytes_after_full() as u64,
        dead_objects,
    }
}

// ---------------------------------------------------------------------------
// THE YOUNG COLLECTION.
//
// Driver: main's non-moving minor cycle (`GcCycleState::new_minor_fallback`,
// which calls `pheap::begin_young`). Old cells carry their mark between
// collections, so every marker of that cycle stops at them without a test.
// Roots: main's, plus `young_roots` below (pinned young cells, remembered
// parents). Trace: `mark::trace_one_worklist_header`; a cell it scans that is
// old after this collection goes through `repair_after_scan`. Sweep step, in
// main's order: dead-owner prune and tapes for young deaths, malloc marks
// cleared (never swept), then `finish_young` here: hooks of dead young cells
// on FINALIZE pages, `pheap::finish_young` (age' = mark; mark' = mark & age).
//
// SABOTAGE SWITCHES (off unless `PHEAP_SABOTAGE` names them, comma separated;
// each must make `PHEAP_VERIFY=1` or a program fail):
//   remembered  the remembered parents are dropped unscanned
//   repair      no promotion repair (a promoted parent is not listed)
//   dirty       remembered LARGE parents are dropped unscanned
//   deadparent  a malloc parent the sweep frees stays listed
//   edge        (`pheap::pass`) the mark stops at a survivor as if it were old
// ---------------------------------------------------------------------------

const SABOTAGE_REMEMBERED: u8 = 1;
const SABOTAGE_REPAIR: u8 = 2;
const SABOTAGE_DIRTY: u8 = 4;
const SABOTAGE_DEADPARENT: u8 = 8;

/// The switches `PHEAP_SABOTAGE` names, decoded once per process into bits.
#[inline]
fn sabotage(what: u8) -> bool {
    if !crate::pheap::SWITCHES {
        return false;
    }
    static NAMED: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *crate::once_init::get_or_init(&NAMED, || {
        let mut bits = 0u8;
        for word in crate::pheap::scan::sabotage_words() {
            bits |= match word {
                "remembered" => SABOTAGE_REMEMBERED,
                "repair" => SABOTAGE_REPAIR,
                "dirty" => SABOTAGE_DIRTY,
                "deadparent" => SABOTAGE_DEADPARENT,
                _ => 0,
            };
        }
        bits
    }) & what
        != 0
}

/// The address a word would name as a reference: its low 48 bits, or for a
/// growing string its cell (`value::heap_ref_addr`: that form stores the
/// address shifted).
#[inline(always)]
fn word_addr(word: u64) -> usize {
    if crate::value::is_growing_string_bits(word) {
        return crate::value::heap_ref_addr(word);
    }
    (word & 0x0000_FFFF_FFFF_FFFF) as usize
}

/// Is the word a reference to a page-heap cell that is still young after
/// this collection? Tag bits are dropped without a decode: a number that
/// happens to name such a cell only keeps its parent listed.
pub(super) fn young_after(word: u64) -> bool {
    let user = word_addr(word);
    user > GC_HEADER_SIZE
        && crate::pheap::contains(user)
        && crate::pheap::stays_young((user - GC_HEADER_SIZE) as *mut u8)
}

/// List `header` for the next young collection if a reference slot of it in
/// `[lo, hi)` names a cell that stays young.
pub(super) unsafe fn keep_young_children(header: *mut GcHeader, lo: usize, hi: usize) {
    let parent = header as *mut u8;
    if let Some(target) = super::mark::forwarded_user(header) {
        if young_after(target as u64) {
            crate::pheap::remset_keep(parent, parent as usize);
        }
        return;
    }
    let mut keep = |slot: super::GcMutableSlot| {
        if young_after(slot.read()) {
            crate::pheap::remset_keep(parent, slot.slot as usize);
        }
    };
    if (lo, hi) == (0, usize::MAX) {
        return super::layout_slot_visit::visit_gc_rewrite_slots::<false>(header, keep);
    }
    // A range of a large run: the work is the slots of the range.
    super::layout_slot_visit::visit_gc_rewrite_slot_descriptors_within::<false>(
        header,
        (lo, hi),
        |descriptor| descriptor.visit_slots_inline(&mut keep),
    );
}

/// Promotion repair. `header` was just scanned by a young collection's
/// trace. If it is old after this collection (a survivor reached again:
/// `pheap::set_mark` stamped TENURED) or a malloc object, no later young
/// collection traces it unless it is listed: list it while it holds a cell
/// that stays young. The mark loop does that in its one walk over the slots
/// (`mark::trace_heap_rewrite_slots_keeping`) when [`owes_repair`] says so;
/// this second walk is for the scans that walk does not answer for (a stub,
/// a weak holder, ephemeron storage, a remembering drain).
pub(super) unsafe fn repair_after_scan(header: *mut GcHeader) {
    if owes_repair(header) {
        keep_young_children(header, 0, usize::MAX);
    }
}

/// Is `header`, scanned by a young collection's trace, owed the promotion
/// repair? Read before or after its scan: `pheap::set_mark` stamped TENURED
/// when the cell was reached, before it was queued.
#[inline]
pub(super) unsafe fn owes_repair(header: *mut GcHeader) -> bool {
    if !crate::pheap::young_collecting()
        || !crate::pheap::cmark::some_stay_young()
        || sabotage(SABOTAGE_REPAIR)
    {
        return false;
    }
    let flags = (*header).gc_flags;
    !(flags & super::GC_FLAG_ARENA != 0 && flags & super::GC_FLAG_TENURED == 0)
}

/// Every old cell and every malloc object.
fn old_parents() -> Vec<*mut GcHeader> {
    let mut parents: Vec<*mut GcHeader> = Vec::new();
    crate::pheap::for_each_cell(&mut |cell| {
        if cell.generation == crate::pheap::Gen::Old {
            parents.push(cell.header as *mut GcHeader);
        }
    });
    super::MALLOC_STATE.with(|m| parents.extend(m.borrow().objects.iter().copied()));
    parents
}

/// Take the malloc parents the sweep is about to free off the remembered list,
/// before it frees the first one. The page pass of the same collection and the
/// next young collection write each listed parent's header, which would then
/// be freed memory. The marks are final, and nothing reaches a dead object to
/// list it again.
pub(super) fn unlist_dead_malloc_parents() {
    if sabotage(SABOTAGE_DEADPARENT) {
        return;
    }
    crate::pheap::remset_retain(&mut |parent| {
        let header = parent as *mut GcHeader;
        unsafe {
            (*header).gc_flags & super::GC_FLAG_ARENA != 0
                || !super::oldgen::malloc_sweep_frees(header)
        }
    });
}

/// A listed parent that is neither an allocated old page cell nor a tracked
/// malloc object.
#[cfg(any(test, debug_assertions))]
pub(super) fn stray_listed_parent() -> Option<usize> {
    crate::pheap::listed_parents().into_iter().find(|&parent| {
        if crate::pheap::contains(parent) {
            return !crate::pheap::is_cell_start(parent)
                || !crate::pheap::is_old(parent as *mut u8);
        }
        !super::malloc::gc_malloc_header_is_tracked(parent as *const GcHeader)
    })
}

/// `PHEAP_VERIFY`, on both sides of the malloc sweep: every listed parent is
/// an allocated page cell or a tracked malloc object, and before the sweep the
/// malloc object is one it keeps. A page cell needs no mark: the page pass
/// empties the list before it frees a cell.
pub(super) fn verify_listed_parents(before_sweep: bool) {
    if !crate::pheap::SWITCHES {
        return;
    }
    if !crate::pheap::verify_enabled() {
        return;
    }
    let when = if before_sweep { "before" } else { "after" };
    for parent in crate::pheap::listed_parents() {
        let live = if crate::pheap::contains(parent) {
            crate::pheap::is_cell_start(parent)
        } else {
            let header = parent as *mut GcHeader;
            super::malloc::gc_malloc_header_is_tracked(header)
                && !(before_sweep && unsafe { super::oldgen::malloc_sweep_frees(header) })
        };
        if !live {
            eprintln!(
                "[pheap-verify] FATAL: {when} the malloc sweep the remembered list names 0x{parent:x}, which is no live cell or malloc object"
            );
            std::process::abort();
        }
    }
}

/// `PHEAP_VERIFY`, before a young collection marks anything: every slot of an
/// old parent that names a young cell is one the collection is going to read.
/// Not later: a survivor is old as soon as it is marked, and it is listed only
/// when it is traced, so the root scan leaves old parents that are not listed
/// yet. Until the barrier is armed there is no list to check: `young_roots`
/// rebuilds it from the heap.
/// The check after the trace misses a lost record whose child is reached
/// another way. A word of a shape record has no parent of its own (the shape
/// table is a root), so only slots inside the parent are asked for.
pub(super) fn verify_remembered() {
    if !crate::pheap::SWITCHES {
        return;
    }
    if !crate::pheap::verify_enabled() || !super::barrier_arming::remembered_set_reconstructed() {
        return;
    }
    for header in old_parents() {
        let parent = header as usize;
        unsafe {
            let end = parent + (*header).size as usize;
            super::layout_slot_visit::visit_gc_rewrite_slots::<false>(header, |slot| {
                let at = slot.slot as usize;
                let child = super::barrier::decode_heap_addr(slot.read());
                if at < parent
                    || at >= end
                    || child <= GC_HEADER_SIZE
                    || !crate::pheap::is_young_cell(child - GC_HEADER_SIZE)
                    || crate::pheap::reads_slot(header as *mut u8, at)
                {
                    return;
                }
                eprintln!(
                    "[pheap-verify] FATAL: old parent 0x{parent:x} (type {}, {} bytes) slot 0x{at:x} names young cell 0x{child:x} and is not remembered (listed={})",
                    (*header).obj_type,
                    (*header).size,
                    (*header).gc_flags & crate::pheap::REMEMBERED != 0
                );
                std::process::abort();
            });
        }
    }
}

/// THE ARMING WALK (`barrier_arming`): until the first reader of the
/// remembered set the barrier records nothing, so every store made before
/// that moment is recovered here from the heap: each old cell and each malloc
/// object that names a cell which is not old is listed. Born-old cells
/// (`pheap::alloc_old`) and malloc objects exist from the first allocation,
/// so "no collection yet" does not mean "no old parent".
pub(super) fn reconstruct_remembered() {
    if !crate::pheap::ALL_CELLS_PAGED || crate::pheap::collection_off() {
        return;
    }
    #[cfg(test)]
    if super::remembered::arming_walk_sabotage::skipping_every_block() {
        return;
    }
    let parents = old_parents();
    let young_now = |word: u64| {
        let user = word_addr(word);
        user > GC_HEADER_SIZE && crate::pheap::is_young_cell(user - GC_HEADER_SIZE)
    };
    for header in parents {
        let parent = header as *mut u8;
        unsafe {
            if let Some(target) = super::mark::forwarded_user(header) {
                if young_now(target as u64) {
                    crate::pheap::remset_keep(parent, parent as usize);
                }
                continue;
            }
            super::layout_slot_visit::visit_gc_rewrite_slots::<false>(header, |slot| {
                if young_now(slot.read()) {
                    crate::pheap::remset_keep(parent, slot.slot as usize);
                }
            });
        }
    }
}

/// The young collection's own roots, after main's root scan.
pub(super) fn young_roots(valid_ptrs: &super::mark::ValidPointerSet) {
    if !crate::pheap::young_collecting() {
        return;
    }
    // The list is read below: the barrier is armed and the stores it did not
    // record are recovered first (once per thread).
    super::barrier_arming::arm_and_reconstruct_remembered_set_if_unarmed::<false>();
    // A pinned young cell is held from outside the collector's view: reached
    // here (marked AND traced, so a promoted one is repaired), whether or not
    // the pinned-root scanner is registered.
    crate::pheap::for_each_pinned_candidate(&mut |cell| {
        let header = cell as *mut GcHeader;
        let pinned = unsafe { (*header).gc_flags } & super::GC_FLAG_PINNED != 0;
        if pinned && !crate::pheap::test_mark(cell) {
            crate::pheap::set_mark(cell);
            super::mark::push_mark_seed(header);
        }
        pinned
    });
    let (skip_all, skip_large) = (sabotage(SABOTAGE_REMEMBERED), sabotage(SABOTAGE_DIRTY));
    let mut reached = TraceList::new();
    // Read once for every remembered parent (see `mark::TraceFacts`).
    let mut facts = super::mark::TraceFacts::read();
    // R-START-OWN-SLOTS: the slots of a remembered parent give a starting cycle
    // nothing. The parent was old before this collection: if it is live, something
    // that is scanned names it, and the marker reads its slots in the slices; a word
    // taken out of one since is in the log. If it is dead, its children are garbage.
    facts.edge.cm_start = false;
    crate::pheap::for_each_remembered(&mut |parent, due| unsafe {
        if skip_all || (skip_large && due.lo != 0) {
            return;
        }
        let header = parent as *mut GcHeader;
        // The mark loop reads the slots `due` names only (a large run: those
        // of one page per call) and lists the parent itself; where it does
        // not answer for the slots, the second walk does, over the same ones.
        if !super::mark::trace_remembered_parent(&facts, header, valid_ptrs, &mut reached, due) {
            due.for_each_range(&mut |lo, hi| keep_young_children(header, lo, hi));
        }
    });
    super::mark::push_mark_seeds(reached);
}

/// THE NURSERY POLICY'S READINGS. Main's copying minor ends by telling its
/// policy what it measured (gc/copying.rs, after its collection): the young
/// survival (the pacing latch for fulls; not reported here, see
/// the body), the old-reclaim request, the
/// surviving objects' mean size (the cap's object denomination), the minor's
/// fixed cost against the mutator interval, and the influx (the cap scale).
/// The young collection reports the other readings, in the same order, so the
/// cap that decides when the next one is due is main's value. The mapping:
/// Eden's live bytes = the cells born since the last collection that were
/// reached (they all stay young: one survival promotes nothing); the first
/// round's live bytes = the survivors reached again (promoted now).
fn feed_nursery_policy(entry_cap: usize) {
    let o = crate::pheap::young_outcome();
    let survived = o.new_live_bytes + o.promoted_bytes;
    // NOT REPORTED: the young survival. Main's copying minor arms the retaining
    // latch with it, which widens the old-growth band because a copying minor
    // credits what it promotes to that band's baseline and a cell born old
    // passes no minor. Here no collection credits anything: a cell that ages in
    // place is growth of the band's reading like a cell born old, and the band
    // prices both. A latch armed here was also never taken back by a program
    // whose steady state gives birth to old cells and external bytes only (no
    // young collection runs to read again).
    super::maybe_schedule_old_reclaim_after_copied_minor();
    super::tenuring::note_surviving_object_census(survived, o.new_live_cells + o.promoted_cells);
    // The page heap's rule took its reading in `pheap::finish_young`; only the inherited ladder is fed here.
    if crate::pheap::young_window_is_own() {
        return;
    }
    // A whole allocation window: the trigger's own comparison held.
    let full_window = o.allocated_bytes != 0 && o.allocated_bytes >= entry_cap;
    super::tenuring::note_minor_fixed_cost(entry_cap, full_window);
    if o.allocated_bytes != 0 {
        super::tenuring::retune_after_scavenge(
            o.new_live_bytes,
            o.new_live_bytes,
            o.promoted_bytes,
            full_window,
        );
    }
}

/// The page heap's part of a young collection's sweep step.
fn finish_young(dead_owners_pruned: bool) -> PagedFullStats {
    if crate::pheap::verify_enabled() {
        // Every old cell is marked, so this also checks the remembered set:
        // an old cell that names a young cell the trace did not reach.
        verify_marks_after_trace();
    }
    #[cfg(perry_gc_instruments)]
    super::diagnostic_hooks::life_sweep(true);
    let mut dead_objects = 0u64;
    crate::pheap::for_each_dead_finalizable(&mut |cell| unsafe {
        #[cfg(feature = "pheap-audit")]
        crate::pheap::audit::note_dead(cell);
        super::oldgen::finalize_dead_arena_payload(
            cell as *mut GcHeader,
            cell.add(GC_HEADER_SIZE),
            dead_owners_pruned,
        );
        dead_objects += 1;
    });
    let before = crate::pheap::used_bytes();
    let entry_cap = super::tenuring::scavenge_nursery_cap_effective_bytes();
    #[cfg(feature = "pheap-audit")]
    crate::pheap::audit::before_page_pass("young");
    crate::pheap::finish_young();
    if crate::pheap::sweep::pending() {
        sweep_step(|hook| crate::pheap::sweep::after_young(hook));
    }
    #[cfg(feature = "pheap-audit")]
    super::noroots::collection_ended();
    crate::pheap::verify_after_collection();
    feed_nursery_policy(entry_cap);
    // The policy has set the next window's limit; free regions
    // beyond what that window takes go back to the system.
    crate::pheap::return_surplus(super::tenuring::scavenge_nursery_cap_effective_bytes());
    super::give_back::settle();
    let live = crate::pheap::used_bytes();
    crate::pheap::reopen_runs();
    PagedFullStats {
        freed_bytes: before.saturating_sub(live) as u64,
        live_bytes: live as u64,
        large_live_bytes: 0,
        dead_objects,
    }
}

/// Main's sweep keeps a `GC_FLAG_PINNED` cell whether or not the trace
/// reached it (the holder is outside the collector's view). The page pass
/// frees what has no mark, so a pinned cell the trace did not reach is marked
/// here: kept, not traced, exactly as the sweep kept it. The pinned-root
/// scanner (`pin::scan_pinned_object_roots_mut`) marks and traces them when it
/// is registered, and then nothing is left to do here.
fn keep_unmarked_pins() {
    crate::pheap::for_each_pinned_candidate(&mut |cell| {
        let pinned = unsafe { (*(cell as *mut GcHeader)).gc_flags } & super::GC_FLAG_PINNED != 0;
        if pinned && !crate::pheap::test_mark(cell) {
            crate::pheap::set_mark(cell);
        }
        pinned
    });
}

/// `PHEAP_VERIFY`: marks are final and nothing is freed yet. Every reference
/// a marked object (page heap, image, malloc) holds into the page heap names
/// a marked cell; an unmarked one is about to be freed under it.
fn verify_marks_after_trace() {
    verify_children_marked(&|child| crate::pheap::contains(child));
}

/// The same for malloc children, in the collection that ends a marking cycle,
/// before its malloc sweep: an unmarked one is about to be freed.
pub(super) fn verify_malloc_marks_at_end() {
    if !crate::pheap::SWITCHES {
        return;
    }
    if crate::pheap::verify_enabled() {
        verify_children_marked(&|child| {
            child > GC_HEADER_SIZE
                && !crate::pheap::contains(child)
                && super::gc_malloc_header_is_tracked((child - GC_HEADER_SIZE) as *const GcHeader)
        });
    }
}

fn verify_children_marked(freed_unmarked: &dyn Fn(usize) -> bool) {
    if !crate::pheap::SWITCHES {
        return;
    }
    let stats = super::verify::verify_marked_heap_stats(freed_unmarked);
    if let Some(m) = stats.first_missing {
        let word = |user: usize| unsafe { *((user - GC_HEADER_SIZE) as *const u64) };
        eprintln!(
            "[pheap-verify] FATAL: live object 0x{:x} slot 0x{:x} names unmarked cell 0x{:x} (missing_edges={} checked_objects={}) parent_header=0x{:016x} child_header=0x{:016x} young={} remset_len={}",
            m.parent,
            m.slot,
            m.child,
            stats.missing_edges,
            stats.checked_marked_objects,
            word(m.parent),
            word(m.child),
            crate::pheap::young_collecting(),
            crate::pheap::remset_len()
        );
        std::process::abort();
    }
}

/// cmark: open (close) this thread's SATB log for a full marking cycle.
pub(crate) fn cmark_log_open(on: bool) {
    if on {
        super::barrier::satb::satb_arm();
    } else {
        super::barrier::satb::satb_disarm();
    }
}

/// cmark: hand the local log chunk to the marker (the termination test).
pub(crate) fn cmark_log_flush() {
    super::barrier::satb::satb_drain();
}

/// One step of the sweep after a marking cycle. `step` gets the hook of an old cell the
/// sweep found dead; the collection that ended the cycle pruned every table keyed by its
/// address. Nothing but the hooks releases external bytes inside a step, so each hook reads
/// what is held once, and the policy hears of the step's bytes at its end.
fn sweep_step(step: impl FnOnce(&mut dyn FnMut(*mut u8))) {
    let mut held = super::policy::cmark_external_bytes();
    let mut released = 0;
    step(&mut |cell| {
        unsafe {
            super::oldgen::finalize_dead_arena_payload(
                cell as *mut GcHeader,
                cell.add(GC_HEADER_SIZE),
                true,
            )
        };
        let now = super::policy::cmark_external_bytes();
        let gone = held.saturating_sub(now);
        held = now;
        if gone != 0 {
            released += gone;
            crate::pheap::sweep::gave_back(gone);
        }
    });
    if released != 0 && !crate::pheap::cmark::sabotaged(crate::pheap::cmark::SAB_NOSWEPTBASE) {
        super::policy::note_swept_external(released);
    }
    // Was it the last one?
    if !crate::pheap::sweep::pending() {
        super::policy::note_cycle_swept();
    }
}

/// A precise safepoint: hooks may run, so the external births since the last
/// step pay for the sweep they owe.
#[inline(always)]
pub(super) fn pay_sweep_debt() {
    if crate::pheap::sweep::owes_step() {
        sweep_step_due();
    }
}
#[inline(never)]
fn sweep_step_due() {
    if crate::pheap::sweep::pending() && !crate::pheap::collecting() {
        sweep_step(|hook| crate::pheap::sweep::pay(hook));
    }
}

/// Sweep the pages of the last marking cycle that hold young cells.
pub(super) fn sweep_before_young() {
    if crate::pheap::sweep::pending() {
        sweep_step(|hook| crate::pheap::sweep::before_young(hook));
    }
}

/// One step of the sweep, for a parked program.
pub(super) fn sweep_page() {
    if crate::pheap::sweep::pending() {
        sweep_step(|hook| crate::pheap::sweep::park_page(hook));
    }
}

/// Sweep what the last marking cycle left unswept.
pub(crate) fn finish_pending_sweep() {
    if crate::pheap::sweep::pending() {
        sweep_step(|hook| crate::pheap::sweep::finish(hook));
    }
}
