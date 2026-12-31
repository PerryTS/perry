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
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

/// THE FULL MARKER'S MARK OF A MALLOC CELL (`pheap::cmark`), beside the mark of
/// the running collection: a young collection inside a marking cycle sets and
/// clears `GC_FLAG_MARKED`, and this one stays until the cycle's end. The bit is
/// `GC_FLAG_TENURED`, which a malloc cell never has for its age; every barrier
/// gate treats both forms alike (`flags & (TENURED | ARENA) != ARENA`).
///
/// The marker sets it with an atomic or; when a helper thread is the marker,
/// every program write of a malloc cell's flag byte has to be one too.
pub(crate) const MALLOC_ROW: u8 = super::GC_FLAG_TENURED;

#[inline(always)]
unsafe fn flag_byte(header: *mut GcHeader) -> &'static AtomicU8 {
    AtomicU8::from_ptr(std::ptr::addr_of_mut!((*header).gc_flags))
}

/// Mark a malloc cell for the marking cycle; true when it was marked.
///
/// # Safety
/// `header` is a live malloc cell of this heap.
#[inline]
pub(crate) unsafe fn set_malloc_row(header: *mut GcHeader) -> bool {
    flag_byte(header).fetch_or(MALLOC_ROW, Relaxed) & MALLOC_ROW != 0
}

/// Has the marking cycle marked the malloc cell?
///
/// # Safety
/// `header` is a readable header outside the page heap.
#[inline]
pub(crate) unsafe fn in_malloc_row(header: *const GcHeader) -> bool {
    (*header).gc_flags & MALLOC_ROW != 0
}

/// The collection that ends a marking cycle counts the marker's mark as its
/// own, as it does for a page-heap cell (`Page::reached`).
#[inline(always)]
fn row_marks(flags: u8) -> bool {
    flags & (MALLOC_ROW | GC_FLAG_MARKED) == MALLOC_ROW && crate::pheap::sweep::judging()
}

/// The full's malloc sweep keeps the cell: both marks are cleared.
///
/// # Safety
/// `header` is a live malloc cell of this heap.
#[inline]
pub(crate) unsafe fn clear_malloc_marks(header: *mut GcHeader) {
    flag_byte(header).fetch_and(!(GC_FLAG_MARKED | MALLOC_ROW), Relaxed);
}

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
///
/// A question, and nothing else (R-ASK): weak tables ask it about cells nothing
/// names. A trace or a root scan that follows a reference asks [`meet`].
#[inline(always)]
pub(crate) unsafe fn is_marked(header: *const GcHeader) -> bool {
    if (*header).gc_flags & GC_FLAG_ARENA != 0 {
        let marked = crate::pheap::test_mark(header as *mut u8);
        #[cfg(test)]
        ask_gives(marked, header);
        return marked;
    }
    let flags = (*header).gc_flags;
    flags & GC_FLAG_MARKED != 0 || row_marks(flags)
}

/// The header flags with `GC_FLAG_MARKED` reflecting the object's mark.
#[inline(always)]
pub(crate) unsafe fn flags(header: *const GcHeader) -> u8 {
    let flags = (*header).gc_flags;
    if flags & GC_FLAG_ARENA == 0 {
        return if row_marks(flags) {
            flags | GC_FLAG_MARKED
        } else {
            flags
        };
    }
    if crate::pheap::test_mark(header as *mut u8) {
        #[cfg(test)]
        ask_gives(true, header);
        flags | GC_FLAG_MARKED
    } else {
        flags & !GC_FLAG_MARKED
    }
}

/// The sabotage word `askgives`: R-ASK does not hold.
#[cfg(test)]
unsafe fn ask_gives(marked: bool, header: *const GcHeader) {
    use crate::pheap::cmark;
    if marked && cmark::starting_anywhere() && cmark::sabotaged2(cmark::S2_ASKGIVES) {
        cmark::start_edge(header as usize, true);
    }
}

/// [`flags`] for a trace or a root scan that followed a reference to `header` and
/// marks it if it has no mark. In the young collection that starts a marking cycle
/// an old cell met so is given to the marker (the start rule, `cmark::start_edge`).
///
/// # Safety
/// As for [`is_marked`].
#[inline(always)]
pub(crate) unsafe fn meet(header: *const GcHeader) -> u8 {
    let flags = flags(header);
    if flags & (GC_FLAG_ARENA | GC_FLAG_MARKED) == GC_FLAG_ARENA | GC_FLAG_MARKED
        && crate::pheap::cmark::starting_anywhere()
    {
        crate::pheap::cmark::start_edge(header as usize, true);
    }
    flags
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
    if crate::pheap::cmark::starting_anywhere()
        && crate::pheap::cmark::keeps_malloc_edge(header as usize)
    {
        return false;
    }
    let flags = flag_byte(header).fetch_or(GC_FLAG_MARKED, Relaxed);
    if flags & GC_FLAG_MARKED != 0 || row_marks(flags) {
        return false;
    }
    // cmark, the start rule: a malloc cell reachable at t0, scanned by the
    // starting collection.
    if crate::pheap::cmark::starting_anywhere() {
        crate::pheap::cmark::start_malloc(header);
    }
    true
}

/// A page-heap cell's mark is cleared by the page pass, never per object.
#[inline(always)]
pub(crate) unsafe fn clear_marked(header: *mut GcHeader) {
    if (*header).gc_flags & GC_FLAG_ARENA != 0 {
        crate::pheap::collector_only("mark_state::clear_marked");
    }
    flag_byte(header).fetch_and(!GC_FLAG_MARKED, Relaxed);
}

#[inline(always)]
pub(crate) unsafe fn bits_of(header: *const GcHeader) -> Option<crate::arena::MarkBits> {
    arena_bits(header)
}

/// [`meet`] with the mark bits of `header`'s block already resolved.
///
/// # Safety
/// As for [`flags_in`].
#[inline(always)]
pub(crate) unsafe fn meet_in(bits: Option<crate::arena::MarkBits>, header: *const GcHeader) -> u8 {
    let _ = bits;
    meet(header)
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
