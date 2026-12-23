//! BigInt element coercion for `BigInt64Array` / `BigUint64Array` (#4356).
//!
//! These views store real BigInt values, so the element read/write path can't
//! funnel them through `f64` like the numeric kinds. The helpers here bridge
//! between a NaN-boxed JS value and the raw 64-bit slot bits:
//!
//!   - `bigint_slot_bits` — unbox a BigInt to the low limb to store.
//!   - `to_bigint_for_store` — `ToBigInt(value)` for an element write
//!     (a Number throws `TypeError`), returning a NaN-boxed BigInt.
//!   - `coerce_for_kind` — pick `ToBigInt` vs `ToNumber` by destination kind
//!     for the construction / `set()` paths.

use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

use super::{store_at, typed_array_alloc, TypedArrayHeader, KIND_BIGINT64, KIND_BIGUINT64};

#[inline]
pub(super) fn validate_copy_kinds(dst_kind: u8, src_kind: u8) {
    if is_bigint_kind(dst_kind) != is_bigint_kind(src_kind) {
        throw_bigint_number_mix();
    }
}

pub(super) fn copy_from_uint8_buffer(
    dst_kind: u8,
    src: *const crate::buffer::BufferHeader,
) -> *mut TypedArrayHeader {
    if is_bigint_kind(dst_kind) {
        throw_bigint_number_mix();
    }
    if src.is_null() {
        return typed_array_alloc(dst_kind, 0);
    }
    unsafe {
        let len = crate::buffer::store::validated_length(src as usize) as u32;
        let out = typed_array_alloc(dst_kind, len);
        for i in 0..len as usize {
            let v = crate::buffer::js_buffer_get(src, i as i32) as f64;
            store_at(out, i, v);
        }
        out
    }
}

/// The raw 64-bit lane of element `idx` of a BigInt view. `load_at` boxes the
/// element as a fresh BigInt, which a collection can move or free; a lane can
/// wait in a Rust buffer, and reading or writing one allocates nothing.
pub(super) unsafe fn load_lane(ta: *const TypedArrayHeader, idx: usize) -> u64 {
    let lane = super::data_ptr(ta).cast::<u64>().add(idx);
    if super::typed_array_has_shared_backing(ta) {
        (*lane.cast::<AtomicU64>()).load(Relaxed)
    } else {
        *lane
    }
}

/// Write what [`load_lane`] read.
pub(super) unsafe fn store_lane(ta: *mut TypedArrayHeader, idx: usize, bits: u64) {
    let lane = super::data_ptr_mut(ta).cast::<u64>().add(idx);
    if super::typed_array_has_shared_backing(ta) {
        (*lane.cast::<AtomicU64>()).store(bits, Relaxed)
    } else {
        *lane = bits
    }
}

/// The element value of a lane of a BigInt `kind`: a fresh BigInt.
pub(super) fn box_lane(kind: u8, bits: u64) -> f64 {
    crate::value::js_nanbox_bigint(if kind == KIND_BIGINT64 {
        crate::bigint_hooks::js_bigint_from_i64(bits as i64)
    } else {
        crate::bigint_hooks::js_bigint_from_u64(bits)
    } as i64)
}

/// Coerce a raw (NaN-boxed) source value to the representation `store_at`
/// expects for `dst_kind`: a NaN-boxed BigInt for the bigint kinds (via
/// `ToBigInt`), or a plain numeric f64 (via `ToNumber`) for every other kind.
/// Used by the array/array-like construction and `set()` paths so a bigint view
/// keeps real BigInt elements instead of `jsvalue_to_f64`-mangling them to NaN.
pub(crate) fn coerce_for_kind(dst_kind: u8, raw: f64) -> f64 {
    if dst_kind == KIND_BIGINT64 || dst_kind == KIND_BIGUINT64 {
        to_bigint_for_store(raw)
    } else {
        // Typed-array element conversion is the full observable ToNumber,
        // not the primitive-only numeric unboxer. In particular an object
        // source element must run its @@toPrimitive/valueOf hooks.
        crate::builtins::js_number_coerce(raw)
    }
}

/// `ToBigInt(value)` for a `BigInt64`/`BigUint64` element store, returning the
/// value re-boxed as a NaN-boxed BigInt. Per the ECMAScript `ToBigInt`
/// abstract operation, a Number (including a NaN-boxed int32), `undefined`,
/// `null`, and Symbols are NOT convertible and throw a `TypeError`; only
/// BigInt, Boolean, String and object (via ToPrimitive) inputs coerce.
///
/// The typed-array arm is the group's own; every other value is converted by
/// `bigint_coerce`, which the BigInt statics call without this group.
pub(crate) fn to_bigint_for_store(value: f64) -> f64 {
    use crate::value::JSValue;
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_pointer()
        && !jsval.is_bigint()
        && unsafe { crate::symbol::js_is_symbol(value) } == 0
    {
        // A typed-array source with a *patched own* `valueOf`/`toString`
        // expando runs it first (test262 ctors-bigint/object-arg/
        // throws-setting-obj-* — the patch may throw, observably).
        let addr = (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        if crate::typedarray::lookup_typed_array_kind(addr).is_some() {
            if let Some(p) =
                unsafe { crate::typedarray_props::typed_array_own_to_primitive_number(addr, value) }
            {
                return to_bigint_for_store(p);
            }
        }
    }
    crate::bigint_coerce::to_bigint_not_typed_array(value)
}

pub(crate) use crate::byte_cell_support::{
    bigint_slot_bits, is_bigint_kind, throw_bigint_number_mix,
};
