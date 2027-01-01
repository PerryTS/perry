//! `new Map(map)`: the entries and the indexes of the source are copied as they
//! are, instead of one `next()` and one insert per entry.
use super::store::{alloc_store, note_index_bytes_changed};
use super::*;

/// The source when walking `value` with its iterator would give exactly its
/// entries: a plain Map that reads the intrinsic `@@iterator`, whose iterator
/// prototype never escaped to user code. Runs no user code.
pub(super) fn plain_source(value: f64) -> Option<*const MapHeader> {
    use crate::object::map_set_subclass::{CollectionBacking, plain_collection_default_iteration};
    if crate::object::iterator_prototypes::map_iteration_not_pristine() {
        return None;
    }
    match plain_collection_default_iteration(value)? {
        CollectionBacking::Map(map) => Some(map),
        CollectionBacking::Set(_) => None,
    }
}

/// Copies all entries of `source` into `map`, which has none yet.
pub(super) fn copy_entries(
    map: &crate::gc::RuntimeHandle<'_>,
    source: &crate::gc::RuntimeHandle<'_>,
) {
    unsafe {
        let (used, size) =
            source.with_const_ptr::<MapHeader, _>(|from| ((*from).used, (*from).size));
        if used == size {
            source.with_const_ptr(|from| map.with_mut_ptr(|dest| copy_dense(dest, from)));
            return;
        }
        // A cursor can be walking the source. Skip holes in place and reload
        // the source for each entry because insertion can collect.
        for i in 0..used {
            let pair = source.with_const_ptr::<MapHeader, _>(|from| {
                let entry = entries_ptr(from).add(i as usize * 2);
                let key = ptr::read(entry);
                (key.to_bits() != MAP_HOLE_KEY_BITS).then(|| (key, ptr::read(entry.add(1))))
            });
            if let Some((key, value)) = pair {
                map.with_mut_ptr(|map| js_map_set(map, key, value));
            }
        }
    }
}

/// [`copy_entries`] of a source without tombstones: every entry keeps its raw
/// index, so the indexes of the source are right for the copy too. Those by
/// address (`pointers`) name the same keys, and the GC rewrites each store's
/// own index when a key moves.
unsafe fn copy_dense(map: *mut MapHeader, from: *const MapHeader) {
    debug_assert_eq!((*map).used, 0);
    let used = (*from).used;
    if used == 0 {
        return;
    }
    // As in `ensure_capacity`: nothing moves between the allocation of the new
    // store and its publication.
    let _no_move = crate::gc::GcSuppressScope::new();
    let previous = (*map).store;
    let source = (*from).store;
    let next = if used <= (*map).capacity {
        previous
    } else {
        alloc_store(used as usize)
    };
    ptr::copy_nonoverlapping((*source).entries, (*next).entries, used as usize * 2);
    (*next).used = used as usize;
    let before = (*next).index_bytes();
    (*next).numeric = (*source).numeric.clone();
    (*next).strings = (*source).strings.clone();
    (*next).pointers = (*source).pointers.clone();
    (*next).array_epoch = (*source).array_epoch;
    (*next).arrays = (*source).arrays.clone();
    note_index_bytes_changed(before, (*next).index_bytes());
    if next != previous {
        // GC_STORE_AUDIT(BARRIERED): the published edge and every copied child
        // receive exact heap barriers, here and below.
        (*map).entries = (*next).entries;
        (*map).capacity = used;
        crate::gc::runtime_store_gc_ptr_slot(
            map as usize,
            std::ptr::addr_of_mut!((*map).store) as usize,
            next as usize,
        );
        // GC_STORE_AUDIT(POINTER_FREE): the retired store owns nothing: it never had an entry.
        (*previous).entries = ptr::null_mut();
        (*previous).capacity = 0;
    }
    crate::gc::replay_old_parent_slot_range_barriers(
        next as usize,
        (*next).entries as *mut u64,
        used as usize * 2,
    );
    (*map).size = used;
    (*map).used = used;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy_of(source: *const MapHeader) -> *mut MapHeader {
        let boxed = crate::value::js_nanbox_pointer(source as i64);
        assert!(plain_source(boxed).is_some(), "the direct copy is taken");
        js_map_from_iterable(boxed)
    }

    #[test]
    fn a_dense_copy_has_the_indexes_of_its_source_and_shares_nothing() {
        let source = js_map_alloc(4);
        for i in 0..100 {
            js_map_set(source, 3.0 * i as f64, i as f64);
        }
        let copy = copy_of(source);
        unsafe {
            assert_eq!(
                ((*copy).size, (*copy).used, (*copy).capacity),
                (100, 100, 100)
            );
            assert!((*(*copy).store).numeric.dense.is_some());
            assert_eq!((*(*copy).store).used, 100);
        }
        js_map_set(copy, 3.0, -1.0);
        js_map_set(copy, 1000.5, 5.0);
        js_map_delete(source, 6.0);
        for i in 0..100 {
            let key = 3.0 * i as f64;
            assert_eq!(js_map_get(copy, key), if i == 1 { -1.0 } else { i as f64 });
            if i != 2 {
                assert_eq!(js_map_get(source, key), i as f64);
            }
        }
        assert_eq!((js_map_size(copy), js_map_size(source)), (101, 99));
        assert_eq!(js_map_has(source, 1000.5), 0);
    }

    #[test]
    fn a_copy_leaves_the_tombstones_of_its_source_where_they_are() {
        let source = js_map_alloc(4);
        for i in 1..=20 {
            js_map_set(source, i as f64, i as f64);
        }
        js_map_delete(source, 5.0);
        js_map_delete(source, 20.0);
        let used = unsafe { (*source).used };
        assert_ne!(used, js_map_size(source));
        let copy = copy_of(source);
        unsafe {
            assert_eq!((*source).used, used);
            assert_eq!(((*copy).size, (*copy).used), (18, 18));
        }
        assert_eq!(js_map_has(copy, 5.0), 0);
        assert_eq!(js_map_get(copy, 19.0), 19.0);
    }

    #[test]
    fn an_empty_and_a_small_source() {
        let source = js_map_alloc(4);
        assert_eq!(js_map_size(copy_of(source)), 0);
        js_map_set(source, 7.0, 8.0);
        let copy = copy_of(source);
        unsafe { assert_eq!(((*copy).size, (*copy).capacity), (1, 4)) };
        assert_eq!(js_map_get(copy, 7.0), 8.0);
    }
}
