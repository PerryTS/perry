//! Region: 2 MiB of 512 pages; page 0 is the region header.
//!
//! ```text
//! 0    u64      magic | owner
//! 8    u8[512]  page kind: 0 free, 1 small, 2 large head, 3 large tail, 4 header
//! 520  u16[512] head page of a large tail page
//! 1544 u64[8]   touched: small page allocated into since the last collection
//! 1608 u64[8]   small page holds a survivor (age set, mark clear)
//! 1672 u64[8]   free: the pages of kind 0
//! 1736 u64[8]   finalize: small page of kinds with a finalize hook
//! 1800 u32 free pages, u32 small pages, u32 large pages
//! ```
//! A large run of more than 511 pages has a mapping of its own that spans
//! several regions; only its first region has a header, and the run starts at
//! page 1 of it.

use super::Heap;
use super::classes::PAGE;
use super::page::Page;
use std::sync::atomic::{AtomicU32, Ordering::*};

pub const REGION: usize = 2 << 20;
pub const PAGES: usize = REGION / PAGE;

pub const K_FREE: u8 = 0;
pub const K_SMALL: u8 = 1;
pub const K_LHEAD: u8 = 2;
pub const K_LTAIL: u8 = 3;
pub const K_HEADER: u8 = 4;
/// `PHEAP_POISON`: a freed page, not used again (where the system cannot make
/// it inaccessible: not before `poison::release_oldest` gives it back).
pub const K_QUAR: u8 = 5;

const OFF_KIND: usize = 8;
const OFF_HEAD: usize = 520;
pub const TOUCHED: usize = 1544;
pub const SURVIVOR: usize = 1608;
/// The pages of kind [`K_FREE`], for the search of the lowest free page or run.
pub const FREE: usize = 1672;
pub const FINALIZE: usize = 1736;
const OFF_COUNTS: usize = 1800;
/// Pages that carry a pin note (`page::F_PINNED`, `large::L_PINNED` on a
/// run's first page): the row `pass::for_each_pinned_candidate` reads.
pub const PINNED: usize = 1816;
/// Set for pages that head something only. The page (a run: its first page) was in use when a marking cycle ended and
/// was not swept since: its `mark` row still holds the old cells that died,
/// `fmark` holds the live ones (`sweep.rs`).
pub const UNSWEPT: usize = PINNED + PAGES / 8;
const _: () = assert!(UNSWEPT + PAGES / 8 <= PAGE);
const _: () = assert!(PINNED == OFF_COUNTS + 16 && PINNED + PAGES / 8 <= PAGE);
pub const C_FREE: usize = 0;
pub const C_SMALL: usize = 1;
pub const C_LARGE: usize = 2;
/// Where the region's free pages are (`Heap::return_surplus`): [`RESIDENT`] from
/// the first claim on, else on their way to the system or there.
pub const C_RETURNED: usize = 3;
const RESIDENT: u32 = 0;
const RETURNED: u32 = 1;
/// Handed over (`gc::give_back`), not touched yet: a claim takes the region back.
const HANDED: u32 = 2;
/// The system takes the pages at this moment: a claim goes to the next region.
const LEAVING: u32 = 3;
const _: () = assert!(OFF_COUNTS + 16 <= PAGE);
const _: () = assert!(OFF_COUNTS + 12 <= PAGE && OFF_HEAD == OFF_KIND + PAGES);
const _: () = assert!(SURVIVOR + 64 == FREE && FREE + 64 == FINALIZE);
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
    /// The pages `64 * w ..` that head something, a small page or the first page of a large
    /// run, as a word of a page bitmap.
    #[inline]
    pub fn heads(self, w: usize) -> u64 {
        // Of the kinds 0..=5 only 1 and 2 have, plus one, bit 1 set and bit 2 clear.
        const _: () = assert!(K_SMALL == 1 && K_LHEAD == 2 && K_FREE == 0 && K_QUAR == 5);
        const ONES: u64 = 0x0101_0101_0101_0101;
        if unsafe { *self.word(FREE, w) } == !0 {
            return 0;
        }
        let mut row = 0;
        for i in 0..8 {
            let kinds = self.0 + OFF_KIND + 64 * w + 8 * i;
            let next = unsafe { *(kinds as *const u64) } + ONES;
            let heads = next >> 1 & !(next >> 2) & ONES;
            // Bit 8k of `heads` to bit 56 + k.
            row |= heads.wrapping_mul(0x0102_0408_1020_4080) >> 56 << (8 * i);
        }
        row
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
    /// The pages `p..p + n` become free (`free`) or are taken: their row of
    /// [`FREE`], by whole words.
    #[inline]
    fn set_free(self, p: usize, n: usize, free: bool) {
        let (mut p, end) = (p, p + n);
        while p < end {
            let upto = ((p | 63) + 1).min(end);
            let bits = !0u64 >> (64 - (upto - p)) << (p & 63);
            unsafe {
                let w = self.word(FREE, p >> 6);
                *w = if free { *w | bits } else { *w & !bits };
            }
            p = upto;
        }
    }
    /// The lowest page at or after page `from` that is free (`FREE_PAGE`) or
    /// is not.
    #[inline]
    fn page_from<const FREE_PAGE: bool>(self, from: usize) -> Option<usize> {
        let mut mask = !0u64 << (from & 63);
        for w in from >> 6..PAGES / 64 {
            let free = unsafe { *self.word(FREE, w) };
            let found = mask & if FREE_PAGE { free } else { !free };
            if found != 0 {
                return Some(w * 64 + found.trailing_zeros() as usize);
            }
            mask = !0;
        }
        None
    }
    /// The lowest page at or after `from` that starts `n` free pages.
    fn free_run_from(self, from: usize, n: usize) -> Option<usize> {
        if n > 64 {
            // From one maximal run to the next: each page is read once.
            let mut p = from;
            loop {
                p = self.page_from::<true>(p)?;
                let end = self.page_from::<false>(p).unwrap_or(PAGES);
                if end - p >= n {
                    return Some(p);
                }
                p = end;
            }
        }
        let word = |w: usize| match w < PAGES / 64 {
            true => unsafe { *self.word(FREE, w) },
            false => 0,
        };
        let mut mask = !0u64 << (from & 63);
        for w in from >> 6..PAGES / 64 {
            let mut starts = word(w) & mask;
            mask = !0;
            if starts == 0 {
                continue;
            }
            // Bit i stays set while the pages `i..i + have` are all free.
            let mut run = (word(w + 1) as u128) << 64 | starts as u128;
            let mut have = 1;
            while have < n {
                let step = have.min(n - have);
                run &= run >> step;
                have += step;
            }
            starts &= run as u64;
            if starts != 0 {
                return Some(w * 64 + starts.trailing_zeros() as usize);
            }
        }
        None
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
    fn returned(&self) -> &AtomicU32 {
        unsafe { AtomicU32::from_ptr(self.count(C_RETURNED)) }
    }
    /// May a page of this region be claimed now? A region that is only handed
    /// over stays with the heap.
    #[inline]
    fn claimable(self) -> bool {
        self.returned().load(Acquire) < HANDED || self.take_back()
    }
    #[cold]
    fn take_back(self) -> bool {
        self.returned()
            .compare_exchange(HANDED, RESIDENT, Acquire, Relaxed)
            .is_ok()
    }
    /// `gc::give_back`, on any thread: the free pages of a region that was
    /// handed over go to the system, unless the heap took it back.
    pub fn give_pages(self) {
        let state = self.returned();
        if state
            .compare_exchange(HANDED, LEAVING, Acquire, Relaxed)
            .is_ok()
        {
            let (a, len) = self.returnable();
            unsafe { super::os::discard(a, len) };
            state.store(RETURNED, Release);
        }
    }
    /// Hold the region in the middle of [`give_pages`](Self::give_pages), or end it.
    #[cfg(test)]
    pub fn test_leaving(self, on: bool) {
        self.returned()
            .store(if on { LEAVING } else { RETURNED }, Release);
    }
    /// A page of this region was claimed: it no longer counts as returned.
    #[inline]
    unsafe fn claimed(self) {
        unsafe {
            if super::os::REUSE_HOOK && self.returned().load(Acquire) != RESIDENT {
                let (a, len) = self.returnable();
                super::os::reuse(a, len);
            }
            self.returned().store(RESIDENT, Relaxed);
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
    crate::gc::give_back::before_growth(n);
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
        r.set_free(1, PAGES - 1, true);
        self.pages_freed(base + PAGE);
        r
    }

    /// Pages from `a` on (all in one region) became free: they are in the free
    /// row already. The run of free pages they now belong to may start below
    /// `a`, but not below its region.
    #[inline]
    fn pages_freed(&mut self, a: usize) {
        self.pool_hint = self.pool_hint.min(a);
        self.freed_from = self.freed_from.min(Region::of(a).0);
    }

    /// A search moved its bounds past `r`, whose free pages are on their way to the
    /// system: they count as freed since, and the next search asks `r` again.
    #[cold]
    fn passed_over(&mut self, r: Region) {
        self.pages_freed(r.page_addr(1));
    }

    /// No run of `n` free pages starts below this address: the bound of `n`
    /// itself, or the one of the pages freed since the last search.
    pub fn run_bound(&self, n: usize) -> usize {
        self.run_starts
            .get(n)
            .map_or(0, |s| (*s).min(self.freed_from))
    }

    /// Where the search for `n` free pages starts. A run of `n` pages starts
    /// with a run of every shorter length, so every shorter bound holds too.
    #[inline]
    fn run_search_start(&mut self, n: usize) -> usize {
        if self.freed_from != usize::MAX {
            self.lower_run_starts();
        }
        // As long as the longest run asked for: a sweep between two births frees pages
        // each time, and lowers every bound there is.
        if self.run_starts.len() <= n {
            self.run_starts.resize(n + 1, 0);
        }
        let start = self.run_starts[1..=n].iter().fold(0, |a, s| a.max(*s));
        start.max(self.pool_hint)
    }

    /// The pages freed since the last search may start a run of any length.
    #[inline(never)]
    fn lower_run_starts(&mut self) {
        if !self.sabotage_runstart {
            for s in &mut self.run_starts {
                *s = (*s).min(self.freed_from);
            }
        }
        self.freed_from = usize::MAX;
    }

    /// Lowest free page of the mapped regions, claimed as a small page.
    pub fn take_free_page(&mut self) -> Option<usize> {
        let hint = self.pool_hint;
        let mut i = self.regions.partition_point(|s| s.base + REGION <= hint);
        let mut passed = None;
        while i < self.regions.len() {
            let s = self.regions[i];
            let r = Region(s.base);
            let has_free = s.n == 1 && r.free() > 0;
            if has_free && r.claimable() {
                let from = if hint > s.base {
                    Region::page_index(hint)
                } else {
                    1
                };
                if let Some(p) = r.page_from::<true>(from) {
                    r.set_kind(p, K_SMALL);
                    r.set_free(p, 1, false);
                    unsafe {
                        *r.count(C_FREE) -= 1;
                        *r.count(C_SMALL) += 1;
                        r.claimed();
                    }
                    let a = r.page_addr(p);
                    self.pool_hint = a + PAGE;
                    if let Some(r) = passed {
                        self.passed_over(r);
                    }
                    self.pool_taken += 1;
                    return Some(a);
                }
            } else if has_free {
                passed = passed.or(Some(r));
            }
            i += 1;
        }
        self.pool_hint = usize::MAX;
        if let Some(r) = passed {
            self.passed_over(r);
        }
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

    /// The `n` pages at `a` leave the heap (`which`: the count they were in), for
    /// good or until [`Heap::end_quarantine`].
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

    /// The `n` zeroed pages at `a`, quarantined before, are free again; `n` at a
    /// zombie are its whole mapping, which goes.
    pub(super) fn end_quarantine(&mut self, a: usize, n: usize) {
        let s = self.span_of(a).expect("quarantined memory is owned");
        if s.n > 1 {
            return self.drop_span(s);
        }
        let r = Region(s.base);
        let p = Region::page_index(a);
        for q in p..p + n {
            r.set_kind(q, K_FREE);
        }
        r.set_free(p, n, true);
        unsafe { *r.count(C_FREE) += n as u32 };
        self.pages_freed(a);
    }

    /// Unmap the mapping of a large run that has one of its own.
    fn drop_span(&mut self, s: Span) {
        let i = self.regions.partition_point(|x| x.base < s.base);
        self.regions.remove(i);
        self.committed -= s.n * REGION;
        unmap(s.base, s.n);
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
        r.set_free(p, 1, true);
        r.clear(TOUCHED, p);
        r.clear(SURVIVOR, p);
        r.clear(FINALIZE, p);
        r.clear(PINNED, p);
        unsafe {
            *r.count(C_FREE) += 1;
            *r.count(C_SMALL) -= 1;
        }
        self.pages_freed(a);
    }

    fn claim_run(r: Region, p: usize, n: usize) -> usize {
        r.set_free(p, n, false);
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
    /// the mapped regions in address order, else a new region, else (more than
    /// 511 pages) a mapping of its own.
    ///
    /// The search starts where the last one for `n` pages ended, unless pages
    /// were freed below that since (a collection, or a sweep that births pay for), so
    /// between two of those all births of one length pass over the heap once.
    pub fn take_run(&mut self, n: usize) -> usize {
        if n > PAGES - 1 {
            let k = (n + 1).div_ceil(PAGES);
            let r = self.insert_span(map(k), k);
            unsafe { *r.count(C_FREE) = (PAGES - 1) as u32 };
            return Self::claim_run(r, 1, PAGES - 1);
        }
        self.pool_taken += n;
        let start = self.run_search_start(n);
        let mut passed = None;
        for i in self.regions.partition_point(|s| s.base + REGION <= start)..self.regions.len() {
            let s = self.regions[i];
            let r = Region(s.base);
            if s.n != 1 || r.free() < n {
                continue;
            }
            if !r.claimable() {
                passed = passed.or(Some(r));
                continue;
            }
            let from = if start > r.0 {
                Region::page_index(start)
            } else {
                1
            };
            if let Some(p) = r.free_run_from(from, n) {
                let run = Self::claim_run(r, p, n);
                if self.sabotage_freerow {
                    r.set_free(p, n, true);
                }
                self.run_taken(run, n);
                if let Some(r) = passed {
                    self.passed_over(r);
                }
                return run;
            }
        }
        self.run_starts[n] = usize::MAX;
        let r = self.add_region();
        self.run_search_start(n);
        let run = Self::claim_run(r, 1, n);
        self.run_taken(run, n);
        if let Some(r) = passed {
            self.passed_over(r);
        }
        run
    }

    /// `n` pages at `run`, the lowest run of that length, are free no more.
    #[inline]
    fn run_taken(&mut self, run: usize, n: usize) {
        self.run_starts[n] = run + n * PAGE;
        if self.pool_hint == run {
            self.pool_hint = run + n * PAGE;
        }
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
            return self.drop_span(s);
        }
        let r = Region(s.base);
        let p = Region::page_index(run);
        r.clear(PINNED, p);
        r.clear(FINALIZE, p);
        for q in p..p + n {
            r.set_kind(q, K_FREE);
        }
        r.set_free(p, n, true);
        unsafe {
            *r.count(C_FREE) += n as u32;
            *r.count(C_LARGE) -= n as u32;
        }
        self.pages_freed(run);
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
        if !super::os::RETURNS {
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
            if free == PAGES - 1 && below >= keep && r.returned().load(Relaxed) == RESIDENT {
                r.returned().store(HANDED, Relaxed);
                crate::gc::give_back::hand_over(s.base, 0);
                self.madvise_calls += 1;
                self.madvise_bytes += r.returnable().1 as u64;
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

    /// R-GAPS-NEED: which pages the births of the next window take first
    /// (`alloc::pick_page`), decided once after each collection.
    ///
    /// A survivor pins its page until the page is empty again, and a promoted
    /// one pins it until the next full collection. On free pages a window
    /// scatters its few survivors over all pages of their class; those pages
    /// leave the pool, and the next window maps new ones for the classes that
    /// have no gaps. So as long as the window (`window_reach`) does not fit into
    /// the free pages that are resident, its births fill the gaps of used pages
    /// first. When it fits, free pages cost no memory and are taken first: a
    /// birth into a page with one gap costs a page visit of its own.
    /// None: no window is known and memory is owed, so gaps first.
    pub fn order_pages(&mut self, limit_bytes: Option<usize>) {
        #[cfg(test)]
        if let Some(on) = self.gaps_forced {
            self.gaps_first = on;
            return;
        }
        self.gaps_first = !self.sabotage_freefirst
            && limit_bytes.is_none_or(|limit| self.resident_free() < self.window_reach(limit));
    }

    /// Free pages the system still backs: those of the regions that were not returned.
    pub fn resident_free(&self) -> usize {
        let regions = self.regions.iter().filter(|s| s.n == 1);
        regions
            .map(|s| Region(s.base))
            .filter(|r| r.returned().load(Relaxed) == RESIDENT)
            .map(Region::free)
            .sum()
    }

    /// The free pages, counted from the lowest, that the next window may take:
    /// its nursery limit in pages, or what the window that just ended took
    /// from the pool if that was more.
    fn window_reach(&self, limit_bytes: usize) -> usize {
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
