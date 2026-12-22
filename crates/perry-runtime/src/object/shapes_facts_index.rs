//! R-STATIC-BAND S1: the exact-facts index (`ShapeTableInner::by_facts`):
//! facts key -> the layout words indexed under it, first-wins order. An
//! open-addressed table in the band's own row type (`perry_abi::PerryBandFactsV1`):
//! home slot `key & (cap - 1)` (the key is a finished hash, see
//! `shapes_store::integrity_facts_key`), linear probe, at most
//! `perry_abi::BAND_LOAD_NUM / BAND_LOAD_DEN` full, backward-shift removal. An
//! empty list is an empty slot (an emptied bucket is removed).
//!
//! The primary agent adopts the program's band table in place
//! ([`FactsIndex::adopt`]): the table's storage IS the band array until it
//! outgrows it, then it rehashes into the heap and the array is abandoned
//! (never freed, never read again). Every other agent's table is born on the
//! heap. GC view: a row holds a key and layout words (integers) or a spilled
//! list's Rust-heap box; no GC heap object, no root or barrier role.
use super::shapes_store::IdList;
use crate::codegen_abi::LayoutWord;
use perry_abi::PerryBandFactsV1;

#[repr(C)]
pub(super) struct FactsRow {
    key: u64,
    ids: IdList,
}

const _: () = {
    use std::mem::{align_of, offset_of, size_of};
    assert!(size_of::<FactsRow>() == size_of::<PerryBandFactsV1>());
    assert!(align_of::<FactsRow>() == align_of::<PerryBandFactsV1>());
    assert!(offset_of!(FactsRow, key) == offset_of!(PerryBandFactsV1, key));
    assert!(offset_of!(FactsRow, ids) == offset_of!(PerryBandFactsV1, ids));
};

impl FactsRow {
    #[inline(always)]
    fn vacant(&self) -> bool {
        self.ids.is_vacant()
    }

    fn empty() -> Self {
        FactsRow {
            key: 0,
            ids: IdList::default(),
        }
    }
}

pub(super) struct FactsIndex {
    /// `cap` rows: the adopted band array (`heap == false`) or a heap
    /// allocation of `cap` initialized rows.
    ptr: std::ptr::NonNull<FactsRow>,
    cap: usize,
    heap: bool,
    len: usize,
}

const FACTS_MIN_CAP: usize = 16;

#[cfg(test)]
thread_local! {
    /// Sabotage arm for the RELOADLEAK2 fixtures: `remove_id` leaves an
    /// emptied row in place, as the two-lookup removal did.
    pub(super) static FACTS_ROW_DELETE_SKIPPED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

#[inline(always)]
fn over_load(len: usize, cap: usize) -> bool {
    len * perry_abi::BAND_LOAD_DEN > cap * perry_abi::BAND_LOAD_NUM
}

impl FactsIndex {
    pub(super) fn new() -> Self {
        FactsIndex {
            ptr: std::ptr::NonNull::dangling(),
            cap: 0,
            heap: true,
            len: 0,
        }
    }

    /// A heap table sized for `buckets` entries within the band load, so
    /// filling it to `buckets` never rehashes.
    pub(super) fn with_capacity(buckets: usize) -> Self {
        let mut table = Self::new();
        table.grow(buckets);
        table
    }

    /// Adopt the band's exact-facts array in place. Refused (`false`, nothing
    /// changed) unless the array is a power of two within the band load.
    /// Buckets this table already holds (the agent's native records, indexed
    /// at table creation, before any seed) are re-entered behind the band's:
    /// birth pushes a seed's word to the FRONT of its bucket, so the band's
    /// words precede them, exactly as birth would have left them.
    ///
    /// # Safety
    /// `rows` names `cap` initialized band rows this table owns from now on
    /// (the program's band, claimed once); every list in them is inline.
    ///
    /// R-STATIC-BAND S4.6: `builtins`, the driver wrote the built-in records'
    /// buckets into the band the same way. When every word this table holds
    /// is already in the band's bucket of its key, the band already is the
    /// re-entered table: nothing is re-entered. The words decide, not their
    /// count: any word the band lacks re-enters them all.
    pub(super) unsafe fn adopt(
        &mut self,
        rows: *mut PerryBandFactsV1,
        cap: usize,
        len: usize,
        builtins: bool,
        keyed_family: bool,
    ) -> bool {
        if rows.is_null() || !cap.is_power_of_two() || over_load(len, cap) {
            return false;
        }
        // In-place adoption of the program band happens at most once per
        // process (the primary agent; workers index on the heap). Keyed on the
        // link-time band's rows so test-built band arrays are not counted.
        #[cfg(all(debug_assertions, not(target_family = "wasm")))]
        {
            static ADOPTED_IN_PLACE: std::sync::atomic::AtomicBool =
                std::sync::atomic::AtomicBool::new(false);
            if crate::object::static_shapes::is_program_band_facts(rows.cast::<u8>()) {
                let was = ADOPTED_IN_PLACE.swap(true, std::sync::atomic::Ordering::SeqCst);
                debug_assert!(!was, "the program band's facts adopted in place twice");
            }
        }
        let rows = rows.cast::<FactsRow>();
        // A band list is inline: the driver never writes the spilled form.
        debug_assert_eq!(
            (0..cap).filter(|&i| !(*rows.add(i)).vacant()).count(),
            len,
            "the band's exact-facts count"
        );
        debug_assert!((0..cap).all(|i| !(*rows.add(i)).ids.is_spilled()));
        let before = std::mem::replace(
            self,
            FactsIndex {
                ptr: std::ptr::NonNull::new_unchecked(rows),
                cap,
                heap: false,
                len,
            },
        );
        // R-KEYED-BUILTINS: a band that buckets the function family records
        // under their KEYED facts holds them there, never in the keyless
        // buckets table creation entered them in: those entries are not
        // re-entered.
        let entered = |id: &LayoutWord| !(keyed_family && is_function_family_word(*id));
        if builtins && self.holds_every_word_of(&before, entered) {
            if crate::object::canonical_keys::seed_image_verifies() {
                report_band_builtins(&before);
            }
            return true;
        }
        for (key, ids) in before.iter() {
            let bucket = self.entry_or_default(key);
            for &id in ids.as_slice().iter().filter(|id| entered(id)) {
                bucket.push_back(id);
            }
        }
        true
    }

    /// Is every word of `before` (the buckets indexed at table creation, the
    /// built-in records') in this adopted table's bucket of its key? Then
    /// re-entering them would change nothing. About a dozen lookups.
    fn holds_every_word_of(
        &self,
        before: &FactsIndex,
        entered: impl Fn(&LayoutWord) -> bool,
    ) -> bool {
        before.iter().all(|(key, ids)| {
            let mut ids = ids.as_slice().iter().filter(|id| entered(id)).peekable();
            ids.peek().is_none()
                || self.get(&key).is_some_and(|band| {
                    let band = band.as_slice();
                    ids.all(|id| band.contains(id))
                })
        })
    }

    #[inline(always)]
    fn slots(&self) -> &[FactsRow] {
        // SAFETY: `cap` initialized rows (a dangling pointer when 0).
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.cap) }
    }

    #[inline(always)]
    fn slots_mut(&mut self) -> &mut [FactsRow] {
        // SAFETY: `cap` initialized rows this table owns.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.cap) }
    }

    #[inline]
    fn find(&self, key: u64) -> Option<usize> {
        if self.len == 0 {
            return None;
        }
        let mask = self.cap - 1;
        let slots = self.slots();
        let mut i = key as usize & mask;
        loop {
            let row = &slots[i];
            if row.vacant() {
                return None;
            }
            if row.key == key {
                return Some(i);
            }
            i = (i + 1) & mask;
        }
    }

    #[inline]
    pub(super) fn get(&self, key: &u64) -> Option<&IdList> {
        self.find(*key).map(|i| &self.slots()[i].ids)
    }

    #[inline]
    pub(super) fn get_mut(&mut self, key: &u64) -> Option<&mut IdList> {
        self.find(*key).map(|i| &mut self.slots_mut()[i].ids)
    }

    /// The bucket of `key`, entered empty when absent; the caller stores a
    /// word into it before the next index operation (an empty list is a
    /// vacant slot).
    #[inline]
    pub(super) fn entry_or_default(&mut self, key: u64) -> &mut IdList {
        if let Some(i) = self.find(key) {
            return &mut self.slots_mut()[i].ids;
        }
        if self.cap == 0 || over_load(self.len + 1, self.cap) {
            self.grow(self.len + 1);
        }
        let i = self.vacant_for(key);
        self.len += 1;
        let row = &mut self.slots_mut()[i];
        row.key = key;
        &mut row.ids
    }

    #[inline]
    fn vacant_for(&self, key: u64) -> usize {
        let mask = self.cap - 1;
        let slots = self.slots();
        let mut i = key as usize & mask;
        while !slots[i].vacant() {
            i = (i + 1) & mask;
        }
        i
    }

    /// Remove `key`'s bucket (backward-shift deletion keeps every probe
    /// path unbroken).
    pub(super) fn remove(&mut self, key: &u64) -> bool {
        let Some(row) = self.find(*key) else {
            return false;
        };
        self.remove_at(row);
        true
    }

    /// Drop `id` from `key`'s bucket, and the bucket with it when that leaves
    /// it empty; returns whether `id` was there. One lookup names the row for
    /// both steps. An emptied inline list IS a vacant row (`FactsRow::vacant`),
    /// so a second lookup after the drop would stop at it and find nothing: the
    /// row would stay counted in `len` and sit vacant in the middle of a probe
    /// chain, hiding every bucket displaced past it (RELOADLEAK2).
    ///
    /// On an adopted band: its rows live in writable .data (stubs.rs:885
    /// `internal global`, not constant) and the adopted table uses them in
    /// place (`heap: false`), so removal and backward shift are sound there;
    /// built-in words are already removed there by `key_function_families`
    /// (shapes.rs:1431). In-place adoption happens at most once per process,
    /// by the primary agent (workers build their index on the heap), so no
    /// second writer touches the band.
    pub(super) fn remove_id(&mut self, key: u64, id: crate::codegen_abi::LayoutWord) -> bool {
        let Some(row) = self.find(key) else {
            return false;
        };
        let removed = self.slots_mut()[row].ids.remove_ordered(id);
        if self.slots()[row].ids.is_empty() {
            #[cfg(test)]
            if FACTS_ROW_DELETE_SKIPPED.with(std::cell::Cell::get) {
                // Sabotage arm: the emptied row stays counted (the old path).
                return removed;
            }
            self.remove_at(row);
        }
        removed
    }

    /// Backward-shift deletion of the occupied row `hole`.
    fn remove_at(&mut self, mut hole: usize) {
        let mask = self.cap - 1;
        let slots = self.slots_mut();
        slots[hole] = FactsRow::empty();
        let mut j = hole;
        loop {
            j = (j + 1) & mask;
            if slots[j].vacant() {
                break;
            }
            let home = slots[j].key as usize & mask;
            // Entry `j` stays when its home is cyclically in (hole, j].
            let stays = if hole <= j {
                hole < home && home <= j
            } else {
                hole < home || home <= j
            };
            if stays {
                continue;
            }
            slots.swap(hole, j);
            hole = j;
        }
        self.len -= 1;
    }

    /// Room for `extra` more buckets without a rehash.
    pub(super) fn reserve(&mut self, extra: usize) {
        if self.cap == 0 || over_load(self.len + extra, self.cap) {
            self.grow(self.len + extra);
        }
    }

    /// Rehash into a heap table of `cap` slots; an image table's band array
    /// is abandoned (its rows are moved out bitwise, nothing in it is read
    /// again).
    #[cold]
    #[inline(never)]
    fn rehash(&mut self, cap: usize) {
        debug_assert!(cap.is_power_of_two() && !over_load(self.len, cap));
        let mut fresh: Box<[FactsRow]> = (0..cap).map(|_| FactsRow::empty()).collect();
        let mask = cap - 1;
        for row in self.slots_mut() {
            if row.vacant() {
                continue;
            }
            let mut i = row.key as usize & mask;
            while !fresh[i].vacant() {
                i = (i + 1) & mask;
            }
            // Moves the row; its old slot is left empty (an empty inline
            // list owns nothing).
            fresh[i] = std::mem::replace(row, FactsRow::empty());
        }
        let moved = FactsIndex {
            // SAFETY: a box's pointer is never null.
            ptr: unsafe {
                std::ptr::NonNull::new_unchecked(Box::into_raw(fresh).cast::<FactsRow>())
            },
            cap,
            heap: true,
            len: self.len,
        };
        // Drops the old storage: a heap table's (all rows now empty), an
        // image table's nothing.
        *self = moved;
    }

    fn grow(&mut self, need: usize) {
        let mut cap = self.cap.max(FACTS_MIN_CAP);
        while over_load(need, cap) {
            cap *= 2;
        }
        self.rehash(cap);
    }

    /// Shrink a heap table to the smallest power of two holding
    /// `max(target, len)` buckets; an image table keeps its band array.
    pub(super) fn shrink_to(&mut self, target: usize) {
        if !self.heap {
            return;
        }
        let cap = perry_abi::band_table_cap(target.max(self.len));
        if cap < self.cap {
            self.rehash(cap);
        }
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    /// Buckets the table holds before it rehashes.
    pub(super) fn capacity(&self) -> usize {
        self.cap * perry_abi::BAND_LOAD_NUM / perry_abi::BAND_LOAD_DEN
    }

    /// Slots (the probe space).
    pub(super) fn slot_count(&self) -> usize {
        self.cap
    }

    /// Heap bytes of the slot array (0 for an adopted band array).
    pub(super) fn heap_bytes(&self) -> usize {
        if self.heap {
            self.cap * std::mem::size_of::<FactsRow>()
        } else {
            0
        }
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &IdList> + '_ {
        self.slots()
            .iter()
            .filter(|row| !row.vacant())
            .map(|row| &row.ids)
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (u64, &IdList)> + '_ {
        self.slots()
            .iter()
            .filter(|row| !row.vacant())
            .map(|row| (row.key, &row.ids))
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        for row in self.slots_mut() {
            if !row.vacant() {
                *row = FactsRow::empty();
            }
        }
        self.len = 0;
    }

    /// Is the storage still the adopted band array?
    pub(super) fn is_image(&self) -> bool {
        !self.heap
    }

    /// Total probe distance of the occupied slots (each bucket's distance
    /// from its home slot), for the load measurements.
    pub(super) fn probe_distance(&self) -> usize {
        let mask = self.cap.wrapping_sub(1);
        self.slots()
            .iter()
            .enumerate()
            .filter(|(_, row)| !row.vacant())
            .map(|(i, row)| i.wrapping_sub(row.key as usize) & mask)
            .sum()
    }
}

/// `PERRY_SEED_IMAGE_VERIFY`: the band held every built-in word, so the
/// adoption re-entered nothing.
#[cold]
#[inline(never)]
fn report_band_builtins(before: &FactsIndex) {
    let words: usize = before.values().map(|ids| ids.as_slice().len()).sum();
    eprintln!(
        "perry-builtin-records: band facts verified ({} buckets, {words} words)",
        before.len
    );
}

impl Drop for FactsIndex {
    fn drop(&mut self) {
        if self.heap {
            if self.cap != 0 {
                // SAFETY: a heap table is a boxed slice of `cap` rows.
                drop(unsafe {
                    Box::from_raw(std::ptr::slice_from_raw_parts_mut(
                        self.ptr.as_ptr(),
                        self.cap,
                    ))
                });
            }
        } else {
            // The band array is never freed; a list that spilled in it owns
            // a box.
            for row in self.slots_mut() {
                if row.ids.is_spilled() {
                    *row = FactsRow::empty();
                }
            }
        }
    }
}

/// R-KEYED-BUILTINS: `id` is a function family record's word.
fn is_function_family_word(id: LayoutWord) -> bool {
    perry_abi::builtin_records::BUILTIN_RECORDS[..crate::codegen_abi::FUNCTION_FAMILY_ROWS as usize]
        .iter()
        .any(|row| row.word == id.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codegen_abi::LayoutWord;
    use perry_abi::PerryBandIdListV1;

    /// A band array of `cap` slots holding `entries` placed by the driver's
    /// rule (home `key & (cap - 1)`, linear probe).
    fn band(cap: usize, entries: &[(u64, &[u32])]) -> *mut PerryBandFactsV1 {
        let mut rows = vec![
            PerryBandFactsV1 {
                key: 0,
                ids: PerryBandIdListV1::EMPTY
            };
            cap
        ];
        for &(key, ids) in entries {
            let mut at = key as usize & (cap - 1);
            while rows[at].ids.len != 0 {
                at = (at + 1) & (cap - 1);
            }
            let mut list = PerryBandIdListV1::EMPTY;
            list.len = ids.len() as u32;
            list.ids[..ids.len()].copy_from_slice(ids);
            rows[at] = PerryBandFactsV1 { key, ids: list };
        }
        Box::leak(rows.into_boxed_slice()).as_mut_ptr()
    }

    fn words(ids: Option<&IdList>) -> Vec<u32> {
        ids.map(|l| l.as_slice().iter().map(|w| w.0).collect())
            .unwrap_or_default()
    }

    /// R-STATIC-BAND S1: an adopted band array IS the index (its buckets
    /// found in place, first-wins order kept); an insert past the band load
    /// rehashes into the heap and every bucket is still found.
    #[test]
    fn an_adopted_facts_band_is_the_index_and_rehashes_to_the_heap_when_full() {
        // Three keys share home slot 1 of 16: a probe chain.
        let entries: &[(u64, &[u32])] = &[(0x11, &[7]), (0x21, &[9, 8]), (0x31, &[5]), (0x4, &[3])];
        let mut index = FactsIndex::new();
        assert!(unsafe { index.adopt(band(16, entries), 16, entries.len(), false, false) });
        assert!(index.is_image());
        for &(key, ids) in entries {
            assert_eq!(words(index.get(&key)), ids, "band bucket {key:#x}");
        }
        assert_eq!(words(index.get(&0x41)), Vec::<u32>::new());
        index
            .entry_or_default(0x41)
            .push_front_fresh(LayoutWord(11));
        assert!(
            index.is_image(),
            "below the band load the table stays in the band array"
        );
        for k in 0..16u64 {
            index
                .entry_or_default(0x1000 + k)
                .push_front_fresh(LayoutWord(100 + k as u32));
        }
        assert!(
            !index.is_image(),
            "past the band load the table rehashes into the heap"
        );
        for &(key, ids) in entries {
            assert_eq!(
                words(index.get(&key)),
                ids,
                "band bucket {key:#x} after the rehash"
            );
        }
        for k in 0..16u64 {
            assert_eq!(words(index.get(&(0x1000 + k))), vec![100 + k as u32]);
        }
        assert_eq!(index.len(), entries.len() + 17);
    }

    /// Backward-shift removal: removing the head of a probe chain keeps
    /// every later key of the chain reachable, in the band array and on the
    /// heap.
    #[test]
    fn removing_a_bucket_keeps_its_probe_chain_reachable() {
        let entries: &[(u64, &[u32])] = &[(0x11, &[1]), (0x21, &[2]), (0x31, &[3]), (0x2, &[4])];
        let mut index = FactsIndex::new();
        assert!(unsafe { index.adopt(band(16, entries), 16, entries.len(), false, false) });
        assert!(index.remove(&0x11));
        assert!(!index.remove(&0x11));
        assert_eq!(words(index.get(&0x21)), vec![2]);
        assert_eq!(words(index.get(&0x31)), vec![3]);
        assert_eq!(words(index.get(&0x2)), vec![4]);
        assert_eq!(index.len(), 3);
        // The table probes `0x31` and `0x2` from their homes after the shift.
        assert!(index.remove(&0x21));
        assert_eq!(words(index.get(&0x31)), vec![3]);
        assert_eq!(words(index.get(&0x2)), vec![4]);
        let mut heap = FactsIndex::new();
        for k in [0x11u64, 0x21, 0x31, 0x2, 0x12] {
            heap.entry_or_default(k)
                .push_front_fresh(LayoutWord(k as u32));
        }
        assert!(heap.remove(&0x21));
        for k in [0x11u64, 0x31, 0x2, 0x12] {
            assert_eq!(words(heap.get(&k)), vec![k as u32]);
        }
    }

    /// RELOADLEAK2: dropping a bucket's last id drops the bucket in the same
    /// step. Every later key of its probe chain stays reachable, `len`
    /// counts only occupied rows, and the retirement of a chained id finds
    /// its row. The sabotage arm (the emptied row left in place) loses both.
    #[test]
    fn dropping_the_last_id_drops_the_bucket_and_keeps_the_chain() {
        let build = || {
            let mut index = FactsIndex::new();
            // Four keys share home slot 1 of 16, one more lives at 2.
            for k in [0x11u64, 0x21, 0x31, 0x41, 0x2] {
                index
                    .entry_or_default(k)
                    .push_front_fresh(LayoutWord(k as u32));
            }
            index
        };
        let mut index = build();
        assert!(index.remove_id(0x11, LayoutWord(0x11)));
        assert!(
            !index.remove_id(0x11, LayoutWord(0x11)),
            "the bucket is gone"
        );
        assert_eq!(index.len(), 4, "len counts occupied rows only");
        for k in [0x21u64, 0x31, 0x41, 0x2] {
            assert_eq!(words(index.get(&k)), vec![k as u32], "chain key {k:#x}");
        }
        for k in [0x21u64, 0x31, 0x41, 0x2] {
            assert!(index.remove_id(k, LayoutWord(k as u32)), "retire {k:#x}");
        }
        assert_eq!(index.len(), 0);
        assert_eq!(index.iter().count(), 0);
        // A bucket keeping another id stays.
        let mut two = FactsIndex::new();
        two.entry_or_default(0x5).push_back(LayoutWord(1));
        two.entry_or_default(0x5).push_back(LayoutWord(2));
        assert!(two.remove_id(0x5, LayoutWord(1)));
        assert_eq!(words(two.get(&0x5)), vec![2]);
        assert_eq!(two.len(), 1);

        // Sabotage: the emptied row left in place leaks `len` and hides the
        // keys displaced past it.
        FACTS_ROW_DELETE_SKIPPED.with(|c| c.set(true));
        let mut broken = build();
        assert!(broken.remove_id(0x11, LayoutWord(0x11)));
        let hidden = [0x21u64, 0x31, 0x41]
            .iter()
            .filter(|&&k| broken.get(&k).is_none())
            .count();
        FACTS_ROW_DELETE_SKIPPED.with(|c| c.set(false));
        assert_eq!(broken.len(), 5, "sabotage: the emptied row stays counted");
        assert_eq!(hidden, 3, "sabotage: the chain past the vacant row is lost");
    }

    /// The band refuses a capacity that is not a power of two or more
    /// entries than the band load allows.
    #[test]
    fn a_facts_band_outside_the_rule_is_refused() {
        let mut index = FactsIndex::new();
        assert!(!unsafe { index.adopt(band(16, &[]), 12, 0, false, false) });
        let over = 16 * perry_abi::BAND_LOAD_NUM / perry_abi::BAND_LOAD_DEN + 1;
        assert!(!unsafe { index.adopt(band(16, &[]), 16, over, false, false) });
    }

    /// Buckets held before the adoption (native records) are re-entered
    /// behind the band's words: the band's seed words first, as birth's
    /// push-front leaves them.
    #[test]
    fn buckets_held_before_the_adoption_follow_the_band_words() {
        let mut index = FactsIndex::new();
        index
            .entry_or_default(0x21)
            .push_front_fresh(LayoutWord(90));
        index.entry_or_default(0x7).push_front_fresh(LayoutWord(70));
        let entries: &[(u64, &[u32])] = &[(0x21, &[2, 1]), (0x3, &[3])];
        assert!(unsafe { index.adopt(band(16, entries), 16, entries.len(), false, false) });
        assert!(index.is_image());
        assert_eq!(words(index.get(&0x21)), vec![2, 1, 90]);
        assert_eq!(words(index.get(&0x7)), vec![70]);
        assert_eq!(words(index.get(&0x3)), vec![3]);
        assert_eq!(index.len(), 3);
    }

    /// R-STATIC-BAND S4.6: a band that carries the built-in buckets is the
    /// re-entered table when this index holds exactly the built-in buckets;
    /// any other earlier bucket is still re-entered behind the band's words.
    #[test]
    fn a_band_with_the_builtin_buckets_is_not_re_entered() {
        let builtins = perry_abi::builtin_records::BUILTIN_FACTS_BUCKETS;
        let before = |extra: bool| {
            let mut index = FactsIndex::new();
            for k in 0..builtins as u64 {
                index
                    .entry_or_default(0x100 + k)
                    .push_front_fresh(LayoutWord(500 + k as u32));
            }
            if extra {
                index.entry_or_default(0x7).push_front_fresh(LayoutWord(70));
            }
            index
        };
        // The band holds every built-in bucket (as the driver writes them).
        let rows: Vec<(u64, Vec<u32>)> = (0..builtins as u64)
            .map(|k| (0x100 + k, vec![500 + k as u32]))
            .collect();
        let entries: Vec<(u64, &[u32])> = rows.iter().map(|(k, w)| (*k, &w[..])).collect();
        let mut index = before(false);
        assert!(unsafe { index.adopt(band(64, &entries), 64, entries.len(), true, false) });
        assert_eq!(index.len(), builtins);
        assert_eq!(words(index.get(&0x100)), vec![500]);
        // A bucket indexed before the seeds that is not a built-in's: the
        // band does not hold it, so the earlier buckets are re-entered.
        let mut index = before(true);
        assert!(unsafe { index.adopt(band(64, &entries), 64, entries.len(), true, false) });
        assert_eq!(index.len(), builtins + 1);
        assert_eq!(words(index.get(&0x7)), vec![70]);
        assert_eq!(words(index.get(&0x100)), vec![500]);
        // The same bucket count, but one word the band lacks: the words
        // decide, not the count, so that word is re-entered behind the band's.
        let mut index = FactsIndex::new();
        for k in 0..builtins as u64 {
            let word = if k == 0 { 999 } else { 500 + k as u32 };
            index
                .entry_or_default(0x100 + k)
                .push_front_fresh(LayoutWord(word));
        }
        assert!(unsafe { index.adopt(band(64, &entries), 64, entries.len(), true, false) });
        assert_eq!(index.len(), builtins);
        assert_eq!(words(index.get(&0x100)), vec![500, 999]);
    }

    /// R-KEYED-BUILTINS: a band that keys the function family records holds
    /// a family word under its keyed facts only; the keyless bucket table
    /// creation entered it in is not re-entered (the band is the table).
    /// Twin: a band that does not key them re-enters the keyless bucket.
    #[test]
    fn a_band_keying_the_family_records_drops_their_keyless_buckets() {
        let family = perry_abi::builtin_records::BUILTIN_RECORDS[0].word;
        let before = || {
            let mut index = FactsIndex::new();
            index
                .entry_or_default(0x100)
                .push_front_fresh(LayoutWord(family));
            index
        };
        let keyed: Vec<(u64, Vec<u32>)> = vec![(0x200, vec![family])];
        let entries: Vec<(u64, &[u32])> = keyed.iter().map(|(k, w)| (*k, &w[..])).collect();
        let mut index = before();
        assert!(unsafe { index.adopt(band(64, &entries), 64, entries.len(), true, true) });
        assert_eq!(index.len(), 1);
        assert!(index.get(&0x100).is_none(), "no keyless family bucket");
        assert_eq!(words(index.get(&0x200)), vec![family]);
        let mut index = before();
        assert!(unsafe { index.adopt(band(64, &entries), 64, entries.len(), true, false) });
        assert_eq!(words(index.get(&0x100)), vec![family], "the twin keeps it");
    }
}
