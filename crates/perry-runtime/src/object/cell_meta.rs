//! The cell metadata edge: where an exotic cell keeps its `ObjectMeta`
//! pointer, and whether it has one at all.
//!
//! Split out of `object/mod.rs` for the 2000-line cap. Object, Error, Map,
//! Set, RegExp, Promise and Date answer `cell_meta_slot`; anything else
//! returns `None` and keeps its existing side table.

use super::*;

/// Fetch-or-allocate the per-object meta record. Caller must have already
/// established that `obj` is a live `GC_TYPE_OBJECT` allocation
/// (see `prototype_chain::meta_capable_object`).
/// The metadata edge of ANY cell that has one, addressed uniformly.
///
/// #6759 phase 1 (header unification). Cell types declare their fields
/// independently — there is no shared header prefix — so "does this cell own an
/// `ObjectMeta`?" had no single answer and every caller had to know it was
/// holding an `ObjectHeader` before it could ask. That is why per-object state
/// for the exotic types accumulated in side tables keyed by address instead:
/// there was nowhere on the cell to put it.
///
/// This is the one path the migration needs. It returns `None` for a cell type
/// that has no metadata edge yet, so callers degrade to their existing side
/// table rather than mis-reading another layout's bytes as a pointer.
///
/// Every exotic cell type now answers this: Object, Error, Map, Set, RegExp,
/// Promise and Date. Anything else (Temporal, the typed-array views) returns
/// `None` and keeps its existing storage.
pub(crate) unsafe fn cell_meta_slot(user_ptr: usize) -> Option<*mut *mut ObjectMeta> {
    // Canonical validated read rather than an open-coded magnitude test:
    // `try_read_gc_header` applies `is_plausible_heap_addr` AND rejects
    // small-buffer slab addresses, which are heap-plausible but carry no
    // GcHeader — reading one classifies the previous slab entry's bytes as a
    // type tag.
    let Some(gc_hdr) = crate::value::addr_class::try_read_gc_header(user_ptr) else {
        return None;
    };
    cell_meta_slot_for_header(user_ptr, gc_hdr)
}

/// [`cell_meta_slot`] for a caller that already holds `user_ptr`'s header
/// from `try_read_gc_header`.
///
/// # Safety
/// `gc_hdr` is `try_read_gc_header(user_ptr)`'s answer, read in this scope.
#[inline]
pub(crate) unsafe fn cell_meta_slot_for_header(
    user_ptr: usize,
    gc_hdr: &crate::gc::GcHeader,
) -> Option<*mut *mut ObjectMeta> {
    match gc_hdr.obj_type {
        ty @ crate::gc_object_type_pat!() => Some(crate::meta_slot_of!(
            crate::meta_obj_from_type!(user_ptr as *mut ObjectHeader, ty)
        )),
        crate::gc::GC_TYPE_ERROR => {
            Some(&mut (*(user_ptr as *mut crate::error::ErrorHeader)).meta as *mut *mut ObjectMeta)
        }
        crate::gc::GC_TYPE_MAP => {
            Some(&mut (*(user_ptr as *mut crate::map::MapHeader)).meta as *mut *mut ObjectMeta)
        }
        crate::gc::GC_TYPE_SET => {
            Some(&mut (*(user_ptr as *mut crate::set::SetHeader)).meta as *mut *mut ObjectMeta)
        }

        crate::gc::GC_TYPE_PROMISE => {
            Some(&mut (*(user_ptr as *mut crate::promise::Promise)).meta as *mut *mut ObjectMeta)
        }
        crate::gc::GC_TYPE_DATE_CELL => {
            Some(&mut (*(user_ptr as *mut crate::date::DateCell)).meta as *mut *mut ObjectMeta)
        }
        crate::gc::GC_TYPE_TEMPORAL => Some(
            &mut (*(user_ptr as *mut crate::temporal::TemporalCell)).meta as *mut *mut ObjectMeta,
        ),
        // Anything still without a metadata edge answers absence rather than
        // mis-reading its own layout as a pointer.
        _ => None,
    }
}

/// Does `user_ptr` name a cell that can own an `ObjectMeta`? (Exercised by
/// the error-cell tests; production code asks `cell_meta_slot` directly.)
#[cfg(test)]
pub(crate) unsafe fn cell_has_meta_edge(user_ptr: usize) -> bool {
    cell_meta_slot(user_ptr).is_some()
}

/// The named-property bag for a cell that has no inline slot layout of its own,
/// creating it on first write.
///
/// #6759 phase 1. An `ErrorHeader` (and the other exotic cells) cannot hold
/// named properties inline, so they lived in tables keyed by the owner's
/// ADDRESS — `ERROR_USER_PROPS` and friends — which cost four GC hooks
/// (rekey-on-evacuation, finalize, dead-sweep, root scanner) and carried a
/// standing hazard: a recycled address inherits the previous tenant's
/// properties.
///
/// The bag is an ordinary object hanging off `ObjectMeta.expando`, so it is an
/// ordinary child edge — it moves with its owner, dies with its owner, and
/// keeps ECMA-262 insertion order for free because that is what an object's
/// `keys_array` already does.
pub(crate) unsafe fn cell_expando_ensure(user_ptr: usize) -> Option<*mut ObjectHeader> {
    let meta = object_meta_ensure_for_cell(user_ptr, MetaReason::CellExpando)?;
    if (*meta).expando != 0 {
        return Some(
            crate::value::JSValue::from_bits((*meta).expando).as_pointer::<ObjectHeader>()
                as *mut ObjectHeader,
        );
    }
    // `js_object_alloc` allocates and can move the owner, so re-resolve the
    // meta record from the rooted address afterwards.
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_raw_mut_ptr(user_ptr as *mut u8);
    let bag = js_object_alloc(0, 0);
    let user_ptr = owner.get_raw_mut_ptr::<u8>() as usize;
    let meta = object_meta_ensure_for_cell(user_ptr, MetaReason::CellExpando)?;
    if (*meta).expando != 0 {
        return Some(
            crate::value::JSValue::from_bits((*meta).expando).as_pointer::<ObjectHeader>()
                as *mut ObjectHeader,
        );
    }
    store_expando(meta, bag);
    Some(bag)
}

/// Hang `bag` off the metadata record `meta`.
unsafe fn store_expando(meta: *mut ObjectMeta, bag: *mut ObjectHeader) {
    let boxed = crate::value::js_nanbox_pointer(bag as i64).to_bits();
    crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).expando) as *const u64);
    // GC_STORE_AUDIT(BARRIERED): metadata-record slot store + object barrier.
    (*meta).expando = boxed;
    crate::gc::runtime_write_barrier_slot(
        meta as usize,
        &(*meta).expando as *const _ as usize,
        boxed,
    );
}

/// Give the cell `user_ptr`, if it has no bag yet, one born holding `entries`
/// as its own enumerable data properties, in order: the bag that setting the
/// same keys one at a time through [`cell_expando_ensure`] builds, without the
/// intermediate shapes. False, and nothing is stored, when the cell already
/// has a bag or cannot own one: the caller then sets the keys one at a time.
///
/// # Safety
/// The caller holds a [`crate::gc::GcSuppressScope`], `user_ptr` is a live
/// cell, and `entries` is not empty and its keys are distinct.
#[must_use]
pub(crate) unsafe fn cell_expando_birth(user_ptr: usize, entries: &[(&str, f64)]) -> bool {
    let Some(meta) = object_meta_ensure_for_cell(user_ptr, MetaReason::CellExpando) else {
        return false;
    };
    if (*meta).expando != 0 {
        return false;
    }
    store_expando(meta, super::alloc::object_alloc_bag_with_keys(entries));
    true
}

/// The existing bag, or `None` when the owner never took one. Never allocates,
/// so it is safe on read paths.
pub(crate) unsafe fn cell_expando_get(user_ptr: usize) -> Option<*mut ObjectHeader> {
    let slot = cell_meta_slot(user_ptr)?;
    let meta = *slot;
    if meta.is_null() || (*meta).expando == 0 {
        return None;
    }
    Some(
        crate::value::JSValue::from_bits((*meta).expando).as_pointer::<ObjectHeader>()
            as *mut ObjectHeader,
    )
}

/// Does a Map, Set or Date cell own a property or its own `[[Prototype]]`?
/// Without either the cell reads every key it is asked for from its family's
/// intrinsic prototype. The one receiver proof behind
/// `builtin_proto::receiver_pristine`, the `builtin_method` entries and the
/// declared-collection entries; `false` for every other kind.
///
/// The meta record is not the proof: it also carries runtime-private words
/// [[Get]] never reads (a Set's hash index in `native_state`, a Set member's
/// `key_identity`), so every Set past the linear-probe size and every cell
/// that is a Set member has one. An own key lives in the `expando` bag
/// (`exotic_expando::property_bag`), an own link in `prototype`
/// (`prototype_chain::object_static_prototype`): those two words are the
/// whole answer.
///
/// # Safety
/// `user_ptr` is a live cell whose GC header type is `obj_type`.
#[inline(always)]
pub(crate) unsafe fn builtin_cell_has_own_key_or_proto(user_ptr: usize, obj_type: u8) -> bool {
    let meta = match obj_type {
        crate::gc::GC_TYPE_MAP => map_cell_meta(user_ptr as *const crate::map::MapHeader),
        crate::gc::GC_TYPE_SET => set_cell_meta(user_ptr as *const crate::set::SetHeader),
        crate::gc::GC_TYPE_DATE_CELL => {
            *date_cell_meta_slot(user_ptr as *mut crate::date::DateCell)
        }
        _ => return false,
    };
    !meta.is_null() && ((*meta).prototype != 0 || (*meta).expando != 0)
}

/// The meta word of a Map cell (its own header carries it, not an `ObjectHeader`).
#[inline(always)]
pub(crate) unsafe fn map_cell_meta(cell: *const crate::map::MapHeader) -> *mut ObjectMeta {
    (*cell).meta
}

/// The meta word of a Set cell.
#[inline(always)]
pub(crate) unsafe fn set_cell_meta(cell: *const crate::set::SetHeader) -> *mut ObjectMeta {
    (*cell).meta
}

/// The address of a Promise cell's meta word (the collector's edge).
#[inline(always)]
pub(crate) unsafe fn promise_cell_meta_slot(
    cell: *mut crate::promise::Promise,
) -> *mut *mut ObjectMeta {
    std::ptr::addr_of_mut!((*cell).meta)
}

/// The address of an Error cell's meta word.
#[inline(always)]
pub(crate) unsafe fn error_cell_meta_slot(
    cell: *mut crate::error::ErrorHeader,
) -> *mut *mut ObjectMeta {
    std::ptr::addr_of_mut!((*cell).meta)
}

/// The address of a Map cell's meta word.
#[inline(always)]
pub(crate) unsafe fn map_cell_meta_slot(cell: *mut crate::map::MapHeader) -> *mut *mut ObjectMeta {
    std::ptr::addr_of_mut!((*cell).meta)
}

/// The address of a Set cell's meta word.
#[inline(always)]
pub(crate) unsafe fn set_cell_meta_slot(cell: *mut crate::set::SetHeader) -> *mut *mut ObjectMeta {
    std::ptr::addr_of_mut!((*cell).meta)
}

/// The meta word of a Promise cell.
#[inline(always)]
pub(crate) unsafe fn promise_cell_meta(cell: *const crate::promise::Promise) -> *mut ObjectMeta {
    (*cell).meta
}

/// The address of a Date cell's meta word.
#[inline(always)]
pub(crate) unsafe fn date_cell_meta_slot(cell: *mut crate::date::DateCell) -> *mut *mut ObjectMeta {
    std::ptr::addr_of_mut!((*cell).meta)
}

/// The address of a RegExp cell's meta word.
#[inline(always)]
pub(crate) unsafe fn regexp_cell_meta_slot(
    cell: *mut crate::regex::RegExpHeader,
) -> *mut *mut ObjectMeta {
    std::ptr::addr_of_mut!((*cell).meta)
}
