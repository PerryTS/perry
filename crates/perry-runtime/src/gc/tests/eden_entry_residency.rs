//! Real full-GC publication/entry subject, without manually aging blocks.
use super::super::*;
use super::support::*;

fn interior_pages(address: usize, size: usize) -> (usize, usize, usize) {
    let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as usize;
    let begin = address.next_multiple_of(page);
    let end = (address + size) / page * page;
    (page, begin, end)
}

/// Interior pages the process holds memory of: present and mapped once
/// (pagemap PM_PRESENT and PM_MMAP_EXCLUSIVE). mincore counts every present
/// PTE, also one that maps no page of this process's own, such as the shared
/// zero page; that holds no memory the discard failed to return (#17246).
#[cfg(target_os = "linux")]
unsafe fn resident_interior_pages(address: usize, size: usize) -> usize {
    use std::os::unix::fs::FileExt;
    let (page, begin, end) = interior_pages(address, size);
    let mut entries = vec![0u8; (end - begin) / page * 8];
    std::fs::File::open("/proc/self/pagemap")
        .and_then(|f| f.read_exact_at(&mut entries, (begin / page * 8) as u64))
        .expect("read /proc/self/pagemap");
    entries
        .chunks_exact(8)
        .map(|e| u64::from_le_bytes(e.try_into().unwrap()))
        .filter(|e| e >> 63 & 1 == 1 && e >> 56 & 1 == 1)
        .count()
}

#[cfg(not(target_os = "linux"))]
unsafe fn resident_interior_pages(address: usize, size: usize) -> usize {
    let (page, begin, end) = interior_pages(address, size);
    let mut bits = vec![0u8; (end - begin) / page];
    assert_eq!(
        libc::mincore(begin as *mut _, end - begin, bits.as_mut_ptr()),
        0
    );
    bits.iter().filter(|&&b| b & 1 != 0).count()
}
