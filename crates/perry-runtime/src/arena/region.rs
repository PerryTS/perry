//! Measurement prototype: OS backing beneath the existing per-agent block pool.
//! Linux uses one reserved range and persistent in-band descriptors.
//! Apple maps one tagged region per block and Windows one VirtualAlloc
//! reservation per block; they and the other targets keep the process-wide
//! registry. Other targets retain allocator backing.
//! Production in-band descriptors and byte-store ownership are in REGION-DESIGN.

use super::HeapGeneration;
#[cfg(not(target_os = "linux"))]
use std::collections::BTreeMap;
#[cfg(not(target_os = "linux"))]
use std::sync::RwLock;

#[cfg(target_os = "linux")]
pub(crate) mod reservation;

#[cfg(target_vendor = "apple")]
#[path = "region/apple.rs"]
mod apple;
#[cfg(windows)]
#[path = "region/windows.rs"]
mod windows;
#[cfg(target_os = "linux")]
pub(crate) use reservation::contains;

/// Every live region's extent (start -> end), process-wide. `map` and `unmap`
/// are the only OS backing of arena blocks, nursery, old and large alike, so
/// this answers "is this word inside Perry's GC memory" for any thread
/// without per-thread metadata. Pooled blocks stay mapped and stay listed.
#[cfg(not(target_os = "linux"))]
struct BackingExtent {
    end: usize,
    /// Windows: the pages are decommitted ([`release`]) and fault on any
    /// access until [`reuse`] commits them again. Such an extent holds no
    /// live object, so [`contains`] does not admit it.
    #[cfg(windows)]
    released: std::sync::atomic::AtomicBool,
}

#[cfg(not(target_os = "linux"))]
static REGIONS: RwLock<BTreeMap<usize, BackingExtent>> = RwLock::new(BTreeMap::new());

/// The OS extent behind a block of `len` usable bytes: the in-band metadata
/// ([`META`]) and the payload, rounded to whole alignment units.
#[cfg(not(target_os = "linux"))]
fn extent_len(len: usize) -> usize {
    let with_meta = len.checked_add(META).expect("invalid region extent");
    #[cfg(target_vendor = "apple")]
    {
        apple::extent(with_meta).expect("invalid region extent")
    }
    #[cfg(windows)]
    {
        windows::extent(with_meta).expect("invalid region extent")
    }
    #[cfg(not(any(target_vendor = "apple", windows)))]
    {
        with_meta.div_ceil(ALIGN) * ALIGN
    }
}

/// Does one live region hold all of `[addr, addr + len)`?
#[cfg(not(target_os = "linux"))]
pub(crate) fn contains(addr: usize, len: usize) -> bool {
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    regions
        .range(..=addr)
        .next_back()
        .is_some_and(|(_, extent)| end <= extent.end && extent_accessible(extent))
}

#[cfg(windows)]
fn extent_accessible(extent: &BackingExtent) -> bool {
    !extent.released.load(std::sync::atomic::Ordering::Acquire)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn extent_accessible(_extent: &BackingExtent) -> bool {
    true
}

/// Every extent starts on a multiple of `ALIGN`, on every target: the block's
/// in-band metadata is found from any header address in its first unit by
/// masking (`arena::MarkBits`).
#[cfg(target_os = "linux")]
pub(crate) const ALIGN: usize = 2 * 1024 * 1024;
#[cfg(target_vendor = "apple")]
pub(crate) const ALIGN: usize = apple::ALIGN;
#[cfg(windows)]
pub(crate) const ALIGN: usize = windows::ALIGN;
#[cfg(not(any(target_os = "linux", target_vendor = "apple", windows)))]
pub(crate) const ALIGN: usize = 1024 * 1024;

/// In-band block metadata: the first `META` bytes of every extent hold the
/// block's mark bitmap (one bit per 8-byte granule of the extent's first
/// `ALIGN` bytes), whose first words describe this area itself and so carry
/// the mark-start offset instead. The block's usable bytes start at
/// `base + META`, page-aligned. Every function of this module takes and
/// returns the usable start and length; the extent is theirs alone.
pub(crate) const META: usize = ALIGN / 64;
const _: () = assert!(META % 4096 == 0 && ALIGN.is_power_of_two());

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Kind {
    NurseryBlock,
    OldBlock,
    /// O1: collectible old backing excluded from every relocation policy.
    CollectingHolder,
    LargeObject,
    #[cfg(target_os = "linux")]
    #[allow(dead_code)] // Reserved for the byte-store integration slice.
    ByteStore,
    #[cfg(target_os = "linux")]
    #[allow(dead_code)] // Reserved for native payload-region integration.
    Payload,
}

pub(super) fn kind_for(generation: HeapGeneration, len: usize) -> Kind {
    match generation {
        HeapGeneration::Old | HeapGeneration::Longlived if len > super::BLOCK_SIZE => {
            Kind::LargeObject
        }
        HeapGeneration::Old | HeapGeneration::Longlived => Kind::OldBlock,
        _ => Kind::NurseryBlock,
    }
}

#[cfg(target_os = "linux")]
fn mapped_len(len: usize) -> Option<usize> {
    if len == 0 || len % 4096 != 0 {
        return None;
    }
    len.checked_add(META + ALIGN - 1).map(|n| n & !(ALIGN - 1))
}

/// Charge the pool for the owned OS extent, including rounded tails. Other
/// targets retain the allocator backend and its exact requested length.
pub(super) fn backing_len(len: usize) -> usize {
    #[cfg(target_os = "linux")]
    {
        mapped_len(len).expect("invalid region extent")
    }
    #[cfg(not(target_os = "linux"))]
    {
        extent_len(len)
    }
}

/// Complete payload units are dense backing in every generation, including
/// refilled nursery blocks. Sub-unit extents and partial tails stay on base
/// pages. Advice precedes writes; neither prefault nor collapse.
pub(super) unsafe fn advise(data: *mut u8, len: usize, kind: Kind) {
    #[cfg(target_os = "linux")]
    {
        let mapped = mapped_len(len).expect("invalid region extent");
        let _ = kind;
        // Units are counted from the extent base, metadata included.
        let base = data.sub(META);
        let dense = (len + META) / ALIGN * ALIGN;
        if dense != 0 {
            advise_thp(base.cast(), dense, libc::MADV_HUGEPAGE);
        }
        if dense < mapped {
            advise_thp(
                base.add(dense).cast(),
                mapped - dense,
                libc::MADV_NOHUGEPAGE,
            );
        }
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (data, len, kind);
}

/// THP advice is a hint: kernels built without CONFIG_TRANSPARENT_HUGEPAGE
/// reject it with EINVAL and the mapping stays usable (#12863). Any other
/// failure still means a bad range.
#[cfg(target_os = "linux")]
unsafe fn advise_thp(data: *mut libc::c_void, len: usize, advice: libc::c_int) {
    if libc::madvise(data, len, advice) != 0 {
        let err = std::io::Error::last_os_error();
        assert_eq!(
            err.raw_os_error(),
            Some(libc::EINVAL),
            "madvise failed: {err}"
        );
    }
}

/// Fresh private anonymous backing, or null on refusal. This entry never
/// collects. The existing caller owns emergency reclaim outside arena borrows.
///
/// A GC block owns whole metadata pages: its start and its end are multiples of
/// `GENERATION_PAGE_SIZE`, on every target and for every [`Kind`]. The page is
/// the unit of old-gen metadata (live, dead and pinned bytes, the object index,
/// dirty slots) and the block is the unit of release, so each page belongs to
/// exactly one block and a page's base address finds it (old-page defrag and
/// idle compaction select by it). Blocks change generation and keep their
/// backing, so the rule covers every kind, not only large regions.
#[inline(always)]
pub(super) unsafe fn map(kind: Kind, len: usize) -> *mut u8 {
    let data = map_extent(kind, len);
    debug_assert!(
        data.is_null() || (data as usize | len).is_multiple_of(super::GENERATION_PAGE_SIZE),
        "a GC block owns whole metadata pages: {data:p} + {len:#x}"
    );
    data
}

#[inline(always)]
unsafe fn map_extent(kind: Kind, len: usize) -> *mut u8 {
    #[cfg(target_os = "linux")]
    {
        let Some(mapped) = mapped_len(len) else {
            return std::ptr::null_mut();
        };
        crate::gc::purge_allocator_on_region_growth();
        // The reservation publishes and returns the usable start.
        let data = reservation::map(kind, mapped);
        if !data.is_null() {
            advise(data, len, kind);
        }
        data
    }
    #[cfg(not(target_os = "linux"))]
    {
        // Every backend returns an `ALIGN`-aligned extent: the in-band
        // metadata sits at its start and the usable bytes follow ([`META`]).
        let _ = kind;
        if len == 0 || len > isize::MAX as usize - META - ALIGN {
            return std::ptr::null_mut();
        }
        let extent = extent_len(len);
        #[cfg(any(target_vendor = "apple", windows))]
        crate::gc::purge_allocator_on_region_growth();
        #[cfg(target_vendor = "apple")]
        let base = apple::map(extent);
        #[cfg(windows)]
        let base = windows::map(extent);
        #[cfg(not(any(target_vendor = "apple", windows)))]
        let base = std::alloc::alloc(std::alloc::Layout::from_size_align(extent, ALIGN).unwrap());
        if base.is_null() {
            return base;
        }
        debug_assert_eq!(base as usize % ALIGN, 0);
        // A fresh OS mapping reads as zero, so its in-band metadata (mark
        // bits, mark-start offset, facts) starts clear. The allocator fallback
        // hands back reused heap memory: clear the metadata so stale bytes
        // never read as marks (a marked header is never traced).
        #[cfg(not(any(target_vendor = "apple", windows)))]
        std::ptr::write_bytes(base, 0, META);
        let data = base.add(META);
        register(data, len);
        data
    }
}

/// Release the pages of an empty owned region and return the bytes the
/// kernel accepted. They must pass through [`reuse`] before the next write
/// (Apple) or before the next access of any kind (Windows, where decommitted
/// pages fault).
#[cfg(target_vendor = "apple")]
pub(super) unsafe fn release(data: *mut u8, len: usize) -> usize {
    // The in-band metadata goes too: whoever reuses the block clears it.
    if apple::release(data.sub(META), len + META) {
        len + META
    } else {
        0
    }
}

/// `data` starts a live region of `len` bytes that holds no live object.
#[cfg(windows)]
pub(super) unsafe fn release(data: *mut u8, len: usize) -> usize {
    use std::sync::atomic::Ordering;
    let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
    let extent = regions
        .get(&(data as usize))
        .expect("releasing an unowned arena backing");
    let base = data.sub(META);
    let owned = extent.end - base as usize;
    debug_assert_eq!(owned, extent_len(len));
    // Mark first: `contains` stops admitting the range before its pages fault.
    extent.released.store(true, Ordering::SeqCst);
    if windows::release(base, owned) {
        owned
    } else {
        // Still committed; the next `reuse` commits a committed range, a no-op.
        0
    }
}

/// Reactivate released pages before they are handed out again.
#[inline]
pub(super) unsafe fn reuse(data: *mut u8, len: usize) {
    #[cfg(target_vendor = "apple")]
    apple::reuse(data.sub(META), len + META);
    #[cfg(windows)]
    {
        use std::sync::atomic::Ordering;
        let _ = len;
        let regions = REGIONS.read().unwrap_or_else(|e| e.into_inner());
        let extent = regions
            .get(&(data as usize))
            .expect("reusing an unowned arena backing");
        if extent.released.load(Ordering::SeqCst) {
            let base = data.sub(META);
            windows::reuse(base, extent.end - base as usize);
            extent.released.store(false, Ordering::SeqCst);
        }
    }
    #[cfg(not(any(target_vendor = "apple", windows)))]
    let _ = (data, len);
}

#[cfg(not(target_os = "linux"))]
fn register(data: *mut u8, len: usize) {
    // Keyed by the usable start; the metadata before it is not GC memory.
    let start = data as usize;
    REGIONS.write().unwrap_or_else(|e| e.into_inner()).insert(
        start,
        BackingExtent {
            end: start - META + extent_len(len),
            #[cfg(windows)]
            released: std::sync::atomic::AtomicBool::new(false),
        },
    );
}

/// Physical destruction, used by pool overflow, pool drain and TLS teardown.
/// Callers remove page metadata and external owners before destruction.
pub(super) unsafe fn unmap(data: *mut u8, len: usize) {
    #[cfg(not(target_os = "linux"))]
    let extent = REGIONS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&(data as usize))
        .expect("retiring an unowned arena backing");
    #[cfg(not(target_os = "linux"))]
    let base = data.sub(META);
    #[cfg(not(target_os = "linux"))]
    debug_assert_eq!(extent.end - base as usize, extent_len(len));
    #[cfg(target_os = "linux")]
    reservation::unmap(data, mapped_len(len).expect("invalid extent"));
    #[cfg(target_vendor = "apple")]
    apple::unmap(base, extent.end - base as usize);
    // Releasing the reservation frees committed and decommitted pages alike.
    #[cfg(windows)]
    windows::unmap(base);
    #[cfg(not(any(target_os = "linux", target_vendor = "apple", windows)))]
    std::alloc::dealloc(
        base,
        std::alloc::Layout::from_size_align(extent.end - base as usize, ALIGN).unwrap(),
    );
}

/// Matching backing for fixtures that seed the real region pool.
#[cfg(test)]
pub(crate) unsafe fn new_test_block_backing(size: usize) -> *mut u8 {
    map(Kind::NurseryBlock, size)
}

#[cfg(test)]
pub(crate) unsafe fn release_test_block_backing(data: *mut u8, size: usize) {
    unmap(data, size)
}

#[cfg(all(test, target_vendor = "apple"))]
#[path = "region/apple_tests.rs"]
pub(super) mod apple_tests;

/// Every target, every kind: the backing `map` returns starts and ends on a
/// metadata page boundary (see [`map`]).
#[cfg(test)]
mod page_alignment_tests {
    use super::*;

    #[test]
    fn every_block_kind_owns_whole_metadata_pages() {
        let page = super::super::GENERATION_PAGE_SIZE;
        for kind in [
            Kind::NurseryBlock,
            Kind::OldBlock,
            Kind::CollectingHolder,
            Kind::LargeObject,
        ] {
            for len in [super::super::BLOCK_SIZE, 2 * super::super::BLOCK_SIZE] {
                unsafe {
                    let data = map(kind, len);
                    assert!(!data.is_null(), "{kind:?} backing of {len:#x}");
                    let start = data as usize;
                    unmap(data, len);
                    assert_eq!(start % page, 0, "{kind:?} block start {start:#x}");
                    assert_eq!((start + len) % page, 0, "{kind:?} block end");
                }
            }
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    fn flags_for(data: *mut u8) -> String {
        let smaps = std::fs::read_to_string("/proc/self/smaps").unwrap();
        let mut found = false;
        for line in smaps.lines() {
            if let Some(range) = line.split_whitespace().next().filter(|v| v.contains('-')) {
                let (start, end) = range.split_once('-').unwrap();
                if let (Ok(start), Ok(end)) = (
                    usize::from_str_radix(start, 16),
                    usize::from_str_radix(end, 16),
                ) {
                    found = (start..end).contains(&(data as usize));
                }
            }
            if found && line.starts_with("VmFlags:") {
                return line.to_owned();
            }
        }
        panic!("region missing from smaps");
    }

    #[test]
    fn aligned_os_backing_has_whole_unit_thp_and_releases_pages() {
        // After `unmap`, the registry must no longer contain the range. The
        // kernel hands a just-unmapped range to the very next `mmap` in the
        // process, and every concurrently running GC test maps through this
        // same registry, so in a shared process the range can be legitimately
        // re-registered between the `unmap` and the check: only an
        // exclusively owned process can assert it.
        let Some(_isolated) = crate::test_support::isolated_process_guard() else {
            return;
        };
        unsafe {
            for kind in [Kind::NurseryBlock, Kind::OldBlock, Kind::LargeObject] {
                // Two whole units, the in-band metadata included.
                let usable = map(kind, 2 * ALIGN - META);
                assert!(!usable.is_null());
                assert_eq!(usable as usize & (ALIGN - 1), META);
                let data = usable.sub(META);
                let flags = flags_for(data);
                let expected = "hg";
                assert!(flags.split_whitespace().any(|v| v == expected), "{flags}");
                std::ptr::write_bytes(data, 0xa5, 2 * ALIGN);
                let mut resident = vec![0u8; 2 * ALIGN / 4096];
                assert_eq!(
                    libc::mincore(data.cast(), 2 * ALIGN, resident.as_mut_ptr()),
                    0
                );
                assert!(resident.iter().all(|v| v & 1 == 1));
                assert_eq!(
                    libc::madvise(data.cast(), 2 * ALIGN, libc::MADV_DONTNEED),
                    0
                );
                assert_eq!(
                    libc::mincore(data.cast(), 2 * ALIGN, resident.as_mut_ptr()),
                    0
                );
                assert!(resident.iter().all(|v| v & 1 == 0));
                *data = 42;
                assert_eq!(*data, 42);
                unmap(usable, 2 * ALIGN - META);
                assert!(!contains(usable as usize, 4096));
                assert_eq!(libc::mincore(data.cast(), 4096, resident.as_mut_ptr()), 0);
                assert_eq!(resident[0] & 1, 0);
            }
        }
    }

    #[test]
    fn reused_whole_region_keeps_dense_advice_in_nursery() {
        unsafe {
            let data = map(Kind::OldBlock, ALIGN);
            advise(data, ALIGN, Kind::NurseryBlock);
            assert!(flags_for(data).split_whitespace().any(|v| v == "hg"));
            unmap(data, ALIGN);
        }
    }

    #[test]
    fn invalid_extents_are_refused_without_collection() {
        unsafe {
            assert!(map(Kind::NurseryBlock, 0).is_null());
            assert!(map(Kind::NurseryBlock, ALIGN - 1).is_null());
            assert!(map(Kind::NurseryBlock, usize::MAX & !(ALIGN - 1)).is_null());
        }
    }

    #[test]
    fn dense_nursery_advice_survives_speculative_and_committed_promotion() {
        crate::arena::tests::run_with_fresh_arenas(|| {
            let user = crate::arena::arena_alloc_gc(24, 8, crate::gc::GC_TYPE_STRING);
            let base = (user as usize & !(ALIGN - 1)) as *mut u8;
            assert!(flags_for(base).split_whitespace().any(|v| v == "hg"));
            let speculative = crate::arena::retag_young_for_in_place_promotion(true);
            assert!(
                !speculative.is_empty(),
                "LIVE SUBJECT: retagged nursery block"
            );
            assert!(flags_for(base).split_whitespace().any(|v| v == "hg"));
            crate::arena::undo_in_place_promotion_retag(&speculative);
            assert!(flags_for(base).split_whitespace().any(|v| v == "hg"));
            let promotion = crate::arena::retag_young_for_in_place_promotion(false);
            let stats = crate::arena::finish_in_place_promotion(
                promotion,
                crate::arena::PromotionLiveness::AssumeAllLive,
            );
            assert!(stats.objects > 0);
            assert!(crate::arena::pointer_in_old_gen(user as usize));
            assert!(flags_for(base).split_whitespace().any(|v| v == "hg"));
        });
    }

    #[test]
    fn mature_complete_units_keep_partial_tails_on_base_pages() {
        unsafe {
            let len = ALIGN + 4096;
            let data = map(Kind::LargeObject, len);
            assert!(!data.is_null());
            assert!(flags_for(data).split_whitespace().any(|v| v == "hg"));
            assert!(
                flags_for(data.add(ALIGN))
                    .split_whitespace()
                    .any(|v| v == "nh")
            );
            unmap(data, len);
        }
    }

    #[test]
    fn nursery_whole_units_are_huge_but_small_extents_and_tails_are_not() {
        unsafe {
            for len in [
                4096,
                ALIGN - META - 4096,
                ALIGN - META,
                ALIGN - META + 4096,
                2 * ALIGN - META + 4096,
            ] {
                let usable = map(Kind::NurseryBlock, len);
                assert!(!usable.is_null(), "LIVE SUBJECT: mapped nursery backing");
                // Units and offsets count from the extent base.
                let data = usable.sub(META);
                let dense = (len + META) / ALIGN * ALIGN;
                for offset in (0..backing_len(len)).step_by(4096) {
                    // The kernel's VMA advice is the subject, independently of
                    // whether THP allocation succeeds on this machine.
                    let flags = flags_for(data.add(offset));
                    let expected = if offset < dense { "hg" } else { "nh" };
                    assert!(
                        flags.split_whitespace().any(|v| v == expected),
                        "len={len} offset={offset} expected={expected}: {flags}"
                    );
                }
                unmap(usable, len);
            }
        }
    }

    fn page() -> *mut libc::c_void {
        let page = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                4096,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(page, libc::MAP_FAILED);
        page
    }

    #[test]
    fn thp_advice_tolerates_einval() {
        // An unaligned start is EINVAL on every kernel, the same errno a
        // kernel without THP returns for the advice itself.
        let page = page();
        unsafe {
            advise_thp(page.cast::<u8>().add(1).cast(), 1, libc::MADV_HUGEPAGE);
            advise_thp(page.cast::<u8>().add(1).cast(), 1, libc::MADV_NOHUGEPAGE);
            libc::munmap(page, 4096);
        }
    }

    #[test]
    #[should_panic(expected = "madvise failed")]
    fn thp_advice_still_rejects_an_unmapped_range() {
        let page = page();
        unsafe {
            libc::munmap(page, 4096);
            // MADV_NORMAL keeps this ENOMEM on kernels without THP too.
            advise_thp(page, 4096, libc::MADV_NORMAL);
        }
    }
}

#[cfg(all(test, windows))]
#[path = "region/windows_tests.rs"]
pub(super) mod windows_tests;

#[cfg(all(test, not(any(target_os = "linux", target_vendor = "apple"))))]
mod allocator_layout_tests {
    use super::*;

    #[test]
    fn large_extent_owns_whole_pages_and_keeps_its_deallocation_layout() {
        unsafe {
            let len = 9 * super::super::GENERATION_PAGE_SIZE;
            let data = map(Kind::LargeObject, len);
            assert!(!data.is_null());
            assert_eq!(data as usize % super::super::GENERATION_PAGE_SIZE, 0);
            super::super::page_meta::register_block_with_kind(
                data as usize,
                len,
                HeapGeneration::Nursery,
                super::super::HeapSpace::NurseryEden,
                std::ptr::null_mut(),
                Kind::LargeObject,
            );
            super::super::unregister_block_generation(data as usize, len);
            // Canonical generation facts can disappear before pooled backing
            // is destroyed. Its original allocator layout is still owned.
            assert!(contains(data as usize, len));
            unmap(data, len);
            assert!(!contains(data as usize, len));
        }
    }
}
