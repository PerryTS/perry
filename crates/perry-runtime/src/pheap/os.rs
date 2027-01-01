//! The page heap's one OS layer: every call that asks the system for address
//! space, memory, protection, its page size or the thread's stack bounds.
//! `arena/region/reservation.rs` (address space), `pheap/region.rs` (return),
//! `pheap/poison.rs` (protect) and `pheap/scan.rs` (stack bound) call it and
//! name no OS function themselves.
//!
//! The heap's own page (`classes::PAGE`) is a heap constant. The OS page is
//! a run-time value ([`page`]): 4 KiB, 16 KiB (Apple arm64, some arm64 Linux
//! and Android) or 64 KiB. Address space moves in whole regions, which are a
//! multiple of every OS page and of Windows' allocation granularity.
//! [`discard`] and [`protect`] take any heap range and act on the OS pages
//! that lie wholly inside it ([`whole_pages`]): an OS page that also holds
//! bytes outside the range is left as it is.
//!
//! wasm has no address space to reserve and none to give back: the linear
//! memory grows at its end and never shrinks. There [`grow`] stands in for
//! [`reserve`] and the first [`commit`] of a range; [`decommit`] and
//! [`discard`] hand pages to the host only when it offers to take them
//! (`wasm_discard`), and nothing can be made inaccessible ([`PROTECTS`]).

use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

static OS_PAGE: AtomicUsize = AtomicUsize::new(0);

/// The OS page size in bytes, read once per process.
///
/// `PHEAP_OS_PAGE=<bytes>` (unit tests only): this layer rounds as if the OS page
/// had that size (a power of two, not below the real one), so the paths of a
/// 16 KiB system run on a 4 KiB one. Nothing else changes.
#[inline]
pub fn page() -> usize {
    match OS_PAGE.load(Relaxed) {
        0 => read_page(),
        page => page,
    }
}

#[cold]
#[inline(never)]
fn read_page() -> usize {
    let real = sys::page_size();
    #[cfg(not(test))]
    let page = real;
    #[cfg(test)]
    let page = match std::env::var("PHEAP_OS_PAGE") {
        Ok(word) => match word.parse::<usize>() {
            Ok(page) if page.is_power_of_two() && page >= real => page,
            _ => {
                eprintln!(
                    "[pheap] FATAL: PHEAP_OS_PAGE={word}: not a power of two at or above the OS page ({real})"
                );
                std::process::abort();
            }
        },
        Err(_) => real,
    };
    assert!(
        page.is_power_of_two() && page <= super::region::REGION,
        "pheap: OS page of {page} bytes"
    );
    OS_PAGE.store(page, Relaxed);
    page
}

/// The OS pages wholly inside `[a, a + len)`: `(start, bytes)`, `bytes` 0
/// when the range holds none.
#[inline]
pub fn whole_pages(a: usize, len: usize) -> (usize, usize) {
    whole(a, len, page())
}

/// The multiples of `page` (a power of two) wholly inside `[a, a + len)`.
#[inline]
fn whole(a: usize, len: usize, page: usize) -> (usize, usize) {
    let mask = page - 1;
    let start = (a + mask) & !mask;
    let end = (a + len) & !mask;
    (start, end.saturating_sub(start))
}

#[cfg(not(target_family = "wasm"))]
/// Reserve `len` bytes of inaccessible address space that start on a multiple
/// of `align` (both multiples of a region). 0 when the system refuses.
pub unsafe fn reserve(len: usize, align: usize) -> usize {
    unsafe { sys::reserve(len, align) }
}

#[cfg(not(target_family = "wasm"))]
/// Give a reservation of [`reserve`] back, whole (`a`, `len` as reserved).
pub unsafe fn unreserve(a: usize, len: usize) {
    unsafe { sys::unreserve(a, len) }
}

/// Extend the linear memory by `len` zeroed bytes that start on a multiple of
/// `align` (a power of two, at least a wasm page). Its start, or 0 when the
/// host refuses or the range would reach the last region of the address space
/// (`start + len` then always fits a `usize`). Other code grows the same
/// memory (malloc), so the end need not be aligned; the pages skipped are
/// never touched and stay unbacked where the host maps on demand.
#[cfg(target_family = "wasm")]
pub unsafe fn grow(len: usize, align: usize) -> usize {
    sys::grow(len, align)
}

/// Make whole regions of a reservation readable and writable, reading zero.
/// False when the system refuses (the range is then no longer usable until
/// [`decommit`] has put it back).
pub unsafe fn commit(a: usize, len: usize) -> bool {
    unsafe { sys::commit(a, len, false) }
}

#[cfg(not(target_family = "wasm"))]
/// [`commit`] for memory most of which is never written (the reservation's
/// descriptors): where the system can leave untouched pages out of its
/// accounting (Linux `MAP_NORESERVE`) it does.
pub unsafe fn commit_sparse(a: usize, len: usize) -> bool {
    unsafe { sys::commit(a, len, true) }
}

/// Whole regions back to inaccessible reserved address space; their memory
/// goes back to the system. False when the system refuses.
pub unsafe fn decommit(a: usize, len: usize) -> bool {
    unsafe { sys::decommit(a, len) }
}

/// Return the memory of the OS pages wholly inside `[a, a + len)`; the range
/// stays readable and writable and its contents are undefined afterwards
/// (zero on Linux). Returns the bytes handed to the system.
pub unsafe fn discard(a: usize, len: usize) -> usize {
    let (start, bytes) = whole_pages(a, len);
    if !RETURNS || bytes == 0 {
        return 0;
    }
    unsafe { sys::discard(start, bytes) };
    bytes
}

/// Can [`discard`] give memory back at all? Not on wasm without the
/// `wasm-discard` allocator (freed pages stay with the heap and are reused).
pub const RETURNS: bool = cfg!(any(not(target_family = "wasm"), wasm_discard));

/// Can [`protect`] make a page inaccessible? Not on wasm: the poison detector
/// overwrites there instead.
pub const PROTECTS: bool = cfg!(not(target_family = "wasm"));

/// Does a range handed to [`discard`] have to pass [`reuse`] before it is
/// written again?
pub const REUSE_HOOK: bool = cfg!(target_vendor = "apple");

/// The range of an earlier [`discard`] is about to be used again.
pub unsafe fn reuse(a: usize, len: usize) {
    let (start, bytes) = whole_pages(a, len);
    if bytes != 0 {
        unsafe { sys::reuse(start, bytes) };
    }
}

/// Return the memory of the OS pages wholly inside `[a, a + len)` and make
/// them inaccessible (the poison detector). Returns the bytes protected: 0
/// where the system cannot ([`PROTECTS`]).
pub unsafe fn protect(a: usize, len: usize) -> std::io::Result<usize> {
    if !PROTECTS {
        return Ok(0);
    }
    let (start, bytes) = whole_pages(a, len);
    if bytes != 0 && !unsafe { sys::protect(start, bytes) } {
        return Err(std::io::Error::last_os_error());
    }
    Ok(bytes)
}

/// Unit tests: unmap a range of the reservation behind its back (a kernel
/// that drops the old mapping before a failed commit).
#[cfg(test)]
pub unsafe fn test_drop(a: usize, len: usize) {
    unsafe { sys::test_drop(a, len) }
}

#[cfg(not(target_family = "wasm"))]
/// The limit on this process's address space, if the system has one
/// (`RLIMIT_AS`; an unlimited one answers the system's "infinity" value).
pub fn address_limit() -> Option<u64> {
    sys::address_limit()
}

#[cfg(not(target_family = "wasm"))]
/// The most memory the system could ever back for this process: no bound
/// where the system pages out or over-commits (Linux, macOS); physical
/// memory where it does neither (iOS family, Android, OpenHarmony); the
/// commit limit on Windows. The reservation is never larger.
pub fn backing_limit() -> usize {
    sys::backing_limit()
}

/// `(low, top)` of the calling thread's stack: every live frame lies in
/// `[low, top)`. `(0, 0)` when the system does not answer.
pub fn stack_bounds() -> (usize, usize) {
    sys::stack_bounds()
}

#[cfg(unix)]
mod sys {
    use libc::{
        MAP_ANONYMOUS, MAP_FAILED, MAP_FIXED, MAP_NORESERVE, MAP_PRIVATE, PROT_NONE, PROT_READ,
        PROT_WRITE,
    };

    /// The descriptor argument of an anonymous mapping. Apple kernels read a
    /// VM tag from its high byte (VM_MEMORY_APPLICATION_SPECIFIC_2, as the
    /// block backend `arena/region/apple.rs`).
    #[cfg(target_vendor = "apple")]
    const ANON_FD: libc::c_int = 241 << 24;
    #[cfg(not(target_vendor = "apple"))]
    const ANON_FD: libc::c_int = -1;

    pub fn page_size() -> usize {
        unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize }
    }

    /// The maximum protection is none as well: XNU cuts an anonymous mapping
    /// that could ever be accessed into entries of 128 MB, 8192 of them and 7 M
    /// instructions for 1 TB. [`commit`] and [`decommit`] map over the range,
    /// so nothing raises the protection of the reservation itself.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn reserve(len: usize, align: usize) -> usize {
        use mach2::{vm_inherit::VM_INHERIT_COPY, vm_prot::VM_PROT_NONE};
        let mut address = 0;
        let result = unsafe {
            mach2::vm::mach_vm_map(
                mach2::traps::mach_task_self(),
                &mut address,
                len as u64,
                align as u64 - 1,
                mach2::vm_statistics::VM_FLAGS_ANYWHERE | ANON_FD,
                0,
                0,
                0,
                VM_PROT_NONE,
                VM_PROT_NONE,
                VM_INHERIT_COPY,
            )
        };
        if result == mach2::kern_return::KERN_SUCCESS {
            address as usize
        } else {
            0
        }
    }

    #[cfg(not(target_vendor = "apple"))]
    pub unsafe fn reserve(len: usize, align: usize) -> usize {
        unsafe {
            let raw = libc::mmap(
                std::ptr::null_mut(),
                len + align,
                PROT_NONE,
                MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE,
                ANON_FD,
                0,
            );
            if raw == MAP_FAILED {
                return 0;
            }
            let address = raw as usize;
            let aligned = (address + align - 1) & !(align - 1);
            let before = aligned - address;
            if before != 0 {
                assert_eq!(libc::munmap(raw, before), 0);
            }
            let after = align - before;
            if after != 0 {
                assert_eq!(libc::munmap((aligned + len) as *mut _, after), 0);
            }
            aligned
        }
    }

    pub unsafe fn unreserve(a: usize, len: usize) {
        unsafe { assert_eq!(libc::munmap(a as *mut _, len), 0) };
    }

    pub unsafe fn commit(a: usize, len: usize, sparse: bool) -> bool {
        let sparse = if sparse { MAP_NORESERVE } else { 0 };
        unsafe {
            libc::mmap(
                a as *mut _,
                len,
                PROT_READ | PROT_WRITE,
                MAP_FIXED | MAP_PRIVATE | MAP_ANONYMOUS | sparse,
                ANON_FD,
                0,
            ) != MAP_FAILED
        }
    }

    pub unsafe fn decommit(a: usize, len: usize) -> bool {
        unsafe {
            libc::mmap(
                a as *mut _,
                len,
                PROT_NONE,
                MAP_FIXED | MAP_PRIVATE | MAP_ANONYMOUS | MAP_NORESERVE,
                ANON_FD,
                0,
            ) == a as *mut _
        }
    }

    /// The result is not read: a refusal leaves the pages resident, which is
    /// the state before the call.
    #[cfg(not(target_vendor = "apple"))]
    pub unsafe fn discard(a: usize, len: usize) {
        unsafe { libc::madvise(a as *mut _, len, libc::MADV_DONTNEED) };
    }

    /// `MADV_FREE_REUSABLE` takes the pages out of the footprint at once
    /// (`MADV_DONTNEED` does not on XNU); [`reuse`] puts them back.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn discard(a: usize, len: usize) {
        unsafe { libc::madvise(a as *mut _, len, libc::MADV_FREE_REUSABLE) };
    }

    #[cfg(not(target_vendor = "apple"))]
    #[inline(always)]
    pub unsafe fn reuse(_a: usize, _len: usize) {}

    #[cfg(target_vendor = "apple")]
    pub unsafe fn reuse(a: usize, len: usize) {
        unsafe { libc::madvise(a as *mut _, len, libc::MADV_FREE_REUSE) };
    }

    pub unsafe fn protect(a: usize, len: usize) -> bool {
        unsafe {
            libc::madvise(a as *mut _, len, libc::MADV_DONTNEED);
            libc::mprotect(a as *mut _, len, PROT_NONE) == 0
        }
    }

    #[cfg(test)]
    pub unsafe fn test_drop(a: usize, len: usize) {
        unsafe { libc::munmap(a as *mut _, len) };
    }

    pub fn address_limit() -> Option<u64> {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        (unsafe { libc::getrlimit(libc::RLIMIT_AS, &mut limit) } == 0)
            .then_some(limit.rlim_cur as u64)
    }

    #[cfg(any(
        target_os = "macos",
        all(target_os = "linux", not(target_env = "ohos"))
    ))]
    pub fn backing_limit() -> usize {
        usize::MAX
    }

    /// Physical memory (`hw.memsize`).
    #[cfg(all(target_vendor = "apple", not(target_os = "macos")))]
    pub fn backing_limit() -> usize {
        let mut bytes = 0u64;
        let mut len = core::mem::size_of::<u64>();
        let rc = unsafe {
            libc::sysctlbyname(
                c"hw.memsize".as_ptr(),
                (&raw mut bytes).cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc == 0 && bytes != 0 {
            usize::try_from(bytes).unwrap_or(usize::MAX)
        } else {
            usize::MAX
        }
    }

    /// Physical memory (`_SC_PHYS_PAGES` real pages).
    #[cfg(any(target_os = "android", target_env = "ohos"))]
    pub fn backing_limit() -> usize {
        let pages = unsafe { libc::sysconf(libc::_SC_PHYS_PAGES) };
        if pages <= 0 {
            usize::MAX
        } else {
            (pages as usize).saturating_mul(page_size())
        }
    }

    /// The per-thread slot of `native_stack` (the main thread's bound comes
    /// from the kernel's own layout there, every other thread's from
    /// `pthread_getattr_np`; bionic and OpenHarmony: `pthread_getattr_np`).
    #[cfg(any(target_os = "linux", target_os = "android"))]
    pub fn stack_bounds() -> (usize, usize) {
        match crate::native_stack::stack_bounds() {
            Some((low, size)) => low.checked_add(size).map_or((0, 0), |top| (low, top)),
            None => (0, 0),
        }
    }

    /// Valid for the main thread, pthreads and dispatch worker threads; reads
    /// the thread's own record, no system call.
    #[cfg(target_vendor = "apple")]
    pub fn stack_bounds() -> (usize, usize) {
        let (top, size) = unsafe {
            let me = libc::pthread_self();
            (
                libc::pthread_get_stackaddr_np(me) as usize,
                libc::pthread_get_stacksize_np(me),
            )
        };
        if top != 0 && size != 0 && top > size {
            (top - size, top)
        } else {
            (0, 0)
        }
    }
}

#[cfg(windows)]
mod sys {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, MEM_RESET, MEMORY_BASIC_INFORMATION,
        PAGE_NOACCESS, PAGE_READWRITE, VirtualAlloc, VirtualFree, VirtualProtect, VirtualQuery,
        VirtualUnlock,
    };
    use windows_sys::Win32::System::SystemInformation::{
        GetSystemInfo, GlobalMemoryStatusEx, MEMORYSTATUSEX, SYSTEM_INFO,
    };

    pub fn page_size() -> usize {
        unsafe {
            let mut info: SYSTEM_INFO = core::mem::zeroed();
            GetSystemInfo(&mut info);
            info.dwPageSize as usize
        }
    }

    /// A reservation cannot be trimmed: it is kept whole and the aligned part
    /// inside it is used ([`unreserve`] finds the whole from any address).
    pub unsafe fn reserve(len: usize, align: usize) -> usize {
        let raw =
            unsafe { VirtualAlloc(std::ptr::null(), len + align, MEM_RESERVE, PAGE_NOACCESS) };
        if raw.is_null() {
            return 0;
        }
        (raw as usize + align - 1) & !(align - 1)
    }

    pub unsafe fn unreserve(a: usize, _len: usize) {
        unsafe {
            let mut info: MEMORY_BASIC_INFORMATION = core::mem::zeroed();
            let got = VirtualQuery(
                a as *const _,
                &mut info,
                core::mem::size_of::<MEMORY_BASIC_INFORMATION>(),
            );
            assert_ne!(got, 0, "pheap: VirtualQuery of the reservation failed");
            assert_ne!(
                VirtualFree(info.AllocationBase, 0, MEM_RELEASE),
                0,
                "pheap: release of the reservation failed"
            );
        }
    }

    /// Committed pages count against the commit limit whether touched or not;
    /// a refusal leaves the range reserved.
    pub unsafe fn commit(a: usize, len: usize, _sparse: bool) -> bool {
        unsafe { !VirtualAlloc(a as *const _, len, MEM_COMMIT, PAGE_READWRITE).is_null() }
    }

    pub unsafe fn decommit(a: usize, len: usize) -> bool {
        unsafe { VirtualFree(a as *mut _, len, MEM_DECOMMIT) != 0 }
    }

    /// The pages stay committed and readable (a helper thread may read them
    /// while this runs; decommitted pages fault on read), the commit charge
    /// stays until the region is decommitted by a full collection.
    /// `MEM_RESET` gives up the contents and leaves the pages in the working
    /// set. `VirtualUnlock` takes pages that are not locked out of it and
    /// reports `ERROR_NOT_LOCKED`; the runtime locks none, and a later access
    /// faults the page in again.
    pub unsafe fn discard(a: usize, len: usize) {
        unsafe {
            VirtualAlloc(a as *const _, len, MEM_RESET, PAGE_READWRITE);
            VirtualUnlock(a as *const _, len);
        }
    }

    #[inline(always)]
    pub unsafe fn reuse(_a: usize, _len: usize) {}

    pub unsafe fn protect(a: usize, len: usize) -> bool {
        unsafe {
            VirtualAlloc(a as *const _, len, MEM_RESET, PAGE_READWRITE);
            let mut old = 0u32;
            VirtualProtect(a as *const _, len, PAGE_NOACCESS, &mut old) != 0
        }
    }

    /// A failed commit leaves a Windows reservation whole: nothing to model.
    #[cfg(test)]
    pub unsafe fn test_drop(_a: usize, _len: usize) {}

    pub fn address_limit() -> Option<u64> {
        None
    }

    /// The commit limit (`ullTotalPageFile`: physical memory plus page files).
    pub fn backing_limit() -> usize {
        unsafe {
            let mut status: MEMORYSTATUSEX = core::mem::zeroed();
            status.dwLength = core::mem::size_of::<MEMORYSTATUSEX>() as u32;
            if GlobalMemoryStatusEx(&mut status) != 0 && status.ullTotalPageFile != 0 {
                usize::try_from(status.ullTotalPageFile).unwrap_or(usize::MAX)
            } else {
                usize::MAX
            }
        }
    }

    /// TEB `StackLimit` and `StackBase` (the words after the exception list),
    /// read from the TEB as `gc/roots/stack_bottom.rs` does: the same values
    /// on every Windows version the runtime supports, where
    /// `GetCurrentThreadStackLimits` needs Windows 8. `StackLimit` is the
    /// lowest committed stack address, at or below every live frame.
    pub fn stack_bounds() -> (usize, usize) {
        const WORD: usize = core::mem::size_of::<usize>();
        let teb: usize;
        #[cfg(target_arch = "x86_64")]
        unsafe {
            // NT_TIB.Self.
            core::arch::asm!("mov {out}, gs:[0x30]", out = out(reg) teb, options(nostack, preserves_flags, readonly));
        }
        #[cfg(target_arch = "aarch64")]
        unsafe {
            core::arch::asm!("mov {out}, x18", out = out(reg) teb, options(nostack, preserves_flags, nomem));
        }
        unsafe {
            (
                *((teb + 2 * WORD) as *const usize),
                *((teb + WORD) as *const usize),
            )
        }
    }
}

/// wasm32 (preview 1 and 2; `--target web-runtime` runs the preview 1 archive).
#[cfg(target_family = "wasm")]
mod sys {
    use core::arch::wasm32::{memory_grow, memory_size};

    const WASM_PAGE: usize = 1 << 16;

    pub fn page_size() -> usize {
        WASM_PAGE
    }

    pub fn grow(len: usize, align: usize) -> usize {
        const TOP: usize = usize::MAX & !(crate::pheap::REGION_BYTES - 1);
        debug_assert!(align.is_power_of_two() && align >= WASM_PAGE);
        let pages = memory_size(0);
        let range = pages.checked_mul(WASM_PAGE).and_then(|end| {
            let start = end.checked_next_multiple_of(align)?;
            Some((start, start.checked_add(len).filter(|&last| last <= TOP)?))
        });
        let Some((start, last)) = range else {
            return 0;
        };
        let before = memory_grow(0, last.div_ceil(WASM_PAGE) - pages);
        if before == usize::MAX {
            return 0;
        }
        assert_eq!(before, pages, "pheap: the linear memory grew under a grow");
        start
    }

    /// A range the memory already has (an earlier tenant wrote it).
    pub unsafe fn commit(a: usize, len: usize, _sparse: bool) -> bool {
        unsafe { core::ptr::write_bytes(a as *mut u8, 0, len) };
        true
    }

    /// The range stays the heap's; its pages go to the host if it takes them.
    pub unsafe fn decommit(a: usize, len: usize) -> bool {
        unsafe { discard(a, len) };
        true
    }

    #[cfg(wasm_discard)]
    pub unsafe fn discard(a: usize, len: usize) {
        use crate::wasm_discard::{Source, discard_interior};
        unsafe { discard_interior(a as *mut u8, len, Source::Pool) };
    }

    #[cfg(not(wasm_discard))]
    pub unsafe fn discard(_a: usize, _len: usize) {}

    #[inline(always)]
    pub unsafe fn reuse(_a: usize, _len: usize) {}

    pub unsafe fn protect(_a: usize, _len: usize) -> bool {
        false
    }

    /// The linear-memory stack of the program's one thread, from the linker.
    /// A module with `atomics` could have more threads, each with a stack of
    /// its own that nothing records yet: unknown, which stops the scan.
    pub fn stack_bounds() -> (usize, usize) {
        #[cfg(not(target_feature = "atomics"))]
        {
            unsafe extern "C" {
                static __stack_low: u8;
                static __stack_high: u8;
            }
            (
                &raw const __stack_low as usize,
                &raw const __stack_high as usize,
            )
        }
        #[cfg(target_feature = "atomics")]
        (0, 0)
    }
}

/// Every function of the layer once, on the system the tests run on. Run them
/// again with `PHEAP_OS_PAGE=16384` in the environment (one process per
/// test): the expectations follow [`page`].
#[cfg(test)]
mod tests {
    use super::*;
    use crate::pheap::classes::PAGE;
    const REGION: usize = crate::pheap::REGION_BYTES;

    #[test]
    fn whole_pages_round_inward() {
        // One heap page per OS page: every heap range is whole.
        assert_eq!(whole(PAGE, REGION - PAGE, PAGE), (PAGE, REGION - PAGE));
        // A region without its header page on a 16 KiB system: the header's OS page stays.
        assert_eq!(
            whole(PAGE, REGION - PAGE, 4 * PAGE),
            (4 * PAGE, REGION - 4 * PAGE)
        );
        assert_eq!(
            whole(PAGE, REGION - PAGE, 16 * PAGE),
            (16 * PAGE, REGION - 16 * PAGE)
        );
        // A heap page alone, and a range across a boundary that holds no whole OS page.
        assert_eq!(whole(5 * PAGE, PAGE, 4 * PAGE).1, 0);
        assert_eq!(whole(3 * PAGE, 2 * PAGE, 4 * PAGE).1, 0);
        // Exactly one OS page; one OS page with a partial page on either side.
        assert_eq!(whole(4 * PAGE, 4 * PAGE, 4 * PAGE), (4 * PAGE, 4 * PAGE));
        assert_eq!(whole(3 * PAGE, 6 * PAGE, 4 * PAGE), (4 * PAGE, 4 * PAGE));
    }

    /// Resident OS pages of `[a, a + len)` (Linux: `mincore`).
    #[cfg(target_os = "linux")]
    fn resident(a: usize, len: usize) -> usize {
        let real = unsafe { libc::sysconf(libc::_SC_PAGESIZE) as usize };
        let mut map = vec![0u8; len / real];
        assert_eq!(
            unsafe { libc::mincore(a as *mut _, len, map.as_mut_ptr()) },
            0
        );
        map.iter().filter(|&&b| b & 1 != 0).count() * real
    }

    /// Bytes of `[a, a + len)` in the working set.
    #[cfg(windows)]
    fn resident(a: usize, len: usize) -> usize {
        unsafe extern "system" {
            fn GetCurrentProcess() -> isize;
            fn K32QueryWorkingSetEx(process: isize, pages: *mut [usize; 2], bytes: u32) -> i32;
        }
        let mut pages: Vec<[usize; 2]> = (a..a + len).step_by(4096).map(|p| [p, 0]).collect();
        let bytes = std::mem::size_of_val(pages.as_slice()) as u32;
        assert_ne!(
            unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), pages.as_mut_ptr(), bytes) },
            0
        );
        pages.iter().filter(|page| page[1] & 1 != 0).count() * 4096
    }

    /// The kernel cuts accessible address space into entries of 128 MB, each
    /// made at every start; a reservation nothing can access is one entry.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_reservation_is_one_entry_of_the_kernel() {
        use mach2::vm_region::{VM_REGION_BASIC_INFO_64, vm_region_basic_info_64};
        let len = 1 << 30;
        unsafe {
            let a = reserve(len, REGION);
            assert!(a != 0 && a % REGION == 0);
            let (mut at, mut size, mut object) = (a as u64, 0, 0);
            let mut info: vm_region_basic_info_64 = std::mem::zeroed();
            let mut count = vm_region_basic_info_64::count();
            let result = mach2::vm::mach_vm_region(
                mach2::traps::mach_task_self(),
                &mut at,
                &mut size,
                VM_REGION_BASIC_INFO_64,
                std::ptr::from_mut(&mut info).cast(),
                &mut count,
                &mut object,
            );
            assert_eq!(result, mach2::kern_return::KERN_SUCCESS);
            assert!(at <= a as u64 && at + size >= (a + len) as u64);
            unreserve(a, len);
        }
    }

    #[test]
    fn reserve_commit_discard_decommit() {
        unsafe {
            let a = reserve(2 * REGION, REGION);
            assert!(a != 0 && a % REGION == 0);
            assert!(commit(a, REGION));
            let bytes = a as *mut u8;
            for at in (0..REGION).step_by(PAGE) {
                assert_eq!(*bytes.add(at), 0);
                *bytes.add(at) = 7;
            }
            // What `return_surplus` does: everything after the header page.
            let os = page();
            let (start, whole) = whole_pages(a + PAGE, REGION - PAGE);
            assert_eq!((start, whole), (a + os.max(PAGE), REGION - os.max(PAGE)));
            assert_eq!(discard(a + PAGE, REGION - PAGE), whole);
            // The header page and every heap page that shares its OS page keep their bytes.
            for at in (0..os.max(PAGE)).step_by(PAGE) {
                assert_eq!(*bytes.add(at), 7);
            }
            #[cfg(any(target_os = "linux", windows))]
            assert_eq!(resident(a, REGION), os.max(PAGE));
            #[cfg(target_os = "linux")]
            assert_eq!(*bytes.add(REGION - PAGE), 0);
            // The range is written again without another call (after `reuse` where the system wants one).
            reuse(a + PAGE, REGION - PAGE);
            *bytes.add(REGION - 1) = 9;
            assert_eq!(discard(a + PAGE, REGION - PAGE), whole);
            reuse(a + PAGE, REGION - PAGE);
            *bytes.add(REGION - 1) = 9;
            // A range that holds no whole OS page is left alone.
            assert_eq!(discard(a + 1, os - 1), 0);
            assert_eq!(*bytes, 7);
            // Protected pages become ordinary memory again through decommit + commit, reading zero.
            assert_eq!(protect(a + os, os).unwrap(), os);
            assert!(decommit(a, REGION));
            assert!(commit(a, REGION));
            assert_eq!((*bytes, *bytes.add(os)), (0, 0));
            *bytes.add(os) = 3;
            assert!(commit_sparse(a + REGION, REGION));
            *bytes.add(2 * REGION - 1) = 1;
            unreserve(a, 2 * REGION);
        }
    }

    #[test]
    fn stack_bounds_hold_a_live_frame() {
        let here = 0u8;
        let at = &raw const here as usize;
        let (low, top) = stack_bounds();
        assert!(low <= at && at < top, "{low:#x} <= {at:#x} < {top:#x}");
        assert_eq!(top % core::mem::size_of::<usize>(), 0);
        // The same answer on every call of a thread, and a thread of its own has its own stack.
        assert_eq!(stack_bounds(), (low, top));
        let other = std::thread::spawn(stack_bounds).join().unwrap();
        assert!(other.1 != 0 && (other.1 <= low || other.0 >= top));
    }

    #[test]
    fn limits_admit_a_heap() {
        assert!(page().is_power_of_two() && REGION % page() == 0);
        assert!(backing_limit() >= REGION);
        assert!(address_limit().is_none_or(|limit| limit >= REGION as u64));
    }
}
