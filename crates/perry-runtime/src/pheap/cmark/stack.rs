//! The marker's stack, in blocks of one page (`gc::trace_list`).
//!
//! INVARIANT: it holds the blocks its waiting entries lie in and at most two more; none is
//! copied into a larger one. A finished cycle leaves those two at most.

use crate::gc::trace_list::{Block, CELLS};
use std::ptr::null_mut;

/// The marker's cells with `fmark` that are still to be scanned; the last one pushed is
/// scanned first.
///
/// The block on top holds the entries `start..top`; every block below it is full. The block
/// that ran empty last is kept as `spare`, so a stack that goes up and down over a block's
/// edge does not allocate.
pub(in crate::pheap) struct MarkStack {
    top: *mut u64,
    end: *mut u64,
    start: *mut u64,
    block: *mut Block<u64>,
    spare: *mut Block<u64>,
}

impl MarkStack {
    pub(in crate::pheap) const fn new() -> Self {
        Self {
            top: null_mut(),
            end: null_mut(),
            start: null_mut(),
            block: null_mut(),
            spare: null_mut(),
        }
    }

    /// The block below the top one; null: none.
    #[inline(always)]
    fn below(&self) -> *mut Block<u64> {
        if self.block.is_null() {
            return null_mut();
        }
        // SAFETY: a block of this stack.
        unsafe { (*self.block).link }
    }

    #[inline(always)]
    pub(in crate::pheap) fn is_empty(&self) -> bool {
        self.top == self.start && self.below().is_null()
    }

    #[inline(always)]
    pub(in crate::pheap) fn push(&mut self, entry: u64) {
        if self.top == self.end {
            self.go_up();
        }
        // SAFETY: `top` is before the end of the top block, which `go_up` made if need be.
        unsafe {
            // GC_STORE_AUDIT(POINTER_FREE): the marker's own work list in system memory, no cell.
            self.top.write(entry);
            self.top = self.top.add(1);
        }
    }

    #[cold]
    #[inline(never)]
    fn go_up(&mut self) {
        let spare = std::mem::replace(&mut self.spare, null_mut());
        let block = if spare.is_null() {
            Block::new(self.block)
        } else {
            // SAFETY: the spare block is this stack's own.
            unsafe { (*spare).link = self.block };
            spare
        };
        self.stand_on(block);
        self.top = self.start;
    }

    fn stand_on(&mut self, block: *mut Block<u64>) {
        self.block = block;
        // SAFETY: a block of this stack.
        unsafe {
            self.start = Block::cells(block);
            self.end = self.start.add(CELLS);
        }
    }

    #[inline(always)]
    pub(in crate::pheap) fn pop(&mut self) -> Option<u64> {
        if self.top == self.start && !self.go_down() {
            return None;
        }
        // SAFETY: the top block holds an entry below `top`.
        unsafe {
            self.top = self.top.sub(1);
            Some(self.top.read())
        }
    }

    /// The entry the next [`Self::pop`] takes.
    #[inline(always)]
    pub(in crate::pheap) fn last(&self) -> Option<u64> {
        if self.top != self.start {
            // SAFETY: the top block holds an entry below `top`.
            return Some(unsafe { self.top.sub(1).read() });
        }
        let below = self.below();
        // SAFETY: a block below the top one is full.
        (!below.is_null()).then(|| unsafe { Block::cells(below).add(CELLS - 1).read() })
    }

    /// The top block is empty: stand on the full one below it, if there is one.
    #[cold]
    #[inline(never)]
    fn go_down(&mut self) -> bool {
        let below = self.below();
        if below.is_null() {
            return false;
        }
        if !self.spare.is_null() {
            // SAFETY: the spare block is this stack's own, and is replaced here.
            unsafe { Block::free(self.spare) };
        }
        self.spare = self.block;
        self.stand_on(below);
        self.top = self.end;
        true
    }

    /// The waiting entries, block by block from the top.
    pub(in crate::pheap) fn iter(&self) -> impl Iterator<Item = u64> + '_ {
        // SAFETY: `n` entries of `block`, a block of this stack, are written.
        let of = |block: *mut Block<u64>, n: usize| {
            (0..n).map(move |i| unsafe { Block::cells(block).add(i).read() })
        };
        let top = (self.top as usize - self.start as usize) / size_of::<u64>();
        let some = |block: *mut Block<u64>| (!block.is_null()).then_some(block);
        let full = std::iter::successors(some(self.below()), move |&b| some(unsafe { (*b).link }));
        of(self.block, top).chain(full.flat_map(move |b| of(b, CELLS)))
    }

    /// The number of waiting entries, counted block by block.
    pub(in crate::pheap) fn len(&self) -> usize {
        let mut n = (self.top as usize - self.start as usize) / size_of::<u64>();
        let mut block = self.below();
        while !block.is_null() {
            n += CELLS;
            // SAFETY: a block of this stack.
            block = unsafe { (*block).link };
        }
        n
    }
}

impl Drop for MarkStack {
    fn drop(&mut self) {
        // SAFETY: the blocks of this stack, each once.
        unsafe {
            if !self.spare.is_null() {
                Block::free(self.spare);
            }
            while !self.block.is_null() {
                let below = self.below();
                Block::free(self.block);
                self.block = below;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::trace_list::counts;
    use crate::gc::trace_list::tests::{needs, random};

    #[test]
    fn the_stack_gives_its_entries_back_in_order() {
        let (mut state, mut next, before) = (11, 1u64, counts::live());
        let mut stack = MarkStack::new();
        assert!(stack.is_empty() && stack.len() == 0 && stack.pop().is_none());
        let mut model = Vec::new();
        for round in 0..4000 {
            let most = [900, 20, 300][round / 250 % 3];
            for _ in 0..random(&mut state) % most {
                stack.push(next);
                model.push(next);
                next += 1;
            }
            for _ in 0..random(&mut state) % 300 {
                assert_eq!(stack.last(), model.last().copied());
                assert_eq!(stack.pop(), model.pop());
            }
            assert_eq!(
                (stack.len(), stack.is_empty()),
                (model.len(), model.is_empty())
            );
            // Beside them the spare block.
            assert!(counts::live() - before <= needs(model.len()) + 1);
        }
        let mut listed: Vec<u64> = stack.iter().collect();
        listed.sort_unstable();
        assert_eq!(listed, model);
        while let Some(want) = model.pop() {
            assert_eq!(stack.pop(), Some(want));
        }
        assert!(stack.pop().is_none() && stack.is_empty());
        drop(stack);
        assert_eq!(counts::live(), before, "every block was freed");
    }

    /// Up and down over a block's edge: no block is born after the second.
    #[test]
    fn a_stack_at_a_blocks_edge_does_not_allocate() {
        let mut stack = MarkStack::new();
        (0..CELLS as u64).for_each(|n| stack.push(n));
        let peak = counts::peak_of(true, || {
            for n in 0..1000 {
                stack.push(n);
                assert_eq!(stack.pop(), Some(n));
                assert_eq!(stack.pop(), Some(CELLS as u64 - 1));
                stack.push(CELLS as u64 - 1);
            }
        });
        assert_eq!(peak, 1);
    }
}
