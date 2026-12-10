//! The owner-local Set index has the same scalar representation in native
//! storage and readonly realm data. Buckets never contain managed pointers.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SetIndexBucket {
    pub hash: u32,
    pub index: u32,
}

pub const SET_INDEX_EMPTY: u32 = u32::MAX;
pub const SET_INDEX_DELETED: u32 = u32::MAX - 1;
pub const SET_INDEX_EMPTY_BUCKET: SetIndexBucket = SetIndexBucket {
    hash: 0,
    index: SET_INDEX_EMPTY,
};

/// Native instances own this bucket slice. An image instance is immutable;
/// its owning SetStore has no native Box until its first index mutation.
#[repr(C)]
pub struct SetIndexData {
    pub buckets: *mut SetIndexBucket,
    pub capacity: usize,
    pub live: usize,
    pub occupied: usize,
}

/// The bucket hash of 64 key bits: every input bit reaches the low bits a
/// bucket mask keeps (splitmix64 finalizer), then truncated to the bucket
/// width. Numbers hash their IEEE bits through it; strings their digest.
#[inline(always)]
pub const fn set_index_mix(mut bits: u64) -> u32 {
    bits = (bits ^ (bits >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    bits = (bits ^ (bits >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (bits ^ (bits >> 31)) as u32
}

/// The Set index hash of a string: its [`string_content_hash`] mixed to the
/// bucket width. The digest keeps whole words (two overlapping words for
/// short strings), so a plain fold would cancel them; the mix does not.
/// Runtime insertion and probe, the compilers image Sets and the build-time
/// image check all hash a string through this one function.
#[inline(always)]
pub const fn set_string_index_hash(content_hash: u64) -> u32 {
    set_index_mix(content_hash)
}

/// The content digest of a string key, shared by the Map and Set indexes.
/// Reads only complete words inside the extent; short strings combine
/// overlapping head/tail words. Every byte is covered, and the length
/// separates padded prefixes. At a fixed length of at most one word the
/// digest contains every byte injectively. Indexes still compare
/// authoritative key bytes, including for complete hash collisions.
#[inline(always)]
pub fn string_content_hash(bytes: &[u8]) -> u64 {
    const MIX: u64 = 0x9e37_79b9_7f4a_7c15;
    let len = bytes.len();
    let data = bytes.as_ptr();
    let word = |at: usize| {
        // SAFETY: every caller below keeps `at + 8 <= len`.
        u64::from_le(unsafe { data.add(at).cast::<u64>().read_unaligned() })
    };
    let mut hash = (len as u64).wrapping_mul(MIX);
    if len >= 8 {
        let mut at = 0;
        while at + 8 < len {
            hash = (hash ^ word(at)).rotate_left(27).wrapping_mul(MIX);
            at += 8;
        }
        hash ^= word(len - 8);
    } else if len >= 4 {
        // SAFETY: `4 <= len`, so both u32 loads stay inside the extent.
        let half = |at: usize| u32::from_le(unsafe { data.add(at).cast::<u32>().read_unaligned() });
        hash ^= half(0) as u64 | ((half(len - 4) as u64) << 32);
    } else if len != 0 {
        hash ^= bytes[0] as u64 | ((bytes[len / 2] as u64) << 8) | ((bytes[len - 1] as u64) << 16);
    }
    hash
}

const _: () = {
    assert!(core::mem::size_of::<SetIndexBucket>() == 8);
    assert!(core::mem::size_of::<SetIndexData>() == 4 * core::mem::size_of::<usize>());
    assert!(core::mem::offset_of!(SetIndexData, capacity) == core::mem::size_of::<usize>());
};

/// Inline element storage. Runtime instantiates I/C with Box owners, whose
/// absent values are guaranteed null pointers; image stores own neither.
#[repr(C)]
pub struct SetStoreHeader<I, C> {
    pub _receiver_word: u64,
    pub elements: *mut f64,
    pub capacity: usize,
    pub used: usize,
    pub index: Option<I>,
    pub compaction: Option<C>,
}

use alloc::{boxed::Box, vec};
use SetIndexBucket as Bucket;
const EMPTY: u32 = SET_INDEX_EMPTY;
const DELETED: u32 = SET_INDEX_DELETED;
const EMPTY_BUCKET: Bucket = SET_INDEX_EMPTY_BUCKET;
/// The scalar index builder shared by heap births and compiler emission.
#[repr(transparent)]
pub struct OwnedSetIndex {
    data: SetIndexData,
}

impl OwnedSetIndex {
    fn with_capacity(capacity: usize) -> Self {
        Self::from_buckets(vec![EMPTY_BUCKET; capacity].into_boxed_slice(), 0, 0)
    }

    fn from_buckets(buckets: Box<[Bucket]>, live: usize, occupied: usize) -> Self {
        let capacity = buckets.len();
        Self {
            data: SetIndexData {
                buckets: Box::into_raw(buckets).cast::<Bucket>(),
                capacity,
                live,
                occupied,
            },
        }
    }

    pub fn new(size: usize) -> Self {
        Self::with_capacity((size * 2).max(16).next_power_of_two())
    }

    /// The index a Set has after these insertions, in order: none while
    /// the Set is small enough to scan, otherwise the index born when the
    /// size first exceeds `SMALL_SET_SCAN_MAX` (sized for that size) followed
    /// by the remaining inserts. Each item is `(hash, element slot)`. The
    /// runtimes threshold crossing and the compilers image emission both
    /// build through this, so an image Set has the buckets a heap birth of
    /// the same entries has.
    pub fn from_insertions(insertions: impl IntoIterator<Item = (u32, u32)>) -> Option<Self> {
        const FIRST: usize = SMALL_SET_SCAN_MAX as usize + 1;
        let mut pending = [(0u32, 0u32); FIRST];
        let mut count = 0;
        let mut index = None::<Self>;
        for (hash, slot) in insertions {
            match &mut index {
                Some(index) => index.insert_hash(hash, slot),
                None => {
                    pending[count] = (hash, slot);
                    count += 1;
                    if count == FIRST {
                        let mut born = Self::new(FIRST);
                        for &(hash, slot) in &pending {
                            born.insert_hash(hash, slot);
                        }
                        index = Some(born);
                    }
                }
            }
        }
        index
    }

    pub fn buckets(&self) -> &[Bucket] {
        // Native instances own a Box slice; image instances point at a
        // program-lifetime readonly slice with this same declared extent.
        unsafe { core::slice::from_raw_parts(self.data.buckets, self.data.capacity) }
    }

    fn buckets_mut(&mut self) -> &mut [Bucket] {
        // Mutable access is only obtained through an owned SetStore.index.
        unsafe { core::slice::from_raw_parts_mut(self.data.buckets, self.data.capacity) }
    }

    pub fn clone_owned(&self) -> Self {
        Self::from_buckets(self.buckets().into(), self.data.live, self.data.occupied)
    }

    pub fn byte_len(&self) -> usize {
        core::mem::size_of::<Self>() + self.data.capacity * core::mem::size_of::<Bucket>()
    }

    pub fn insert_hash(&mut self, hash: u32, index: u32) {
        if (self.data.occupied + 1) * 4 >= self.data.capacity * 3 {
            let capacity = if (self.data.live + 1) * 4 >= self.data.capacity * 3 {
                self.data.capacity * 2
            } else {
                self.data.capacity
            };
            let old = core::mem::replace(self, Self::with_capacity(capacity));
            for bucket in old.buckets() {
                if bucket.index < DELETED {
                    self.insert_hash(bucket.hash, bucket.index);
                }
            }
        }
        let mask = self.data.capacity - 1;
        let mut pos = hash as usize & mask;
        while self.buckets()[pos].index < DELETED {
            pos = (pos + 1) & mask;
        }
        if self.buckets()[pos].index == EMPTY {
            self.data.occupied += 1;
        }
        self.buckets_mut()[pos] = Bucket { hash, index };
        self.data.live += 1;
    }

    pub fn live_len(&self) -> usize {
        self.data.live
    }
    pub fn occupied_len(&self) -> usize {
        self.data.occupied
    }
    pub fn remove_bucket(&mut self, position: usize) {
        self.buckets_mut()[position].index = DELETED;
        self.data.live -= 1;
    }
}

impl Drop for OwnedSetIndex {
    fn drop(&mut self) {
        // Only owned native instances are placed in a Box/stack value and
        // dropped. Readonly image indexes are borrowed through native_state.
        unsafe {
            drop(Box::from_raw(core::ptr::slice_from_raw_parts_mut(
                self.data.buckets,
                self.data.capacity,
            )))
        }
    }
}

pub const SMALL_SET_SCAN_MAX: u32 = 8;

#[cfg(test)]
#[path = "set_cells_tests.rs"]
mod tests;
