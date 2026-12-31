//! Remembered parents: old cells and malloc objects that may hold a
//! reference to a cell that is not old.
//!
//! One list entry per parent (deduplicated by the `REMEMBERED` header flag);
//! a remembered small cell is rescanned whole. A large run also keeps one
//! bit per 8-byte slot, in the run itself (`large::slot_words`), so a young
//! collection reads only the slots that took a store, whatever the size of
//! the run. One dirty bit per page (`large::dirty_words`) says which pages
//! have a slot bit set: the collection finds them without passing over the
//! others. A reference slot of a large cell that lies outside its run (a shape
//! record's word) has no bit: it is rescanned whenever the parent is listed.
//!
//! THE INVARIANT of the bits: in a listed run a slot word of a clean page is
//! zero. The first listing of a run zeroes all its slot words, once in the
//! run's life; whoever clears a dirty bit zeroes the page's words with it. So
//! a store sets its bit with one OR, and only a word that was zero asks for
//! the dirty bit.

use super::classes::PAGE;
use super::large::{LARGE_HDR, SLOT_WORDS, dirty_words, run_pages, slot_words, slots_started};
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

/// The slot word that holds the bit of the 8 bytes at `run + at`, and the bit.
/// A slot belongs to the 8 bytes its address lies in (wasm32 has 4-byte ones).
#[inline(always)]
fn slot_bit(run: usize, at: usize) -> (*mut u64, u64) {
    (slot_words(run).wrapping_add(at / 512), 1 << (at / 8 % 64))
}

/// Is `slot`, in page `page` of `run`, due for the next young collection?
#[inline]
pub(super) fn is_due(run: usize, page: usize, slot: usize) -> bool {
    let (word, bit) = slot_bit(run, slot - run);
    is_dirty(run, page) && unsafe { *word } & bit != 0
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

/// The bits `bits` of one slot word, the one of the slot at `run + at`, are
/// due. The run is listed or about to be, and its slot words are started.
#[inline(always)]
unsafe fn mark_due(run: usize, at: usize, bits: u64) {
    unsafe {
        let word = slot_bit(run, at).0;
        let was = *word;
        *word = was | bits;
        if was == 0 {
            mark_dirty(run, at / PAGE);
        }
    }
}

#[inline(never)]
unsafe fn mark_dirty(run: usize, page: usize) {
    unsafe { *dirty_words(run).0.add(page / 64) |= 1 << (page % 64) };
}

/// `slot` of the listed large run `run` is due; a slot outside the run has no
/// bit.
#[inline(always)]
unsafe fn mark_slot(run: usize, slot: usize) {
    let at = slot.wrapping_sub(run);
    if at < run_pages(run) * PAGE {
        unsafe { mark_due(run, at, slot_bit(run, at).1) };
    }
}

/// [`mark_slot`] under a `PHEAP_SABOTAGE` word of the record.
#[cold]
#[inline(never)]
unsafe fn mark_slot_sabotaged(run: usize, slot: usize) {
    let (h, Some(page)) = (heap(), dirty_page(run, slot)) else {
        return;
    };
    if h.sabotage_dirty {
        return;
    }
    unsafe {
        mark_dirty(run, page);
        if h.sabotage_pageslots {
            slot_words(run)
                .add(page * SLOT_WORDS)
                .write_bytes(0xff, SLOT_WORDS);
        }
    }
}

/// The slot words of `run` hold a value from here on.
#[inline]
unsafe fn start_slots(run: usize) {
    unsafe {
        if *slots_started(run) == 0 {
            *slots_started(run) = 1;
            slot_words(run).write_bytes(0, run_pages(run) * SLOT_WORDS);
        }
    }
}

fn list(parent: *mut u8, slot: usize) {
    if let Some(run) = large_run_of(parent) {
        unsafe {
            start_slots(run);
            if heap().sabotage_record {
                mark_slot_sabotaged(run, slot);
            } else {
                mark_slot(run, slot);
            }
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

/// Does the list entry of the page-heap cell with header `parent` and header
/// flags `flags` cover every slot of it? True for a listed small cell.
#[inline(always)]
pub fn listed_whole(parent: usize, flags: u8) -> bool {
    flags & REMEMBERED != 0 && parent % PAGE != LARGE_HDR
}

/// [`remember`] for the store barrier: `parent` is the header of an old cell
/// of this thread's page heap, `flags` its header flags, and the cell is not
/// [`listed_whole`].
#[inline(always)]
pub fn remember_old(parent: usize, flags: u8, slot: usize) {
    if flags & REMEMBERED == 0 || heap().sabotage_record {
        return list(parent as *mut u8, slot);
    }
    unsafe { mark_slot(parent - LARGE_HDR, slot) };
}

/// [`remember_old`] where one OR does it: `slot` lies in a listed large run,
/// and its slot word has a bit already, so the page is dirty. False, and
/// nothing done: every other case.
#[inline(always)]
pub fn record_beside(parent: usize, flags: u8, slot: usize) -> bool {
    if flags & REMEMBERED == 0 {
        return false;
    }
    let run = parent - LARGE_HDR;
    let at = slot.wrapping_sub(run);
    if at >= run_pages(run) * PAGE {
        return false;
    }
    let (word, bit) = slot_bit(run, at);
    unsafe {
        let was = *word;
        if was == 0 {
            return false;
        }
        #[cfg(test)]
        if crate::arena::sabotage::skipping(crate::arena::sabotage::BESIDE) {
            return true;
        }
        *word = was | bit;
    }
    true
}

/// Does the store barrier check that a parent is the start of a cell
/// (`check_barrier_parent`)?
#[inline(always)]
pub fn checks_barrier_parents() -> bool {
    heap().verify
}

/// [`remember`] for each of the `count` slots from `slots` up in the old large
/// cell `parent` whose word `due` answers for: one write per slot word.
pub fn remember_range(parent: *mut u8, slots: usize, count: usize, due: impl Fn(u64) -> bool) {
    let child = |i: usize| due(unsafe { *((slots + i * 8) as *const u64) });
    let run = large_run_of(parent).filter(|&run| {
        let inside = slots >= run && slots + count * 8 <= run + run_pages(run) * PAGE;
        inside && !heap().sabotage_record
    });
    let Some(run) = run else {
        for i in (0..count).filter(|&i| child(i)) {
            remember(parent, slots + i * 8);
        }
        return;
    };
    let mut i = 0;
    while i < count {
        let at = slots + i * 8 - run;
        let first = at / 8 % 64;
        let n = (64 - first).min(count - i);
        let bits = (0..n).fold(0u64, |bits, k| bits | (child(i + k) as u64) << (first + k));
        if bits != 0 {
            // Lists the run, and starts its slot words, with the first one.
            remember(
                parent,
                slots + (i + bits.trailing_zeros() as usize - first) * 8,
            );
            unsafe { mark_due(run, at, bits) };
        }
        i += n;
    }
}

/// `copy` is a verbatim copy of `source`, both old cells: every slot that is
/// due in `source` is due in `copy`, which is listed if there is one. The work
/// is the dirty pages of the source. False, and nothing done, unless both are
/// large runs and `copy` has the pages of `source`.
pub fn carry_due(source: *mut u8, copy: *mut u8) -> bool {
    let (Some(from), Some(to)) = (large_run_of(source), large_run_of(copy)) else {
        return false;
    };
    if run_pages(to) < run_pages(from) || heap().sabotage_record {
        return false;
    }
    if unsafe { *flags_of(source) } & REMEMBERED == 0 {
        // Not listed: no slot of it names a cell that is not old.
        return true;
    }
    let (dirty, count) = dirty_words(from);
    for w in 0..count {
        let mut pages = unsafe { *dirty.add(w) };
        while pages != 0 {
            let first = (w * 64 + pages.trailing_zeros() as usize) * SLOT_WORDS;
            pages &= pages - 1;
            for word in first..first + SLOT_WORDS {
                let bits = unsafe { *slot_words(from).add(word) };
                if bits != 0 {
                    let at = word * 512;
                    // Lists the copy, and starts its slot words, with the first one.
                    remember(copy, to + at + bits.trailing_zeros() as usize * 8);
                    unsafe { mark_due(to, at, bits) };
                }
            }
        }
    }
    true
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
        unsafe { start_slots(run) };
        for w in 0..count {
            let bits = (n - w * 64).min(64);
            unsafe { *words.add(w) = u64::MAX >> (64 - bits) };
        }
        unsafe { slot_words(run).write_bytes(0xff, n * SLOT_WORDS) };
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

/// The slots of a remembered parent that a young collection reads: those with
/// an address in `[lo, hi)`; where that is one page of a large run, only the
/// ones that took a store.
#[derive(Clone, Copy)]
pub struct DueSlots {
    pub lo: usize,
    pub hi: usize,
    bits: Option<[u64; SLOT_WORDS]>,
}

impl DueSlots {
    /// Every slot of the parent.
    pub const ALL: Self = Self::span(0, usize::MAX);

    /// Every slot in `[lo, hi)`.
    pub const fn span(lo: usize, hi: usize) -> Self {
        Self { lo, hi, bits: None }
    }

    /// Unit tests: the slots `bits` names in the page at `lo`.
    #[cfg(test)]
    pub fn of_page_in_tests(lo: usize, bits: [u64; SLOT_WORDS]) -> Self {
        let (hi, bits) = (lo + PAGE, Some(bits));
        Self { lo, hi, bits }
    }

    /// Is the slot at `at` one of them?
    #[inline]
    pub fn holds(&self, at: usize) -> bool {
        let set = |bits: &[u64; SLOT_WORDS]| bits[at % PAGE / 512] >> (at / 8 % 64) & 1 != 0;
        self.lo <= at && at < self.hi && self.bits.as_ref().is_none_or(set)
    }

    /// Call `f(i)`, ascending, for each of the `count` slots `first + i * 8`
    /// that is due. All of them lie in `[lo, hi)`. The work is the due slots
    /// and the slot words they lie in.
    ///
    /// `f` is called at one place, so that the mark loop's visit is expanded in the loop,
    /// as in the loop over a whole array, and is no call per slot.
    #[inline(always)]
    pub fn for_each_in(&self, first: usize, count: usize, mut f: impl FnMut(usize)) {
        // Every slot is due: as if each of its words had every bit.
        let bits = self.bits.as_ref();
        let from = if bits.is_some() { first % PAGE / 8 } else { 0 };
        let end = from + count;
        for w in from / 64..end.div_ceil(64) {
            let mut word = bits.map_or(!0, |bits| bits[w]);
            if w == from / 64 {
                word &= !0 << (from % 64);
            }
            if end < (w + 1) * 64 {
                word &= !(!0 << (end % 64));
            }
            while word != 0 {
                f(w * 64 + word.trailing_zeros() as usize - from);
                word &= word - 1;
            }
        }
    }

    /// Call `f(lo, hi)` for every maximal range of them, ascending.
    pub fn for_each_range(&self, f: &mut dyn FnMut(usize, usize)) {
        if self.bits.is_none() {
            return f(self.lo, self.hi);
        }
        let mut open: Option<(usize, usize)> = None;
        self.for_each_in(self.lo, PAGE / 8, |i| {
            let at = self.lo + i * 8;
            match &mut open {
                Some((_, end)) if *end == at => *end = at + 8,
                _ => {
                    if let Some((lo, hi)) = open.replace((at, at + 8)) {
                        f(lo, hi);
                    }
                }
            }
        });
        if let Some((lo, hi)) = open {
            f(lo, hi);
        }
    }
}

/// End the due slots of `run`: call `f` with those of each dirty page,
/// ascending. Work: one word per 64 pages of the run and the slot words of
/// each dirty page. A page is clean before `f` gets its slots, so what `f`
/// lists again in it ([`remset_keep`]) stays for the next collection.
fn take_due(run: usize, f: &mut dyn FnMut(&DueSlots)) {
    let (words, count) = dirty_words(run);
    for w in 0..count {
        let mut pages = unsafe { std::mem::take(&mut *words.add(w)) };
        while pages != 0 {
            let page = w * 64 + pages.trailing_zeros() as usize;
            pages &= pages - 1;
            let slots = unsafe { slot_words(run).add(page * SLOT_WORDS) };
            let slots = slots as *mut [u64; SLOT_WORDS];
            let lo = run + page * PAGE;
            f(&DueSlots {
                lo,
                hi: lo + PAGE,
                bits: Some(unsafe { std::mem::take(&mut *slots) }),
            });
        }
    }
}

/// Take every remembered parent off the list and call `f(parent, due)` for
/// it: scan the reference slots `due` names and call [`remset_keep`] for those
/// that hold a cell which stays young. A small cell or malloc object gets one
/// call for the whole object. A large run gets one call per page with a due
/// slot, between one call for the slots below the run and one for the slots
/// above it (slots that are not in the run have no bit).
pub fn for_each_remembered(f: &mut dyn FnMut(*mut u8, &DueSlots)) {
    let parents = std::mem::take(&mut heap().remset);
    for p in parents {
        let parent = p as *mut u8;
        unsafe { *flags_of(parent) &= !REMEMBERED };
        let Some(run) = large_run_of(parent) else {
            f(parent, &DueSlots::ALL);
            continue;
        };
        f(parent, &DueSlots::span(0, run));
        take_due(run, &mut |due| f(parent, due));
        f(
            parent,
            &DueSlots::span(run + run_pages(run) * PAGE, usize::MAX),
        );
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
/// runs are all that hold one, and all that hold a slot bit.
pub(super) fn clear_all() {
    for p in std::mem::take(&mut heap().remset) {
        let parent = p as *mut u8;
        unsafe { *flags_of(parent) &= !REMEMBERED };
        if let Some(run) = large_run_of(parent) {
            take_due(run, &mut |_| ());
        }
    }
}
