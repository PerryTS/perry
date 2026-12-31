//! The sweep after a marking cycle.
//!
//! The collection that ends a cycle frees no cell. It notes every page in use
//! as `UNSWEPT` (one bitmap per region) and lets the program go on. An unswept page keeps its `mark` and
//! `age` rows, dead cells included; its `fmark` row names the live ones. Until
//! it is swept:
//!
//! - the allocator never sees it: the end empties the lists of partial pages,
//!   and a page enters its list when it is swept;
//! - one with young cells is swept before the next young collection begins
//!   ([`before_young`]), which passes over the others and stops at their cells
//!   as at any old cell. A dead one named by a stale stack word is a leaf;
//! - no cycle starts (`cmark::request_start`), so `fmark` has one meaning.
//!
//! Who sweeps: a birth that needs pages sweeps `sweep_rate` pages for each of
//! them first, so the sweep is over when as many bytes were handed out as the
//! cycle had room for ([`finish_end`]). Pages whose dead cells owe a finalize
//! hook are swept where hooks run: at a point that may collect ([`pay`], what
//! large and external births owe) and at the end of a young collection, as many
//! as that collection passed itself. A full collection sweeps the rest before it
//! begins.

use super::classes::PAGE;
use super::large::{
    L_AGE, L_FINALIZE, L_FMARK, L_MARK, L_PINNED, LARGE_HDR, dead_unswept, run_pages, run_state,
};
use super::page::{F_QUEUED, Page};
use super::region::{FINALIZE, K_LHEAD, K_SMALL, PAGES, Region, SURVIVOR, TOUCHED, UNSWEPT};
use super::{Heap, Mode, heap, remset};
use std::sync::atomic::Ordering::Relaxed;

pub type Hook<'a> = &'a mut dyn FnMut(*mut u8);

/// What a sweep does with a dead cell that owes a finalize hook. A birth sweeps with
/// [`NoHooks`]: its copy of the sweep makes no indirect call, so an allocation stays an
/// allocation for the GC effects table (`scripts/gc_call_effects`).
trait Hooks {
    const RUN: bool;
    fn dead(&mut self, cell: *mut u8);
}
struct NoHooks;
impl Hooks for NoHooks {
    const RUN: bool = false;
    #[inline(always)]
    fn dead(&mut self, _cell: *mut u8) {}
}
impl Hooks for &mut (dyn FnMut(*mut u8) + '_) {
    const RUN: bool = true;
    #[inline(always)]
    fn dead(&mut self, cell: *mut u8) {
        self(cell);
    }
}

impl Heap {
    /// Pages of the last cycle are still unswept.
    #[inline(always)]
    pub fn sweeping(&self) -> bool {
        super::cmark::BUILT
            && (self.names_unjudged || !self.sweep_plain.is_empty() || !self.sweep_hooks.is_empty())
    }
    /// The bit of a large run's state byte this collection marks in.
    #[inline(always)]
    pub fn lmark(&self) -> u8 {
        if self.judge { L_FMARK } else { L_MARK }
    }
}

/// Every old cell of the page that the marker's row does not name is free. A
/// young cell keeps its rows, and the page stays a page of the window that is
/// open. `hook` runs for a dead cell first, if the page's kinds have one.
fn small<H: Hooks>(h: &mut Heap, r: Region, p: usize, hooks: &mut H) {
    let pg = Page(r.page_addr(p));
    r.clear(UNSWEPT, p);
    if H::RUN {
        for i in 0..pg.nslots() {
            let c = pg.slot_addr(i) as *mut u64;
            let live = pg.live_at_end(i >> 6) & (1u64 << (i & 63)) != 0;
            if !live && unsafe { *c } != 0 {
                hooks.dead(c as *mut u8);
                unsafe { *c = 0 };
            }
        }
    }
    if h.poison {
        super::poison::swept_page(pg);
    }
    pg.set_flags(pg.flags() & !F_QUEUED);
    let (mut occupied, mut young, mut dead) = (0usize, 0u64, 0usize);
    let mut born = 0u64;
    for w in 0..pg.geom().bw as usize {
        let live = pg.live_at_end(w);
        pg.fmark(w).store(0, Relaxed);
        unsafe {
            let old = *pg.mark(w) & *pg.age(w);
            dead += (old & !live).count_ones() as usize;
            *pg.mark(w) &= live;
            *pg.age(w) &= live;
            *pg.born(w) &= !old;
            born |= *pg.born(w);
            young |= (*pg.age(w) | *pg.born(w)) & !old;
            occupied += (*pg.mark(w) | *pg.age(w) | *pg.born(w)).count_ones() as usize;
        }
    }
    h.sweep_given += dead * pg.cell_words() * 8;
    if young == 0 {
        r.clear(TOUCHED, p);
        r.clear(SURVIVOR, p);
    }
    if occupied == 0 {
        h.free_page(pg.0);
        return;
    }
    // R-SWEEP-CURSOR. The window goes on over this page. `Page::next_run` passes over
    // old cells and survivors only; the cells born in the window lie below the cursor,
    // and that alone keeps them. So the cursor stays where it is, and the slots freed
    // below it are offered after the young collection that ends the window.
    let from = if born != 0 && !h.sabotage_sweepcursor {
        pg.scan()
    } else {
        0
    };
    super::pass::keep_page_from(h, pg, occupied, from);
}

/// The bits of a run that was swept, the pages after its first one included: they have
/// nothing of their own to sweep. Those past the first page's row word are met one by one.
#[inline(always)]
fn run_swept(run: usize) {
    let (p, n) = (Region::page_index(run), run_pages(run));
    let bits = if n < 64 { (1u64 << n) - 1 } else { !0 };
    unsafe { *Region::of(run).word(UNSWEPT, p >> 6) &= !(bits << (p & 63)) };
}

/// A large run: false when it is dead and owes a hook that cannot run here.
#[inline(always)]
fn large<H: Hooks>(h: &mut Heap, run: usize, hooks: &mut H) -> bool {
    let sp = run_state(run);
    let s = unsafe { *sp };
    let kill_young = s & L_MARK == 0 && h.cm.sab & super::cmark::SAB_NOYOUNGLARGE != 0;
    if !dead_unswept(s) && !kill_young {
        if s & L_MARK != 0 {
            unsafe { *sp = (s & (L_FINALIZE | L_PINNED)) | L_MARK | L_AGE };
        }
        run_swept(run);
        return true;
    }
    let c = (run + LARGE_HDR) as *mut u64;
    if s & L_FINALIZE != 0 && unsafe { *c } != 0 {
        if !H::RUN {
            return false;
        }
        hooks.dead(c as *mut u8);
        unsafe { *c = 0 };
    }
    let (r, p) = (Region::of(run), Region::page_index(run));
    r.clear(FINALIZE, p);
    run_swept(run);
    h.sweep_given += run_pages(run) * PAGE;
    h.free_run(run, run_pages(run));
    true
}

/// THE NAME TABLE IS JUDGED BEFORE THE FIRST PAGE IS SWEPT. The atom table
/// (`string/intern.rs`) names its cells weakly, and the end of a cycle leaves it
/// alone: judging it costs its size, not the program's garbage.
///
/// THE INVARIANT: while `names_unjudged`, no unswept page is swept and no old
/// cell is freed, so every address in the table is a cell with its text and its
/// rows intact, and [`dead_in_unswept`] answers for it. While it is judged the
/// table shows its look-ups no slots, as during marking, so each takes the
/// out-of-line probe, and that one passes over a dead name: a name whose cell
/// will be freed is never handed out, and a new atom of the same text may stand
/// beside it. Once the last slot is judged the table names live cells only, and
/// the first page may go. A malloc cell is no name (atoms are born in the page
/// heap or in the image), so the malloc sweep in the pause frees none.
///
/// Whoever sweeps pays, a page of words of the table for each page he asks for.
/// True: judged.
fn names(h: &mut Heap, pages: usize) -> bool {
    if h.names_unjudged {
        h.names_unjudged = !crate::string::judge_names(pages.saturating_mul(PAGE / 8));
    }
    !h.names_unjudged
}

/// Is the cell at `header` dead by the cycle that ended and not swept yet? For
/// an address that was a cell when the cycle ended, before a page is swept.
pub fn dead_in_unswept(header: usize) -> bool {
    if !super::contains(header) {
        return false;
    }
    let large = header & (PAGE - 1) == LARGE_HDR;
    let at = if large { header - LARGE_HDR } else { header };
    let (r, p) = (Region::of(at), Region::page_index(at));
    if unsafe { *r.word(UNSWEPT, p >> 6) } & (1u64 << (p & 63)) == 0 {
        return false;
    }
    if large {
        return dead_unswept(unsafe { *run_state(at) });
    }
    let pg = Page::of(header);
    let i = pg.slot_of(header);
    pg.live_at_end(i >> 6) & (1u64 << (i & 63)) == 0
}

/// [`pages_of`]. The end of the sweep is an event of the trigger: from here on a cycle
/// may start, and an answer "nothing is due" was given without that question.
fn pages<H: Hooks>(h: &mut Heap, n: usize, until: usize, mut hooks: H) {
    let before = h.sweeping();
    pages_of(h, n, until, &mut hooks);
    if before && !h.sweeping() {
        crate::gc::trigger_watermark::old_room_spent(crate::gc::trigger_watermark::EV_SWEPT);
    }
}

/// Sweep up to `n` pages or runs, and no more once [`Heap::sweep_given`] is
/// `until`; a region that is done is released if it is empty, at most one per page
/// swept. `H::RUN`: finalize hooks may run here.
#[inline(always)]
fn pages_of<H: Hooks>(h: &mut Heap, mut n: usize, until: usize, hooks: &mut H) {
    if n == 0 || !names(h, n) {
        return;
    }
    'regions: while n != 0 && h.sweep_given < until {
        let list = if H::RUN {
            &h.sweep_hooks
        } else {
            &h.sweep_plain
        };
        let Some(&base) = list.last() else { return };
        // The region can have gone with its last cell (a mapping of its own).
        let mapped = h.regions.binary_search_by_key(&base, |s| s.base).is_ok();
        let r = Region(base);
        for w in 0..if mapped { PAGES / 64 } else { 0 } {
            let row = r.word(UNSWEPT, w);
            loop {
                // Read again for each page: the sweep of one clears its bits.
                let owed = unsafe { *r.word(FINALIZE, w) };
                let left = unsafe { *row } & if H::RUN { owed } else { !owed };
                if left == 0 {
                    break;
                }
                let p = w * 64 + left.trailing_zeros() as usize;
                let kind = r.kind(p);
                if p == 0 || !matches!(kind, K_SMALL | K_LHEAD) {
                    r.clear(UNSWEPT, p);
                    continue;
                }
                if n == 0 || h.sweep_given >= until {
                    return;
                }
                n -= 1;
                if kind == K_SMALL {
                    small(h, r, p, hooks);
                    continue;
                }
                let run = r.page_addr(p);
                // A run of a whole region or more is a mapping of its own.
                let shared = run_pages(run) < PAGES;
                if !large(h, run, hooks) {
                    r.set(FINALIZE, p);
                }
                if !shared {
                    continue 'regions;
                }
            }
        }
        // No page of the region is left for this list.
        if n == 0 || h.sweep_given >= until {
            return;
        }
        n -= 1;
        if H::RUN {
            h.sweep_hooks.pop();
            if mapped {
                h.release_region(base);
            }
        } else {
            h.sweep_plain.pop();
            if mapped {
                h.sweep_hooks.push(base);
            }
        }
    }
}

/// A birth needs `n` pages. The pages with hooks wait for a point where hooks
/// run: a large birth owes for them ([`owe`]), a refill leads to a young
/// collection ([`after_young`]).
#[inline]
pub(super) fn on_birth(h: &mut Heap, n: usize) {
    if h.names_unjudged || !h.sweep_plain.is_empty() {
        sweep_for_birth(h, n);
    }
}
#[inline(never)]
fn sweep_for_birth(h: &mut Heap, n: usize) {
    pages(h, n * h.sweep_rate, usize::MAX, NoHooks);
}

/// The end of a young collection: as many pages with hooks as it passed.
pub fn after_young(hook: Hook<'_>) {
    let h = heap();
    if h.sweeping() {
        let n = h.outcome.pages_passed;
        pages(h, n, usize::MAX, &mut *hook);
        pay(hook);
    }
}

/// External bytes or a large cell were born over an unswept heap: their bytes are
/// owed to the sweep.
/// Not swept here: a birth runs inside the code that fills the new cell, and a
/// hook must not. A debt worth a step is an event of the trigger: the evaluation pays it
/// (`gc_check_trigger_evaluate`), and is not to be skipped.
pub(super) fn owe(h: &mut Heap, bytes: usize) {
    h.sweep_owed += bytes;
    if h.sweep_owed >= ROW {
        crate::gc::trigger_watermark::old_room_spent(crate::gc::trigger_watermark::EV_DEBT);
    }
}

/// The hook of a dead cell released `bytes` external bytes.
pub fn gave_back(bytes: usize) {
    heap().sweep_given += bytes;
}

/// R-CYCLE-BAND: births pay for the sweep byte for byte. Sweep until as many
/// bytes came back as they owe, or as many pages were swept as they are worth at
/// the rate of the sweep, or nothing is left: a step follows from the births
/// that owe it, not from the heap. Hooks may run.
///
/// Paid by the word of the page rows: from [`ROW`] bytes on. A visit finds the
/// region and the word again, so one per birth would cost more than the page it
/// sweeps; what stays unpaid is less than that word.
pub fn pay(hook: Hook<'_>) {
    let h = heap();
    if h.cm.sab & super::cmark::SAB_NOPAY != 0 {
        return;
    }
    if h.sweep_owed < ROW {
        return;
    }
    h.sweep_given = 0;
    let mut steps = h.sweep_owed.div_ceil(PAGE).saturating_mul(h.sweep_rate);
    while steps != 0 && h.sweeping() && h.sweep_given < h.sweep_owed {
        let (n, owed) = (steps.min(64), h.sweep_owed);
        steps -= n;
        pages(h, n, owed, &mut *hook);
        pages(h, n, owed, NoHooks);
    }
    h.sweep_owed = 0;
}

/// Do the births since the last step owe as much as a step is worth ([`pay`])?
#[inline(always)]
pub fn owes_step() -> bool {
    heap().sweep_owed >= ROW
}

/// The bytes of the pages one word of a region's page rows stands for.
const ROW: usize = 64 * PAGE;

/// A parked program sweeps: one page of either list.
pub fn park_page(hook: Hook<'_>) {
    let h = heap();
    pages(h, 1, usize::MAX, NoHooks);
    pages(h, 1, usize::MAX, hook);
}

/// Sweep everything that is left.
pub fn finish(hook: Hook<'_>) {
    let h = heap();
    assert!(h.mode == Mode::Idle, "pheap: sweep inside a collection");
    pages(h, usize::MAX, usize::MAX, NoHooks);
    pages(h, usize::MAX, usize::MAX, hook);
}
#[inline]
pub fn pending() -> bool {
    heap().sweeping()
}
/// The thread ends: its cells are walked once more, the unswept dead ones too
/// (what they own is given back by that walk).
pub fn forget_pending() {
    let h = heap();
    // A thread that never used the name table must not create it in order to end.
    if std::mem::take(&mut h.names_unjudged) {
        crate::string::forget_name_judging();
    }
    h.sweep_hooks.append(&mut h.sweep_plain);
    for base in std::mem::take(&mut h.sweep_hooks) {
        if h.regions.binary_search_by_key(&base, |s| s.base).is_ok() {
            for w in 0..PAGES / 64 {
                unsafe { *Region(base).word(UNSWEPT, w) = 0 };
            }
        }
    }
}
/// The running collection ends a marking cycle.
pub fn judging() -> bool {
    super::cmark::BUILT && heap().judge
}

/// The end of the collection that ends a cycle, in `finish_full`'s place. No
/// cell is freed and no young one is read: the window that is open goes on.
/// Every page in use is unswept from here.
pub fn finish_end() {
    super::alloc::retire_all();
    let h = heap();
    assert!(h.judge && h.mode == Mode::Full && !h.sweeping());
    if h.poison {
        super::poison::check_zombies();
    }
    if h.cm.sab & super::cmark::SAB_NOENDLIST != 0 {
        remset::clear_all();
    }
    // A dead parent is about to be swept. A live one still names young cells.
    remset::remset_retain(&mut |parent| super::cmark::kept_at_end(parent));
    let h = heap();
    for q in h.queues.iter_mut() {
        q.clear();
    }
    let all = h.cm.sab2 & super::cmark::S2_UNSWEPTALL != 0;
    for i in 0..h.regions.len() {
        let base = h.regions[i].base;
        let mut hooks = 0;
        for w in 0..PAGES / 64 {
            unsafe {
                // R-UNSWEPT-HEADS: the sweep would visit any other page to clear its bit.
                *Region(base).word(UNSWEPT, w) = if all { !0 } else { Region(base).heads(w) };
                hooks |= *Region(base).word(FINALIZE, w);
            }
        }
        h.sweep_plain.push(base);
        // R-HOOKS-FIRST. External bytes come back from hooks alone, and external births
        // pay byte for byte ([`pay`]). So these pages are on their list from the start:
        // behind the plain pages of their region, the dead stores would be held for as
        // long as the whole sweep takes. The region comes back to this list when its
        // plain pages are done, and is released then if it is empty.
        if hooks != 0 && h.cm.sab2 & super::cmark::S2_HOOKSLAST == 0 {
            h.sweep_hooks.push(base);
        }
    }
    h.names_unjudged = crate::string::open_name_judging();
    h.sweep_owed = 0;
    // All of it within the room of the marking (`cmark::cycle_room`).
    h.sweep_rate = h.committed.div_ceil(h.cm.room.max(PAGE)).max(1);
    let old = h.cm.live_bytes;
    (h.old_bytes, h.old_after_full) = (old, old);
    h.large_after_full = h.cm.live_large;
    h.mode = Mode::Idle;
    h.judge = false;
    h.fulls += 1;
    super::cmark::ended(h);
    crate::gc::trigger_watermark::retire_trigger_watermark();
}

/// A young collection is about to begin. It ages the cells of its pages in
/// place, and a page aged before it was swept would free what was promoted:
/// `fmark` does not name it. So the unswept pages that hold young cells are
/// swept first; the young large runs only leave the list.
pub fn before_young(mut hook: Hook<'_>) {
    let h = heap();
    if !h.sweeping() {
        return;
    }
    assert!(h.mode == Mode::Idle, "pheap: sweep inside a collection");
    if h.cm.sab & super::cmark::SAB_NOYOUNGPAGES != 0 {
        return;
    }
    names(h, usize::MAX);
    // A mixed page never has an open run: the end closed them all.
    for run in h.young_large.clone() {
        large(h, run, &mut NoHooks);
    }
    for i in 0..h.regions.len() {
        let s = h.regions[i];
        if s.n != 1 {
            continue;
        }
        let r = Region(s.base);
        for w in 0..PAGES / 64 {
            let mut left =
                unsafe { *r.word(UNSWEPT, w) & (*r.word(TOUCHED, w) | *r.word(SURVIVOR, w)) };
            while left != 0 {
                let p = w * 64 + left.trailing_zeros() as usize;
                left &= left - 1;
                if r.kind(p) == K_SMALL {
                    small(h, r, p, &mut hook);
                }
            }
        }
    }
}
