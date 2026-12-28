//! Slots of the arrays the runtime makes for itself: the counters and guards
//! of the Promise combinators and the resolving functions. No program value
//! names such an array, so it has a fixed length and no holes, descriptors,
//! or frozen flag, and it is never grown (a grown array leaves a forwarding
//! stub). The caller reads its address from a root or a traced slot after the
//! last call that could collect.

use super::ArrayHeader;
use super::header::*;

/// Whether `arr` is what this module's accessors require.
#[cfg(debug_assertions)]
unsafe fn is_private(arr: *const ArrayHeader, index: u32) -> bool {
    let header =
        &*((arr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader);
    header.obj_type == crate::gc::GC_TYPE_ARRAY
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && index < (*arr).length.min((*arr).capacity)
}

/// Slot `index` of a private array.
///
/// # Safety
/// `arr` is the current address of a private array and `index` is in bounds.
#[inline(always)]
pub(crate) unsafe fn private_slot(arr: *const ArrayHeader, index: u32) -> f64 {
    #[cfg(debug_assertions)]
    debug_assert!(is_private(arr, index));
    *array_elements_ptr(arr).add(index as usize).cast::<f64>()
}

/// Replace the number in slot `index` of a private array by another number.
/// Neither word is a reference, so there is no edge to record, and the slot
/// keeps the layout its first store noted.
///
/// # Safety
/// As [`private_slot`]; the slot holds a number that an ordinary store wrote.
#[inline(always)]
pub(crate) unsafe fn set_private_number(arr: *mut ArrayHeader, index: u32, value: f64) {
    #[cfg(debug_assertions)]
    debug_assert!(!crate::gc::layout_pointer_bearing_bits(
        private_slot(arr, index).to_bits()
    ));
    // GC_STORE_AUDIT(POINTER_FREE): a number over a number.
    array_elements_ptr(arr)
        .add(index as usize)
        .cast::<f64>()
        .write(value);
}

/// A new array of `len` slots that all hold `undefined`. Its first slot takes
/// the ordinary store, which gives the array the layout of a list that holds
/// `undefined`; the same word in the other slots changes nothing more.
pub(crate) fn undefined_array(len: u32) -> *mut ArrayHeader {
    let arr = super::js_array_alloc(len);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    unsafe {
        (*arr).length = len;
        if len > 0 {
            super::js_array_set_f64(arr, 0, undefined);
            let slots = array_elements_ptr(arr).cast::<f64>();
            for i in 1..len as usize {
                // GC_STORE_AUDIT(INIT): a fresh array, a word that is no reference.
                slots.add(i).write(undefined);
            }
            super::ek_birth_prefix(arr, len);
        }
    }
    arr
}

/// Element `index` of a list the runtime holds: a slot below the plain
/// prefix is a plain data element, anything else is an ordinary read.
///
/// # Safety
/// `arr` is a live array address read after the last call that could collect.
#[inline(always)]
pub(crate) unsafe fn listed_element(arr: *const ArrayHeader, index: u32) -> f64 {
    let header =
        &*((arr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader);
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0 && index < (*arr).ek_prefix {
        return *array_elements_ptr(arr).add(index as usize).cast::<f64>();
    }
    super::js_array_get_f64(arr, index)
}

/// `values[index] = value` in the list a combinator collects its results in:
/// a plain array the program sees only once every slot is written, which can
/// have grown (its old address then forwards) when it was filled by steps.
///
/// # Safety
/// As [`listed_element`].
#[inline]
pub(crate) unsafe fn set_collected(arr: *mut ArrayHeader, index: u32, value: f64) {
    let header =
        &*((arr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader);
    if header.obj_type == crate::gc::GC_TYPE_ARRAY
        && header.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && header._reserved & crate::gc::OBJ_FLAG_FROZEN == 0
        && index < (*arr).length.min((*arr).capacity)
    {
        // GC_STORE_AUDIT(BARRIERED): the resolved store notes the layout and
        // emits the slot barrier.
        super::header_gc_slots::store_array_slot_resolved(
            arr,
            index as usize,
            value,
            header._reserved,
        );
        return;
    }
    super::js_array_set_f64(arr, index, value);
}

#[cfg(test)]
#[path = "private_slots_tests.rs"]
mod tests;
