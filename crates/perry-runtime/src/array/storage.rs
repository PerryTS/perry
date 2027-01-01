//! Dense queues keep their live elements in a contiguous suffix of the allocation.
//!
//! `capacity` is the capacity remaining AFTER the front offset. The GC header
//! already records the allocation's byte size, so subtracting the remaining
//! capacity from its physical capacity recovers the offset. All length/capacity
//! bounds and sparse-index rules keep their usual meaning. No extra allocation,
//! metadata slot, header word, side table, or survivor copy is needed.
//!
//! An array's named properties live in a separate bag object
//! (`named_props.rs`), never in this slack. Only an owned key list
//! (`GC_ARRAY_KEY_ATTRS`) permanently reserves its first physical slot for
//! its attribute word, so its front offset is at least that reserve and an
//! empty-queue reset gives back everything else.
//!
//! GC layouts index the logical live range returned by `array_elements_ptr`.
//! Removing the front invalidates indexed masks, but preserves pointer-free and
//! all-pointer proofs. Surviving slots stay at the same addresses, so their
//! old-to-young barriers remain valid. Growth copies the logical range into a
//! new, unshifted allocation and replays its barriers normally.

use super::ArrayHeader;

#[inline]
pub(crate) unsafe fn array_physical_capacity(arr: *const ArrayHeader) -> usize {
    let header = (arr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    ((*header).size as usize - crate::gc::GC_HEADER_SIZE - std::mem::size_of::<ArrayHeader>()) / 8
}

/// Offset of logical element zero within the original inline backing store.
/// The caller must supply a live, forwarding-resolved real array.
#[inline]
pub(crate) unsafe fn array_front_offset(arr: *const ArrayHeader) -> usize {
    array_physical_capacity(arr) - (*arr).capacity as usize
}

/// Address of the logical element storage, including any lazy queue offset.
///
/// # Safety
/// `arr` must be a live, forwarding-resolved GC_TYPE_ARRAY. As with other GC
/// interior pointers, the result must not be retained across a safepoint.
#[inline]
pub unsafe fn array_elements_ptr(arr: *const ArrayHeader) -> *mut u64 {
    // Both headers occupy whole element words. Cancel the ArrayHeader
    // offset before scaling, retaining the allocation's word-floor padding
    // and the live front offset in one word-indexed address.
    const { assert!(crate::gc::GC_HEADER_SIZE % 8 == 0 && std::mem::size_of::<ArrayHeader>() % 8 == 0) };
    let header = (arr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    let end = (*header).size as usize / 8 - crate::gc::GC_HEADER_SIZE / 8;
    (arr as *mut u64).add(end - (*arr).capacity as usize)
}

/// Lower an array's `length` to `new_length`, writing `TAG_HOLE` into every
/// vacated slot that exists.
///
/// The runtime keeps `[length, capacity)` hole-filled: allocation fills the
/// whole capacity, growth copies into a hole-filled block, and every length
/// decrease goes through here. Emitted element reads rely on it: they bound an
/// index by `capacity`, and a slot past `length` must then read as a hole,
/// never as the value that used to live there. The same write also stops the
/// slack from retaining a removed element past its lifetime.
///
/// An over-long array (`length > capacity`, `new Array(n)` past the dense
/// threshold) has no slots past `capacity`; only `[new_length,
/// min(length, capacity))` is written.
///
/// # Safety
/// `arr` must be a live, forwarding-resolved GC_TYPE_ARRAY and
/// `new_length <= (*arr).length`.
pub(crate) unsafe fn array_truncate_length(arr: *mut ArrayHeader, new_length: u32) {
    let end = (*arr).length.min((*arr).capacity);
    if new_length < end {
        let elements = array_elements_ptr(arr);
        // GCCONC slice 3 (SATB): the truncated words leave the object (pop,
        // `length = n`, splice's vacated top): log them first while a cycle
        // marks (one byte load otherwise).
        crate::gc::satb_log_range(
            elements.add(new_length as usize) as *const u64,
            (end - new_length) as usize,
        );
        for i in new_length..end {
            // GC_STORE_AUDIT(POINTER_FREE): the slot leaves the live range when
            // `length` is lowered below; TAG_HOLE is not a heap pointer, so no
            // edge is written and no barrier applies.
            elements.add(i as usize).write(crate::value::TAG_HOLE);
        }
    }
    (*arr).length = new_length;
    // EK §3.1 `length = n` / `pop`: the prefix never covers a slot past the
    // new length (and resets with the last element).
    super::ek_lower_prefix(arr, new_length);
}

/// Append to a queue of the runtime, whose front [`shift_dense`] takes.
///
/// A queue that never empties walks through its allocation. An ordinary push
/// then replaces the array and leaves a forwarding stub, and a collection that
/// cannot move objects keeps each stub with the arena block around it. Here the
/// live elements move back to the front once at least as many slots are free
/// there, which costs no more than the shifts that freed them.
pub(crate) fn js_array_queue_push(arr: *mut ArrayHeader, value: f64) -> *mut ArrayHeader {
    if let Some(queue) = super::push_pop::direct_plain_push_receiver(arr) {
        // SAFETY: a live, unforwarded plain array.
        unsafe { reclaim_front(queue) };
    }
    super::js_array_push_f64(arr, value)
}

/// # Safety
/// `arr` is a live, forwarding-resolved plain array. Cannot collect.
unsafe fn reclaim_front(arr: *mut ArrayHeader) {
    let length = (*arr).length as usize;
    let front = array_front_offset(arr) - super::named_props::key_attrs_reserve(arr);
    let flags = super::header::array_object_flags_resolved(arr);
    let fixed =
        crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND;
    if length < (*arr).capacity as usize || front < length.max(1) || flags & fixed != 0 {
        return;
    }
    let from = array_elements_ptr(arr);
    let to = from.sub(front);
    crate::gc::satb_log_range(from as *const u64, length);
    // GC_STORE_AUDIT(BARRIERED): the dense-move finisher below translates the
    // dirty pages of the elements. `front >= length`: the ranges are disjoint.
    std::ptr::copy_nonoverlapping(from, to, length);
    for i in 0..length {
        // GC_STORE_AUDIT(POINTER_FREE): the vacated slots are slack now.
        from.add(i).write(crate::value::TAG_HOLE);
    }
    (*arr).capacity += front as u32;
    super::header_gc_slots::finish_array_dense_move_layout(arr, from, to, length, to, 0);
}

/// Whether [`shift_dense`] does what `Array.prototype.shift` does for `arr`:
/// no indexed accessor or descriptor, no indexed property on the prototype
/// chain, and new elements are allowed. Otherwise a shift can run user code
/// or fail at a hole.
///
/// # Safety
/// `arr` is a live, forwarding-resolved plain array. Cannot collect.
#[inline]
pub(crate) unsafe fn shift_is_dense(arr: *const ArrayHeader) -> bool {
    let fixed = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_NO_EXTEND;
    !crate::array::array_iteration_is_exotic(arr)
        && !(crate::object::prototype_chain::array_static_proto_recorded()
            && crate::array::array_custom_prototype(arr).is_some())
        && super::header::array_object_flags_resolved(arr) & fixed == 0
}

/// Remove one ordinary dense slot without relocating any surviving element.
/// Receiver/property checks happen before entry and nothing here can collect.
pub(crate) unsafe fn shift_dense(arr: *mut ArrayHeader) -> f64 {
    let front = array_front_offset(arr);
    let first = array_elements_ptr(arr);
    let bits = *first;
    // GCCONC slice 3 (SATB): the shifted-out word leaves the object.
    crate::gc::satb_log_range(first as *const u64, 1);
    // GC_STORE_AUDIT(BARRIERED): clearing a removed slot introduces no edge;
    // the live range and logical layout are updated below without a safepoint.
    first.write(crate::value::TAG_HOLE);
    (*arr).length -= 1;
    // EK §3.1 `shift`: old slot i + 1 is logical slot i now, so the prefix
    // drops by one (and resets with the last element).
    (*arr).ek_prefix = (*arr).ek_prefix.saturating_sub(1);
    super::element_shape::clear_element_shape(arr);
    if (*arr).length == 0 {
        // Return the consumed front to `capacity` — all of it except the
        // named-property reserve, which stays in front of logical slot 0
        // (`named_props.rs`).
        let reserve = super::named_props::key_attrs_reserve(arr);
        (*arr).capacity += (front - reserve) as u32;
        super::rebuild_array_layout(arr);
    } else {
        (*arr).capacity -= 1;
        let flags = super::header::array_object_flags_resolved(arr);
        let layout = flags & (crate::gc::GC_LAYOUT_STATE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS);
        if layout != crate::gc::GC_LAYOUT_POINTER_FREE
            && layout != (crate::gc::GC_LAYOUT_SIDE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS)
            && flags & crate::gc::GC_LAYOUT_STATE_MASK != 0
        {
            // Per-index masks described the old logical indices. UNKNOWN
            // traces all live slots; no survivor is reclassified here.
            crate::gc::layout_mark_unknown(arr.cast());
        }
    }
    if bits == crate::value::TAG_HOLE {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        f64::from_bits(bits)
    }
}
