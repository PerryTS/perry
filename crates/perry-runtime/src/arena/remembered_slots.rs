//! The slot-precise remembered set: one bit per 8-byte word of an old block,
//! plus one summary bit per bitmap word.
//!
//! Both bitmaps live in the block's metadata allocation, next to the exact
//! object-start bitmap the region descriptor already publishes:
//!
//! ```text
//! meta = [ W | object starts (W words) | remembered (W words) | summary (ceil(W/64) words) ]
//!              ^ published `starts` pointer
//! ```
//!
//! `W` is stored in the word before the published pointer, so every bitmap is
//! reached by address arithmetic from `(base, starts)` alone, on every target,
//! with no lookup beyond the classification the caller already holds.
//!
//! A set bit says: "this in-body word of an old parent may hold a child a minor
//! must keep" (a nursery object or a tracked malloc object). The barrier sets
//! it; the minor walks the summary, then the set bits, fixes each word in place
//! and keeps the bit only while the word still names such a child. Owner-form
//! slots (malloc parents, out-of-body buffers, rewrite-hook owners and weak
//! slots) never get a bit; they stay in `EXTERNAL_DIRTY_SLOT_PAGES`.

use super::{HeapSpace, OBJECT_START_SHIFT};

/// Bytes of heap described by one bitmap word.
const BYTES_PER_WORD: usize = 64 << OBJECT_START_SHIFT;

/// Words of one per-word bitmap for a block of `size` bytes.
#[inline]
pub(crate) const fn bitmap_words(size: usize) -> usize {
    size.div_ceil(BYTES_PER_WORD)
}

/// Words of the summary bitmap over `words` remembered words.
#[inline]
const fn summary_words(words: usize) -> usize {
    words.div_ceil(64)
}

/// The block metadata allocation: `[W | starts | remembered | summary]`.
pub(crate) fn new_block_meta(size: usize) -> Box<[u64]> {
    let words = bitmap_words(size);
    let mut meta = vec![0u64; 1 + 2 * words + summary_words(words)].into_boxed_slice();
    meta[0] = words as u64;
    meta
}

/// The published `starts` pointer of a metadata allocation (null when empty).
#[inline]
pub(crate) fn meta_starts_ptr(meta: &[u64]) -> *mut u64 {
    if meta.is_empty() {
        std::ptr::null_mut()
    } else {
        unsafe { (meta.as_ptr() as *mut u64).add(1) }
    }
}

/// The object-start words of a metadata allocation.
#[inline]
pub(crate) fn meta_starts(meta: &[u64]) -> &[u64] {
    if meta.is_empty() {
        return meta;
    }
    &meta[1..1 + meta[0] as usize]
}

/// One block's remembered bitmaps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RememberedBits {
    base: usize,
    words: usize,
    rs: *mut u64,
}

impl RememberedBits {
    /// # Safety
    /// `starts` is the published pointer of a live metadata allocation for
    /// the block beginning at `base`.
    #[inline(always)]
    pub(crate) unsafe fn from_starts(base: usize, starts: *mut u64) -> Self {
        let words = *starts.sub(1) as usize;
        Self {
            base,
            words,
            rs: starts.add(words),
        }
    }

    #[inline(always)]
    pub(crate) fn base(self) -> usize {
        self.base
    }

    #[inline(always)]
    pub(crate) fn words(self) -> usize {
        self.words
    }

    #[inline(always)]
    pub(crate) fn end(self) -> usize {
        self.base + self.words * BYTES_PER_WORD
    }

    #[inline(always)]
    fn summary(self) -> *mut u64 {
        unsafe { self.rs.add(self.words) }
    }

    #[inline(always)]
    fn index(self, slot: usize) -> usize {
        debug_assert!(slot >= self.base && slot < self.end() && slot & 7 == 0);
        (slot - self.base) >> OBJECT_START_SHIFT
    }

    /// The address of the word bit `bit` of remembered word `word` describes.
    #[inline(always)]
    pub(crate) fn slot_addr(self, word: usize, bit: u32) -> usize {
        self.base + ((word * 64 + bit as usize) << OBJECT_START_SHIFT)
    }

    /// Record `slot`. Returns whether the bit was newly set.
    #[inline(always)]
    pub(crate) unsafe fn set(self, slot: usize) -> bool {
        let i = self.index(slot);
        let w = self.rs.add(i >> 6);
        let old = *w;
        let mask = 1u64 << (i & 63);
        *w = old | mask;
        if old == 0 {
            *self.summary().add(i >> 12) |= 1u64 << ((i >> 6) & 63);
        }
        old & mask == 0
    }

    #[inline]
    pub(crate) unsafe fn test(self, slot: usize) -> bool {
        let i = self.index(slot);
        *self.rs.add(i >> 6) & (1u64 << (i & 63)) != 0
    }

    #[inline(always)]
    pub(crate) unsafe fn peek_word(self, word: usize) -> u64 {
        *self.rs.add(word)
    }

    /// Remembered word `word`, read and zeroed. Its summary bit stays set
    /// until [`Self::settle_word`]: the visit of the taken bits re-records the
    /// slots that still name a young child.
    #[inline(always)]
    pub(crate) unsafe fn take_word(self, word: usize) -> u64 {
        let w = self.rs.add(word);
        let bits = *w;
        *w = 0;
        bits
    }

    /// Clear the summary bit of `word` if nothing re-recorded it.
    #[inline(always)]
    pub(crate) unsafe fn settle_word(self, word: usize) {
        if *self.rs.add(word) == 0 {
            *self.summary().add(word >> 6) &= !(1u64 << (word & 63));
        }
    }

    /// Visit every remembered word with a set summary bit, in address order.
    /// The summary word is read once per 64 remembered words, so the visitor
    /// may set bits (in this or any later word) while the walk runs.
    #[inline]
    pub(crate) unsafe fn for_each_summary_word(self, mut f: impl FnMut(usize)) {
        let summary = self.summary();
        for s in 0..summary_words(self.words) {
            let mut bits = *summary.add(s);
            while bits != 0 {
                let b = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                f(s * 64 + b);
            }
        }
    }

    /// The first remembered word at or after `from` whose summary bit is set.
    pub(crate) unsafe fn next_summary_word(self, from: usize) -> Option<usize> {
        let summary = self.summary();
        let mut s = from >> 6;
        let mut mask = u64::MAX << (from & 63);
        while s < summary_words(self.words) {
            let set = *summary.add(s) & mask;
            if set != 0 {
                return Some(s * 64 + set.trailing_zeros() as usize);
            }
            s += 1;
            mask = u64::MAX;
        }
        None
    }

    /// Drop every bit for the words of `[addr, addr + len)` inside this block.
    pub(crate) unsafe fn clear_range(self, addr: usize, len: usize) {
        let start = addr.max(self.base);
        let end = addr.saturating_add(len).min(self.end());
        if start >= end {
            return;
        }
        let first = (start - self.base) >> OBJECT_START_SHIFT;
        let last = (end - self.base - 1) >> OBJECT_START_SHIFT;
        let (fw, lw) = (first >> 6, last >> 6);
        for word in fw..=lw {
            let lo = if word == fw { first & 63 } else { 0 };
            let hi = if word == lw { last & 63 } else { 63 };
            let mask = (u64::MAX >> (63 - hi)) & (u64::MAX << lo);
            let w = self.rs.add(word);
            if *w & mask != 0 {
                *w &= !mask;
                self.settle_word(word);
            }
        }
    }

    /// Drop every bit of the block, through the summary.
    pub(crate) unsafe fn clear_all(self) {
        let summary = self.summary();
        for s in 0..summary_words(self.words) {
            let mut bits = *summary.add(s);
            *summary.add(s) = 0;
            while bits != 0 {
                let b = bits.trailing_zeros() as usize;
                bits &= bits - 1;
                *self.rs.add(s * 64 + b) = 0;
            }
        }
    }

    /// Number of set bits (tests and diagnostics).
    pub(crate) unsafe fn count(self) -> usize {
        let mut n = 0usize;
        self.for_each_summary_word(|word| n += (*self.rs.add(word)).count_ones() as usize);
        n
    }
}

/// The remembered bitmaps of the owned old-generation block containing `addr`.
/// `None` for young, longlived, foreign, malloc and unregistered memory.
#[inline(always)]
pub(crate) fn remembered_bits_for_old(addr: usize) -> Option<RememberedBits> {
    let (space, base, starts) = super::classify_heap_space_in_range(addr)?;
    if !matches!(space, HeapSpace::Old | HeapSpace::PromotedYoung) || starts.is_null() {
        return None;
    }
    Some(unsafe { RememberedBits::from_starts(base, starts) })
}

/// Record one old in-body slot. `false` when `slot` is not in an owned old
/// block (the caller then uses the owner form).
#[inline]
pub(crate) fn remembered_slot_record(slot: usize) -> bool {
    match remembered_bits_for_old(slot) {
        Some(bits) => {
            unsafe { bits.set(slot) };
            true
        }
        None => false,
    }
}

/// Is `slot` recorded? (Verifier and tests.)
pub(crate) fn remembered_slot_is_set(slot: usize) -> bool {
    remembered_bits_for_old(slot).is_some_and(|bits| unsafe { bits.test(slot) })
}

/// Drop the bits of the old words in `[addr, addr + len)`: the range is being
/// freed (a hole of the old free list, an evacuated source).
pub(crate) fn remembered_range_clear(addr: usize, len: usize) {
    let mut at = addr;
    let end = addr.saturating_add(len);
    while at < end {
        let Some(bits) = remembered_bits_for_old(at) else {
            return;
        };
        unsafe { bits.clear_range(at, end - at) };
        at = bits.end();
    }
}

/// Carry the bits of `bytes` of old words from `src` to `dst` (memmove
/// semantics: the ranges may overlap). Bits are ORed into the destination; a
/// destination bit over a word that no longer names a young child is dropped
/// by the next minor. Returns `false` when `src` is not old-gen memory (a
/// young source has no bits: the caller re-derives from the values).
pub(crate) fn remembered_range_copy(src: usize, dst: usize, bytes: usize) -> bool {
    if bytes == 0 || src == dst {
        return true;
    }
    let Some(src_bits) = remembered_bits_for_old(src) else {
        return false;
    };
    #[cfg(test)]
    if sabotage::skipping(sabotage::COPY) {
        return true;
    }
    if src + bytes > src_bits.end() {
        // Only large extents span more than one block; they are one block.
        return false;
    }
    let Some(dst_bits) = remembered_bits_for_old(dst) else {
        return true;
    };
    let first = (src - src_bits.base) >> OBJECT_START_SHIFT;
    let count = bytes >> OBJECT_START_SHIFT;
    let mut copy_word = |word: usize| unsafe {
        let lo = first.max(word * 64);
        let hi = (first + count).min(word * 64 + 64);
        if lo >= hi {
            return;
        }
        let mut set = *src_bits.rs.add(word);
        let mask = (u64::MAX >> (64 - (hi - lo))) << (lo & 63);
        set &= mask;
        while set != 0 {
            let b = set.trailing_zeros() as usize;
            set &= set - 1;
            let i = word * 64 + b;
            let to = dst + ((i - first) << OBJECT_START_SHIFT);
            if to < dst_bits.end() {
                dst_bits.set(to);
            } else if let Some(next) = remembered_bits_for_old(to) {
                next.set(to);
            }
        }
    };
    let (fw, lw) = (first >> 6, (first + count - 1) >> 6);
    if dst < src {
        for word in fw..=lw {
            copy_word(word);
        }
    } else {
        for word in (fw..=lw).rev() {
            copy_word(word);
        }
    }
    true
}

/// The remembered bitmaps of every old arena block, captured before a walk:
/// a copying minor promotes into the old arena while it consumes the bits, so
/// the block list may grow under the walk. A block added after the capture
/// holds only bits the walk itself set, for slots it already fixed.
pub(crate) fn old_block_bits() -> Vec<RememberedBits> {
    super::OLD_ARENA.with(|arena| {
        let arena = unsafe { &*arena.get() };
        arena
            .blocks
            .iter()
            .filter(|block| !block.data.is_null() && block.size != 0)
            .filter_map(|block| {
                let starts = block.object_starts_ptr();
                (!starts.is_null())
                    .then(|| unsafe { RememberedBits::from_starts(block.data as usize, starts) })
            })
            .collect()
    })
}

/// Total set bits over the old arena (diagnostics, census, tests).
pub(crate) fn remembered_slot_count() -> usize {
    old_block_bits().into_iter().map(|bits| unsafe { bits.count() }).sum()
}

/// Drop every recorded slot (the young generation was promoted whole).
pub(crate) fn remembered_clear_all() {
    for bits in old_block_bits() {
        unsafe { bits.clear_all() };
    }
}

/// A resumable walk over the recorded slots, for the budgeted remembered-set
/// marking of a cycle. It reads the live bitmaps: a slot recorded while the
/// walk is paused is visited if it lies ahead of the cursor, and is a root of
/// the next minor otherwise.
pub(crate) struct RememberedSlotCursor {
    blocks: Vec<RememberedBits>,
    block: usize,
    word: usize,
    pending: u64,
    pending_word: usize,
}

impl RememberedSlotCursor {
    pub(crate) fn new() -> Self {
        Self {
            blocks: old_block_bits(),
            block: 0,
            word: 0,
            pending: 0,
            pending_word: 0,
        }
    }

    pub(crate) fn next(&mut self) -> Option<usize> {
        loop {
            if self.pending != 0 {
                let b = self.pending.trailing_zeros();
                self.pending &= self.pending - 1;
                return Some(self.blocks[self.block].slot_addr(self.pending_word, b));
            }
            let bits = *self.blocks.get(self.block)?;
            match unsafe { bits.next_summary_word(self.word) } {
                Some(word) => {
                    self.pending = unsafe { bits.peek_word(word) };
                    self.pending_word = word;
                    self.word = word + 1;
                }
                None => {
                    self.block += 1;
                    self.word = 0;
                }
            }
        }
    }
}

/// Test-only sabotage of the bit producers: each sabotaged producer must make
/// a fixture lose an object or trip the verifier ().
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;
    pub(crate) const BARRIER: u8 = 1;
    pub(crate) const COPY: u8 = 2;
    pub(crate) const REPLAY: u8 = 4;
    pub(crate) const PROMOTE: u8 = 8;
    /// The clear of a dead old object's bits (`gc::oldgen::retire_dead_old_arena_header`).
    pub(crate) const DEATH: u8 = 16;
    thread_local! {
        static OFF: Cell<u8> = const { Cell::new(0) };
    }
    pub(crate) fn skipping(producer: u8) -> bool {
        OFF.with(|off| off.get() & producer != 0)
    }
    pub(crate) struct Guard(u8);
    impl Guard {
        pub(crate) fn arm(producer: u8) -> Self {
            OFF.with(|off| off.set(off.get() | producer));
            Self(producer)
        }
    }
    impl Drop for Guard {
        fn drop(&mut self) {
            OFF.with(|off| off.set(off.get() & !self.0));
        }
    }
}
