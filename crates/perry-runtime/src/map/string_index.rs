//! Entry offsets of a large Map's string keys, by content.
//!
//! Open addressing over 8-byte buckets, at most half of them in use, so a
//! search ends after a bucket or two whether the key is there or not. A bucket
//! keeps 32 hash bits: equal bits prove nothing, and every candidate is
//! compared with the entry's bytes.
use super::store::note_index_bytes_changed;

#[derive(Clone, Copy)]
struct Bucket {
    hash: u32,
    offset: u32,
}

const EMPTY: u32 = u32::MAX;
const DELETED: u32 = u32::MAX - 1;
const EMPTY_BUCKET: Bucket = Bucket {
    hash: 0,
    offset: EMPTY,
};

/// At most a quarter in use, so that an index can double before it grows. The
/// first index of a map, built at its ninth entry, has 64 buckets.
#[inline(always)]
fn buckets_for(keys: usize) -> usize {
    (keys * 4).next_power_of_two().max(16)
}

/// The bucket hash of a string key's content digest. The digest holds the last
/// characters in its top bits; the folded product brings every input bit down
/// to the low bits that choose the bucket.
#[inline(always)]
pub(super) fn string_bucket_hash(digest: u64) -> u32 {
    let product = u128::from(digest) * 0x9e37_79b9_7f4a_7c15;
    let folded = product as u64 ^ (product >> 64) as u64;
    (folded ^ (folded >> 32)) as u32
}

#[derive(Clone, Default)]
pub(super) struct StringIndex {
    /// None, or a power of two of them.
    buckets: Box<[Bucket]>,
    /// Buckets that are not `EMPTY`, those of deleted keys included.
    occupied: usize,
    live: usize,
}

impl StringIndex {
    pub(super) fn byte_len(&self) -> usize {
        std::mem::size_of_val(&*self.buckets)
    }

    /// Room for `keys` keys in all. The caller notes the bytes.
    pub(super) fn reserve(&mut self, keys: usize) {
        if keys * 2 > self.buckets.len() {
            self.rebuild(buckets_for(keys));
        }
    }

    /// Moves the live keys into `buckets` new buckets.
    #[inline(never)]
    fn rebuild(&mut self, buckets: usize) {
        let new = vec![EMPTY_BUCKET; buckets].into_boxed_slice();
        let mut old = std::mem::replace(&mut self.buckets, new);
        self.occupied = self.live;
        // Which buckets are in use is random: gather them without a branch.
        let mut live = 0;
        for at in 0..old.len() {
            let bucket = old[at];
            old[live] = bucket;
            live += usize::from(bucket.offset < DELETED);
        }
        for bucket in &old[..live] {
            self.place(*bucket);
        }
    }

    #[inline(always)]
    fn place(&mut self, bucket: Bucket) {
        let mask = self.buckets.len() - 1;
        let mut at = bucket.hash as usize & mask;
        while self.buckets[at & mask].offset != EMPTY {
            at += 1;
        }
        self.buckets[at & mask] = bucket;
    }

    /// The caller knows that the key is absent.
    #[inline(always)]
    pub(super) fn insert(&mut self, hash: u32, offset: u32) {
        if self.occupied * 2 >= self.buckets.len() {
            let before = self.byte_len();
            // Deleted keys may be most of what is in use: then the same size
            // does.
            self.rebuild(buckets_for(self.live));
            note_index_bytes_changed(before, self.byte_len());
        }
        self.place(Bucket { hash, offset });
        self.occupied += 1;
        self.live += 1;
    }

    /// The bucket and offset of the first entry with this hash that `matches`.
    #[inline(always)]
    fn position(&self, hash: u32, matches: impl Fn(u32) -> bool) -> Option<(usize, u32)> {
        if self.buckets.is_empty() {
            return None;
        }
        let mask = self.buckets.len() - 1;
        // SAFETY: masked by the length, a power of two.
        let bucket_at = |at: usize| unsafe { *self.buckets.get_unchecked(at & mask) };
        let is_key = |b: Bucket| b.hash == hash && b.offset < DELETED && matches(b.offset);
        let first = bucket_at(hash as usize);
        if is_key(first) {
            return Some((hash as usize & mask, first.offset));
        }
        // Whether the first bucket is empty is close to random, whether one of
        // the first two is hardly ever: one comparison of the larger offset
        // (`EMPTY` is the largest) decides most absent keys.
        let mut at = hash as usize + 1;
        let mut bucket = bucket_at(at);
        if first.offset.max(bucket.offset) == EMPTY {
            return None;
        }
        // At least half of the buckets are empty, so the search ends.
        while bucket.offset != EMPTY {
            if is_key(bucket) {
                return Some((at & mask, bucket.offset));
            }
            at += 1;
            bucket = bucket_at(at);
        }
        None
    }

    #[inline(always)]
    pub(super) fn find(&self, hash: u32, matches: impl Fn(u32) -> bool) -> Option<u32> {
        self.position(hash, matches).map(|(_, offset)| offset)
    }

    pub(super) fn remove(&mut self, hash: u32, offset: u32) {
        if let Some((at, _)) = self.position(hash, |candidate| candidate == offset) {
            self.buckets[at].offset = DELETED;
            self.live -= 1;
        }
    }

    /// Forgets every key and keeps the buckets.
    pub(super) fn clear(&mut self) {
        if self.occupied != 0 {
            self.buckets.fill(EMPTY_BUCKET);
            self.occupied = 0;
            self.live = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_offsets_of_one_hash_survive_deletion_growth_and_clear() {
        let mut index = StringIndex::default();
        assert_eq!(index.find(42, |_| true), None);
        for i in 0..10_000 {
            index.insert(i, i);
        }
        for offset in 10_001..=10_003 {
            index.insert(42, offset);
        }
        let found = |index: &StringIndex, offset| index.find(42, |i| i == offset);
        for offset in [42, 10_001, 10_002, 10_003] {
            assert_eq!(found(&index, offset), Some(offset));
        }
        assert_eq!(found(&index, 20_000), None);
        assert_eq!(index.find(20_000, |_| true), None);
        index.remove(42, 10_002);
        index.remove(42, 42);
        index.remove(42, 42);
        // Growth drops the buckets of deleted keys and keeps every other one.
        for i in 10_004..40_000 {
            index.insert(i, i);
        }
        for (offset, want) in [(42, false), (10_001, true), (10_002, false), (10_003, true)] {
            assert_eq!(found(&index, offset).is_some(), want, "offset {offset}");
        }
        for i in (0..10_000).chain(10_004..40_000).filter(|&i| i != 42) {
            assert_eq!(index.find(i, |offset| offset == i), Some(i));
        }
        let bytes = index.byte_len();
        index.clear();
        assert_eq!(index.byte_len(), bytes, "a cleared index keeps its buckets");
        assert_eq!(index.find(43, |_| true), None);
        index.insert(43, 7);
        assert_eq!(index.find(43, |_| true), Some(7));
    }

    #[test]
    fn string_index_bytes_are_noted_through_growth_clear_and_deletion() {
        let baseline = crate::gc::test_external_side_live_bytes();
        let mut index = StringIndex::default();
        for round in 0..2 {
            for raw in 0..1024 {
                index.insert(raw % 7, raw);
                assert_eq!(
                    crate::gc::test_external_side_live_bytes(),
                    baseline + index.byte_len(),
                    "round {round}, key {raw}"
                );
            }
            for raw in 0..512 {
                index.remove(raw % 7, raw);
            }
            index.clear();
        }
        assert!(index.byte_len() >= 1024 * 8);
        assert_eq!(
            crate::gc::test_external_side_live_bytes(),
            baseline + index.byte_len()
        );
        crate::gc::gc_note_external_side_free(index.byte_len());
        drop(index);
        assert_eq!(crate::gc::test_external_side_live_bytes(), baseline);
    }

    /// Keys that differ in one character only, first or last, spread out.
    #[test]
    fn numbered_keys_seldom_share_a_bucket() {
        for (before, after) in [("key-number-", ""), ("", "-suffix"), ("k", "")] {
            let mut buckets = vec![0u32; 4096];
            for n in 100_000..102_048 {
                let text = format!("{before}{n}{after}");
                let digest = crate::codegen_abi::string_content_hash(text.as_bytes());
                buckets[string_bucket_hash(digest) as usize & 4095] += 1;
            }
            let used = buckets.iter().filter(|&&n| n > 0).count();
            // 2,048 keys thrown at random into 4,096 buckets use 1,612.
            assert!(used > 1_500, "{before}N{after}: {used} buckets in use");
            assert!(buckets.iter().all(|&n| n < 9), "{before}N{after}");
        }
    }

    /// Adding and deleting for ever keeps the size.
    #[test]
    fn deleted_keys_do_not_grow_the_index() {
        let mut index = StringIndex::default();
        for i in 0..100_000u32 {
            index.insert(i.wrapping_mul(2_654_435_761), i);
            if i >= 100 {
                index.remove((i - 100).wrapping_mul(2_654_435_761), i - 100);
            }
        }
        assert!(index.byte_len() <= 512 * 8, "{} bytes", index.byte_len());
        for i in 99_900..100_000u32 {
            let hash = i.wrapping_mul(2_654_435_761);
            assert_eq!(index.find(hash, |offset| offset == i), Some(i));
        }
        crate::gc::gc_note_external_side_free(index.byte_len());
    }
}
