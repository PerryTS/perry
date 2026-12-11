//! The mark bitmap of an arena block (GCCONC slice 2).
//!
//! An old collection records "reached this cycle" for an arena object as one
//! bit in its block's metadata, never in the object's header: the header byte
//! `gc_flags` is read-modified-written by ordinary mutator code (growth stubs,
//! shared shapes, interning, pins), and a collector bit beside those writes
//! would need an atomic read-modify-write on every one of them.
//!
//! The bitmap is in-band: the first `region::META` bytes of every
//! `region::ALIGN`-aligned extent, before the block's usable bytes. Bit `k` of
//! it describes the 8-byte granule at `base + 8k` of the extent's first
//! `ALIGN` bytes, so the bit of the object whose header is at `h` is found by
//! address arithmetic alone:
//!
//! ```text
//! base = h & !(ALIGN - 1)
//! word = base + ((h & (ALIGN - 1)) >> 9) * 8      bit = (h >> 3) & 63
//! ```
//!
//! No descriptor, table or thread check. An oversized extent holds one object,
//! at its usable start, inside the first unit.
//!
//! No object starts in the metadata area, so the bitmap words describing it
//! are free. Word 0 is the block's TAMS (top at mark start, GCCONC slice 3):
//! the address the inline bump stood at when it first entered the block while
//! a cycle marked. An object at or above it was born after the snapshot and is
//! live with no bit ([`MarkBits::test`]); 0 means the block has no TAMS and
//! every object in it is a snapshot object (or a hole birth that set its bit).
//! The cycle clears word 0 when it completes. Word 1 holds the block's facts:
//! bit 0 ([`MarkBits::note_per_object_sweep`]) says some object born in, or
//! later pinned or forwarded in, the block needs the sweep's per-object work
//! when it dies. The metadata words are cleared with the marks when the block
//! is emptied or handed out again ([`MarkBits::clear_block`]).

use super::region::{ALIGN, META};
use super::OBJECT_START_SHIFT;

/// Heap bytes described by one bitmap word.
const BYTES_PER_WORD: usize = 64 << OBJECT_START_SHIFT;
/// Bitmap words that describe the metadata area itself.
const META_WORDS: usize = META / BYTES_PER_WORD;
/// Bitmap words that describe the usable bytes of the extent's first unit.
const DATA_WORDS: usize = (ALIGN - META) / BYTES_PER_WORD;
const _: () = assert!(META_WORDS + DATA_WORDS == META / 8 && META_WORDS >= 2);
/// Metadata word holding the block's TAMS.
const TAMS_WORD: usize = 0;
/// Metadata word holding the block's facts.
const FACTS_WORD: usize = 1;
/// Fact bit: an object of the block needs the per-object sweep when it dies.
const FACT_PER_OBJECT_SWEEP: u64 = 1;

/// Zero the non-zero words of `words..words + n`, writing nothing else.
///
/// The metadata pages are demand-zero: a page no mark or fact was ever
/// written to is not resident, and a read of it does not make it so. A
/// `write_bytes` over the whole bitmap would commit all of it (1/64 of every
/// block, and a full 32 KiB for a small leaf extent) to clear words that are
/// mostly zero already; this commits nothing a set bit did not.
#[inline]
unsafe fn zero_set_words(words: *mut u64, n: usize) {
    const RUN: usize = 8;
    let mut i = 0;
    while i < n {
        let run = RUN.min(n - i);
        let chunk = words.add(i);
        if (0..run).any(|k| *chunk.add(k) != 0) {
            std::ptr::write_bytes(chunk, 0, run);
        }
        i += run;
    }
}

/// One block's mark bitmap and facts: the extent base.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct MarkBits {
    extent: usize,
}

impl MarkBits {
    /// The bits of the arena block whose first unit holds `addr` (a header,
    /// or the block's usable start).
    #[inline(always)]
    pub(crate) fn of(addr: usize) -> Self {
        #[cfg(test)]
        assert!(
            super::region::contains((addr & !(ALIGN - 1)) + META, 1),
            "mark bits of {addr:#x}, outside every arena region"
        );
        Self {
            extent: addr & !(ALIGN - 1),
        }
    }

    /// The block's usable start: data word `w` of the bitmap describes
    /// `[base + 512 w, base + 512 (w + 1))`.
    #[inline(always)]
    pub(crate) fn base(self) -> usize {
        self.extent + META
    }

    /// One past the last byte the bitmap describes.
    #[inline(always)]
    pub(crate) fn end(self) -> usize {
        self.extent + ALIGN
    }

    #[inline(always)]
    fn data_words(self) -> *mut u64 {
        (self.extent as *mut u64).wrapping_add(META_WORDS)
    }

    #[inline(always)]
    fn index(self, header: usize) -> (*mut u64, u64) {
        debug_assert!(header >= self.base() && header < self.end());
        debug_assert_eq!(header & ((1 << OBJECT_START_SHIFT) - 1), 0);
        let word = self.extent + (((header & (ALIGN - 1)) >> 9) << 3);
        (
            word as *mut u64,
            1u64 << ((header >> OBJECT_START_SHIFT) & 63),
        )
    }

    /// Is the object whose header is at `header` marked?
    ///
    /// # Safety
    /// `header` lies in this block.
    #[inline(always)]
    pub(crate) unsafe fn test(self, header: usize) -> bool {
        let (word, bit) = self.index(header);
        *word & bit != 0 || self.above_tams(header)
    }

    /// The block's TAMS, 0 when none is recorded.
    #[inline(always)]
    pub(crate) unsafe fn tams(self) -> usize {
        *(self.extent as *const usize).add(TAMS_WORD)
    }

    /// Born after the snapshot: at or above the block's TAMS.
    #[inline(always)]
    pub(crate) unsafe fn above_tams(self, header: usize) -> bool {
        let tams = self.tams();
        tams != 0 && header >= tams
    }

    /// Record `top` as the block's TAMS unless one is recorded already.
    #[inline]
    pub(crate) unsafe fn note_tams(self, top: usize) {
        let word = (self.extent as *mut usize).add(TAMS_WORD);
        if *word == 0 {
            *word = top;
        }
    }

    /// Drop the block's TAMS (cycle end), writing nothing when there is none.
    #[inline]
    pub(crate) unsafe fn clear_tams(self) {
        let word = (self.extent as *mut usize).add(TAMS_WORD);
        if *word != 0 {
            *word = 0;
        }
    }

    /// R-YOUNG-OUT (TRIGFULL1): a young block is outside the budgeted full
    /// that is taking its snapshot. Its TAMS becomes its first object, so every
    /// object in it reads live to every reader of the mark (trace, SATB drain,
    /// weak slots, ephemeron keys, dead-owner prunes, sweep): the minor judges
    /// them, the full neither marks nor traces them. Unconditional, unlike
    /// [`MarkBits::note_tams`]: a TAMS the inline bump recorded in a window
    /// before the snapshot would leave the objects below it judged.
    ///
    /// # Safety
    /// `start` is the block's first object address, in this block.
    #[inline]
    pub(crate) unsafe fn young_out(self, start: usize) {
        debug_assert!(start >= self.base() && start < self.end());
        *(self.extent as *mut usize).add(TAMS_WORD) = start;
    }

    /// R-YOUNG-CLEAN-END (TRIGFULL1): a young block at the end of a budgeted
    /// full drops its TAMS and every mark bit, keeping its facts. The full's
    /// sweep never walks a young block, so a bit set in it during the cycle (a
    /// birth below TAMS: a young-large extent published in the cycle) would
    /// otherwise read "already traced" to the next full. Writes only non-zero
    /// words.
    ///
    /// # Safety
    /// `self` is the bits of a live arena block.
    pub(crate) unsafe fn clear_young_cycle(self) {
        self.clear_tams();
        zero_set_words(self.data_words(), DATA_WORDS);
    }

    /// Mark the object whose header is at `header`; `true` when it was not
    /// marked before.
    ///
    /// # Safety
    /// As for [`MarkBits::test`].
    #[inline(always)]
    pub(crate) unsafe fn set(self, header: usize) -> bool {
        #[cfg(test)]
        if mark_sabotage::skipping() {
            return true;
        }
        if self.above_tams(header) {
            return false;
        }
        let (word, bit) = self.index(header);
        let old = *word;
        *word = old | bit;
        old & bit == 0
    }

    /// Unmark the object whose header is at `header`.
    ///
    /// # Safety
    /// As for [`MarkBits::test`].
    #[inline(always)]
    pub(crate) unsafe fn clear(self, header: usize) {
        let (word, bit) = self.index(header);
        *word &= !bit;
    }

    /// Clear the mark of every header in `[start, end)`: a run of objects this
    /// block holds back to back (a copying minor's copies, a promoted block).
    /// `end` is clamped to the bytes the bitmap describes, so an oversized
    /// extent's one object clears only its own bit. Never touches the
    /// metadata words (`start >= base()`).
    ///
    /// # Safety
    /// `self` is the bits of a live arena block, `start` lies in it, and no
    /// header in the range carries a mark another collection still needs.
    pub(crate) unsafe fn clear_range(self, start: usize, end: usize) {
        debug_assert!(start >= self.base() && start < self.end());
        let end = end.min(self.end());
        if start >= end {
            return;
        }
        let first = (start & (ALIGN - 1)) >> OBJECT_START_SHIFT;
        let last = ((end - 1) & (ALIGN - 1)) >> OBJECT_START_SHIFT;
        let words = self.extent as *mut u64;
        let (fw, lw) = (first >> 6, last >> 6);
        let lo = !0u64 << (first & 63);
        let hi = !0u64 >> (63 - (last & 63));
        if fw == lw {
            *words.add(fw) &= !(lo & hi);
            return;
        }
        *words.add(fw) &= !lo;
        // Read before write: an in-place promoted block's bitmap pages that
        // no mark touched are not resident, and stay so.
        for w in fw + 1..lw {
            let p = words.add(w);
            if *p != 0 {
                *p = 0;
            }
        }
        *words.add(lw) &= !hi;
    }

    /// Does any object of the block carry a mark?
    pub(crate) unsafe fn any_marked(self) -> bool {
        self.tams() != 0 || (0..DATA_WORDS).any(|w| *self.data_words().add(w) != 0)
    }

    /// Drop the marks and the facts (the block is emptied, or
    /// handed out again: its metadata bytes are undefined after a release).
    pub(crate) unsafe fn clear_block(self) {
        zero_set_words(self.extent as *mut u64, META_WORDS + DATA_WORDS);
    }

    /// Record that an object of this block owes the sweep per-object work when
    /// it dies: a type with a finalize hook (set at birth by
    /// `record_arena_object_start`), a pin, or a forwarding stub. A block
    /// without it, whose marks are all clear after a synchronous full trace,
    /// is reclaimed whole without visiting its objects.
    ///
    /// # Safety
    /// `self` is the bits of a live arena block.
    #[inline(always)]
    pub(crate) unsafe fn note_per_object_sweep(self) {
        *(self.extent as *mut u64).add(FACTS_WORD) |= FACT_PER_OBJECT_SWEEP;
    }

    /// Does some object of the block owe per-object sweep work?
    ///
    /// # Safety
    /// As for [`MarkBits::note_per_object_sweep`].
    #[inline(always)]
    pub(crate) unsafe fn sweeps_per_object(self) -> bool {
        *(self.extent as *const u64).add(FACTS_WORD) & FACT_PER_OBJECT_SWEEP != 0
    }

    /// Number of marked objects (tests).
    #[cfg(test)]
    pub(crate) unsafe fn count(self) -> usize {
        (0..DATA_WORDS)
            .map(|w| (*self.data_words().add(w)).count_ones() as usize)
            .sum()
    }
}

/// Sabotage hook (design §11 slice 2): a test arms it to make one mark-bit
/// set a no-op, which the post-collection verifier must catch.
#[cfg(test)]
pub(crate) mod mark_sabotage {
    use std::cell::Cell;
    thread_local! {
        static SKIP: Cell<u32> = const { Cell::new(0) };
    }
    /// True once for each armed skip.
    pub(crate) fn skipping() -> bool {
        SKIP.with(|s| {
            let n = s.get();
            if n == 0 {
                return false;
            }
            s.set(n - 1);
            true
        })
    }
    pub(crate) fn arm(times: u32) {
        SKIP.with(|s| s.set(times));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bit_is_address_arithmetic_on_the_extent() {
        let size = crate::arena::BLOCK_SIZE;
        let data = unsafe { crate::arena::region::new_test_block_backing(size) };
        let base = data as usize;
        assert_eq!(base % ALIGN, META);
        let bits = MarkBits::of(base);
        assert_eq!(bits, MarkBits::of(base + size - 8));
        assert_eq!(bits.base(), base);
        assert_eq!(DATA_WORDS, size / BYTES_PER_WORD);
        assert_eq!(bits.end(), base + size);
        unsafe {
            bits.clear_block();
            assert!(bits.set(base + 512 + 64));
            // Word META_WORDS + 1 of the extent, bit 8.
            let word = *((base - META) as *const u64).add(META_WORDS + 1);
            assert_eq!(word, 1 << 8);
            bits.note_per_object_sweep();
            assert_eq!(
                *((base - META) as *const u64).add(FACTS_WORD),
                FACT_PER_OBJECT_SWEEP
            );
            bits.clear_block();
            assert!(!bits.sweeps_per_object());
            crate::arena::region::unmap(data, size);
        }
    }

    #[test]
    fn set_test_clear_and_block_clear() {
        let size = crate::arena::BLOCK_SIZE;
        let data = unsafe { crate::arena::region::new_test_block_backing(size) };
        let base = data as usize;
        let bits = MarkBits::of(base);
        unsafe {
            bits.clear_block();
            assert!(!bits.test(base + 64));
            assert!(bits.set(base + 64));
            assert!(!bits.set(base + 64));
            assert!(bits.test(base + 64));
            assert!(!bits.test(base + 72));
            bits.note_per_object_sweep();
            bits.clear(base + 64);
            assert!(!bits.any_marked());
            bits.set(base + size - 8);
            assert!(bits.any_marked());
            bits.clear_block();
            assert!(!bits.any_marked());
            assert!(!bits.sweeps_per_object());
            crate::arena::region::unmap(data, size);
        }
    }
}
