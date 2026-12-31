//! The collectors' re-remembering buffer.
//!
//! A collector that finds an old parent's slot still naming a child a minor
//! must keep re-records it here. An eligible old in-body slot is recorded at
//! once as its bit (`arena::remembered_slots`): bits are never cleared
//! wholesale, so nothing undoes the write. Owner-form entries (malloc parents,
//! out-of-body slots, rewrite-hook owners, weak storage) are buffered, because
//! the cycle's `remembered_set_clear` empties `EXTERNAL_DIRTY_SLOT_PAGES`;
//! `restore` replays them after it.
//!
//! Split out of `gc::copying` for the 2000-line file cap; it is a
//! self-contained buffer with no cycle state.

use super::barrier::mark_dirty_external_slot_page;
use super::{GcHeader, GcMutableSlot};

#[derive(Default)]
pub(super) struct StickyRememberedSet {
    /// Old in-body slots recorded as bits by this set (a count: the bits
    /// themselves are already in the block bitmaps).
    pub(super) old_slots: usize,
    pub(super) external_pages: Vec<(usize, usize)>,
    /// Test/debug probe (`assert_covered_by`): an eligible old slot is looked
    /// up instead of recorded, and a slot whose bit is missing becomes an
    /// owner entry the check reports. The probe changes no bit.
    #[cfg(any(test, debug_assertions))]
    pub(super) probe: bool,
}

impl StickyRememberedSet {
    pub(super) fn remember_slot(
        &mut self,
        parent_header: *mut GcHeader,
        mutable_slot: GcMutableSlot,
        external: bool,
    ) {
        let slot = mutable_slot.slot;
        if parent_header.is_null() || slot.is_null() {
            return;
        }
        if !external
            && unsafe {
                super::barrier::mutable_slot_takes_remembered_bit(parent_header, mutable_slot)
            }
            && self.record_bit(slot as usize)
        {
            self.old_slots += 1;
            return;
        }
        // #7538: an owner's external buffer can contribute thousands of
        // slots (a lazy JSON array's sparse element cache is one 8-byte
        // slot per element), and they are visited in address order — so
        // one adjacent-duplicate check collapses a whole page's worth of
        // pushes into a single entry. `restore` dedupes again inside
        // `mark_dirty_external_slot_page`; this keeps the intermediate
        // Vec from growing with the element count.
        let page = crate::arena::generation_page_for_addr(slot as usize);
        let entry = (parent_header as usize, page);
        if self.external_pages.last() != Some(&entry) {
            self.external_pages.push(entry);
        }
    }

    pub(super) fn restore(&self) {
        for &(header, page) in &self.external_pages {
            mark_dirty_external_slot_page(header, page);
        }
    }

    /// Forget the owners that are young now.
    pub(super) fn drop_young_owners(&mut self) {
        self.external_pages.retain(|&(header, _)| {
            !crate::arena::pointer_in_nursery(header + super::GC_HEADER_SIZE)
        });
    }

    /// [`Self::restore`], reporting how many entries were NOT already in the
    /// remembered set — the owner entries this restore genuinely added (#9754).
    pub(super) fn restore_counted(&self) -> usize {
        let mut added = 0usize;
        for &(header, page) in &self.external_pages {
            if mark_dirty_external_slot_page(header, page) {
                added += 1;
            }
        }
        added
    }

    /// How many of this set's owner entries the remembered set does NOT hold
    /// yet — what `restore` would add. Read-only: the test/debug check of the
    /// coverage restore asks this about objects it skipped, and the
    /// page-bounded restore's witness about the parents it bounded.
    pub(super) fn count_not_yet_dirty(&self) -> usize {
        super::barrier::EXTERNAL_DIRTY_SLOT_PAGES.with(|s| {
            let s = s.borrow();
            self.external_pages
                .iter()
                .filter(|(header, page)| {
                    !s.get(page).is_some_and(|headers| headers.contains(header))
                })
                .count()
        })
    }

    #[inline]
    fn record_bit(&self, slot: usize) -> bool {
        #[cfg(any(test, debug_assertions))]
        if self.probe {
            return crate::arena::remembered_slot_is_set(slot);
        }
        #[cfg(test)]
        if crate::arena::sabotage::skipping(crate::arena::sabotage::PROMOTE) {
            return true;
        }
        crate::arena::remembered_slot_record(slot)
    }

    /// Test/debug check of the copying minor's post-drain pass. `self` is the
    /// probe walk over every moved object: an owner entry must already be in
    /// `drained` (what the drain remembered) or `walked` (the pass's own
    /// weak-storage walk), and an eligible old slot naming a young child must
    /// already have its bit (a missing bit shows up here as an extra entry).
    #[cfg(any(test, debug_assertions))]
    pub(super) fn assert_covered_by(&self, drained: &Self, walked: &Self) {
        let covered: std::collections::HashSet<&(usize, usize)> = drained
            .external_pages
            .iter()
            .chain(walked.external_pages.iter())
            .collect();
        let missing_external = self
            .external_pages
            .iter()
            .filter(|entry| !covered.contains(entry))
            .count();
        assert!(
            missing_external == 0,
            "copying minor: the drain left {missing_external} slot bit(s) or external page(s) \
             of promoted parents unremembered that the full post-drain walk would remember"
        );
    }

    pub(super) fn extend(&mut self, other: StickyRememberedSet) {
        self.old_slots += other.old_slots;
        self.external_pages.extend(other.external_pages);
    }
}
