//! The slot-precise remembered set: one bit per 8-byte word of an old block,
//! plus one summary bit per bitmap word.
//!
//! The block's metadata holds the exact object-start bitmap the region
//! descriptor publishes, behind two header words:
//!
//! ```text
//! meta = [ W | rs | object starts (W words) ]
//!                   ^ published `starts` pointer
//! rs   = [ remembered (W words) | summary (ceil(W/64) words) ]   (own mapping)
//! ```
//!
//! `rs` exists only while the block's published space is old (`Old` or
//! `PromotedYoung`): the space publication funnel maps it when a block becomes
//! old ([`sync_remembered_bitmap`]) and [`BlockMeta`] unmaps it. It is an
//! anonymous page mapping, demand-zero: pages no bit was ever set in are not
//! resident, and nothing memsets it. Nursery blocks own none. Both header
//! words sit before the published pointer, so the bitmaps are reached by
//! address arithmetic from `(base, starts)` alone, on every target.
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

/// Header words before the published `starts` pointer: `W`, then `rs`.
const META_HEADER: usize = 2;

/// Bytes of the remembered mapping of a `words`-word block: the bitmap and
/// its summary, rounded to whole pages.
#[inline]
const fn remembered_map_bytes(words: usize) -> usize {
    ((words + summary_words(words)) * std::mem::size_of::<u64>()).next_multiple_of(4096)
}

/// A block's metadata: `[W | rs | object starts (W words)]`. It owns the
/// remembered mapping `rs` points at, when the block has one.
/// The mark bitmap is in-band, before the block's usable bytes
/// (`arena::MarkBits`).
///
/// Owned through a raw pointer, not a `Box`: the published `starts` pointer
/// writes the words while this owner is moved and read, and a `Box` asserts
/// unique access.
pub(crate) struct BlockMeta(std::ptr::NonNull<[u64]>);

impl Default for BlockMeta {
    fn default() -> Self {
        Self(std::ptr::NonNull::from(&mut []))
    }
}

impl BlockMeta {
    /// Metadata of a block of `size` bytes: object starts, no remembered bitmap.
    pub(crate) fn new(size: usize) -> Self {
        let words = bitmap_words(size);
        let mut meta = vec![0u64; META_HEADER + words].into_boxed_slice();
        meta[0] = words as u64;
        Self(std::ptr::NonNull::from(Box::leak(meta)))
    }

    /// The published `starts` pointer (null when empty).
    #[inline]
    pub(crate) fn starts_ptr(&self) -> *mut u64 {
        if self.0.is_empty() {
            std::ptr::null_mut()
        } else {
            unsafe { self.0.cast::<u64>().as_ptr().add(META_HEADER) }
        }
    }

    /// Every word, the header included; empty for a default value.
    #[inline]
    fn words(&self) -> &[u64] {
        // SAFETY: the owned allocation, live until `drop`.
        unsafe { self.0.as_ref() }
    }

    /// The object-start words.
    #[inline]
    pub(crate) fn starts(&self) -> &[u64] {
        self.words().get(META_HEADER..).unwrap_or(&[])
    }

    #[inline]
    pub(crate) fn starts_mut(&mut self) -> &mut [u64] {
        // SAFETY: the owned allocation, live until `drop`.
        unsafe { self.0.as_mut() }
            .get_mut(META_HEADER..)
            .unwrap_or(&mut [])
    }

    /// Does the block own a remembered bitmap? (It does exactly while old.)
    #[inline]
    pub(crate) fn has_remembered(&self) -> bool {
        self.words().get(1).is_some_and(|&rs| rs != 0)
    }

    /// Bytes allocated: the metadata plus the remembered mapping (address
    /// space; only its touched pages are resident).
    pub(crate) fn bytes(&self) -> usize {
        let rs = if self.has_remembered() {
            remembered_map_bytes(self.words()[0] as usize)
        } else {
            0
        };
        self.0.len() * std::mem::size_of::<u64>() + rs
    }
}

impl Drop for BlockMeta {
    fn drop(&mut self) {
        let starts = self.starts_ptr();
        if !starts.is_null() {
            // SAFETY: a non-empty value owns the box `new` leaked.
            unsafe {
                release_remembered(starts);
                drop(Box::from_raw(self.0.as_ptr()));
            }
        }
    }
}

/// Unmap the remembered bitmap of the metadata whose `starts` pointer is
/// `starts`, if it has one.
unsafe fn release_remembered(starts: *mut u64) {
    let slot = starts.sub(1);
    let rs = *slot as *mut u8;
    if rs.is_null() {
        return;
    }
    *slot = 0;
    crate::zeroed_cache::unmap_zero_pages(rs, remembered_map_bytes(*starts.sub(2) as usize));
}

/// The space publication funnel's half of the rule "a block owns a
/// remembered bitmap exactly while it is old": map it, demand-zero, when the
/// block at published `starts` becomes `Old` or `PromotedYoung`; unmap it when
/// the block is published as anything else. Only the rollback of a
/// speculative in-place promotion takes an old block back to the nursery, and
/// that attempt sets no bit (`skip_remembering`). Returns the bitmap (null
/// when the space is not old or `starts` is null).
///
/// # Safety
/// `starts` is 0 or the published pointer of a live [`BlockMeta`], and the
/// caller is the block's space publication (no reader holds its bits).
pub(crate) unsafe fn sync_remembered_bitmap(starts: usize, space: HeapSpace) -> *mut u64 {
    let starts = starts as *mut u64;
    if starts.is_null() {
        return std::ptr::null_mut();
    }
    let slot = starts.sub(1);
    if !matches!(space, HeapSpace::Old | HeapSpace::PromotedYoung) {
        #[cfg(debug_assertions)]
        if let Some(bits) = RememberedBits::from_starts(0, starts) {
            debug_assert_eq!(
                bits.count(),
                0,
                "a block left the old generation with recorded slots"
            );
        }
        release_remembered(starts);
        return std::ptr::null_mut();
    }
    if *slot == 0 {
        let rs = crate::zeroed_cache::map_zero_pages(remembered_map_bytes(*starts.sub(2) as usize));
        assert!(!rs.is_null(), "remembered bitmap mapping failed");
        *slot = rs as u64;
    }
    *slot as *mut u64
}

/// One block's remembered bitmaps.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct RememberedBits {
    base: usize,
    words: usize,
    rs: *mut u64,
}

impl RememberedBits {
    /// The bitmaps of a block's metadata; `None` when the block owns none
    /// (it is not old).
    ///
    /// # Safety
    /// `starts` is the published pointer of a live [`BlockMeta`] for the
    /// block beginning at `base`.
    #[inline(always)]
    pub(crate) unsafe fn from_starts(base: usize, starts: *mut u64) -> Option<Self> {
        let rs = *starts.sub(1) as *mut u64;
        (!rs.is_null()).then(|| Self {
            base,
            words: *starts.sub(2) as usize,
            rs,
        })
    }

    /// # Safety
    /// `rs` is the remembered bitmap of `words` words of the live metadata
    /// allocation of the block beginning at `base`.
    #[inline(always)]
    pub(crate) unsafe fn from_parts(base: usize, words: usize, rs: *mut u64) -> Self {
        Self { base, words, rs }
    }

    #[inline(always)]
    pub(crate) fn base(self) -> usize {
        self.base
    }

    #[inline(always)]
    pub(crate) fn words(self) -> usize {
        self.words
    }

    /// The remembered words (followed by the summary).
    #[inline(always)]
    pub(crate) fn rs(self) -> *mut u64 {
        self.rs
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

    /// OR `bits` into remembered word `word`, keeping its summary bit.
    #[inline(always)]
    unsafe fn or_word(self, word: usize, bits: u64) {
        if bits == 0 {
            return;
        }
        let w = self.rs.add(word);
        let old = *w;
        *w = old | bits;
        if old == 0 {
            *self.summary().add(word >> 6) |= 1u64 << (word & 63);
        }
    }

    /// Is `slot` a word of this block whose bit is already set? A recorded
    /// slot owes the barrier nothing more: the next minor visits it and keeps
    /// or drops the bit by what the word names then.
    #[inline(always)]
    pub(crate) unsafe fn is_recorded(self, slot: usize) -> bool {
        let off = slot.wrapping_sub(self.base);
        off < self.words * BYTES_PER_WORD && slot & 7 == 0 && self.test(slot)
    }

    /// How many of the `max` words from `slot` on are recorded, counted in
    /// `slot`'s bitmap word only (at most 64): one load answers a run of a
    /// range move. 0 when `slot` is outside the block, unaligned or unset.
    #[inline(always)]
    pub(crate) unsafe fn recorded_run(self, slot: usize, max: usize) -> usize {
        let off = slot.wrapping_sub(self.base);
        if off >= self.words * BYTES_PER_WORD || slot & 7 != 0 {
            return 0;
        }
        let i = off >> OBJECT_START_SHIFT;
        let run = (!(*self.rs.add(i >> 6) >> (i & 63))).trailing_zeros() as usize;
        run.min(64 - (i & 63)).min(max)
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
            if bits == 0 {
                // Demand-zero: an untouched summary page stays untouched.
                continue;
            }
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
    {
        if let Some((base, words, rs)) = super::region::reservation::owned_remembered(addr) {
            return Some(unsafe { RememberedBits::from_parts(base, words, rs) });
        }
    }
    #[cfg(all(target_os = "linux", not(test)))]
    {
        None
    }
    #[cfg(any(not(target_os = "linux"), test))]
    {
        remembered_bits_for_old_classified(addr)
    }
}

/// The classified form (synthetic test ranges and platforms without the
/// reservation): the same bits, from `(base, starts)`.
#[cfg(any(not(target_os = "linux"), test))]
fn remembered_bits_for_old_classified(addr: usize) -> Option<RememberedBits> {
    let (space, base, starts) = super::classify_heap_space_in_range(addr)?;
    if !matches!(space, HeapSpace::Old | HeapSpace::PromotedYoung) || starts.is_null() {
        return None;
    }
    unsafe { RememberedBits::from_starts(base, starts) }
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
    clear_run(&mut None, addr, addr.saturating_add(len));
}

/// Drop the bits of freed old ranges `(addr, len)`, given in walk order (a
/// sweep's dead objects). Adjacent ranges are cleared as one run, and the
/// block's bitmap is found once for the runs it holds, not once per range.
pub(crate) fn remembered_runs_clear(runs: &[(usize, usize)]) {
    let mut held = None;
    let (mut start, mut end) = (0usize, 0usize);
    for &(addr, len) in runs {
        if addr == end && end != 0 {
            end = addr + len;
            continue;
        }
        clear_run(&mut held, start, end);
        (start, end) = (addr, addr + len);
    }
    clear_run(&mut held, start, end);
}

/// Clear `[at, end)` block by block; `held` is the bitmap of the block the
/// previous run ended in.
#[inline]
fn clear_run(held: &mut Option<RememberedBits>, mut at: usize, end: usize) {
    while at < end {
        let bits = match *held {
            Some(bits) if at >= bits.base && at < bits.end() => bits,
            _ => {
                let Some(bits) = remembered_bits_for_old(at) else {
                    return;
                };
                *held = Some(bits);
                bits
            }
        };
        unsafe { bits.clear_range(at, end - at) };
        at = bits.end();
    }
}

/// Carry the bits of `bytes` of old words from `src` to `dst` inside the
/// block `dst_bits` (memmove semantics: the ranges may overlap). Bits are
/// ORed into the destination a bitmap word at a time; a destination bit over a
/// word that no longer names a young child is dropped by the next minor. Only
/// source words whose summary bit is set are read. Returns `false` when `src`
/// is not old-gen memory of one block or `dst` is not inside `dst_bits` (the
/// caller re-derives from the values).
pub(crate) fn remembered_range_copy(
    dst_bits: RememberedBits,
    src: usize,
    dst: usize,
    bytes: usize,
) -> bool {
    if bytes == 0 || src == dst {
        return true;
    }
    let src_bits = if src >= dst_bits.base && src < dst_bits.end() {
        dst_bits
    } else {
        let Some(bits) = remembered_bits_for_old(src) else {
            return false;
        };
        bits
    };
    #[cfg(test)]
    if sabotage::skipping(sabotage::COPY) {
        return true;
    }
    if src + bytes > src_bits.end()
        || dst < dst_bits.base
        || dst + bytes > dst_bits.end()
        || (src | dst) & 7 != 0
    {
        // Only large extents span more than one block; they are one block.
        return false;
    }
    let first = (src - src_bits.base) >> OBJECT_START_SHIFT;
    let count = bytes >> OBJECT_START_SHIFT;
    if count == 0 {
        return true;
    }
    let delta = ((dst - dst_bits.base) >> OBJECT_START_SHIFT) as isize - first as isize;
    let copy_word = |word: usize| unsafe {
        let lo = first.max(word * 64);
        let hi = (first + count).min(word * 64 + 64);
        let mask = (u64::MAX >> (64 - (hi - lo))) << (lo & 63);
        let set = *src_bits.rs.add(word) & mask;
        if set == 0 {
            return;
        }
        // Source bit `b` of `word` is destination bit `word * 64 + b + delta`.
        let at = (word * 64) as isize + delta;
        let (to, shift) = (at.div_euclid(64), at.rem_euclid(64) as u32);
        if to >= 0 {
            dst_bits.or_word(to as usize, set << shift);
        }
        if shift != 0 {
            dst_bits.or_word((to + 1) as usize, set >> (64 - shift));
        }
    };
    let (fw, lw) = (first >> 6, (first + count - 1) >> 6);
    let summary = src_bits.summary();
    let summary_mask = |s: usize| {
        let lo = fw.max(s * 64) - s * 64;
        let hi = lw.min(s * 64 + 63) - s * 64;
        (u64::MAX >> (63 - hi)) & (u64::MAX << lo)
    };
    if dst < src {
        for s in (fw >> 6)..=(lw >> 6) {
            let mut set = unsafe { *summary.add(s) } & summary_mask(s);
            while set != 0 {
                let b = set.trailing_zeros() as usize;
                set &= set - 1;
                copy_word(s * 64 + b);
            }
        }
    } else {
        for s in ((fw >> 6)..=(lw >> 6)).rev() {
            let mut set = unsafe { *summary.add(s) } & summary_mask(s);
            while set != 0 {
                let b = 63 - set.leading_zeros() as usize;
                set &= !(1u64 << b);
                copy_word(s * 64 + b);
            }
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
                if starts.is_null() {
                    return None;
                }
                unsafe { RememberedBits::from_starts(block.data as usize, starts) }
            })
            .collect()
    })
}

/// Total set bits over the old arena (diagnostics, census, tests).
pub(crate) fn remembered_slot_count() -> usize {
    old_block_bits()
        .into_iter()
        .map(|bits| unsafe { bits.count() })
        .sum()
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
    pub(crate) const BARRIER: u16 = 1;
    pub(crate) const COPY: u16 = 2;
    pub(crate) const REPLAY: u16 = 4;
    pub(crate) const PROMOTE: u16 = 8;
    /// The clear of a dead old object's bits (`gc::oldgen::retire_dead_old_arena_header`).
    pub(crate) const DEATH: u16 = 16;
    /// Not a bit producer: the copying minor's remembered walk drains its
    /// grey list after every slot instead of once after the walk
    /// (R-WALK-ONE-DRAIN, `gc::copying::run_copied_minor_attempt`).
    pub(crate) const WALK_DRAIN: u16 = 32;
    /// Not a bit producer: a birth that cannot collect takes new memory even
    /// when a collection may be owed (`arena::allocators::no_collect_declines`).
    pub(crate) const NO_COLLECT_DECLINES: u16 = 64;
    /// The growth replay of a large page-heap parent ends with its first page
    /// (`gc::barrier::replay_old_parent_slot_range`).
    pub(crate) const REPLAY_PAGES: u16 = 128;
    /// Not a bit producer: a birth takes a new page without asking the trigger
    /// (`arena::allocators::small_collecting`).
    pub(crate) const PAGE_TRIGGER: u16 = 256;
    thread_local! {
        static OFF: Cell<u16> = const { Cell::new(0) };
    }
    pub(crate) fn skipping(producer: u16) -> bool {
        OFF.with(|off| off.get() & producer != 0)
    }
    pub(crate) struct Guard(u16);
    impl Guard {
        pub(crate) fn arm(producer: u16) -> Self {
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
