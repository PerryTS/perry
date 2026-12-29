//! Region: 2 MiB of 512 pages; page 0 is the region header.
//!
//! ```text
//! 0    u64      magic | owner
//! 8    u8[512]  page kind: 0 free, 1 small, 2 large head, 3 large tail, 4 header
//! 520  u16[512] head page of a large tail page
//! 1544 u64[8]   touched: small page allocated into since the last collection
//! 1608 u64[8]   small page holds a survivor (age set, mark clear)
//! 1672 u64[8]   unused (the dirty bits of a large run are in the run: `large::dirty_words`)
//! 1736 u64[8]   finalize: small page of kinds with a finalize hook
//! 1800 u32 free pages, u32 small pages, u32 large pages
//! ```
//! A large run of more than 511 pages has a mapping of its own that spans
//! several regions; only its first region has a header, and the run starts at
//! page 1 of it.

use super::Heap;
use super::classes::PAGE;
use super::page::Page;

pub const REGION: usize = 2 << 20;
pub const PAGES: usize = REGION / PAGE;

pub const K_FREE: u8 = 0;
pub const K_SMALL: u8 = 1;
pub const K_LHEAD: u8 = 2;
pub const K_LTAIL: u8 = 3;
pub const K_HEADER: u8 = 4;
/// `PHEAP_POISON`: a freed page that is never used again; its memory is inaccessible.
pub const K_QUAR: u8 = 5;

const OFF_KIND: usize = 8;
const OFF_HEAD: usize = 520;
pub const TOUCHED: usize = 1544;
pub const SURVIVOR: usize = 1608;
pub const FINALIZE: usize = 1736;
const OFF_COUNTS: usize = 1800;
/// Pages that carry a pin note (`page::F_PINNED`, `large::L_PINNED` on a
/// run's first page): the row `pass::for_each_pinned_candidate` reads.
pub const PINNED: usize = 1816;
/// The page (a run: its first page) was in use when a marking cycle ended and
/// was not swept since: its `mark` row still holds the old cells that died,
/// `fmark` holds the live ones (`sweep.rs`).
pub const UNSWEPT: usize = PINNED + PAGES / 8;
const _: () = assert!(UNSWEPT + PAGES / 8 <= PAGE);
const _: () = assert!(PINNED == OFF_COUNTS + 16 && PINNED + PAGES / 8 <= PAGE);
pub const C_FREE: usize = 0;
pub const C_SMALL: usize = 1;
pub const C_LARGE: usize = 2;
/// 1 while the region's pages have been returned to the system
/// (`Heap::return_surplus`) and none was claimed since.
pub const C_RETURNED: usize = 3;
const _: () = assert!(OFF_COUNTS + 16 <= PAGE);
const _: () = assert!(OFF_COUNTS + 12 <= PAGE && OFF_HEAD == OFF_KIND + PAGES);
const _: () = assert!(TOUCHED == OFF_HEAD + 2 * PAGES && OFF_COUNTS == FINALIZE + 64);

const MAGIC: u64 = 0x5048 << 48;
const OWNER_MASK: u64 = (1 << 48) - 1;

/// One mapping of the heap: `n` regions starting at `base`. `n > 1` only for
/// a large run that does not fit one region.
#[derive(Clone, Copy, Debug)]
pub struct Span {
    pub base: usize,
    pub n: usize,
}

/// Where an address of the heap lies.
pub enum Loc {
    Small(Page),
    /// First page of the large run.
    Large(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub struct Region(pub usize);

impl Region {
    #[inline]
    pub fn of(addr: usize) -> Region {
        Region(addr & !(REGION - 1))
    }
    #[inline]
    pub fn page_index(addr: usize) -> usize {
        (addr & (REGION - 1)) / PAGE
    }
    #[inline]
    pub fn page_addr(self, p: usize) -> usize {
        self.0 + p * PAGE
    }
    #[inline]
    pub fn magic(self) -> u64 {
        unsafe { *(self.0 as *const u64) }
    }
    #[inline]
    pub fn kind(self, p: usize) -> u8 {
        unsafe { *((self.0 + OFF_KIND + p) as *const u8) }
    }
    /// The kind byte of page `p`, for the full marker's atomic read.
    #[inline]
    pub fn kind_ptr(self, p: usize) -> *mut u8 {
        (self.0 + OFF_KIND + p) as *mut u8
    }
    #[inline]
    pub fn set_kind(self, p: usize, k: u8) {
        unsafe { *((self.0 + OFF_KIND + p) as *mut u8) = k }
    }
    #[inline]
    pub fn head(self, p: usize) -> usize {
        unsafe { *((self.0 + OFF_HEAD + 2 * p) as *const u16) as usize }
    }
    #[inline]
    pub fn set_head(self, p: usize, h: usize) {
        unsafe { *((self.0 + OFF_HEAD + 2 * p) as *mut u16) = h as u16 }
    }
    /// Word `w` of the page bitmap at offset `map`.
    #[inline]
    pub fn word(self, map: usize, w: usize) -> *mut u64 {
        (self.0 + map + 8 * w) as *mut u64
    }
    #[inline]
    pub fn test(self, map: usize, p: usize) -> bool {
        unsafe { *self.word(map, p >> 6) & (1u64 << (p & 63)) != 0 }
    }
    #[inline]
    pub fn set(self, map: usize, p: usize) {
        unsafe { *self.word(map, p >> 6) |= 1u64 << (p & 63) }
    }
    #[inline]
    pub fn clear(self, map: usize, p: usize) {
        unsafe { *self.word(map, p >> 6) &= !(1u64 << (p & 63)) }
    }
    #[inline]
    pub fn count(self, which: usize) -> *mut u32 {
        (self.0 + OFF_COUNTS + 4 * which) as *mut u32
    }
    #[inline]
    pub fn free(self) -> usize {
        unsafe { *self.count(C_FREE) as usize }
    }
    /// The bytes `Heap::return_surplus` hands to the system: everything after
    /// the header page (the OS layer keeps to the OS pages wholly inside, so
    /// with an OS page above the heap page the pages that share the header's
    /// OS page stay resident).
    #[inline]
    fn returnable(self) -> (usize, usize) {
        (self.0 + PAGE, REGION - PAGE)
    }
    /// A page of this region was claimed: it no longer counts as returned.
    #[inline]
    unsafe fn claimed(self) {
        unsafe {
            if super::os::REUSE_HOOK && *self.count(C_RETURNED) != 0 {
                let (a, len) = self.returnable();
                super::os::reuse(a, len);
            }
            *self.count(C_RETURNED) = 0;
        }
    }
}

/// Map `n` regions of zeroed memory, aligned to a region.
///
/// The only place the heap obtains address space: the runtime's
/// reservation (`arena::map_paged`), which publishes the descriptor.
pub fn map(n: usize) -> usize {
    super::heap().map_calls += 1;
    crate::gc::trigger_watermark::retire_trigger_watermark(); // the mapped bytes moved
    let base = crate::arena::map_paged(n);
    assert!(
        base != 0,
        "pheap: heap exhausted (the reservation has no room for {n} more region(s))"
    );
    base
}

/// Counterpart of [`map`].
pub fn unmap(base: usize, n: usize) {
    super::heap().unmap_calls += 1;
    crate::gc::trigger_watermark::retire_trigger_watermark();
    crate::arena::unmap_paged(base, n);
}

impl Heap {
    /// The mapping that holds `addr`, if this thread's heap owns it.
    ///
    /// Answered from the reservation's descriptor.
    #[inline]
    pub fn span_of(&self, addr: usize) -> Option<Span> {
        let (base, n) = crate::arena::paged_span(addr)?;
        debug_assert!(self.owner_matches(Region(base)));
        Some(Span { base, n })
    }

    /// The small page or large run that holds `addr`.
    pub fn locate(&self, addr: usize) -> Option<Loc> {
        let s = self.span_of(addr)?;
        if addr - s.base >= REGION {
            return Some(Loc::Large(s.base + PAGE));
        }
        let r = Region(s.base);
        let p = Region::page_index(addr);
        match r.kind(p) {
            K_SMALL => Some(Loc::Small(Page::of(addr))),
            K_LHEAD => Some(Loc::Large(addr & !(PAGE - 1))),
            K_LTAIL => Some(Loc::Large(r.page_addr(r.head(p)))),
            _ => None,
        }
    }

    fn insert_span(&mut self, base: usize, n: usize) -> Region {
        let r = Region(base);
        unsafe {
            *(base as *mut u64) = MAGIC | (self as *mut Heap as u64 & OWNER_MASK);
        }
        r.set_kind(0, K_HEADER);
        let i = self.regions.partition_point(|s| s.base < base);
        self.regions.insert(i, Span { base, n });
        self.committed += n * REGION;
        r
    }

    pub fn owner_matches(&self, r: Region) -> bool {
        r.magic() == MAGIC | (self as *const Heap as u64 & OWNER_MASK)
    }

    fn add_region(&mut self) -> Region {
        let base = map(1);
        let r = self.insert_span(base, 1);
        unsafe { *r.count(C_FREE) = (PAGES - 1) as u32 };
        self.pool_hint = self.pool_hint.min(base + PAGE);
        r
    }

    /// Lowest free page of the mapped regions, claimed as a small page.
    pub fn take_free_page(&mut self) -> Option<usize> {
        let hint = self.pool_hint;
        let mut i = self.regions.partition_point(|s| s.base + REGION <= hint);
        while i < self.regions.len() {
            let s = self.regions[i];
            let r = Region(s.base);
            if s.n == 1 && r.free() > 0 {
                let from = if hint > s.base {
                    Region::page_index(hint)
                } else {
                    1
                };
                // 8 kind bytes at a time (K_FREE = 0: the
                // lowest zero byte of an aligned word).
                let mut p = from.max(1);
                while p < PAGES {
                    if p % 8 == 0 {
                        let w = unsafe { *((r.0 + OFF_KIND + p) as *const u64) };
                        let z = w.wrapping_sub(0x0101_0101_0101_0101) & !w & 0x8080_8080_8080_8080;
                        if z == 0 {
                            p += 8;
                            continue;
                        }
                        p += (z.trailing_zeros() / 8) as usize;
                    } else if r.kind(p) != K_FREE {
                        p += 1;
                        continue;
                    }
                    {
                        r.set_kind(p, K_SMALL);
                        unsafe {
                            *r.count(C_FREE) -= 1;
                            *r.count(C_SMALL) += 1;
                            r.claimed();
                        }
                        let a = r.page_addr(p);
                        self.pool_hint = a + PAGE;
                        self.pool_taken += 1;
                        return Some(a);
                    }
                }
            }
            i += 1;
        }
        self.pool_hint = usize::MAX;
        None
    }

    /// As [`Heap::take_free_page`], mapping a new region when none is free.
    pub fn take_page_growing(&mut self) -> usize {
        if let Some(a) = self.take_free_page() {
            return a;
        }
        self.add_region();
        self.take_free_page().expect("a new region has free pages")
    }

    /// The `n` pages at `a` leave the heap for good (`which`: the count they were in).
    fn quarantine(&mut self, a: usize, n: usize, which: usize) {
        let r = Region::of(a);
        let p = Region::page_index(a);
        for q in p..p + n {
            r.set_kind(q, K_QUAR);
            r.clear(TOUCHED, q);
            r.clear(SURVIVOR, q);
            r.clear(FINALIZE, q);
            r.clear(PINNED, q);
        }
        unsafe { *r.count(which) -= n as u32 };
        let (lo, hi) = Self::quarantined_range(r, p, n);
        super::poison::quarantine(a, n, lo, hi - lo, which == C_LARGE);
    }

    /// The bytes to make inaccessible now that pages `p..p + n` of `r` are
    /// quarantined: those pages, widened at either end to the OS page
    /// boundary when every other heap page of that OS page is quarantined
    /// already (the kinds in the region header say so). The OS layer protects
    /// the OS pages wholly inside: with an OS page of one heap page that is
    /// every quarantined page at once; with a larger one an OS page becomes
    /// inaccessible when the last of its heap pages is quarantined, and never
    /// if one of them stays in use (the header's OS page always does).
    fn quarantined_range(r: Region, p: usize, n: usize) -> (usize, usize) {
        let per = super::os::page() / PAGE;
        let (mut lo, mut hi) = (p, p + n);
        if per > 1 {
            let (first, last) = (lo / per * per, hi.div_ceil(per) * per);
            if (first..lo).all(|q| r.kind(q) == K_QUAR) {
                lo = first;
            }
            if (hi..last).all(|q| r.kind(q) == K_QUAR) {
                hi = last;
            }
        }
        (r.page_addr(lo), r.page_addr(hi))
    }

    pub fn free_page(&mut self, a: usize) {
        if self.poison {
            return self.quarantine(a, 1, C_SMALL);
        }
        let r = Region::of(a);
        let p = Region::page_index(a);
        r.set_kind(p, K_FREE);
        r.clear(TOUCHED, p);
        r.clear(SURVIVOR, p);
        r.clear(FINALIZE, p);
        r.clear(PINNED, p);
        unsafe {
            *r.count(C_FREE) += 1;
            *r.count(C_SMALL) -= 1;
        }
        self.pool_hint = self.pool_hint.min(a);
    }

    fn claim_run(r: Region, p: usize, n: usize) -> usize {
        r.set_kind(p, K_LHEAD);
        r.clear(UNSWEPT, p);
        for q in p + 1..p + n {
            r.set_kind(q, K_LTAIL);
            r.set_head(q, p);
        }
        unsafe {
            *r.count(C_FREE) -= n as u32;
            *r.count(C_LARGE) += n as u32;
            r.claimed();
        }
        r.page_addr(p)
    }

    /// `n` consecutive pages for a large run: first fit over the free runs of
    /// the mapped regions in address order, else a new region, else (more
    /// than 511 pages) a mapping of its own.
    pub fn take_run(&mut self, n: usize) -> usize {
        if n > PAGES - 1 {
            let k = (n + 1).div_ceil(PAGES);
            let r = self.insert_span(map(k), k);
            unsafe { *r.count(C_FREE) = (PAGES - 1) as u32 };
            return Self::claim_run(r, 1, PAGES - 1);
        }
        self.pool_taken += n;
        for i in 0..self.regions.len() {
            let s = self.regions[i];
            let r = Region(s.base);
            if s.n != 1 || r.free() < n {
                continue;
            }
            let mut p = 1;
            while p + n <= PAGES {
                if r.kind(p) != K_FREE {
                    p += 1;
                    continue;
                }
                let mut q = p + 1;
                while q < p + n && r.kind(q) == K_FREE {
                    q += 1;
                }
                if q == p + n {
                    return Self::claim_run(r, p, n);
                }
                p = q + 1;
            }
        }
        let r = self.add_region();
        Self::claim_run(r, 1, n)
    }

    /// Return the pages of the large run that starts at page `run`.
    pub fn free_run(&mut self, run: usize, n: usize) {
        let s = self.span_of(run).expect("large run is owned");
        if self.poison {
            if s.n == 1 {
                return self.quarantine(run, n, C_LARGE);
            }
            // A mapping of its own stays listed: a zombie (a full collection finds it dead again).
            if unsafe { *super::large::run_state(run) } & super::poison::L_ZOMBIE == 0 {
                super::poison::zombify(run, s.n * REGION - 2 * PAGE);
                self.zombies.push(run);
            }
            return;
        }
        if s.n > 1 {
            let i = self.regions.partition_point(|x| x.base < s.base);
            self.regions.remove(i);
            self.committed -= s.n * REGION;
            super::cmark::mapping_leaves(self, s.base);
            unmap(s.base, s.n);
            return;
        }
        let r = Region(s.base);
        let p = Region::page_index(run);
        r.clear(PINNED, p);
        for q in p..p + n {
            r.set_kind(q, K_FREE);
        }
        unsafe {
            *r.count(C_FREE) += n as u32;
            *r.count(C_LARGE) -= n as u32;
        }
        self.pool_hint = self.pool_hint.min(run);
    }

    /// After a young collection, the pages of a wholly free region go
    /// back to the system (one `madvise` per region; the region stays mapped,
    /// its header page stays) only when the next allocation window cannot
    /// reach it. The pool hands out the lowest free page first, so a window
    /// takes the first `keep` free pages in address order: `keep` is the larger
    /// of the nursery limit that window runs under (`limit_bytes`, in pages)
    /// and the pages the window that just ended took from the pool. A wholly
    /// free region with `keep` free pages below it is returned; every other
    /// free page stays resident and is written again without a page fault.
    /// (Returning every wholly free region at every young collection made
    /// the next window fault the same pages in again.)
    pub fn return_surplus(&mut self, limit_bytes: usize) {
        if self.madvise_off || !super::os::RETURNS {
            return;
        }
        let keep = self.window_reach(limit_bytes);
        let mut below = 0usize;
        for i in 0..self.regions.len() {
            let s = self.regions[i];
            if s.n != 1 {
                continue;
            }
            let r = Region(s.base);
            let free = r.free();
            if free == PAGES - 1 && below >= keep && unsafe { *r.count(C_RETURNED) } == 0 {
                let (a, len) = r.returnable();
                let returned = unsafe {
                    *r.count(C_RETURNED) = 1;
                    super::os::discard(a, len, self.return_lazy)
                };
                self.madvise_calls += 1;
                self.madvise_bytes += returned as u64;
            }
            below += free;
        }
    }

    /// Unmap one region if no page of it is in use.
    pub fn release_region(&mut self, base: usize) {
        let i = self.regions.partition_point(|x| x.base < base);
        let s = self.regions[i];
        if s.n == 1 && Region(base).free() == PAGES - 1 && !self.poison {
            self.regions.remove(i);
            self.committed -= REGION;
            unmap(base, 1);
        }
    }

    /// The free pages, counted from the lowest, that the next window may take:
    /// its nursery limit in pages, or what the window that just ended took
    /// from the pool if that was more.
    fn window_reach(&self, limit_bytes: usize) -> usize {
        if self.return_all {
            return 0;
        }
        limit_bytes.div_ceil(PAGE).max(self.outcome.pool_pages)
    }

    /// After a full collection, unmap the wholly free regions. `next_limit`:
    /// the nursery limit of the window that follows; the regions that window
    /// reaches (as in [`Heap::return_surplus`]) stay mapped and resident,
    /// because it would map and fault them in again. None: no window follows
    /// (the program is idle), and every empty region goes.
    pub fn release_empty(&mut self, next_limit: Option<usize>) {
        let keep = next_limit.map_or(0, |limit| self.window_reach(limit));
        let (mut below, mut freed) = (0usize, 0usize);
        self.regions.retain(|s| {
            if s.n != 1 {
                return true;
            }
            let free = Region(s.base).free();
            if free == PAGES - 1 && below >= keep {
                unmap(s.base, 1);
                freed += REGION;
                return false;
            }
            below += free;
            true
        });
        self.committed -= freed;
    }
}
