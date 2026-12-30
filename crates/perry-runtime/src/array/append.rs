//! Capacity growth shared by compiled appends and single-value push.
use super::*;

/// Shared continuation for source-level `a[a.length] = value`. The evaluated
/// key remains authoritative if the RHS changed length. Slow shapes use the
/// complete Set operation, including strictness and inherited setters.
/// `current` is the caller's binding value AFTER evaluating the RHS. Return
/// a healed head only if it still owns the evaluated receiver. Callers with
/// globals/captured bindings discard this result and retain forwarding.
#[inline(never)]
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_array_append_set(
    receiver: f64,
    index: f64,
    value: f64,
    strict: i32,
    current: f64,
) -> f64 {
    if let Some(arr) = admitted_append(receiver, index) {
        return append_admitted(arr, receiver, value, current);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let current = scope.root_nanbox_f64(current);
    let (_, current) = current
        .across_nanbox(|| crate::value::js_dyn_index_set_strict(receiver, index, value, strict));
    current
}

/// `receiver[index] = value` of a store that does not know its receiver is an
/// array: `Some(value)`, read again after a growth, when it is a plain append.
/// `None` leaves the receiver as it was, for the complete `[[Set]]`.
pub(crate) fn try_append(receiver: f64, index: f64, value: f64) -> Option<f64> {
    // SAFETY: the admission proves the live plain-array head.
    unsafe {
        let arr = admitted_append(receiver, index)?;
        Some(append_admitted(arr, receiver, value, value))
    }
}

/// `receiver[index] = value` where the element is a hole inside the array's
/// length and its store has the slot (`new Array(n)`, filled in any order).
/// Nothing on the prototype chain, no descriptor and no integrity level can
/// see or refuse the new element, so `[[Set]]` only writes the slot. `false`
/// leaves the receiver as it was. Allocates no managed object and runs no
/// program code.
pub(crate) fn try_fill_hole(receiver: f64, index: u32, value: f64) -> bool {
    // SAFETY: the admission proves the live plain-array head, and nothing
    // between it and the store allocates a managed object.
    unsafe {
        let Some(arr) = admitted_array(receiver) else {
            return false;
        };
        if index >= (*arr).length
            || index >= (*arr).capacity
            || std::ptr::read(array_elements_ptr(arr).add(index as usize)) != crate::value::TAG_HOLE
        {
            return false;
        }
        // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout
        // note and write barrier as part of the slot write.
        store_array_slot_resolved(arr, index as usize, value, array_object_flags_resolved(arr));
    }
    true
}

/// The append of [`js_array_append_set`] to the head [`admitted_append`] gave.
#[inline]
unsafe fn append_admitted(arr: *mut ArrayHeader, receiver: f64, value: f64, current: f64) -> f64 {
    let length = (*arr).length;
    let flags = array_object_flags_resolved(arr);
    let live = if length < (*arr).capacity {
        let pointer = crate::gc::layout_pointer_bearing_bits(value.to_bits());
        let layout = flags & (crate::gc::GC_LAYOUT_STATE_MASK | crate::gc::GC_LAYOUT_ALL_POINTERS);
        let kind_plain = flags
            & (crate::gc::GC_ARRAY_RAW_F64_LAYOUT
                | crate::gc::GC_ARRAY_RAW_F64_HOLES
                | crate::gc::GC_ARRAY_ELEMENT_SHAPE)
            == 0;
        let note_noop = kind_plain
            && (layout == 0
                || (!pointer && layout == crate::gc::GC_LAYOUT_POINTER_FREE)
                || (pointer && layout == 0xA000));
        if note_noop {
            let slot = array_elements_ptr(arr).add(length as usize);
            // GC_STORE_AUDIT(BARRIERED): a shared exact slot barrier below.
            std::ptr::write(slot, value.to_bits());
            crate::gc::runtime_write_barrier_resolved_slot(
                arr as usize,
                slot as usize,
                value.to_bits(),
            );
        } else {
            // Kind conversion, homogeneous element proof and layout changes
            // all stay here, shared across sites, before length is published.
            store_array_slot_resolved(arr, length as usize, value, flags);
        }
        (*arr).length = length + 1;
        crate::array::ek_note_published(arr, length as usize);
        arr
    } else {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver_root = scope.root_nanbox_f64(receiver);
        let current_root = scope.root_nanbox_f64(current);
        let live = grow(arr, length, value);
        let current = current_root.get_nanbox_f64();
        return if current.to_bits() == receiver_root.get_nanbox_f64().to_bits() {
            crate::value::js_nanbox_pointer(live as i64)
        } else {
            current
        };
    };
    if current.to_bits() == receiver.to_bits() {
        crate::value::js_nanbox_pointer(live as i64)
    } else {
        current
    }
}

#[inline]
unsafe fn admitted_append(receiver: f64, index: f64) -> Option<*mut ArrayHeader> {
    let arr = admitted_array(receiver)?;
    if value_bits_to_number(index.to_bits()) != Some((*arr).length as f64)
        || (*arr).length > (*arr).capacity
    {
        return None;
    }
    Some(arr)
}

/// The live head of a plain array that takes a new element by an ordinary
/// store: extensible, no element descriptors, no index on its prototypes.
#[inline]
unsafe fn admitted_array(receiver: f64) -> Option<*mut ArrayHeader> {
    let bits = receiver.to_bits();
    if bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    let header = crate::value::addr_class::try_read_gc_header(raw)?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        return None;
    }
    let arr = if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        clean_arr_ptr_mut(raw as *mut ArrayHeader)
    } else {
        raw as *mut ArrayHeader
    };
    if arr.is_null() {
        return None;
    }
    // The intrinsic prototype owns named methods and constructor, so its
    // descriptor/own-key shape also declines here, without an address lookup.
    const REJECT: u16 = crate::gc::OBJ_FLAG_FROZEN
        | crate::gc::OBJ_FLAG_SEALED
        | crate::gc::OBJ_FLAG_NO_EXTEND
        | crate::gc::GC_ARRAY_CUSTOM_PROTO;
    if array_object_flags_resolved(arr) & REJECT != 0
        || array_has_element_descriptors_resolved(arr)
        || PERRY_ARRAY_INDEX_FAST_PATH_INVALIDATED.load(std::sync::atomic::Ordering::Relaxed)
            & super::INDEX_INVALIDATED
            != 0
    {
        return None;
    }
    Some(arr)
}

#[cold]
#[inline(never)]
pub(super) unsafe fn grow(arr: *mut ArrayHeader, length: u32, value: f64) -> *mut ArrayHeader {
    // Most growth is served by the open nursery block (in place, or a young
    // copy) and cannot collect, so neither operand needs a root. Only a grow
    // that might collect pays for the handle scope below.
    let grown = super::push_pop::grow_backing::<false>(arr, length + 1);
    if !grown.is_null() {
        return store_after_grow(grown, length, value);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let _arr_handle = scope.root_raw_mut_ptr(arr);
    let value_handle = scope.root_nanbox_f64(value);

    let (arr, value) = value_handle.across_nanbox(|| js_array_grow(arr, length + 1));
    store_after_grow(arr, length, value)
}

/// The append half of [`grow`]: `arr` is the grown, resolved live head.
#[inline]
unsafe fn store_after_grow(arr: *mut ArrayHeader, length: u32, value: f64) -> *mut ArrayHeader {
    // SAFETY: the grow returned the resolved live array head and no
    // safepoint intervenes before the flag read/store.
    let flags = array_object_flags_resolved(arr);
    // GC_STORE_AUDIT(BARRIERED): the resolved store performs the layout note
    // and write barrier as part of the slot write.
    store_array_slot_resolved(arr, length as usize, value, flags);
    (*arr).length = length + 1;
    crate::array::ek_note_published(arr, length as usize);
    arr
}
