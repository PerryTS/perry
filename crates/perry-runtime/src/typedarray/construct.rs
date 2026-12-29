//! TypedArray construction: `new TA(...)` runtime dispatch, plain-object /
//! array-like / iterable source materialization, and the typed-array→typed-array
//! copy path. Split out of `typedarray/mod.rs`.

use super::*;

use std::ptr;

use crate::array::ArrayHeader;
use crate::typedarray_hook_slots::TypedArraySource;

/// Allocate a typed array of `length` elements, all zero.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_new_empty(kind: i32, length: i32) -> *mut TypedArrayHeader {
    let len = typed_array_length_or_throw(length as f64);
    typed_array_alloc(kind as u8, len)
}

/// Allocate a typed array from a NaN-boxed JS value. Dispatches at runtime:
/// - POINTER_TAG (0x7FFD) → create from the pointed-to array's elements
/// - plain f64 / NaN    → use the numeric value as the element count
/// - anything else      → empty typed array
///
/// Mirrors `js_uint8array_new` for the generic typed-array constructor path.
/// Used when the codegen cannot determine at compile time whether the single
/// constructor argument is a length or a source array.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_new(kind: i32, val: f64) -> *mut TypedArrayHeader {
    let bits = val.to_bits();
    let top16 = (bits >> 48) as u16;
    // `new TA(arg)` with a non-object arg performs ToIndex(arg) = ToNumber(arg)
    // for the length. ToNumber(BigInt) and ToNumber(Symbol) are TypeErrors
    // (§7.1.4), so `new Int8Array(5n)` / `new Int8Array(Symbol())` must throw
    // rather than yielding an empty (BigInt) or garbage-copied (Symbol) array.
    if top16 == 0x7FFA {
        crate::collection_iter::throw_type_error("Cannot convert a BigInt value to a number");
    }
    if top16 == 0x7FFD && unsafe { crate::symbol::js_is_symbol(val) } != 0 {
        crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a number");
    }
    if top16 == 0x7FFD {
        // POINTER_TAG — a heap source. `val` reaches this helper ONLY in a
        // register / C-ABI stack slot, which is not a precise root, and the
        // source-classification probes below allocate (#6981). Root the
        // NaN-boxed value for the whole classification so the source survives
        // a collection AND the collector rewrites the slot when it relocates.
        // The handle holds the value the CALL observed, so re-reading it can
        // never observe a later reassignment of the caller's binding.
        let scope = crate::gc::RuntimeHandleScope::new();
        let rooted = scope.root_nanbox_f64(val);
        return typed_array_new_from_heap_source(kind, &rooted);
    }
    if crate::value::JSValue::from_bits(bits).is_number() {
        // Issue #654: typed-array sources (`new Float64Array(otherTA)`)
        // arrive as raw `i64 → f64` bitcasts (no NaN-box tag) per the
        // typed-array constructor codegen. Without this arm the address
        // was treated as a numeric length and the result was an empty
        // array. Detect via the registry first; only fall back to the
        // numeric-length interpretation for genuine doubles.
        if top16 == 0 && bits >= 0x10000 {
            let addr = bits as usize;
            // A raw word may be a subnormal length: the allocator must vouch
            // for it before the typed-array probe reads its header (#10694).
            if crate::buffer::header_is_owned(addr) && lookup_typed_array_kind(addr).is_some() {
                return typed_array_copy_from_typed_array(
                    kind as u8,
                    addr as *const TypedArrayHeader,
                );
            }
        }
        // Plain IEEE double (including negative, NaN, ±Inf). Node applies
        // ToIndex: NaN → 0, truncate toward zero, and throw a RangeError on a
        // negative / out-of-range length (#3662).
        let len = typed_array_length_or_throw(val);
        return typed_array_alloc(kind as u8, len);
    }
    // Undefined → ToIndex(undefined) = 0. Null / bool / string run through
    // ToNumber then ToIndex, so `new TA(true)` and `new TA('1')` have length
    // 1.
    if bits == crate::value::TAG_UNDEFINED {
        return typed_array_alloc(kind as u8, 0);
    }
    let len = typed_array_length_or_throw(jsvalue_to_f64(val));
    typed_array_alloc(kind as u8, len)
}

/// The POINTER_TAG arm of [`js_typed_array_new`], with the source value held
/// in a runtime-handle root for the whole classification (#6981).
///
/// **Every** step below re-reads the boxed value from `rooted` instead of
/// caching a raw address, because several of the probes allocate:
/// `js_util_types_is_generator_object` walks own properties,
/// `js_array_from_value` materializes, and the plain-object arm runs user
/// `@@iterator` / `valueOf` code. Before this, a collection landing in that
/// window left the classifier holding a pre-move (or already-swept) address —
/// `clean_arr_ptr` then nulled it and `new Int32Array([7, 8])` silently
/// produced a length-0 array.
fn typed_array_new_from_heap_source(
    kind: i32,
    rooted: &crate::gc::RuntimeHandle<'_>,
) -> *mut TypedArrayHeader {
    // Re-read the (possibly rewritten) box; never cache the address across a
    // potentially-allocating probe.

    // Issue #654: a NaN-boxed pointer can also point at a registered
    // typed array (e.g. when the source flowed through a path that
    // re-applied POINTER_TAG). Detect via the registry and copy
    // through `typed_array_to_typed_array` so element values stay
    // numeric instead of being read as f64-NaN-boxed bits.
    let (_, raw_addr) = {
        let val = rooted.get_nanbox_f64();
        let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        (val, addr)
    };
    if lookup_typed_array_kind(raw_addr).is_some() {
        return typed_array_copy_from_typed_array(kind as u8, raw_addr as *const TypedArrayHeader);
    }
    if crate::buffer::is_registered_buffer(raw_addr) {
        if crate::buffer::is_any_array_buffer(raw_addr) {
            let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
            let (val, _) = {
                let val = rooted.get_nanbox_f64();
                let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
                (val, addr)
            };
            return crate::typedarray_view::js_typed_array_view(kind, val, undefined, undefined);
        }
        return bigint::copy_from_uint8_buffer(
            kind as u8,
            raw_addr as *const crate::buffer::BufferHeader,
        );
    }
    // An Array source ends at `js_typed_array_new_from_array`, which does the
    // GetMethod(source, @@iterator) step itself (the intrinsic iteration of a
    // dense Array, a replaced `@@iterator`, or the array-like read). An Array
    // is no Map, Set, builtin iterator, closure or plain object, so the probes
    // below only delay it: the generator probe
    // (`js_util_types_is_generator_object`) looks up `next` / `return` /
    // `throw` by name through %Array.prototype% on every construction. Test
    // the header type first.
    let (val, raw_addr) = {
        let val = rooted.get_nanbox_f64();
        let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        (val, addr)
    };
    if crate::value::addr_class::pointer_value_header(val.to_bits())
        .is_some_and(|header| crate::gc_type_is_array!(header.obj_type))
    {
        return js_typed_array_new_from_array(kind, raw_addr as *const crate::array::ArrayHeader);
    }
    // A plain object that is neither a typed array nor a buffer is consumed
    // per the spec's `new TypedArray(object)` path: if it exposes a
    // *callable* `@@iterator` it is iterated (InitializeTypedArrayFromList);
    // a non-callable non-nullish `@@iterator` is a TypeError; otherwise it
    // is read as an array-like (`ToLength(Get(obj, "length"))` then each
    // indexed element). Registered Maps/Sets keep the shared `Array.from`
    // materialization (their `@@iterator` is native, not a stored symbol
    // property). Functions are valid array-like/iterable sources too, so they must not be
    // reinterpreted as an `ArrayHeader`.
    let (val, raw_addr) = {
        let val = rooted.get_nanbox_f64();
        let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        (val, addr)
    };
    if crate::map::is_registered_map(raw_addr)
        || crate::set::is_registered_set(raw_addr)
        || crate::array::is_builtin_iterator_class_id(raw_addr)
        || crate::object::js_util_types_is_generator_object(val).to_bits() == crate::value::TAG_TRUE
    {
        // Built-in iterables whose `@@iterator` is native (not a stored
        // symbol property): Maps/Sets, builtin iterator objects, and
        // generator objects (Perry generators carry own `next`/`return`
        // closures and no `@@iterator` symbol prop). The shared
        // `Array.from` materialization drives these correctly.
        let (val, _) = {
            let val = rooted.get_nanbox_f64();
            let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
            (val, addr)
        };
        let materialized = crate::array::js_array_from_value(val);
        return js_typed_array_new_from_array(kind, materialized);
    }
    // `js_util_types_is_generator_object` above walks own properties and can
    // collect, so re-derive before every remaining dereference.
    let (_, raw_addr) = {
        let val = rooted.get_nanbox_f64();
        let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        (val, addr)
    };
    if crate::closure::is_closure_ptr(raw_addr) {
        let (val, _) = {
            let val = rooted.get_nanbox_f64();
            let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
            (val, addr)
        };
        return unsafe { typed_array_from_plain_object(kind as u8, val) };
    }
    let (_, raw_addr) = {
        let val = rooted.get_nanbox_f64();
        let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        (val, addr)
    };
    if raw_addr >= crate::gc::GC_HEADER_SIZE + 0x1000 {
        let gc_hdr = (raw_addr - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_object!(unsafe { (*gc_hdr).obj_type }) {
            let (val, _) = {
                let val = rooted.get_nanbox_f64();
                let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
                (val, addr)
            };
            return unsafe { typed_array_from_plain_object(kind as u8, val) };
        }
    }
    let (_, raw_addr) = {
        let val = rooted.get_nanbox_f64();
        let addr = (val.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
        (val, addr)
    };
    js_typed_array_new_from_array(kind, raw_addr as *const crate::array::ArrayHeader)
}

/// `new TA(object)` for a plain object / function source (ES2024 §23.2.5.1
/// step 6.b.iii, InitializeTypedArrayFromList / InitializeTypedArrayFromArrayLike).
///
///   - `GetMethod(obj, @@iterator)`: a non-nullish, non-callable value is a
///     TypeError; a callable one drives the iterator protocol (each `next()`
///     may throw — propagate).
///   - Otherwise array-like: `len = ToLength(? Get(obj, "length"))` (a Symbol
///     length is a TypeError, a `valueOf` runs and may throw), then each
///     indexed element is read and coerced per kind (`ToNumber`/`ToBigInt`,
///     both observable / throwing).
///
/// Element values are fully collected BEFORE coercion begins, mirroring the
/// snapshot rule in `js_typed_array_new_from_array`.
unsafe fn typed_array_from_plain_object(kind: u8, val: f64) -> *mut TypedArrayHeader {
    let raw = typed_array_plain_object_values(val);
    typed_array_from_snapshot(kind, raw)
}

/// Collect the raw (uncoerced) element values of a plain-object / function
/// source per the spec's iterator-or-array-like resolution (see
/// `typed_array_from_plain_object` doc above). Observable: the `@@iterator`
/// validation/iteration, the `ToLength(Get(obj, "length"))` coercion, and
/// each indexed `Get` all run here and may throw.
unsafe fn typed_array_plain_object_values(val: f64) -> crate::gc::HeldValues {
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(val);
    let len = match typed_array_plain_object_source(val) {
        TypedArraySource::Values(raw) => return raw,
        TypedArraySource::ArrayLike(len) => len,
    };
    let mut raw = crate::gc::RootedSlice::with_capacity(len as usize);
    for k in 0..len {
        raw.push(scope.root_nanbox_f64(object_like_get(rooted.get_nanbox_f64(), &k.to_string())));
    }
    raw.iter()
        .map(crate::gc::RuntimeHandle::get_nanbox_f64)
        .collect()
}

/// [`typed_array_plain_object_values`] up to the indexed reads: an array-like
/// source gives its length only.
unsafe fn typed_array_plain_object_source(val: f64) -> TypedArraySource {
    // #6981: this arm runs USER code (`@@iterator`, `length`/index getters),
    // so `val` must survive and follow relocation across every step. Root the
    // observed value; the handle is a snapshot, never the caller's binding.
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(val);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let iter_wk = crate::symbol::well_known_symbol("iterator");
    let using_iter = if iter_wk.is_null() {
        undefined
    } else {
        let sym = f64::from_bits(crate::value::JSValue::pointer(iter_wk as *const u8).bits());
        crate::symbol::js_object_get_symbol_property(rooted.get_nanbox_f64(), sym)
    };
    let ub = using_iter.to_bits();
    if ub != crate::value::TAG_UNDEFINED && ub != crate::value::TAG_NULL {
        let using_iter_rooted = scope.root_nanbox_f64(using_iter);
        let fn_raw =
            crate::value::js_nanbox_get_pointer(using_iter_rooted.get_nanbox_f64()) as usize;
        if fn_raw < 0x10000 || !crate::closure::is_closure_ptr(fn_raw) {
            throw_type_error(b"object is not iterable");
        }
        let bound = crate::closure::clone_closure_rebind_this(
            using_iter_rooted.get_nanbox_f64().to_bits(),
            rooted.get_nanbox_f64(),
        );
        let bound_rooted = scope.root_nanbox_u64(bound);
        let iter = crate::closure::js_native_call_value(
            bound_rooted.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(rooted.get_nanbox_f64()),
            ptr::null(),
            0,
        );
        let iter_rooted = scope.root_nanbox_f64(iter);
        let next_rooted = scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(iter));
        let mut raw = crate::gc::RootedSlice::new();
        while let Some(v) = crate::collection_iter::iterator_next_value(
            iter_rooted.get_nanbox_f64(),
            next_rooted.get_nanbox_f64(),
        ) {
            raw.push(scope.root_nanbox_f64(v));
        }
        return TypedArraySource::Values(
            raw.iter()
                .map(crate::gc::RuntimeHandle::get_nanbox_f64)
                .collect(),
        );
    }
    // Array-like path.
    let len_val = object_like_get(rooted.get_nanbox_f64(), "length");
    let n = jsvalue_to_f64(len_val);
    // ToLength: NaN / negative → 0, clamp to 2^53-1.
    let len = if n.is_nan() || n <= 0.0 {
        0.0
    } else {
        n.trunc().min(9_007_199_254_740_991.0)
    };
    // AllocateTypedArrayBuffer implementation limit (Node throws RangeError
    // for lengths past the max typed-array size).
    // RULE 3: see `typed_array_length_or_throw` — the element count lands in
    // `TypedArrayHeader::capacity` at payload `+4`, which must stay outside
    // the ShapeId range.
    if len > i32::MAX as f64 {
        throw_range_error(format!("Invalid typed array length: {}", len as u64).as_bytes());
    }
    TypedArraySource::ArrayLike(len as u32)
}

/// Collect the raw (uncoerced) source values for `%TypedArray%.from(source)`:
/// plain-object / function sources use the spec iterator-or-array-like
/// resolution (so a throwing `length` getter / `ToLength(Symbol)` / a
/// non-callable `@@iterator` propagate); every other shape (arrays, strings,
/// Maps, Sets, iterators, generators, buffers) goes through the shared
/// `Array.from` materialization.
pub(crate) unsafe fn typed_array_from_source_raw_values(val: f64) -> crate::gc::HeldValues {
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(val);
    if is_plain_object_source(val) {
        return typed_array_plain_object_values(rooted.get_nanbox_f64());
    }
    materialized_source_values(rooted.get_nanbox_f64())
}

/// The source of `%TypedArray%.from`: like
/// [`typed_array_from_source_raw_values`], but an array-like is not read yet.
pub(crate) unsafe fn typed_array_from_source(val: f64) -> TypedArraySource {
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(val);
    if crate::proxy_hooks::proxy_is_proxy(val) != 0 || is_plain_object_source(val) {
        return typed_array_plain_object_source(rooted.get_nanbox_f64());
    }
    TypedArraySource::Values(materialized_source_values(rooted.get_nanbox_f64()))
}

/// Is `val` a plain object or a function, whose own `@@iterator` or `length`
/// says how to read it?
unsafe fn is_plain_object_source(val: f64) -> bool {
    // #6981: `val` is a register-only value and the classification probes
    // allocate (`js_util_types_is_generator_object` walks own properties), so
    // it is rooted and re-read after each allocating step.
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(val);
    let cur_addr = || (rooted.get_nanbox_f64().to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    if (val.to_bits() >> 48) == 0x7FFD {
        let special = crate::map::is_registered_map(cur_addr())
            || crate::set::is_registered_set(cur_addr())
            || crate::array::is_builtin_iterator_class_id(cur_addr())
            || crate::object::js_util_types_is_generator_object(rooted.get_nanbox_f64()).to_bits()
                == crate::value::TAG_TRUE
            || lookup_typed_array_kind(cur_addr()).is_some()
            || crate::buffer::is_registered_buffer(cur_addr())
            || crate::symbol::js_is_symbol(rooted.get_nanbox_f64()) != 0;
        if !special {
            if crate::closure::is_closure_ptr(cur_addr()) {
                return true;
            }
            let raw_addr = cur_addr();
            if raw_addr >= crate::gc::GC_HEADER_SIZE + 0x1000 {
                let gc_hdr = (raw_addr - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
                return crate::gc_type_is_object!((*gc_hdr).obj_type);
            }
        }
    }
    false
}

/// The values of any other source, through the shared `Array.from`.
unsafe fn materialized_source_values(val: f64) -> crate::gc::HeldValues {
    let scope = crate::gc::RuntimeHandleScope::new();
    let arr = crate::array::js_array_from_value(val);
    // `js_array_from_value` allocated; re-root on the RESULT, which is the
    // value the element reads below must observe.
    let arr_rooted = scope.root_raw_const_ptr(arr);
    let len = arr_rooted.with_const_ptr::<ArrayHeader, _>(|arr| crate::array::js_array_length(arr));
    let raw: crate::gc::RootedSlice<'_> = (0..len)
        .map(|i| {
            scope.root_nanbox_f64(
                arr_rooted
                    .with_const_ptr::<ArrayHeader, _>(|arr| crate::array::js_array_get_f64(arr, i)),
            )
        })
        .collect();
    raw.iter()
        .map(crate::gc::RuntimeHandle::get_nanbox_f64)
        .collect()
}

/// Coerce a snapshot of raw element values per `kind` (observable, may throw)
/// and store them into a freshly allocated typed array.
unsafe fn typed_array_from_snapshot(kind: u8, raw: crate::gc::HeldValues) -> *mut TypedArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64_slice(&raw);
    typed_array_from_rooted_snapshot(kind, &rooted)
}

/// Root-preserving sibling used while an iterator is still being driven: every
/// value yielded so far remains live across later `next()` calls and across
/// each observable numeric/BigInt coercion.
unsafe fn typed_array_from_rooted_snapshot(
    kind: u8,
    raw: &[crate::gc::RuntimeHandle<'_>],
) -> *mut TypedArrayHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let allocated = typed_array_alloc(kind, raw.len() as u32);
    if raw.is_empty() {
        return allocated;
    }
    let ta = scope.root_raw_mut_ptr(allocated);
    for (i, value) in raw.iter().enumerate() {
        let (coerced, ta) = ta.across_mut::<TypedArrayHeader, _>(|| {
            bigint::coerce_for_kind(kind, value.get_nanbox_f64())
        });
        store_at(ta, i, coerced);
        if i + 1 == raw.len() {
            return ta;
        }
    }
    unreachable!("non-empty snapshot loop must return its typed array")
}

/// `Get(obj, name)` for a plain-object or function source value.
unsafe fn object_like_get(val: f64, name: &str) -> f64 {
    let raw = crate::value::js_nanbox_get_pointer(val) as usize;
    if crate::closure::is_closure_ptr(raw) {
        return crate::closure::closure_get_dynamic_prop(raw, name);
    }
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let v =
        crate::object::js_object_get_field_by_name(raw as *const crate::object::ObjectHeader, key);
    f64::from_bits(v.bits())
}

/// Copy elements from one typed array into a new typed array of `dst_kind`,
/// reading via `load_at` (so source-element semantics stay correct) and
/// writing via `store_at` (which clamps / truncates / sign-extends per
/// `dst_kind`). Used by both `js_typed_array_new` (constructor copy) and
/// `js_typed_array_new_from_array` when it discovers the source is a
/// typed array rather than an `ArrayHeader`.
fn typed_array_copy_from_typed_array(
    dst_kind: u8,
    src: *const TypedArrayHeader,
) -> *mut TypedArrayHeader {
    let src = clean_ta_ptr(src);
    if src.is_null() {
        return typed_array_alloc(dst_kind, 0);
    }
    unsafe {
        bigint::validate_copy_kinds(dst_kind, crate::typedarray::element_kind(src));
        let len = crate::buffer::store::validated_length(src as usize) as u32;
        let out = typed_array_alloc(dst_kind, len);
        // The kinds are validated: both sides are BigInt or neither is. A lane
        // copy allocates nothing while `out` has no root.
        if bigint::is_bigint_kind(dst_kind) {
            for i in 0..len as usize {
                bigint::store_lane(out, i, bigint::load_lane(src, i));
            }
            return out;
        }
        for i in 0..len as usize {
            let v = load_at(src, i);
            store_at(out, i, v);
        }
        out
    }
}

/// Allocate a typed array from a Perry array (each element coerced to the
/// per-kind numeric type).
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_new_from_array(
    kind: i32,
    arr: *const ArrayHeader,
) -> *mut TypedArrayHeader {
    let kind = kind as u8;
    // Strip NaN-box from the array pointer if needed.
    let arr = {
        let bits = arr as u64;
        if (bits >> 48) >= 0x7FF8 {
            (bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader
        } else {
            arr
        }
    };
    if arr.is_null() || (arr as usize) < 0x1000 {
        return typed_array_alloc(kind, 0);
    }
    // Issue #654: caller may have handed us a typed-array pointer
    // misaddressed as `*const ArrayHeader`. The two headers differ in
    // layout, so reading element data as raw f64 produces garbage.
    // Detect via the registry and route through the typed-array copy.
    // (This must stay ahead of `clean_arr_ptr`: typed arrays are old-arena
    // allocations that can land below its macOS heap floor, #5484.)
    if lookup_typed_array_kind(arr as usize).is_some() {
        return typed_array_copy_from_typed_array(kind, arr as *const TypedArrayHeader);
    }
    // #6486: an array grown past its capacity by `push` moves, leaving a
    // GC_FLAG_FORWARDED header at the old address — and the caller may
    // still hold that stale pre-grow pointer. `clean_arr_ptr` follows the
    // forwarding chain (#233) exactly like every element read below does
    // via `js_array_get_f64`; raw-dereferencing `crate::typedarray::element_length(arr)` instead
    // read the forwarding pointer's bytes as length/capacity, so
    // `new Float32Array(arr)` saw a garbage element count while
    // `arr.length` and indexed reads (which follow the chain) stayed
    // correct. It also validates the header and materializes lazy arrays.
    // #6981: `arr` is a raw pointer in a register — not a precise root. Both
    // `clean_arr_ptr` (lazy-array materialization) and the element reads below
    // can allocate, and a collection there would sweep or relocate the source
    // out from under this pointer. Root the SNAPSHOT of the incoming value so
    // the collector keeps it alive and rewrites the slot on relocation, then
    // re-read the (possibly moved) address after each allocating step.
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted = scope.root_raw_const_ptr(arr);
    let arr = crate::array::clean_arr_ptr(rooted.get_raw_const_ptr::<ArrayHeader>());
    if arr.is_null() {
        return typed_array_alloc(kind, 0);
    }
    rooted.set_raw_const_ptr(arr);
    // GetMethod(source, @@iterator) is observable even for a dense Array. A
    // callable method drives the real iterator protocol; undefined/null falls
    // back to InitializeTypedArrayFromArrayLike. In particular, deleting
    // Array.prototype[Symbol.iterator] must not make `new Uint8Array(array)`
    // throw. Collect raw values before coercion, retaining the mutation/
    // snapshot rule described by `typed_array_from_snapshot`.
    //
    // A dense ordinary Array whose iteration is the intrinsic one
    // (`dense_spread_source`: its `@@iterator` member is
    // `%Array.prototype.values%`, `%ArrayIteratorPrototype%.next` is the
    // builtin, and no index accessor or inherited index can answer a read)
    // yields exactly its elements in order, and reading that member runs no
    // user code. The iterator protocol then lists what the array-like read
    // lists, without one `next` dispatch per element (`entities` builds its
    // decode tables as `new Uint16Array(<50k-element array>)` at startup).
    let intrinsic = rooted.with_const_ptr::<ArrayHeader, _>(|source| {
        crate::array::dense_spread_source(crate::value::js_nanbox_pointer(source as i64)).is_some()
    });
    let iterator_symbol = crate::symbol::well_known_symbol("iterator");
    let method = if intrinsic || iterator_symbol.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        let symbol =
            f64::from_bits(crate::value::JSValue::pointer(iterator_symbol as *const u8).bits());
        unsafe {
            crate::symbol::js_object_get_symbol_property(
                rooted.with_const_ptr::<ArrayHeader, _>(|source| {
                    crate::value::js_nanbox_pointer(source as i64)
                }),
                symbol,
            )
        }
    };
    let method_bits = method.to_bits();
    let mut raw = crate::gc::RootedSlice::new();
    if method_bits == crate::value::TAG_UNDEFINED || method_bits == crate::value::TAG_NULL {
        let len = rooted.with_const_ptr::<ArrayHeader, _>(|arr| crate::array::js_array_length(arr));
        for index in 0..len {
            raw.push(scope.root_nanbox_f64(
                rooted.with_const_ptr::<ArrayHeader, _>(|arr| {
                    crate::array::array_spec_get(arr, index)
                }),
            ));
        }
    } else {
        let method = scope.root_nanbox_f64(method);
        let iter = match crate::collection_iter::call_with_this_capturing_throw(
            method.get_nanbox_f64(),
            rooted.with_const_ptr::<ArrayHeader, _>(|source| {
                crate::value::js_nanbox_pointer(source as i64)
            }),
            &[],
        ) {
            Ok(iter) => iter,
            Err(error) => crate::exception::rethrow_caught(error),
        };
        let iter_rooted = scope.root_nanbox_f64(iter);
        let next_rooted = scope.root_nanbox_f64(crate::collection_iter::iterator_next_method(iter));
        while let Some(value) = crate::collection_iter::iterator_next_value(
            iter_rooted.get_nanbox_f64(),
            next_rooted.get_nanbox_f64(),
        ) {
            raw.push(scope.root_nanbox_f64(value));
        }
    }
    unsafe { typed_array_from_rooted_snapshot(kind, &raw) }
}
