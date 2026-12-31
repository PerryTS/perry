//! splice + slice.
use super::*;
use std::ptr;

#[cfg(test)]
thread_local! {
    static SPLICE_COLLECT_AFTER_ROOTING_ONCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(test)]
pub(crate) fn test_collect_after_splice_roots_once() {
    SPLICE_COLLECT_AFTER_ROOTING_ONCE.with(|armed| armed.set(true));
}

/// Splice an array - removes elements and optionally inserts new ones
/// start: starting index (can be negative for from-end)
/// delete_count: number of elements to delete
/// items: pointer to elements to insert (can be null if no items)
/// items_count: number of elements to insert
/// Returns a new array containing the deleted elements
/// ALSO modifies arr in place, returns the modified array pointer (may have reallocated)
/// The return is packed: lower 48 bits = deleted array ptr, we return via out param
#[unsafe(no_mangle)]
pub extern "C" fn js_array_splice(
    arr: *mut ArrayHeader,
    start: i32,
    delete_count: i32,
    items: *const f64,
    items_count: u32,
    out_arr: *mut *mut ArrayHeader,
) -> *mut ArrayHeader {
    unsafe {
        // Runtime plain-object receiver behind a statically-Array variable
        // (`var x = []; … x = {0:0,1:1}; x.splice(1,1)` — test262
        // splice/S15.4.4.12_A4_T1 #7): reading it as an ArrayHeader corrupts
        // (and `clean_arr_ptr` may NULL it out, silently no-op'ing); run the
        // generic spec engine on the object instead. Probe the RAW pointer
        // BEFORE the array-plausibility clean.
        let word = array_receiver_addr(arr) as *mut ArrayHeader;
        if let Some(recv) = crate::array::non_array_object_receiver(word) {
            let mut args: Vec<f64> = vec![
                start as f64,
                if delete_count == i32::MAX {
                    f64::INFINITY
                } else {
                    delete_count as f64
                },
            ];
            if !items.is_null() {
                for i in 0..items_count as usize {
                    args.push(*items.add(i));
                }
            }
            // Accessors on the receiver may collect: report it from its root (#15217).
            let scope = crate::gc::RuntimeHandleScope::new();
            let receiver = scope.root_raw_mut_ptr(word);
            let (removed, receiver) = receiver
                .across_mut(|| crate::array::object_splice(recv, args.as_ptr(), args.len()));
            let removed_ptr = crate::value::js_nanbox_get_pointer(removed) as *mut ArrayHeader;
            if !out_arr.is_null() {
                *out_arr = receiver;
            }
            return removed_ptr;
        }
        let arr = clean_arr_ptr_mut(arr);
        if arr.is_null() {
            if !out_arr.is_null() {
                *out_arr = js_array_alloc(0);
            }
            return js_array_alloc(0);
        }
        // A frozen, sealed or non-extensible Array, or one whose `length` is
        // read-only: the spec steps, each throwing where it fails
        // (`generic_object::restricted_array_value`).
        if let Some(recv) = super::generic_object::restricted_array_value(arr) {
            return splice_by_spec_steps(
                arr,
                recv,
                start,
                delete_count,
                items,
                items_count,
                out_arr,
            );
        }
        if (*arr).length > (*arr).capacity {
            // A sparse Array keeps a short store under its length: the reads
            // and the tail move below work on `length` raw slots.
            let (dense, items) = densify_sparse_receiver(arr, items, items_count);
            if (*dense).length > (*dense).capacity {
                // A frozen, sealed or non-extensible Array's store does not
                // grow.
                crate::collection_iter::throw_type_error(
                    "Cannot splice a sparse array that is not extensible",
                );
            }
            let items_ptr = if items.is_empty() {
                std::ptr::null()
            } else {
                items.as_ptr()
            };
            return js_array_splice(
                dense,
                start,
                delete_count,
                items_ptr,
                items.len() as u32,
                out_arr,
            );
        }
        // An element with an accessor or attributes: the raw moves below read
        // the slot under a getter and overwrite a read-only element. (After
        // the store covers the length, so the steps below stay bounded by it.)
        if array_has_element_descriptors_resolved(arr) {
            return splice_by_spec_steps(
                arr,
                super::generic::nanbox_arr(arr),
                start,
                delete_count,
                items,
                items_count,
                out_arr,
            );
        }
        let len = (*arr).length as i32;

        // Normalize start index
        let start_idx = if start < 0 {
            (len + start).max(0) as u32
        } else {
            (start as u32).min(len as u32)
        };

        // Normalize delete count
        let actual_delete = if delete_count < 0 {
            0
        } else {
            (delete_count as u32).min(len as u32 - start_idx)
        };

        let scope = crate::gc::RuntimeHandleScope::new();
        let arr_handle = scope.root_raw_mut_ptr(arr);
        // `items` points at caller-owned raw storage. The storage address is
        // stable, but an evacuating collection cannot rewrite pointer values
        // inside it, so root every value before species creation can allocate
        // or invoke user code.
        let item_handles = if items.is_null() {
            crate::gc::RootedSlice::new()
        } else {
            scope.root_nanbox_f64_slice(std::slice::from_raw_parts(items, items_count as usize))
        };
        #[cfg(test)]
        SPLICE_COLLECT_AFTER_ROOTING_ONCE.with(|armed| {
            if armed.replace(false) {
                crate::gc::gc_collect_minor();
            }
        });

        // Create array of deleted elements via ArraySpeciesCreate (ECMA-262
        // §23.1.3.31 step 11): reads `O.constructor` / `@@species` and throws
        // on a poisoned getter or non-constructor species before the receiver
        // is mutated.
        let recv_value = arr_handle.with_mut_ptr::<ArrayHeader, _>(|arr| {
            f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits())
        });
        // Only the default species arm yields a fresh plain array to fill by
        // slot writes; a species constructor's result is defined into.
        let (deleted_box, deleted_is_plain) =
            crate::array::species::array_species_create(recv_value, actual_delete as usize);
        let deleted_handle = scope.root_nanbox_f64(deleted_box);
        // The species lookup may have run user code (an own `constructor`
        // getter, a species constructor) that changed the receiver.
        if !splice_receiver_is_plain(&arr_handle, len as u32) {
            splice_spec_steps(
                &arr_handle,
                len as u32,
                start_idx,
                actual_delete,
                &deleted_handle,
                deleted_is_plain,
                &item_handles,
            );
            if !out_arr.is_null() {
                *out_arr = arr_handle.with_mut_ptr(clean_arr_ptr_mut);
            }
            return crate::value::js_nanbox_get_pointer(deleted_handle.get_nanbox_f64())
                as *mut ArrayHeader;
        }

        // Copy deleted elements to return array (step 12). The receiver is
        // plain: its raw slots are the `HasProperty`/`Get` answers, and a hole
        // stays a hole.
        if deleted_is_plain {
            let deleted = crate::value::js_nanbox_get_pointer(deleted_handle.get_nanbox_f64())
                as *mut ArrayHeader;
            (*deleted).length = actual_delete;
            arr_handle.with_mut_ptr::<ArrayHeader, _>(|arr| {
                // GC_STORE_AUDIT(BARRIERED): no source callbacks; layout/barrier rebuild follows the copy.
                ptr::copy_nonoverlapping(
                    crate::array::array_elements_ptr(arr as *const ArrayHeader)
                        .cast::<f64>()
                        .add(start_idx as usize),
                    crate::array::array_elements_ptr(deleted as *const ArrayHeader) as *mut f64,
                    actual_delete as usize,
                );
            });
            rebuild_array_layout(deleted);
        } else {
            // Defining into a species result can run user code (a proxy
            // trap), so the receiver is asked again per element and after.
            splice_copy_removed(
                &arr_handle,
                start_idx,
                actual_delete,
                &deleted_handle,
                false,
            );
            if !splice_receiver_is_plain(&arr_handle, len as u32) {
                splice_move_spec(
                    &arr_handle,
                    len as u32,
                    start_idx,
                    actual_delete,
                    &item_handles,
                );
                if !out_arr.is_null() {
                    *out_arr = arr_handle.with_mut_ptr(clean_arr_ptr_mut);
                }
                return crate::value::js_nanbox_get_pointer(deleted_handle.get_nanbox_f64())
                    as *mut ArrayHeader;
            }
        }

        // Calculate new length
        let new_len = len as u32 - actual_delete + items_count;

        // Grow array if needed
        let should_grow =
            arr_handle.with_mut_ptr::<ArrayHeader, _>(|current| new_len > (*current).capacity);
        if should_grow {
            let grown = arr_handle
                .with_mut_ptr::<ArrayHeader, _>(|current| js_array_grow(current, new_len));
            arr_handle.set_raw_mut_ptr(grown);
        }
        arr_handle.with_mut_ptr::<ArrayHeader, _>(|arr| {
            let flags = array_object_flags_resolved(arr);
            let elements_ptr =
                crate::array::array_elements_ptr(arr as *const ArrayHeader) as *mut f64;

            // EK §3.1 `splice`: the prefix before the move; the exact rule is
            // installed once the new length is published below.
            let ek_prefix = (*arr).ek_prefix;

            // Shift elements after the splice point
            let tail_start = start_idx + actual_delete;
            let tail_len = len as u32 - tail_start;

            // GCCONC slice 3 (SATB): the deleted run leaves the object (the
            // tail move or the inserted items overwrite it, or the truncation
            // below vacates it). The removed-elements array is a birth, which
            // the cycle does not scan: log the run first. When the tail moves,
            // every slot from the splice point on changes: log them all.
            crate::gc::satb_log_range(
                elements_ptr.add(start_idx as usize) as *const u64,
                if items_count != actual_delete {
                    (len as u32 - start_idx) as usize
                } else {
                    actual_delete as usize
                },
            );
            if items_count != actual_delete && tail_len > 0 {
                // Need to shift the tail
                let src = elements_ptr.add(tail_start as usize);
                let dst = elements_ptr.add((start_idx + items_count) as usize);
                // GC_STORE_AUDIT(BARRIERED): the dense-move finisher translates
                // survivor dirty pages below.
                ptr::copy(src, dst, tail_len as usize);
            }

            // Insert new items
            if items_count > 0 && !item_handles.is_empty() {
                for (i, item_handle) in item_handles.iter().enumerate() {
                    let item = item_handle.get_nanbox_f64();
                    let item = canonicalize_array_numeric_store_value_from_flags(flags, item);
                    // GC_STORE_AUDIT(BARRIERED): inserted items are covered by the
                    // dense-move finisher below.
                    ptr::write(elements_ptr.add(start_idx as usize + i), item);
                }
            }

            // [0, s) is untouched whatever happens next: a throw below leaves
            // the moved contents under the old length.
            crate::array::ek_lower_prefix(arr, start_idx);
            // ECMA-262 §23.1.3.31 step 24: Set(O, "length", …, true) — throws on a
            // non-writable `length` (test262 splice/S15.4.4.12_A6.1_T2/T3).
            super::push_pop::guard_writable_length(arr);
            if new_len < len as u32 {
                // The tail moved down: its old top slots are vacated.
                super::array_truncate_length(arr, new_len);
            } else {
                (*arr).length = new_len;
            }
            // The rule assumes [s, s+k) holds the k items; a call without an
            // item buffer writes none, and only [0, s) is then known.
            let proved = if items_count == 0 || !item_handles.is_empty() {
                crate::array::ek_prefix_after_splice(
                    ek_prefix,
                    start_idx,
                    actual_delete,
                    items_count,
                )
            } else {
                ek_prefix.min(start_idx)
            };
            crate::array::ek_set_prefix(arr, ek_prefix, proved);
            crate::array::ek_debug_verify(arr);
            let moved_count = if items_count != actual_delete {
                tail_len as usize
            } else {
                0
            };
            finish_array_dense_move_layout(
                arr,
                elements_ptr.add(tail_start as usize).cast(),
                elements_ptr.add((start_idx + items_count) as usize).cast(),
                moved_count,
                elements_ptr.add(start_idx as usize).cast(),
                items_count as usize,
            );

            // Return modified array via out param
            *out_arr = arr;
        });

        crate::value::js_nanbox_get_pointer(deleted_handle.get_nanbox_f64()) as *mut ArrayHeader
    }
}

/// `splice` on a real Array through the spec's own steps (`Get`, a `Set` and a
/// `DeletePropertyOrThrow` that throw), with [`js_array_splice`]'s operands and
/// results. `recv` is `arr` as a value.
///
/// # Safety
/// `arr` is a live resolved head; `items` points at `items_count` values or is
/// null; `out_arr` is writable or null.
#[cold]
#[inline(never)]
unsafe fn splice_by_spec_steps(
    arr: *mut ArrayHeader,
    recv: f64,
    start: i32,
    delete_count: i32,
    items: *const f64,
    items_count: u32,
    out_arr: *mut *mut ArrayHeader,
) -> *mut ArrayHeader {
    let mut args: Vec<f64> = vec![
        start as f64,
        if delete_count == i32::MAX {
            f64::INFINITY
        } else {
            delete_count as f64
        },
    ];
    if !items.is_null() {
        args.extend_from_slice(std::slice::from_raw_parts(items, items_count as usize));
    }
    // Accessors on the receiver may collect: report it from its root (#15217).
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_raw_mut_ptr(arr);
    let (removed, receiver) =
        receiver.across_mut(|| crate::array::object_splice(recv, args.as_ptr(), args.len()));
    if !out_arr.is_null() {
        *out_arr = receiver;
    }
    crate::value::js_nanbox_get_pointer(removed) as *mut ArrayHeader
}

/// Whether `splice` may still work on the receiver's raw slots: the length it
/// started with, all of it in the store, no index that needs `Get`, and
/// nothing a store or `length` write can fail on. Resolves the handle first:
/// user code may have grown the array, and the old head no longer counts.
unsafe fn splice_receiver_is_plain(receiver: &crate::gc::RuntimeHandle<'_>, len: u32) -> bool {
    let arr = receiver.with_mut_ptr(clean_arr_ptr_mut);
    receiver.set_raw_mut_ptr(arr);
    (*arr).length == len
        && len <= (*arr).capacity
        && !crate::array::array_iteration_is_exotic(arr)
        && super::generic_object::restricted_array_value(arr).is_none()
}

/// The receiver as a value, for the generic steps.
fn receiver_value(receiver: &crate::gc::RuntimeHandle<'_>) -> f64 {
    receiver.with_mut_ptr::<ArrayHeader, _>(|arr| {
        f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits())
    })
}

/// ECMA-262 §23.1.3.31 steps 12-13: `HasProperty`/`Get` per removed index on
/// the live receiver, stored into the species result.
#[cold]
#[inline(never)]
unsafe fn splice_copy_removed(
    receiver: &crate::gc::RuntimeHandle<'_>,
    start: u32,
    count: u32,
    deleted: &crate::gc::RuntimeHandle<'_>,
    deleted_is_plain: bool,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    for i in 0..count {
        let from = i64::from(start) + i64::from(i);
        if !super::generic::al_has(receiver_value(receiver), from) {
            continue; // absent: no property created in the result
        }
        value.set_nanbox_f64(super::generic::al_get(receiver_value(receiver), from));
        if deleted_is_plain {
            // Publish before the next getter can collect or throw.
            let array =
                crate::value::js_nanbox_get_pointer(deleted.get_nanbox_f64()) as *mut ArrayHeader;
            note_array_slot(array, i as usize, value.get_nanbox_f64().to_bits());
        } else {
            crate::array::species::species_result_define(
                deleted.get_nanbox_f64(),
                i as usize,
                value.get_nanbox_f64(),
            );
        }
    }
    if deleted_is_plain {
        rebuild_array_layout(
            crate::value::js_nanbox_get_pointer(deleted.get_nanbox_f64()) as *mut ArrayHeader,
        );
    } else {
        crate::array::species::species_result_set_length(deleted.get_nanbox_f64(), count as usize);
    }
}

/// Steps 15-24 on the live receiver ([`super::generic_object::splice_move`]).
#[cold]
#[inline(never)]
fn splice_move_spec(
    receiver: &crate::gc::RuntimeHandle<'_>,
    len: u32,
    start: u32,
    delete_count: u32,
    items: &[crate::gc::RuntimeHandle<'_>],
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(receiver_value(receiver));
    super::generic_object::splice_move(
        &recv,
        i64::from(len),
        i64::from(start),
        i64::from(delete_count),
        items,
    );
}

/// `splice` from step 12 on, for a receiver whose raw slots do not answer.
#[cold]
#[inline(never)]
unsafe fn splice_spec_steps(
    receiver: &crate::gc::RuntimeHandle<'_>,
    len: u32,
    start: u32,
    delete_count: u32,
    deleted: &crate::gc::RuntimeHandle<'_>,
    deleted_is_plain: bool,
    items: &[crate::gc::RuntimeHandle<'_>],
) {
    splice_copy_removed(receiver, start, delete_count, deleted, deleted_is_plain);
    splice_move_spec(receiver, len, start, delete_count, items);
}

/// Give a sparse Array (`length > capacity`) a store that covers its length,
/// so that the raw-slot `splice` body may run on it: the present far elements
/// move from the named layout into their slots (`js_array_grow` adopts them),
/// every other new slot is a hole. The receiver keeps its identity through
/// the growth's forwarding. A length the allocator cannot back throws
/// `RangeError: Invalid array length` and leaves the receiver as it was.
///
/// The growth allocates and the caller's item buffer is raw storage a moving
/// collection cannot rewrite, so the items are rooted across it and returned
/// as they are afterwards.
#[cold]
#[inline(never)]
unsafe fn densify_sparse_receiver(
    arr: *mut ArrayHeader,
    items: *const f64,
    items_count: u32,
) -> (*mut ArrayHeader, Vec<f64>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let item_handles = if items.is_null() || items_count == 0 {
        crate::gc::RootedSlice::new()
    } else {
        scope.root_nanbox_f64_slice(std::slice::from_raw_parts(items, items_count as usize))
    };
    let dense = js_array_grow(arr, (*arr).length);
    let items = item_handles
        .iter()
        .map(|handle| handle.get_nanbox_f64())
        .collect();
    (dense, items)
}

/// ToNumber( v ) of an index operand (ECMA-262 7.1.4 -> ToPrimitive hint number:
/// `@@toPrimitive`, `valueOf`, `toString`) while the receiver stays rooted: the
/// conversion runs user code and a collection may move the receiver, so the
/// reloaded pointer is returned with the number. The same `js_number_coerce`
/// every sibling operand uses; a plain double returns after one tag test.
#[inline]
pub(crate) fn index_operand_across(arr: *const ArrayHeader, v: f64) -> (f64, *const ArrayHeader) {
    if (v.to_bits() & 0x7FFF_0000_0000_0000) < 0x7FF9_0000_0000_0000 {
        return (v, arr);
    }
    operand_across_slow(arr, v, crate::builtins::js_number_coerce)
}

#[inline(never)]
fn operand_across_slow(
    arr: *const ArrayHeader,
    v: f64,
    to_number: extern "C" fn(f64) -> f64,
) -> (f64, *const ArrayHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_raw_const_ptr(arr);
    receiver.across_const::<ArrayHeader, _>(|| to_number(v))
}

pub(crate) fn array_slice_value_to_index(value: f64) -> i32 {
    let number = crate::builtins::js_number_coerce(value);
    if number.is_nan() {
        0
    } else if number >= i32::MAX as f64 {
        i32::MAX
    } else if number <= i32::MIN as f64 {
        i32::MIN
    } else {
        number.trunc() as i32
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_splice_delete_count(value: f64) -> i32 {
    array_slice_value_to_index(value)
}

/// `arr.splice(start, deleteCount, ...items)` from compiled code:
/// [`js_array_splice`] after ToIntegerOrInfinity of both operands. One call,
/// so the array, the second operand and the items are in roots while an
/// operand's `valueOf` runs; converted one by one in the caller, they were
/// plain register values across it. `recv` is the receiver's whole value
/// and must be tagged: it is rooted as a value, and a raw address would not be
/// followed there.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_splice_values(
    recv: f64,
    start: f64,
    delete_count: f64,
    items: *const f64,
    items_count: u32,
    out_arr: *mut *mut ArrayHeader,
) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(recv);
    let receiver_word = || receiver.get_nanbox_f64().to_bits() as usize as *mut ArrayHeader;
    let operands_buf = [start, delete_count];
    let operands = scope.root_args(&operands_buf);
    let _buffer = unsafe { scope.hold_buffer(items, items_count as usize) };
    let items = unsafe { scope.root_args_raw(items, items_count as usize) };
    // 23.1.3.31 step 2: an Array's length is read before an object operand's
    // `valueOf` can change it. Resolving a lazy array can collect: the receiver
    // and the operands are rooted above.
    let before = if operand_is_object(start) || operand_is_object(delete_count) {
        let live = clean_arr_ptr_mut(receiver_word());
        (!live.is_null()).then(|| unsafe { (*live).length })
    } else {
        None
    };
    let start = array_slice_value_to_index(operands.at(0));
    let delete_count = array_slice_value_to_index(operands.at(1));
    let items = items.to_vec();
    if let Some(len) = before {
        let live = clean_arr_ptr_mut(receiver_word());
        if !live.is_null() && unsafe { (*live).length } != len {
            let receiver = scope.root_raw_mut_ptr(live);
            return unsafe {
                splice_changed_length(&receiver, len, start, delete_count, &items, out_arr)
            };
        }
    }
    let items_ptr = if items.is_empty() {
        std::ptr::null()
    } else {
        items.as_ptr()
    };
    js_array_splice(
        receiver_word(),
        start,
        delete_count,
        items_ptr,
        items.len() as u32,
        out_arr,
    )
}

/// `splice` of an Array whose operand conversion changed its length: the spec
/// steps over `[0, len)`, the length read before the conversions.
///
/// # Safety
/// `receiver` roots a live Array; `out_arr` is null or writable.
#[cold]
unsafe fn splice_changed_length(
    receiver: &crate::gc::RuntimeHandle<'_>,
    len: u32,
    start: i32,
    delete_count: i32,
    items: &[f64],
    out_arr: *mut *mut ArrayHeader,
) -> *mut ArrayHeader {
    let start_idx = if start < 0 {
        (i64::from(len) + i64::from(start)).max(0) as u32
    } else {
        (start as u32).min(len)
    };
    let actual_delete = (delete_count.max(0) as u32).min(len - start_idx);
    let scope = crate::gc::RuntimeHandleScope::new();
    let items = scope.root_nanbox_f64_slice(items);
    let recv_value = receiver.with_mut_ptr::<ArrayHeader, _>(|arr| {
        f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits())
    });
    let (deleted, is_plain) =
        crate::array::species::array_species_create(recv_value, actual_delete as usize);
    let deleted = scope.root_nanbox_f64(deleted);
    splice_spec_steps(
        receiver,
        len,
        start_idx,
        actual_delete,
        &deleted,
        is_plain,
        &items,
    );
    if !out_arr.is_null() {
        *out_arr = receiver.with_mut_ptr(clean_arr_ptr_mut);
    }
    crate::value::js_nanbox_get_pointer(deleted.get_nanbox_f64()) as *mut ArrayHeader
}

fn array_slice_start_index(value: f64) -> i32 {
    array_slice_value_to_index(value)
}

fn array_slice_end_index(value: f64) -> i32 {
    if crate::value::JSValue::from_bits(value.to_bits()).is_undefined() {
        i32::MAX
    } else {
        array_slice_value_to_index(value)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_slice_values(
    arr: *const ArrayHeader,
    start_value: f64,
    end_value: f64,
) -> *mut ArrayHeader {
    // An object operand's `valueOf` runs user code that may change the
    // receiver; the spec reads `length` before the operands, which only the
    // generic engine does.
    if operand_is_object(start_value) || operand_is_object(end_value) {
        let recv = f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits());
        let result = super::generic::js_arraylike_slice(recv, start_value, 1, end_value, 1);
        return (result.to_bits() & crate::value::POINTER_MASK) as *mut ArrayHeader;
    }
    // ToIntegerOrInfinity( start ), then ( end ) of primitives: the receiver
    // is rooted across each and its live address is the one sliced.
    let (start_number, arr) = index_operand_across(arr, start_value);
    let start = array_slice_start_index(start_number);
    let (end_number, arr) = if crate::value::JSValue::from_bits(end_value.to_bits()).is_undefined()
    {
        (end_value, arr)
    } else {
        index_operand_across(arr, end_value)
    };
    let end = array_slice_end_index(end_number);
    js_array_slice(arr, start, end)
}

/// A real array's `splice(start, deleteCount, ...)` with an object operand:
/// its `valueOf` runs user code that may change the receiver, and the spec
/// reads `length` before the operands, which only the generic engine does.
pub(crate) fn splice_with_object_operand(
    recv: f64,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if args_ptr.is_null()
        || !(0..args_len.min(2)).any(|i| operand_is_object(unsafe { *args_ptr.add(i) }))
    {
        return None;
    }
    Some(crate::array::object_splice(recv, args_ptr, args_len))
}

/// An operand whose ToNumber can run user code.
#[inline]
fn operand_is_object(value: f64) -> bool {
    crate::value::JSValue::from_bits(value.to_bits()).is_pointer()
}

/// `slice` of an `ArrayBuffer`, `SharedArrayBuffer`, `Buffer` or `DataView`: the
/// receiver's own method, or its TypeError. `None` for any other receiver.
#[cold]
#[inline(never)]
fn byte_cell_slice(addr: usize, start: i32, end: i32) -> Option<*mut ArrayHeader> {
    if !crate::buffer::is_registered_buffer(addr) {
        return None;
    }
    let end = if end == i32::MAX {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        f64::from(end)
    };
    let args = [f64::from(start), end];
    // SAFETY: `addr` is a live byte cell and `args` holds two values.
    let result =
        unsafe { crate::object::dispatch_buffer_method(addr, "slice", args.as_ptr(), args.len()) };
    Some(crate::array::dispatch_result_as_array(result))
}

/// Slice an array, returning a new array with elements from start to end (exclusive).
/// Handles negative indices (from end of array).
/// If end is i32::MAX, slices to end of array.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_slice(
    arr: *const ArrayHeader,
    start: i32,
    end: i32,
) -> *mut ArrayHeader {
    if let Some(addr) = super::header::non_array_receiver_addr(arr)
        && let Some(result) = byte_cell_slice(addr, start, end)
    {
        return result;
    }
    let arr = normalize_array_receiver(arr);
    if arr.is_null() {
        return js_array_alloc(0);
    }
    // #3148: TypedArray slice — return a same-kind TypedArray.
    if crate::typedarray_hook_slots::lookup_typed_array_kind(arr as usize).is_some() {
        return crate::typedarray_hook_slots::js_typed_array_slice(
            arr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            start,
            end,
        ) as *mut ArrayHeader;
    }
    unsafe {
        let len = (*arr).length as i32;

        // Normalize start index
        let start_idx = if start < 0 {
            (len + start).max(0) as u32
        } else {
            (start as u32).min(len as u32)
        };

        // Normalize end index
        let end_idx = if end == i32::MAX {
            len as u32
        } else if end < 0 {
            (len + end).max(0) as u32
        } else {
            (end as u32).min(len as u32)
        };

        // Calculate slice length
        let slice_len = end_idx.saturating_sub(start_idx);

        // ECMA-262 §23.1.3.25 step 8: ArraySpeciesCreate(O, count) — reads
        // `O.constructor` / `@@species` and throws on a poisoned getter or
        // non-constructor species before any element is copied.
        let recv_value = f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits());
        if !crate::array::species::default_species_is_certain(recv_value)
            || crate::array::array_iteration_is_exotic(arr)
        {
            // An own `constructor`, a recorded prototype or a `constructor`
            // accessor: the resolution can run user code, so the receiver is
            // rooted there and the result may be any object. An exotic source
            // (an index accessor, a sparse store, an inherited index) reads
            // through `Get`, whose getter can collect: the same rooted copy.
            return slice_with_species(arr, start_idx, slice_len);
        }
        // The default species: ArrayCreate(count). A plain source: the raw
        // slots are the spec `HasProperty`/`Get` answers, no program code ran
        // since the bounds were read, and what the header of the source says
        // about its elements holds for a part of them.
        super::dense_append::part_of(arr, start_idx, slice_len)
    }
}

/// `slice` for a receiver whose species needs the full resolution
/// (ECMA-262 §23.1.3.28 steps 8-15): `ArraySpeciesCreate(O, count)`, then per
/// present index `CreateDataPropertyOrThrow(A, n, Get(O, k))`, then
/// `Set(A, "length", count, true)`. The constructor and the getters it reads
/// can collect, so the receiver and the result are rooted and every element is
/// read through the receiver's live address.
#[cold]
#[inline(never)]
unsafe fn slice_with_species(
    arr: *const ArrayHeader,
    start_idx: u32,
    slice_len: u32,
) -> *mut ArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr_handle = scope.root_raw_mut_ptr(arr as *mut ArrayHeader);
    let recv_value = arr_handle.with_mut_ptr::<ArrayHeader, _>(|arr| {
        f64::from_bits(crate::value::JSValue::pointer(arr as *const u8).bits())
    });
    let (result_box, is_default) =
        crate::array::species::array_species_create(recv_value, slice_len as usize);
    let result_handle = scope.root_nanbox_f64(result_box);
    let value_handle = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_UNDEFINED));
    // The species constructor may have shrunk the receiver: a slot at or past
    // its live length or capacity is absent unless a prototype supplies it.
    // An exotic receiver (an index accessor's slot is not its value) reads
    // every index through `HasProperty`/`Get`; a getter can make it exotic,
    // so this is asked per index.
    let read = |i: usize| -> Option<f64> {
        arr_handle.with_mut_ptr::<ArrayHeader, _>(|arr| {
            // User code may have grown the array: read the live head, not the
            // one it was forwarded from.
            let arr = clean_arr_ptr_mut(arr);
            let index = start_idx + i as u32;
            if index < (*arr).length
                && index < (*arr).capacity
                && !crate::array::array_iteration_is_exotic(arr)
            {
                let elements =
                    crate::array::array_elements_ptr(arr as *const ArrayHeader) as *const f64;
                let v = ptr::read(elements.add(index as usize));
                if v.to_bits() != crate::value::TAG_HOLE {
                    return Some(v);
                }
            }
            if crate::array::array_spec_has_index(arr, index) {
                Some(crate::array::array_spec_get(arr, index))
            } else {
                None
            }
        })
    };
    for i in 0..slice_len as usize {
        let Some(v) = read(i) else {
            continue; // absent → no property created in the result
        };
        if is_default {
            let array = crate::value::js_nanbox_get_pointer(result_handle.get_nanbox_f64())
                as *mut ArrayHeader;
            // Publish before the next getter can collect or throw.
            note_array_slot(array, i, v.to_bits());
        } else {
            value_handle.set_nanbox_f64(v);
            crate::array::species::species_result_define(
                result_handle.get_nanbox_f64(),
                i,
                value_handle.get_nanbox_f64(),
            );
        }
    }
    if is_default {
        let array =
            crate::value::js_nanbox_get_pointer(result_handle.get_nanbox_f64()) as *mut ArrayHeader;
        rebuild_array_layout(array);
        array
    } else {
        crate::array::species::species_result_set_length(
            result_handle.get_nanbox_f64(),
            slice_len as usize,
        );
        crate::value::js_nanbox_get_pointer(result_handle.get_nanbox_f64()) as *mut ArrayHeader
    }
}
