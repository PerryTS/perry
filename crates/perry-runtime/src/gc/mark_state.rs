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

use super::{GcHeader, GC_FLAG_ARENA, GC_FLAG_MARKED, GC_FLAG_PINNED};

/// The block mark bits of `header` when it is an arena object.
#[inline(always)]
unsafe fn arena_bits(header: *const GcHeader) -> Option<crate::arena::MarkBits> {
    if (*header).gc_flags & GC_FLAG_ARENA == 0 {
        return None;
    }
    Some(crate::arena::MarkBits::of(header as usize))
}

/// Is the object marked by the current (or last unswept) collection?
///
/// # Safety
/// `header` is a readable GC header.
#[inline(always)]
pub(crate) unsafe fn is_marked(header: *const GcHeader) -> bool {
    match arena_bits(header) {
        Some(bits) => {
            // No arena header carries the header bit: a writer that missed
            // this module would leave a mark nothing reads.
            #[cfg(test)]
            assert!(
                (*header).gc_flags & GC_FLAG_MARKED == 0,
                "arena header {header:p} carries GC_FLAG_MARKED"
            );
            bits.test(header as usize)
        }
        None => (*header).gc_flags & GC_FLAG_MARKED != 0,
    }
}

/// The header's flags byte with `GC_FLAG_MARKED` standing for the object's
/// mark state (the bitmap bit for an arena object). For code that tests
/// several flags of one snapshot; never write this value back unmasked.
///
/// # Safety
/// As for [`is_marked`].
#[inline(always)]
pub(crate) unsafe fn flags(header: *const GcHeader) -> u8 {
    let flags = (*header).gc_flags;
    match arena_bits(header) {
        Some(bits) if bits.test(header as usize) => flags | GC_FLAG_MARKED,
        Some(_) => flags & !GC_FLAG_MARKED,
        None => flags,
    }
}

/// Marked, or pinned (a pin keeps an object live without a mark).
///
/// # Safety
/// As for [`is_marked`].
#[inline(always)]
pub(crate) unsafe fn is_marked_or_pinned(header: *const GcHeader) -> bool {
    (*header).gc_flags & GC_FLAG_PINNED != 0 || is_marked(header)
}

/// Mark the object; `true` when it was not marked before.
///
/// # Safety
/// `header` is a writable GC header.
#[inline(always)]
pub(crate) unsafe fn set_marked(header: *mut GcHeader) -> bool {
    match arena_bits(header) {
        Some(bits) => bits.set(header as usize),
        None => {
            let flags = (*header).gc_flags;
            (*header).gc_flags = flags | GC_FLAG_MARKED;
            flags & GC_FLAG_MARKED == 0
        }
    }
}

/// Unmark the object.
///
/// # Safety
/// As for [`set_marked`].
#[inline(always)]
pub(crate) unsafe fn clear_marked(header: *mut GcHeader) {
    match arena_bits(header) {
        Some(bits) => bits.clear(header as usize),
        None => (*header).gc_flags &= !GC_FLAG_MARKED,
    }
}

/// The block mark bits that hold `header`'s mark (`None`: the header bit).
/// For a caller that reads and writes one object's mark: it resolves the
/// block once. A per-block loop resolves it once per block with
/// `arena::MarkBits::of(block data)` instead.
///
/// # Safety
/// As for [`is_marked`].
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
    let flags = (*header).gc_flags;
    match bits {
        Some(bits) if flags & GC_FLAG_ARENA != 0 => {
            if bits.test(header as usize) {
                flags | GC_FLAG_MARKED
            } else {
                flags & !GC_FLAG_MARKED
            }
        }
        _ => flags,
    }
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
    let flags = (*header).gc_flags;
    match bits {
        Some(bits) if flags & GC_FLAG_ARENA != 0 => bits.set(header as usize),
        _ => {
            (*header).gc_flags = flags | GC_FLAG_MARKED;
            flags & GC_FLAG_MARKED == 0
        }
    }
}

/// [`clear_marked`] with the block's mark bits already resolved.
///
/// # Safety
/// As for [`set_marked_in`].
#[inline(always)]
pub(crate) unsafe fn clear_marked_in(bits: Option<crate::arena::MarkBits>, header: *mut GcHeader) {
    match bits {
        Some(bits) if (*header).gc_flags & GC_FLAG_ARENA != 0 => bits.clear(header as usize),
        _ => (*header).gc_flags &= !GC_FLAG_MARKED,
    }
}
