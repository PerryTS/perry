//! R-COPY-BUMP (a): the bump cursors a copying minor holds for its copies.
//!
//! A copy used to reach its destination through the general allocators: two
//! thread-local resolutions to find the inactive survivor arena, the block
//! index, the generation and holder-extent tests, checked alignment, a header
//! birth the copier then rewrote. The collector is the only allocator of the
//! inactive survivor arena while a minor runs, so it can hold that arena's
//! current block and bump it directly.
//!
//! The cursor is a position, not a copy of state: each bump writes the block's
//! `offset` and the arena's `allocated_bytes` back at once, so every walker and
//! every counter reads exactly what the old allocator would have left, at every
//! point of the minor. What the cursor caches is only WHICH block is current.
//! That changes in exactly one place, the slow path, which runs the unchanged
//! allocator (`arena_alloc_gc_survivor`: retry, collection point, block scan,
//! fresh block) and then re-reads the arena's current block. No `&mut Arena`
//! is live across that call (#7022): the cursor holds raw pointers only.
//!
//! The old generation is not cached the same way: other allocators bump
//! `OLD_ARENA` during a minor, so [`old_bump`] reads its current block each
//! time (no cached block, nothing to go stale).
use super::*;

/// A copy of at least this many bytes takes the old allocator: it also counts
/// as a large allocation (`Arena::try_block_alloc`'s `size >= 16 KiB`).
pub(crate) const COPY_BUMP_LARGE: usize = 16 * 1024;

/// The copying minor's survivor cursor: the inactive survivor arena and its
/// current block, both null until the first survivor copy loads them.
pub(crate) struct SurvivorCursor {
    arena: *mut Arena,
    block: *mut ArenaBlock,
}

impl SurvivorCursor {
    pub(crate) const fn new() -> Self {
        Self {
            arena: std::ptr::null_mut(),
            block: std::ptr::null_mut(),
        }
    }

    /// Bump `total` bytes (header included, a multiple of 8, below
    /// [`COPY_BUMP_LARGE`]) in the current block. `None`: the block cannot
    /// take it (or no block is loaded) and the caller takes [`Self::slow`].
    ///
    /// # Safety
    /// Called by the copying minor of this thread only, while it is the only
    /// allocator of the inactive survivor arena.
    #[inline(always)]
    pub(crate) unsafe fn bump(&mut self, total: usize) -> Option<*mut u8> {
        let block = self.block;
        if block.is_null() {
            return None;
        }
        debug_assert!(total & 7 == 0 && total < COPY_BUMP_LARGE);
        #[cfg(any(test, debug_assertions))]
        self.assert_current();
        let offset = (*block).offset;
        let next = offset + total;
        if next > (*block).bump_end {
            return None;
        }
        (*block).offset = next;
        let arena = &mut *self.arena;
        arena.allocated_bytes = arena.allocated_bytes.saturating_add(total);
        let raw = (*block).data.add(offset);
        crate::snap_census::birth(raw, total);
        Some(raw)
    }

    /// The old allocator for one survivor copy of `payload` bytes (its header
    /// born as `arena_alloc_gc_survivor` births it), then the cursor re-reads
    /// the arena's current block. Returns the user pointer.
    #[cold]
    #[inline(never)]
    pub(crate) fn slow(&mut self, payload: usize, obj_type: u8) -> *mut u8 {
        let user = arena_alloc_gc_survivor(payload, 8, obj_type);
        #[cfg(test)]
        if sabotage::keeps_stale_cursor() && !self.block.is_null() {
            return user;
        }
        self.reload();
        user
    }

    fn reload(&mut self) {
        let idx = inactive_survivor_index();
        let arena = allocators::with_survivor_arena_cell(idx, |cell| cell);
        self.arena = arena;
        self.block = unsafe { bump_target(arena) };
    }

    #[cfg(any(test, debug_assertions))]
    unsafe fn assert_current(&self) {
        // The twin must be caught by what it changes (addresses), not here.
        #[cfg(test)]
        if sabotage::keeps_stale_cursor() {
            return;
        }
        assert!(std::ptr::eq(
            self.arena,
            allocators::with_survivor_arena_cell(inactive_survivor_index(), |cell| cell)
        ));
        let arena = &*self.arena;
        assert!(
            std::ptr::eq(self.block, &arena.blocks[arena.current]),
            "survivor copy cursor is not the arena's current block"
        );
    }
}

/// The current block of `arena` when a plain bump there is exactly what
/// `Arena::try_block_alloc` would do: a mapped ordinary block, not a
/// collecting-holder extent, not an old arena (whose bumps also move the
/// old in-use counter), offset 8-aligned. Null otherwise: every copy takes
/// the old allocator.
unsafe fn bump_target(arena: *mut Arena) -> *mut ArenaBlock {
    let arena = &mut *arena;
    if arena.generation == HeapGeneration::Old {
        return std::ptr::null_mut();
    }
    let Some(block) = arena.blocks.get_mut(arena.current) else {
        return std::ptr::null_mut();
    };
    if block.data.is_null()
        || matches!(block.extent_kind, super::region::Kind::CollectingHolder)
        || block.offset & 7 != 0
    {
        return std::ptr::null_mut();
    }
    block
}

/// The old arena of this thread, for a minor to hold.
pub(crate) fn old_arena_cell() -> *mut Arena {
    OLD_ARENA.with(|a| a.get())
}

/// A promoted copy's bump in the old arena's current block, as
/// `Arena::try_block_alloc` does it for an old arena (allocated bytes and the
/// old in-use counter). `None`: the current block cannot take it; the caller
/// takes the old allocator.
///
/// # Safety
/// `old` is [`old_arena_cell`] of this thread; `total` as for
/// [`SurvivorCursor::bump`].
#[inline(always)]
pub(crate) unsafe fn old_bump(old: *mut Arena, total: usize) -> Option<*mut u8> {
    let arena = &mut *old;
    let block = arena.blocks.get_mut(arena.current)?;
    if block.data.is_null() || matches!(block.extent_kind, super::region::Kind::CollectingHolder) {
        return None;
    }
    let offset = block.offset;
    let next = offset + total;
    if offset & 7 != 0 || next > block.bump_end {
        return None;
    }
    block.offset = next;
    let raw = block.data.add(offset);
    arena.allocated_bytes = arena.allocated_bytes.saturating_add(total);
    block::old_gen_in_use_bytes_add(total);
    crate::snap_census::birth(raw, total);
    Some(raw)
}

/// [`Arena::note_allocation`] of one promoted copy placed in the promotion
/// extent (`arena_alloc_gc_old_registered`'s hole arm).
///
/// # Safety
/// As for [`old_bump`].
#[inline(always)]
pub(crate) unsafe fn old_note_extent_copy(old: *mut Arena, total: usize) {
    (*old).note_allocation(total, false);
}

/// Sabotage switches for the twins of `gc/tests/copy_cursor.rs`.
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    thread_local! {
        static STALE_CURSOR: Cell<bool> = const { Cell::new(false) };
    }

    /// The slow path does not re-read the current block after a block change.
    pub(crate) fn keeps_stale_cursor() -> bool {
        STALE_CURSOR.with(Cell::get)
    }

    pub(crate) fn set_stale_cursor(on: bool) {
        STALE_CURSOR.with(|c| c.set(on));
    }
}
