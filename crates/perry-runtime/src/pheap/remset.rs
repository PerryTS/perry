//! Remembered parents: old cells and malloc objects that may hold a
//! reference to a cell that is not old.
//!
//! One list entry per parent (deduplicated by the `REMEMBERED` header flag);
//! a remembered small cell is rescanned whole. A large run also keeps one
//! bit per 8-byte slot, in the run itself (`large::slot_words`), so a young
//! collection reads only the slots that took a store, whatever the size of
//! the run. One dirty bit per page (`large::dirty_words`) says which pages
//! have slot bits: the collection finds them without passing over the others,
//! and ends them by clearing the page's bit. A reference slot of a large cell
//! that lies outside its run (a shape record's word) has no bit: it is
//! rescanned whenever the parent is listed.

use super::classes::PAGE;
use super::large::{SLOT_WORDS, dirty_words, run_pages, slot_words};
use super::{
    GC_FLAG_ARENA, GC_FLAG_TENURED, REMEMBERED, flags_of, heap, is_young_cell, large_run_of,
};

/// The page of `run` that holds `slot`; `None` for a slot outside the run.
#[inline]
pub(super) fn dirty_page(run: usize, slot: usize) -> Option<usize> {
    (slot >= run && slot < run + run_pages(run) * PAGE).then(|| (slot - run) / PAGE)
}

/// Is page `page` of `run` dirty?
#[inline]
pub(super) fn is_dirty(run: usize, page: usize) -> bool {
    let (words, _) = dirty_words(run);
    unsafe { *words.add(page / 64) >> (page % 64) & 1 != 0 }
}

/// The word and the bit of `slot` among the slot bits of its page. A slot
/// belongs to the 8 bytes its address lies in (wasm32 has 4-byte ones).
#[inline]
fn slot_bit(run: usize, slot: usize) -> (usize, u64) {
    let i = (slot - run) % PAGE / 8;
    (i / 64, 1u64 << (i % 64))
}

/// Is `slot`, in page `page` of `run`, due for the next young collection?
#[inline]
pub(super) fn is_due(run: usize, page: usize, slot: usize) -> bool {
    let (w, bit) = slot_bit(run, slot);
    is_dirty(run, page) && unsafe { (*slot_words(run, page))[w] } & bit != 0
}

/// Does the next young collection read `slot` of the old cell or malloc
/// object `parent`? (`PHEAP_VERIFY`)
pub fn reads_slot(parent: *mut u8, slot: usize) -> bool {
    let listed = unsafe { *flags_of(parent) } & REMEMBERED != 0;
    listed
        && large_run_of(parent)
            .and_then(|run| dirty_page(run, slot).map(|page| is_due(run, page, slot)))
            .unwrap_or(true)
}

/// Make `slot`, in page `page` of `run`, due. The first one of a clean page
/// starts the page's slot bits.
#[inline]
fn mark_due(run: usize, page: usize, slot: usize) {
    let (w, mut bit) = slot_bit(run, slot);
    let h = heap();
    if h.sabotage_slotbit {
        bit = 0;
    }
    unsafe {
        let dirty = dirty_words(run).0.add(page / 64);
        let due = slot_words(run, page);
        if *dirty >> (page % 64) & 1 == 0 {
            *dirty |= 1u64 << (page % 64);
            *due = [0; SLOT_WORDS];
        }
        (*due)[w] |= bit;
        if h.sabotage_pageslots {
            *due = [u64::MAX; SLOT_WORDS];
        }
    }
}

fn list(parent: *mut u8, slot: usize) {
    if let Some(run) = large_run_of(parent) {
        if let Some(page) = dirty_page(run, slot).filter(|_| !heap().sabotage_dirty) {
            mark_due(run, page, slot);
        }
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

/// A store into `parent` whose slot is not known (the
/// opaque barrier names the parent only). Every slot of a large run is due.
pub fn remember_all(parent: *mut u8) {
    if unsafe { *flags_of(parent) } & (GC_FLAG_TENURED | GC_FLAG_ARENA) == GC_FLAG_ARENA {
        return;
    }
    if let Some(run) = large_run_of(parent) {
        let (words, count) = dirty_words(run);
        let n = run_pages(run);
        for w in 0..count {
            let bits = (n - w * 64).min(64);
            unsafe { *words.add(w) = u64::MAX >> (64 - bits) };
        }
        for page in 0..n {
            unsafe { *slot_words(run, page) = [u64::MAX; SLOT_WORDS] };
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

/// Call `f(lo, hi)` for every range of due slots of `run`, ascending, and end
/// their bits; a range ends with its page. Work: one word per 64 pages of the
/// run, the slot words of each dirty page, and one step per range. A page is
/// clean before its ranges are handed out, so what `f` lists again in it
/// ([`remset_keep`]) stays for the next collection.
fn take_due_ranges(run: usize, f: &mut dyn FnMut(usize, usize)) {
    let (words, count) = dirty_words(run);
    for w in 0..count {
        let mut from = 0;
        while from < 64 {
            let pages = unsafe { *words.add(w) } & (u64::MAX << from);
            if pages == 0 {
                break;
            }
            let bit = pages.trailing_zeros() as usize;
            from = bit + 1;
            unsafe { *words.add(w) &= !(1u64 << bit) };
            let page = w * 64 + bit;
            let due = unsafe { *slot_words(run, page) };
            let base = run + page * PAGE;
            for_each_bit_range(&due, &mut |lo, hi| f(base + lo * 8, base + hi * 8));
        }
    }
}

/// Call `f(first, end)` for every maximal range of set bits of `bits`.
#[inline]
fn for_each_bit_range(bits: &[u64; SLOT_WORDS], f: &mut dyn FnMut(usize, usize)) {
    let end = SLOT_WORDS * 64;
    let mut i = 0;
    while i < end {
        let rest = bits[i / 64] >> (i % 64);
        if rest == 0 {
            i = (i / 64 + 1) * 64;
            continue;
        }
        i += rest.trailing_zeros() as usize;
        let start = i;
        while i < end {
            // The set bits from `i` up: at most to the end of the word.
            let ones = (!(bits[i / 64] >> (i % 64))).trailing_zeros() as usize;
            i += ones;
            if ones == 0 || i % 64 != 0 {
                break;
            }
        }
        f(start, i);
    }
}

/// Take every remembered parent off the list and call `f(parent, lo, hi)`
/// for it: scan the reference slots with an address in `[lo, hi)` and call
/// [`remset_keep`] for those that hold a cell which stays young. A small
/// cell or malloc object gets one call for the whole object. A large run
/// gets one call per range of due slots, between one call for the slots
/// below the run and one for the slots above it (slots that are not in the
/// run have no bit).
pub fn for_each_remembered(f: &mut dyn FnMut(*mut u8, usize, usize)) {
    let parents = std::mem::take(&mut heap().remset);
    for p in parents {
        let parent = p as *mut u8;
        unsafe { *flags_of(parent) &= !REMEMBERED };
        let Some(run) = large_run_of(parent) else {
            f(parent, 0, usize::MAX);
            continue;
        };
        f(parent, 0, run);
        take_due_ranges(run, &mut |lo, hi| f(parent, lo, hi));
        f(parent, run + run_pages(run) * PAGE, usize::MAX);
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

/// A malloc parent moved (`gc::gc_realloc`): the copy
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

/// The listed parents, for the verifiers.
pub(crate) fn listed_parents() -> Vec<usize> {
    heap().remset.clone()
}

/// Forget every remembered parent (a full collection leaves no young cell).
/// A dirty bit is set only with its run on the list (`list`), so the listed
/// runs are all that hold one.
pub(super) fn clear_all() {
    for p in std::mem::take(&mut heap().remset) {
        let parent = p as *mut u8;
        unsafe { *flags_of(parent) &= !REMEMBERED };
        if let Some(run) = large_run_of(parent) {
            let (words, count) = dirty_words(run);
            for w in 0..count {
                unsafe { *words.add(w) = 0 };
            }
        }
    }
}
