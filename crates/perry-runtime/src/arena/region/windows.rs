//! Windows backing: one private reservation per block, committed whole.
//! An empty block's pages are decommitted, which lowers the commit charge
//! (process private bytes) and not only the working set. Decommitted pages
//! fault on read as well as write, so they must be committed again before
//! any access; see [`super::reuse`].

use windows_sys::Win32::System::Memory::{
    VirtualAlloc, VirtualFree, MEM_COMMIT, MEM_DECOMMIT, MEM_RELEASE, MEM_RESERVE, PAGE_READWRITE,
};

/// Extent alignment. The system guarantees only the 64 KiB allocation
/// granularity, so [`map`] places each reservation on an `ALIGN` boundary
/// itself; the block's in-band metadata is found by masking with it.
pub(super) const ALIGN: usize = 1024 * 1024;

/// The owned extent of a `len`-byte region: whole alignment units.
pub(super) fn extent(len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    len.checked_add(ALIGN - 1).map(|n| n & !(ALIGN - 1))
}

/// A fresh `ALIGN`-aligned reservation of `extent` bytes, committed
/// (demand-zero), or null when the system refuses the reservation or the
/// commit charge.
///
/// A reservation cannot be trimmed, so this reserves `extent + ALIGN` to find
/// an aligned address, releases it and reserves exactly there. Another thread
/// can take that range in between; the attempt is then repeated.
pub(super) unsafe fn map(extent: usize) -> *mut u8 {
    let Some(probe_len) = extent.checked_add(ALIGN) else {
        return std::ptr::null_mut();
    };
    for _ in 0..16 {
        let probe = VirtualAlloc(std::ptr::null(), probe_len, MEM_RESERVE, PAGE_READWRITE);
        if probe.is_null() {
            return std::ptr::null_mut();
        }
        let aligned = (probe as usize + ALIGN - 1) & !(ALIGN - 1);
        assert_ne!(
            VirtualFree(probe, 0, MEM_RELEASE),
            0,
            "region probe release failed"
        );
        let data = VirtualAlloc(
            aligned as *const _,
            extent,
            MEM_RESERVE | MEM_COMMIT,
            PAGE_READWRITE,
        );
        if !data.is_null() {
            debug_assert_eq!(data as usize, aligned);
            return data.cast();
        }
    }
    std::ptr::null_mut()
}

/// Release the whole reservation `data` starts, committed or not.
pub(super) unsafe fn unmap(data: *mut u8) {
    assert_ne!(
        VirtualFree(data.cast(), 0, MEM_RELEASE),
        0,
        "region unmap failed: {}",
        std::io::Error::last_os_error()
    );
}

/// Decommit the pages; the reservation stays. Contents are lost.
pub(super) unsafe fn release(data: *mut u8, extent: usize) -> bool {
    VirtualFree(data.cast(), extent, MEM_DECOMMIT) != 0
}

/// Commit the pages again (demand-zero). Committing pages that are already
/// committed leaves them and their contents unchanged.
pub(super) unsafe fn reuse(data: *mut u8, extent: usize) {
    let committed = VirtualAlloc(data.cast(), extent, MEM_COMMIT, PAGE_READWRITE);
    assert!(
        !committed.is_null(),
        "arena region reuse failed (commit of {extent} bytes refused): {}",
        std::io::Error::last_os_error()
    );
}
