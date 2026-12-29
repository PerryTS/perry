//! The sweep after a marking cycle.
//!
//! The collection that ends a cycle frees no old cell. It notes every page in
//! use as `UNSWEPT` (one bitmap per region), sweeps the pages that hold young
//! cells, and lets the program go on. An unswept page keeps its `mark` and
//! `age` rows, dead cells included; its `fmark` row names the live ones. Until
//! it is swept:
//!
//! - the allocator never sees it: the end empties the lists of partial pages,
//!   and a page enters its list when it is swept;
//! - it holds old cells only, so a young collection passes over it, and stops
//!   at its cells as at any old cell. A dead one named by a stale stack word
//!   is a leaf like the others;
//! - no cycle starts (`cmark::request_start`), so `fmark` has one meaning.
//!
//! Who sweeps: a refill that needs a page sweeps one page first, so at least
//! as many pages are swept as handed out. Pages whose dead cells owe a finalize
//! hook are swept at the end of a young collection, where hooks run today, as
//! many as that collection passed itself. A full collection sweeps the rest
//! before it begins.

use super::classes::PAGE;
use super::large::{L_AGE, L_FINALIZE, L_FMARK, L_MARK, L_PINNED, LARGE_HDR, run_pages, run_state};
use super::page::{F_BIRTHS, F_QUEUED, Page};
use super::region::{FINALIZE, K_LHEAD, K_SMALL, PAGES, Region, SURVIVOR, TOUCHED, UNSWEPT};
use super::{GC_FLAG_TENURED, Heap, Mode, flags_of, heap, remset};
use std::sync::atomic::Ordering::Relaxed;

pub type Hook<'a> = &'a mut dyn FnMut(*mut u8);

impl Heap {
    /// Pages of the last cycle are still unswept.
    #[inline(always)]
    pub fn sweeping(&self) -> bool {
        !self.sweep_plain.is_empty() || !self.sweep_hooks.is_empty()
    }
    /// The bit of a large run's state byte this collection marks in.
    #[inline(always)]
    pub fn lmark(&self) -> u8 {
        if self.judge { L_FMARK } else { L_MARK }
    }
}

/// Every cell of the page the marker's row does not name is free, every other
/// one old. `hook` runs for a dead cell first, if the page's kinds have one.
/// Returns the live cells born since the previous collection and their bytes.
fn small(h: &mut Heap, r: Region, p: usize, hook: Option<Hook<'_>>) -> (usize, usize) {
    let pg = Page(r.page_addr(p));
    r.clear(UNSWEPT, p);
    r.clear(TOUCHED, p);
    r.clear(SURVIVOR, p);
    if let Some(hook) = hook {
        for i in 0..pg.nslots() {
            let c = pg.slot_addr(i) as *mut u64;
            let live = pg.fmark(i >> 6).load(Relaxed) & (1u64 << (i & 63)) != 0;
            if !live && unsafe { *c } != 0 {
                hook(c as *mut u8);
                unsafe { *c = 0 };
            }
        }
    }
    if h.poison {
        // The check reads the rows as a page pass finds them: `mark` is what
        // this cycle reached, `age` and `born` are of before the sweep.
        for w in 0..pg.geom().bw as usize {
            unsafe { *pg.mark(w) = pg.fmark(w).load(Relaxed) };
        }
        super::poison::small_page(pg);
    }
    let births = pg.flags() & F_BIRTHS != 0;
    pg.set_flags(pg.flags() & !(F_BIRTHS | F_QUEUED));
    let (mut occupied, mut new) = (0usize, 0usize);
    for w in 0..pg.geom().bw as usize {
        let live = pg.fmark(w).swap(0, Relaxed);
        unsafe {
            let mut b = if births { *pg.born(w) & live } else { 0 };
            while b != 0 {
                let c = pg.slot_addr(w * 64 + b.trailing_zeros() as usize) as *mut u8;
                b &= b - 1;
                if *(c as *const u64) != 0 {
                    *flags_of(c) |= GC_FLAG_TENURED;
                }
            }
            new += (live & !*pg.age(w)).count_ones() as usize;
            *pg.born(w) = 0;
            *pg.mark(w) = live;
            *pg.age(w) = live;
        }
        occupied += live.count_ones() as usize;
    }
    // Read before the page is freed: under `PHEAP_POISON` it is inaccessible then.
    let cell_bytes = pg.cell_words() * 8;
    if occupied == 0 {
        h.free_page(pg.0);
    } else {
        super::pass::keep_page(h, pg, occupied);
    }
    (new, new * cell_bytes)
}

/// A large run: false when it is dead and owes a hook that cannot run here.
fn large(h: &mut Heap, run: usize, hook: Option<Hook<'_>>) -> bool {
    let sp = run_state(run);
    let s = unsafe { *sp };
    if s & L_FMARK != 0 {
        unsafe {
            *sp = (s & (L_FINALIZE | L_PINNED)) | L_MARK | L_AGE;
            if s & super::large::L_BORN != 0 && *((run + LARGE_HDR) as *const u64) != 0 {
                *flags_of((run + LARGE_HDR) as *mut u8) |= GC_FLAG_TENURED;
            }
        }
        Region::of(run).clear(UNSWEPT, Region::page_index(run));
        return true;
    }
    let c = (run + LARGE_HDR) as *mut u64;
    if s & L_FINALIZE != 0 && unsafe { *c } != 0 {
        let Some(hook) = hook else { return false };
        hook(c as *mut u8);
        unsafe { *c = 0 };
    }
    let (r, p) = (Region::of(run), Region::page_index(run));
    r.clear(FINALIZE, p);
    r.clear(UNSWEPT, p);
    h.free_run(run, run_pages(run));
    true
}

/// The next unswept page of `base` this caller may sweep (`hooks`: one that
/// owes hooks, else any other). None: the region has no such page left.
fn next(base: usize, hooks: bool) -> Option<usize> {
    let r = Region(base);
    for w in 0..PAGES / 64 {
        let owed = unsafe { *r.word(FINALIZE, w) };
        let row = r.word(UNSWEPT, w);
        loop {
            let left = unsafe { *row } & if hooks { owed } else { !owed };
            if left == 0 {
                break;
            }
            let p = w * 64 + left.trailing_zeros() as usize;
            if p != 0 && matches!(r.kind(p), K_SMALL | K_LHEAD) {
                return Some(p);
            }
            r.clear(UNSWEPT, p);
        }
    }
    None
}

/// Sweep up to `n` pages or runs; a region that is done is released if it is
/// empty, at most one per page swept. `hook`: finalize hooks may run here.
fn pages(h: &mut Heap, mut n: usize, mut hook: Option<Hook<'_>>) {
    let hooks = hook.is_some();
    while n != 0 {
        let list = if hooks {
            &mut h.sweep_hooks
        } else {
            &mut h.sweep_plain
        };
        let Some(&base) = list.last() else { return };
        n -= 1;
        // The region can have gone with its last cell (a mapping of its own).
        let mapped = h.regions.binary_search_by_key(&base, |s| s.base).is_ok();
        let Some(p) = (if mapped { next(base, hooks) } else { None }) else {
            if hooks {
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
            continue;
        };
        let r = Region(base);
        let hook = hook.as_mut().map(|f| &mut **f as Hook<'_>);
        if r.kind(p) == K_SMALL {
            small(h, r, p, hook);
        } else if !large(h, r.page_addr(p), hook) {
            r.set(FINALIZE, p);
        }
    }
}

/// A refill needs a page.
#[inline(never)]
pub(super) fn on_refill(h: &mut Heap) {
    pages(h, 1, None);
}

/// The end of a young collection: as many pages with hooks as it passed.
pub fn after_young(hook: Hook<'_>) {
    let h = heap();
    if h.sweeping() {
        let n = h.outcome.pages_passed;
        pages(h, n, Some(hook));
    }
}

/// Sweep everything that is left.
pub fn finish(hook: Hook<'_>) {
    let h = heap();
    assert!(h.mode == Mode::Idle, "pheap: sweep inside a collection");
    pages(h, usize::MAX, None);
    pages(h, usize::MAX, Some(hook));
}
pub fn pending() -> bool {
    heap().sweeping()
}
/// The thread ends: its cells are walked once more, the unswept dead ones too
/// (what they own is given back by that walk).
pub fn forget_pending() {
    let h = heap();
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
    heap().judge
}

/// The end of the collection that ends a cycle, in `finish_full`'s place.
/// Every reached cell is old. The dead cells' hooks of the pages that hold
/// young cells have run; those pages are swept here, all others later.
pub fn finish_end() {
    super::alloc::retire_all();
    remset::clear_all();
    let h = heap();
    assert!(h.judge && h.mode == Mode::Full && !h.sweeping());
    if h.poison {
        super::poison::check_zombies();
    }
    for q in h.queues.iter_mut() {
        q.clear();
    }
    // First every page in use is unswept, then the young ones are swept.
    for i in 0..h.regions.len() {
        let base = h.regions[i].base;
        for w in 0..PAGES / 64 {
            unsafe { *Region(base).word(UNSWEPT, w) = !0 };
        }
        h.sweep_plain.push(base);
    }
    let (mut new_cells, mut new_bytes) = (0usize, 0usize);
    for run in std::mem::take(&mut h.young_large) {
        if unsafe { *run_state(run) } & (L_FMARK | L_AGE) == L_FMARK {
            new_cells += 1;
            new_bytes += run_pages(run) * PAGE;
        }
        // Its hook has run: the header word of a dead one is zero.
        large(h, run, None);
    }
    let mut swept = 0;
    for i in 0..h.regions.len() {
        let s = h.regions[i];
        if s.n != 1 {
            continue;
        }
        let r = Region(s.base);
        for w in 0..PAGES / 64 {
            let mut young = unsafe { *r.word(TOUCHED, w) | *r.word(SURVIVOR, w) };
            while young != 0 {
                let p = w * 64 + young.trailing_zeros() as usize;
                young &= young - 1;
                let new = small(h, r, p, None);
                new_cells += new.0;
                new_bytes += new.1;
                swept += 1;
            }
        }
    }
    let old = h.cm.live_bytes;
    (h.old_bytes, h.old_after_full) = (old, old);
    h.large_after_full = h.cm.live_large;
    // The window that ended here is read as every other collection reads its own.
    if h.window_at_full != 0 && !h.sabotage_fullread {
        h.young_reads = [new_cells, h.young_reads[0]];
        h.note_window_share(h.window_at_full, new_bytes);
    }
    // `release_empty` reads the pages this window took from the pool.
    h.outcome = super::YoungOutcome {
        pool_pages: h.pool_taken,
        ..super::YoungOutcome::NONE
    };
    h.pool_taken = 0;
    h.young_bytes = 0;
    h.mode = Mode::Idle;
    h.judge = false;
    h.fulls += 1;
    super::cmark::ended(h, swept);
    crate::gc::trigger_watermark::retire_trigger_watermark();
}
