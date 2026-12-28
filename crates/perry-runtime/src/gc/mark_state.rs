//! Mark state of a GC object: the one place every reader and writer goes
//! through (GCCONC slice 2).
//!
//! * **Arena objects** (`GC_FLAG_ARENA`, in an owned block with metadata): one
//!   bit in the block's mark bitmap (`arena::MarkBits`). The header is not
//!   written.
//! * **Everything else** (malloc-tracked objects, image and static cells): the
//!   header bit `GC_FLAG_MARKED`, as before (owner Q2, interim until the
//!   pointer-bearing malloc kinds move into arena blocks). Image and static
//!   cells are born with it and never lose it.
//!
//! An arena object therefore never carries `GC_FLAG_MARKED` in its header; a
//! header that still says so is ignored for an arena object.

use super::{GC_FLAG_ARENA, GC_FLAG_MARKED, GcHeader};

/// The block mark bits of `header` when it is an arena object.
#[inline(always)]
unsafe fn arena_bits(header: *const GcHeader) -> Option<crate::arena::MarkBits> {
    // An arena cell's mark is a bit of its page
    // (`pheap`); no block bitmap exists. Every `_in` form below goes through
    // the page bitmap for an arena cell and ignores `bits`.
    let _ = header;
    None
}

/// Is the object marked by the current (or last unswept) collection?
///
/// # Safety
/// `header` is a readable GC header.
/// Every `GC_FLAG_ARENA` cell is a page-heap cell, whose mark is
/// a bit of its page (`pheap::test_mark`). Between collections that bit is set
/// exactly on old cells.
#[inline(always)]
pub(crate) unsafe fn is_marked(header: *const GcHeader) -> bool {
    if (*header).gc_flags & GC_FLAG_ARENA != 0 {
        let marked = crate::pheap::test_mark(header as *mut u8);
        // cmark, the start rule: a root scan of the starting young collection met an old cell.
        if marked && crate::pheap::cmark::starting_anywhere() {
            crate::pheap::cmark::start_edge(header as usize, true);
        }
        return marked;
    }
    (*header).gc_flags & GC_FLAG_MARKED != 0
}

/// The header flags with `GC_FLAG_MARKED` reflecting the object's mark.
#[inline(always)]
pub(crate) unsafe fn flags(header: *const GcHeader) -> u8 {
    let flags = (*header).gc_flags;
    if flags & GC_FLAG_ARENA == 0 {
        return flags;
    }
    if crate::pheap::test_mark(header as *mut u8) {
        if crate::pheap::cmark::starting_anywhere() {
            crate::pheap::cmark::start_edge(header as usize, true);
        }
        flags | GC_FLAG_MARKED
    } else {
        flags & !GC_FLAG_MARKED
    }
}

#[inline(always)]
pub(crate) unsafe fn is_marked_or_pinned(header: *const GcHeader) -> bool {
    (*header).gc_flags & super::GC_FLAG_PINNED != 0 || is_marked(header)
}

/// Marks the object; true when it was unmarked. A page-heap cell is marked
/// only by a collection's trace (`pheap::set_mark`, which also ages it).
#[inline(always)]
pub(crate) unsafe fn set_marked(header: *mut GcHeader) -> bool {
    if (*header).gc_flags & GC_FLAG_ARENA != 0 {
        if crate::pheap::collection_off() {
            crate::pheap::collector_only("mark_state::set_marked");
        }
        let was_set = crate::pheap::set_mark(header as *mut u8).was_set;
        if was_set && crate::pheap::cmark::starting_anywhere() {
            crate::pheap::cmark::start_edge(header as usize, true);
        }
        return !was_set;
    }
    let flags = (*header).gc_flags;
    (*header).gc_flags = flags | GC_FLAG_MARKED;
    flags & GC_FLAG_MARKED == 0
}

/// A page-heap cell's mark is cleared by the page pass, never per object.
#[inline(always)]
pub(crate) unsafe fn clear_marked(header: *mut GcHeader) {
    if (*header).gc_flags & GC_FLAG_ARENA != 0 {
        crate::pheap::collector_only("mark_state::clear_marked");
    }
    (*header).gc_flags &= !GC_FLAG_MARKED;
}

#[inline(always)]
pub(crate) unsafe fn bits_of(header: *const GcHeader) -> Option<crate::arena::MarkBits> {
    arena_bits(header)
}

/// [`flags`] with the mark bits of `header`'s block already resolved.
///
/// # Safety
/// As for [`is_marked`]; `bits` is `bits_of(header)` or the bits of the block
/// that holds `header`.
#[inline(always)]
pub(crate) unsafe fn flags_in(bits: Option<crate::arena::MarkBits>, header: *const GcHeader) -> u8 {
    let _ = bits;
    flags(header)
}

/// [`set_marked`] with the block's mark bits already resolved.
///
/// # Safety
/// As for [`flags_in`], and `header` is writable.
#[inline(always)]
pub(crate) unsafe fn set_marked_in(
    bits: Option<crate::arena::MarkBits>,
    header: *mut GcHeader,
) -> bool {
    let _ = bits;
    set_marked(header)
}

/// [`clear_marked`] with the block's mark bits already resolved.
///
/// # Safety
/// As for [`set_marked_in`].
#[inline(always)]
pub(crate) unsafe fn clear_marked_in(bits: Option<crate::arena::MarkBits>, header: *mut GcHeader) {
    let _ = bits;
    clear_marked(header)
}
