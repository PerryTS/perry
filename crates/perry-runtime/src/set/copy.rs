//! `new Set(set)`: the elements and the index of the source are copied as they
//! are, instead of one `next()` and one insert per element.
use super::store::alloc_store;
use super::*;

/// The source when walking `value` with its iterator would give exactly its
/// elements; see `map::copy::plain_source`. Runs no user code.
pub(super) fn plain_source(value: f64) -> Option<*const SetHeader> {
    use crate::object::map_set_subclass::{CollectionBacking, plain_collection_default_iteration};
    if crate::object::iterator_prototypes::set_iteration_not_pristine() {
        return None;
    }
    match plain_collection_default_iteration(value)? {
        CollectionBacking::Set(set) => Some(set),
        CollectionBacking::Map(_) => None,
    }
}

/// Copies all elements of `source` into `set`, which has none yet.
pub(super) fn copy_elements(
    set: crate::gc::RuntimeHandle<'_>,
    source: crate::gc::RuntimeHandle<'_>,
) {
    unsafe {
        let from = source.get_raw_const_ptr::<SetHeader>();
        if (*from).used == (*from).size {
            copy_dense(set.get_raw_mut_ptr(), from);
            return;
        }
        // The source has holes. A cursor may be walking it, so it stays as it
        // is and its live elements are inserted. An insert can collect.
        let mut i = 0;
        loop {
            let from = source.get_raw_const_ptr::<SetHeader>();
            if i >= (*from).used {
                return;
            }
            let element = ptr::read((*from).elements.add(i as usize));
            if element.to_bits() != SET_HOLE_VALUE_BITS {
                js_set_add(set.get_raw_mut_ptr(), element);
            }
            i += 1;
        }
    }
}

/// [`copy_elements`] of a source without holes: every element keeps its raw
/// index, and the index holds no address, so it is right for the copy too.
unsafe fn copy_dense(set: *mut SetHeader, from: *const SetHeader) {
    debug_assert_eq!((*set).used, 0);
    let used = (*from).used;
    if used == 0 {
        return;
    }
    // As in `ensure_capacity`: nothing moves between the allocation of the new
    // store and its publication.
    let _no_move = crate::gc::GcSuppressScope::new();
    let previous = (*set).store;
    let next = if used <= (*set).capacity {
        previous
    } else {
        alloc_store(used as usize)
    };
    ptr::copy_nonoverlapping((*from).elements, (*next).elements, used as usize);
    (*next).used = used as usize;
    if next != previous {
        // GC_STORE_AUDIT(BARRIERED): the published edge and every copied child
        // receive exact heap barriers, here and below.
        (*set).elements = (*next).elements;
        (*set).capacity = used;
        crate::gc::runtime_store_gc_ptr_slot(
            set as usize,
            std::ptr::addr_of_mut!((*set).store) as usize,
            next as usize,
        );
        // GC_STORE_AUDIT(POINTER_FREE): the retired store owns nothing: it never had an element.
        (*previous).elements = ptr::null_mut();
        (*previous).capacity = 0;
    }
    crate::gc::replay_old_parent_slot_range_barriers(
        next as usize,
        (*next).elements as *mut u64,
        used as usize,
    );
    (*set).size = used;
    (*set).used = used;
    index::copy_index(set, from);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_has_the_elements_of_its_source_and_an_index_of_its_own() {
        for removed in [0, 2] {
            let source = js_set_alloc(4);
            for i in 1..=50 {
                js_set_add(source, i as f64);
            }
            for i in 1..=removed {
                js_set_delete(source, 10.0 * i as f64);
            }
            let used = unsafe { (*source).used };
            let boxed = crate::value::js_nanbox_pointer(source as i64);
            assert!(plain_source(boxed).is_some(), "the direct copy is taken");
            let copy = js_set_from_iterable(boxed);
            unsafe {
                assert!(index::test_has_index(copy));
                assert_eq!((*source).used, used);
                assert_eq!(((*copy).size, (*copy).used), (50 - removed, 50 - removed));
            }
            js_set_add(copy, 99.0);
            js_set_delete(copy, 1.0);
            js_set_delete(source, 2.0);
            assert_eq!((js_set_has(source, 99.0), js_set_has(source, 1.0)), (0, 1));
            assert_eq!((js_set_has(copy, 2.0), js_set_has(copy, 1.0)), (1, 0));
            assert_eq!(js_set_has(copy, 10.0), i32::from(removed == 0));
        }
    }
}
