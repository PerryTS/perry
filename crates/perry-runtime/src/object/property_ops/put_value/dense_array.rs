//! Numeric-key PutValue on an Array element: an existing one, a hole inside
//! the length, or the next one. The Array's live header and slot supply the
//! proof, through the ordinary dense setter's guards; no key conversion,
//! handle scope or descriptor walk on a hit.

use crate::value::{POINTER_MASK, POINTER_TAG, TAG_MASK};

#[inline]
pub(super) fn try_set(target: f64, key: f64, value: f64, receiver: f64) -> Option<f64> {
    let bits = target.to_bits();
    if bits != receiver.to_bits() || bits & TAG_MASK != POINTER_TAG {
        return None;
    }
    let addr = (bits & POINTER_MASK) as usize;
    let header = unsafe { crate::value::addr_class::try_read_gc_header(addr) }?;
    if crate::gc_type_is_not_array!(header.obj_type) {
        // An integer-indexed exotic object (a typed array, a Uint8Array
        // buffer or a Node Buffer) answers every Number key itself, including -0, 1.5 and
        // NaN, which are dropped: its numeric [[Set]] precedes ToPropertyKey.
        if crate::gc::is_typed_array_type(header.obj_type)
            || crate::gc::is_uint8array_buffer_type(header.obj_type)
            || header.obj_type & !0x20 == crate::gc::GC_TYPE_BUFFER
        {
            return crate::typedarray_props::typed_array_store_number_key(addr, key, value);
        }
        return None;
    }
    // Only a Number key: objects, strings, Symbols and BigInts retain their
    // complete ToPropertyKey path. This decoder also rejects a ClassRef that
    // shares INTERNAL_WORD_TAG with a boxed integer.
    let index = crate::array::value_bits_to_number(key.to_bits())?;
    if !(index >= 0.0 && index < u32::MAX as f64 && index.fract() == 0.0) {
        return None;
    }
    // A grown array may be named by its old head: find the live one once.
    let mut array = addr as *mut crate::array::ArrayHeader;
    let mut target = target;
    if header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
        // SAFETY: `header` is the one read from `addr` above.
        array = unsafe { crate::array::clean_headed_arr_ptr(array, header) } as *mut _;
        if array.is_null() {
            return None;
        }
        target = crate::value::js_nanbox_pointer(array as i64);
    }
    // Neither helper before the append allocates a managed object or runs
    // program code. A miss leaves the receiver untouched; frozen/descriptor-bearing
    // Arrays and prototype-sensitive writes keep PutValue's Throw flag. A
    // general value still gets the helper's layout note and write barrier.
    if index < f64::from(unsafe { (*array).length }) {
        let index = index as u32;
        let stored = crate::array::try_strict_dense_index_set(array, index, value).is_some()
            || crate::array::try_fill_hole(target, index, value);
        return stored.then_some(value);
    }
    crate::array::try_append(target, key, value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::array::{js_array_from_f64, js_array_get_f64};

    fn array(values: &[f64]) -> (*mut crate::array::ArrayHeader, f64) {
        let ptr = js_array_from_f64(values.as_ptr(), values.len() as u32);
        (ptr, crate::value::js_nanbox_pointer(ptr as i64))
    }

    #[test]
    fn numeric_key_put_value_does_not_allocate_property_keys() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let values = vec![0.0; 128];
        let (ptr, boxed) = array(&values);
        let allocated = crate::arena::arena_live_allocated_bytes();
        for index in 0..128 {
            let value = index as f64 + 1.0;
            assert_eq!(
                super::super::js_put_value_set(boxed, index as f64, value, boxed, 1),
                value
            );
            assert_eq!(js_array_get_f64(ptr, index), value);
        }
        assert_eq!(
            crate::arena::arena_live_allocated_bytes(),
            allocated,
            "existing numeric-key element overwrites must not materialize String keys"
        );
    }

    #[test]
    fn numeric_key_put_value_appends_without_a_property_key() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let ptr = crate::array::js_array_alloc(128);
        let boxed = crate::value::js_nanbox_pointer(ptr as i64);
        let allocated = crate::arena::arena_live_allocated_bytes();
        for index in 0..128 {
            let value = f64::from(index) + 0.5;
            assert_eq!(
                super::super::js_put_value_set(boxed, f64::from(index), value, boxed, 1),
                value
            );
            assert_eq!(js_array_get_f64(ptr, index), value);
        }
        assert_eq!(crate::array::js_array_length(ptr), 128);
        assert_eq!(
            crate::arena::arena_live_allocated_bytes(),
            allocated,
            "an append within the capacity must not materialize a String key"
        );
    }

    #[test]
    fn numeric_key_put_value_fills_holes_without_a_property_key() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let ptr = crate::array::js_array_alloc_with_length(128);
        let boxed = crate::value::js_nanbox_pointer(ptr as i64);
        let allocated = crate::arena::arena_live_allocated_bytes();
        for index in (0..128).rev() {
            let value = f64::from(index) + 0.5;
            assert_eq!(
                super::super::js_put_value_set(boxed, f64::from(index), value, boxed, 1),
                value
            );
            assert_eq!(js_array_get_f64(ptr, index), value);
        }
        assert_eq!(crate::array::js_array_length(ptr), 128);
        assert_eq!(
            crate::arena::arena_live_allocated_bytes(),
            allocated,
            "filling a hole must not materialize a String key"
        );
    }

    #[test]
    fn a_hole_is_not_filled_where_the_store_can_be_seen_or_refused() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let holes = || {
            let ptr = crate::array::js_array_alloc_with_length(4);
            (ptr, crate::value::js_nanbox_pointer(ptr as i64))
        };
        for flag in [
            crate::gc::OBJ_FLAG_FROZEN,
            crate::gc::OBJ_FLAG_SEALED,
            crate::gc::OBJ_FLAG_NO_EXTEND,
            crate::gc::GC_ARRAY_CUSTOM_PROTO,
        ] {
            let (ptr, boxed) = holes();
            unsafe {
                let header = (ptr as *mut u8)
                    .sub(crate::gc::GC_HEADER_SIZE)
                    .cast::<crate::gc::GcHeader>();
                (*header)._reserved |= flag;
            }
            assert!(!crate::array::try_fill_hole(boxed, 1, 9.0));
        }
        let (ptr, boxed) = holes();
        assert!(!crate::array::try_fill_hole(boxed, 4, 9.0), "past the end");
        assert!(crate::array::try_fill_hole(boxed, 1, 9.0));
        assert!(!crate::array::try_fill_hole(boxed, 1, 8.0), "no hole");
        assert_eq!(js_array_get_f64(ptr, 1), 9.0);
        crate::object::set_property_attrs(
            ptr as usize,
            "2".to_string(),
            crate::object::PropertyAttrs::new(false, true, true),
        );
        assert!(!crate::array::try_fill_hole(boxed, 0, 9.0));
        let (_, intercepted) = holes();
        let saved = crate::array::test_swap_array_index_fast_path_invalidated(u8::MAX);
        let filled = crate::array::try_fill_hole(intercepted, 1, 9.0);
        crate::array::test_swap_array_index_fast_path_invalidated(saved);
        assert!(!filled, "an index on a prototype may intercept the store");
        let object = crate::object::js_object_alloc(0, 0);
        let object = crate::value::js_nanbox_pointer(object as i64);
        assert!(!crate::array::try_fill_hole(object, 0, 9.0));
    }

    #[test]
    fn an_append_is_refused_to_every_receiver_that_can_reject_it() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        for flag in [
            crate::gc::OBJ_FLAG_FROZEN,
            crate::gc::OBJ_FLAG_SEALED,
            crate::gc::OBJ_FLAG_NO_EXTEND,
            crate::gc::GC_ARRAY_CUSTOM_PROTO,
        ] {
            let (ptr, boxed) = array(&[1.0]);
            unsafe {
                let header = (ptr as *mut u8)
                    .sub(crate::gc::GC_HEADER_SIZE)
                    .cast::<crate::gc::GcHeader>();
                (*header)._reserved |= flag;
            }
            assert!(crate::array::try_append(boxed, 1.0, 9.0).is_none());
            assert_eq!(crate::array::js_array_length(ptr), 1);
        }
        let (ptr, boxed) = array(&[1.0]);
        for index in [0.0, 2.0, -1.0, 1.5, f64::NAN, f64::from(u32::MAX)] {
            assert!(crate::array::try_append(boxed, index, 9.0).is_none());
        }
        crate::object::set_property_attrs(
            ptr as usize,
            "length".to_string(),
            crate::object::PropertyAttrs::new(false, false, false),
        );
        assert!(crate::array::try_append(boxed, 1.0, 9.0).is_none());
        let object = crate::object::js_object_alloc(0, 0);
        let object = crate::value::js_nanbox_pointer(object as i64);
        assert!(crate::array::try_append(object, 0.0, 9.0).is_none());
        let (_, intercepted) = array(&[1.0]);
        let saved = crate::array::test_swap_array_index_fast_path_invalidated(u8::MAX);
        let refused = crate::array::try_append(intercepted, 1.0, 9.0).is_none();
        crate::array::test_swap_array_index_fast_path_invalidated(saved);
        assert!(
            refused,
            "an indexed key on a prototype may intercept the store"
        );
        assert_eq!(crate::array::js_array_length(ptr), 1);
    }

    #[test]
    fn dense_put_value_guard_preserves_key_receiver_and_descriptor_semantics() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_gc = crate::gc::GcSuppressScope::new();
        let (ptr, boxed) = array(&[10.0, 20.0]);
        let (_, other) = array(&[30.0]);
        for key in [-1.0, 0.5, f64::NAN, f64::INFINITY, u32::MAX as f64] {
            assert!(try_set(boxed, key, 99.0, boxed).is_none());
        }
        assert!(try_set(boxed, 0.0, 99.0, other).is_none());
        assert_eq!(js_array_get_f64(ptr, 0), 10.0);
        assert!(try_set(boxed, -0.0, 11.0, boxed).is_some());
        let int_key = f64::from_bits(crate::value::INTERNAL_WORD_TAG | 1);
        assert!(try_set(boxed, int_key, 22.0, boxed).is_some());
        assert_eq!(js_array_get_f64(ptr, 0), 11.0);
        assert_eq!(js_array_get_f64(ptr, 1), 22.0);
        assert!(
            try_set(boxed, 3.0, 99.0, boxed).is_none(),
            "a gap keeps ordinary Set"
        );
        let hole =
            crate::value::js_nanbox_pointer(crate::array::js_array_alloc_with_length(1) as i64);
        assert!(try_set(hole, 0.0, 99.0, hole).is_some());
        assert!(
            try_set(hole, 1.0, 98.0, hole).is_some(),
            "the next element is appended"
        );
        unsafe {
            let header = (ptr as *mut u8)
                .sub(crate::gc::GC_HEADER_SIZE)
                .cast::<crate::gc::GcHeader>();
            let saved = (*header)._reserved;
            (*header)._reserved |= crate::gc::OBJ_FLAG_FROZEN;
            assert!(try_set(boxed, 0.0, 99.0, boxed).is_none());
            (*header)._reserved = saved;
            // An element descriptor is a key of the array's named layout.
            crate::object::set_property_attrs(
                ptr as usize,
                "1".to_string(),
                crate::object::PropertyAttrs::new(false, true, true),
            );
            assert!(crate::array::array_has_element_descriptors(ptr));
            assert!(try_set(boxed, 0.0, 99.0, boxed).is_none());
        }
        assert_eq!(
            js_array_get_f64(ptr, 0),
            11.0,
            "refusals leave the slot alone"
        );
    }
}
