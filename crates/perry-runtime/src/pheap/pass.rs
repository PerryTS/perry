//! Collections: marking, the page pass that ages cells in place, the walk
//! over dead cells of finalize kinds, and a driver for hosts without a trace
//! of their own.
//!
//! Young collection, per bitmap word of every visited page (touched since the
//! last collection, or holding a survivor): `age' = mark; mark' = mark & age`.
//! A reached new cell becomes a survivor, a reached survivor becomes old, an
//! unreached cell that is not old becomes free. Old cells carry their mark
//! bit between collections, so a young collection never frees them and stops
//! tracing at them. A full collection clears every mark first and ends with
//! `age' = mark`: what it reached is old, the rest is free.

use super::alloc::retire_all;
use super::classes::PAGE;
use super::large::{L_AGE, L_FINALIZE, L_FMARK, L_MARK, L_PINNED, LARGE_HDR, run_pages, run_state};
use super::page::{F_BIRTHS, F_PINNED, F_QUEUED, Page};
use super::region::{FINALIZE, K_LHEAD, K_SMALL, PAGES, PINNED, REGION, Region, SURVIVOR, TOUCHED};
use super::verify::{When, verify};
use super::{
    GC_FLAG_TENURED, Heap, Host, Kind, Mode, contains, flags_of, for_each_remembered, heap,
    is_cell_start, remset, remset_keep, state,
};
use std::sync::atomic::Ordering::Relaxed;

/// Result of [`set_mark`].
#[derive(Clone, Copy)]
pub struct Marked {
    /// The cell was already marked: it is old (young collection) or was reached before.
    pub was_set: bool,
    /// The cell's age bit: it is old after this collection. Clear: it is a
    /// survivor after a young collection, so still young.
    pub aged: bool,
}

/// The end of a marking cycle meets a young cell: live, and not scanned
/// (R-END-OLD-ONLY, `cmark::begin_end`).
const YOUNG_AT_END: Marked = Marked {
    was_set: true,
    aged: false,
};

/// [`set_mark`] for a large run.
#[inline]
fn mark_large(run: usize, header: *mut u8) -> Marked {
    let h = heap();
    unsafe {
        let sp = run_state(run);
        let s = *sp;
        let lmark = h.lmark();
        if h.judge && s & L_MARK == 0 {
            return YOUNG_AT_END;
        }
        let (was_set, aged) = (s & lmark != 0, s & L_AGE != 0);
        if !was_set {
            if aged && h.sabotage_edge && h.mode == Mode::Young {
                return Marked {
                    was_set: true,
                    aged,
                };
            }
            *sp = s | lmark;
            if h.judge {
                h.cm.live_bytes += run_pages(run) * PAGE;
                h.cm.live_large += super::large_share(run_pages(run));
                h.cm.end_cells += 1;
            }
            if aged || h.mode == Mode::Full {
                *flags_of(header) |= GC_FLAG_TENURED;
                if h.cm.checking {
                    super::cmark::reached(h, header as usize);
                }
            }
            if aged && h.mode == Mode::Young {
                h.old_bytes += run_pages(run) * PAGE;
                h.outcome.promoted_cells += 1;
                super::cmark::born_large(h, run);
                h.outcome.large_promoted_bytes += run_pages(run) * PAGE;
            }
        }
        Marked { was_set, aged }
    }
}

/// [`set_mark`] for slot `i` of a small page.
#[inline(always)]
fn mark_small(pg: Page, i: usize, header: *mut u8) -> Marked {
    let h = heap();
    unsafe {
        let (w, b) = (i >> 6, 1u64 << (i & 63));
        let judge = h.judge;
        if judge && *pg.mark(w) & *pg.age(w) & b == 0 {
            return YOUNG_AT_END;
        }
        let m = *pg.reached(w, judge);
        let (was_set, aged) = (m & b != 0, *pg.age(w) & b != 0);
        if !was_set {
            if aged && h.sabotage_edge && h.mode == Mode::Young {
                return Marked {
                    was_set: true,
                    aged,
                };
            }
            *pg.reached(w, judge) = m | b;
            if judge {
                h.cm.live_bytes += pg.cell_words() * 8;
                h.cm.end_cells += 1;
            }
            if aged || h.mode == Mode::Full {
                *flags_of(header) |= GC_FLAG_TENURED;
                if h.cm.checking {
                    super::cmark::reached(h, header as usize);
                }
            }
            if aged && h.mode == Mode::Young {
                h.old_bytes += pg.cell_words() * 8;
                h.outcome.promoted_cells += 1;
                if !h.cm.keeps {
                    super::cmark::born_small(h, pg, i);
                }
            }
        }
        Marked { was_set, aged }
    }
}

/// Mark the cell with this header as reached. When this promotes it (a
/// reached survivor in a young collection, any cell in a full one) the header
/// gets `GC_FLAG_TENURED`. The caller scans the cell if `was_set` is false.
#[inline]
pub fn set_mark(header: *mut u8) -> Marked {
    let a = header as usize;
    if a & (PAGE - 1) == LARGE_HDR {
        return mark_large(a - LARGE_HDR, header);
    }
    let pg = Page::of(a);
    mark_small(pg, pg.slot_of(a), header)
}

/// What the edge step reads that one collector step cannot change: the
/// page-heap probe of the reservation, this thread's heap (its mode and
/// sabotage word are set before the trace starts and its counters are only
/// added to), and `collection_off`. Read once per drain step or per walked
/// object and kept in registers; `place_of` reads them per call.
#[derive(Clone, Copy)]
pub struct EdgeFacts {
    probe: crate::arena::PagedProbe,
    heap: *mut Heap,
    /// [`super::collection_off`].
    pub collection_off: bool,
    /// cmark, the start rule: this young collection starts a full cycle.
    pub cm_start: bool,
    /// cmark, check mode: the exact trace records the cell it scans.
    pub cm_check: bool,
    /// cmark: a young collection inside a marking cycle ([`super::cmark::young_scanned`]).
    pub cm_young: bool,
    /// cmark: this collection ends a marking cycle ([`Page::reached`]).
    pub judge: bool,
}

impl EdgeFacts {
    #[inline(always)]
    pub fn cm_parent(&self, header: usize) {
        if self.cm_check {
            super::cmark::ctx_parent(self.heap, header);
        }
        if self.cm_young && header != 0 {
            super::cmark::young_scanned(self.heap, header);
        }
    }
    #[inline(always)]
    pub fn read() -> Self {
        Self {
            probe: crate::arena::PagedProbe::read(),
            heap: heap(),
            collection_off: super::collection_off(),
            cm_start: heap().cm.starting,
            judge: heap().judge,
            cm_check: super::cmark::wants_parent(heap()),
            cm_young: super::cmark::BUILT
                && heap().cm.live
                && (heap().mode == Mode::Young || heap().judge),
        }
    }

    /// The marker is given the shape row of `header`, a cell that will not be
    /// scanned (`gc::mark::leaf_objects`).
    #[cold]
    pub unsafe fn give_row(&self, header: usize) {
        super::cmark::follow_row(&mut (*self.heap).cm, header);
    }

    /// The start rule for a slot (`cmark::start_edge`): an old cell, at the place the
    /// edge step looked up. Most have been given already or are given here once.
    #[inline(always)]
    pub fn start_old(&self, start: Start, header: usize) {
        let given = match start {
            Start::Small { pg, slot, .. } => {
                pg.fmark(slot >> 6).load(Relaxed) & (1u64 << (slot & 63)) != 0
            }
            Start::Large(run) => unsafe { *run_state(run) & L_FMARK != 0 },
        };
        if !given {
            super::cmark::start_slot(start, header);
        }
    }

    /// Does this young collection start a marking cycle or run inside one? The
    /// cells it scans then owe the marker what `cmark::young_scanned` hands over.
    #[inline(always)]
    pub fn marker_open(&self) -> bool {
        self.cm_young || self.cm_start
    }

    /// Is a full collection running?
    #[inline(always)]
    pub fn full(&self) -> bool {
        unsafe { (*self.heap).mode == Mode::Full }
    }

    /// Is a young collection running?
    #[inline(always)]
    pub fn young(&self) -> bool {
        unsafe { (*self.heap).mode == Mode::Young }
    }

    /// The trace read `n` slots (`note_traced_slot`, once per object).
    #[inline(always)]
    pub fn note_traced_slots(&self, n: usize) {
        unsafe { (*self.heap).outcome.traced_slots += n }
    }

    /// The trace drained `n` cells (`note_traced_cell`, once per drain step).
    #[inline(always)]
    pub fn note_traced_cells(&self, n: usize) {
        unsafe { (*self.heap).outcome.traced_cells += n }
    }
}

/// Where the bits of an allocated cell live, and for a small cell what its
/// mark and age bits were when [`place_of`] looked: the lookup reads the three
/// bit rows anyway, so the caller tests and sets the mark without reading the
/// page's class or the rows again. The two bits are a reading, not the page:
/// use a `Start` before anything else marks, allocates or passes the page.
#[derive(Clone, Copy)]
pub enum Start {
    /// Slot of a small page.
    Small {
        pg: Page,
        slot: usize,
        marked: bool,
        aged: bool,
    },
    /// First page of a large run.
    Large(usize),
}

impl Start {
    /// The cell's age bit: it is old after the collection now running.
    #[inline(always)]
    pub fn aged(self) -> bool {
        match self {
            Start::Small { aged, .. } => aged,
            Start::Large(run) => unsafe { *run_state(run) & L_AGE != 0 },
        }
    }

    /// [`test_mark`] of the cell.
    #[inline(always)]
    pub fn marked(self) -> bool {
        match self {
            Start::Small { marked, .. } => marked,
            Start::Large(run) => large_marked(run),
        }
    }

    /// [`set_mark`] of the cell whose header is `header` (`mark_small`'s body
    /// on the bits the lookup read).
    #[inline(always)]
    pub fn mark_in(self, facts: &EdgeFacts, header: *mut u8) -> Marked {
        match self {
            Start::Small {
                pg,
                slot,
                marked,
                aged,
            } => {
                if !marked {
                    let h = facts.heap;
                    unsafe {
                        if aged && (*h).sabotage_edge && (*h).mode == Mode::Young {
                            return Marked {
                                was_set: true,
                                aged,
                            };
                        }
                        *pg.reached(slot >> 6, facts.judge) |= 1u64 << (slot & 63);
                        if facts.judge {
                            (*h).cm.live_bytes += pg.cell_words() * 8;
                            (*h).cm.end_cells += 1;
                        }
                        if aged || (*h).mode == Mode::Full {
                            *flags_of(header) |= GC_FLAG_TENURED;
                            if (*h).cm.checking {
                                super::cmark::reached(&mut *h, header as usize);
                            }
                        }
                        if aged && (*h).mode == Mode::Young {
                            (*h).old_bytes += pg.cell_words() * 8;
                            (*h).outcome.promoted_cells += 1;
                            if !(*h).cm.keeps {
                                super::cmark::born_small(&mut *h, pg, slot);
                            }
                        }
                    }
                }
                Marked {
                    was_set: marked,
                    aged,
                }
            }
            Start::Large(run) => mark_large(run, header),
        }
    }
}

/// What an address is to this thread's heap.
#[derive(Clone, Copy)]
pub enum Place {
    /// Not in a mapping of this heap.
    Outside,
    /// In this heap, and not the header of an allocated cell: a free slot,
    /// the inside of a cell, a page or region header, an unused page tail.
    NoCell,
    /// The header of an allocated cell.
    Cell(Start),
}

#[inline(always)]
fn large_place(run: usize, header: usize) -> Place {
    if header == run + LARGE_HDR && unsafe { *run_state(run) } & super::poison::L_ZOMBIE == 0 {
        Place::Cell(Start::Large(run))
    } else {
        Place::NoCell
    }
}

/// THE EDGE STEP'S LOOKUP: one walk from an address to the bits of the cell
/// it is the header of. The answer is `contains(header)` and
/// `is_cell_start(header)` together (the tests of `Heap::locate` and
/// `cell_of`, for a header address only), and the [`Start`] it returns marks
/// the cell without locating it again. Inlined into the mark loop's edge step:
/// the place stays in registers from the lookup to the mark.
#[inline(always)]
pub fn place_of(header: usize) -> Place {
    place_of_in(&EdgeFacts::read(), header)
}

/// [`place_of`] with the per-step facts already read.
#[inline(always)]
pub fn place_of_in(facts: &EdgeFacts, header: usize) -> Place {
    let Some(base) = facts.probe.paged_base(header) else {
        return Place::Outside;
    };
    if header - base >= REGION {
        return large_place(base + PAGE, header);
    }
    match Region(base).kind(Region::page_index(header)) {
        K_SMALL => {
            let pg = Page::of(header);
            let g = pg.geom();
            let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
            let off = header - pg.0;
            if off < hb {
                return Place::NoCell;
            }
            let i = pg.slot_of(header);
            if i >= g.nslots as usize || hb + i * bytes != off {
                return Place::NoCell;
            }
            // The slot's word of the three rows (`Page::bits`), read once: the
            // mark and age bits go to the caller with the place.
            let (w, b) = (i >> 6, 1u64 << (i & 63));
            let bw = g.bw as usize;
            let (mark, age, born) = unsafe {
                let row = (pg.0 + 8 + 8 * w) as *const u64;
                (*row, *row.add(bw), *row.add(2 * bw))
            };
            let reached = if facts.judge { pg.live_at_end(w) } else { mark };
            // At the end of a cycle a survivor stays the survivor it is.
            let age_now = if facts.judge { mark & age } else { age };
            if (mark | age | born) & b == 0 {
                // Without a bit only a cell of the open run is allocated.
                let st = state(pg.state_id());
                let open = unsafe {
                    (*st).data as usize == pg.0 && off >= (*st).run_start && off < (*st).offset
                };
                if !open {
                    return Place::NoCell;
                }
            }
            Place::Cell(Start::Small {
                pg,
                slot: i,
                marked: reached & b != 0,
                aged: age_now & b != 0,
            })
        }
        K_LHEAD => large_place(header & !(PAGE - 1), header),
        _ => Place::NoCell,
    }
}

/// Is this large run marked? At the end of a marking cycle a young one is.
#[inline(always)]
fn large_marked(run: usize) -> bool {
    let s = unsafe { *run_state(run) };
    if heap().judge {
        s & L_FMARK != 0 || s & L_MARK == 0
    } else {
        s & L_MARK != 0
    }
}

/// Is the cell with this header marked?
#[inline]
pub fn test_mark(header: *mut u8) -> bool {
    let a = header as usize;
    unsafe {
        if a & (PAGE - 1) == LARGE_HDR {
            return large_marked(a - LARGE_HDR);
        }
        let pg = Page::of(a);
        let i = pg.slot_of(a);
        let w = i >> 6;
        let row = if heap().judge {
            pg.live_at_end(w)
        } else {
            *pg.mark(w)
        };
        row & (1u64 << (i & 63)) != 0
    }
}

/// After the trace of a collection: did the cell with this header die in it?
#[inline]
pub fn died(header: *mut u8) -> bool {
    !test_mark(header)
}

/// Old between collections, and at the end of a marking cycle: marked and aged.
pub(super) fn is_old(header: *mut u8) -> bool {
    let a = header as usize;
    unsafe {
        if a & (PAGE - 1) == LARGE_HDR {
            return *run_state(a - LARGE_HDR) & L_MARK != 0;
        }
        let pg = Page::of(a);
        let (mark, age, _) = pg.bits(pg.slot_of(a));
        mark && age
    }
}

#[inline]
pub(super) fn age_bit(header: *mut u8) -> bool {
    let a = header as usize;
    unsafe {
        if a & (PAGE - 1) == LARGE_HDR {
            return *run_state(a - LARGE_HDR) & L_AGE != 0;
        }
        let pg = Page::of(a);
        let i = pg.slot_of(a);
        *pg.age(i >> 6) & (1u64 << (i & 63)) != 0
    }
}

/// The window a collection ends: the bytes handed out since the last one, the
/// unused tails of the open runs included, which is what the trigger compared.
/// Closes the open runs.
pub(super) fn close_window() -> usize {
    super::note_peak();
    let handed_out = heap().young_bytes;
    retire_all();
    handed_out
}

/// R-START-KEEPS, for the young collection that starts a marking cycle: every
/// cell born before it gets the age of a survivor, so each one it reaches is old
/// after it, as after the full the cycle stands for. The young cells are then
/// traced once by the cycle, not here and by the next young collection again,
/// and born marked for the marker, which is left with the cells old before.
/// Work: the pages the window touched. The runs are closed, so `born` names the
/// births; it is cut to those that are not old already, for the readings of
/// [`finish_young`].
///
/// R-ROW-MARKS: every young cell gets the marker's bit here, by the word, and
/// [`finish_young`] takes it back from those that were not reached. All that become
/// old in between are born marked so, without a step per cell.
pub(super) fn age_window(h: &mut Heap) {
    for &run in &h.young_large {
        unsafe { *run_state(run) |= L_AGE };
    }
    for s in h.regions.iter().filter(|s| s.n == 1) {
        let r = Region(s.base);
        for rw in 0..PAGES / 64 {
            let mut visit = unsafe { *r.word(TOUCHED, rw) | *r.word(SURVIVOR, rw) };
            while visit != 0 {
                let pg = Page(r.page_addr(rw * 64 + visit.trailing_zeros() as usize));
                visit &= visit - 1;
                for w in 0..pg.geom().bw as usize {
                    unsafe {
                        *pg.born(w) &= !(*pg.mark(w) & *pg.age(w));
                        *pg.age(w) |= *pg.born(w);
                        if h.cm.marks_births() {
                            pg.fmark(w).fetch_or(*pg.age(w) & !*pg.mark(w), Relaxed);
                        }
                    }
                }
            }
        }
    }
}

/// Start a young collection: close the open runs.
pub fn begin_young() {
    assert!(
        heap().mode == Mode::Idle,
        "pheap: collection inside a collection"
    );
    let window = close_window();
    let h = heap();
    h.read_env();
    h.outcome = super::YoungOutcome {
        allocated_bytes: window,
        entry_survivor_bytes: h.outcome.new_live_bytes,
        remset_len: h.remset.len(),
        ..super::YoungOutcome::NONE
    };
    h.old_at_begin = h.old_bytes;
    h.remset_max = h.remset_max.max(h.remset.len());
    if h.cm.on {
        super::cmark::at_begin_young(h);
    }
    h.mode = Mode::Young;
}

/// Start a full collection: close the open runs, clear every mark, forget
/// the remembered parents.
pub fn begin_full() {
    assert!(
        heap().mode == Mode::Idle,
        "pheap: collection inside a collection"
    );
    let window = close_window();
    remset::clear_all();
    let h = heap();
    assert!(!h.sweeping(), "pheap: a full collection over unswept pages");
    h.read_env();
    h.window_at_full = window;
    h.survivors_at_full = h.outcome.new_live_bytes;
    super::cmark::close(h);
    h.mode = Mode::Full;
    for s in h.regions.iter() {
        let r = Region(s.base);
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    for w in 0..pg.geom().bw as usize {
                        unsafe {
                            // R-STAY-READ: with every mark gone a survivor looks like an
                            // old cell. Until the pass it has `born` beside its age, and
                            // no old cell has.
                            let survivors = *pg.age(w) & !*pg.mark(w);
                            let born = *pg.born(w) & !*pg.age(w) | survivors;
                            if *pg.born(w) != born {
                                *pg.born(w) = born;
                            }
                            if *pg.mark(w) != 0 {
                                *pg.mark(w) = 0;
                            }
                        }
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    unsafe { *run_state(run) &= !L_MARK };
                    p += run_pages(run).min(PAGES) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
}

/// A page that stays in use: back to the start for the next refill, and into
/// its class's list of partial pages if it has a free cell.
pub(super) fn keep_page(h: &mut Heap, pg: Page, occupied: usize) {
    keep_page_from(h, pg, occupied, 0);
}

/// [`keep_page`] with the cursor at `from`: every cell born in the window that is
/// open lies below it.
pub(super) fn keep_page_from(h: &mut Heap, pg: Page, occupied: usize, from: usize) {
    pg.set_scan(from);
    let room = occupied < pg.nslots() && (from == 0 || pg.next_run(from).is_some());
    // With PHEAP_POISON no page is refilled.
    if room && pg.flags() & F_QUEUED == 0 && !h.poison {
        pg.set_flags(pg.flags() | F_QUEUED);
        h.queues[pg.state_id()].push(pg.0);
    }
}

/// Drop the freed pages from the lists of partial pages. `stale` has a bit
/// per state that lost a listed page. Runs before any region is unmapped.
fn prune_queues(h: &mut Heap, mut stale: u64) {
    while stale != 0 {
        let id = stale.trailing_zeros() as usize;
        stale &= stale - 1;
        h.queues[id].retain(|&a| Region::of(a).kind(Region::page_index(a)) == K_SMALL);
    }
}

/// End a young collection: age the cells of the visited pages and of the
/// young large runs in place, free what was not reached.
pub fn finish_young() {
    if heap().verify {
        super::alloc::verify_all_births_marked();
    }
    retire_all();
    let h = heap();
    assert!(h.mode == Mode::Young);
    if h.poison {
        super::poison::check_zombies();
    }
    let (mut new_live_bytes, mut new_live_cells) = (0usize, 0usize);
    // R-START-KEEPS: the reached births that this collection made old.
    let (keeps, mut kept) = (h.cm.keeps, Reached::default());
    let (mut pages_passed, mut pages_freed, mut large_new_bytes) = (0usize, 0usize, 0usize);
    for run in std::mem::take(&mut h.young_large) {
        let sp = run_state(run);
        let s = unsafe { *sp };
        if s & L_MARK == 0 {
            pages_freed += run_pages(run);
            h.free_run(run, run_pages(run));
        } else if s & L_AGE != 0 {
            unsafe { *sp = (s & (L_FINALIZE | L_PINNED | super::large::L_FMARK)) | L_MARK | L_AGE };
            if keeps && s & super::large::L_BORN != 0 {
                kept.bytes += run_pages(run) * PAGE;
                kept.cells += 1;
            }
        } else {
            unsafe { *sp = (s & (L_FINALIZE | L_PINNED | super::large::L_FMARK)) | L_AGE };
            h.young_large.push(run);
            new_live_bytes += run_pages(run) * PAGE;
            large_new_bytes += run_pages(run) * PAGE;
            new_live_cells += 1;
        }
    }
    let mut stale = 0u64;
    for si in 0..h.regions.len() {
        let s = h.regions[si];
        if s.n > 1 {
            continue;
        }
        let r = Region(s.base);
        for rw in 0..PAGES / 64 {
            let mut visit = unsafe { *r.word(TOUCHED, rw) | *r.word(SURVIVOR, rw) };
            if visit == 0 {
                continue;
            }
            unsafe { *r.word(TOUCHED, rw) = 0 };
            while visit != 0 {
                let p = rw * 64 + visit.trailing_zeros() as usize;
                visit &= visit - 1;
                let pg = Page(r.page_addr(p));
                let (mut occupied, mut survivors) = (0usize, 0u64);
                pages_passed += 1;
                if h.poison {
                    super::poison::small_page(pg);
                }
                let (cells_before, kept_before) = (new_live_cells, kept.cells);
                for w in 0..pg.geom().bw as usize {
                    unsafe {
                        if keeps {
                            let born = *pg.born(w) & *pg.mark(w) & *pg.age(w);
                            kept.cells += born.count_ones() as usize;
                        }
                        if *pg.born(w) != 0 {
                            *pg.born(w) = 0;
                        }
                        let (m, a) = (*pg.mark(w), *pg.age(w));
                        if m | a == 0 {
                            continue;
                        }
                        let (new_age, new_mark) = (m, m & a);
                        new_live_cells += (m & !a).count_ones() as usize;
                        if new_age != a {
                            *pg.age(w) = new_age;
                        }
                        if new_mark != m {
                            *pg.mark(w) = new_mark;
                        }
                        if keeps {
                            pg.fmark(w).fetch_and(new_mark, Relaxed);
                        }
                        occupied += new_age.count_ones() as usize;
                        survivors |= new_age & !new_mark;
                    }
                }
                new_live_bytes += (new_live_cells - cells_before) * pg.cell_words() * 8;
                kept.bytes += (kept.cells - kept_before) * pg.cell_words() * 8;
                if occupied == 0 {
                    if pg.flags() & F_QUEUED != 0 {
                        stale |= 1 << pg.state_id();
                    }
                    pages_freed += 1;
                    h.free_page(pg.0);
                    continue;
                }
                if survivors != 0 {
                    r.set(SURVIVOR, p);
                } else {
                    r.clear(SURVIVOR, p);
                }
                keep_page(h, pg, occupied);
            }
        }
    }
    prune_queues(h, stale);
    // An empty region stays mapped after a young
    // collection (its pages are in the pool); only a full collection unmaps.
    h.outcome.new_live_bytes = new_live_bytes;
    h.outcome.new_live_cells = new_live_cells;
    // R-YOUNG-TRACE: the reading of the window that just ended, and the one before it.
    // A collection that keeps its births reads them as a full does: they are in the
    // window's share.
    h.young_reads = [new_live_cells + kept.cells, h.young_reads[0]];
    h.note_window_share(h.outcome.allocated_bytes, new_live_bytes + kept.bytes);
    h.outcome.promoted_bytes = h.old_bytes.saturating_sub(h.old_at_begin);
    h.cm.promoted = h.cm.promoted.saturating_add(h.outcome.promoted_bytes);
    // R-STAY-READ: a start promotes its births too; they are in `kept`.
    let stayed = h.outcome.promoted_bytes.saturating_sub(kept.bytes);
    if !keeps || h.cm.sab2 & super::cmark::S2_STAYREAD == 0 {
        h.note_stayed(h.outcome.entry_survivor_bytes, stayed);
    }
    // Nothing goes back to the system here. The collector calls
    // `return_surplus` once the nursery policy has the next window's limit; it
    // reads the pages this window took from the pool.
    h.outcome.pool_pages = h.pool_taken;
    h.outcome.pages_passed = pages_passed;
    h.outcome.pages_freed = pages_freed;
    h.outcome.large_new_bytes = large_new_bytes;
    h.pool_taken = 0;
    if h.cm.young_log {
        super::cmark::young_log_line(h);
    }
    crate::gc::trigger_watermark::retire_trigger_watermark(); // old bytes moved (promotions)
    h.youngs += 1;
    h.young_bytes = 0;
    h.free_at_window = h.resident_free() * PAGE;
    h.mode = Mode::Idle;
    if h.poison {
        super::poison::release_oldest();
    }
    super::cmark::at_finish_young(h);
}

impl Heap {
    /// R-ONE-TRACE: `survived` of the `window` bytes handed out since the
    /// previous collection were reached by the one that ends now.
    pub(super) fn note_window_share(&mut self, window: usize, survived: usize) {
        if window != 0 {
            let share = survived as f64 / window as f64;
            self.stay_new = [Some(share.min(1.0)), self.stay_new[0]];
        }
    }

    /// R-STAY-READ: `stayed` of the `survivors` bytes the previous collection left were
    /// reached by the one that ends now. Every kind of collection says so. While only a
    /// plain young one did, the readings of a heap's first moments decided for as long as
    /// fulls came in the place of young collections.
    pub(super) fn note_stayed(&mut self, survivors: usize, stayed: usize) {
        if survivors != 0 {
            let share = stayed as f64 / survivors as f64;
            self.stay_again = [Some(share.min(1.0)), self.stay_again[0]];
        }
    }
}

/// What a full collection reached of the cells born since the previous
/// collection: the readings a young collection takes of its window.
#[derive(Default)]
struct Reached {
    bytes: usize,
    cells: usize,
    /// Large objects of any age (`super::large_share`).
    large: usize,
}

/// Full collection: a reached large run is old; false for an unreached one.
fn keep_large(run: usize, old: &mut usize, new: &mut Reached) -> bool {
    let sp = run_state(run);
    let s = unsafe { *sp };
    if s & L_MARK == 0 {
        return false;
    }
    unsafe { *sp = (s & (L_FINALIZE | L_PINNED | super::large::L_FMARK)) | L_MARK | L_AGE };
    if s & super::large::L_BORN != 0 {
        // Born during this collection (or reached: then it has the flag already).
        let c = (run + LARGE_HDR) as *mut u8;
        unsafe {
            if *(c as *const u64) != 0 {
                *flags_of(c) |= GC_FLAG_TENURED;
            }
        }
    }
    *old += run_pages(run) * PAGE;
    new.large += super::large_share(run_pages(run));
    if s & L_AGE == 0 {
        new.bytes += run_pages(run) * PAGE;
        new.cells += 1;
    }
    true
}

/// End a full collection: every reached cell is old, every other cell free.
pub fn finish_full() {
    if heap().verify {
        super::alloc::verify_all_births_marked();
    }
    retire_all();
    remset::clear_all();
    let h = heap();
    assert!(h.mode == Mode::Full);
    if h.poison {
        super::poison::check_zombies();
    }
    let (mut old, mut stale) = (0usize, 0u64);
    let mut new = Reached::default();
    // R-STAY-READ: the bytes of the last survivors that this collection reached.
    let mut again = 0usize;
    for &run in &h.young_large {
        let s = unsafe { *run_state(run) };
        if s & L_MARK != 0 && s & L_AGE != 0 {
            again += run_pages(run) * PAGE;
        }
    }
    let mut dead_spans: Vec<usize> = Vec::new();
    for si in 0..h.regions.len() {
        let s = h.regions[si];
        let r = Region(s.base);
        if s.n > 1 {
            if !keep_large(s.base + PAGE, &mut old, &mut new) {
                dead_spans.push(s.base + PAGE);
            }
            continue;
        }
        for rw in 0..PAGES / 64 {
            unsafe {
                *r.word(TOUCHED, rw) = 0;
                *r.word(SURVIVOR, rw) = 0;
            }
        }
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    let (mut occupied, mut new_cells, mut stayed) = (0usize, 0usize, 0usize);
                    if h.poison {
                        super::poison::small_page(pg);
                    }
                    // Cells born during this collection get their TENURED here.
                    let births = pg.flags() & F_BIRTHS != 0;
                    if births {
                        pg.set_flags(pg.flags() & !F_BIRTHS);
                    }
                    for w in 0..pg.geom().bw as usize {
                        unsafe {
                            let m = *pg.mark(w);
                            // No age bit: born since the previous collection.
                            let reached = m & !*pg.age(w);
                            if births {
                                let mut b = *pg.born(w) & m;
                                while b != 0 {
                                    let c = pg.slot_addr(w * 64 + b.trailing_zeros() as usize)
                                        as *mut u8;
                                    b &= b - 1;
                                    if *(c as *const u64) != 0 {
                                        *flags_of(c) |= GC_FLAG_TENURED;
                                    }
                                }
                            }
                            if *pg.born(w) != 0 {
                                stayed += (*pg.born(w) & *pg.age(w) & m).count_ones() as usize;
                                *pg.born(w) = 0;
                            }
                            if *pg.age(w) != m {
                                *pg.age(w) = m;
                            }
                            occupied += m.count_ones() as usize;
                            new_cells += reached.count_ones() as usize;
                        }
                    }
                    again += stayed * pg.cell_words() * 8;
                    new.cells += new_cells;
                    new.bytes += new_cells * pg.cell_words() * 8;
                    if occupied == 0 {
                        if pg.flags() & F_QUEUED != 0 {
                            stale |= 1 << pg.state_id();
                        }
                        h.free_page(pg.0);
                    } else {
                        old += occupied * pg.cell_words() * 8;
                        keep_page(h, pg, occupied);
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    let n = run_pages(run);
                    if !keep_large(run, &mut old, &mut new) {
                        h.free_run(run, n);
                    }
                    p += n - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
    for run in dead_spans {
        h.free_run(run, run_pages(run));
    }
    prune_queues(h, stale);
    h.young_large.clear();
    h.old_bytes = old;
    h.old_after_full = old;
    h.large_after_full = new.large;
    // The window this collection ended is read as a young collection reads its own.
    if h.window_at_full != 0 && !h.sabotage_fullread {
        h.young_reads = [new.cells, h.young_reads[0]];
        h.note_window_share(h.window_at_full, new.bytes);
        if h.cm.sab2 & super::cmark::S2_STAYREAD == 0 {
            h.note_stayed(h.survivors_at_full, again);
        }
    }
    // No survivor is left: every reached cell is old.
    // Empty regions are still mapped: the collector calls `release_empty`,
    // which reads the pages this window took from the pool.
    h.outcome = super::YoungOutcome {
        pool_pages: h.pool_taken,
        ..super::YoungOutcome::NONE
    };
    h.pool_taken = 0;
    h.young_bytes = 0;
    h.mode = Mode::Idle;
    h.fulls += 1;
    if h.poison {
        super::poison::release_oldest();
    }
    crate::gc::trigger_watermark::retire_trigger_watermark();
}

/// The runtime pinned the cell with this header (its header flag): note it on
/// the cell's page or run. The page heap keeps no list of pins.
pub fn note_pinned(header: *mut u8) {
    let a = header as usize;
    unsafe {
        if a & (PAGE - 1) == LARGE_HDR {
            *run_state(a - LARGE_HDR) |= L_PINNED;
        } else {
            let pg = Page::of(a);
            pg.set_flags(pg.flags() | F_PINNED);
        }
        // The row the walk below reads: the page of the note (a run: its first page).
        Region::of(a).set(PINNED, Region::page_index(a));
    }
}

/// Every allocated cell with a written header on a page or run noted by
/// [`note_pinned`]. `f` answers whether the cell is still pinned; a page on
/// which none is loses its note. Closes the open runs first.
///
/// The noted pages are read from the region's PINNED row, a word at a time
/// (as the page pass reads TOUCHED and SURVIVOR): a page is visited only if
/// its bit is set. The bit is set with the note of the page or run and
/// cleared here with it; a bit left on a page that was freed since (the note
/// went with the page) is cleared here too.
pub fn for_each_pinned_candidate(f: &mut dyn FnMut(*mut u8) -> bool) {
    retire_all();
    let large = |run: usize, f: &mut dyn FnMut(*mut u8) -> bool| unsafe {
        let sp = run_state(run);
        if *sp & L_PINNED != 0 {
            let c = (run + LARGE_HDR) as *mut u64;
            if *c != 0 && f(c as *mut u8) {
                return true;
            }
            *sp &= !L_PINNED;
        }
        false
    };
    let n = heap().regions.len();
    for si in 0..n {
        // `f` neither maps nor unmaps: the list is the same at every step.
        let s = heap().regions[si];
        let r = Region(s.base);
        for rw in 0..PAGES / 64 {
            let mut noted = unsafe { *r.word(PINNED, rw) };
            while noted != 0 {
                let p = rw * 64 + noted.trailing_zeros() as usize;
                noted &= noted - 1;
                let keep = match r.kind(p) {
                    K_SMALL => {
                        let pg = Page(r.page_addr(p));
                        let mut any = false;
                        if pg.flags() & F_PINNED != 0 {
                            for i in 0..pg.nslots() {
                                let (mark, age, born) = pg.bits(i);
                                let c = pg.slot_addr(i) as *mut u64;
                                if (mark || age || born) && unsafe { *c } != 0 {
                                    any |= f(c as *mut u8);
                                }
                            }
                            if !any {
                                pg.set_flags(pg.flags() & !F_PINNED);
                            }
                        }
                        any
                    }
                    K_LHEAD => large(r.page_addr(p), f),
                    _ => false,
                };
                if !keep {
                    r.clear(PINNED, p);
                }
            }
        }
    }
}

fn dead_large(run: usize, f: &mut dyn FnMut(*mut u8)) {
    let s = unsafe { *run_state(run) };
    let c = (run + LARGE_HDR) as *mut u64;
    if s & L_FINALIZE != 0 && s & heap().lmark() == 0 && unsafe { *c } != 0 {
        f(c as *mut u8);
        unsafe { *c = 0 };
    }
}

/// After the trace: call `f` for every dead cell of a finalize kind (in a
/// young collection: of the visited pages and the young large runs), then
/// zero its header word, so no cell is reported twice.
pub fn for_each_dead_finalizable(f: &mut dyn FnMut(*mut u8)) {
    // The end of a marking cycle finds dead old cells only; the sweep meets
    // them, page by page (`sweep.rs`).
    if heap().judge {
        return;
    }
    let full = heap().mode == Mode::Full;
    let spans = heap().regions.clone();
    if !full {
        // A young large run of a finalize kind that
        // died: `finish_young` frees it, so its hook runs here.
        for run in heap().young_large.clone() {
            dead_large(run, f);
        }
    }
    for s in spans {
        let r = Region(s.base);
        if s.n > 1 {
            if full {
                dead_large(s.base + PAGE, f);
            }
            continue;
        }
        for rw in 0..PAGES / 64 {
            let mut pages = unsafe { *r.word(FINALIZE, rw) };
            if !full {
                pages &= unsafe { *r.word(TOUCHED, rw) | *r.word(SURVIVOR, rw) };
            }
            while pages != 0 {
                let p = rw * 64 + pages.trailing_zeros() as usize;
                pages &= pages - 1;
                if r.kind(p) != K_SMALL {
                    continue; // a large run: below
                }
                let pg = Page(r.page_addr(p));
                for i in 0..pg.nslots() {
                    let c = pg.slot_addr(i) as *mut u64;
                    if unsafe { *c != 0 && *pg.mark(i >> 6) & (1u64 << (i & 63)) == 0 } {
                        f(c as *mut u8);
                        unsafe { *c = 0 };
                    }
                }
            }
        }
        if full {
            let mut p = 1;
            while p < PAGES {
                if r.kind(p) == K_LHEAD {
                    let run = r.page_addr(p);
                    dead_large(run, f);
                    p += run_pages(run) - 1;
                }
                p += 1;
            }
        }
    }
    if !full {
        let runs = heap().young_large.clone();
        for run in runs {
            dead_large(run, f);
        }
    }
}

/// Mark the cell at `value` if it is one of this heap; queue it for scanning
/// when it was not marked. True when it is a cell that is still young after
/// a young collection.
fn reach(value: usize, work: &mut Vec<usize>) -> bool {
    reach_from(value, work, false)
}

/// [`reach`]; `root`: `value` is a root word (cmark, the start rule).
fn reach_from(value: usize, work: &mut Vec<usize>, root: bool) -> bool {
    if !contains(value) {
        return false;
    }
    debug_assert!(
        is_cell_start(value),
        "pheap: {value:#x} is not a cell start"
    );
    let m = set_mark(value as *mut u8);
    if !m.was_set {
        work.push(value);
    } else if m.aged && heap().cm.starting {
        super::cmark::start_edge(value, root);
    }
    !m.aged
}

/// A whole young collection for a host that leaves the trace to the heap.
pub fn collect_young(host: &mut dyn Host) {
    super::sweep::before_young(&mut |c| host.finalize(c));
    begin_young();
    let mut work: Vec<usize> = Vec::new();
    host.roots(Kind::Young, &mut |v| {
        reach_from(v, &mut work, true);
    });
    for_each_remembered(&mut |parent, due| {
        due.for_each_range(&mut |lo, hi| {
            host.trace(parent, lo, hi, &mut |slot, v| {
                if reach(v, &mut work) {
                    remset_keep(parent, slot);
                }
            });
        });
    });
    while let Some(cell) = work.pop() {
        let cell = cell as *mut u8;
        // A cell that is old after this collection owes a remembered entry
        // for every child that is not.
        let old_after = age_bit(cell);
        host.trace(cell, 0, usize::MAX, &mut |slot, v| {
            if reach(v, &mut work) && old_after {
                remset_keep(cell, slot);
            }
        });
    }
    let check = heap().verify;
    if check {
        verify(When::AfterTrace, Some(host));
    }
    for_each_dead_finalizable(&mut |c| host.finalize(c));
    finish_young();
    if check {
        verify(When::AfterCollection, Some(host));
    }
}

/// The collection that ends a marking cycle, for a host that leaves the trace
/// to the heap (`cmark::begin_end`). The sweep is left pending.
pub fn collect_end(host: &mut dyn Host) {
    let mut work = super::cmark::begin_end();
    host.roots(Kind::Full, &mut |v| {
        reach(v, &mut work);
    });
    while let Some(cell) = work.pop() {
        host.trace(cell as *mut u8, 0, usize::MAX, &mut |_, v| {
            reach(v, &mut work);
        });
    }
    super::sweep::finish_end();
}

/// A whole full collection for a host that leaves the trace to the heap.
/// Every empty region is unmapped.
pub fn collect_full(host: &mut dyn Host) {
    collect_full_before(host, None);
}

/// As [`collect_full`], before a window of nursery limit `next_limit`
/// ([`super::release_empty`]).
pub fn collect_full_before(host: &mut dyn Host, next_limit: Option<usize>) {
    begin_full();
    let mut work: Vec<usize> = Vec::new();
    host.roots(Kind::Full, &mut |v| {
        reach(v, &mut work);
    });
    while let Some(cell) = work.pop() {
        host.trace(cell as *mut u8, 0, usize::MAX, &mut |_, v| {
            reach(v, &mut work);
        });
    }
    let check = heap().verify;
    if check {
        verify(When::AfterTrace, Some(host));
    }
    super::cmark::check_after_trace();
    for_each_dead_finalizable(&mut |c| host.finalize(c));
    finish_full();
    super::release_empty(next_limit);
    if check {
        verify(When::AfterCollection, Some(host));
    }
}
