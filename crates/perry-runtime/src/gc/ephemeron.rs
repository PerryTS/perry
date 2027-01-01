//! Conditional edges discovered by a collection, never a mutator registry.
//! The seed queue is the weak-table counterpart of MARK_SEEDS: visitors put
//! traced tables here and the active collector immediately takes ownership.
//! Budgeted non-moving cycles retain their work in GcCycleState; copying
//! cycles retain it in CopyingNurseryCollector. Neither roots a key.
use super::*;
use crate::weakref::storage::WeakStorage;
use std::cell::RefCell;

/// Mark verification follows a value only when its key independently lives.
/// Key words remain weak; rewrite and generational coverage still visit both.
pub(super) unsafe fn value_slot_is_enabled(
    header: *mut GcHeader,
    slot: *mut u64,
    minor: bool,
) -> bool {
    if (*header).obj_type != GC_TYPE_WEAK_STORAGE {
        return false;
    }
    let table = (header as *mut u8)
        .add(GC_HEADER_SIZE)
        .cast::<WeakStorage>();
    let offset = (slot as usize).wrapping_sub((*table).entries() as usize);
    let stride = std::mem::size_of::<crate::weakref::storage::Entry>();
    if offset >= (*table).len as usize * stride || offset % stride != 8 {
        return false;
    }
    let key = (*(*table).entries().add(offset / stride)).key;
    if key == crate::value::TAG_UNDEFINED {
        return false;
    }
    let valid = hot_incremental_mark_valid_ptrs().get();
    if !valid.is_null() {
        return !crate::weakref::weak_target_should_clear(key, &*valid, minor);
    }
    if let Some((addr, key_header)) = barrier::current_heap_header_for_heap_word(key, None) {
        return (minor && !crate::arena::pointer_in_nursery(addr))
            || crate::gc::mark_state::is_marked_or_pinned(key_header);
    }
    // Occupied entries have already passed CanBeHeldWeakly. Immediate class
    // references and runtime handles have no collectible heap header; an
    // immortal cell (realm image, symbol space) is never collected.
    crate::value::is_js_handle(f64::from_bits(key))
        || key & crate::value::TAG_MASK != crate::value::POINTER_TAG
        || crate::weakref::weak_target_is_immortal(barrier::decode_heap_addr(key))
}

#[cfg(test)]
thread_local! {
    /// Sabotage switch for the weak-growth fixture: the store barrier skips
    /// the ephemeron discovery of the table it publishes into.
    pub(in crate::gc) static EPHEMERON_DISCOVER_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[inline(always)]
fn discover_sabotaged() -> bool {
    #[cfg(test)]
    {
        EPHEMERON_DISCOVER_SABOTAGED.with(std::cell::Cell::get)
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Publishing a weak pair owes generational coverage and conditional work,
/// never unconditional insertion shading. In particular, growth copies old
/// weak pairs whose keys are not live mutator arguments.
pub(crate) unsafe fn weak_collection_store_barrier(
    table: *mut WeakStorage,
    entry: *mut crate::weakref::storage::Entry,
) {
    // A table born in the cycle (growth copies every pair into fresh storage)
    // is above TAMS: implicitly marked, never traced, so only this discovery
    // brings it to the ephemeron pass.
    if !incremental_mark_barrier_globally_idle()
        && !hot_incremental_mark_valid_ptrs().get().is_null()
        && !discover_sabotaged()
    {
        discover(header_from_user_ptr(table.cast()));
    }
    remember_weak_pair(table, entry);
}

/// The generational half of [`weak_collection_store_barrier`].
unsafe fn remember_weak_pair(table: *mut WeakStorage, entry: *mut crate::weakref::storage::Entry) {
    if !barrier::write_barriers_enabled() || !barrier::barrier_remembering_active() {
        return;
    }
    for slot in [
        &mut (*entry).key as *mut u64,
        &mut (*entry).value as *mut u64,
    ] {
        let bits = *slot;
        if barrier_store::barrier_scalar_child_skips(bits) {
            continue;
        }
        let child = barrier::decode_heap_addr(bits);
        if child != 0 {
            barrier::write_barrier_decoded_parent(table as usize, slot as usize, child, false);
        }
    }
}

/// The pairs `first..end` of a discovered table; `WHOLE_TABLE` is every pair it has
/// when it is read.
#[derive(Clone, Copy)]
struct PairRange {
    table: *mut WeakStorage,
    first: u32,
    end: u32,
}
const WHOLE_TABLE: u32 = u32::MAX;

thread_local! {
    static EPHEMERON_SEEDS: RefCell<Vec<PairRange>> = const { RefCell::new(Vec::new()) };
}

#[cfg(test)]
thread_local! {
    /// Pairs that young collections read to decide their keys.
    pub(in crate::gc) static YOUNG_PAIRS_READ: std::cell::Cell<usize> =
        const { std::cell::Cell::new(0) };
}

pub(super) fn clear_seeds() {
    let _ = EPHEMERON_SEEDS.try_with(|seeds| seeds.borrow_mut().clear());
}

#[inline]
pub(super) unsafe fn discover(header: *mut GcHeader) {
    if (*header).obj_type == GC_TYPE_WEAK_STORAGE {
        seed(table_of(header), 0, WHOLE_TABLE);
    }
}

/// `header` is a remembered large table: a young collection owes only the pairs with a
/// slot of `due`. In every other pair the key is old, malloc, immortal or a handle id,
/// none of which a young collection frees, and the value is no young cell.
pub(super) unsafe fn discover_due(header: *mut GcHeader, due: &crate::pheap::DueSlots) {
    const PAIR: usize = std::mem::size_of::<crate::weakref::storage::Entry>();
    let table = table_of(header);
    let from = (*table).entries() as usize;
    let to = from + (*table).len as usize * PAIR;
    due.for_each_range(&mut |lo, hi| {
        let (lo, hi) = (lo.max(from), hi.min(to));
        if lo < hi {
            let (first, end) = ((lo - from) / PAIR, (hi - from).div_ceil(PAIR));
            seed(table, first as u32, end as u32);
        }
    });
}

unsafe fn table_of(header: *mut GcHeader) -> *mut WeakStorage {
    (header as *mut u8).add(GC_HEADER_SIZE).cast()
}

fn seed(table: *mut WeakStorage, first: u32, end: u32) {
    EPHEMERON_SEEDS.with(|seeds| {
        let mut seeds = seeds.borrow_mut();
        // The due slots of a table come in ascending order.
        match seeds.last_mut() {
            Some(last) if last.table == table && (last.first..=last.end).contains(&first) => {
                last.end = last.end.max(end);
            }
            _ => seeds.push(PairRange { table, first, end }),
        }
    });
}

/// A full collection reads every pair of every table it met, in rounds to the fixpoint; a
/// young one works on [`YoungPairs`] alone.
#[derive(Default)]
pub(super) struct Ephemerons {
    pub(super) tables: Vec<*mut WeakStorage>,
    seen: crate::fast_hash::PtrHashSet<usize>,
    // Conditional edges already processed by this cycle, not mutator state.
    enabled: crate::fast_hash::PtrHashSet<usize>,
    ready_table: usize,
    ready_entry: u32,
    ready_changed: bool,
    clear_table: usize,
    clear_entry: u32,
    young: YoungPairs,
}

/// The work of a young collection. It reads each pair it owes once and comes back only to
/// those whose key had no mark: an id, an old key and a marked key cannot change their
/// answer.
#[derive(Default)]
struct YoungPairs {
    /// Pairs not read yet.
    owed: Vec<PairRange>,
    /// Pairs whose key has no mark yet, and how many of them this round has read.
    waiting: Vec<(*mut WeakStorage, u32)>,
    round: usize,
    /// Something was marked since the round began.
    changed: bool,
    /// Kept pairs whose key names the stub of an array that grew.
    stubs: Vec<(*mut WeakStorage, u32)>,
}

impl Ephemerons {
    pub(super) fn add(&mut self, table: *mut WeakStorage) {
        if self.seen.insert(table as usize) {
            self.tables.push(table);
        }
    }
    pub(super) fn absorb(&mut self) {
        let seeds = EPHEMERON_SEEDS.with(|seeds| std::mem::take(&mut *seeds.borrow_mut()));
        for seed in seeds {
            self.add(seed.table);
        }
    }

    pub(super) fn has_pending_work(&self) -> bool {
        EPHEMERON_SEEDS.with(|seeds| !seeds.borrow().is_empty())
    }

    pub(super) fn restart_ready_scan(&mut self) {
        self.ready_table = 0;
        self.ready_entry = 0;
        self.ready_changed = false;
        self.young.restart();
    }

    pub(super) fn note_strong_progress(&mut self) {
        // Finish the current bounded round before rescanning. Resetting its
        // cursor for each newly shaded value would make a one-unit walk O(n²).
        if !self.tables.is_empty() {
            self.ready_changed = true;
        }
        self.young.changed = true;
    }

    /// One entry or table boundary per work unit. New strong marks and newly
    /// enabled handle edges force another round before any weak decision.
    pub(super) fn shade_ready_step(
        &mut self,
        valid: &ValidPointerSet,
        minor: bool,
        mut sticky: Option<&mut StickyRememberedSet>,
        budget: usize,
    ) -> (bool, usize) {
        if minor {
            return self.young.shade_step(valid, budget);
        }
        self.absorb();
        let mut used = 0;
        while self.ready_table < self.tables.len() && used < budget {
            let table = self.tables[self.ready_table];
            used += 1;
            unsafe {
                if self.ready_entry >= (*table).len {
                    self.ready_table += 1;
                    self.ready_entry = 0;
                    continue;
                }
                let entry = (*table).entries().add(self.ready_entry as usize);
                self.ready_entry += 1;
                if (*entry).key == crate::value::TAG_UNDEFINED {
                    continue;
                }
                if !crate::weakref::weak_target_should_clear((*entry).key, valid, false) {
                    // A newly enabled conditional edge requires another bounded
                    // round, even when its value is already marked.
                    self.ready_changed |= self.enabled.insert(entry as usize);
                    try_mark_value((*entry).value, valid);
                }
                if let Some(sticky) = sticky.as_deref_mut() {
                    let header = header_from_user_ptr(table.cast());
                    remember_evacuated_old_to_young_slot(sticky, header, &mut (*entry).key);
                    remember_evacuated_old_to_young_slot(sticky, header, &mut (*entry).value);
                }
            }
        }
        if self.ready_table < self.tables.len() {
            return (false, used);
        }
        let done = !self.ready_changed;
        self.restart_ready_scan();
        (done, used)
    }

    /// Non-moving clearing uses the table's delete path, so each slice leaves
    /// a valid index and free chain. Moving passes rebuild atomically below.
    pub(super) fn finish_step(
        &mut self,
        valid: &ValidPointerSet,
        minor: bool,
        mut sticky: Option<&mut StickyRememberedSet>,
        budget: usize,
    ) -> bool {
        if minor {
            return self.young.finish_step(valid, budget);
        }
        self.absorb();
        let mut used = 0;
        while self.clear_table < self.tables.len() && used < budget {
            let table = self.tables[self.clear_table];
            used += 1;
            unsafe {
                if self.clear_entry >= (*table).len {
                    self.clear_table += 1;
                    self.clear_entry = 0;
                    continue;
                }
                let slot = self.clear_entry;
                self.clear_entry += 1;
                finish_pair(table, slot, valid, false, sticky.as_deref_mut());
            }
        }
        self.clear_table == self.tables.len()
    }
}

impl YoungPairs {
    fn restart(&mut self) {
        self.round = 0;
        self.changed = false;
    }

    /// [`Ephemerons::shade_ready_step`] of a young collection.
    fn shade_step(&mut self, valid: &ValidPointerSet, budget: usize) -> (bool, usize) {
        // A pair with a malloc key is not owed, so no young collection may free one.
        debug_assert!(!valid.sweeps_malloc());
        let seeds = EPHEMERON_SEEDS.with(|seeds| std::mem::take(&mut *seeds.borrow_mut()));
        self.owed.extend(seeds);
        let mut used = 0;
        while used < budget
            && let Some(range) = self.owed.last_mut()
        {
            used += 1;
            let (table, slot) = (range.table, range.first);
            if slot >= range.end.min(unsafe { (*table).len }) {
                self.owed.pop();
                continue;
            }
            range.first += 1;
            if !unsafe { self.settle_pair(table, slot, valid) } {
                self.waiting.push((table, slot));
            }
        }
        if !self.owed.is_empty() {
            return (false, used);
        }
        while used < budget
            && let Some(&(table, slot)) = self.waiting.get(self.round)
        {
            used += 1;
            if unsafe { self.settle_pair(table, slot, valid) } {
                self.waiting.swap_remove(self.round);
            } else {
                self.round += 1;
            }
        }
        if self.round < self.waiting.len() {
            return (false, used);
        }
        let done = !self.changed;
        self.restart();
        (done, used)
    }

    /// Give the value of a pair whose key a young collection takes for live. False: the
    /// key has no mark, and the pair waits for one.
    unsafe fn settle_pair(
        &mut self,
        table: *mut WeakStorage,
        slot: u32,
        valid: &ValidPointerSet,
    ) -> bool {
        #[cfg(test)]
        YOUNG_PAIRS_READ.with(|read| read.set(read.get() + 1));
        let (key, value) = {
            let entry = &*(*table).entries().add(slot as usize);
            (entry.key, entry.value)
        };
        if key == crate::value::TAG_UNDEFINED {
            return true;
        }
        if crate::weakref::weak_target_should_clear(key, valid, true) {
            return false;
        }
        let young = |word| crate::arena::pointer_in_nursery(barrier::decode_heap_addr(word));
        // Not given to the marker, the value is still an edge of an old table onto a
        // young cell. (No young collection frees a malloc cell, and one with a young
        // child is on the remembered list.)
        if !crate::pheap::cmark::starting_anywhere()
            || crate::pheap::cmark::pair_follows(
                key,
                crate::weakref::weak_target_header(key, valid),
            )
            || young(value)
        {
            self.changed |= try_mark_value(value, valid);
        }
        if young(key) {
            let header = header_from_user_ptr(barrier::decode_heap_addr(key) as *const u8);
            if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
                self.stubs.push((table, slot));
            }
        }
        true
    }

    /// [`Ephemerons::finish_step`] of a young collection.
    fn finish_step(&mut self, valid: &ValidPointerSet, budget: usize) -> bool {
        let mut left = budget;
        while left > 0
            && let Some((table, slot)) = self.waiting.pop().or_else(|| self.stubs.pop())
        {
            left -= 1;
            unsafe { finish_pair(table, slot, valid, true, None) };
        }
        self.waiting.is_empty() && self.stubs.is_empty()
    }
}

/// The verdict on one pair: removed with its dead key, or kept.
unsafe fn finish_pair(
    table: *mut WeakStorage,
    slot: u32,
    valid: &ValidPointerSet,
    minor: bool,
    sticky: Option<&mut StickyRememberedSet>,
) {
    let entry = (*table).entries().add(slot as usize);
    if (*entry).key == crate::value::TAG_UNDEFINED {
        return;
    }
    if crate::weakref::weak_target_should_clear((*entry).key, valid, minor) {
        (*table).remove(slot);
        return;
    }
    // A kept key that names the stub of an array that grew is
    // rewritten to the array: this cycle reclaims the stub. The
    // slot keeps its bucket (an array key hashes by its identity
    // token). An old table may now name a young array where it
    // named an old stub. The reclaim phase clears the live
    // remembered set and a synchronous full brings back only
    // `sticky`, so the slot goes there; a budgeted cycle, whose
    // minors run between its steps, needs the live set too. No
    // discovery: the table is in this cycle's work already, and
    // a seed left behind would outlive it.
    let current = crate::weakref::weak_target_current((*entry).key, valid);
    if current != (*entry).key {
        (*entry).key = current;
        if let Some(sticky) = sticky {
            let header = header_from_user_ptr(table.cast());
            remember_evacuated_old_to_young_slot(sticky, header, &mut (*entry).key);
        }
        remember_weak_pair(table, entry);
    }
}
