//! The live inline-slot bound and the `ObjectHeader` ABI revision.
//!
//! `ObjectHeader` used to carry a `field_count: u32` word. It was derivable
//! from the object's immutable ShapeId descriptor, and removing it together
//! with the equally derivable `object_type` word took the header from 32 bytes
//! to 24 (a two-slot object from 56 to 48). #8047 removed the remaining
//! derived keys mirror, taking the header to 16 and the object to 40 bytes.

use super::shapes;
use super::ObjectHeader;

/// Physical inline capacity, including exact-width declared layout births.
/// The GC allocation header already owns this fact; no floor or side record.
#[inline]
///
/// An arguments object (kinds 13/14) holds its three named slots inline and
/// its elements after them: its named inline capacity is 3, so a named key's
/// slot at or past 3 lives in the overflow, never on an element.
pub(crate) unsafe fn object_inline_capacity(obj: *const ObjectHeader) -> u32 {
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    if (*gc)._reserved & crate::gc::OBJ_FLAG_ARGUMENTS != 0 && arguments_named_capacity(obj) {
        return 3;
    }
    ((*gc).size as usize - crate::gc::GC_HEADER_SIZE - std::mem::size_of::<ObjectHeader>()) as u32
        / 8
}

/// Revision of the [`ObjectHeader`] ABI, paired with
/// `perry_ffi::OBJECT_HEADER_ABI_REVISION`.
///
/// `perry-ffi` is published to crates.io, and a wrapper compiled against an old
/// mirror linked against a new runtime reads the wrong header offsets with no
/// compile error. Bump this and the perry-ffi constant together on ANY change
/// to the header's size, field set, or field offsets; perry-ffi's
/// `object_header_abi_revision_matches_the_pinned_layout` (now actually run in
/// CI, see `test.yml`) fails otherwise.
///
/// * 1 — `{object_type, class_id, parent_class_id, field_count, keys_array, meta}`.
/// * 2 — `{class_id, parent_class_id, keys_array, meta}` (#8113).
/// * 3 — `{class_id, parent_class_id, meta}` (#8047).
#[unsafe(no_mangle)]
pub extern "C" fn perry_object_header_abi_revision() -> u32 {
    3
}

/// The authoritative live inline-slot bound (#8113: the replacement for the
/// deleted `ObjectHeader::field_count` word).
///
/// Zero for a receiver with no published descriptor. That is deliberately
/// fail-CLOSED: a bound of 0 rejects field writes instead of admitting an
/// unbounded one, and every runtime allocator publishes a descriptor before its
/// header escapes, so the zero case is a raw/synthetic fixture, not a live
/// object.
///
/// # A ShapeId -> count memo in front of this measured NULL (#8113)
///
/// The bound used to be one `u32` load off the header and is now a shape-table
/// probe, so a 64-way direct-mapped `ShapeId -> count` cache looked like the
/// obvious recovery. It was built, sabotage-tested, and measured on the
/// 19-program corpus against the same baseline: `retain` +4.26% vs +3.26%
/// WITHOUT it, `retain_wide` +4.46% vs +2.89%, `retain_wide1` +4.18% vs +2.61%,
/// `deeplist` +8.69% vs +8.20% — worse on four of the five rows that pay the
/// bound at all, better only on `shapes`. The memo pays its own TLS resolution
/// and a closure, which is most of what `state()` + a small `HashMap<u32, _>`
/// probe costs. It was deleted rather than left in as an unmeasured
/// configuration.
#[inline(always)]
pub unsafe fn object_live_slot_count(obj: *const ObjectHeader) -> u32 {
    // Reads the one field through the table's record instead of lifting the
    // whole ~48-byte descriptor to discard all but four bytes of it. This is
    // the bound consulted on essentially every property read and write, and
    // `shape_descriptor_for_word` was 10.1% of an isolated property-read loop.
    shapes::shape_live_inline_slot_count_of_receiver((shapes::object_shape_stamp(obj)).0)
        .unwrap_or(0)
}

/// C-ABI accessor for [`object_live_slot_count`], for out-of-runtime consumers
/// (`perry-ext-*`) that mirror `ObjectHeader` through `perry-ffi` and used to
/// read the deleted `field_count` word directly (#8113).
///
/// # Safety
/// `obj` must be a live `GC_TYPE_OBJECT` allocation or null.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_live_slot_count(obj: *const ObjectHeader) -> u32 {
    if obj.is_null() {
        return 0;
    }
    object_live_slot_count(obj)
}

/// Publish a new authoritative live-inline-slot bound.
///
/// #8113 MINT-THEN-STAMP. There is no longer a header word to fall back on, so
/// this must never leave the receiver without a descriptor, not even
/// transiently: `shape_descriptor_ensure_*` inserts into a `HashMap` and can
/// therefore collect, and a collection landing in a stamp-cleared window would
/// see a live bound of 0 and stop tracing the object's payload entirely.
///
/// The successor descriptor is minted while the PREDECESSOR is still stamped
/// (so a collection during the mint sees the old, still-correct bound — the
/// newly exposed slot has not been written yet), and publication is the single
/// `parent_class_id` store, which cannot collect.
///
/// Callers growing the traced range must invoke this before publishing the
/// pointer-bearing field value (#7154): mint → stamp → value-slot store.
#[inline]
pub(crate) unsafe fn set_object_live_slot_count(obj: *mut ObjectHeader, field_count: u32) {
    shapes::publish_object_live_slot_count(obj, field_count);
}

/// The words `obj`'s allocation holds after its header: P's capacity, which
/// is [`object_inline_capacity`] for every object but an arguments layout.
/// A caller that refused an arguments object at its entry reads this one.
#[inline(always)]
pub(crate) unsafe fn object_physical_capacity(obj: *const ObjectHeader) -> u32 {
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    ((*gc).size as usize - crate::gc::GC_HEADER_SIZE - std::mem::size_of::<ObjectHeader>()) as u32
        / 8
}

/// [`object_inline_capacity`]'s arguments arm, out of line so the ordinary
/// body stays P's: `true` when the flagged `obj` is on an arguments kind.
#[cold]
#[inline(never)]
unsafe fn arguments_named_capacity(obj: *const ObjectHeader) -> bool {
    let gc = crate::gc::header_from_trusted_user_ptr(obj.cast());
    (*gc).obj_type == crate::gc::GC_TYPE_OBJECT
        && crate::array::subclass_elements::arguments_inline_layout(obj)
}
