//! Small-cell allocation: one bump state per class, refilled with the next
//! free run of a page.

use super::classes::{GEOM, MAX_SMALL_BYTES, SMALL_CLASSES, cell_bytes, class_of};
use super::large::alloc_large;
use super::page::{F_QUEUED, Page};
use super::region::{FINALIZE, Region, TOUCHED};
use super::{ClassState, EMPTY, Heap, STATES, heap, state, verify, young_due};

/// The allocation state for an object of `total` bytes (header included, at
/// most `MAX_SMALL_BYTES`). `finalize`: the kind has a finalize hook.
#[inline]
pub fn state_of(total: usize, finalize: bool) -> usize {
    state_id(class_of(total), finalize)
}

/// The allocation state of `class`.
#[inline]
pub fn state_id(class: u8, finalize: bool) -> usize {
    class as usize + if finalize { SMALL_CLASSES } else { 0 }
}

/// A new cell of `class`, uninitialised (zero header word on finalize
/// pages). Never fails and never collects: the caller runs its trigger first.
#[inline]
pub fn alloc_small(class: u8, finalize: bool) -> *mut u8 {
    let id = state_id(class, finalize);
    let st = state(id);
    let bytes = cell_bytes(class);
    unsafe {
        if (*st).offset + bytes > (*st).limit {
            refill_slow(id);
        }
        let o = (*st).offset;
        (*st).offset = o + bytes;
        (*st).data.add(o)
    }
}

/// A cell of `class` from its open run, or null when the run is full or a birth
/// that could not collect left its trigger owed. It opens nothing and asks
/// nothing. Null sends the caller to the arm that answers both questions.
#[inline(always)]
pub fn bump_open_run(class: u8, finalize: bool) -> *mut u8 {
    let Some((st, h)) = super::state_and_heap(state_id(class, finalize)) else {
        return std::ptr::null_mut();
    };
    if h.trigger_owed {
        return std::ptr::null_mut();
    }
    // SAFETY: `st` is the state of `class` on this thread.
    unsafe { bump(st, class) }
}

/// The next cell of the open run of `st`, or null when the run has no room.
///
/// # Safety
/// `st` is a state of `class` of the calling thread.
#[inline(always)]
unsafe fn bump(st: *mut ClassState, class: u8) -> *mut u8 {
    unsafe {
        let o = (*st).offset;
        let end = o + cell_bytes(class);
        if end > (*st).limit {
            return std::ptr::null_mut();
        }
        (*st).offset = end;
        (*st).data.add(o)
    }
}

/// As [`alloc_small`], but null when the state is empty and the nursery
/// budget is spent (the caller must collect first).
#[inline]
pub fn try_alloc_small(class: u8, finalize: bool) -> *mut u8 {
    let st = state(state_id(class, finalize));
    let bytes = cell_bytes(class);
    if unsafe { (*st).offset + bytes > (*st).limit } && young_due() {
        return std::ptr::null_mut();
    }
    alloc_small(class, finalize)
}

/// The class states of this thread, for a caller that makes many young cells
/// in one go: the address is looked up once, the cursors are the shared ones.
pub struct OpenRuns(*mut ClassState);

impl OpenRuns {
    #[inline]
    pub fn of_thread() -> Self {
        Self(state(0))
    }

    /// A cell of `class` (no finalize hook) from its open run, or null. It
    /// opens nothing and asks nothing: a run was handed out behind the trigger.
    #[inline(always)]
    pub fn bump(&mut self, class: u8) -> *mut u8 {
        // SAFETY: a class is below `SMALL_CLASSES`, and the states are this
        // thread's for as long as it runs (the raw pointer keeps `self` here).
        unsafe { bump(self.0.add(class as usize), class) }
    }
}

/// Give state `id` its next free run. False, with the state unchanged, when
/// the nursery budget is spent.
pub fn refill(id: usize) -> bool {
    let st = state(id);
    if unsafe { (*st).offset < (*st).limit } {
        return true;
    }
    if young_due() {
        return false;
    }
    refill_slow(id);
    // This entry never collects; the birth that follows it asks.
    heap().trigger_owed = true;
    true
}

/// [`refill`] for a caller that has just seen the
/// trigger quiet: no trigger is owed for this run.
pub fn refill_quiet(id: usize) -> bool {
    let st = state(id);
    if unsafe { (*st).offset < (*st).limit } {
        return true;
    }
    if young_due() {
        return false;
    }
    refill_slow(id);
    true
}

/// Give state `id` the next free run of the page it already has open. False,
/// with the state unchanged, when that page has none or a birth has to come
/// through [`refill_slow`]. No trigger is asked: a page is finite, and the
/// next one is taken only behind the trigger.
pub fn next_run_of_page(id: usize) -> bool {
    if cfg!(feature = "pheap-audit") {
        return false;
    }
    let (st, h) = (state(id), heap());
    unsafe {
        if (*st).data.is_null()
            || (*st).offset < (*st).limit
            || h.trigger_owed
            || h.stress_every_slow
            || h.stress_every_alloc
            || h.mode != super::Mode::Idle
        {
            return false;
        }
        let pg = Page((*st).data as usize);
        let Some((s, e)) = pg.next_run(pg.scan()) else {
            return false;
        };
        close_run(st, pg);
        open_run(st, pg, s, e);
    }
    true
}

/// Hand slots `[s, e)` of `pg` to `st`.
#[inline(always)]
unsafe fn open_run(st: *mut ClassState, pg: Page, s: usize, e: usize) {
    // The allocation sampler counts every birth and the startup census logs
    // every birth: a run is one cell, so each birth of compiled code comes
    // through a runtime entry that charges or logs it.
    let one_cell =
        crate::arena::alloc_sample::every_birth_enters() || crate::snap_census::logs_births();
    let e = if one_cell { s + 1 } else { e };
    let h = heap();
    let g = pg.geom();
    let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
    unsafe {
        (*st).offset = hb + s * bytes;
        (*st).run_start = (*st).offset;
        (*st).limit = hb + e * bytes;
    }
    pg.set_scan(e);
    h.young_bytes += (e - s) * bytes;
    h.born += (e - s) * bytes;
    // The full marker advances with the program: bytes for bytes at every run.
    if h.cm.phase == super::cmark::Phase::Marking && h.mode == super::Mode::Idle {
        super::cmark::slice(h, (e - s) * bytes);
    }
    // With young collections on, the trigger reads `young_bytes`
    // live against its watermark; only the control arm's reading
    // (old + young as one number) moves here.
    if !super::young_enabled() {
        crate::gc::trigger_watermark::retire_trigger_watermark();
    }
    if h.verify {
        verify::structural(verify::When::Refill);
    }
}

/// A cell that is old from birth: its mark and age bits are set here; the
/// caller writes the header with `GC_FLAG_TENURED`. Legal during a collection.
///
/// It never collects, so new memory (a large cell, a new run) owes the
/// trigger: the next collecting birth asks it ([`super::needs_refill`]), or
/// the creator does once the cell is complete (`gc::old_birth_point`).
pub fn alloc_old(total: usize, finalize: bool) -> *mut u8 {
    if total > MAX_SMALL_BYTES {
        heap().trigger_owed = true;
        return alloc_large(total, true, finalize);
    }
    let class = class_of(total);
    if super::needs_refill(class, finalize) {
        heap().trigger_owed = true;
    }
    let c = alloc_small(class, finalize);
    let pg = Page::of(c as usize);
    let i = pg.slot_of(c as usize);
    unsafe {
        *pg.mark(i >> 6) |= 1u64 << (i & 63);
        *pg.age(i >> 6) |= 1u64 << (i & 63);
    }
    super::cmark::born_small(heap(), pg, i);
    let h = heap();
    let bytes = pg.cell_words() * 8;
    h.old_bytes += bytes;
    // Its run was charged to the young window: an old cell is no part of it.
    h.young_bytes = h.young_bytes.saturating_sub(bytes);
    super::old_born(bytes);
    c
}

/// Record the cells bumped since the run was opened (or last closed) in `born`.
unsafe fn close_run(st: *mut ClassState, pg: Page) {
    unsafe {
        if (*st).offset > (*st).run_start {
            let g = pg.geom();
            let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
            pg.set_born_run(((*st).run_start - hb) / bytes, ((*st).offset - hb) / bytes);
        }
        (*st).run_start = (*st).offset;
    }
}

fn fresh_page(a: usize, class: u8, finalize: bool) -> Page {
    let pg = Page(a);
    pg.init(class, finalize);
    let (r, p) = (Region::of(a), Region::page_index(a));
    r.clear(super::region::UNSWEPT, p);
    r.set(TOUCHED, p);
    if finalize {
        r.set(FINALIZE, p);
    }
    pg
}

/// The next page for state `id`: a free page of the mapped regions, then a
/// partial page of the class, then a page of a new region. `gaps_first`
/// (`Heap::order_pages`: the free pages do not hold the window) swaps the first two.
fn pick_page(h: &mut Heap, id: usize) -> Page {
    let (class, finalize) = ((id % SMALL_CLASSES) as u8, id >= SMALL_CLASSES);
    // THE BIRTH RULE (1): while a collection runs a birth takes a page that
    // was free before it began (pages are freed only by the page pass), never a
    // free run of a used page: such a run holds the cells that died in this
    // collection, whose hooks and weak-table entries are still to be visited.
    let collecting = h.mode != super::Mode::Idle;
    if !h.gaps_first || collecting {
        if let Some(a) = h.take_free_page() {
            return fresh_page(a, class, finalize);
        }
    }
    if let Some(a) = if collecting || h.poison {
        None
    } else {
        h.queues[id].pop()
    } {
        let pg = Page(a);
        debug_assert!(pg.state_id() == id && pg.flags() & F_QUEUED != 0);
        pg.set_flags(pg.flags() & !F_QUEUED);
        Region::of(a).set(TOUCHED, Region::page_index(a));
        return pg;
    }
    fresh_page(h.take_page_growing(), class, finalize)
}

/// `PHEAP_VERIFY`: every cell of the open run of `st`
/// that was handed out while a collection runs carries its mark (the birth
/// colour, `gc::barrier::gc_cycle_birth_to_block_bits`). An unmarked one
/// would be freed by the page pass under its owner. `begin_*` closed every
/// run, so the open part of a run was all handed out during the collection.
unsafe fn verify_births_marked(st: *mut ClassState) {
    if !crate::pheap::SWITCHES {
        return;
    }
    unsafe {
        if (*st).data.is_null() {
            return;
        }
        let pg = Page((*st).data as usize);
        let g = pg.geom();
        let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
        for i in ((*st).run_start - hb) / bytes..((*st).offset - hb) / bytes {
            // Inside the end of a marking cycle a birth stays young and needs none.
            let mark = heap().judge || *pg.mark(i >> 6) & (1u64 << (i & 63)) != 0;
            if !mark {
                panic!(
                    "pheap verify: (g) cell {:#x} was born during the collection and has no mark",
                    pg.slot_addr(i)
                );
            }
        }
    }
}

/// [`verify_births_marked`] for every state: the end of a collection.
pub(super) fn verify_all_births_marked() {
    if !crate::pheap::SWITCHES {
        return;
    }
    for id in 0..STATES {
        unsafe { verify_births_marked(state(id)) };
    }
}

/// Give state `id` a run if it has none. Asks no trigger.
pub(super) fn open_if_closed(id: usize) {
    if unsafe { (*state(id)).data.is_null() } {
        refill_slow(id);
    }
}

fn refill_slow(id: usize) {
    let st = state(id);
    let h = heap();
    h.read_env();
    if h.verify && h.mode != super::Mode::Idle {
        unsafe { verify_births_marked(st) };
    }
    let hb = GEOM[id % SMALL_CLASSES].hdr_words as usize * 8;
    unsafe {
        loop {
            if !(*st).data.is_null() {
                let pg = Page((*st).data as usize);
                close_run(st, pg);
                if let Some((s, e)) = pg.next_run(pg.scan()) {
                    // THE BIRTH RULE (2): while a collection runs a run is ONE cell,
                    // so every birth comes through here and takes its mark below. The pass
                    // then keeps it: a survivor after a young collection, old after a full
                    // (`finish_full` writes its TENURED). Independent of main's birth colour.
                    let birth_in_gc = h.mode != super::Mode::Idle;
                    let one_cell = birth_in_gc || h.stress_every_alloc;
                    let e = if super::SWITCHES && h.stress_every_entry && !birth_in_gc {
                        if id < SMALL_CLASSES {
                            h.stress_classes |= 1 << id;
                        }
                        e.min(s + super::stress_run_cells(h))
                    } else if one_cell {
                        s + 1
                    } else {
                        e
                    };
                    if h.stress_every_alloc && !h.stress_every_entry {
                        super::note_stress_run(h);
                    }
                    #[cfg(feature = "pheap-audit")]
                    let e = if super::audit::every_alloc() {
                        s + 1
                    } else {
                        e
                    };
                    #[cfg(feature = "pheap-audit")]
                    super::audit::note_refill();
                    open_run(st, pg, s, e);
                    if birth_in_gc && !h.judge && !h.sabotage_births {
                        *pg.mark(s >> 6) |= 1u64 << (s & 63);
                        if h.mode == super::Mode::Full {
                            pg.set_flags(pg.flags() | super::page::F_BIRTHS);
                        }
                        h.births_in_gc += 1;
                    }
                    return;
                }
                *st = EMPTY;
            }
            if h.sweeping() && h.mode == super::Mode::Idle {
                super::sweep::on_birth(h, 1);
            }
            let pg = pick_page(h, id);
            // An empty run at the page start: nothing to record, nothing to bump.
            (*st).data = pg.0 as *mut u8;
            (*st).offset = hb;
            (*st).run_start = hb;
            (*st).limit = hb;
        }
    }
}

/// Close every open run: the unused part of each goes back to its page, and
/// the states are empty afterwards. Collections and heap walks start with it.
pub fn retire_all() {
    let h = heap();
    for id in 0..STATES {
        let st = state(id);
        unsafe {
            if (*st).data.is_null() {
                continue;
            }
            let pg = Page((*st).data as usize);
            close_run(st, pg);
            let g = pg.geom();
            let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
            let s = ((*st).offset - hb) / bytes;
            h.young_bytes = h.young_bytes.saturating_sub((*st).limit - (*st).offset);
            h.born -= (*st).limit - (*st).offset;
            // Slots from `s` on were never handed out, so the page's cursor
            // may go back to it.
            pg.set_scan(s);
            // A one-cell run of a collection that was never bumped gives its mark back.
            if h.mode != super::Mode::Idle && !h.judge {
                for i in s..((*st).limit - hb) / bytes {
                    *pg.mark(i >> 6) &= !(1u64 << (i & 63));
                }
            }
            if pg.flags() & F_QUEUED == 0 && pg.next_run(s).is_some() {
                pg.set_flags(pg.flags() | F_QUEUED);
                h.queues[id].push(pg.0);
            }
            *st = EMPTY;
        }
    }
}
