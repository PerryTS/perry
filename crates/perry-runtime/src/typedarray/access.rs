//! TypedArray element access FFI: `length`, `get`/`set`, `at`, dynamic-key
//! `[[Get]]`, `set(source, offset)`, `copyWithin`, and the Uint8-specialized
//! get/set. Split out of `typedarray/mod.rs`.

use super::*;

use crate::array::ArrayHeader;

/// Element count.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_length(ta: *const TypedArrayHeader) -> i32 {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return 0;
    }
    unsafe {
        if crate::native_arena::is_native_typed_view(ta) {
            crate::native_arena::validate_view_alive(
                crate::native_arena::native_view_from_typed_array(ta),
            );
        }
        crate::typedarray::element_length(ta) as i32
    }
}

/// `ta[i]` — returns plain f64 numeric value (NOT NaN-boxed).
///
/// #8100: codegen emits this for a local whose DECLARED type is a typed array
/// even after the binding was reassigned (`is_width_tracked_typed_array_
/// receiver` keeps the hint on purpose — see its #7494 comment — and pays for
/// that with the promise that this helper re-validates the receiver's actual
/// GC kind). `clean_ta_ptr` does not validate anything but the magnitude, so
/// a plain array landing here was read AS a `TypedArrayHeader` and every
/// element came back `0`. Classify first, then dispatch: a non-typed-array
/// receiver takes the ordinary `[[Get]]`, exactly as if the static hint had
/// never existed.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_get(ta: *const TypedArrayHeader, index: i32) -> f64 {
    let cell = match classify_element_read_receiver(ta as u64) {
        ElementReadReceiver::TypedArray(cell) => cell,
        ElementReadReceiver::Ordinary(receiver) => {
            return crate::value::js_dyn_index_get(receiver, f64::from(index));
        }
        // Was `0.0`. `undefined` is the ECMAScript answer and the one node
        // prints: `let P: Int32Array = new Int32Array(1); P = 42 as any; P[0]`
        // is `undefined`, not `0`.
        ElementReadReceiver::Absent => return f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    cell.validate_native_view_alive();
    if index < 0 || index as u32 >= cell.length() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    unsafe { load_at_cell(&cell, index as usize) }
}

/// `ta[key]` (10.4.5.4 [[Get]] of an integer-indexed exotic object) for the
/// typed array cell `raw` of any kind, which compiled code admitted by its
/// type byte after the receiver missed the kind its read site expected
/// (`ta_element_read` in perry-codegen): a Number `key` that is an integral
/// in-bounds index reads that element, every other Number reads `undefined`
/// (its CanonicalNumericIndexString is no valid integer index). Any other key
/// takes the complete `[[Get]]`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_typed_array_get_number_key(raw: i64, key: f64) -> f64 {
    let ta = raw as usize as *const TypedArrayHeader;
    if !crate::JSValue::from_bits(key.to_bits()).is_number() {
        return crate::value::js_dyn_index_get(crate::value::js_nanbox_pointer(raw), key);
    }
    // The caller admitted the cell: its owner's type byte classifies the
    // storage (a native arena view, a shared buffer) without a second proof.
    let owner = crate::buffer::store::owner(ta as usize);
    let owner_type = (*crate::buffer::store::header(owner)).obj_type;
    if owner_type == crate::gc::GC_TYPE_NATIVE_ARENA_OWNER
        && crate::buffer::store::is_view(ta as usize)
    {
        crate::native_arena::validate_view_alive(
            crate::native_arena::native_view_from_typed_array(ta),
        );
    }
    let idx = key as i64;
    if idx as f64 != key || idx < 0 || idx >= crate::typedarray::element_length(ta) as i64 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let shared = owner_type & !crate::codegen_abi::BYTES_TYPE_VIEW
        == crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER;
    load_at_shared(ta, idx as usize, shared)
}

/// Read the exact raw lane bits of a BigInt64Array/BigUint64Array element.
///
/// Cross-crate structured-clone snapshots use this instead of
/// `js_typed_array_get`, whose JS-facing result is a freshly allocated
/// NaN-boxed BigInt pointer. Returning the stored lane avoids retaining a
/// transient heap pointer and preserves all 64 bits.
pub fn bigint_lane_bits(ta: *const TypedArrayHeader, index: i32) -> Option<u64> {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() || index < 0 {
        return None;
    }
    unsafe {
        if crate::native_arena::is_native_typed_view(ta) {
            crate::native_arena::validate_view_alive(
                crate::native_arena::native_view_from_typed_array(ta),
            );
        }
        if index as u32 >= crate::typedarray::element_length(ta)
            || !matches!(
                crate::typedarray::element_kind(ta),
                KIND_BIGINT64 | KIND_BIGUINT64
            )
        {
            return None;
        }
        let slot = data_ptr(ta).add(
            index as usize
                * crate::typedarray::elem_size_for_kind(crate::typedarray::element_kind(ta)),
        );
        Some(*(slot as *const u64))
    }
}

/// Restore one exact raw BigInt64Array/BigUint64Array lane.
pub fn set_bigint_lane_bits(ta: *mut TypedArrayHeader, index: i32, bits: u64) -> bool {
    let ta = clean_ta_ptr(ta) as *mut TypedArrayHeader;
    if ta.is_null() || index < 0 {
        return false;
    }
    unsafe {
        if crate::native_arena::is_native_typed_view(ta as *const TypedArrayHeader) {
            crate::native_arena::validate_view_alive(
                crate::native_arena::native_view_from_typed_array(ta as *const TypedArrayHeader),
            );
        }
        if index as u32 >= crate::typedarray::element_length(ta)
            || !matches!(
                crate::typedarray::element_kind(ta),
                KIND_BIGINT64 | KIND_BIGUINT64
            )
        {
            return false;
        }
        let slot = data_ptr(ta).add(
            index as usize
                * crate::typedarray::elem_size_for_kind(crate::typedarray::element_kind(ta)),
        );
        *(slot as *mut u64) = bits;
        true
    }
}

/// #2063 — dynamic / string-key `[[Get]]` on a TypedArray (`ta[key]`).
///
/// The codegen element-read fast path only fires for statically-proven
/// numeric indices. A string key reaches here instead of being blindly
/// coerced to an integer index (a NaN-boxed string `fptosi`'d to 0, so
/// `ta["copyWithin"]` / `ta[m]` returned element 0 — `typeof` was "number" —
/// and `ta["2"]` returned element 0 instead of element 2). This implements
/// the ECMAScript IntegerIndexedExotic `[[Get]]` dispatch:
///   * canonical numeric index string → integer-indexed element read
///     (bounds-checked; out-of-range → undefined),
///   * any other string → ordinary `[[Get]]` (named / prototype property) via
///     the same `js_object_get_field_by_name_f64` the dotted `ta.copyWithin`
///     PropertyGet path uses (resolves the reified method once #2059 lands;
///     undefined until then — never a stray element value),
///   * a numeric (non-string) key → integer-indexed element read only when it
///     is a valid integer index; fractional numeric keys read `undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_index_get_dynamic(ta: *const TypedArrayHeader, key: f64) -> f64 {
    unsafe { crate::typedarray_props::typed_array_index_get_dynamic(ta as usize, key) }
}

// #2063: force-keep the dynamic-key getter under LTO / auto-optimize. Like
// `js_dyn_index_get`, this export has zero internal Rust callers — it is only
// invoked from generated LLVM IR (codegen emits the call in
// `perry-codegen/src/expr/index_get.rs`), so a whole-program bitcode link is
// free to internalize and dead-strip it. The `#[used]` anchor pins it.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TYPED_ARRAY_INDEX_GET_DYNAMIC: extern "C" fn(*const TypedArrayHeader, f64) -> f64 =
    js_typed_array_index_get_dynamic;

/// `ta.at(i)` with negative-index support.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_at(ta: *const TypedArrayHeader, index: f64) -> f64 {
    let ta = clean_ta_ptr(ta);
    if ta.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    unsafe {
        if crate::native_arena::is_native_typed_view(ta) {
            crate::native_arena::validate_view_alive(
                crate::native_arena::native_view_from_typed_array(ta),
            );
        }
        let len = crate::buffer::store::validated_length(ta as usize) as i64;
        // Only a coercion that can run JS can invalidate the original bound.
        let (index, current) = if crate::value::JSValue::from_bits(index.to_bits()).is_number() {
            (index, len)
        } else {
            let (index, _) =
                crate::array::index_operand_across(ta as *const crate::array::ArrayHeader, index);
            (index, crate::typedarray::element_length(ta) as i64)
        };
        let mut idx = index as i64;
        if idx < 0 {
            idx += len;
        }
        if idx < 0 || idx >= len.min(current) {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        }
        load_at(ta, idx as usize)
    }
}

/// `ta[i] = value`.
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_set(ta: *mut TypedArrayHeader, index: i32, value: f64) {
    // Mirror `js_typed_array_get`'s receiver validation. TypeScript's erased
    // declarations and the function-inlining pass can route a Buffer-backed
    // Uint8Array (or a reassigned plain receiver) through this generic helper.
    // BufferHeader has data at +8 while TypedArrayHeader has data at +16, so
    // interpreting the former as the latter silently drops/corrupts stores.
    let cell = match classify_element_read_receiver(ta as u64) {
        ElementReadReceiver::TypedArray(cell) => cell,
        ElementReadReceiver::Ordinary(receiver) => {
            // A host-heap Uint8Array fails the byte-cell ownership proof and
            // lands here: TypedArraySetElement on its native byte owner.
            #[cfg(feature = "native-host-objects")]
            if crate::object::global_this::host_binary_intrinsics::family(receiver) == Some(15) {
                let receiver_ta = ((receiver.to_bits() & crate::value::POINTER_MASK) as usize)
                    as *mut TypedArrayHeader;
                let scope = crate::gc::RuntimeHandleScope::new();
                let owner = scope.root_raw_mut_ptr(receiver_ta);
                let (number, ta) = owner
                    .across_mut::<TypedArrayHeader, _>(|| crate::builtins::js_number_coerce(value));
                let raw = ta as usize;
                if index >= 0
                    && !crate::buffer::is_detached_buffer(raw)
                    && !unsafe { crate::buffer::store::out_of_bounds(raw) }
                    && (index as usize) < unsafe { crate::buffer::store::length(raw) }
                {
                    unsafe { store_at(ta, index as usize, number) }
                }
                return;
            }
            crate::value::js_dyn_index_set(receiver, f64::from(index), value);
            return;
        }
        ElementReadReceiver::Absent => return,
    };
    typed_array_set_element(cell, i64::from(index), value);
}

/// ToNumber of `value` runs no user code and allocates nothing: a Number,
/// `undefined`, `null` or a Boolean. Every other value (a string, which may
/// be flattened; an object or class value, which runs `ToPrimitive`; a
/// Symbol or BigInt, which throws) may.
#[inline(always)]
fn to_number_is_pure(value: f64) -> bool {
    crate::value::JSValue::from_bits(value.to_bits()).is_number() || value.to_bits() >> 48 == 0x7FFC
}

/// TypedArraySetElement (ECMA-262 §10.4.5.16) on the admitted typed-array
/// `cell`: `ta[index] = value` for an integral `index`.
///
/// Step 1 converts the value (ToBigInt for a BigInt kind, ToNumber
/// otherwise) BEFORE step 2 validates the index. A conversion that may run
/// user code or collect runs inside [`TypedArrayCell::across`], which
/// consumes the admission and admits the cell again after it, so the bound and
/// the store read the cell as the conversion left it (detached, shrunk or
/// moved). A pure conversion runs no code and allocates nothing: the one
/// admission covers the bound and the store, and the conversion of a value
/// for an invalid index is skipped because it is unobservable.
pub(crate) fn typed_array_set_element(cell: TypedArrayCell, index: i64, value: f64) {
    cell.validate_native_view_alive();
    let kind = cell.kind();
    let bigint_kind = kind == KIND_BIGINT64 || kind == KIND_BIGUINT64;
    if bigint_kind || !to_number_is_pure(value) {
        // IntegerIndexedElementSet on a bigint view performs `ToBigInt` — a
        // Number throws `TypeError`. The NaN-boxed BigInt goes straight to
        // the store (NOT through `jsvalue_to_f64`, which maps it to NaN).
        let (converted, cell) = cell.across(|| {
            if bigint_kind {
                bigint::to_bigint_for_store(value)
            } else {
                jsvalue_to_f64(value)
            }
        });
        let Some(cell) = cell else {
            return;
        };
        cell.validate_native_view_alive();
        if index >= 0 && index < i64::from(cell.length()) {
            unsafe { store_at_cell(&cell, index as usize, converted) }
        }
        return;
    }
    if index >= 0 && index < i64::from(cell.length()) {
        unsafe { store_at_cell(&cell, index as usize, jsvalue_to_f64(value)) }
    }
}

/// Classified source for `TypedArray.prototype.set`. A typed-array / Buffer
/// source is coercion-free and is read into a `Vec` up front so an overlapping
/// source copies correctly (#2879). An array-like source is left unmaterialized
/// so the caller can interleave Get + ToNumber/ToBigInt + Set per element
/// (§23.2.3.24.1 SetTypedArrayFromArrayLike), which is observable: a throwing
/// element coercion must leave earlier elements written.
enum SetSource {
    /// A Buffer: its elements are bytes, copied by [`copy_bytes`].
    Bytes(*const crate::buffer::BufferHeader),
    /// Primitive string source: one single-unit string per element.
    CodeUnits(Vec<u16>),
    /// Another typed array: coercion-free, copied by [`copy_typed_array`].
    TypedArray(*const TypedArrayHeader),
    /// Plain JS `Array` source — read+coerce each slot lazily.
    Array(*const ArrayHeader, usize),
    /// Array-like object source — `length` already coerced; read keys lazily.
    ArrayLike(*const crate::object::ObjectHeader, usize),
    /// Recognized but contributes no elements (ArrayBuffer / primitive → len 0).
    Empty,
}

/// `ToLength` clamped to `usize`: NaN/≤0 → 0, else `min(⌊n⌋, 2^53-1)`.
fn to_length_usize(n: f64) -> usize {
    if n.is_nan() || n <= 0.0 {
        0
    } else {
        n.trunc().min(9007199254740991.0) as usize
    }
}

/// Classify a `TypedArray.prototype.set` source. Returns `None` only for
/// null/undefined (caller throws TypeError). `dst_kind` validates BigInt/Number
/// copy rules up front for typed-array / Buffer sources.
unsafe fn classify_set_source(source_value: f64, dst_kind: u8) -> Option<SetSource> {
    let v = crate::value::JSValue::from_bits(source_value.to_bits());
    if v.is_null() || v.is_undefined() {
        return None;
    }
    // A primitive string source: `ToObject("567")` is an array-like of
    // single-char strings (length 3, "5"/"6"/"7"), each coerced per kind —
    // `ta.set("567")` writes 5, 6, 7 (test262 set/array-arg-primitive-toobject).
    if v.is_any_string() {
        let units = crate::string::with_string_value_bytes(
            source_value,
            crate::punycode::decode_wtf8_to_utf16_units,
        );
        return Some(SetSource::CodeUnits(units.unwrap_or_default()));
    }
    let bits = source_value.to_bits();
    let top16 = bits >> 48;
    let addr = if top16 == 0x7FFD {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if top16 == 0 && bits >= 0x10000 && crate::buffer::header_is_owned(bits as usize) {
        // A raw word must be vouched for by the allocator before the probes
        // below read its header (#10694); a subnormal number has this shape.
        bits as usize
    } else {
        return Some(SetSource::Empty);
    };

    // Source is another typed array (coercion-free).
    if lookup_typed_array_kind(addr).is_some() {
        let src = addr as *const TypedArrayHeader;
        bigint::validate_copy_kinds(dst_kind, crate::typedarray::element_kind(src));
        return Some(SetSource::TypedArray(src));
    }

    // Perry's Uint8Array is Buffer-backed; treat it as a numeric typed-array
    // source instead of reading its bytes as f64 array slots.
    if crate::buffer::is_registered_buffer(addr) {
        if crate::buffer::is_any_array_buffer(addr) {
            return Some(SetSource::Empty);
        }
        if bigint::is_bigint_kind(dst_kind) {
            bigint::throw_bigint_number_mix();
        }
        return Some(SetSource::Bytes(addr as *const crate::buffer::BufferHeader));
    }

    if addr >= crate::gc::GC_HEADER_SIZE + 0x1000
        && crate::object::is_valid_obj_ptr(addr as *const u8)
    {
        let header =
            (addr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let obj_type = (*header).obj_type;
        if crate::gc_type_is_array!(obj_type) {
            let arr = addr as *const ArrayHeader;
            let len = crate::array::js_array_length(arr) as usize;
            return Some(SetSource::Array(arr, len));
        }
        if crate::gc_type_is_object!(obj_type) {
            // Array-like object: LengthOfArrayLike = ToLength(ToNumber(Get(o,"length"))).
            // Both can run user code that collects and moves the object.
            let scope = crate::gc::RuntimeHandleScope::new();
            let obj = scope.root_raw_const_ptr(addr as *const crate::object::ObjectHeader);
            let len_key = crate::string::js_string_from_bytes(b"length".as_ptr(), 6);
            let len_field =
                obj.with_const_ptr(|obj| crate::object::js_object_get_field_by_name(obj, len_key));
            let (len_num, obj) = obj.across_const::<crate::object::ObjectHeader, _>(|| {
                crate::builtins::js_number_coerce(f64::from_bits(len_field.bits()))
            });
            return Some(SetSource::ArrayLike(obj, to_length_usize(len_num)));
        }
    }

    Some(SetSource::Empty)
}

/// `typed_array_has_shared_backing` without its typed-array lookup: the caller
/// resolved `cell` as a byte cell.
unsafe fn has_shared_owner(cell: usize) -> bool {
    (*crate::buffer::store::header(crate::buffer::store::owner(cell))).obj_type & !0x20
        == crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER
}

/// `ta`'s element storage resolved once for a run of stores that runs no user
/// code and allocates nothing: the element kind, its width and the address of
/// element `base`. `None` for shared memory, whose stores keep the
/// per-element atomic width of `store_at`.
unsafe fn resolved_destination(
    ta: *mut TypedArrayHeader,
    base: usize,
) -> Option<(u8, usize, *mut u8)> {
    if has_shared_owner(ta as usize) {
        return None;
    }
    let kind = crate::typedarray::element_kind(ta);
    let size = crate::typedarray::elem_size_for_kind(kind);
    Some((kind, size, data_ptr_mut(ta).add(base * size)))
}

/// SetTypedArrayFromArrayLike for the leading elements of the Array `arr`
/// that are plain Numbers (`len` > 0 of them read): `Get` of an element below
/// the length of a dense array without element descriptors is its slot, and
/// `ToNumber` of a plain double is the double, so no element runs user code
/// and the destination resolved once stays valid. Returns how many leading
/// elements were stored; the caller's per-element `Get` + `ToNumber` + `Set`
/// continues at the first one that is not a plain Number (a hole, a tagged
/// value), or at 0 when the array or the destination is not of that kind.
unsafe fn store_number_prefix(
    ta: *mut TypedArrayHeader,
    base: usize,
    arr: *const ArrayHeader,
    len: usize,
) -> usize {
    if len == 0 {
        return 0;
    }
    let Some(header) = crate::value::addr_class::try_read_gc_header(arr as usize) else {
        return 0;
    };
    if !crate::gc_type_is_array!(header.obj_type)
        || header.gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
        || (*arr).length > (*arr).capacity
        || crate::array::array_has_element_descriptors_resolved(arr)
    {
        return 0;
    }
    let Some((kind, size, dst)) = resolved_destination(ta, base) else {
        return 0;
    };
    let n = len.min((*arr).length as usize);
    let src = crate::array::array_elements_ptr(arr) as *const u64;
    match kind {
        KIND_FLOAT32 => number_prefix::<KIND_FLOAT32>(dst, size, src, n),
        KIND_FLOAT64 => number_prefix::<KIND_FLOAT64>(dst, size, src, n),
        KIND_INT32 => number_prefix::<KIND_INT32>(dst, size, src, n),
        KIND_UINT32 => number_prefix::<KIND_UINT32>(dst, size, src, n),
        KIND_INT16 => number_prefix::<KIND_INT16>(dst, size, src, n),
        KIND_UINT16 => number_prefix::<KIND_UINT16>(dst, size, src, n),
        KIND_INT8 => number_prefix::<KIND_INT8>(dst, size, src, n),
        KIND_UINT8 => number_prefix::<KIND_UINT8>(dst, size, src, n),
        KIND_UINT8_CLAMPED => number_prefix::<KIND_UINT8_CLAMPED>(dst, size, src, n),
        KIND_FLOAT16 => number_prefix::<KIND_FLOAT16>(dst, size, src, n),
        _ => 0,
    }
}

/// [`store_number_prefix`]'s loop for one element kind: the leading plain
/// doubles of the `n` NaN-boxed words at `src`, converted and stored.
#[inline(always)]
unsafe fn number_prefix<const KIND: u8>(
    dst: *mut u8,
    size: usize,
    src: *const u64,
    n: usize,
) -> usize {
    let mut k = 0;
    while k < n {
        let bits = *src.add(k);
        // Below the NaN-box tag band: a plain double (`js_number_coerce`'s
        // identity arm).
        if bits & 0x7FFF_0000_0000_0000 >= 0x7FF9_0000_0000_0000 {
            break;
        }
        store_raw(dst.add(k * size), KIND, f64::from_bits(bits));
        k += 1;
    }
    k
}

/// [`copy_typed_array`] of the first `len` bytes of the Buffer `src`. An
/// element of one byte takes them as they are, with memmove semantics; for
/// another kind or shared memory they are read before the first store.
unsafe fn copy_bytes(
    ta: *mut TypedArrayHeader,
    base: usize,
    src: *const crate::buffer::BufferHeader,
    len: usize,
) {
    if len > 0
        && !has_shared_owner(src as usize)
        && let Some((KIND_INT8 | KIND_UINT8 | KIND_UINT8_CLAMPED, _, dst)) =
            resolved_destination(ta, base)
    {
        // GC_STORE_AUDIT(POINTER_FREE): element bytes of two data buffers.
        std::ptr::copy(crate::buffer::store::data(src as usize), dst, len);
        return;
    }
    let bytes: Vec<u8> = (0..len)
        .map(|i| crate::buffer::js_buffer_get(src, i as i32) as u8)
        .collect();
    for (i, byte) in bytes.into_iter().enumerate() {
        store_at(ta, base + i, f64::from(byte));
    }
}

/// SetTypedArrayFromTypedArray of `src` (`len` elements, kinds already
/// validated) into `ta` from element `base`. The same element type is a byte
/// copy with memmove semantics, which is the spec's clone-then-copy when both
/// views share a buffer. Other numeric types convert element by element when
/// the two byte ranges are disjoint; an overlapping range, shared memory or
/// a BigInt conversion reads the source into a buffer first.
unsafe fn copy_typed_array(
    ta: *mut TypedArrayHeader,
    base: usize,
    src: *const TypedArrayHeader,
    len: usize,
) {
    if len == 0 {
        return;
    }
    let skind = crate::typedarray::element_kind(src);
    if !typed_array_has_shared_backing(src)
        && let Some((dkind, dsize, dst)) = resolved_destination(ta, base)
    {
        let ssize = crate::typedarray::elem_size_for_kind(skind);
        let sp = data_ptr(src);
        if skind == dkind {
            std::ptr::copy(sp, dst, len * dsize);
            return;
        }
        let (s0, s1) = (sp as usize, sp as usize + len * ssize);
        let (d0, d1) = (dst as usize, dst as usize + len * dsize);
        if !bigint::is_bigint_kind(skind) && (s1 <= d0 || d1 <= s0) {
            for i in 0..len {
                store_raw(
                    dst.add(i * dsize),
                    dkind,
                    load_number_raw(sp.add(i * ssize), skind),
                );
            }
            return;
        }
    }
    // The kinds are validated: both sides are BigInt or neither is.
    if bigint::is_bigint_kind(skind) {
        let lanes: Vec<u64> = (0..len).map(|i| bigint::load_lane(src, i)).collect();
        for (i, bits) in lanes.into_iter().enumerate() {
            bigint::store_lane(ta, base + i, bits);
        }
        return;
    }
    let mut elems = Vec::with_capacity(len);
    for i in 0..len {
        elems.push(load_at(src, i));
    }
    for (i, v) in elems.into_iter().enumerate() {
        store_at(ta, base + i, v);
    }
}

/// `TypedArray.prototype.set(source, offset?)` — bulk-copy/coerce the source
/// elements into the receiver starting at `offset`. Validates the range
/// (throws `RangeError` when `offset + source.length > target.length`) and
/// returns `undefined`. Source reads are buffered into a `Vec` first so an
/// overlapping typed-array source copies correctly (#2879).
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_set_from(
    ta: *mut TypedArrayHeader,
    source_value: f64,
    offset_value: f64,
) -> f64 {
    let ta = clean_ta_ptr(ta) as *mut TypedArrayHeader;
    if ta.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // The conversions below run user code that can collect: the source can move,
    // and the receiver (which does not) can lose its last reference.
    let scope = crate::gc::RuntimeHandleScope::new();
    let _kept = scope.root_raw_mut_ptr(ta);
    let source_root = scope.root_nanbox_f64(source_value);
    // targetOffset = ToIntegerOrInfinity(offset): ToNumber (valueOf-aware),
    // NaN → 0, ±Infinity preserved so a negative/out-of-range infinite offset
    // still throws RangeError below.
    let offset_num = crate::builtins::js_number_coerce(offset_value);
    let offset = if offset_num.is_nan() {
        0.0
    } else {
        offset_num.trunc()
    };
    unsafe {
        let kind = crate::typedarray::element_kind(ta);
        if offset < 0.0 {
            throw_range_error(b"offset is out of bounds");
        }
        let target_len = crate::buffer::store::validated_length(ta as usize) as f64;
        let source = match classify_set_source(source_root.get_nanbox_f64(), kind) {
            Some(s) => s,
            None => throw_type_error(b"Cannot convert undefined or null to object"),
        };
        let src_len = match &source {
            SetSource::Bytes(src) => crate::buffer::store::validated_length(*src as usize),
            SetSource::CodeUnits(v) => v.len(),
            SetSource::TypedArray(src) => crate::buffer::store::validated_length(*src as usize),
            SetSource::Array(_, n) | SetSource::ArrayLike(_, n) => *n,
            SetSource::Empty => 0,
        };
        // Range validation precedes any element write (RangeError). ±Inf offsets
        // are handled naturally by the f64 comparison.
        if offset + src_len as f64 > target_len {
            throw_range_error(b"offset is out of bounds");
        }
        let base = offset as usize;
        let is_bigint = bigint::is_bigint_kind(kind);
        // TypedArraySetElement: the bound is read after the conversion, which can
        // detach or shrink the receiver's buffer.
        let convert_and_store = |index: usize, raw: f64| {
            let v = bigint::coerce_for_kind(kind, raw);
            if index < crate::typedarray::element_length(ta) as usize {
                store_at(ta, index, v);
            }
        };
        match source {
            SetSource::Bytes(src) => copy_bytes(ta, base, src, src_len),
            // SetTypedArrayFromArrayLike: interleave Get + ToNumber/ToBigInt + Set
            // per element so a throwing element coercion leaves earlier elements
            // written ("values are set until exception").
            SetSource::TypedArray(src) => copy_typed_array(ta, base, src, src_len),
            SetSource::CodeUnits(units) => {
                for (k, unit) in units.into_iter().enumerate() {
                    let hdr = crate::string::string_from_code_unit(unit);
                    convert_and_store(base + k, crate::value::js_nanbox_string(hdr as i64));
                }
            }
            SetSource::Array(arr, len) => {
                let stored = if is_bigint {
                    0
                } else {
                    store_number_prefix(ta, base, arr, len)
                };
                let arr = scope.root_raw_const_ptr(arr);
                for k in stored..len {
                    let raw =
                        arr.with_const_ptr(|arr| crate::array::js_array_get_f64(arr, k as u32));
                    convert_and_store(base + k, raw);
                }
            }
            SetSource::ArrayLike(obj, len) => {
                let obj = scope.root_raw_const_ptr(obj);
                for k in 0..len {
                    let key = k.to_string();
                    let key_ptr =
                        crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
                    let raw = obj.with_const_ptr(|obj| {
                        crate::object::js_object_get_field_by_name(obj, key_ptr)
                    });
                    convert_and_store(base + k, f64::from_bits(raw.bits()));
                }
            }
            SetSource::Empty => {}
        }
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `TypedArray.prototype.copyWithin(target, start, end?)` — copy the element
/// block `[start, end)` to `target`, mutating the receiver in place and
/// returning it. Uses per-kind `load_at`/`store_at` (NOT boxed Array slots)
/// and buffers the read block so overlapping ranges copy correctly (#2879).
#[unsafe(no_mangle)]
pub extern "C" fn js_typed_array_copy_within(
    ta: *mut TypedArrayHeader,
    target_value: f64,
    start_value: f64,
    end_value: f64,
) -> *mut TypedArrayHeader {
    let ta = clean_ta_ptr(ta) as *mut TypedArrayHeader;
    if ta.is_null() {
        return ta;
    }
    // Each conversion can run a `valueOf` that collects: the operands are read
    // from their roots, and the receiver (which does not move) stays alive.
    let scope = crate::gc::RuntimeHandleScope::new();
    let _kept = scope.root_raw_mut_ptr(ta);
    let args_buf = [target_value, start_value, end_value];
    let args = scope.root_args(&args_buf);
    unsafe {
        let len = crate::buffer::store::validated_length(ta as usize) as i64;
        let rel = |v: f64| -> i64 {
            let n = jsvalue_to_f64(v);
            if n.is_nan() {
                return 0;
            }
            if !n.is_finite() {
                return if n > 0.0 { len } else { 0 };
            }
            let idx = n.trunc() as i64;
            if idx < 0 {
                (len + idx).max(0)
            } else {
                idx.min(len)
            }
        };
        // `end` defaults to len when the argument is undefined.
        let end_is_undefined = crate::value::JSValue::from_bits(end_value.to_bits()).is_undefined();
        let to = rel(args.at(0));
        let from = rel(args.at(1));
        let final_ = if end_is_undefined {
            len
        } else {
            rel(args.at(2))
        };
        let count = (final_ - from).min(len - to);
        if count <= 0 {
            return ta;
        }
        let current = crate::buffer::store::validated_length(ta as usize) as i64;
        let count = count.min(current - from).min(current - to).max(0) as usize;
        let from = from as usize;
        let to = to as usize;
        // The bytes are copied as they are (23.2.3.6 step 17), and the kinds of
        // both blocks are one: a move within the receiver's memory. Nothing
        // above it left a conversion to run.
        if let Some((_, size, dst)) = resolved_destination(ta, to) {
            // GC_STORE_AUDIT(POINTER_FREE): element bytes within one data buffer.
            std::ptr::copy(data_ptr(ta).add(from * size), dst, count * size);
            return ta;
        }
        // Buffer the source block first (overlap-safe).
        if bigint::is_bigint_kind(crate::typedarray::element_kind(ta)) {
            let block: Vec<u64> = (0..count)
                .map(|i| bigint::load_lane(ta, from + i))
                .collect();
            for (i, bits) in block.into_iter().enumerate() {
                bigint::store_lane(ta, to + i, bits);
            }
            return ta;
        }
        let block: Vec<f64> = (0..count).map(|i| load_at(ta, from + i)).collect();
        for (i, v) in block.into_iter().enumerate() {
            store_at(ta, to + i, v);
        }
    }
    ta
}

/// `uint8array[i]` / `buffer[i]` read as a raw byte. See
/// [`js_uint8array_index_get_value`] for the JS-value twin and for the #8111
/// stale-static-hint dispatch both share.
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_get(target: *const TypedArrayHeader, index: i32) -> i32 {
    let addr = strip_nanbox(target as u64);
    if addr < 0x1000 || index < 0 {
        return 0;
    }
    // #10515: an admitted owning byte view answers before the typed-array and
    // buffer registry probes (`is_registered_buffer_slow` was ~48% of a
    // `Uint8Array`-parameter loop).
    if let Some(byte) = crate::buffer::admitted_u8_read(addr, index) {
        return i32::from(byte);
    }
    let value = if lookup_typed_array_kind(addr).is_some() {
        js_typed_array_get(addr as *const TypedArrayHeader, index)
    } else if crate::buffer::is_registered_buffer(addr) {
        return crate::buffer::js_buffer_get(addr as *const crate::buffer::BufferHeader, index);
    } else {
        // #8111: not a registered typed array and not a registered buffer, so
        // the `Uint8Array` / `Buffer` static type codegen keyed on was a stale
        // hint. `js_typed_array_get` performs #8109's
        // `classify_element_read_receiver` dispatch on our behalf.
        js_typed_array_get(addr as *const TypedArrayHeader, index)
    };
    // This accessor's ABI is a byte-typed i32, so an `undefined` (absent
    // receiver, or out of range) collapses to the `0` byte sentinel the caller
    // expects (#6088), and a recovered non-number element takes ToNumber
    // rather than having its NaN-box bits reinterpreted as an integer.
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        return 0;
    }
    let n = jsvalue_to_f64(value);
    if n.is_finite() { n as i32 } else { 0 }
}

/// `uint8array[i]` / `buffer[i]` read as a JS value. Mirrors the dispatch of
/// the native i32 accessor `js_uint8array_get` (a real Uint8Array
/// `TypedArrayHeader`, or a Buffer-backed registered buffer), but an
/// out-of-range canonical integer index reads `undefined` — the ECMAScript
/// IntegerIndexedExotic `[[Get]]` semantics — NOT the `0` byte-sentinel the
/// i32 accessor is forced to return (#6088). `js_typed_array_get` and
/// `js_buffer_index_get_value` both already yield `undefined` for out-of-range,
/// so each arm forwards directly.
///
/// #8111: codegen picks this helper from `is_uint8array_receiver`
/// (`perry-codegen/src/expr/index_get.rs`), which reads `receiver_class_name`
/// and so still fires for a local DECLARED `Uint8Array` whose binding was
/// reassigned — the `Uint8Array`-specialized twin of the #8100 defect. Two
/// arms used to answer `undefined` for a receiver that is perfectly
/// readable: a registered typed array of the WRONG kind, and anything the
/// registry does not know at all. Both now dispatch.
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_index_get_value(
    target: *const TypedArrayHeader,
    index: i32,
) -> f64 {
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let addr = strip_nanbox(target as u64);
    if addr < 0x1000 || index < 0 {
        return undefined;
    }
    if let Some(byte) = crate::buffer::admitted_u8_read(addr, index) {
        return f64::from(byte);
    }
    if lookup_typed_array_kind(addr).is_some() {
        js_typed_array_get(addr as *const TypedArrayHeader, index)
    } else if crate::buffer::is_registered_buffer(addr) {
        crate::buffer::js_buffer_index_get_value(addr as *const crate::buffer::BufferHeader, index)
    } else {
        // #8111: the `Uint8Array` static type was a stale hint — the binding
        // was reassigned. Answering `undefined` here dropped the real element.
        // `js_typed_array_get` owns #8109's `classify_element_read_receiver`
        // dispatch, so this arm inherits it: header-wins-on-registry-miss for
        // a real typed array, ordinary `[[Get]]` for a plain array / object /
        // string, `undefined` for a masked-away non-pointer.
        js_typed_array_get(addr as *const TypedArrayHeader, index)
    }
}

// #6088: force-keep the JS-value Uint8Array index getter under LTO /
// auto-optimize — it has zero internal Rust callers (codegen emits the only
// call), so a whole-program bitcode link is otherwise free to dead-strip it.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_UINT8ARRAY_INDEX_GET_VALUE: extern "C" fn(*const TypedArrayHeader, i32) -> f64 =
    js_uint8array_index_get_value;

/// `uint8array[i] = v` / `buffer[i] = v`. See
/// [`js_uint8array_index_get_value`] for the #8111 stale-static-hint dispatch
/// this shares, and the trailing arm below for the one residual its i32 value
/// ABI cannot close.
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_set(target: *mut TypedArrayHeader, index: i32, value: i32) {
    let addr = strip_nanbox(target as u64);
    if addr < 0x1000 || index < 0 {
        return;
    }
    if crate::buffer::admitted_u8_write(addr, index, (value & 0xFF) as u8) {
        return;
    }
    if lookup_typed_array_kind(addr).is_some() {
        js_typed_array_set(addr as *mut TypedArrayHeader, index, f64::from(value));
    } else if crate::buffer::is_registered_buffer(addr) {
        crate::buffer::js_buffer_set(addr as *mut crate::buffer::BufferHeader, index, value);
    } else {
        // #8111, store side. The read helpers above recover the element; a
        // dropped STORE is the same defect one call earlier, and it is the
        // more damaging half — `Q[0] = 5` left no trace at all.
        //
        // The receiver question is the one #8109 already answers, so ask it
        // the same way rather than adding a third classifier. Only a
        // POSITIVELY identified receiver is diverted:
        //
        // * `TypedArray` — a `GC_TYPE_TYPED_ARRAY` / `GC_TYPE_NATIVE_TYPED_
        //   VIEW` header the registry missed; `js_typed_array_set` is
        //   kind-generic (it reads `crate::typedarray::element_kind(ta)`).
        // * `Ordinary` — a plain array, object, or anything else indexable.
        //   `js_dyn_index_set` is the `[[Set]]` this access would have taken
        //   if the stale static hint had never existed.
        // * `Absent` — nothing indexable; drop the store, which is what a
        //   write through a non-object primitive does in sloppy mode.
        //
        // RESIDUAL (pre-existing, not introduced here): codegen narrows this
        // helper's `value` to i32 at the call site (`fptosi`, perry-codegen
        // `expr/arrays_finds.rs`'s `Uint8ArraySet` arm) because the declared
        // receiver is a byte view. A FRACTIONAL value written through a
        // reassigned binding therefore arrives already truncated, so
        // `Q[0] = 1.5` stores `1` where node stores `1.5`. Closing that needs
        // an f64-valued entry point, not a runtime-side dispatch.
        match crate::typedarray::classify_element_read_receiver(target as u64) {
            ElementReadReceiver::TypedArray(cell) => {
                typed_array_set_element(cell, i64::from(index), f64::from(value));
            }
            ElementReadReceiver::Ordinary(receiver) => {
                crate::value::js_dyn_index_set(receiver, f64::from(index), f64::from(value));
            }
            ElementReadReceiver::Absent => {}
        }
    }
}

/// Entry proof for an immutable typed-array parameter. This is a receiver
/// proof, not a cached data address: `.buffer` can move inline elements to an
/// ArrayBuffer while the parameter remains live. Generated reads reload the
/// storage byte/pointer and length. Native disposable arenas are excluded.
#[unsafe(no_mangle)]
pub extern "C" fn js_ta_read_receiver_is_kind(boxed: f64, kind: i32) -> i32 {
    let value = crate::value::JSValue::from_bits(boxed.to_bits());
    if !value.is_pointer() {
        return 0;
    }
    let addr = value.as_pointer::<TypedArrayHeader>() as usize;
    if !crate::buffer::header_is_owned(addr) {
        return 0;
    }
    i32::from(
        lookup_typed_array_kind(addr) == Some(kind as u8)
            && !crate::native_arena::is_native_typed_view(addr as *const TypedArrayHeader),
    )
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TA_READ_RECEIVER_IS_KIND: extern "C" fn(f64, i32) -> i32 =
    js_ta_read_receiver_is_kind;
