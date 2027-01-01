//! Small page: 4 KiB holding cells of one size class, header inside the page.
//!
//! ```text
//! 0   u16 cell_words | u8 class | u8 flags | u16 nslots | u8 hdr_words | u8 scan
//! 8   mark[bw]   8+8bw  age[bw]   8+16bw  born[bw]      (u64 words)
//! hdr_words*8 .. cells
//! ```
//! Cell state by its bits: free or new (none), survivor (age), old (mark and
//! age). `mark` alone exists only during a collection. `born` names the cells
//! handed out since the last collection, in runs that are already closed.

use super::classes::{GEOM, Geom, SMALL_CLASSES};

/// Page holds kinds with a finalize hook; free cells keep a zero header word.
pub const F_FINALIZE: u8 = 1;
/// Page is in its class's list of partial pages.
pub const F_QUEUED: u8 = 2;
/// A cell of the page was pinned (`note_pinned`); the next full
/// collection looks for pinned headers here, as a block's pinned summary did.
pub const F_PINNED: u8 = 4;
/// A cell of the page was born while a FULL collection ran; its pass
/// gives those cells `GC_FLAG_TENURED` (their headers are written after birth).
pub const F_BIRTHS: u8 = 8;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Page(pub usize);

impl Page {
    #[inline]
    pub fn of(addr: usize) -> Page {
        Page(addr & !(super::classes::PAGE - 1))
    }
    #[inline]
    fn byte(self, o: usize) -> *mut u8 {
        (self.0 + o) as *mut u8
    }
    #[inline]
    pub fn cell_words(self) -> usize {
        unsafe { *(self.0 as *const u16) as usize }
    }
    #[inline(always)]
    pub fn class(self) -> u8 {
        unsafe { *self.byte(2) }
    }
    #[inline]
    pub fn flags(self) -> u8 {
        unsafe { *self.byte(3) }
    }
    #[inline]
    pub fn set_flags(self, f: u8) {
        unsafe { *self.byte(3) = f }
    }
    #[inline]
    pub fn nslots(self) -> usize {
        unsafe { *((self.0 + 4) as *const u16) as usize }
    }
    #[inline]
    pub fn hdr_words(self) -> usize {
        unsafe { *self.byte(6) as usize }
    }
    #[inline]
    pub fn scan(self) -> usize {
        unsafe { *self.byte(7) as usize }
    }
    #[inline]
    pub fn set_scan(self, s: usize) {
        unsafe { *self.byte(7) = s as u8 }
    }
    #[inline(always)]
    pub fn geom(self) -> &'static Geom {
        &GEOM[self.class() as usize]
    }
    #[inline]
    pub fn finalize(self) -> bool {
        self.flags() & F_FINALIZE != 0
    }
    /// Index of the allocation state that feeds this page.
    #[inline]
    pub fn state_id(self) -> usize {
        self.class() as usize + if self.finalize() { SMALL_CLASSES } else { 0 }
    }

    /// Turn a free page into an empty page of `class`.
    pub fn init(self, class: u8, finalize: bool) {
        let g = &GEOM[class as usize];
        unsafe {
            *(self.0 as *mut u16) = g.words;
            *self.byte(2) = class;
            *self.byte(3) = if finalize { F_FINALIZE } else { 0 };
            *((self.0 + 4) as *mut u16) = g.nslots;
            *self.byte(6) = g.hdr_words;
            *self.byte(7) = 0;
            for w in 1..g.hdr_words as usize {
                *((self.0 + 8 * w) as *mut u64) = 0;
            }
            if finalize {
                for i in 0..g.nslots as usize {
                    *(self.slot_addr(i) as *mut u64) = 0;
                }
            }
        }
    }

    /// The cells of word `w` that the end of a marking cycle takes for live: an
    /// old one the marker has, and every young one, whose own collection judges
    /// it. For allocated cells; a free slot reads as set.
    #[inline(always)]
    pub fn live_at_end(self, w: usize) -> u64 {
        self.fmark(w).load(std::sync::atomic::Ordering::Relaxed)
            | !unsafe { *self.mark(w) & *self.age(w) }
    }

    #[inline(always)]
    pub fn mark(self, w: usize) -> *mut u64 {
        (self.0 + 8 + 8 * w) as *mut u64
    }
    #[inline(always)]
    pub fn age(self, w: usize) -> *mut u64 {
        (self.0 + 8 + 8 * (self.geom().bw as usize + w)) as *mut u64
    }
    #[inline(always)]
    pub fn born(self, w: usize) -> *mut u64 {
        (self.0 + 8 + 8 * (2 * self.geom().bw as usize + w)) as *mut u64
    }
    /// The row a collection marks in: `mark`, or in the collection that ends a
    /// marking cycle (`Heap::judge`) the marker's own row, which already holds
    /// the old cells.
    #[inline(always)]
    pub fn reached(self, w: usize, judge: bool) -> *mut u64 {
        let r = if judge {
            3 * self.geom().bw as usize
        } else {
            0
        };
        (self.0 + 8 + 8 * (r + w)) as *mut u64
    }
    /// The full marker's row (`cmark`), an atomic view: written with
    /// `fetch_or` by the marker and by the program (old births, promotions).
    #[inline]
    pub fn fmark(self, w: usize) -> &'static std::sync::atomic::AtomicU64 {
        unsafe {
            std::sync::atomic::AtomicU64::from_ptr(
                (self.0 + 8 + 8 * (3 * self.geom().bw as usize + w)) as *mut u64,
            )
        }
    }
    /// Slot holding `addr`. `addr` must lie at or after the first cell.
    #[inline(always)]
    pub fn slot_of(self, addr: usize) -> usize {
        let g = self.geom();
        ((((addr - self.0) >> 3) as u64 - g.hdr_words as u64) * g.inv as u64 >> 32) as usize
    }
    #[inline(always)]
    pub fn slot_addr(self, i: usize) -> usize {
        let g = self.geom();
        self.0 + g.hdr_words as usize * 8 + i * g.words as usize * 8
    }
    /// (mark, age, born) of slot `i`.
    #[inline(always)]
    pub fn bits(self, i: usize) -> (bool, bool, bool) {
        let (w, b) = (i >> 6, 1u64 << (i & 63));
        unsafe {
            (
                *self.mark(w) & b != 0,
                *self.age(w) & b != 0,
                *self.born(w) & b != 0,
            )
        }
    }
    #[inline]
    fn occupied(self, w: usize) -> u64 {
        unsafe { *self.mark(w) | *self.age(w) }
    }

    /// Next maximal run `[s, e)` of slots without a mark or age bit, at or
    /// after slot `from`. Bits past `nslots` are never set.
    pub fn next_run(self, from: usize) -> Option<(usize, usize)> {
        let n = self.nslots();
        let mut s = from;
        loop {
            if s >= n {
                return None;
            }
            let free = !self.occupied(s >> 6) >> (s & 63);
            if free != 0 {
                s += free.trailing_zeros() as usize;
                break;
            }
            s = (s | 63) + 1;
        }
        if s >= n {
            return None;
        }
        let mut e = s;
        loop {
            let occ = self.occupied(e >> 6) >> (e & 63);
            if occ != 0 {
                e += occ.trailing_zeros() as usize;
                break;
            }
            e = (e | 63) + 1;
            if e >= n {
                break;
            }
        }
        Some((s, e.min(n)))
    }

    /// Record slots `[s, e)` as handed out since the last collection.
    pub fn set_born(self, s: usize, e: usize) {
        for i in s..e {
            unsafe { *self.born(i >> 6) |= 1u64 << (i & 63) }
        }
    }
}

impl Page {
    /// [`Page::set_born`] by whole bitmap words (a refill closes a run
    /// of up to a page of cells; one bit at a time was 1-2% of CD and Storage).
    pub fn set_born_run(self, s: usize, e: usize) {
        if s >= e {
            return;
        }
        let (ws, we) = (s >> 6, (e - 1) >> 6);
        for w in ws..=we {
            let lo = if w == ws { !0u64 << (s & 63) } else { !0u64 };
            let hi = if w == we {
                !0u64 >> (63 - ((e - 1) & 63))
            } else {
                !0u64
            };
            unsafe { *self.born(w) |= lo & hi }
        }
    }
}
