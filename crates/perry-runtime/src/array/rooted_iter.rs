//! The receiver of a loop that runs program code between element reads.
use super::*;

/// NaN-box an array header pointer as the JS `array` receiver value passed as
/// the 3rd/4th callback argument (`(element, index, array)` /
/// `(accumulator, currentValue, currentIndex, array)`). Per spec the callback
/// observes the original receiver object.
#[inline(always)]
pub(super) fn array_receiver_value(arr: *const ArrayHeader) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits())
}

#[inline(always)]
unsafe fn array_elements_ptr(arr: *const ArrayHeader) -> *const f64 {
    crate::array::array_elements_ptr(arr) as *const f64
}

#[inline(always)]
fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Root the receiver for a user-callback loop and re-derive the (possibly
/// moved) header + inline element base on every access. A callback can
/// allocate → trigger a MOVING collection → the array (elements are inline
/// after the header) relocates, and a hoisted `elements_ptr` then reads
/// from-space garbage (2026-07-02 audit, GC deep set). The alloc-point
/// direct minor currently forces a conservative non-moving cycle, which
/// masks this for allocation-triggered GC — but a manual `gc()` inside the
/// callback, and any future safepoint-driven copying cycle, do not.
/// Per-iteration cost is a TLS handle read + an offset add, dwarfed by the
/// callback dispatch itself.
pub(crate) struct RootedIterArray<'s> {
    handle: crate::gc::RuntimeHandle<'s>,
}

impl<'s> RootedIterArray<'s> {
    pub(crate) fn new(scope: &'s crate::gc::RuntimeHandleScope, arr: *const ArrayHeader) -> Self {
        Self {
            handle: scope.root_nanbox_f64(array_receiver_value(arr)),
        }
    }

    /// The live receiver value to pass to the callback (spec: the callback
    /// observes the original receiver object — at its CURRENT address).
    #[inline(always)]
    pub(crate) fn receiver(&self) -> f64 {
        array_receiver_value(self.arr())
    }

    #[inline(always)]
    pub(crate) fn arr(&self) -> *const ArrayHeader {
        let rooted =
            (self.handle.get_nanbox_u64() & crate::value::POINTER_MASK) as *const ArrayHeader;
        // Every constructor call receives the
        // non-null head of a genuine Array that `clean_arr_ptr` resolved, after
        // Buffer/TypedArray dispatch.  The handle is then either rewritten by
        // moving GC to another live Array or still points at an Array-growth
        // forwarding stub.  Therefore the ordinary (non-forwarded) case can
        // read its already-proved header directly instead of re-entering
        // `clean_arr_ptr`'s allocator/registry ownership classifier for every
        // callback argument and element access.
        //
        // Growth is the exceptional case that a GC root cannot heal itself:
        // `js_array_grow` leaves aliases pointing at the old stub.  Keep the
        // full resolver there so forwarding-chain validation and compression
        // retain their existing corruption defenses.
        let live = unsafe {
            let header =
                (rooted as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
            if crate::gc_type_is_array!((*header).obj_type)
                && (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            {
                rooted
            } else {
                clean_arr_ptr(rooted)
            }
        };
        if live != rooted {
            // Array growth and moving GC leave forwarding stubs behind. Keep
            // the root current so subsequent loop iterations do not inspect
            // the stub's overwritten length/capacity word as an ArrayHeader.
            self.handle.set_nanbox_f64(array_receiver_value(live));
        }
        live
    }

    /// The element at `index` of the resolved head `arr` when it lies in the
    /// dense prefix: a plain stored element, whatever else the array holds.
    #[inline(always)]
    unsafe fn dense_slot(arr: *const ArrayHeader, index: u32) -> Option<f64> {
        crate::array::element_kind::ek_debug_verify_read(arr, index as usize);
        (index < (*arr).ek_prefix && index < (*arr).length)
            .then(|| *array_elements_ptr(arr).add(index as usize))
    }

    /// The stored slot at `index` of `arr`, `TAG_HOLE` included. `None` past the
    /// end of the array or of its storage, and where a descriptor has a say.
    #[inline(always)]
    unsafe fn stored_slot(arr: *const ArrayHeader, index: u32) -> Option<f64> {
        let stored = index < (*arr).length
            && index < (*arr).capacity
            && !array_has_element_descriptors_resolved(arr);
        stored.then(|| *array_elements_ptr(arr).add(index as usize))
    }

    /// `HasProperty(index)`, then `Get(index)`, of the array as it is now; `None`
    /// for an absent index.
    ///
    /// # Safety
    /// The receiver is the genuine Array passed to [`Self::new`].
    #[inline(always)]
    pub(crate) unsafe fn present(&self, index: u32) -> Option<f64> {
        let arr = self.arr();
        if let Some(slot) = Self::dense_slot(arr, index) {
            return Some(slot);
        }
        self.present_beyond_prefix(arr, index)
    }

    #[inline(never)]
    unsafe fn present_beyond_prefix(&self, arr: *const ArrayHeader, index: u32) -> Option<f64> {
        match Self::stored_slot(arr, index) {
            Some(slot) if slot.to_bits() != crate::value::TAG_HOLE => Some(slot),
            // Neither a hole nor an index past the end is an own element.
            slot if (slot.is_some() || index >= (*arr).length)
                && !array_index_fast_path_invalid_for(array_object_flags_resolved(arr)) =>
            {
                None
            }
            // HasProperty can run program code: the array is resolved again.
            _ => crate::array::array_spec_has_index(self.arr(), index)
                .then(|| crate::array::array_spec_get(self.arr(), index)),
        }
    }

    /// The first present element in `from..end` of the array as it is now, and
    /// its index. No program code runs between two holes of a run, so what they
    /// inherit is asked once per run.
    ///
    /// # Safety
    /// The receiver is the genuine Array passed to [`Self::new`].
    pub(crate) unsafe fn next_present(&self, from: u32, end: u32) -> Option<(u32, f64)> {
        let mut index = from;
        while index < end {
            let arr = self.arr();
            if let Some(slot) = Self::dense_slot(arr, index) {
                return Some((index, slot));
            }
            let stored = end.min((*arr).length).min((*arr).capacity);
            if index < stored
                && !array_has_element_descriptors_resolved(arr)
                && !array_index_fast_path_invalid_for(array_object_flags_resolved(arr))
            {
                for at in index..stored {
                    let slot = *array_elements_ptr(arr).add(at as usize);
                    if slot.to_bits() != crate::value::TAG_HOLE {
                        return Some((at, slot));
                    }
                }
                index = stored;
                continue;
            }
            if let Some(value) = self.present_beyond_prefix(arr, index) {
                return Some((index, value));
            }
            index += 1;
        }
        None
    }

    /// `Get(index)` of the array as it is now, for a walk that keeps the length
    /// it started with.
    ///
    /// # Safety
    /// The receiver is the genuine Array passed to [`Self::new`].
    #[inline(always)]
    pub(crate) unsafe fn get(&self, index: u32) -> f64 {
        let arr = self.arr();
        if let Some(slot) = Self::dense_slot(arr, index) {
            return slot;
        }
        self.get_beyond_prefix(arr, index)
    }

    #[inline(never)]
    unsafe fn get_beyond_prefix(&self, arr: *const ArrayHeader, index: u32) -> f64 {
        match Self::stored_slot(arr, index) {
            Some(slot) if slot.to_bits() != crate::value::TAG_HOLE => slot,
            // Neither a hole nor an index past the end is an own element.
            slot if (slot.is_some() || index >= (*arr).length)
                && !array_index_fast_path_invalid_for(array_object_flags_resolved(arr)) =>
            {
                undefined_value()
            }
            _ => crate::array::array_spec_get(self.arr(), index),
        }
    }
}

#[cfg(test)]
mod rooted_iter_array_tests {
    use super::*;

    #[test]
    fn forwarded_array_observes_shrunk_length_during_callback_iteration() {
        unsafe {
            let mut arr = js_array_alloc(3);
            arr = js_array_push_f64(arr, 1.0);
            arr = js_array_push_f64(arr, 2.0);
            arr = js_array_push_f64(arr, 3.0);

            let scope = crate::gc::RuntimeHandleScope::new();
            let rooted = RootedIterArray::new(&scope, arr);
            let mut live_arr = js_array_grow(arr, (*arr).capacity + 1);
            assert_ne!(live_arr, arr);
            let _removed = js_array_splice(live_arr, 1, 1, std::ptr::null(), 0, &mut live_arr);

            assert_eq!((*live_arr).length, 2);
            assert_eq!(rooted.arr(), clean_arr_ptr(live_arr));
            assert_eq!(rooted.get(1), 3.0);
            assert_eq!(rooted.get(2).to_bits(), crate::value::TAG_UNDEFINED);
            assert_eq!(rooted.present(2), None);
        }
    }
}
