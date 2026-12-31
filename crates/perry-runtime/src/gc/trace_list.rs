//! The cells a collection's trace has still to scan, first in, first out.
//!
//! INVARIANT: the list holds the blocks its waiting entries lie in, and at most one more. An
//! entry that was taken is never read again: what a later pass must know of a traced cell is
//! its mark, or was written down while it was scanned.
//!
//! The entries lie in blocks of one heap page each. A block that runs empty is written again
//! or freed at once, and none is ever copied into a larger one, so a linked list of any
//! length is traced in one block.

use super::GcHeader;
use super::prefetch::{PREFETCH_DISTANCE, prefetch_read};
use std::mem::MaybeUninit;
use std::ptr::null_mut;

/// Entries of a block: a page, less the link.
pub(crate) const CELLS: usize = crate::pheap::PAGE / size_of::<u64>() - 1;

#[repr(C)]
pub(crate) struct Block<T> {
    /// [`TraceList`]: the block filled after this one. The marker's stack: the one below it.
    pub(crate) link: *mut Block<T>,
    cells: [MaybeUninit<T>; CELLS],
}

impl<T: Copy> Block<T> {
    #[cold]
    #[inline(never)]
    pub(crate) fn new(link: *mut Self) -> *mut Self {
        #[cfg(test)]
        counts::born();
        let block = Box::into_raw(Box::<Self>::new_uninit()).cast::<Self>();
        // SAFETY: just allocated; the cells need no value.
        unsafe { (&raw mut (*block).link).write(link) };
        block
    }

    /// # Safety
    /// `block` came from [`Block::new`] and is named by nothing else.
    pub(crate) unsafe fn free(block: *mut Self) {
        #[cfg(test)]
        {
            if counts::keeps() {
                return;
            }
            counts::died();
        }
        drop(unsafe { Box::from_raw(block) });
    }

    /// # Safety
    /// `block` is allocated.
    #[inline(always)]
    pub(crate) unsafe fn cells(block: *mut Self) -> *mut T {
        unsafe { (&raw mut (*block).cells).cast() }
    }
}

/// The cells a collection's trace has marked and not scanned yet, taken in the order they
/// were pushed.
///
/// The front block's entries wait in `head..`, up to `tail` when it is also the back block
/// and to its end when it is not. `head` stands at a block's end only in an empty list that
/// owns no block (all fields null).
pub(crate) struct TraceList {
    head: *mut *mut GcHeader,
    tail: *mut *mut GcHeader,
    tail_end: *mut *mut GcHeader,
    head_end: *mut *mut GcHeader,
    front: *mut Block<*mut GcHeader>,
    back: *mut Block<*mut GcHeader>,
}

impl TraceList {
    pub(crate) const fn new() -> Self {
        Self {
            head: null_mut(),
            tail: null_mut(),
            tail_end: null_mut(),
            head_end: null_mut(),
            front: null_mut(),
            back: null_mut(),
        }
    }

    #[inline(always)]
    pub(crate) fn is_empty(&self) -> bool {
        self.head == self.tail
    }

    #[inline(always)]
    pub(crate) fn push(&mut self, header: *mut GcHeader) {
        if self.tail == self.tail_end {
            self.add_back();
        }
        // SAFETY: `tail` is before the end of the back block, which `add_back` made if
        // there was none.
        unsafe {
            self.tail.write(header);
            self.tail = self.tail.add(1);
        }
    }

    #[cold]
    #[inline(never)]
    fn add_back(&mut self) {
        let block = Block::new(null_mut());
        // SAFETY: `block` is new, and `back` is a block of this list.
        unsafe {
            self.tail = Block::cells(block);
            self.tail_end = self.tail.add(CELLS);
            if self.back.is_null() {
                (self.front, self.head, self.head_end) = (block, self.tail, self.tail_end);
            } else {
                (*self.back).link = block;
            }
        }
        self.back = block;
    }

    /// The entry that has waited longest.
    #[inline(always)]
    pub(crate) fn take(&mut self) -> Option<*mut GcHeader> {
        if self.head == self.tail {
            return None;
        }
        // SAFETY: not empty, so `head` names a written entry of the front block.
        let header = unsafe { self.head.read() };
        self.head = unsafe { self.head.add(1) };
        if self.head == self.head_end {
            self.front_is_empty();
        }
        Some(header)
    }

    /// The last entry of the front block was taken: the block is the back's again if it is
    /// the only one, else it is freed.
    #[cold]
    #[inline(never)]
    fn front_is_empty(&mut self) {
        let block = self.front;
        #[cfg(test)]
        if self.front == self.back && counts::keeps() {
            *self = Self::new();
            return;
        }
        // SAFETY: `front` is a block of this list; its link names the next one unless it is
        // the back. The entries read ahead are written ones.
        unsafe {
            if self.front == self.back {
                self.head = Block::cells(block);
                self.tail = self.head;
                return;
            }
            self.front = (*block).link;
            self.head = Block::cells(self.front);
            self.head_end = self.head.add(CELLS);
            Block::free(block);
        }
        // `ahead` does not look past a block's end, so its first entries are read here.
        for n in 0..PREFETCH_DISTANCE {
            let Some(header) = self.ahead(n) else { break };
            prefetch_read(header as usize);
        }
    }

    /// The entry `n` places behind the next one, if it waits in the same block.
    #[inline(always)]
    pub(crate) fn ahead(&self, n: usize) -> Option<*mut GcHeader> {
        let end = if self.head_end == self.tail_end {
            self.tail
        } else {
            self.head_end
        };
        let at = self.head.wrapping_add(n);
        // SAFETY: between `head` and the end of the written entries of the front block.
        (at < end).then(|| unsafe { at.read() })
    }

    /// Push the entries of `other` in their order.
    pub(crate) fn append(&mut self, mut other: Self) {
        if other.is_empty() {
            return;
        }
        if self.is_empty() {
            std::mem::swap(self, &mut other);
            return;
        }
        while let Some(header) = other.take() {
            self.push(header);
        }
    }
}

impl Default for TraceList {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for TraceList {
    fn drop(&mut self) {
        let mut block = self.front;
        while !block.is_null() {
            // SAFETY: the blocks of this list, each once; the back's link is null.
            unsafe {
                let next = (*block).link;
                Block::free(block);
                block = next;
            }
        }
    }
}

/// The blocks alive on this thread and the most there were; and the sabotage of the tests,
/// under which a block that ran empty stays, as the entries of a list read by a cursor do.
#[cfg(test)]
pub(crate) mod counts {
    use std::cell::Cell;
    thread_local! {
        static LIVE: Cell<usize> = const { Cell::new(0) };
        static PEAK: Cell<usize> = const { Cell::new(0) };
        static KEEP: Cell<bool> = const { Cell::new(false) };
    }
    pub(super) fn born() {
        LIVE.set(LIVE.get() + 1);
        PEAK.set(PEAK.get().max(LIVE.get()));
    }
    /// The sabotage is on. (A list that dies with its thread may outlive these cells.)
    pub(super) fn keeps() -> bool {
        KEEP.try_with(Cell::get).unwrap_or(false)
    }
    pub(super) fn died() {
        let _ = LIVE.try_with(|n| n.set(n.get() - 1));
    }
    pub(crate) fn live() -> usize {
        LIVE.get()
    }
    /// The most blocks alive while `run` ran, beyond those alive before it.
    pub(crate) fn peak_of(keep: bool, run: impl FnOnce()) -> usize {
        let before = LIVE.get();
        PEAK.set(before);
        KEEP.set(keep);
        run();
        KEEP.set(false);
        PEAK.get() - before
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::collections::VecDeque;

    /// A short run of pseudo-random numbers.
    pub(crate) fn random(state: &mut u64) -> usize {
        *state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (*state >> 33) as usize
    }
    fn header(n: usize) -> *mut GcHeader {
        (n * 8) as *mut GcHeader
    }
    /// The most blocks a list of `waiting` entries needs: they may begin and end inside one.
    pub(crate) fn needs(waiting: usize) -> usize {
        waiting.div_ceil(CELLS) + 1
    }

    /// Same order, same entries ahead within a block, and never more than its blocks.
    #[test]
    fn the_list_gives_its_entries_back_in_order() {
        let (mut state, mut next, before) = (7, 1, counts::live());
        let mut list = TraceList::new();
        let mut model = VecDeque::new();
        for round in 0..4000 {
            // Phases that grow, shrink and stay level.
            let most = [900, 20, 300][round / 250 % 3];
            for _ in 0..random(&mut state) % most {
                list.push(header(next));
                model.push_back(header(next));
                next += 1;
            }
            for _ in 0..random(&mut state) % 300 {
                assert_eq!(list.take(), model.pop_front());
                let n = random(&mut state) % (PREFETCH_DISTANCE + 1);
                if let Some(ahead) = list.ahead(n) {
                    assert_eq!(Some(&ahead), model.get(n));
                }
            }
            assert_eq!(list.is_empty(), model.is_empty());
            assert!(counts::live() - before <= needs(model.len()));
        }
        while let Some(want) = model.pop_front() {
            assert_eq!(list.take(), Some(want));
        }
        assert_eq!((list.take(), list.is_empty()), (None, true));
        drop(list);
        assert_eq!(counts::live(), before, "every block was freed");
    }

    #[test]
    fn a_list_is_appended_in_its_order() {
        let before = counts::live();
        for (a, b) in [(0, 0), (0, 700), (3, 0), (600, 1300), (CELLS, CELLS)] {
            let (mut list, mut other) = (TraceList::new(), TraceList::new());
            (0..a).for_each(|n| list.push(header(n + 1)));
            (a..a + b).for_each(|n| other.push(header(n + 1)));
            list.append(other);
            for n in 0..a + b {
                assert_eq!(list.take(), Some(header(n + 1)));
            }
            assert!(list.is_empty());
        }
        assert_eq!(counts::live(), before);
    }
}
