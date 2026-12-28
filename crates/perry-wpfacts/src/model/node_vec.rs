//! The storage of the solver's per-node arrays (`Model::nodes`, `labels`,
//! `node_fn`): a vector whose buffer comes from the system allocator, so
//! that growing it is the platform's `realloc`. A node array reaches
//! gigabytes; the compiler's global allocator grows a block by allocating
//! the new one and copying, which keeps the old block resident until the
//! copy ends (at T2's 16.8M to 33.5M node step 2.7 GiB on top of the 2.7
//! GiB array). glibc moves a block of that size by remapping its pages
//! (`mremap`), with no second copy resident. macOS copies too, and its
//! allocator keeps the freed blocks resident, a gigabyte after the solve:
//! there the buffer comes from the global allocator, which gives them back.
//! Same elements, same order, same ids: only where the
//! bytes live changes. Reads go through the slice (`Deref`).

use std::alloc::{Layout, handle_alloc_error};
#[cfg(target_os = "macos")]
use std::alloc::{alloc, dealloc, realloc};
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
    pub unsafe fn realloc(ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        unsafe { System.realloc(ptr, layout, size) }
    }

    /// # Safety
    /// As [`GlobalAlloc::dealloc`].
    pub unsafe fn dealloc(ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}

pub struct NodeVec<T> {
    ptr: NonNull<T>,
    len: usize,
    cap: usize,
}

// Owned elements, as `Vec<T>`.
unsafe impl<T: Send> Send for NodeVec<T> {}
unsafe impl<T: Sync> Sync for NodeVec<T> {}

impl<T> NodeVec<T> {
    const NONZERO: () = assert!(std::mem::size_of::<T>() != 0);

    pub const fn new() -> Self {
        #[allow(clippy::let_unit_value)]
        let () = Self::NONZERO;
        NodeVec {
            ptr: NonNull::dangling(),
            len: 0,
            cap: 0,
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
                realloc(self.ptr.as_ptr().cast(), old, new.size())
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
            unsafe { dealloc(self.ptr.as_ptr().cast(), old) };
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
}
