//! Page heap: a non-moving heap of 4 KiB pages with one size class per page,
//! whose cells age in place.
//!
//! A cell is new, then a survivor after one young collection, then old after
//! a second. Its generation is two bits in the page header (`mark`, `age`);
//! nothing is copied. Objects above 2 KiB get a run of whole pages.
//!
//! The module knows the 8-byte `GcHeader` at a cell start and three of its
//! flag bits, and nothing else of the runtime: object layouts, roots and
//! finalize hooks come in through [`Host`] or through the phase functions
//! (`begin_young`, `set_mark`, `for_each_remembered`, `remset_keep`,
//! `for_each_dead_finalizable`, `finish_young`, and the same for a full
//! collection), which a collector that owns its own trace calls directly.
//!
//! All state is per thread. "Header" below is the address of a cell's
//! `GcHeader`, which is the cell start.

mod alloc;
#[cfg(feature = "pheap-audit")]
pub mod audit;
mod classes;
pub mod cmark;
mod large;
pub(crate) mod os;
mod page;
mod pass;
mod poison;
mod region;
mod remset;
pub mod scan;
pub mod sweep;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub(crate) use tests::test_region_taken_back;
mod verify;
#[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
pub mod wasm_checks;

use std::cell::UnsafeCell;

use crate::gc::{GC_FLAG_ARENA, GC_FLAG_HAS_SURVIVED, GC_FLAG_TENURED};

pub use alloc::{
    OpenRuns, alloc_old, alloc_small, bump_open_run, next_run_of_page, refill, refill_quiet,
    retire_all, state_id, state_of, try_alloc_small,
};
pub use classes::{CLASS_WORDS, MAX_SMALL_BYTES, PAGE, SMALL_CLASSES, cell_bytes, class_of};
pub use large::alloc_large;
pub use pass::{for_each_pinned_candidate, note_pinned};
/// Bytes of one region (one slot of the reservation).
pub const REGION_BYTES: usize = region::REGION;
pub use pass::{
    EdgeFacts, Marked, Place, Start, begin_full, begin_young, collect_end, collect_full,
    collect_full_before, collect_young, died, finish_full, finish_young, for_each_dead_finalizable,
    place_of, place_of_in, set_mark, test_mark,
};
pub(crate) use remset::listed_parents;
pub use remset::{
    DueSlots, carry_due, checks_barrier_parents, for_each_remembered, listed_whole, reads_slot,
    record_beside, record_store, remember, remember_all, remember_old, remember_range, remset_keep,
    remset_len, remset_moved, remset_retain,
};
pub use verify::{When, verify};

use large::{L_AGE, L_FINALIZE, L_MARK, LARGE_HDR, run_pages, run_state};
use page::Page;
pub use region::REGION;
use region::{K_LHEAD, K_SMALL, Loc, PAGES, Region, Span};

/// Allocation states: one per size class, then one per class for kinds with
/// a finalize hook.
pub const STATES: usize = 2 * SMALL_CLASSES;
/// Header flag: the parent is on the remembered list.
pub const REMEMBERED: u8 = GC_FLAG_HAS_SURVIVED;

/// Bump state of one class. The first three words have the layout generated
/// code bumps (`data + offset`, compared against `limit`); an empty state has
/// limit 0.
#[repr(C)]
pub struct ClassState {
    /// Page being filled, or null.
    pub data: *mut u8,
    /// Byte offset in the page of the next cell.
    pub offset: usize,
    /// Byte offset in the page where the current free run ends.
    pub limit: usize,
    /// Byte offset where the cells not yet recorded in `born` start.
    run_start: usize,
    /// To 64 bytes at either pointer width: generated code strides by 64.
    _spare: [u8; 64 - 4 * std::mem::size_of::<usize>()],
}
const _: () = assert!(std::mem::size_of::<ClassState>() == 64);
const _: () = assert!(std::mem::offset_of!(ClassState, offset) == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::offset_of!(ClassState, limit) == 2 * std::mem::size_of::<usize>());

const EMPTY: ClassState = ClassState {
    data: std::ptr::null_mut(),
    offset: 0,
    limit: 0,
    run_start: 0,
    _spare: [0; 64 - 4 * std::mem::size_of::<usize>()],
};

#[repr(transparent)]
pub struct States(UnsafeCell<[ClassState; STATES]>);
unsafe impl Sync for States {}

crate::cteval!(pure);
// No stable name on Windows: a `no_mangle` thread-local does not build there
// (`agent_ptrs::PERRY_AGENT_PTRS`), and compiled code asks `js_pheap_states`.
#[cfg_attr(not(windows), unsafe(no_mangle))]
#[thread_local]
pub static PERRY_PHEAP_STATES: States = States(UnsafeCell::new([EMPTY; STATES]));

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mode {
    Idle,
    Young,
    Full,
}

struct Heap {
    /// Every mapping, by address.
    regions: Vec<Span>,
    /// Per state: pages with free cells that no state is filling.
    queues: [Vec<usize>; STATES],
    /// Large runs that are not old (first page of each).
    young_large: Vec<usize>,
    /// Headers of old or malloc parents that may hold a young reference.
    remset: Vec<usize>,
    mode: Mode,
    /// No page below this address is free.
    pool_hint: usize,
    /// By `n`: no run of `n` free pages started below this address at the last
    /// search for a run ([`Heap::take_run`]); as long as the longest run asked for.
    run_starts: Vec<usize>,
    /// The lowest region in which pages became free since that search.
    freed_from: usize,
    young_bytes: usize,
    /// Every byte handed out to an allocation state or as a large run, never
    /// taken back by a collection, and the share of large objects
    /// ([`large_share`]). Both move only where a run is opened or closed;
    /// [`born_bytes`] is the exact reading.
    born: usize,
    born_large: usize,
    /// Bytes of the large objects the last full collection kept ([`large_share`]).
    large_after_full: usize,
    young_budget: usize,
    /// A state was refilled by an entry that never
    /// collects (`alloc::refill`); the next collecting entry asks the
    /// trigger (`needs_refill`).
    trigger_owed: bool,
    old_bytes: usize,
    old_after_full: usize,
    committed: usize,
    /// Exit report: at the collection start with the most mapped
    /// bytes: mapped, free-page, small-page and large-run bytes, young and old bytes.
    peak: [usize; 6],
    /// The next window fills the gaps of used pages before free pages
    /// ([`Heap::order_pages`]).
    gaps_first: bool,
    #[cfg(test)]
    gaps_forced: Option<bool>,
    verify: bool,
    env_read: bool,
    /// Calls of `region::map` / `region::unmap` and full collections
    /// finished (the exit report prints them).
    map_calls: u64,
    unmap_calls: u64,
    fulls: u64,
    /// Young collections finished, the longest
    /// remembered list one of them began with, and what the last one measured.
    youngs: u64,
    remset_max: usize,
    outcome: YoungOutcome,
    old_at_begin: usize,
    /// Cells born while a collection ran; the sabotage switch of the
    /// birth rule (`PHEAP_SABOTAGE=births`); `madvise` calls and bytes of
    /// `return_surplus`.
    births_in_gc: u64,
    sabotage_births: bool,
    /// `PHEAP_SABOTAGE=dirtybit`: a store into a large run lists the run and
    /// leaves the page of the slot clean (`PHEAP_VERIFY` must report it).
    sabotage_dirty: bool,
    /// `PHEAP_SABOTAGE=slotbit`: such a store dirties the page and leaves the
    /// slot's own bit unset (`PHEAP_VERIFY` must report it). `pageslots`: it
    /// makes every slot of the page due (the pause checks must fail).
    sabotage_slotbit: bool,
    sabotage_pageslots: bool,
    /// One of the three above is on: what a store reads.
    sabotage_record: bool,
    /// `PHEAP_SABOTAGE=freerow`: a large run is taken and its pages stay in the free row
    /// (`PHEAP_VERIFY` must report it). `unsampled`: the pacer's bound reads no bytes handed out.
    sabotage_freerow: bool,
    sabotage_unsampled: bool,
    /// `PHEAP_SABOTAGE=runstart`: the search for a run does not go back to the
    /// pages freed since the last one (`PHEAP_VERIFY` must report it).
    sabotage_runstart: bool,
    /// `PHEAP_SABOTAGE=sweepcursor`: the sweep takes the cursor of a page with cells of
    /// the open window back to its start (`PHEAP_VERIFY` must report it).
    sabotage_sweepcursor: bool,
    /// `PHEAP_SABOTAGE=freefirst`: births take free pages first, whatever the pool holds
    /// (the control of R-GAPS-NEED, [`Heap::order_pages`]).
    sabotage_freefirst: bool,
    /// `PHEAP_SABOTAGE=edge`: a young collection's mark stops at a survivor
    /// as if it were old (the cell is neither marked nor scanned). Read only
    /// where a survivor is promoted, never on the path of another edge.
    sabotage_edge: bool,
    madvise_calls: u64,
    madvise_bytes: u64,
    /// Which rule sizes the young window (`PHEAP_YOUNG`), and the rule's two state words:
    /// `new_live_cells` of the last young collection and of the one before it.
    young_rule: YoungRule,
    young_reads: [usize; 2],
    /// R-ONE-TRACE ([`expected_old_bytes`]): the last two readings, the newest first, of the
    /// share of a window's bytes that survived it, and of the share of survivors that survived
    /// again. `window_at_full`: the bytes handed out before the full collection now running.
    stay_new: [Option<f64>; 2],
    stay_again: [Option<f64>; 2],
    window_at_full: usize,
    /// `PHEAP_SABOTAGE` words of R-ONE-TRACE: `stay` (every young byte is expected to stay),
    /// `fullread` (a full collection records no reading), `heldbound` (the young window is not
    /// bounded by the data held), `committed` (the committed-bytes trigger stays on).
    sabotage_stay: bool,
    sabotage_fullread: bool,
    sabotage_heldbound: bool,
    /// `PHEAP_SABOTAGE=oldroom`: old and external births never use up the published
    /// answer "nothing is due" (R-OLD-ROOM taken away).
    sabotage_oldroom: bool,
    sabotage_committed: bool,
    /// Pages claimed from the pool (small pages and large runs)
    /// since the last collection.
    pool_taken: usize,
    /// `PHEAP_POISON`: freed cells are overwritten or made inaccessible and never
    /// handed out again (pheap/poison.rs); the zombie runs; counters for the exit line.
    poison: bool,
    /// `PHEAP_STRESS=everyslow` (tests): a young collection is due at every allocation slow
    /// path that finds young bytes handed out since the last collection.
    stress_every_slow: bool,
    /// `PHEAP_STRESS=everyalloc`: runs hold one cell, so every birth of a small cell is a slow
    /// path ([`stress_due`]); the runs opened since the last collection, and the collections
    /// finished when that count began.
    stress_every_alloc: bool,
    /// `PHEAP_STRESS=everyentry`, a form of the one above: compiled code keeps its inline
    /// births, and every runtime entry that may collect does ([`trigger_asked`],
    /// [`reopen_runs`]). Then `stress_runs` counts those entries, not runs. The classes
    /// that had a run open, a bit each, and the runs opened.
    stress_every_entry: bool,
    stress_classes: u32,
    stress_opened: u64,
    stress_runs: u64,
    stress_runs_since: u64,
    zombies: Vec<usize>,
    /// This collection ends a marking cycle: a cell is reached when the
    /// marker's row says so ([`Page::reached`]).
    judge: bool,
    /// Bases of the regions with unswept pages, and of those left with only
    /// pages whose dead cells owe a finalize hook (`sweep.rs`).
    sweep_plain: Vec<usize>,
    /// The name table still holds names of dead cells ([`sweep::names`]).
    names_unjudged: bool,
    sweep_hooks: Vec<usize>,
    /// External and large bytes born since the last step that could pay for them
    /// ([`sweep::pay`]), and the bytes the sweep gave back in that step.
    sweep_owed: usize,
    /// Pages swept per page born ([`sweep::finish_end`]).
    sweep_rate: usize,
    sweep_given: usize,
    /// Quarantined memory in the order it was freed, `(first page, pages, large)`,
    /// and how many pages of it are kept (`poison::release_oldest`).
    quarantined: std::collections::VecDeque<(usize, usize, bool)>,
    quarantined_pages: usize,
    quarantine_limit: usize,
    poison_stats: [u64; 7],
    /// Bytes `PHEAP_POISON` made inaccessible (whole OS pages).
    poison_protected: u64,
    /// The full marker (`cmark`).
    cm: cmark::Cm,
}

/// What a young collection measured (the readings
/// main's nursery policy takes from its copying minor).
#[derive(Clone, Copy)]
pub struct YoungOutcome {
    /// Bytes handed to the allocation states and young large runs between
    /// the previous collection and this one (what the trigger compared).
    pub allocated_bytes: usize,
    /// Bytes of the survivors the previous young collection left (they were
    /// young, with one survival, when this one began).
    pub entry_survivor_bytes: usize,
    /// Cells born since the previous collection that this one reached: the
    /// survivors it leaves.
    pub new_live_bytes: usize,
    pub new_live_cells: usize,
    /// Survivors this collection reached again: old now.
    pub promoted_bytes: usize,
    pub promoted_cells: usize,
    /// Pages the window before this collection took from the pool.
    pub pool_pages: usize,
    /// What the collection did, in counts. Cells the trace drained from its worklist and
    /// slots it read (remembered parents' slots included); remembered entries at its begin; pages the
    /// page pass visited and pages it freed (small pages, and the pages of young large runs); the
    /// bytes of large runs among `new_live_bytes` and among `promoted_bytes`.
    pub traced_cells: usize,
    pub traced_slots: usize,
    pub remset_len: usize,
    pub pages_passed: usize,
    pub pages_freed: usize,
    pub large_new_bytes: usize,
    pub large_promoted_bytes: usize,
}

/// The trace drained one cell / read one slot.
#[inline]
pub fn note_traced_cell() {
    heap().outcome.traced_cells += 1;
}
#[inline]
pub fn note_traced_slot() {
    heap().outcome.traced_slots += 1;
}

impl YoungOutcome {
    const NONE: Self = Self {
        allocated_bytes: 0,
        entry_survivor_bytes: 0,
        new_live_bytes: 0,
        new_live_cells: 0,
        promoted_bytes: 0,
        promoted_cells: 0,
        pool_pages: 0,
        traced_cells: 0,
        traced_slots: 0,
        remset_len: 0,
        pages_passed: 0,
        pages_freed: 0,
        large_new_bytes: 0,
        large_promoted_bytes: 0,
    };
}

/// The rule that sizes the young window. Default: [`YoungRule::Trace3`] (unit tests: `Inherited`).
/// `PHEAP_YOUNG=trace3|trace|trace2|inherited|<n>` selects one by word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum YoungRule {
    /// R-YOUNG-TRACE ([`trace_window_bytes`]).
    Trace,
    /// The same readings with no upper bound ([`trace2_window_bytes`]).
    Trace2,
    /// THE DEFAULT. The smallest space-time product ([`trace3_window_bytes`]).
    Trace3,
    /// Main's ladder (gc/tenuring.rs).
    Inherited,
    /// A fixed number of regions (measurement dial).
    Regions(usize),
}

/// THE YOUNG-SIZE RULE (R-YOUNG-TRACE). A young collection pays one unit per page it passes
/// and one per cell it traces. The page part is the same per allocated byte at any window; the trace
/// part repeats per collection. So the next window gets as many pages as the collection had cells to
/// trace that were born in the window that just ended (`YoungOutcome::new_live_cells`; a large run is
/// one cell): little survives -> a small window, much survives -> a larger one (more time to die
/// before the next look).
/// R2: `reads` holds the last two readings and the smaller one counts, so one burst (a stage load,
/// one set-up phase) does not set the window by itself.
/// R3: never below one region (the unit in which the heap takes and returns memory), never above
/// `old_bytes` (the bytes of the old generation as the heap counts them: promotions add, a full
/// collection recounts): the young generation is never larger than the old one. Where the two bounds
/// cross (an old generation below one region) the lower bound holds.
/// No constants beyond the page and the region size, no times, no survivor bytes.
pub fn trace_window_bytes(reads: [usize; 2], old_bytes: usize) -> usize {
    reads[0]
        .min(reads[1])
        .saturating_mul(PAGE)
        .min(old_bytes)
        .max(region::REGION)
}

/// Main's ladder sizes the young window (`PHEAP_YOUNG=inherited`; `young_window_bytes` is `None`):
/// the one rule that reads the collector's fixed-cost clock (`gc::tenuring::note_minor_fixed_cost`).
pub fn young_rule_inherited() -> bool {
    let h = heap();
    h.read_env();
    h.young_rule == YoungRule::Inherited
}

/// `PHEAP_YOUNG=trace2`: R1 and R2 of [`trace_window_bytes`] and the lower bound; NO upper bound.
/// The window is what the cells ask for. Time never asks for less; what this costs is memory.
pub fn trace2_window_bytes(reads: [usize; 2]) -> usize {
    reads[0]
        .min(reads[1])
        .saturating_mul(PAGE)
        .max(region::REGION)
}

/// THE DEFAULT RULE (also `PHEAP_YOUNG=trace3`): the window with the smallest space-time product.
/// Per window the collector passes W pages and reaches c cells (R1's units: one page = one cell), so its
/// work per page allocated is 1 + c/W. The heap holds `held` pages of data plus the window. The product
/// (held + W)(1 + c/W) = held + W + c + held*c/W has one minimum, at W = sqrt(held * c): a smaller window
/// re-traces the young cells too often, a larger one holds more garbage than the tracing it saves.
/// c = the smaller of the last two readings (R2). `held_bytes` = old bytes + the bytes of the survivors
/// the last young collection left; never below one region, the unit in which the heap takes memory.
/// The window itself is never below one region. No constants beyond the page and the region size.
pub fn trace3_window_bytes(reads: [usize; 2], held_bytes: usize) -> usize {
    let cells = reads[0].min(reads[1]);
    let held_pages = held_bytes.max(region::REGION) / PAGE;
    let pages = (cells as f64 * held_pages as f64).sqrt() as usize;
    pages.saturating_mul(PAGE).max(region::REGION)
}

/// What [`young_window_bytes`] is at least, where that is known without working it out:
/// under the default rule, outside the stress modes that shorten its windows.
#[inline]
pub fn young_window_floor() -> Option<usize> {
    let h = heap();
    #[cfg(feature = "pheap-audit")]
    if audit::every_alloc() {
        return None;
    }
    (h.env_read
        && h.young_rule == YoungRule::Trace3
        && !h.stress_every_alloc
        && !h.stress_every_slow)
        .then_some(region::REGION)
}

/// The young window in bytes handed out (`Heap::young_bytes`), by the rule in force.
/// `None`: main's ladder decides (`PHEAP_YOUNG=inherited`).
pub fn young_window_bytes() -> Option<usize> {
    let h = heap();
    h.read_env();
    #[cfg(feature = "pheap-audit")]
    if audit::every_alloc() {
        // Due now, or asked again at the next birth.
        return Some(if audit::due() { 1 } else { h.young_bytes + 1 });
    }
    if h.stress_every_alloc {
        // Due now, or asked again at the next birth.
        return Some(if stress_due(h) { 1 } else { h.young_bytes + 1 });
    }
    if h.stress_every_slow {
        // `PHEAP_STRESS=everyslow`: `young_due` sends every slow path to the trigger, and the
        // trigger finds the window spent as soon as anything young was handed out.
        return Some(1);
    }
    match h.young_rule {
        YoungRule::Trace => Some(trace_window_bytes(h.young_reads, h.old_bytes)),
        YoungRule::Trace2 => Some(trace2_window_bytes(h.young_reads)),
        YoungRule::Trace3 => Some(trace3_window(h, 0)),
        YoungRule::Inherited => None,
        YoungRule::Regions(n) => Some(n * region::REGION),
    }
}

/// The default rule's window. `rise`: at least what it is after any growth of the old
/// reading up to `rise` bytes, with no collection in between. The rule grows with the
/// data held; the room left to the ceiling and the room of the cycle to come
/// ([`due_window`]) shrink.
fn trace3_window(h: &Heap, rise: usize) -> usize {
    let held = h.old_bytes + h.outcome.new_live_bytes;
    let window = trace3_window_bytes(h.young_reads, held);
    if h.sabotage_heldbound {
        return window;
    }
    let ceiling = crate::gc::gc_trigger_absolute_ceiling_bytes();
    let mut window = window.min(held_bound_bytes(held, ceiling.saturating_sub(rise)));
    if h.cm.on {
        window = due_window(h, window, rise);
    }
    window.max(region::REGION)
}

/// R-OLD-ROOM, the young half: the window is sized by the old bytes too. A `limit` that
/// `in_use` is below, and the part of `room` it holds for: neither is more than the
/// ladder's own answer while the old reading rises by less than the second.
pub fn young_limit_over(in_use: usize, limit: usize, room: usize) -> (usize, usize) {
    match young_window_floor() {
        // The floor, whatever is held; main's ladder, which reads no old bytes.
        Some(floor) if in_use < floor => (limit, room),
        None if !young_window_is_own() => (limit, room),
        Some(_) => {
            let h = heap();
            let mut room = room.min(limit);
            while room >= PAGE {
                let least = trace3_window(h, room).min(limit);
                if in_use < least {
                    return (least, room);
                }
                room /= 4;
            }
            (limit, 0)
        }
        None => (limit, 0),
    }
}

/// `bytes` of an old cell were born: the old reading rose.
#[inline]
fn old_born(bytes: usize) {
    if young_enabled() {
        crate::gc::trigger_watermark::old_rose(bytes);
    } else {
        // The control arm's reading is old and young as one number.
        crate::gc::trigger_watermark::retire_trigger_watermark();
    }
}

/// `PHEAP_SABOTAGE=oldroom`.
pub(crate) fn sabotage_oldroom() -> bool {
    heap().sabotage_oldroom
}

/// R-ONE-TRACE, the window half: the most a young window may hold when `held` bytes of data are
/// in the heap. Up to the trigger ceiling the heap may fill the ceiling; above it the window is at
/// most the data held, so the number of windows of a growing heap follows its doublings. It is
/// also what a wrong [`trace3_window_bytes`] guess can cost: one such window of garbage.
pub fn held_bound_bytes(held: usize, ceiling: usize) -> usize {
    held.max(ceiling.saturating_sub(held))
}

/// R-DUE-WINDOW: `window`, where the survivors of the last collection alone make the next one
/// a full. Without the marker that full frees what died old at the end of the window. With it
/// a cycle starts there, and the dead are held until it ends: for as many births more as the
/// cycle has room for. So the window ends that much earlier, and the dead come back after the
/// same births.
fn due_window(h: &Heap, window: usize, rise: usize) -> usize {
    let survivors = h.outcome.new_live_bytes;
    // In an open cycle the full is under way, and ends by its own pace.
    if survivors == 0 || h.cm.phase != cmark::Phase::Idle || cmark::sabotaged2(cmark::S2_DUEHELD) {
        return window;
    }
    let again = survivors as f64 * smaller_reading(h.stay_again).unwrap_or(1.0);
    if !crate::gc::survivors_alone_make_full_due((again as usize).saturating_add(rise)) {
        return window;
    }
    window.saturating_sub(cmark::next_room(h, rise))
}

/// Does this heap's own rule size the young window and leave no part to the
/// committed-bytes trigger?
pub fn young_window_governs() -> bool {
    ALL_CELLS_PAGED && young_window_is_own() && !heap().sabotage_committed
}

/// Is [`young_window_bytes`] `Some`? The rule in force says so without the size.
pub fn young_window_is_own() -> bool {
    let h = heap();
    h.read_env();
    #[cfg(feature = "pheap-audit")]
    if audit::every_alloc() {
        return true;
    }
    h.stress_every_alloc || h.stress_every_slow || h.young_rule != YoungRule::Inherited
}

/// The smaller of the readings taken so far (R2 of [`trace_window_bytes`]).
fn smaller_reading(reads: [Option<f64>; 2]) -> Option<f64> {
    reads.into_iter().flatten().reduce(f64::min)
}

/// R-ONE-TRACE, the merge half: the bytes a young collection run now is expected to leave for
/// the old generation: the survivors of the last one and the share of the window that survives,
/// times the share of survivors that survives again. Before the first reading nothing is expected
/// of a window, and every survivor is expected to stay.
/// `None` where main's ladder sizes the window.
pub fn expected_old_bytes() -> Option<usize> {
    if !young_window_is_own() {
        return None;
    }
    let h = heap();
    let stay = if h.sabotage_stay {
        1.0
    } else {
        smaller_reading(h.stay_new).unwrap_or(0.0)
    };
    let again = smaller_reading(h.stay_again).unwrap_or(1.0);
    let survivors = h.outcome.new_live_bytes as f64 + stay * h.young_bytes as f64;
    Some((survivors * again) as usize)
}

/// Unit tests of the collector (`gc::tests::one_trace`): the default rule on this thread, with
/// no reading taken yet.
#[cfg(test)]
pub(crate) fn test_rule_on() {
    let h = heap();
    h.read_env();
    h.young_rule = YoungRule::Trace3;
    h.young_reads = [0; 2];
    (h.stay_new, h.stay_again) = ([None; 2], [None; 2]);
    test_set_bytes(0, 0);
}

/// Unit tests of the collector: main's ladder sizes the window.
#[cfg(test)]
pub(crate) fn test_inherited_rule_on() {
    heap().young_rule = YoungRule::Inherited;
    crate::gc::trigger_watermark::retire_trigger_watermark();
}

/// Old bytes and the bytes of the last collection's survivors, as the rule reads them.
#[cfg(test)]
pub(crate) fn test_set_bytes(old: usize, survivors: usize) {
    heap().old_bytes = old;
    heap().outcome.new_live_bytes = survivors;
    crate::gc::trigger_watermark::retire_trigger_watermark();
}

#[cfg(test)]
pub(crate) fn test_set_reads(cells: usize) {
    heap().young_reads = [cells; 2];
}

#[cfg(test)]
pub(crate) fn test_set_young_bytes(bytes: usize) {
    heap().young_bytes = bytes;
}

/// Young and full collections finished on this thread.
#[cfg(test)]
pub(crate) fn test_collections() -> (u64, u64) {
    (heap().youngs, heap().fulls)
}

/// The two readings the rule holds (trace line).
#[cfg(test)]
pub fn young_reads() -> [usize; 2] {
    heap().young_reads
}

/// What the last young collection measured.
pub fn young_outcome() -> YoungOutcome {
    heap().outcome
}

/// After a young collection, return the free regions the next
/// window (nursery limit `limit_bytes`) cannot reach (`Heap::return_surplus`),
/// and choose the pages that window takes first (`Heap::order_pages`).
pub fn return_surplus(limit_bytes: usize) {
    let h = heap();
    h.read_env();
    h.return_surplus(limit_bytes);
    h.order_pages(Some(limit_bytes));
}

/// After a full collection, unmap the empty regions the next window (nursery
/// limit `next_limit`) cannot reach; None: all of them (`Heap::release_empty`).
/// Then choose the pages that window takes first (`Heap::order_pages`).
pub fn release_empty(next_limit: Option<usize>) {
    let h = heap();
    h.read_env();
    h.release_empty(next_limit);
    h.order_pages(next_limit);
}

/// Regions returned to the system so far (`madvise` calls).
pub fn returned_regions() -> u64 {
    heap().madvise_calls
}

/// The free pages of the region at `base`, handed over by a young collection, go
/// to the system (any thread; `gc::give_back`).
pub(crate) fn give_pages(base: usize) {
    Region(base).give_pages();
}

struct HeapCell(UnsafeCell<Heap>);
unsafe impl Sync for HeapCell {}

#[thread_local]
static HEAP: HeapCell = HeapCell(UnsafeCell::new(Heap {
    regions: Vec::new(),
    queues: [const { Vec::new() }; STATES],
    young_large: Vec::new(),
    remset: Vec::new(),
    mode: Mode::Idle,
    pool_hint: 0,
    run_starts: Vec::new(),
    freed_from: 0,
    young_bytes: 0,
    born: 0,
    born_large: 0,
    large_after_full: 0,
    young_budget: usize::MAX,
    trigger_owed: false,
    old_bytes: 0,
    old_after_full: 0,
    committed: 0,
    peak: [0; 6],
    gaps_first: false,
    #[cfg(test)]
    gaps_forced: None,
    verify: false,
    env_read: false,
    map_calls: 0,
    unmap_calls: 0,
    fulls: 0,
    youngs: 0,
    remset_max: 0,
    outcome: YoungOutcome::NONE,
    old_at_begin: 0,
    births_in_gc: 0,
    sabotage_births: false,
    sabotage_dirty: false,
    sabotage_slotbit: false,
    sabotage_pageslots: false,
    sabotage_record: false,
    sabotage_freerow: false,
    sabotage_unsampled: false,
    sabotage_runstart: false,
    sabotage_sweepcursor: false,
    sabotage_freefirst: false,
    sabotage_edge: false,
    madvise_calls: 0,
    madvise_bytes: 0,
    young_rule: if cfg!(test) {
        YoungRule::Inherited
    } else {
        YoungRule::Trace3
    },
    young_reads: [0; 2],
    stay_new: [None; 2],
    stay_again: [None; 2],
    window_at_full: 0,
    sabotage_stay: false,
    sabotage_fullread: false,
    sabotage_heldbound: false,
    sabotage_oldroom: false,
    sabotage_committed: false,
    pool_taken: 0,
    poison: false,
    stress_every_slow: false,
    stress_every_alloc: false,
    stress_every_entry: false,
    stress_classes: 0,
    stress_opened: 0,
    stress_runs: 0,
    stress_runs_since: 0,
    zombies: Vec::new(),
    judge: false,
    sweep_plain: Vec::new(),
    names_unjudged: false,
    sweep_hooks: Vec::new(),
    sweep_owed: 0,
    sweep_rate: 1,
    sweep_given: 0,
    quarantined: std::collections::VecDeque::new(),
    quarantined_pages: 0,
    quarantine_limit: poison::QUARANTINE_PAGES,
    poison_stats: [0; 7],
    poison_protected: 0,
    cm: cmark::Cm::NEW,
}));

/// This thread's heap. Callers keep the borrow short: never across a callback.
#[inline]
fn heap() -> &'static mut Heap {
    let cell = crate::native_tls_addr!(HEAP, HeapCell, |hot| hot.pheap_heap);
    // SAFETY: this thread's const-initialised, non-dropping static (or the
    // hot cache's copy of its address), valid for the thread's life.
    unsafe { &mut *(*cell).0.get() }
}

/// [`HEAP`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn heap_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(HEAP) as *mut u8
}

/// [`PERRY_PHEAP_STATES`]'s address on this thread, for `HotTls::fill`.
pub(crate) fn states_hot_addr() -> *mut u8 {
    std::ptr::addr_of!(PERRY_PHEAP_STATES) as *mut u8
}

/// This thread's [`PERRY_PHEAP_STATES`], for compiled code whose image has no
/// fixed offset to it (every target but an ELF executable). The address holds
/// for the thread's life; the caller keeps it for one activation. A leaf.
#[unsafe(no_mangle)]
pub extern "C" fn js_pheap_states() -> *mut u8 {
    #[cfg(feature = "external-gc")]
    assert!(
        !crate::gc::host_active(),
        "standalone arena operation under external GC"
    );
    state(0) as *mut u8
}

#[inline]
fn state(id: usize) -> *mut ClassState {
    let states = crate::native_tls_addr!(PERRY_PHEAP_STATES, States, |hot| hot.pheap_states);
    // SAFETY: as in `heap`; callers pass `id < STATES`.
    unsafe { ((*states).0.get() as *mut ClassState).add(id) }
}

/// [`state`] and [`heap`] in one look at this thread's cache: on Apple each
/// look costs as much as the bump it serves. None until the cache is filled.
#[inline(always)]
fn state_and_heap(id: usize) -> Option<(*mut ClassState, &'static Heap)> {
    #[cfg(all(
        target_vendor = "apple",
        target_arch = "aarch64",
        target_pointer_width = "64"
    ))]
    {
        let hot = crate::tls_hot::hot_if_published()?;
        // SAFETY: the published cache holds the addresses of `state` and `heap`.
        unsafe {
            let states = hot.pheap_states as *mut ClassState;
            Some((
                states.add(id),
                &*(*(hot.pheap_heap as *const HeapCell)).0.get(),
            ))
        }
    }
    #[cfg(not(all(
        target_vendor = "apple",
        target_arch = "aarch64",
        target_pointer_width = "64"
    )))]
    Some((state(id), heap()))
}

/// The bump state generated code uses for `class`, for tests that place births
/// the way it does.
#[cfg(all(
    test,
    any(perry_gc_instruments, all(target_arch = "x86_64", target_os = "linux"))
))]
pub(crate) fn class_state(class: u8) -> *mut ClassState {
    state(class as usize)
}

#[inline]
fn flags_of(header: *mut u8) -> *mut u8 {
    unsafe { header.add(1) }
}

impl Heap {
    fn read_env(&mut self) {
        if !crate::pheap::SWITCHES {
            return;
        }
        if !self.env_read {
            self.env_read = true;
            self.cm.read_env();
            self.verify |= crate::gc::env_flag_enabled("PHEAP_VERIFY");
            let sabotage = scan::sabotage_words();
            self.sabotage_births |= sabotage.contains(&"births");
            self.sabotage_edge |= sabotage.contains(&"edge");
            self.sabotage_dirty |= sabotage.contains(&"dirtybit");
            self.sabotage_slotbit |= sabotage.contains(&"slotbit");
            self.sabotage_pageslots |= sabotage.contains(&"pageslots");
            self.sabotage_record |=
                self.sabotage_dirty || self.sabotage_slotbit || self.sabotage_pageslots;
            self.sabotage_freerow |= sabotage.contains(&"freerow");
            self.sabotage_unsampled |= sabotage.contains(&"unsampled");
            self.sabotage_runstart |= sabotage.contains(&"runstart");
            self.sabotage_sweepcursor |= sabotage.contains(&"sweepcursor");
            self.sabotage_freefirst |= sabotage.contains(&"freefirst");
            self.sabotage_stay |= sabotage.contains(&"stay");
            self.sabotage_fullread |= sabotage.contains(&"fullread");
            self.sabotage_heldbound |= sabotage.contains(&"heldbound");
            self.sabotage_oldroom |= sabotage.contains(&"oldroom");
            self.sabotage_committed |= sabotage.contains(&"committed");
            if let Ok(v) = std::env::var("PHEAP_YOUNG") {
                self.young_rule = match (v.as_str(), v.parse::<usize>()) {
                    ("trace", _) => YoungRule::Trace,
                    ("trace2", _) => YoungRule::Trace2,
                    ("trace3", _) => YoungRule::Trace3,
                    ("inherited", _) | (_, Ok(0)) => YoungRule::Inherited,
                    (_, Ok(n)) => YoungRule::Regions(n),
                    _ => self.young_rule,
                };
            }
            self.poison |= crate::gc::env_flag_enabled("PHEAP_POISON");
            for word in stress_words() {
                // An audit build runs `everyalloc` by its own schedule (`pheap::audit`).
                let every_alloc = word == "everyalloc" && cfg!(not(feature = "pheap-audit"));
                let every_entry = word == "everyentry";
                self.stress_every_alloc |= every_alloc || every_entry;
                self.stress_every_entry |= every_entry;
                self.trigger_owed |= every_entry;
                self.stress_every_slow |= word == "everyslow";
            }
        }
    }
}

/// Does this build read the collector's debugging switches (`PHEAP_*`) and carry what they
/// start: the verifiers, the poison, the stress schedule, the sabotage words, the comparison
/// with root records, the reports? A wasm module is downloaded and has none of them, unless its
/// archive is built to test the collector (`gc-instruments`, `wasm-image-selftest`).
pub const SWITCHES: bool = cfg!(any(
    not(target_arch = "wasm32"),
    perry_gc_instruments,
    feature = "wasm-image-selftest",
    feature = "pheap-audit"
));

/// Every `PHEAP_STRESS` word.
const STRESS_WORDS: [&str; 3] = ["everyslow", "everyalloc", "everyentry"];

/// The words `PHEAP_STRESS` names.
fn stress_words() -> Vec<&'static str> {
    let named = std::env::var("PHEAP_STRESS").unwrap_or_default();
    scan::known_words("PHEAP_STRESS", &named, &STRESS_WORDS)
}

/// Does this run name a stress schedule?
#[cfg(all(feature = "wasm-image-selftest", target_family = "wasm"))]
pub(crate) fn stress_named() -> bool {
    !stress_words().is_empty()
}

/// `PHEAP_STRESS=everyalloc` collects at every birth of a small cell for this many collections,
/// then at every second one for as many, then at every fourth: a long program ends too.
const STRESS_STEP: u64 = 10_000;

/// Is a collection due by the `everyalloc` schedule?
fn stress_due(h: &Heap) -> bool {
    SWITCHES
        && h.stress_every_alloc
        && h.stress_runs >= 1 << ((h.youngs + h.fulls) / STRESS_STEP).min(40)
}

/// `everyentry`: how many cells the run holds that is opened now. Few, so that a birth of
/// compiled code soon needs the runtime again, and more than one, so that it has inline births.
/// Two or three by the Thue-Morse sequence, which has no period: no loop has the same birth of
/// its body on the slow path each time round.
fn stress_run_cells(h: &mut Heap) -> usize {
    h.stress_opened += 1;
    2 + (h.stress_opened.count_ones() & 1) as usize
}

/// `everyentry`, after a collection, which closes every run: the classes that had one get
/// a new one. Otherwise the next birth of each class would be a runtime entry again, and a
/// loop that gives birth to two classes in turn would have no inline birth at all.
pub fn reopen_runs() {
    let h = heap();
    if !SWITCHES || !h.stress_every_entry || h.mode != Mode::Idle {
        return;
    }
    let mut classes = h.stress_classes;
    while classes != 0 {
        let id = classes.trailing_zeros() as usize;
        classes &= classes - 1;
        alloc::open_if_closed(id);
    }
}

/// The `everyalloc` schedule: a run of one cell was opened.
fn note_stress_run(h: &mut Heap) {
    let collections = h.youngs + h.fulls;
    if h.stress_runs_since != collections {
        (h.stress_runs_since, h.stress_runs) = (collections, 0);
    }
    h.stress_runs += 1;
}

/// Under `PHEAP_STRESS=everyalloc` one collection in this many is a full: a young collection
/// frees no old cell, so it cannot show that one was lost.
const STRESS_FULL_EVERY: u64 = 16;

/// Does the stress schedule want the collection that is asked for to be a full?
pub(crate) fn stress_full_due() -> bool {
    if !crate::pheap::SWITCHES {
        return false;
    }
    let h = heap();
    h.stress_every_alloc && (h.youngs + h.fulls) % STRESS_FULL_EVERY == STRESS_FULL_EVERY - 1
}

/// Generation of a cell.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Gen {
    /// Allocated since the last collection.
    New,
    /// Lived through one young collection.
    Survivor,
    Old,
}

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub header: *mut u8,
    /// Bytes of the cell from its header (the object's own size is in the header).
    pub bytes: usize,
    /// Meaningful between collections; during one, a reached new cell reads as `New`.
    pub generation: Gen,
    pub large: bool,
    /// The cell is of a kind with a finalize hook.
    pub finalize: bool,
}

/// Which collection is asking for roots.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Young,
    Full,
}

/// What [`collect_young`] and [`collect_full`] need from the runtime.
pub trait Host {
    /// Report every root value. A value that is not a header of this heap is ignored.
    fn roots(&mut self, kind: Kind, visit: &mut dyn FnMut(usize));
    /// Report `(slot address, value)` for every reference slot of `cell` whose
    /// address lies in `[lo, hi)`. `cell` is a header of this heap or a
    /// remembered parent outside it.
    fn trace(&mut self, cell: *mut u8, lo: usize, hi: usize, visit: &mut dyn FnMut(usize, usize));
    /// A cell of a finalize kind died. Called once per cell, before its memory is reused.
    fn finalize(&mut self, cell: *mut u8);
}

fn generation(mark: bool, age: bool) -> Gen {
    match (mark, age) {
        (true, true) => Gen::Old,
        (false, true) => Gen::Survivor,
        _ => Gen::New,
    }
}

fn large_cell(run: usize) -> Cell {
    let s = unsafe { *run_state(run) };
    Cell {
        header: (run + LARGE_HDR) as *mut u8,
        bytes: run_pages(run) * PAGE - LARGE_HDR,
        generation: generation(s & L_MARK != 0, s & L_AGE != 0),
        large: true,
        finalize: s & L_FINALIZE != 0,
    }
}

/// THE COLLECTOR IS OFF. This is the one switch: every
/// trigger and every explicit collection request tests it and does nothing
/// (`gc::policy::manual_collect::gc_blocked_by_unsafe_zone`, the collection
/// entry points of `gc/mod.rs`), the old-to-young record is dropped
/// (`gc::barrier::remember_old_to_young_slot`), and code that only a
/// collection may run ends in [`collector_only`]. It is off by default.
///
/// The switch is an exported word read at run time, not a constant: a
/// constant lets the optimizer delete the whole collector from the archive,
/// and the GC effects table (`scripts/gc_call_effects`) would then describe a
/// runtime in which no call can collect. Programs compiled against this build
/// keep what a collecting build needs.
#[unsafe(no_mangle)]
pub static PERRY_PHEAP_COLLECTION_OFF: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(false);

#[inline(always)]
pub fn collection_off() -> bool {
    PERRY_PHEAP_COLLECTION_OFF.load(core::sync::atomic::Ordering::Relaxed)
}

/// ONLY FULL COLLECTIONS. Read where a request for a
/// young (minor) or sliced collection is turned into the stop-the-world full
/// (`gc::gc_collect_minor_with_trigger_inner`, `gc_budgeted_start_blocked`),
/// where the block-persistence pass is skipped, and where the trigger input
/// is the whole page heap (`arena::old_gen_in_use_bytes`). Young collections turn it
/// off. A run-time word for the reason given at `PERRY_PHEAP_COLLECTION_OFF`.
#[unsafe(no_mangle)]
pub static PERRY_PHEAP_FULL_ONLY: core::sync::atomic::AtomicBool =
    core::sync::atomic::AtomicBool::new(true);

#[inline(always)]
pub fn full_only() -> bool {
    PERRY_PHEAP_FULL_ONLY.load(core::sync::atomic::Ordering::Relaxed)
}

/// YOUNG COLLECTIONS ARE ON. A minor request is the
/// page heap's young collection (`gc::gc_collect_minor_with_trigger_inner`)
/// and the old-growth rule reads `old_bytes` alone
/// (`arena::old_gen_in_use_bytes`). `PHEAP_NO_YOUNG=1` in the environment
/// gives the step-iii behaviour back (every minor request is a full): the
/// switch for telling a young-collection bug from anything else.
/// `full_only()` keeps its other meaning: no sliced cycle, no block
/// persistence, park and idle reclaim are synchronous fulls.
pub fn young_enabled() -> bool {
    static OFF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    !*crate::once_init::get_or_init(&OFF, || crate::gc::env_flag_enabled("PHEAP_NO_YOUNG"))
}

/// A young collection is between `begin_young` and `finish_young`.
pub fn young_collecting() -> bool {
    heap().mode == Mode::Young
}

/// Is `header` an allocated cell of this heap that is
/// not old after the collection now running (or, at idle, not old now)? Its
/// age bit decides, and a trace never changes an age bit: a new cell that is
/// reached becomes a survivor, which is still young.
pub fn stays_young(header: *mut u8) -> bool {
    is_cell_start(header as usize) && !pass::age_bit(header)
}

/// A collection cycle was dropped before its page pass.
/// A young collection cannot be undone (a reached survivor already carries
/// TENURED and its mark), a full neither once survivors exist (`begin_full`
/// cleared the marks that told old from survivor). So this is fatal, unless
/// the thread is already unwinding.
pub fn close_abandoned() {
    let h = heap();
    if h.mode == Mode::Idle {
        return;
    }
    if std::thread::panicking() {
        h.mode = Mode::Idle;
        return;
    }
    eprintln!("[pheap] FATAL: a collection was abandoned before its page pass");
    std::process::abort();
}

/// Every arena cell is a page-heap cell. The shared inline bump
/// state stays closed (`arena::inline::allocation_limit`).
pub const ALL_CELLS_PAGED: bool = true;

/// A path that parses the old block heap or its side metadata, which no cell
/// lives in any more. Reaching it means a user of block internals was missed.
#[cold]
#[inline(never)]
pub fn collector_only(what: &str) -> ! {
    panic!("pheap: `{what}` reached with the collector off (old block mechanism)");
}

/// The index of the allocation state at `state`, if it is one of
/// [`PERRY_PHEAP_STATES`] (generated code passes its state to the slow arm).
#[inline]
pub fn state_index(state: *const u8) -> Option<usize> {
    let off = (state as usize).wrapping_sub(self::state(0) as usize);
    (off < STATES * 64).then_some(off / 64)
}

/// `(old, large)` for the cell slot that holds `addr`, in the mapping whose
/// first region is `base` (the reservation's descriptor names it). None for
/// region and page headers, page tails and free pages. Reads heap memory
/// only, never this thread's state: the descriptor may belong to another
/// thread's heap. A slot is answered whether or not a cell is allocated in it.
pub fn slot_at(base: usize, addr: usize) -> Option<(bool, bool)> {
    let large = |run: usize| {
        let s = unsafe { *run_state(run) };
        (addr >= run + LARGE_HDR).then_some((s & L_MARK != 0 && s & L_AGE != 0, true))
    };
    if addr - base >= region::REGION {
        return large(base + PAGE);
    }
    let r = Region(base);
    let p = Region::page_index(addr);
    match r.kind(p) {
        K_SMALL => {
            let pg = Page::of(addr);
            let g = pg.geom();
            if addr - pg.0 < g.hdr_words as usize * 8 {
                return None;
            }
            let i = pg.slot_of(addr);
            if i >= g.nslots as usize {
                return None;
            }
            let (mark, age, _) = pg.bits(i);
            Some((mark && age, false))
        }
        K_LHEAD => large(addr & !(PAGE - 1)),
        region::K_LTAIL => large(r.page_addr(r.head(p))),
        _ => None,
    }
}

/// `slot_at(base, addr).is_some()` without the cell's
/// bits: is `addr` inside a cell slot of the mapping whose first region is
/// `base`? Heap memory only, as `slot_at`.
// The archive of web programs is built for size, where `inline` alone does not hold: this is
// the test of every word that may be a tracked header.
#[cfg_attr(target_arch = "wasm32", inline(always))]
#[cfg_attr(not(target_arch = "wasm32"), inline)]
pub fn is_cell_slot(base: usize, addr: usize) -> bool {
    if addr - base >= region::REGION {
        return addr >= base + PAGE + LARGE_HDR;
    }
    match Region(base).kind(Region::page_index(addr)) {
        K_SMALL => {
            let pg = Page::of(addr);
            let (g, at) = (pg.geom(), addr - pg.0);
            at >= g.hdr_words as usize * 8 && at < g.end as usize
        }
        K_LHEAD => addr & (PAGE - 1) >= LARGE_HDR,
        region::K_LTAIL => true,
        _ => false,
    }
}

/// The barrier reads a parent's generation from its
/// header. With the verifier on, a parent that is not the start of an
/// allocated cell is fatal.
#[inline]
pub fn check_barrier_parent(header: usize) {
    if heap().verify && !is_cell_start(header) {
        bad_barrier_parent(header);
    }
}

/// A panic, not a print and an abort: the store barriers are GC leaves by the
/// call graph, which cuts the panic entry on every target and cannot follow
/// the print machinery of the Windows standard library.
#[cold]
#[inline(never)]
fn bad_barrier_parent(header: usize) -> ! {
    panic!("[pheap-verify] FATAL: barrier parent header {header:#x} is not a cell start");
}

/// Does this thread's heap own `addr`?
#[inline]
pub fn contains(addr: usize) -> bool {
    heap().span_of(addr).is_some()
}

/// The allocated cell that holds `addr` (interior addresses included).
/// None for free cells, page and region headers and unused page tails.
pub fn cell_of(addr: usize) -> Option<Cell> {
    match heap().locate(addr)? {
        Loc::Small(pg) => {
            let g = pg.geom();
            let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
            if addr - pg.0 < hb {
                return None;
            }
            let i = pg.slot_of(addr);
            if i >= g.nslots as usize {
                return None;
            }
            let (mark, age, born) = pg.bits(i);
            if !(mark || age || born) {
                // Without a bit only a cell of the open run is allocated.
                let st = state(pg.state_id());
                let o = hb + i * bytes;
                let open = unsafe {
                    (*st).data as usize == pg.0 && o >= (*st).run_start && o < (*st).offset
                };
                if !open {
                    return None;
                }
            }
            Some(Cell {
                header: pg.slot_addr(i) as *mut u8,
                bytes,
                generation: generation(mark, age),
                large: false,
                finalize: pg.finalize(),
            })
        }
        Loc::Large(run) => (addr >= run + LARGE_HDR
            && unsafe { *run_state(run) } & poison::L_ZOMBIE == 0)
            .then(|| large_cell(run)),
    }
}

/// The cells an address names. `.0`: the allocated cell
/// whose slot holds `a` (its header address and every interior address
/// included; `cell_of`). `.1`: the allocated cell that ENDS at `a` (`a` is the
/// first byte after its slot: the next slot, the page tail, or the first byte
/// after a large run). A free slot, a page or region header and an address
/// in another thread's heap name nothing.
pub fn cells_named(a: usize) -> (Option<Cell>, Option<Cell>) {
    let ends = cell_of(a.wrapping_sub(8)).filter(|c| c.header as usize + c.bytes == a);
    (cell_of(a), ends)
}

/// Is `addr` the header of an allocated cell?
pub fn is_cell_start(addr: usize) -> bool {
    cell_of(addr).is_some_and(|c| c.header as usize == addr)
}

/// Is `addr` inside a cell that is not old? False outside the heap.
pub fn is_young_cell(addr: usize) -> bool {
    cell_of(addr).is_some_and(|c| c.generation != Gen::Old)
}

/// Is the cell with this header old? Valid for any `GcHeader`.
#[inline]
pub fn is_old(header: *mut u8) -> bool {
    unsafe { *flags_of(header) & GC_FLAG_TENURED != 0 }
}

/// A full collection is running and the cell with this header is old at its
/// end. `begin_full` cleared the marks, so the bit rows cannot say it for a
/// cell the trace has not reached yet; the header does.
#[inline]
pub fn old_in_full(header: usize) -> bool {
    heap().mode == Mode::Full && is_old(header as *mut u8)
}

/// The first page of the large run whose cell has this header, if it is one.
fn large_run_of(header: *mut u8) -> Option<usize> {
    let a = header as usize;
    let candidate =
        a & (PAGE - 1) == LARGE_HDR && unsafe { *flags_of(header) } & GC_FLAG_ARENA != 0;
    (candidate && contains(a)).then(|| a - LARGE_HDR)
}

/// Is the cell with this header a large run?
#[inline]
pub fn is_large_cell(header: *mut u8) -> bool {
    large_run_of(header).is_some()
}

#[cfg(test)]
thread_local! {
    /// Test sabotage: [`for_each_finalize_cell`] passes over one page.
    pub(crate) static SKIP_FINALIZE_PAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Call `f` for every allocated cell. Closes the open runs first. `f` must
/// not allocate or collect.
pub fn for_each_cell(f: &mut dyn FnMut(Cell)) {
    walk_cells::<false>(f);
}

/// [`for_each_cell`] for the cells whose kind has a finalize hook. Such a kind
/// is born only on FINALIZE pages and in runs with `L_FINALIZE`; no other page
/// is read.
pub fn for_each_finalize_cell(f: &mut dyn FnMut(Cell)) {
    walk_cells::<true>(f);
}

fn walk_cells<const FINALIZE: bool>(f: &mut dyn FnMut(Cell)) {
    #[cfg(test)]
    let mut skip = FINALIZE && SKIP_FINALIZE_PAGE.get();
    retire_all();
    let spans = heap().regions.clone();
    for s in spans {
        let r = Region(s.base);
        if s.n > 1 {
            let state = unsafe { *run_state(s.base + PAGE) };
            let swept_out = r.test(region::UNSWEPT, 1) && large::dead_unswept(state);
            let asked = !FINALIZE || state & L_FINALIZE != 0;
            if state & poison::L_ZOMBIE == 0 && !swept_out && asked {
                f(large_cell(s.base + PAGE));
            }
            continue;
        }
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL if !FINALIZE || r.test(region::FINALIZE, p) => {
                    #[cfg(test)]
                    if std::mem::take(&mut skip) {
                        p += 1;
                        continue;
                    }
                    let pg = Page(r.page_addr(p));
                    let g = pg.geom();
                    for w in 0..g.bw as usize {
                        let mut bits = unsafe { *pg.mark(w) | *pg.age(w) | *pg.born(w) };
                        // Of an unswept page's old cells the marker's row names the live ones.
                        if r.test(region::UNSWEPT, p) {
                            bits &= pg.live_at_end(w);
                        }
                        while bits != 0 {
                            let i = w * 64 + bits.trailing_zeros() as usize;
                            bits &= bits - 1;
                            let (mark, age, _) = pg.bits(i);
                            f(Cell {
                                header: pg.slot_addr(i) as *mut u8,
                                bytes: g.words as usize * 8,
                                generation: generation(mark, age),
                                large: false,
                                finalize: pg.finalize(),
                            });
                        }
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    let st = unsafe { *run_state(run) };
                    let dead = r.test(region::UNSWEPT, p) && large::dead_unswept(st);
                    if !dead && (!FINALIZE || st & L_FINALIZE != 0) {
                        f(large_cell(run));
                    }
                    p += run_pages(run) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
}

/// Bytes handed to the allocation states (and to young large runs) since the
/// last collection.
pub fn young_bytes_since_gc() -> usize {
    heap().young_bytes
}

/// The bytes of a run of `pages` pages that count as a large object: all of
/// them when its cell is above main's large-object size, else none.
#[inline]
fn large_share(pages: usize) -> usize {
    let bytes = pages * PAGE;
    if bytes > crate::gc::LARGE_OBJECT_THRESHOLD_BYTES {
        bytes
    } else {
        0
    }
}

/// At least [`born_bytes`]`.0`: the open runs count whole. The running value the
/// heap keeps where a run is opened or closed; one load.
#[inline]
pub(crate) fn handed_out_bytes() -> usize {
    heap().born
}

/// The share of large objects in [`born_bytes`]; one load.
#[inline]
pub(crate) fn born_large_bytes() -> usize {
    heap().born_large
}

/// Unit tests of the pacer: the verifier on this thread, and its sabotage.
#[cfg(test)]
pub(crate) fn test_verify_pacing(unsampled: bool) {
    let h = heap();
    h.read_env();
    (h.verify, h.sabotage_unsampled) = (true, unsampled);
}

/// `PHEAP_SABOTAGE=unsampled` is on for this thread.
#[inline]
pub(crate) fn sabotage_unsampled() -> bool {
    heap().sabotage_unsampled
}

/// `PHEAP_VERIFY` is on for this thread.
#[inline]
pub(crate) fn verifying() -> bool {
    if !crate::pheap::SWITCHES {
        return false;
    }
    heap().verify
}

/// Bytes at the end of the open runs that no birth has taken yet.
fn open_bytes() -> usize {
    // One look at the thread's address: an event-loop turn adds these up several times.
    let states = state(0);
    (0..STATES)
        .map(|id| unsafe { (*states.add(id)).limit - (*states.add(id)).offset })
        .sum()
}

/// `(bytes, large)`: every byte born on this thread's heap, and the share of
/// large objects. Monotonic: opening a run adds what [`open_bytes`] takes
/// off, and closing one gives both back.
pub fn born_bytes() -> (usize, usize) {
    let h = heap();
    (h.born - open_bytes(), h.born_large)
}

impl Heap {
    /// Bytes of the cells that lived through one young collection and are not
    /// old: neither `old_bytes` nor `young_bytes` holds them. While a young
    /// collection runs, those it has not yet made old.
    fn survivor_bytes(&self) -> usize {
        if self.mode == Mode::Young {
            let promoted = self.old_bytes.saturating_sub(self.old_at_begin);
            return self.outcome.entry_survivor_bytes.saturating_sub(promoted);
        }
        self.outcome.new_live_bytes
    }
}

/// See `Heap::survivor_bytes`.
pub fn survivor_bytes() -> usize {
    heap().survivor_bytes()
}

/// The bytes charged to cells of every age, the open runs whole.
pub fn occupied_bytes() -> usize {
    let h = heap();
    h.old_bytes + h.survivor_bytes() + h.young_bytes
}

/// The bytes of the cells handed out and not yet found dead (whole pages for
/// large runs). Every such cell lies in a mapped region and is counted once,
/// so this never exceeds [`committed_bytes`].
pub fn used_bytes() -> usize {
    occupied_bytes().saturating_sub(open_bytes())
}

/// Bytes of the large objects the last full collection kept.
pub fn large_bytes_after_full() -> usize {
    heap().large_after_full
}

/// Bytes of old cells (cell sizes; whole pages for large runs).
pub fn old_bytes() -> usize {
    heap().old_bytes
}

/// [`old_bytes`] as it was after the last full collection.
pub fn old_bytes_after_full() -> usize {
    heap().old_after_full
}

/// Bytes of address space mapped.
pub fn committed_bytes() -> usize {
    heap().committed
}

/// Is a collection running on this thread's heap?
#[inline]
pub fn collecting() -> bool {
    heap().mode != Mode::Idle
}

/// Would the next birth of `class` need new memory: a refill that its open
/// page cannot give?
#[inline(always)]
pub fn needs_page(class: u8, finalize: bool) -> bool {
    needs_refill(class, finalize) && !next_run_of_page(alloc::state_id(class, finalize))
}

/// Would the next birth of `class` need a refill? The runtime's collecting
/// entries run their trigger first when it would.
#[inline(always)]
pub fn needs_refill(class: u8, finalize: bool) -> bool {
    let st = state(alloc::state_id(class, finalize));
    heap().trigger_owed || unsafe { (*st).offset + classes::cell_bytes(class) > (*st).limit }
}

/// A birth that cannot collect took new memory: the next collecting birth asks.
#[inline]
pub fn owe_trigger() {
    heap().trigger_owed = true;
}

/// Does a birth that could not collect owe the trigger?
#[inline(always)]
pub fn trigger_owed() -> bool {
    heap().trigger_owed
}

/// The trigger is being asked now.
#[inline]
pub fn trigger_asked() {
    let h = heap();
    h.trigger_owed = false;
    if SWITCHES && h.stress_every_entry {
        // The next entry asks too, and no answer given before holds.
        h.trigger_owed = true;
        note_stress_run(h);
        crate::gc::trigger_watermark::retire_trigger_watermark();
    }
}

/// Run the structural checks after a collection when the verifier is on.
pub fn verify_after_collection() {
    if !crate::pheap::SWITCHES {
        return;
    }
    heap().read_env();
    if heap().verify {
        verify(When::AfterCollection, None);
    }
}

/// Is the verifier on (`PHEAP_VERIFY`)?
pub fn verify_enabled() -> bool {
    if !crate::pheap::SWITCHES {
        return false;
    }
    heap().read_env();
    heap().verify
}

/// The nursery budget: once [`young_bytes_since_gc`] reaches it, [`refill`]
/// and [`try_alloc_small`] decline until a collection.
pub fn set_young_budget(bytes: usize) {
    heap().young_budget = bytes;
}

/// Exit report: keep the page census of the collection start with
/// the most mapped bytes. Reads three counters per region.
pub(crate) fn note_peak() {
    let h = heap();
    if h.committed < h.peak[0] {
        return;
    }
    let (mut free, mut small, mut large) = (0usize, 0usize, 0usize);
    for s in h.regions.iter() {
        if s.n == 1 {
            let r = Region(s.base);
            unsafe {
                free += *r.count(region::C_FREE) as usize;
                small += *r.count(region::C_SMALL) as usize;
            }
        }
    }
    large += h.committed / classes::PAGE - free - small - h.regions.len();
    h.peak = [
        h.committed,
        free * classes::PAGE,
        small * classes::PAGE,
        large * classes::PAGE,
        h.young_bytes,
        h.old_bytes,
    ];
}

/// Is the nursery budget spent?
#[inline]
pub fn young_due() -> bool {
    let h = heap();
    #[cfg(feature = "pheap-audit")]
    if h.young_bytes > 0 && audit::due() {
        return true;
    }
    h.young_bytes >= h.young_budget
        || (h.young_bytes > 0 && (h.stress_every_slow || h.stress_every_entry || stress_due(h)))
}

/// Tests: free runs inside used pages before whole free pages (true), after
/// them (false), or as each collection decides (None, `Heap::order_pages`).
#[cfg(test)]
pub fn set_gaps_first(order: Option<bool>) {
    let h = heap();
    h.gaps_forced = order;
    h.gaps_first = order.unwrap_or(h.gaps_first);
}

/// Tests: switch the birth rule off (`PHEAP_SABOTAGE=births`).
pub fn set_sabotage_births(on: bool) {
    heap().sabotage_births = on;
}

/// Tests: stores leave the dirty bit of a large run's page unset
/// (`PHEAP_SABOTAGE=dirtybit`).
pub fn set_sabotage_dirty(on: bool) {
    let h = heap();
    (h.sabotage_dirty, h.sabotage_record) = (on, on);
}

/// Tests: stores leave a due slot's bit unset (`PHEAP_SABOTAGE=slotbit`), or
/// make every slot of its page due (`PHEAP_SABOTAGE=pageslots`).
#[cfg(test)]
pub fn set_sabotage_slots(slotbit: bool, pageslots: bool) {
    let h = heap();
    (h.sabotage_slotbit, h.sabotage_pageslots) = (slotbit, pageslots);
    h.sabotage_record = slotbit || pageslots;
}

/// Tests: `PHEAP_POISON`.
pub fn set_poison(on: bool) {
    heap().poison = on;
}

/// Tests: keep at most `pages` quarantined pages.
#[cfg(any(test, all(feature = "wasm-image-selftest", target_family = "wasm")))]
pub fn set_quarantine_limit(pages: usize) {
    heap().quarantine_limit = pages;
}

/// Run the verifier after every collection and at every refill; a failure
/// panics. Also set by `PHEAP_VERIFY`.
pub fn set_verify(on: bool) {
    heap().verify = on;
}

/// `[start, end)` of every mapping of this thread's heap.
pub fn mapped_ranges() -> Vec<(usize, usize)> {
    heap()
        .regions
        .iter()
        .map(|s| (s.base, s.base + s.n * region::REGION))
        .collect()
}

/// `PHEAP_VERIFY` or `PHEAP_EXIT_REPORT`: at thread exit run the structural checks and the header
/// contract of every cell (`ARENA` on every cell, `TENURED` exactly
/// on old cells, the object no larger than its cell), and print one line.
pub fn report_at_exit() {
    if !crate::pheap::SWITCHES {
        return;
    }
    #[cfg(feature = "pheap-audit")]
    audit::end();
    let h = heap();
    h.read_env();
    poison::report();
    // `PHEAP_EXIT_REPORT` alone checks at exit only (the refill-time checks
    // of `PHEAP_VERIFY` walk the whole heap at every refill).
    if !h.verify && !crate::gc::env_flag_enabled("PHEAP_EXIT_REPORT") {
        return;
    }
    verify(When::Mutator, None);
    let (mut cells, mut old, mut large, mut bytes) = (0usize, 0usize, 0usize, 0usize);
    let (mut unwritten, mut no_arena, mut tenured_wrong, mut oversize) = (0usize, 0, 0, 0);
    let (mut young_tenured, mut samples) = (0usize, Vec::new());
    for_each_cell(&mut |c| {
        cells += 1;
        bytes += c.bytes;
        old += (c.generation == Gen::Old) as usize;
        large += c.large as usize;
        let word = unsafe { *(c.header as *const u64) };
        if word == 0 {
            // A finalize cell whose header was never written.
            unwritten += 1;
            return;
        }
        let flags = unsafe { *flags_of(c.header) };
        no_arena += (flags & GC_FLAG_ARENA == 0) as usize;
        if (flags & GC_FLAG_TENURED != 0) != (c.generation == Gen::Old) {
            tenured_wrong += 1;
            // (object type, flags, cell bytes) of the first few, for the report.
            if samples.len() < 8 {
                samples.push((unsafe { *(c.header as *const u8) }, flags, c.bytes));
            }
            young_tenured += (c.generation != Gen::Old) as usize;
        }
        oversize += ((word >> 32) as usize > c.bytes) as usize;
    });
    eprintln!(
        "[pheap-exit] verify=ok cells={cells} old={old} large={large} cell_bytes={bytes} \
         committed={} unwritten={unwritten} no_arena_flag={no_arena} \
         tenured_mismatch={tenured_wrong} size_over_cell={oversize} \
         young_tenured={young_tenured} mismatch_type_flags_bytes={samples:x?} \
         fulls={} map_calls={} unmap_calls={} youngs={} remset_max={} births_in_gc={} madvise_calls={} madvise_bytes={} \
         peak_mapped={} peak_free_pages={} peak_small_pages={} peak_large={} peak_young={} peak_old={}",
        committed_bytes(),
        heap().fulls,
        heap().map_calls,
        heap().unmap_calls,
        heap().youngs,
        heap().remset_max,
        heap().births_in_gc,
        heap().madvise_calls,
        heap().madvise_bytes,
        heap().peak[0],
        heap().peak[1],
        heap().peak[2],
        heap().peak[3],
        heap().peak[4],
        heap().peak[5]
    );
    scan::report();
}

/// Give back everything this thread's heap holds. No cell may be used after.
pub fn thread_exit() {
    let h = heap();
    for s in std::mem::take(&mut h.regions) {
        region::unmap(s.base, s.n);
    }
    for q in h.queues.iter_mut() {
        *q = Vec::new();
    }
    h.young_large = Vec::new();
    h.zombies = Vec::new();
    h.quarantined.clear();
    h.quarantined_pages = 0;
    h.remset = Vec::new();
    h.mode = Mode::Idle;
    h.judge = false;
    (h.sweep_plain, h.sweep_hooks) = (Vec::new(), Vec::new());
    if std::mem::take(&mut h.names_unjudged) {
        crate::string::forget_name_judging();
    }
    cmark::thread_exit(h);
    h.pool_hint = 0;
    (h.run_starts, h.freed_from) = (Vec::new(), 0);
    h.gaps_first = false;
    h.young_bytes = 0;
    h.young_reads = [0; 2];
    (h.stay_new, h.stay_again) = ([None; 2], [None; 2]);
    h.old_bytes = 0;
    h.old_after_full = 0;
    h.committed = 0;
    h.born -= open_bytes();
    h.large_after_full = 0;
    for id in 0..STATES {
        unsafe { *state(id) = EMPTY };
    }
}
