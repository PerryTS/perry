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
use super::large::{L_AGE, L_FINALIZE, L_MARK, L_PINNED, LARGE_HDR, run_pages, run_state};
use super::page::{F_BIRTHS, F_PINNED, F_QUEUED, Page};
use super::region::{FINALIZE, K_LHEAD, K_SMALL, PAGES, Region, SURVIVOR, TOUCHED};
use super::verify::{When, verify};
use super::{
    GC_FLAG_TENURED, Heap, Host, Kind, Mode, contains, flags_of, for_each_remembered, heap,
    is_cell_start, remset, remset_keep,
};

/// Result of [`set_mark`].
#[derive(Clone, Copy)]
pub struct Marked {
    /// The cell was already marked: it is old (young collection) or was reached before.
    pub was_set: bool,
    /// The cell's age bit: it is old after this collection. Clear: it is a
    /// survivor after a young collection, so still young.
    pub aged: bool,
}

/// Mark the cell with this header as reached. When this promotes it (a
/// reached survivor in a young collection, any cell in a full one) the header
/// gets `GC_FLAG_TENURED`. The caller scans the cell if `was_set` is false.
#[inline]
pub fn set_mark(header: *mut u8) -> Marked {
    let a = header as usize;
    let h = heap();
    unsafe {
        if a & (PAGE - 1) == LARGE_HDR {
            let run = a - LARGE_HDR;
            let sp = run_state(run);
            let s = *sp;
            let (was_set, aged) = (s & L_MARK != 0, s & L_AGE != 0);
            if !was_set {
                *sp = s | L_MARK;
                if aged || h.mode == Mode::Full {
                    *flags_of(header) |= GC_FLAG_TENURED;
                }
                if aged && h.mode == Mode::Young {
                    h.old_bytes += run_pages(run) * PAGE;
                    h.outcome.promoted_cells += 1;
                    h.outcome.large_promoted_bytes += run_pages(run) * PAGE;
                }
            }
            return Marked { was_set, aged };
        }
        let pg = Page::of(a);
        let i = pg.slot_of(a);
        let (w, b) = (i >> 6, 1u64 << (i & 63));
        let m = *pg.mark(w);
        let (was_set, aged) = (m & b != 0, *pg.age(w) & b != 0);
        if !was_set {
            *pg.mark(w) = m | b;
            if aged || h.mode == Mode::Full {
                *flags_of(header) |= GC_FLAG_TENURED;
            }
            if aged && h.mode == Mode::Young {
                h.old_bytes += pg.cell_words() * 8;
                h.outcome.promoted_cells += 1;
            }
        }
        Marked { was_set, aged }
    }
}

/// Is the cell with this header marked?
#[inline]
pub fn test_mark(header: *mut u8) -> bool {
    let a = header as usize;
    unsafe {
        if a & (PAGE - 1) == LARGE_HDR {
            return *run_state(a - LARGE_HDR) & L_MARK != 0;
        }
        let pg = Page::of(a);
        let i = pg.slot_of(a);
        *pg.mark(i >> 6) & (1u64 << (i & 63)) != 0
    }
}

/// After the trace of a collection: did the cell with this header die in it?
#[inline]
pub fn died(header: *mut u8) -> bool {
    !test_mark(header)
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

/// Start a young collection: close the open runs.
pub fn begin_young() {
    assert!(heap().mode == Mode::Idle, "pheap: collection inside a collection");
    super::note_peak();
    let h = heap();
    h.read_env();
    // The trigger compared the bytes handed out, unused run tails included.
    h.outcome = super::YoungOutcome {
        allocated_bytes: h.young_bytes,
        entry_survivor_bytes: h.outcome.new_live_bytes,
        remset_len: h.remset.len(),
        ..super::YoungOutcome::NONE
    };
    h.old_at_begin = h.old_bytes;
    h.remset_max = h.remset_max.max(h.remset.len());
    retire_all();
    heap().mode = Mode::Young;
}

/// Start a full collection: close the open runs, clear every mark, forget
/// the remembered parents.
pub fn begin_full() {
    assert!(heap().mode == Mode::Idle, "pheap: collection inside a collection");
    super::note_peak();
    retire_all();
    remset::clear_all();
    let h = heap();
    h.read_env();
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
fn keep_page(h: &mut Heap, pg: Page, occupied: usize) {
    pg.set_scan(0);
    // STEP IX: with PHEAP_POISON no page is refilled.
    if occupied < pg.nslots() && pg.flags() & F_QUEUED == 0 && !h.poison {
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
    let (mut pages_passed, mut pages_freed, mut large_new_bytes) = (0usize, 0usize, 0usize);
    for run in std::mem::take(&mut h.young_large) {
        let sp = run_state(run);
        let s = unsafe { *sp };
        if s & L_MARK == 0 {
            pages_freed += run_pages(run);
            h.free_run(run, run_pages(run));
        } else if s & L_AGE != 0 {
            unsafe { *sp = (s & (L_FINALIZE | L_PINNED)) | L_MARK | L_AGE };
        } else {
            unsafe { *sp = (s & (L_FINALIZE | L_PINNED)) | L_AGE };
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
                let cells_before = new_live_cells;
                for w in 0..pg.geom().bw as usize {
                    unsafe {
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
                        occupied += new_age.count_ones() as usize;
                        survivors |= new_age & !new_mark;
                    }
                }
                new_live_bytes += (new_live_cells - cells_before) * pg.cell_words() * 8;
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
    // EXPERIMENT B STEP IV: an empty region stays mapped after a young
    // collection (its pages are in the pool); only a full collection unmaps.
    h.outcome.new_live_bytes = new_live_bytes;
    h.outcome.new_live_cells = new_live_cells;
    // STEP XIII (R-YOUNG-TRACE): the reading of the window that just ended, and the one before it.
    h.young_reads = [new_live_cells, h.young_reads[0]];
    h.outcome.promoted_bytes = h.old_bytes.saturating_sub(h.old_at_begin);
    // STEP V-C: nothing goes back to the system here. The collector calls
    // `return_surplus` once the nursery policy has the next window's limit; it
    // reads the pages this window took from the pool.
    h.outcome.pool_pages = h.pool_taken;
    h.outcome.pages_passed = pages_passed;
    h.outcome.pages_freed = pages_freed;
    h.outcome.large_new_bytes = large_new_bytes;
    h.pool_taken = 0;
    crate::gc::trigger_watermark::retire_trigger_watermark(); // old bytes moved (promotions)
    h.youngs += 1;
    h.young_bytes = 0;
    h.mode = Mode::Idle;
}

/// Full collection: a reached large run is old; false for an unreached one.
fn keep_large(run: usize, old: &mut usize) -> bool {
    let sp = run_state(run);
    let s = unsafe { *sp };
    if s & L_MARK == 0 {
        return false;
    }
    unsafe { *sp = (s & (L_FINALIZE | L_PINNED)) | L_MARK | L_AGE };
    if s & super::large::L_BORN != 0 {
        // Step v: born during this collection (or reached: then it has the flag already).
        let c = (run + LARGE_HDR) as *mut u8;
        unsafe {
            if *(c as *const u64) != 0 {
                *flags_of(c) |= GC_FLAG_TENURED;
            }
        }
    }
    *old += run_pages(run) * PAGE;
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
    let mut dead_spans: Vec<usize> = Vec::new();
    for si in 0..h.regions.len() {
        let s = h.regions[si];
        let r = Region(s.base);
        if s.n > 1 {
            if !keep_large(s.base + PAGE, &mut old) {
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
                    let mut occupied = 0usize;
                    if h.poison {
                        super::poison::small_page(pg);
                    }
                    // Step v: cells born during this collection get their TENURED here.
                    let births = pg.flags() & F_BIRTHS != 0;
                    if births {
                        pg.set_flags(pg.flags() & !F_BIRTHS);
                    }
                    for w in 0..pg.geom().bw as usize {
                        unsafe {
                            let m = *pg.mark(w);
                            if births {
                                let mut b = *pg.born(w) & m;
                                while b != 0 {
                                    let c = pg.slot_addr(w * 64 + b.trailing_zeros() as usize) as *mut u8;
                                    b &= b - 1;
                                    if *(c as *const u64) != 0 {
                                        *flags_of(c) |= GC_FLAG_TENURED;
                                    }
                                }
                            }
                            if *pg.born(w) != 0 {
                                *pg.born(w) = 0;
                            }
                            if *pg.age(w) != m {
                                *pg.age(w) = m;
                            }
                            occupied += m.count_ones() as usize;
                        }
                    }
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
                    if !keep_large(run, &mut old) {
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
    h.release_empty();
    h.young_large.clear();
    h.old_bytes = old;
    h.old_after_full = old;
    // No survivor is left: every reached cell is old.
    h.outcome = super::YoungOutcome::NONE;
    h.pool_taken = 0;
    h.young_bytes = 0;
    h.mode = Mode::Idle;
    h.fulls += 1;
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
    }
}

/// Every allocated cell with a written header on a page or run noted by
/// [`note_pinned`]. `f` answers whether the cell is still pinned; a page on
/// which none is loses its note. Closes the open runs first.
pub fn for_each_pinned_candidate(f: &mut dyn FnMut(*mut u8) -> bool) {
    retire_all();
    let spans = heap().regions.clone();
    let mut large = |run: usize, f: &mut dyn FnMut(*mut u8) -> bool| unsafe {
        let sp = run_state(run);
        if *sp & L_PINNED != 0 {
            let c = (run + LARGE_HDR) as *mut u64;
            if !(*c != 0 && f(c as *mut u8)) {
                *sp &= !L_PINNED;
            }
        }
    };
    for s in spans {
        let r = Region(s.base);
        if s.n > 1 {
            large(s.base + PAGE, f);
            continue;
        }
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    if pg.flags() & F_PINNED != 0 {
                        let mut any = false;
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
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    large(run, f);
                    p += run_pages(run).min(PAGES) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
}

fn dead_large(run: usize, f: &mut dyn FnMut(*mut u8)) {
    let s = unsafe { *run_state(run) };
    let c = (run + LARGE_HDR) as *mut u64;
    if s & L_FINALIZE != 0 && s & L_MARK == 0 && unsafe { *c } != 0 {
        f(c as *mut u8);
        unsafe { *c = 0 };
    }
}

/// After the trace: call `f` for every dead cell of a finalize kind (in a
/// young collection: of the visited pages and the young large runs), then
/// zero its header word, so no cell is reported twice.
pub fn for_each_dead_finalizable(f: &mut dyn FnMut(*mut u8)) {
    let full = heap().mode == Mode::Full;
    let spans = heap().regions.clone();
    if !full {
        // EXPERIMENT B STEP IV: a young large run of a finalize kind that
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
                let pg = Page(r.page_addr(p));
                for i in 0..pg.nslots() {
                    let c = pg.slot_addr(i) as *mut u64;
                    if unsafe { *c } != 0 && !pg.bits(i).0 {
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
    if !contains(value) {
        return false;
    }
    debug_assert!(is_cell_start(value), "pheap: {value:#x} is not a cell start");
    let m = set_mark(value as *mut u8);
    if !m.was_set {
        work.push(value);
    }
    !m.aged
}

/// A whole young collection for a host that leaves the trace to the heap.
pub fn collect_young(host: &mut dyn Host) {
    begin_young();
    let mut work: Vec<usize> = Vec::new();
    host.roots(Kind::Young, &mut |v| {
        reach(v, &mut work);
    });
    for_each_remembered(&mut |parent, lo, hi| {
        host.trace(parent, lo, hi, &mut |slot, v| {
            if reach(v, &mut work) {
                remset_keep(parent, slot);
            }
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

/// A whole full collection for a host that leaves the trace to the heap.
pub fn collect_full(host: &mut dyn Host) {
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
    for_each_dead_finalizable(&mut |c| host.finalize(c));
    finish_full();
    if check {
        verify(When::AfterCollection, Some(host));
    }
}
