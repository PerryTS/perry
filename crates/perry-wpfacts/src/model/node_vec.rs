//! The storage of the solver's per-node arrays (`Model::nodes`, `labels`,
//! `node_fn`): a vector whose large buffer grows with no second copy of it
//! in memory. Except on macOS the buffer comes from the system allocator, so
//! that growing it is the platform's `realloc`. A node array reaches
//! gigabytes; the compiler's global allocator grows a block by allocating
//! the new one and copying, which keeps the old block resident until the
//! copy ends (at T2's 16.8M to 33.5M node step 2.7 GiB on top of the 2.7
//! GiB array). glibc moves a block of that size by remapping its pages
//! (`mremap`), with no second copy resident. macOS copies too, and its
//! allocator keeps the freed blocks resident, a gigabyte after the solve:
//! there a buffer below `mapped::LARGE` comes from the global allocator, and
//! a larger one is address space of its own that it grows into (`mapped`).
//! Same elements, same order, same ids: only where the
//! bytes live changes. Reads go through the slice (`Deref`).

#[cfg(target_os = "macos")]
use mapped::{alloc, dealloc, realloc};
use std::alloc::{Layout, handle_alloc_error};
use std::ptr::NonNull;
#[cfg(not(target_os = "macos"))]
use system::{alloc, dealloc, realloc};

/// `std::alloc`'s functions on the system allocator.
#[cfg(not(target_os = "macos"))]
mod system {
    use std::alloc::{GlobalAlloc, Layout, System};

    /// # Safety
    /// As [`GlobalAlloc::alloc`].
    pub unsafe fn alloc(layout: Layout) -> *mut u8 {
        unsafe { System.alloc(layout) }
    }

    /// # Safety
    /// As [`GlobalAlloc::realloc`].
    pub unsafe fn realloc(ptr: *mut u8, layout: Layout, size: usize, _: &mut usize) -> *mut u8 {
        unsafe { System.realloc(ptr, layout, size) }
    }

    /// # Safety
    /// As [`GlobalAlloc::dealloc`].
    pub unsafe fn dealloc(ptr: *mut u8, layout: Layout, _: usize) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

/// `std::alloc`'s functions with address space of its own for a large block.
/// Such a block grows in place: the kernel gives a page when it is first
/// written, so the space ahead of the block costs nothing. No page is copied
/// or moved, and each one counts in the footprint of the process from its
/// first write on, which the memory limit of the analysis reads.
/// `room`: the bytes mapped for the block, 0 when the global allocator has it.
#[cfg(target_os = "macos")]
mod mapped {
    use std::alloc::{self as global, Layout};
    use std::ptr::null_mut;

    /// A block that grows to this size or more is mapped.
    pub const LARGE: usize = 4 << 20;

    /// The address space of a mapped block: more than an analysis can fill
    /// on the computers there are, and a 2048th of what a process has.
    const SPACE: usize = 64 << 30;

    /// A new mapping of `size` bytes; null when there is none to get.
    fn map(size: usize) -> *mut u8 {
        // SAFETY: the kernel picks an address where nothing is mapped.
        let p = unsafe {
            libc::mmap(
                null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            null_mut()
        } else {
            p.cast()
        }
    }

    /// The first block of a vector, a few elements.
    ///
    /// # Safety
    /// As [`global::alloc`].
    pub unsafe fn alloc(layout: Layout) -> *mut u8 {
        unsafe { global::alloc(layout) }
    }

    /// # Safety
    /// As [`global::realloc`]; the block grows, and `room` is its own.
    pub unsafe fn realloc(ptr: *mut u8, layout: Layout, size: usize, room: &mut usize) -> *mut u8 {
        if size <= *room {
            return ptr;
        }
        if size < LARGE {
            return unsafe { global::realloc(ptr, layout, size) };
        }
        // Where the space is not to be had, a mapping of the size asked for.
        let (new, space) = match map(size.max(SPACE)) {
            p if p.is_null() => (map(size), size),
            p => (p, size.max(SPACE)),
        };
        if !new.is_null() {
            // SAFETY: the old block, and a new one that is larger.
            unsafe {
                new.copy_from_nonoverlapping(ptr, layout.size());
                dealloc(ptr, layout, *room);
            }
            *room = space;
        }
        new
    }

    /// # Safety
    /// As [`global::dealloc`]; `room` is the block's.
    pub unsafe fn dealloc(ptr: *mut u8, layout: Layout, room: usize) {
        if room == 0 {
            unsafe { global::dealloc(ptr, layout) }
        } else {
            // SAFETY: a mapping of `room` bytes that nothing uses.
            let r = unsafe { libc::munmap(ptr.cast(), room) };
            debug_assert_eq!(r, 0);
        }
    }
}

pub struct NodeVec<T> {
    ptr: NonNull<T>,
    len: usize,
    cap: usize,
    /// macOS: the bytes mapped for the buffer (`mapped`).
    room: usize,
}

// Owned elements, as `Vec<T>`.
unsafe impl<T: Send> Send for NodeVec<T> {}
unsafe impl<T: Sync> Sync for NodeVec<T> {}

impl<T> NodeVec<T> {
    /// An element has a size, and a page (4 KB or more), where a mapping
    /// starts, is aligned for it.
    const ELEMENT: () = assert!(size_of::<T>() != 0 && align_of::<T>() <= 4096);

    pub const fn new() -> Self {
        let () = Self::ELEMENT;
        NodeVec {
            ptr: NonNull::dangling(),
            len: 0,
            cap: 0,
            room: 0,
        }
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    /// Appends `v` (amortized O(1): the capacity doubles).
    #[inline]
    pub fn push(&mut self, v: T) {
        if self.len == self.cap {
            self.grow();
        }
        // SAFETY: len < cap, the slot is allocated and unused.
        unsafe { self.ptr.as_ptr().add(self.len).write(v) };
        self.len += 1;
    }

    #[cold]
    #[inline(never)]
    fn grow(&mut self) {
        let cap = if self.cap == 0 { 4 } else { self.cap * 2 };
        let new = Layout::array::<T>(cap).expect("node array size");
        // SAFETY: `new` has a nonzero size; a reallocated block is the old
        // one's `Layout::array::<T>(self.cap)`.
        let p = unsafe {
            if self.cap == 0 {
                alloc(new)
            } else {
                let old = Layout::array::<T>(self.cap).expect("node array size");
                realloc(self.ptr.as_ptr().cast(), old, new.size(), &mut self.room)
            }
        };
        let Some(p) = NonNull::new(p.cast::<T>()) else {
            handle_alloc_error(new)
        };
        self.ptr = p;
        self.cap = cap;
    }

    /// Drops every element; the buffer stays.
    pub fn clear(&mut self) {
        let len = std::mem::replace(&mut self.len, 0);
        // SAFETY: the first `len` slots held initialized elements, now
        // outside the vector.
        unsafe {
            std::ptr::drop_in_place(std::ptr::slice_from_raw_parts_mut(self.ptr.as_ptr(), len))
        };
    }
}

impl<T> Default for NodeVec<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Drop for NodeVec<T> {
    fn drop(&mut self) {
        self.clear();
        if self.cap != 0 {
            let old = Layout::array::<T>(self.cap).expect("node array size");
            // SAFETY: allocated by `grow` with this layout.
            unsafe { dealloc(self.ptr.as_ptr().cast(), old, self.room) };
        }
    }
}

impl<T> std::ops::Deref for NodeVec<T> {
    type Target = [T];
    #[inline]
    fn deref(&self) -> &[T] {
        // SAFETY: the first `len` slots are initialized.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl<T> std::ops::DerefMut for NodeVec<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: the first `len` slots are initialized, borrowed uniquely.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl<'a, T> IntoIterator for &'a NodeVec<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut NodeVec<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for NodeVec<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

#[cfg(test)]
mod tests {
    use super::NodeVec;

    #[test]
    fn node_vec_keeps_order_across_growth_and_drops_once() {
        let rc = std::rc::Rc::new(());
        let mut v = NodeVec::new();
        for i in 0..10_000u32 {
            v.push((i, rc.clone()));
        }
        assert_eq!(v.len(), 10_000);
        assert!(v.iter().enumerate().all(|(i, x)| x.0 == i as u32));
        assert_eq!(std::rc::Rc::strong_count(&rc), 10_001);
        v[7].0 = 70;
        assert_eq!(v.get(7).map(|x| x.0), Some(70));
        v.clear();
        assert_eq!(std::rc::Rc::strong_count(&rc), 1);
        v.push((1, rc.clone()));
        drop(v);
        assert_eq!(std::rc::Rc::strong_count(&rc), 1);
    }

    /// The process can have the address space of a large array (`SPACE`,
    /// here as a number, so that no test is skipped for a smaller one).
    /// Without it an array grows by copying, and only its content is checked.
    #[cfg(target_os = "macos")]
    fn space_is_to_be_had() -> bool {
        const SIZE: usize = 64 << 30;
        // SAFETY: a new mapping, given back unused.
        unsafe {
            let (rw, own) = (
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
            );
            let p = libc::mmap(std::ptr::null_mut(), SIZE, rw, own, -1, 0);
            p != libc::MAP_FAILED && libc::munmap(p, SIZE) == 0
        }
    }

    /// macOS: a large array is mapped and grows in place, whole and in order. 40 bytes an
    /// element, so a page ends inside one.
    #[cfg(target_os = "macos")]
    #[test]
    fn node_vec_grows_a_large_array_in_place() {
        let at = |i: usize| [i as u64, !(i as u64), 1, 2, i as u64 * 3];
        let mut v = NodeVec::new();
        let in_place = space_is_to_be_had();
        let mut large = None;
        for i in 0..20 * super::mapped::LARGE / 40 {
            v.push(at(i));
            if v.capacity() * 40 >= super::mapped::LARGE {
                assert!(v.room >= v.capacity() * 40, "{i}: not mapped");
                let first = *large.get_or_insert(v.as_ptr());
                assert!(!in_place || first == v.as_ptr(), "{i}: moved");
            }
        }
        assert!(v.iter().enumerate().all(|(i, x)| *x == at(i)));
        v.clear();
        v.push(at(1));
        assert_eq!(v[..], [at(1)]);
    }

    /// macOS: the footprint of the process, which the memory limit of the
    /// analysis reads, holds the whole array after each growth, and never a
    /// second copy of it. In a process of its own: other tests use memory.
    #[cfg(target_os = "macos")]
    #[test]
    fn node_vec_growth_keeps_the_footprint() {
        const CHILD: &str = "NODE_VEC_FOOTPRINT_CHILD";
        if !space_is_to_be_had() {
            return;
        }
        if std::env::var_os(CHILD).is_none() {
            let name = "model::node_vec::tests::node_vec_growth_keeps_the_footprint";
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", name, "--nocapture", "--test-threads=1"])
                .env(CHILD, "1")
                .output()
                .unwrap();
            let out = String::from_utf8_lossy(&run.stdout);
            assert!(run.status.success(), "{out}");
            assert!(out.contains("1 passed"), "{out}");
            return;
        }
        fn usage() -> libc::rusage_info_v4 {
            // SAFETY: the call fills a record of the flavor it is given.
            unsafe {
                let mut info: libc::rusage_info_v4 = std::mem::zeroed();
                let r = libc::proc_pid_rusage(
                    std::process::id() as i32,
                    libc::RUSAGE_INFO_V4,
                    (&raw mut info).cast(),
                );
                assert_eq!(r, 0);
                info
            }
        }
        const SLACK: u64 = 8 << 20;
        let start = usage().ri_phys_footprint;
        let mut v = NodeVec::new();
        let mut held = 0;
        for i in 0..(128 << 20) / 40 + 1 {
            let full = v.len() == v.capacity();
            v.push([i as u64; 5]);
            if full {
                held = v.len() as u64 * 40;
                let now = usage().ri_phys_footprint - start;
                assert!(now + SLACK >= held, "{now} of {held} bytes count");
            }
        }
        assert!(held >= 64 << 20, "{held}");
        let most = usage().ri_lifetime_max_phys_footprint - start;
        let all = v.len() as u64 * 40;
        assert!(most <= all + SLACK, "{most} bytes for {all}");
    }
}
