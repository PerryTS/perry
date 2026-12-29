//! Sole, immovable record Region. ShapeIds never participate in address arithmetic.
//! Page ownership is publication/retirement bookkeeping, never a receiver probe.
use super::{PublishError, ShapeRecord};
use crate::codegen_abi::LAYOUT_ROW_LIMIT;
const RECORD: usize = core::mem::size_of::<ShapeRecord>();

pub(super) struct Region {
    base: *mut ShapeRecord,
    capacity: usize,
    pub(super) page: usize,
    /// `page` is a power of two no smaller than a record: a row never straddles pages.
    shift: u32,
    // Number of live records intersecting each OS page, in sparse leaves: the
    // bookkeeping is proportional to the pages this agent holds, never to the
    // highest page index (other agents' chunks lie between ours).
    /// Two levels: a small top vector indexed by leaf number (one slot per
    /// 512 pages) of lazily boxed leaves, so a lookup is two loads and the
    /// size follows the agent's own pages, not the process's chunk history.
    live: Vec<Option<Box<Leaf>>>,
    /// Pages `0..static_pages` hold the static prefix and are committed once,
    /// for the Region's life ([`Self::commit_static`]): retiring the last
    /// record of such a page leaves it committed, so a later publication of
    /// another static row on it needs no protection change.
    static_pages: usize,
}

/// Pages per leaf of the live-count map.
const LEAF_PAGES: usize = 512;
struct Leaf {
    /// Pages of this leaf with a nonzero count; the leaf is dropped at zero.
    used: u32,
    counts: [u32; LEAF_PAGES],
}

/// Every row of a unix or Wasm Region reads a record whether or not its page
/// is held: the reservation is readable from the start (untouched and given
/// back pages read the zero page, an absent record), and only held pages are
/// writable. A held-word read then proves liveness from the record itself
/// (row below the issued bound, record present). A Windows reservation cannot
/// be read before commit, so there a held-word read also asks the page
/// bookkeeping ([`committed_in`]).
pub(super) const RESERVATION_READABLE: bool = !cfg!(windows);

/// Map `bytes` of fresh read-only anonymous memory, at `at` replacing what is
/// there when `fixed`. Readable, not writable: see [`RESERVATION_READABLE`].
/// MAP_NORESERVE: reading an untouched page maps the shared zero page and
/// charges nothing.
#[cfg(unix)]
unsafe fn map_read_only(at: *mut u8, bytes: usize, fixed: bool) -> *mut u8 {
    let flags = libc::MAP_PRIVATE
        | libc::MAP_ANONYMOUS
        | libc::MAP_NORESERVE
        | if fixed { libc::MAP_FIXED } else { 0 };
    let p = libc::mmap(at.cast(), bytes, libc::PROT_READ, flags, -1, 0);
    if p == libc::MAP_FAILED {
        core::ptr::null_mut()
    } else {
        p.cast()
    }
}
#[cfg(unix)]
unsafe fn reserve(bytes: usize) -> *mut u8 {
    map_read_only(core::ptr::null_mut(), bytes, false)
}
#[cfg(unix)]
unsafe fn commit(at: *mut u8, bytes: usize) -> bool {
    libc::mprotect(at.cast(), bytes, libc::PROT_READ | libc::PROT_WRITE) == 0
}
/// Give a page back by REPLACING it with a fresh read-only anonymous mapping,
/// the same mapping [`reserve`] made: the kernel drops the old page at once on
/// every OS, a stale word reads the zero page (absent), and [`commit`] makes it
/// writable again. Advice is not enough: on Darwin MADV_DONTNEED leaves the
/// page resident, dirty and in the process footprint, with its contents. The
/// replacement is atomic, so the range is never unmapped and a concurrent
/// reader of another row never faults.
#[cfg(unix)]
unsafe fn discard(at: *mut u8, bytes: usize) -> bool {
    map_read_only(at, bytes, true) == at
}
#[cfg(unix)]
unsafe fn unreserve(at: *mut u8, bytes: usize) {
    assert!(
        libc::munmap(at.cast(), bytes) == 0,
        "shape Region release failed"
    );
}

#[cfg(windows)]
unsafe fn reserve(bytes: usize) -> *mut u8 {
    use windows_sys::Win32::System::Memory::*;
    VirtualAlloc(core::ptr::null(), bytes, MEM_RESERVE, PAGE_NOACCESS).cast()
}
#[cfg(windows)]
unsafe fn commit(at: *mut u8, bytes: usize) -> bool {
    use windows_sys::Win32::System::Memory::*;
    !VirtualAlloc(at.cast(), bytes, MEM_COMMIT, PAGE_READWRITE).is_null()
}
#[cfg(windows)]
unsafe fn discard(at: *mut u8, bytes: usize) -> bool {
    use windows_sys::Win32::System::Memory::*;
    VirtualFree(at.cast(), bytes, MEM_DECOMMIT) != 0
}
#[cfg(windows)]
unsafe fn unreserve(at: *mut u8, _bytes: usize) {
    use windows_sys::Win32::System::Memory::*;
    assert!(
        VirtualFree(at.cast(), 0, MEM_RELEASE) != 0,
        "shape Region release failed"
    );
}

// Wasm/limited-address-space targets keep a fixed, nonmoving allocation.
#[cfg(not(any(unix, windows)))]
unsafe fn reserve(bytes: usize) -> *mut u8 {
    std::alloc::alloc_zeroed(std::alloc::Layout::from_size_align(bytes, 4096).unwrap())
}
#[cfg(not(any(unix, windows)))]
unsafe fn commit(_at: *mut u8, _bytes: usize) -> bool {
    true
}
#[cfg(not(any(unix, windows)))]
unsafe fn discard(at: *mut u8, bytes: usize) -> bool {
    core::ptr::write_bytes(at, 0, bytes);
    true
}
#[cfg(not(any(unix, windows)))]
unsafe fn unreserve(at: *mut u8, bytes: usize) {
    std::alloc::dealloc(
        at,
        std::alloc::Layout::from_size_align(bytes, 4096).unwrap(),
    );
}

fn os_page() -> usize {
    #[cfg(unix)]
    {
        let p = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if p > 0 {
            return p as usize;
        }
    }
    #[cfg(windows)]
    {
        let mut info = unsafe { core::mem::zeroed() };
        unsafe { windows_sys::Win32::System::SystemInformation::GetSystemInfo(&mut info) };
        return info.dwPageSize as usize;
    }
    #[allow(unreachable_code)]
    4096
}
/// The smallest Region that can work: the static prefix (every image's
/// static rows lie below [`super::DYNAMIC_BASE_ROWS`]) plus room for the
/// process-wide chunk space that starts there.
///
/// Only LayoutWord ROWS index the Region; a ShapeId indexes the slab's lazily
/// grown directory and never needs address space here. The native birth
/// layouts agent creation seeds (`WEAKMAP_BIRTH_LAYOUT`,
/// `WEAKSET_BIRTH_LAYOUT`) are published at the rows of their declared words,
/// which lie in the static prefix, so the floor holds them by construction
/// (checked below), whatever their ShapeIds are.
pub(super) const MIN_CAPACITY: usize = 2 * super::DYNAMIC_BASE_ROWS as usize;

const _: () = {
    use crate::codegen_abi::{LayoutWord, WEAKMAP_BIRTH_LAYOUT_WORD, WEAKSET_BIRTH_LAYOUT_WORD};
    let words = [WEAKMAP_BIRTH_LAYOUT_WORD, WEAKSET_BIRTH_LAYOUT_WORD];
    let mut i = 0;
    while i < words.len() {
        assert!(LayoutWord(words[i]).row().0 < super::DYNAMIC_BASE_ROWS);
        i += 1;
    }
    assert!((super::DYNAMIC_BASE_ROWS as usize) < MIN_CAPACITY);
};

/// Reserve the largest share of `want` rows that the address space accepts,
/// halving until a reservation fits. The floor [`MIN_CAPACITY`] is REQUIRED:
/// halving a power of two can step straight past it, so the floor is tried
/// exactly once before giving up.
fn reserve_with(
    want: usize,
    mut try_reserve: impl FnMut(usize) -> *mut u8,
) -> (*mut ShapeRecord, usize) {
    let mut rows = want;
    loop {
        let base = try_reserve(rows * RECORD);
        if !base.is_null() {
            return (base.cast(), rows);
        }
        assert!(
            rows > MIN_CAPACITY,
            "cannot reserve shape Region: no address space left for the static prefix and chunk space"
        );
        rows = (rows / 2).max(MIN_CAPACITY);
    }
}

impl Region {
    pub(super) fn new() -> Self {
        // iOS-family apps get a small address space (about 8 GB on an iPhone without the
        // extended-virtual-addressing entitlement). The full 1 << 26 rows is 8 GB per agent: two
        // agents (the main thread and a worker) took most of it, and malloc then failed. 1 << 22
        // rows ran out at the first RegExp object ("ShapeId space exhausted"); 1 << 24 rows
        // (2 GB of reserved address space per agent, committed lazily) leaves room for both.
        let capacity = if cfg!(any(
            target_os = "ios",
            target_os = "tvos",
            target_os = "watchos",
            target_os = "visionos"
        )) {
            (1usize << 24)
                .min(LAYOUT_ROW_LIMIT as usize)
                .max(MIN_CAPACITY)
        } else if cfg!(target_pointer_width = "64") {
            LAYOUT_ROW_LIMIT as usize
        } else {
            1 << 16
        };
        let (base, capacity) = reserve_with(capacity, |bytes| unsafe { reserve(bytes) });
        let page = os_page();
        Self {
            base,
            capacity,
            page,
            shift: page.trailing_zeros(),
            live: Vec::new(),
            static_pages: 0,
        }
    }
    pub(super) fn base(&self) -> *mut ShapeRecord {
        self.base
    }
    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }
    /// Leaves held: the bookkeeping size, for tests.
    #[cfg(test)]
    pub(super) fn leaf_count(&self) -> usize {
        self.live.iter().flatten().count()
    }
    #[inline(always)]
    fn page_of(&self, row: usize) -> usize {
        (row * RECORD) >> self.shift
    }
    /// Commit the pages of the static prefix `0..rows` with one protection
    /// change, instead of one per page at first publication.
    pub(super) fn commit_static(&mut self, rows: usize) -> Result<(), PublishError> {
        if rows == 0 {
            return Ok(());
        }
        if rows > self.capacity {
            return Err(PublishError::Capacity);
        }
        let pages = self.page_of(rows - 1) + 1;
        if !unsafe { commit(self.base.cast::<u8>(), pages * self.page) } {
            return Err(PublishError::Commit);
        }
        self.static_pages = pages;
        Ok(())
    }
    /// Commit all intersecting pages BEFORE reading or initializing this row.
    pub(super) fn prepare(&mut self, row: usize) -> Result<*mut ShapeRecord, PublishError> {
        if row >= self.capacity {
            return Err(PublishError::Capacity);
        }
        // A row never straddles pages: one page per row.
        let p = self.page_of(row);
        if p >= self.static_pages
            && self.count(p) == 0
            && !unsafe { commit(self.base.cast::<u8>().add(p * self.page), self.page) }
        {
            return Err(PublishError::Commit);
        }
        Ok(unsafe { self.base.add(row) })
    }
    #[inline(always)]
    fn count(&self, page: usize) -> u32 {
        match self.live.get(page / LEAF_PAGES) {
            Some(Some(leaf)) => leaf.counts[page % LEAF_PAGES],
            _ => 0,
        }
    }
    /// Count a published row. True when the top vector moved or grew, i.e.
    /// when a published [`Self::commit_view`] is stale.
    pub(super) fn published(&mut self, row: usize) -> bool {
        let p = self.page_of(row);
        let key = p / LEAF_PAGES;
        // The common case: the leaf exists (one bounds test, one load).
        if let Some(Some(leaf)) = self.live.get_mut(key) {
            let n = &mut leaf.counts[p % LEAF_PAGES];
            leaf.used += u32::from(*n == 0);
            *n += 1;
            return false;
        }
        self.published_new_leaf(key, p % LEAF_PAGES)
    }
    /// [`Self::published`] when the row's leaf is not boxed yet.
    #[cold]
    #[inline(never)]
    fn published_new_leaf(&mut self, key: usize, index: usize) -> bool {
        let mut moved = false;
        if self.live.len() <= key {
            self.live.resize_with(key + 1, || None);
            moved = true;
        }
        let mut leaf = Box::new(Leaf {
            used: 1,
            counts: [0; LEAF_PAGES],
        });
        leaf.counts[index] = 1;
        self.live[key] = Some(leaf);
        moved
    }
    /// Caller removed identity membership and zeroed the row after proving no carrier.
    pub(super) fn retired(&mut self, row: usize) {
        let p = self.page_of(row);
        let key = p / LEAF_PAGES;
        let leaf = self
            .live
            .get_mut(key)
            .and_then(|l| l.as_deref_mut())
            .expect("retired row on a live page");
        let n = &mut leaf.counts[p % LEAF_PAGES];
        assert!(*n != 0);
        *n -= 1;
        if *n == 0 {
            leaf.used -= 1;
            if leaf.used == 0 {
                self.live[key] = None;
            }
            assert!(
                p < self.static_pages
                    || unsafe { discard(self.base.cast::<u8>().add(p * self.page), self.page) },
                "shape Region page decommit failed"
            );
        }
    }
    /// True when every OS page of  is committed in THIS Region.
    pub(super) fn row_committed(&self, row: usize) -> bool {
        self.count(self.page_of(row)) != 0
    }
    /// The commit bookkeeping a reader of this agent can walk without the
    /// slab: (top-vector pointer, its length, page shift). See [`committed_in`].
    pub(super) fn commit_view(&self) -> (*const (), usize, u32) {
        (self.live.as_ptr().cast(), self.live.len(), self.shift)
    }
    pub(super) fn committed_bytes(&self) -> usize {
        self.live
            .iter()
            .flatten()
            .map(|leaf| leaf.used as usize)
            .sum::<usize>()
            * self.page
    }
}
impl Drop for Region {
    fn drop(&mut self) {
        unsafe { unreserve(self.base.cast(), self.capacity * RECORD) };
    }
}

/// [`Region::row_committed`] over a published [`Region::commit_view`].
///
/// # Safety
/// `tops`/`len` are the live view of an existing Region of this thread.
#[inline(always)]
pub(super) unsafe fn committed_in(tops: *const (), len: usize, shift: u32, row: usize) -> bool {
    let page = (row * RECORD) >> shift;
    let leaf = page / LEAF_PAGES;
    if leaf >= len {
        return false;
    }
    match &*(tops as *const Option<Box<Leaf>>).add(leaf) {
        Some(l) => l.counts[page % LEAF_PAGES] != 0,
        None => false,
    }
}

#[cfg(test)]
mod reservation_floor_tests {
    use super::*;

    /// Under an address-space limit the Region halves its reservation down to
    /// the floor: the static prefix plus the chunk space, never more. The
    /// rows the native birth layouts are seeded at lie inside it.
    #[test]
    fn limited_address_space_settles_on_the_chunk_space_floor() {
        let available = MIN_CAPACITY * RECORD;
        let mut attempts = Vec::new();
        let (_, capacity) = reserve_with(LAYOUT_ROW_LIMIT as usize, |bytes| {
            attempts.push(bytes);
            if bytes <= available {
                // No Region is constructed and this token is never dereferenced.
                std::ptr::NonNull::<ShapeRecord>::dangling().as_ptr().cast()
            } else {
                std::ptr::null_mut()
            }
        });
        assert_eq!(capacity, MIN_CAPACITY);
        assert_eq!(attempts.last(), Some(&available));
        assert!(
            attempts[..attempts.len() - 1]
                .iter()
                .all(|bytes| *bytes > available),
            "every rejected attempt must have been larger than the floor"
        );
        for word in [
            crate::codegen_abi::WEAKMAP_BIRTH_LAYOUT_WORD,
            crate::codegen_abi::WEAKSET_BIRTH_LAYOUT_WORD,
        ] {
            let row = crate::codegen_abi::LayoutWord(word).row().0 as usize;
            assert!(row < capacity, "native birth row {row} outside the floor");
        }
    }

    /// The floor is REQUIRED: a world where no reservation that small
    /// succeeds must fail loudly rather than run with a Region that cannot
    /// hold the static prefix and the chunk space.
    #[test]
    #[should_panic(expected = "no address space left for the static prefix and chunk space")]
    fn an_unusable_smaller_reservation_is_never_accepted() {
        reserve_with(LAYOUT_ROW_LIMIT as usize, |_| std::ptr::null_mut());
    }
}

/// Not on Windows, where a retired page is not readable: see [`RESERVATION_READABLE`].
#[cfg(all(test, not(windows)))]
mod retired_page_tests {
    use super::*;

    /// Publish `pages` whole pages of fresh rows from `first`, write every
    /// record, then retire every row, as the bump cursor and a realm's GCs do.
    fn cycle(region: &mut Region, first: usize, pages: usize) {
        let rows = pages * (region.page / RECORD);
        for row in first..first + rows {
            let at = region.prepare(row).expect("prepare");
            unsafe { core::ptr::write_bytes(at.cast::<u8>(), 0x5A, RECORD) };
            region.published(row);
        }
        for row in first..first + rows {
            region.retired(row);
        }
    }

    fn row_is_zero(region: &Region, row: usize) -> bool {
        let at = unsafe { region.base().add(row) }.cast::<u8>();
        (0..RECORD).all(|i| unsafe { at.add(i).read_volatile() } == 0)
    }

    /// A retired page reads as absent, and the same page can be committed and
    /// written again afterwards.
    #[test]
    fn a_retired_page_reads_zero_and_commits_again() {
        let mut region = Region::new();
        let first = super::super::DYNAMIC_BASE_ROWS as usize;
        cycle(&mut region, first, 2);
        assert!(row_is_zero(&region, first));
        assert!(row_is_zero(&region, first + region.page / RECORD));
        let at = region.prepare(first).expect("commit after retire");
        unsafe { core::ptr::write_bytes(at.cast::<u8>(), 0x5A, RECORD) };
        region.published(first);
        assert!(!row_is_zero(&region, first));
        region.retired(first);
        assert!(row_is_zero(&region, first));
        assert_eq!(region.committed_bytes(), 0);
    }

    #[cfg(target_os = "macos")]
    fn phys_footprint() -> u64 {
        let mut info: libc::rusage_info_v2 = unsafe { core::mem::zeroed() };
        let rc = unsafe {
            libc::proc_pid_rusage(
                libc::getpid(),
                libc::RUSAGE_INFO_V2,
                (&mut info as *mut libc::rusage_info_v2).cast(),
            )
        };
        assert_eq!(rc, 0, "proc_pid_rusage");
        info.ri_phys_footprint
    }

    /// A retired page leaves the process footprint. Darwin's MADV_DONTNEED
    /// only lowers a page's priority: an advised page stays resident and
    /// dirty, so every page the bump cursor passed stayed in the footprint
    /// (+8 pages per cycle here). Linux cannot go red on this: its DONTNEED
    /// already drops a private anonymous page.
    #[cfg(target_os = "macos")]
    #[test]
    fn retired_pages_leave_the_footprint() {
        const PAGES: usize = 8;
        const CYCLES: usize = 10;
        let mut region = Region::new();
        let per_cycle = PAGES * (region.page / RECORD);
        let first = super::super::DYNAMIC_BASE_ROWS as usize;
        let mut footprint = Vec::with_capacity(CYCLES);
        for c in 0..CYCLES {
            cycle(&mut region, first + c * per_cycle, PAGES);
            footprint.push(phys_footprint());
        }
        let page = region.page as i64;
        let growth = footprint[CYCLES - 1] as i64 - footprint[0] as i64;
        assert!(
            growth <= 2 * page,
            "footprint grew {} pages over {} retire cycles (per cycle: {:?})",
            growth / page,
            CYCLES - 1,
            footprint
                .windows(2)
                .map(|w| (w[1] as i64 - w[0] as i64) / page)
                .collect::<Vec<_>>()
        );
        for c in 0..CYCLES {
            assert!(row_is_zero(&region, first + c * per_cycle));
        }
    }
}
