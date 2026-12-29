//! Dense page facts without a hash bucket per 4 KiB page.
//!
//! Both page metadata and object indexes have neighboring entries. Share a
//! chunk directory while choosing chunk widths for their respective density.
//! Missing pages remain missing, and removing a page drops its payload.

use super::compact::StoredPageMeta;

struct PageChunk<T, const N: usize> {
    pages: [T; N],
    present: u64,
}

impl<T: Default, const N: usize> Default for PageChunk<T, N> {
    fn default() -> Self {
        assert!(N.is_power_of_two() && N <= 64);
        Self {
            pages: std::array::from_fn(|_| T::default()),
            present: 0,
        }
    }
}

pub(super) struct PageMap<T, const N: usize> {
    chunks: crate::fast_hash::PtrHashMap<usize, Box<PageChunk<T, N>>>,
    len: usize,
}

pub(super) type PageMetaMap = PageMap<StoredPageMeta, 64>;

impl<T, const N: usize> Default for PageMap<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T, const N: usize> PageMap<T, N> {
    pub(super) const fn new() -> Self {
        Self {
            chunks: crate::fast_hash::new_ptr_hash_map(),
            len: 0,
        }
    }
}

/// A borrowed traversal of one canonical chunk directory. Boxes cannot move
/// or be removed while this exclusive traversal exists; the current chunk is
/// only loop state and never survives the caller's batch.
pub(super) struct PageCursor<'a, T, const N: usize> {
    map: &'a mut PageMap<T, N>,
    key: Option<usize>,
    chunk: *mut PageChunk<T, N>,
}

impl<T: Default, const N: usize> PageCursor<'_, T, N> {
    pub(super) fn get_or_insert(&mut self, page: usize) -> &mut T {
        let key = page / N;
        if self.key != Some(key) {
            self.chunk = &mut **self.map.chunks.entry(key).or_default();
            self.key = Some(key);
        }
        // SAFETY: this cursor exclusively borrows the map and exposes no
        // removal; inserting directory entries never moves boxed chunks.
        let chunk = unsafe { &mut *self.chunk };
        let slot = page % N;
        let bit = 1u64 << slot;
        if chunk.present & bit == 0 {
            chunk.present |= bit;
            self.map.len += 1;
        }
        &mut chunk.pages[slot]
    }
}

impl<T: Default, const N: usize> PageMap<T, N> {
    pub(super) fn cursor(&mut self) -> PageCursor<'_, T, N> {
        PageCursor {
            map: self,
            key: None,
            chunk: std::ptr::null_mut(),
        }
    }

    /// Publish a contiguous page span with one directory lookup per chunk.
    /// Existing payloads remain untouched; only missing presence bits change.
    pub(super) fn ensure_range(&mut self, first: usize, last: usize) {
        if first > last {
            return;
        }
        let mut page = first;
        loop {
            let key = page / N;
            let end = last.min(key * N + (N - 1));
            let slot = page % N;
            let width_minus_one = end - page;
            let mask = (u64::MAX >> (63 - width_minus_one)) << slot;
            let chunk = self.chunks.entry(key).or_default();
            self.len += (mask & !chunk.present).count_ones() as usize;
            chunk.present |= mask;
            if end == last {
                break;
            }
            page = end + 1;
        }
    }

    /// Group consecutive keys in the same chunk. The list may be unsorted,
    /// sparse or repeated; clearing each present slot still drops its payload.
    pub(super) fn remove_pages(&mut self, pages: &[usize]) {
        let mut at = 0;
        while at < pages.len() {
            let key = pages[at] / N;
            let mut end = at;
            let mut mask = 0u64;
            while end < pages.len() && pages[end] / N == key {
                mask |= 1u64 << (pages[end] % N);
                end += 1;
            }
            self.remove_mask(key, mask);
            at = end;
        }
    }

    /// Retire a contiguous span directly from its canonical chunk presence.
    /// No per-page request vector or replacement payload is needed for chunks
    /// that disappear altogether. Partial chunks still reset removed slots.
    pub(super) fn remove_range(&mut self, first: usize, last: usize) {
        if first > last {
            return;
        }
        let mut page = first;
        loop {
            let key = page / N;
            let end = last.min(key * N + (N - 1));
            let mask = (u64::MAX >> (63 - (end - page))) << (page % N);
            self.remove_mask(key, mask);
            if end == last {
                break;
            }
            page = end + 1;
        }
    }

    #[inline]
    fn remove_mask(&mut self, key: usize, mask: u64) {
        // Entry APIs may reserve on a vacant lookup. Retirement must not
        // allocate or grow a directory when the requested chunk is absent.
        let Some(chunk) = self.chunks.get_mut(&key) else {
            return;
        };
        let mut removed = chunk.present & mask;
        self.len -= removed.count_ones() as usize;
        if removed == chunk.present {
            // Drop owned payloads with the chunk instead of writing defaults
            // into every slot just before freeing the same allocation.
            self.chunks.remove(&key);
        } else {
            chunk.present &= !removed;
            while removed != 0 {
                let slot = removed.trailing_zeros() as usize;
                removed &= removed - 1;
                chunk.pages[slot] = T::default();
            }
        }
    }

    pub(super) fn get_or_insert(&mut self, page: usize) -> &mut T {
        let chunk = self.chunks.entry(page / N).or_default();
        let slot = page % N;
        let bit = 1u64 << slot;
        if chunk.present & bit == 0 {
            chunk.present |= bit;
            self.len += 1;
        }
        &mut chunk.pages[slot]
    }

    pub(super) fn get_mut(&mut self, page: &usize) -> Option<&mut T> {
        let chunk = self.chunks.get_mut(&(page / N))?;
        let slot = page % N;
        if chunk.present & (1u64 << slot) == 0 {
            return None;
        }
        Some(&mut chunk.pages[slot])
    }

    pub(super) fn remove(&mut self, page: &usize) {
        let key = page / N;
        let Some(chunk) = self.chunks.get_mut(&key) else {
            return;
        };
        let slot = page % N;
        let bit = 1u64 << slot;
        if chunk.present & bit != 0 {
            chunk.present &= !bit;
            self.len -= 1;
            // Release owned per-page buffers even while neighboring pages live.
            chunk.pages[slot] = T::default();
        }
        if chunk.present == 0 {
            self.chunks.remove(&key);
        }
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (usize, &T)> {
        self.chunks.iter().flat_map(|(&key, chunk)| {
            chunk
                .pages
                .iter()
                .enumerate()
                .filter_map(move |(slot, meta)| {
                    (chunk.present & (1u64 << slot) != 0).then_some((key * N + slot, meta))
                })
        })
    }

    pub(super) fn values(&self) -> impl Iterator<Item = &T> {
        self.iter().map(|(_, meta)| meta)
    }

    pub(super) fn values_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.chunks.values_mut().flat_map(|chunk| {
            let present = chunk.present;
            chunk
                .pages
                .iter_mut()
                .enumerate()
                .filter_map(move |(slot, meta)| (present & (1u64 << slot) != 0).then_some(meta))
        })
    }

    pub(super) fn len(&self) -> usize {
        self.len
    }

    #[cfg(test)]
    pub(super) fn clear(&mut self) {
        self.chunks.clear();
        self.len = 0;
    }

    pub(super) fn shrink_directory(&mut self) {
        super::maintenance::shrink_sparse_map(&mut self.chunks);
    }

    pub(super) fn allocated_bytes(&self) -> usize {
        crate::gc::census::hash_table_bytes(
            self.chunks.capacity(),
            size_of::<(usize, Box<PageChunk<T, N>>)>(),
        ) + self.chunks.len() * size_of::<PageChunk<T, N>>()
    }

    #[cfg(test)]
    pub(super) fn get(&self, page: &usize) -> Option<&T> {
        let chunk = self.chunks.get(&(page / N))?;
        let slot = page % N;
        (chunk.present & (1u64 << slot) != 0).then_some(&chunk.pages[slot])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn owned_payload_is_released_on_remove_and_clear() {
        use std::sync::Arc;
        let owner = Arc::new(());
        let mut map = PageMap::<Option<Arc<()>>, 8>::default();
        for page in [7, 8, 9, usize::MAX] {
            *map.get_or_insert(page) = Some(owner.clone());
        }
        assert_eq!(Arc::strong_count(&owner), 5);
        map.remove(&8);
        assert_eq!(Arc::strong_count(&owner), 4);
        assert!(map.get_or_insert(8).is_none());
        assert!(map.get(&9).unwrap().is_some());
        map.remove(&usize::MAX);
        assert_eq!(Arc::strong_count(&owner), 3);
        map.clear();
        assert_eq!(Arc::strong_count(&owner), 1);
        assert_eq!(map.len(), 0);
    }

    #[test]
    fn distant_and_high_page_keys_do_not_alias() {
        let mut map = PageMetaMap::default();
        let keys = [0, 63, 64, 1 << 20, usize::MAX - 1, usize::MAX];
        for (i, page) in keys.into_iter().enumerate() {
            map.get_or_insert(page).object_count = i as u32;
        }
        let actual: BTreeMap<_, _> = map.iter().map(|(p, m)| (p, m.object_count)).collect();
        let expected: BTreeMap<_, _> = keys
            .into_iter()
            .enumerate()
            .map(|(i, p)| (p, i as u32))
            .collect();
        assert_eq!(actual, expected);
        assert!(map.get(&65).is_none());
        map.remove(&usize::MAX);
        assert_eq!(map.get(&(usize::MAX - 1)).unwrap().object_count, 4);
    }

    #[test]
    fn page_chunks_match_independent_map_through_boundary_reuse() {
        let mut map = PageMetaMap::default();
        let mut oracle = BTreeMap::new();
        for round in 0..16usize {
            for page in 61..323 {
                let value = ((page + round) % 4097) as u32;
                map.get_or_insert(page).allocated_bytes = value;
                oracle.insert(page, value);
            }
            // Includes slot 63, slot 0 of the next chunk and sparse interiors.
            for page in (61..323).filter(|p| (p + round) % 3 != 0) {
                map.remove(&page);
                map.remove(&page); // removal is idempotent
                oracle.remove(&page);
                assert!(map.get(&page).is_none());
                assert!(map.get_mut(&page).is_none());
            }
            let actual: BTreeMap<_, _> = map.iter().map(|(p, m)| (p, m.allocated_bytes)).collect();
            assert_eq!(actual, oracle);
            assert_eq!(map.len(), oracle.len());
            assert_eq!(map.values().count(), oracle.len());
            for value in map.values_mut() {
                value.pinned_object_count = u32::MAX;
            }
            for &page in oracle.keys() {
                assert_eq!(map.get(&page).unwrap().pinned_object_count, u32::MAX);
            }
        }
    }

    #[test]
    fn last_page_removal_releases_storage_and_reuse_is_clean() {
        let mut map = PageMetaMap::default();
        for page in 0..128 {
            map.get_or_insert(page).pinned_bytes = 32;
        }
        assert_eq!(map.chunks.len(), 2);
        let before = map.allocated_bytes();
        for page in 0..64 {
            map.remove(&page);
        }
        assert_eq!(map.chunks.len(), 1);
        assert_eq!(
            before - map.allocated_bytes(),
            size_of::<PageChunk<StoredPageMeta, 64>>()
        );
        assert_eq!(map.get(&64).unwrap().pinned_bytes, 32);
        map.remove(&64);
        assert_eq!(map.get_or_insert(64).pinned_bytes, 0);
        for page in 64..128 {
            map.remove(&page);
        }
        assert_eq!(map.len(), 0);
        assert_eq!(map.chunks.len(), 0);
        assert_eq!(map.iter().count(), 0);
        assert_eq!(map.get_or_insert(0).pinned_bytes, 0);
    }

    /// `get_or_insert` does not reset a slot when it becomes present: it relies
    /// on every non-present slot holding `T::default()`. `remove` is the only
    /// path that clears a present bit, so it must leave the slot empty. A stale
    /// object list here would hand the old-generation sweep the header offsets
    /// of dead objects on a recycled page.
    #[test]
    fn reinserted_object_page_never_inherits_removed_headers() {
        use super::super::{PageObjects, generation_page_base};
        for keep_neighbor in [false, true] {
            let mut map = PageMap::<PageObjects, 8>::default();
            let page = 4100;
            let base = generation_page_base(page);
            if keep_neighbor {
                // Keeps the chunk alive, so re-insertion reuses the same slot.
                map.get_or_insert(page + 1)
                    .push(page + 1, generation_page_base(page + 1) + 32);
            }
            let objects = map.get_or_insert(page);
            objects.push(page, base - 48); // an object entering from below
            objects.push(page, base + 16);
            objects.push(page, base + 64);
            assert_eq!(map.get(&page).unwrap().len(), 3);
            map.remove(&page);
            assert!(map.get(&page).is_none());
            let objects = map.get_or_insert(page);
            assert!(objects.is_empty(), "keep_neighbor={keep_neighbor}");
            assert_eq!(objects.iter(page).count(), 0);
            // A different object may now enter from below without tripping the
            // one-entering-object invariant left behind by the dead one.
            objects.push(page, base - 8);
            assert_eq!(objects.iter(page).collect::<Vec<_>>(), [base - 8]);
            assert_eq!(map.len(), 1 + keep_neighbor as usize);
        }
    }

    #[test]
    fn dense_pages_do_not_pay_per_page_hash_capacity() {
        let mut map = PageMetaMap::default();
        for page in 0..4096 {
            map.get_or_insert(page);
        }
        let payload = 4096 * size_of::<StoredPageMeta>();
        assert!(
            map.allocated_bytes() < payload + payload / 16,
            "directory and presence bits must add less than 6.25% to dense metadata"
        );
        assert_eq!(map.len(), 4096);
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn range_presence_matches_single_insert_at_boundaries_and_high_keys() {
        let mut batch = PageMetaMap::new();
        let mut oracle = PageMetaMap::new();
        for (first, last) in [(7, 8), (61, 130), (2, 1), (usize::MAX - 70, usize::MAX)] {
            batch.ensure_range(first, last);
            for page in first..=last {
                oracle.get_or_insert(page);
            }
            let keys = |map: &PageMetaMap| {
                map.iter()
                    .map(|(p, m)| (p, m.allocated_bytes))
                    .collect::<BTreeMap<_, _>>()
            };
            assert_eq!(keys(&batch), keys(&oracle));
            assert_eq!(batch.len(), oracle.len());
        }
        batch.get_or_insert(64).allocated_bytes = 19;
        batch.ensure_range(0, 191);
        assert_eq!(batch.get(&64).unwrap().allocated_bytes, 19);
        batch.ensure_range(0, 191);
        assert_eq!(batch.len(), batch.iter().count());
    }

    #[test]
    fn grouped_removal_preserves_owned_payloads_sparse_neighbors_and_reinsertion() {
        use std::sync::Arc;
        let owner = Arc::new(());
        let mut map = PageMap::<Option<Arc<()>>, 8>::new();
        for page in [0, 7, 8, 9, 15, 16, 63, 64, usize::MAX] {
            *map.get_or_insert(page) = Some(owner.clone());
        }
        map.remove_pages(&[9, 8, 9, 10, 0, usize::MAX, 64, 7]);
        assert_eq!(Arc::strong_count(&owner), 4);
        let keys: BTreeMap<_, _> = map.iter().map(|(p, v)| (p, v.is_some())).collect();
        assert_eq!(keys, BTreeMap::from([(15, true), (16, true), (63, true)]));
        assert_eq!(map.len(), 3);
        assert!(map.get_or_insert(8).is_none());
        map.remove_pages(&[15, 16, 63, 8]);
        assert_eq!(Arc::strong_count(&owner), 1);
        assert_eq!(map.len(), 0);
        assert!(map.chunks.is_empty());
    }

    #[test]
    fn a_borrowed_chunk_walk_matches_random_single_page_mutations() {
        let mut map = PageMetaMap::new();
        let mut oracle = BTreeMap::new();
        {
            let mut cursor = map.cursor();
            for round in 0..8 {
                for page in (0..200).chain([usize::MAX, usize::MAX - 1, 7, 129, 0]) {
                    cursor.get_or_insert(page).pinned_object_count += round + 1;
                    *oracle.entry(page).or_insert(0u32) += round + 1;
                }
            }
        }
        assert_eq!(
            map.iter()
                .map(|(p, m)| (p, m.pinned_object_count))
                .collect::<BTreeMap<_, _>>(),
            oracle
        );
        assert_eq!(map.len(), oracle.len());
        map.remove_pages(&[0, 63, 64, 129, usize::MAX]);
        let mut cursor = map.cursor();
        for page in [0, 63, 64, 129, usize::MAX] {
            assert_eq!(cursor.get_or_insert(page).pinned_object_count, 0);
        }
    }
}

#[cfg(test)]
mod range_removal_tests {
    use super::*;
    use std::collections::BTreeMap;
    use std::sync::Arc;

    #[test]
    fn absent_retirement_never_allocates_or_grows_the_directory() {
        let mut map = PageMetaMap::new();
        map.remove_range(0, 64);
        map.remove_pages(&[0, usize::MAX]);
        assert_eq!(map.chunks.capacity(), 0);
        map.get_or_insert(0);
        let capacity = map.chunks.capacity();
        for key in 1..capacity {
            map.get_or_insert(key * 64);
        }
        assert_eq!(map.chunks.len(), capacity);
        map.remove_range(usize::MAX - 63, usize::MAX);
        map.remove_pages(&[usize::MAX, usize::MAX]);
        assert_eq!(map.chunks.len(), capacity);
        assert_eq!(map.chunks.capacity(), capacity);
        assert_eq!(map.len(), capacity);
    }

    #[test]
    fn range_retirement_matches_owned_payload_oracle_for_both_chunk_widths() {
        fn check<const N: usize>() {
            let owner = Arc::new(());
            let mut map = PageMap::<Option<Arc<()>>, N>::new();
            let mut oracle = BTreeMap::new();
            for page in (0..3 * N).chain([usize::MAX, usize::MAX - 1, usize::MAX - N]) {
                *map.get_or_insert(page) = Some(owner.clone());
                oracle.insert(page, true);
            }
            for (first, last) in [
                (3, 2),
                (1, N - 2),
                (0, 2 * N - 1),
                (usize::MAX - N, usize::MAX),
                (2 * N, 3 * N - 1),
            ] {
                map.remove_range(first, last);
                oracle.retain(|&page, _| !(first <= page && page <= last));
                assert_eq!(map.len(), oracle.len());
                assert_eq!(Arc::strong_count(&owner), 1 + oracle.len());
                assert_eq!(
                    map.iter()
                        .map(|(p, v)| (p, v.is_some()))
                        .collect::<BTreeMap<_, _>>(),
                    oracle,
                );
                if first <= last {
                    // Includes a removed slot whose neighbors keep its chunk.
                    assert!(map.get_or_insert(first).is_none());
                    map.remove_range(first, first);
                }
            }
            assert!(map.chunks.is_empty());
            assert_eq!(map.len(), 0);
        }
        check::<8>();
        check::<64>();
    }
}
