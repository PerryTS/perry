//! Generic `Array.prototype` MUTATORS over an *array-like object* receiver
//! (`pop` / `shift` / `push` / `unshift` / `reverse` / `splice` / `sort` /
//! `concat`), plus the `Set` / `Delete` / `length`-write helpers they need.
//!
//! Split verbatim out of the sibling [`super::generic`] module to keep that
//! file under the 2000-line gate; the read-only generic methods
//! (`forEach` / `map` / `filter` / …), the shared `ToObject` / `Get` /
//! `HasProperty` helpers, and the dynamic-dispatch entry points stay there.

use super::generic::{
    al_get, al_has, al_length, as_real_array, nanbox_arr, real_array_mutator, relative_index,
    to_object, undef,
};
use super::*;
use crate::closure::ClosureHeader;
use crate::value::TAG_UNDEFINED;

// ---------------------------------------------------------------------------
// Generic array-like MUTATORS over a plain-object receiver (#4742 follow-up).
//
// `Array.prototype.{pop,shift,push,unshift,reverse,splice}` are intentionally
// generic (ECMA-262 §23.1.3) — they operate on `O = ToObject(this)` with live
// `Get`/`Set`/`Delete`/`HasProperty` and a writable `length`. Perry's dense
// fast paths assume a real `ArrayHeader`; when the receiver is a plain object
// (a stored `obj.pop = Array.prototype.pop; obj.pop()` borrow, or
// `Array.prototype.pop.call(obj, …)`), the dense path read the object's
// `ObjectHeader` words as an `ArrayHeader` and corrupted/crashed
// (`TypeError: Cannot convert object to primitive value`).
//
// These helpers run the spec algorithm by mutating the *original* receiver
// object in place via the polymorphic index get/set/delete and a `length`
// property write. They are dispatched from `js_native_call_method` only when
// the receiver classifies as a plain `Object` (never a real array / typed
// array / buffer / primitive), so the hot real-array paths are untouched.
// ---------------------------------------------------------------------------

/// An Array some step of whose `pop` / `shift` / `unshift` / `splice` /
/// `reverse` can fail: frozen, sealed or non-extensible, or with a
/// non-writable `length`. The dense bodies assume every element is writable
/// and deletable and the store may grow, so they either refused the whole
/// call up front (a sparse `splice`) or performed it where node throws (a
/// sealed `pop`). The spec algorithm over `Get` / `Set(…, true)` /
/// `DeletePropertyOrThrow` (the engines below) performs each step and throws
/// at the first that fails, leaving what node leaves. `None` for every other
/// receiver (the dense bodies keep it).
pub(crate) fn restricted_array_value(arr: *mut ArrayHeader) -> Option<f64> {
    // `arr` is a resolved head (the callers ran `clean_arr_ptr_mut`): one
    // header read for the integrity flags; a non-writable `length` is a key
    // of the named layout, whose presence is a header bit.
    // SAFETY: a resolved head of a live array, or null (no header).
    let flags = unsafe { super::header::array_gc_header(arr) }
        .map_or(0, |header| unsafe { (*header)._reserved });
    let restricted = flags & INTEGRITY_FLAGS != 0
        || (unsafe { array_has_element_descriptors_resolved(arr) }
            && crate::object::get_property_attrs(arr as usize, "length")
                .is_some_and(|a| !a.writable()));
    restricted.then(|| nanbox_arr(arr))
}

const INTEGRITY_FLAGS: u16 =
    crate::gc::OBJ_FLAG_FROZEN | crate::gc::OBJ_FLAG_SEALED | crate::gc::OBJ_FLAG_NO_EXTEND;

/// [`restricted_array_value`] for an array without element descriptors, whose
/// `length` is therefore writable: one header read.
///
/// # Safety
/// `arr` is a live resolved head.
#[inline(always)]
pub(super) unsafe fn array_has_integrity_level(arr: *const ArrayHeader) -> bool {
    crate::array::array_object_flags_resolved(arr) & INTEGRITY_FLAGS != 0
}

/// A Map, Set, Date, Error, Promise or Temporal cell. Its own properties live
/// in a property bag, which the object index helpers do not reach.
fn is_exotic(recv: f64) -> bool {
    crate::object::exotic_expando::exotic_expando_kind_of_value(recv).is_some()
}

/// `Set(O, ToString(k), v, true)` for an array-like object receiver (and a
/// restricted Array, [`restricted_array_value`]: the strict store throws
/// where the write fails).
fn al_set(recv: f64, k: i64, v: f64) {
    if crate::proxy_hooks::proxy_is_proxy(recv) != 0 {
        unsafe { super::push_pop::proxy_set_str_key(recv, k.to_string().as_bytes(), v) };
        return;
    }
    if !as_real_array(recv).is_null() || is_exotic(recv) {
        crate::value::js_dyn_index_set_strict(recv, k as f64, v, 1);
        return;
    }
    crate::object::js_object_set_index_polymorphic(recv.to_bits() as i64, k as f64, v);
}

/// `DeletePropertyOrThrow(O, ToString(k))` for an array-like object receiver.
pub(super) fn al_delete(recv: f64, k: i64) {
    if crate::proxy_hooks::proxy_is_proxy(recv) != 0 {
        unsafe { super::push_pop::proxy_delete_str_key_or_throw(recv, k.to_string().as_bytes()) };
        return;
    }
    let array = !as_real_array(recv).is_null();
    if array || is_exotic(recv) {
        // A sealed or frozen object's elements are non-configurable.
        if crate::object::js_object_delete_dynamic_value(recv, k as f64) == 0 {
            let kind = if array { "[object Array]" } else { "#<Object>" };
            crate::collection_iter::throw_type_error(&format!(
                "Cannot delete property '{k}' of {kind}"
            ));
        }
        return;
    }
    let raw = (recv.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *mut crate::object::ObjectHeader;
    crate::object::js_object_delete_dynamic(raw, k as f64);
}

/// `Set(O, "length", len, true)` for an array-like object receiver. An own
/// `length` ACCESSOR fires its setter — and throws TypeError when there is
/// none (getter-only `length`, test262 splice/S15.4.4.12_A6.1_T3), matching
/// `Set(..., true)` on a non-writable slot.
pub(super) fn al_set_length(recv: f64, len: i64) {
    if is_exotic(recv) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let recv = scope.root_nanbox_f64(recv);
        let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
        let (key, recv) = (
            crate::value::js_nanbox_string(key as i64),
            recv.get_nanbox_f64(),
        );
        crate::proxy::js_put_value_set(recv, key, len as f64, recv, 1);
        return;
    }
    let raw_addr = (recv.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    if let Some(acc) = crate::object::get_accessor_descriptor(raw_addr, "length") {
        if acc.set != 0 {
            unsafe { crate::object::invoke_accessor_setter(acc.set, recv, len as f64) };
            return;
        }
        crate::collection_iter::throw_type_error(
            "Cannot set property length of object which has only a getter",
        );
    }
    // A class instance without an own `length` meets its class's
    // `get length()` / `set length(v)` on the prototype chain: the setter
    // runs, and an accessor with no setter makes `Set(O, "length", ..., true)`
    // throw.
    {
        let raw = raw_addr as *const crate::object::ObjectHeader;
        let class_id = crate::object::object_member_class_id(raw);
        // SAFETY: a nonzero class id means `raw` is a live ordinary object;
        // nothing between here and the lookup allocates.
        let own_length = class_id != 0
            && unsafe {
                let keys = crate::object::object_keys(raw);
                !keys.is_null()
                    && crate::object::keys_find_slot_by_bytes(keys, keys.count(), b"length")
                        .is_some()
            };
        if class_id != 0 && !own_length {
            match unsafe {
                crate::object::instance_chain_setter_apply(raw, "length", recv, len as f64)
            } {
                Some(true) => return,
                Some(false) => crate::collection_iter::throw_type_error(
                    "Cannot set property length of object which has only a getter",
                ),
                None => {}
            }
        }
    }
    // `Set(O, "length", …, true)` (Throw=true) must throw a TypeError when the
    // set fails: a frozen array, an array/object whose `length` is a
    // non-writable data property (`defineProperty(o,"length",{writable:false})`
    // or a function's intrinsic `length`), or a frozen plain object. The
    // by-name setter below silently no-ops in those cases (PutValue's
    // non-strict fall-through), so detect the failure up front and throw.
    if al_length_write_would_fail(recv, raw_addr) {
        crate::collection_iter::throw_type_error(
            "Cannot assign to read only property 'length' of object",
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
    let raw = (recv.get_nanbox_f64().to_bits() & 0x0000_FFFF_FFFF_FFFF)
        as *mut crate::object::ObjectHeader;
    crate::object::js_object_set_field_by_name(raw, key, len as f64);
}

/// True when `Set(recv, "length", …)` would fail (and so must throw under
/// `Throw=true`): a frozen array, a non-writable `length` data property, or a
/// callable receiver (a function's `length` is non-writable by spec).
fn al_length_write_would_fail(recv: f64, raw_addr: usize) -> bool {
    // Frozen array: `length` is non-writable after `Object.freeze`.
    let arr = as_real_array(recv);
    if !arr.is_null() {
        if crate::array::array_is_frozen(arr) {
            return true;
        }
        return crate::object::get_property_attrs(raw_addr, "length")
            .map(|a| !a.writable())
            .unwrap_or(false);
    }
    // Non-array receivers: a recorded non-writable `length` descriptor
    // (`defineProperty(o,"length",{writable:false})`) or a callable receiver
    // whose intrinsic `length` is non-writable.
    if crate::object::get_property_attrs(raw_addr, "length")
        .map(|a| !a.writable())
        .unwrap_or(false)
    {
        return true;
    }
    crate::closure::is_closure_ptr(raw_addr)
}

#[inline]
pub(super) fn arg_at(args_ptr: *const f64, args_len: usize, i: usize) -> f64 {
    if i < args_len && !args_ptr.is_null() {
        unsafe { *args_ptr.add(i) }
    } else {
        undef()
    }
}

/// Roots the call's arguments: `args_ptr` is a raw buffer no collection rewrites.
pub(super) fn root_args<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    args_ptr: *const f64,
    args_len: usize,
) -> Vec<crate::gc::RuntimeHandle<'s>> {
    let values: Vec<f64> = (0..args_len)
        .map(|i| arg_at(args_ptr, args_len, i))
        .collect();
    scope.root_nanbox_f64_slice(&values)
}

/// `Array.prototype.pop` over an array-like object receiver.
pub(crate) fn object_pop(recv: f64) -> f64 {
    // Accessors and traps on `recv` may collect: re-read it from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    let recv = || recv_handle.get_nanbox_f64();
    let len = al_length(recv());
    if len <= 0 {
        al_set_length(recv(), 0);
        return undef();
    }
    let new_len = len - 1;
    let element = scope.root_nanbox_f64(al_get(recv(), new_len));
    al_delete(recv(), new_len);
    al_set_length(recv(), new_len);
    element.get_nanbox_f64()
}

/// `Array.prototype.shift` over an array-like object receiver.
pub(crate) fn object_shift(recv: f64) -> f64 {
    // Accessors and traps on `recv` may collect: re-read it from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    let recv = || recv_handle.get_nanbox_f64();
    let len = al_length(recv());
    if len <= 0 {
        al_set_length(recv(), 0);
        return undef();
    }
    let first = scope.root_nanbox_f64(al_get(recv(), 0));
    for k in 1..len {
        if al_has(recv(), k) {
            let v = al_get(recv(), k);
            al_set(recv(), k - 1, v);
        } else {
            al_delete(recv(), k - 1);
        }
    }
    al_delete(recv(), len - 1);
    al_set_length(recv(), len - 1);
    first.get_nanbox_f64()
}

/// `Array.prototype.push` over an array-like object receiver. Returns the new
/// length.
pub(super) fn object_push(recv: f64, args_ptr: *const f64, args_len: usize) -> f64 {
    // Accessors and traps on `recv` may collect: re-read it from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    let recv = || recv_handle.get_nanbox_f64();
    let args = root_args(&scope, args_ptr, args_len);
    let len = al_length(recv());
    const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;
    if len > MAX_SAFE_INTEGER - args_len.min(MAX_SAFE_INTEGER as usize) as i64 {
        crate::collection_iter::throw_type_error(
            "Pushing elements would exceed the maximum safe integer length",
        );
    }
    for (i, arg) in args.iter().enumerate() {
        al_set(recv(), len + i as i64, arg.get_nanbox_f64());
    }
    let new_len = len + args_len as i64;
    al_set_length(recv(), new_len);
    new_len as f64
}

/// `Array.prototype.unshift` over an array-like object receiver. Returns the
/// new length.
pub(super) fn object_unshift(recv: f64, args_ptr: *const f64, args_len: usize) -> f64 {
    // Accessors and traps on `recv` may collect: re-read it from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    let recv = || recv_handle.get_nanbox_f64();
    let args = root_args(&scope, args_ptr, args_len);
    let len = al_length(recv());
    let count = args_len as i64;
    const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;
    if len > MAX_SAFE_INTEGER - count {
        crate::collection_iter::throw_type_error(
            "Unshifting elements would exceed the maximum safe integer length",
        );
    }
    if count > 0 {
        // Move existing elements up by `count`, high index first so we don't
        // clobber not-yet-moved slots.
        let mut k = len;
        while k > 0 {
            let from = k - 1;
            let to = from + count;
            if al_has(recv(), from) {
                let v = al_get(recv(), from);
                al_set(recv(), to, v);
            } else {
                al_delete(recv(), to);
            }
            k -= 1;
        }
        for j in 0..count {
            al_set(recv(), j, args[j as usize].get_nanbox_f64());
        }
    }
    let new_len = len + count;
    al_set_length(recv(), new_len);
    new_len as f64
}

/// `Array.prototype.reverse` over an array-like object receiver. Returns the
/// receiver.
pub(crate) fn object_reverse(recv: f64) -> f64 {
    // Accessors and traps on `recv` may collect: re-read it from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    let recv = || recv_handle.get_nanbox_f64();
    let len = al_length(recv());
    let middle = len / 2;
    let mut lower = 0;
    while lower < middle {
        let upper = len - 1 - lower;
        let lower_exists = al_has(recv(), lower);
        let upper_exists = al_has(recv(), upper);
        let pair = crate::gc::RuntimeHandleScope::new();
        let lower_val = pair.root_nanbox_f64(al_get(recv(), lower));
        let upper_val = pair.root_nanbox_f64(al_get(recv(), upper));
        match (lower_exists, upper_exists) {
            (true, true) => {
                al_set(recv(), lower, upper_val.get_nanbox_f64());
                al_set(recv(), upper, lower_val.get_nanbox_f64());
            }
            (false, true) => {
                al_set(recv(), lower, upper_val.get_nanbox_f64());
                al_delete(recv(), upper);
            }
            (true, false) => {
                al_delete(recv(), lower);
                al_set(recv(), upper, lower_val.get_nanbox_f64());
            }
            (false, false) => {}
        }
        lower += 1;
    }
    recv()
}

/// `Array.prototype.splice` over an array-like object receiver. Returns a fresh
/// plain array of the removed elements (holes preserved).
pub(crate) fn object_splice(recv: f64, args_ptr: *const f64, args_len: usize) -> f64 {
    // Accessors and traps on `recv` may collect: re-read it from the root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    let recv = || recv_handle.get_nanbox_f64();
    let args = root_args(&scope, args_ptr, args_len);
    let arg = |i: usize| args.get(i).map_or_else(undef, |h| h.get_nanbox_f64());
    let len = al_length(recv());
    let actual_start = relative_index(arg(0), len);
    let delete_count = if args_len == 0 {
        0
    } else if args_len == 1 {
        len - actual_start
    } else {
        let dc = crate::builtins::js_to_integer_or_infinity(arg(1));
        dc.max(0.0).min((len - actual_start) as f64) as i64
    };
    // Removed elements -> fresh plain array (holes preserved). ArrayCreate
    // throws RangeError for a count ≥ 2^32 (splice/create-non-array-invalid-len).
    if delete_count > u32::MAX as i64 {
        crate::array::array_length_range_error();
    }
    // A real Array's `constructor` / `@@species` picks the result
    // (ArraySpeciesCreate); the default is the plain array below.
    let species = if as_real_array(recv()).is_null() {
        None
    } else {
        // SAFETY: `recv` is a live Array; it stays rooted across the call.
        let (result, is_plain) = unsafe {
            crate::array::species::array_species_create(recv(), delete_count.max(0) as usize)
        };
        (!is_plain).then(|| scope.root_nanbox_f64(result))
    };
    let removed = super::sort::RootedArrayElems::new(
        &scope,
        js_array_alloc_with_length(delete_count.max(0) as u32),
    );
    for k in 0..delete_count {
        let from = actual_start + k;
        if al_has(recv(), from) {
            let v = al_get(recv(), from);
            match &species {
                Some(result) => {
                    let item = crate::gc::RuntimeHandleScope::new();
                    let v = item.root_nanbox_f64(v);
                    // SAFETY: the result and the value are rooted.
                    unsafe {
                        crate::array::species::species_result_define(
                            result.get_nanbox_f64(),
                            k as usize,
                            v.get_nanbox_f64(),
                        );
                    }
                }
                None => unsafe { removed.set(k as usize, v) },
            }
        }
    }
    if let Some(result) = &species {
        // SAFETY: the result is rooted.
        unsafe {
            crate::array::species::species_result_set_length(
                result.get_nanbox_f64(),
                delete_count.max(0) as usize,
            );
        }
    }
    splice_move(
        &recv_handle,
        len,
        actual_start,
        delete_count,
        args.get(2..).unwrap_or(&[]),
    );
    match &species {
        Some(result) => result.get_nanbox_f64(),
        None => nanbox_arr(removed.arr()),
    }
}

/// ECMA-262 §23.1.3.31 steps 15-24, after the removed elements were copied:
/// move the tail, store the items, `Set(O, "length", …, true)`. Every step
/// asks the live receiver, whatever user code did to it since `len` was read.
pub(super) fn splice_move(
    recv_handle: &crate::gc::RuntimeHandle<'_>,
    len: i64,
    actual_start: i64,
    delete_count: i64,
    items: &[crate::gc::RuntimeHandle<'_>],
) {
    let recv = || recv_handle.get_nanbox_f64();
    let item_count = items.len() as i64;
    if item_count < delete_count {
        // Shift the tail down to close the gap.
        let mut k = actual_start;
        while k < len - delete_count {
            let from = k + delete_count;
            let to = k + item_count;
            if al_has(recv(), from) {
                let v = al_get(recv(), from);
                al_set(recv(), to, v);
            } else {
                al_delete(recv(), to);
            }
            k += 1;
        }
        // Delete the now-vacated trailing slots.
        let mut k = len;
        while k > len - delete_count + item_count {
            al_delete(recv(), k - 1);
            k -= 1;
        }
    } else if item_count > delete_count {
        // Open a gap by shifting the tail up.
        let mut k = len - delete_count;
        while k > actual_start {
            let from = k + delete_count - 1;
            let to = k + item_count - 1;
            if al_has(recv(), from) {
                let v = al_get(recv(), from);
                al_set(recv(), to, v);
            } else {
                al_delete(recv(), to);
            }
            k -= 1;
        }
    }
    // Write the inserted items.
    for j in 0..item_count {
        al_set(recv(), actual_start + j, items[j as usize].get_nanbox_f64());
    }
    al_set_length(recv(), len - delete_count + item_count);
}

/// `Array.prototype.sort` over an array-like (non-real-array) receiver:
/// ECMA-262 SortIndexedProperties with holes skipped — collect via
/// `HasProperty`/`Get`, sort (undefined trailing, never compared), write back
/// via `Set` and `Delete` the trailing range. Returns the receiver.
/// `cmp_validated` is the already-validated comparator (null = default sort).
pub(crate) fn object_sort(recv: f64, cmp_validated: *const ClosureHeader) -> f64 {
    // Length and indexed getters may collect before comparison begins.
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv_handle = scope.root_nanbox_f64(recv);
    // #11419: the comparator runs with `this` undefined (a plain call).
    let cmp_handle = scope.root_raw_const_ptr(cmp_validated);
    let cmp = if cmp_validated.is_null() {
        None
    } else {
        Some(super::sort::ComparatorCall::new(cmp_validated))
    };
    let len = al_length(recv_handle.get_nanbox_f64());
    unsafe {
        // Root BOTH the receiver value and the collection temp for the whole
        // protocol: `al_has`/`al_get`/`al_set` fire user accessors (and the
        // comparator runs inside `sort_rooted_values`) — any of them can
        // allocate and sweep or move either object, so every raw pointer is
        // re-derived from its rooted handle after each such call.
        let temp = super::sort::RootedArrayElems::new(
            &scope,
            js_array_alloc_with_length(len.clamp(0, u32::MAX as i64) as u32),
        );
        let mut count = 0usize;
        let mut undef_count = 0usize;
        for j in 0..len {
            if al_has(recv_handle.get_nanbox_f64(), j) {
                let v = al_get(recv_handle.get_nanbox_f64(), j);
                if v.to_bits() == TAG_UNDEFINED {
                    undef_count += 1;
                } else {
                    temp.set(count, v);
                    count += 1;
                }
            }
        }
        (*temp.arr()).length = count as u32;
        rebuild_array_layout(temp.arr());
        let cmp = cmp.map(|c| c.current(&cmp_handle));
        let _ = super::sort::sort_rooted_values(temp.arr(), count, cmp);
        for j in 0..count {
            al_set(recv_handle.get_nanbox_f64(), j as i64, temp.get(j));
        }
        for j in count..count + undef_count {
            al_set(recv_handle.get_nanbox_f64(), j as i64, undef());
        }
        for j in (count + undef_count) as i64..len {
            al_delete(recv_handle.get_nanbox_f64(), j);
        }
        recv_handle.get_nanbox_f64()
    }
}

/// `Array.prototype.concat` over a non-real-array receiver: the receiver is
/// the first concat element (spread only when `@@isConcatSpreadable` says so —
/// a plain object/wrapper lands as a single element), then each argument is
/// appended with the usual spreadability rules.
pub(super) fn object_concat(recv: f64, args_ptr: *const f64, args_len: usize) -> f64 {
    // Each append can run a getter that collects: read the receiver and the
    // arguments from roots, not from the raw buffer (#15217).
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_nanbox_f64(recv);
    let args = root_args(&scope, args_ptr, args_len);
    let mut result =
        super::from_concat::append_concat_arg(js_array_alloc(0), recv.get_nanbox_f64());
    for arg in &args {
        result = super::from_concat::append_concat_arg(result, arg.get_nanbox_f64());
    }
    nanbox_arr(result)
}

/// Generic `Array.prototype.sort.call(receiver, comparator?)` entry
/// (#4597 extension): ToObject + route real arrays to the dense/spec sort,
/// everything else through the array-like engine. Returns the receiver.
#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_sort(recv: f64, comparator: f64) -> f64 {
    // Spec step 1: comparator must be undefined or callable — BEFORE ToObject.
    let cmp = crate::array::js_validate_array_comparator(comparator) as *const ClosureHeader;
    let o = to_object(recv);
    let arr = as_real_array(o);
    if !arr.is_null() {
        let r = crate::array::js_array_sort_with_comparator(arr, cmp);
        return nanbox_arr(r);
    }
    object_sort(o, cmp)
}

/// Generic `Array.prototype.concat.call(receiver, ...items)` entry.
#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_concat(recv: f64, args_ptr: *const f64, count: i32) -> f64 {
    let o = to_object(recv);
    let arr = as_real_array(o);
    if !arr.is_null() {
        let r = crate::array::js_array_concat_variadic(arr, args_ptr, count.max(0));
        return nanbox_arr(r);
    }
    object_concat(o, args_ptr, count.max(0) as usize)
}

/// Generic `Array.prototype.splice.call(receiver, start?, deleteCount?, ...items)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_arraylike_splice(recv: f64, args_ptr: *const f64, count: i32) -> f64 {
    let o = to_object(recv);
    let count = count.max(0) as usize;
    // #6908: Proxy receivers take the trap-routed spec loop. The `object_splice`
    // fallback's `al_*` primitives do route proxy element traps, but its
    // `al_set_length` tail reads the masked handle id as a raw ObjectHeader
    // address, and its proxy deletes don't throw on a refusing trap
    // (DeletePropertyOrThrow).
    if crate::proxy_hooks::proxy_is_proxy(o) != 0
        && let Some(r) = super::push_pop::proxy_array_mutator(o, "splice", args_ptr, count)
    {
        return r;
    }
    let arr = as_real_array(o);
    if !arr.is_null() {
        return unsafe { real_array_mutator(arr, "splice", args_ptr, count) };
    }
    object_splice(o, args_ptr, count)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_SORT: extern "C" fn(f64, f64) -> f64 = js_arraylike_sort;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_ARRAYLIKE_VARIADIC: [extern "C" fn(f64, *const f64, i32) -> f64; 2] =
    [js_arraylike_concat, js_arraylike_splice];
