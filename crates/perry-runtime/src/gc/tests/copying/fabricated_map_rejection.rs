//! Regression test for the fabricated-Map classification bug.
//!
//! `classify_arena` validates that an address and `addr - 8` are both in
//! heap space, then pattern-matches a `GcHeader` at `addr - 8`. It never
//! checked that `addr - 8` is an object START, so an interior arena pointer
//! — a word in a live object's payload that happens to be an arena address
//! — would fabricate a fake object from the bytes preceding it.
//!
//! For an 8-aligned arena pointer near `0x400_0000_0000`, the fabricated
//! `GcHeader` supplies:
//!   * `obj_type` = low byte = 0x08 = `GC_TYPE_MAP` (the only arena-eligible
//!     type that is a multiple of 8)
//!   * `size` = top 32 bits ≈ 1024 (always passes the `[8, 2^34]` range
//!     check in the old `plausible_gc_header`)
//!   * `gc_flags` = second byte, needs `GC_FLAG_ARENA` (0x02) — ~coin flip
//!
//! The size check rejects the observed `size ≈ 1024` corruption, but payload
//! bytes can also encode the genuine fixed Map total. The complete fix is the
//! arena's allocation-authored object-start bitmap: `classify_arena` requires
//! a candidate Map header address to be recorded there before dispatching its
//! rewrite descriptor. Other arena types do not need to stamp the bitmap.

use super::*;

const MAP_FIXED_TOTAL: usize = GC_HEADER_SIZE + std::mem::size_of::<crate::map::MapHeader>();
const SET_FIXED_TOTAL: usize = GC_HEADER_SIZE + std::mem::size_of::<crate::set::SetHeader>();

/// Directly test that `plausible_gc_header` rejects a fabricated Map
/// header with the ~1024-byte size that an interior arena pointer
/// produces, while accepting a genuine fixed-size Map header.
#[test]
fn test_plausible_gc_header_rejects_fabricated_map_size() {
    // A genuine Map header has the exact fixed payload size.
    let mut genuine = GcHeader {
        obj_type: GC_TYPE_MAP,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: MAP_FIXED_TOTAL as u32,
    };
    assert!(
        unsafe { plausible_gc_header(&mut genuine as *mut GcHeader, true) },
        "genuine Map header (size={MAP_FIXED_TOTAL}) must be plausible"
    );

    // A fabricated Map header: obj_type = MAP, size = 1024 (the top 32
    // bits of an arena address near 0x400_0000_0000), GC_FLAG_ARENA set.
    // This is what classify_arena would read from 8 bytes preceding an
    // interior arena pointer.
    let mut fabricated = GcHeader {
        obj_type: GC_TYPE_MAP,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: 1024,
    };
    assert!(
        !unsafe { plausible_gc_header(&mut fabricated as *mut GcHeader, true) },
        "fabricated Map header (size=1024) must be rejected"
    );

    // Edge: fixed size + 8 (what free-list reuse into a larger slot
    // would produce) must also be rejected — only the exact fixed total
    // is accepted.
    let mut wrong_size = GcHeader {
        obj_type: GC_TYPE_MAP,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: (MAP_FIXED_TOTAL + 8) as u32,
    };
    assert!(
        !unsafe { plausible_gc_header(&mut wrong_size as *mut GcHeader, true) },
        "Map header with non-fixed size must be rejected"
    );
}

/// Same check for Set (GC_TYPE_SET = 12). Set cannot be fabricated from
/// an 8-aligned pointer (12 is not a multiple of 8), but the size check
/// applies to it nonetheless — it is free for genuine objects and
/// guards against any future fabrication path.
#[test]
fn test_plausible_gc_header_rejects_fabricated_set_size() {
    let mut genuine = GcHeader {
        obj_type: GC_TYPE_SET,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: SET_FIXED_TOTAL as u32,
    };
    assert!(
        unsafe { plausible_gc_header(&mut genuine as *mut GcHeader, true) },
        "genuine Set header (size={SET_FIXED_TOTAL}) must be plausible"
    );

    let mut fabricated = GcHeader {
        obj_type: GC_TYPE_SET,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: 1040,
    };
    assert!(
        !unsafe { plausible_gc_header(&mut fabricated as *mut GcHeader, true) },
        "fabricated Set header (size=1040) must be rejected"
    );
}

/// Variable-size types (arrays, objects, strings) must NOT be rejected
/// by the fixed-layout check — their `size` reflects runtime content.
#[test]
fn test_plausible_gc_header_still_accepts_variable_size_types() {
    let mut array_header = GcHeader {
        obj_type: GC_TYPE_ARRAY,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: 128, // arbitrary, > GC_HEADER_SIZE
    };
    assert!(
        unsafe { plausible_gc_header(&mut array_header as *mut GcHeader, true) },
        "variable-size type (array) with arbitrary size must be plausible"
    );

    let mut string_header = GcHeader {
        obj_type: GC_TYPE_STRING,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: 64,
    };
    assert!(
        unsafe { plausible_gc_header(&mut string_header as *mut GcHeader, true) },
        "variable-size type (string) with arbitrary size must be plausible"
    );
}

#[test]
fn test_plausible_gc_header_rejects_malloc_only_type_in_arena() {
    let mut fabricated = GcHeader {
        obj_type: crate::gc::GC_TYPE_NATIVE_HANDLE,
        gc_flags: GC_FLAG_ARENA,
        _reserved: 0,
        size: 32,
    };
    assert!(
        !unsafe { plausible_gc_header(&mut fabricated as *mut GcHeader, true) },
        "a malloc-only descriptor must never dispatch from arena payload bytes"
    );
}
