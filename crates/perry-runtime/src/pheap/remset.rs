//! Remembered parents: old cells and malloc objects that may hold a
//! reference to a cell that is not old.
//!
//! One list entry per parent (deduplicated by the `REMEMBERED` header flag);
//! a remembered small cell is rescanned whole. A large run also keeps a dirty
//! bit per page in its region header, index `(slot address / 4096) % 512`, so
//! only pages that took a store are rescanned. For a run that spans several
//! regions one bit stands for every page with that index.

use super::classes::PAGE;
use super::large::run_pages;
use super::region::{DIRTY, PAGES, Region};
use super::{
    GC_FLAG_ARENA, GC_FLAG_TENURED, REMEMBERED, flags_of, heap, is_young_cell, large_run_of,
};

#[inline]
fn dirty_index(addr: usize) -> usize {
    (addr / PAGE) % PAGES
}

fn list(parent: *mut u8, slot: usize) {
    if let Some(run) = large_run_of(parent) {
        Region::of(run).set(DIRTY, dirty_index(slot));
    }
    unsafe {
        let f = flags_of(parent);
        if *f & REMEMBERED == 0 {
            *f |= REMEMBERED;
            heap().remset.push(parent as usize);
        }
    }
}

/// A reference to a cell that is not old was stored into `slot` of `parent`.
/// Parents that are not old cells or malloc objects need no record.
pub fn remember(parent: *mut u8, slot: usize) {
    if unsafe { *flags_of(parent) } & (GC_FLAG_TENURED | GC_FLAG_ARENA) == GC_FLAG_ARENA {
        return;
    }
    list(parent, slot);
}

/// EXPERIMENT B STEP IV: a store into `parent` whose slot is not known (the
/// opaque barrier names the parent only). A large run gets every page dirty.
pub fn remember_all(parent: *mut u8) {
    if unsafe { *flags_of(parent) } & (GC_FLAG_TENURED | GC_FLAG_ARENA) == GC_FLAG_ARENA {
        return;
    }
    if let Some(run) = large_run_of(parent) {
        let r = Region::of(run);
        for i in 0..run_pages(run).min(PAGES) {
            r.set(DIRTY, dirty_index(run + i * PAGE));
        }
    }
    list(parent, parent as usize);
}

/// The store check in full: `child` was stored into `slot` of `parent`.
#[inline]
pub fn record_store(parent: *mut u8, slot: usize, child: usize) {
    if is_young_cell(child) {
        remember(parent, slot);
    }
}

/// During a young collection: `slot` of `parent` holds a cell that is still
/// young after this collection, and `parent` is old after it. Keeps the
/// parent on the list for the next young collection.
pub fn remset_keep(parent: *mut u8, slot: usize) {
    list(parent, slot);
}

/// Take every remembered parent off the list and call `f(parent, lo, hi)`
/// for it: scan the reference slots with an address in `[lo, hi)` and call
/// [`remset_keep`] for those that hold a cell which stays young. A small
/// cell or malloc object gets one call for the whole object, a large run one
/// call per range of dirty pages.
pub fn for_each_remembered(f: &mut dyn FnMut(*mut u8, usize, usize)) {
    let parents = std::mem::take(&mut heap().remset);
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for p in parents {
        let parent = p as *mut u8;
        unsafe { *flags_of(parent) &= !REMEMBERED };
        let Some(run) = large_run_of(parent) else {
            f(parent, 0, usize::MAX);
            continue;
        };
        let (r, n) = (Region::of(run), run_pages(run));
        ranges.clear();
        let mut i = 0;
        while i < n {
            if !r.test(DIRTY, dirty_index(run + i * PAGE)) {
                i += 1;
                continue;
            }
            let s = i;
            while i < n && r.test(DIRTY, dirty_index(run + i * PAGE)) {
                i += 1;
            }
            ranges.push((run + s * PAGE, run + i * PAGE));
        }
        for i in 0..n.min(PAGES) {
            r.clear(DIRTY, dirty_index(run + i * PAGE));
        }
        for &(lo, hi) in &ranges {
            f(parent, lo, hi);
        }
    }
}

/// Drop the listed parents for which `alive` is false (a malloc parent that
/// its sweep is about to free).
pub fn remset_retain(alive: &mut dyn FnMut(*mut u8) -> bool) {
    let mut list = std::mem::take(&mut heap().remset);
    list.retain(|&p| alive(p as *mut u8));
    let h = heap();
    list.append(&mut h.remset);
    h.remset = list;
}

/// EXPERIMENT B STEP IV: a malloc parent moved (`gc::gc_realloc`): the copy
/// carries the `REMEMBERED` flag, so its list entry follows it.
pub fn remset_moved(old: *mut u8, new: *mut u8) {
    if unsafe { *flags_of(new) } & REMEMBERED == 0 {
        return;
    }
    for p in heap().remset.iter_mut() {
        if *p == old as usize {
            *p = new as usize;
        }
    }
}

/// Parents on the list.
pub fn remset_len() -> usize {
    heap().remset.len()
}

/// Forget every remembered parent (a full collection leaves no young cell).
pub(super) fn clear_all() {
    for p in std::mem::take(&mut heap().remset) {
        unsafe { *flags_of(p as *mut u8) &= !REMEMBERED };
    }
    for s in heap().regions.iter() {
        for w in 0..PAGES / 64 {
            unsafe { *Region(s.base).word(DIRTY, w) = 0 };
        }
    }
}
