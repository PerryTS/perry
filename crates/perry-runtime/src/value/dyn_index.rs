//! Tag-aware dynamic index get/set + helpers for ambiguous index access.

use super::*;

#[cfg(test)]
thread_local! {
    static TEST_DYN_INDEX_DISPATCH_COUNTS: std::cell::Cell<(u64, u64, u64)> =
        const { std::cell::Cell::new((0, 0, 0)) };
}

#[cfg(test)]
fn test_collection_registry_probe_count() -> (u64, u64) {
    TEST_DYN_INDEX_DISPATCH_COUNTS.with(|counts| {
        let (maps, sets, _) = counts.get();
        (maps, sets)
    })
}

#[cfg(test)]
fn test_receiver_gc_header_read_count() -> u64 {
    TEST_DYN_INDEX_DISPATCH_COUNTS.with(|counts| counts.get().2)
}

#[inline(always)]
fn probe_set_registry(addr: usize) -> bool {
    #[cfg(test)]
    TEST_DYN_INDEX_DISPATCH_COUNTS.with(|counts| {
        let (maps, sets, header_reads) = counts.get();
        counts.set((maps, sets.wrapping_add(1), header_reads));
    });
    crate::set::is_registered_set(addr)
}

#[inline(always)]
fn probe_map_registry(addr: usize) -> bool {
    #[cfg(test)]
    TEST_DYN_INDEX_DISPATCH_COUNTS.with(|counts| {
        let (maps, sets, header_reads) = counts.get();
        counts.set((maps.wrapping_add(1), sets, header_reads));
    });
    crate::map::is_registered_map(addr)
}

/// Read the GC type/flags that both dynamic-index dispatchers already need,
/// after header-less TypedArray and Buffer receivers have been routed.
/// A collection tag only selects a registry; registration still proves ownership.
#[inline(always)]
fn receiver_gc_tag(addr: usize) -> Option<(u8, u8, u16)> {
    unsafe {
        crate::value::addr_class::try_read_gc_header(addr).map(|header| {
            #[cfg(test)]
            TEST_DYN_INDEX_DISPATCH_COUNTS.with(|counts| {
                let (maps, sets, header_reads) = counts.get();
                counts.set((maps, sets, header_reads.wrapping_add(1)));
            });
            (header.obj_type, header.gc_flags, header._reserved)
        })
    }
}

/// `m[k]` on a registered Map/Set: ToPropertyKey(k), then the by-name get,
/// whose Map/Set arm reads own expandos and the prototype chain
/// (`map_set_receiver::map_set_instance_property`). Cold: only collection
/// receivers reach it.
#[cold]
#[inline(never)]
fn collection_keyed_get(raw_ptr: usize, index: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_raw_mut_ptr(raw_ptr as *mut crate::object::ObjectHeader);
    // SAFETY: a NaN-boxed key; ToPropertyKey may run user code (rooted above).
    let key = scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(index) });
    let key = key.get_nanbox_f64();
    if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        let recv_bits = recv.with_const_ptr::<crate::object::ObjectHeader, _>(|recv_ptr| {
            crate::value::js_nanbox_pointer(recv_ptr as i64)
        });
        return unsafe { crate::symbol::js_object_get_symbol_property(recv_bits, key) };
    }
    let key_ptr = js_get_string_pointer_unified(key) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    recv.with_const_ptr::<crate::object::ObjectHeader, _>(|recv_ptr| {
        crate::object::js_object_get_field_by_name_f64(recv_ptr, key_ptr)
    })
}

#[inline(always)]
fn is_registered_collection(addr: usize, obj_type: u8) -> bool {
    match obj_type {
        crate::gc::GC_TYPE_SET => probe_set_registry(addr),
        crate::gc::GC_TYPE_MAP => probe_map_registry(addr),
        _ => false,
    }
}

pub(crate) fn finite_nonnegative_i32_index(index: f64) -> Option<i32> {
    if index.is_finite() && index >= 0.0 && index.fract() == 0.0 && index <= i32::MAX as f64 {
        Some(index as i32)
    } else {
        None
    }
}

pub(crate) fn finite_nonnegative_u32_index(index: f64) -> Option<u32> {
    if index.is_finite() && index >= 0.0 && index.fract() == 0.0 && index < u32::MAX as f64 {
        Some(index as u32)
    } else {
        None
    }
}

/// A canonical non-negative integer array-index string ("0", "2", "10", …) —
/// how a `Buffer`/`Uint8Array` `[[Get]]` treats a STRING key: it reads the byte
/// at that index rather than a named property (`buf["2"]` === `buf[2]`).
/// Leading-zero forms (`"01"`), signs, fractions, and values past `i32::MAX`
/// are ordinary property names, not indices. Reads the `StringHeader` bytes
/// directly (valid for heap and materialized short strings alike).
unsafe fn canonical_buffer_index(key_ptr: *const crate::StringHeader) -> Option<u32> {
    if key_ptr.is_null() {
        return None;
    }
    let len = (*key_ptr).byte_len as usize;
    if len == 0 || len > 10 {
        return None;
    }
    let bytes = std::slice::from_raw_parts(
        (key_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>()),
        len,
    );
    if bytes[0] == b'0' && len > 1 {
        return None;
    }
    let mut val: u64 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val * 10 + u64::from(b - b'0');
    }
    (val <= i32::MAX as u64).then_some(val as u32)
}

/// #10515: the cache-hit arm of `js_dyn_index_get` for an admitted owning
/// byte view, kept out of line so the dispatcher's other receivers pay only
/// the inline admission test.
#[inline(never)]
fn cached_u8_index_get(addr: usize, index: f64) -> Option<f64> {
    let idx = finite_nonnegative_i32_index(index)?;
    crate::buffer::admitted_u8_read(addr, idx).map(f64::from)
}

/// #10515: the cache-hit store arm of `js_dyn_index_set_strict`. Only a
/// Number (or int32 box) is stored here: any other value's ToNumber may run
/// user code, which the full path orders against the bounds check.
#[inline(never)]
fn cached_u8_index_set(addr: usize, index: f64, value: f64) -> bool {
    let v = JSValue::from_bits(value.to_bits());
    if !(v.is_number()) {
        return false;
    }
    let Some(idx) = finite_nonnegative_i32_index(index) else {
        return false;
    };
    crate::buffer::admitted_u8_write(
        addr,
        idx,
        crate::typedarray_hook_slots::jsvalue_to_uint8(value),
    )
}

crate::cteval!(pure);
/// Tag-aware dynamic index dispatch for `obj[key]` where `obj` has unknown
/// static type. Issue #514. Strings → js_string_char_at; objects stringify
/// numeric keys (`obj[0]` is `obj["0"]`), while arrays/buffers keep numeric
/// element reads. LAZY_ARRAY / FORWARDED arrays route through
/// `js_array_get_f64` to chase the materialized chain.
///
/// CTEVAL `pure`: the complete keyed `[[Get]]`, the exit of every guarded
/// element read. It reads cells; the code it can run (a getter, a Proxy
/// trap, ToPropertyKey/ToPrimitive of the key) enters through the runtime
/// call funnels, which the runner's runtime checks (`cteval_callee!`). The
/// declared-pure `js_packed_arraylike_index_get` already ends here for every
/// receiver and key it does not answer itself, and its `[[Set]]` twin
/// `js_dyn_index_set_strict` is declared pure the same way.
#[unsafe(no_mangle)]
pub extern "C" fn js_dyn_index_get(value: f64, index: f64) -> f64 {
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(value) = crate::web_ffi::members::read_value(value, index) {
        return value;
    }
    let bits = value.to_bits();
    // RequireObjectCoercible(base): `null[i]` / `undefined[i]` throw a
    // TypeError rather than returning undefined (test262
    // compound-assignment / prefix-increment null-base cases). Mirrors the
    // codegen-side guard on the by-name fallback in index_get.rs. Node's
    // wording names the base and the key.
    if bits == TAG_UNDEFINED || bits == TAG_NULL {
        return crate::object::property_ops::put_value::throw_nullish_base_access(
            bits, index, false,
        );
    }
    // A Symbol has no own properties. Its prototype's getters take the Symbol
    // itself as `this`: a strict one sees the primitive.
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        let scope = crate::gc::RuntimeHandleScope::new();
        let symbol = scope.root_nanbox_f64(value);
        let key = unsafe { crate::object::js_to_property_key(index) };
        return crate::object::field_get_set::primitive_canonical_get(
            symbol.get_nanbox_f64(),
            key,
            "Symbol",
        );
    }
    let jsval = JSValue::from_bits(bits);
    if jsval.is_any_string() {
        return crate::string::js_string_index_get_boxed(value, index);
    }
    // #5525: a Symbol *index* (`obj[Symbol.iterator]`) must resolve through the
    // symbol side-table, never the integer-index / stringify paths below (which
    // would coerce the symbol's NaN-boxed bits to a garbage i32). The codegen
    // routes all non-string-literal, unknown-receiver reads here, so the runtime
    // owns the symbol triage.
    if unsafe { crate::symbol::js_is_symbol(index) } != 0 {
        return unsafe { crate::symbol::js_object_get_symbol_property(value, index) };
    }
    if jsval.is_pointer() && JSValue::from_bits(index.to_bits()).is_any_string() {
        // An object with an overflow answers an own key with one atom-keyed
        // hit (§3.4); anything else takes the complete Get below.
        if let Some(value) = unsafe {
            crate::object::overflow::own_get_key(
                (bits & POINTER_MASK) as *const crate::object::ObjectHeader,
                index.to_bits(),
            )
        } {
            return f64::from_bits(value.bits());
        }
        let mut scratch = [0; crate::value::SHORT_STRING_MAX_LEN];
        if let Some(bytes) = unsafe {
            crate::string::js_string_key_bytes(JSValue::from_bits(index.to_bits()), &mut scratch)
        } && let Some(value) = unsafe { crate::typedarray_named::try_get(jsval, bytes) }
        {
            return value;
        }
        if let Some(value) = unsafe { crate::buffer::named_key::try_get(value, index) } {
            return value;
        }
    }
    // #5525 hot fast path: `obj[i]` where `obj` is dynamically an owning numeric
    // typed array and `i` a canonical index. bcryptjs's Blowfish core reaches
    // its `Int32Array` P/S boxes through untyped `Array.<number>` params, so
    // every one of its ~600M element reads lands here. Collapsing the deep
    // dynamic-dispatch chain into a cached kind lookup + inline `load_at` is the
    // bulk of the #5525 speedup; non-typed-array and exotic-key cases fall
    // through to the full dispatch below unchanged.
    if jsval.is_pointer() {
        let raw_ptr = (bits & POINTER_MASK) as usize;
        // One ownership proof per read (R-ONE-PROBE): the admitted cell is
        // what the fast read takes.
        if let Some(cell) = crate::typedarray_hook_slots::TypedArrayCell::admit(raw_ptr)
            && let Some(v) =
                crate::typedarray_hook_slots::typed_array_fast_index_get_cell(cell, index)
        {
            return v;
        }
    }
    // Class-ref value (INT32-tagged, top16 == 0x7FFE): `C[key]` where `C` is a
    // runtime class-ref value (e.g. a function parameter). Member-expression
    // access (`C.key`) already routes through `js_object_get_field_by_name_f64`,
    // which detects the class-ref tag and consults the static method / field /
    // CLASS_DYNAMIC_PROPS tables; the computed form must do the same instead of
    // falling through to the not-a-pointer `undefined` path below. (test262
    // class/elements propertyHelper `isWritable(C, "m")` does `C[name] = v`.)
    if crate::object::class_value::class_ref_word(bits).is_some() {
        let key_ptr = if crate::value::is_string_bits(index.to_bits()) {
            js_get_string_pointer_unified(index) as *const crate::StringHeader
        } else {
            // Numeric / other index → ToString for the class-ref lookup.
            let s = crate::builtins::js_string_coerce(index);
            s as *const crate::StringHeader
        };
        if key_ptr.is_null() {
            return f64::from_bits(TAG_UNDEFINED);
        }
        return crate::object::js_object_get_field_by_name_f64(
            bits as *const crate::object::ObjectHeader,
            key_ptr,
        );
    }
    // A non-NaN-boxed f64 reaching here is a plain `number` (its `[idx]` is
    // `undefined` per JS). Its bits must not be treated as a heap pointer (the "raw I64
    // pointer passed as DOUBLE" heuristic `bits < 2^48 && (bits & 3) == 0 && bits >= 0x10000`):
    // it misfires on numbers whose f64 bits land in that band, e.g. a subnormal `~1.7e-314`
    // (bits `0x8_0000_0000`). Module vars are uniform NaN-boxed doubles, so a real object
    // always takes the `is_pointer()` branch above. On Linux (`HEAP_MIN = 0x1000`, needed for
    // Android/Scudo low allocations) such an address is *in range*, so it would be
    // dereferenced as an `ObjectHeader` → garbage/crash. A non-pointer receiver is a number
    // and its indexed read is `undefined` on every platform (#63/#321 denormal-safe).
    // A native host answers Number/Boolean/BigInt primitive bases from the
    // current realm's prototype (`(0.5)["toString"]`).
    #[cfg(feature = "native-host-objects")]
    if let Some(result) =
        crate::object::global_this::host_string_intrinsics::primitive_value_get(value, index)
    {
        return result;
    }
    let raw_ptr = if jsval.is_reference() {
        jsval.reference_payload()
    } else {
        // A primitive reads its constructor's prototype with ToPropertyKey of
        // the index (`n["toFixed"]`), exactly as the named read does.
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(value);
        let index_value = JSValue::from_bits(index.to_bits());
        let key = if index_value.is_any_string() {
            js_get_string_pointer_unified(index) as *const crate::StringHeader
        } else if index_value.is_number() {
            crate::builtins::js_string_coerce(index) as *const crate::StringHeader
        } else {
            // SAFETY: a NaN-boxed key; its conversion may run user code (rooted above).
            let key = unsafe { crate::object::js_to_property_key(index) };
            if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
                let receiver = receiver.get_nanbox_f64();
                return unsafe { crate::symbol::js_object_get_symbol_property(receiver, key) };
            }
            js_get_string_pointer_unified(key) as *const crate::StringHeader
        };
        let receiver = receiver.get_nanbox_f64();
        if jsval.is_number() {
            return f64::from_bits(
                crate::object::field_get_set::primitive_number_get(receiver, key).bits(),
            );
        }
        if let Some(found) =
            crate::object::field_get_set::primitive_tagged_get(receiver.to_bits(), key)
        {
            return f64::from_bits(found.bits());
        }
        return f64::from_bits(TAG_UNDEFINED);
    };
    if crate::value::addr_class::is_small_handle(raw_ptr) {
        // #5989: registry HANDLES (fetch/native ids) live below HANDLE_BAND_MAX
        // (2 MiB). The old guard only excluded the first 64KB, so a handle
        // in [0x10000, HANDLE_BAND_MAX) indexed as `h[key]` fell through to the raw
        // ObjectHeader walk below and dereferenced the id as a pointer —
        // react-server-dom's flight wake path indexes a handle-valued object
        // and segfaulted at the handle address. Route through the by-name read,
        // which triages small handles (HANDLE_PROPERTY_DISPATCH, recorded
        // prototypes) without ever dereferencing the id.
        let key_ptr = if crate::value::is_string_bits(index.to_bits()) {
            js_get_string_pointer_unified(index) as *const crate::StringHeader
        } else {
            crate::builtins::js_string_coerce(index) as *const crate::StringHeader
        };
        if key_ptr.is_null() {
            return f64::from_bits(TAG_UNDEFINED);
        }
        return crate::object::js_object_get_field_by_name_f64(
            raw_ptr as *const crate::object::ObjectHeader,
            key_ptr,
        );
    }
    // TypedArrays carry element-typed storage, not boxed ArrayHeader slots.
    // Probe the registry before any GC-header or raw ArrayHeader fallback so
    // values whose static type was erased by callback methods still read via
    // the per-kind accessor (`Uint16Array#map(...)[0]`, `(ta as any)[0]`).
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_ptr).is_some() {
        return crate::typedarray_hook_slots::js_typed_array_index_get_dynamic(
            raw_ptr as *const crate::typedarray_hook_slots::TypedArrayHeader,
            index,
        );
    }
    // #10515: an admitted owning byte view (`Uint8Array` / `Buffer`) with a
    // canonical in-bounds index answers from the inline-access cache instead
    // of the buffer-registry probes below. Placed where buffers are handled so
    // no other receiver pays for it.
    if crate::buffer::is_admitted_u8_cell(raw_ptr)
        && let Some(byte) = cached_u8_index_get(raw_ptr, index)
    {
        return byte;
    }
    // #8149: an `ArrayBuffer` / `SharedArrayBuffer` / `DataView` is a registered
    // buffer too, but it is NOT an integer-indexed exotic object — node answers
    // `undefined` for `dv[0]`, never the byte. Ask that ABOVE the byte arm: the
    // arm below answers unconditionally, so a re-check placed after it is dead
    // code. An index STORE created an ordinary own property (see
    // `js_object_set_index_polymorphic`), so consult it before giving up.
    if crate::buffer::is_registered_buffer(raw_ptr)
        && crate::buffer::is_non_indexed_buffer_view(raw_ptr)
        && let Some(key) = crate::buffer::canonical_index_key(index)
    {
        return crate::buffer::buffer_read_own_prop(raw_ptr, &key)
            .unwrap_or_else(|| crate::buffer::buffer_inherited_get(raw_ptr, &key));
    }
    if crate::buffer::is_registered_buffer(raw_ptr) {
        let buf = raw_ptr as *const crate::buffer::BufferHeader;
        if let Some(idx_i32) = finite_nonnegative_i32_index(index) {
            return crate::buffer::js_buffer_index_get_value(buf, idx_i32);
        }
        // A non-numeric (string) key: Node's Buffer is an ordinary Uint8Array
        // object, so `buf[k]` with a string-valued `k` reads an OWN property
        // (else the shadowed prototype method) — NOT a byte. `(buf as any)[k] = v;
        // (buf as any)[k]`, with `k` statically `any` but a string at runtime, must read back what
        // `js_object_set_index_polymorphic` → `buffer_set_own_prop` stored (#6412).
        // Route through the by-name getter, which resolves buffer own props +
        // bound method values (`buffer_own_prop_or_method`), matching the
        // dotted `buf.k` read and the static-string-key `buf["k"]` fold. A
        // canonical numeric-index string (`buf["2"]`) is still a byte read,
        // not a named property (IntegerIndexedExotic `[[Get]]`).
        let key_jsval = JSValue::from_bits(index.to_bits());
        if key_jsval.is_string() || key_jsval.is_short_string() {
            let key_ptr = js_get_string_pointer_unified(index) as *const crate::StringHeader;
            if !key_ptr.is_null() {
                // An ArrayBuffer / SharedArrayBuffer / DataView has no
                // integer-indexed elements (#8149): its `"0"` is an ordinary
                // key like any other, so only a byte view reads the byte.
                let indexed = !crate::buffer::is_non_indexed_buffer_view(raw_ptr);
                if let Some(canon) = unsafe { canonical_buffer_index(key_ptr) }.filter(|_| indexed)
                {
                    // No length reaches the indexes that wrap to a negative one.
                    return crate::buffer::js_buffer_index_get_value(buf, canon as i32);
                }
                return crate::object::js_object_get_field_by_name_f64(
                    raw_ptr as *const crate::object::ObjectHeader,
                    key_ptr,
                );
            }
        }
        return f64::from_bits(TAG_UNDEFINED);
    }
    // #7865: the receiver's managed-header type can rule both collections out
    // before either thread-local registry/hash probe. The registry remains the
    // authority for a matching tag; the tag only selects which one to ask.
    let receiver_tag = receiver_gc_tag(raw_ptr);
    // A Proxy's [[Get]] is its `get` trap with ToPropertyKey(key): `p[39756]`
    // passes "39756". Below, a numeric key would take the element path and
    // read a word past the Proxy cell (React Flight's client-reference lookup
    // `bundlerConfig[id]` with a numeric module id read 0, so Next.js's
    // dynamic pages failed with "Could not find the module").
    if receiver_tag.is_some_and(|(obj_type, _, _)| obj_type == crate::gc::GC_TYPE_PROXY) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_f64(value);
        // SAFETY: a NaN-boxed key; ToPropertyKey may run user code.
        let key = scope.root_nanbox_f64(unsafe { crate::object::js_to_property_key(index) });
        return crate::proxy_hooks::proxy_get(receiver.get_nanbox_f64(), key.get_nanbox_f64());
    }
    // A Map/Set has no indexed own properties and its storage is no element
    // vector: `m[k]` is the ordinary [[Get]] of ToPropertyKey(k), so own
    // expandos, then the recorded [[Prototype]] chain (`m["get"]`, a subclass
    // accessor). Reading the storage as an array answered `m[0]` with the
    // first entry and every other key with undefined.
    if receiver_tag.is_some_and(|(obj_type, _, _)| is_registered_collection(raw_ptr, obj_type)) {
        return collection_keyed_get(raw_ptr, index);
    }
    // A host-heap Map/Set has the tag but not the arena registry proof above.
    // (A host byte cell fails the byte-cell ownership proofs the same way and
    // reaches the by-name Get below, whose host arm answers it.)
    #[cfg(feature = "native-host-objects")]
    if receiver_tag.is_some_and(|(obj_type, _, _)| {
        matches!(obj_type, crate::gc::GC_TYPE_SET | crate::gc::GC_TYPE_MAP)
    }) && let Some(result) =
        crate::object::global_this::host_collection_intrinsics::get_property(value, index, value)
    {
        return result;
    }
    // Issue #63 / #321 (Effect.runSync→fork SIGBUS): the raw-I64 fallback
    // above accepts arbitrary in-range bits — including denormal f64
    // payloads from non-pointer dataflow (e.g. effect's fiberRefs.ts loop
    // produced `bits ≈ 0x8_0000_0000` which passed every gate but is just
    // a number value, not a real I64 pointer). The unchecked
    // `(*gc_hdr).obj_type` read at the bottom of this fn then crossed
    // the macOS user/kernel boundary at `[raw_ptr - 8]` → SIGBUS.
    //
    // The platform-aware heap range used by `crate::object::is_valid_obj_ptr`
    // covers exactly the address space mimalloc / system malloc actually
    // hand out (macOS host: `[0x200_0000_0000, 0x8000_0000_0000)`; Linux /
    // iOS / Android: `[0x1000, 0x8000_0000_0000)`). Any value with
    // POINTER_TAG that codegen put there is trusted (it asked for a
    // pointer), so this gate only applies to the heuristic fallback.
    if !jsval.is_pointer() && !crate::object::is_valid_obj_ptr(raw_ptr as *const u8) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // Issue #957: if the index itself is a string, route through the
    // by-name object getter. Pre-fix, `obj["foo"]` lowered through
    // `IndexUpdate` re-entered this helper with a NaN-boxed string index
    // and the `index as i32` coercion produced garbage offsets, so
    // `++obj["foo"]` silently returned undefined.
    let idx_bits = index.to_bits();
    if crate::value::is_string_bits(idx_bits) {
        let key_ptr = js_get_string_pointer_unified(index) as *const crate::StringHeader;
        if !key_ptr.is_null() {
            return crate::object::js_object_get_field_by_name_f64(
                raw_ptr as *const crate::object::ObjectHeader,
                key_ptr,
            );
        }
        return f64::from_bits(TAG_UNDEFINED);
    }
    // #6945: a non-string, non-numeric index must run ToPropertyKey (object
    // keys invoke `toString`/`valueOf`/`@@toPrimitive`; booleans/null/
    // undefined/bigint stringify) before the by-name get. The arms below
    // cast `index as i32` / `format!("{}", index)`, which treat an object
    // NaN-box as a float and never call user coercion — so
    // `proto[{toString(){return "k"}}]` missed a write that
    // `proto.k` / `proto["k"]` could see. Mirrors the set-side
    // `js_jsvalue_to_string` path in `js_dyn_index_set`.
    {
        let idx_js = JSValue::from_bits(idx_bits);
        // INT32-tagged keys are integer property names (and class-ref values
        // used as keys, rare); pure f64 numbers keep the element path. Every
        // other tag is a ToPropertyKey case.
        if !idx_js.is_number() {
            let scope = crate::gc::RuntimeHandleScope::new();
            let recv = scope.root_raw_mut_ptr(raw_ptr as *mut crate::object::ObjectHeader);
            // Prefer `js_to_property_key` so a Symbol-returning toString is
            // preserved (and then routed via the symbol arm). Root the
            // coerced key: ToPropertyKey can allocate / run user JS.
            let key = unsafe { crate::object::js_to_property_key(index) };
            let key_h = scope.root_nanbox_f64(key);
            let key = key_h.get_nanbox_f64();
            if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
                let recv_bits = recv.with_const_ptr::<crate::object::ObjectHeader, _>(|recv_ptr| {
                    crate::value::js_nanbox_pointer(recv_ptr as i64)
                });
                return unsafe { crate::symbol::js_object_get_symbol_property(recv_bits, key) };
            }
            let key_ptr =
                crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
            if key_ptr.is_null() {
                return f64::from_bits(TAG_UNDEFINED);
            }
            return recv.with_const_ptr::<crate::object::ObjectHeader, _>(|recv_ptr| {
                crate::object::js_object_get_field_by_name_f64(recv_ptr, key_ptr)
            });
        }
    }
    // The element path below takes an i32, so prove an exact non-negative
    // index before narrowing. Fractional and negative keys are ordinary
    // properties: truncating 0.5 (or -0.5) would read element 0 (#10190).
    // Preserve the original key for ToPropertyKey, including non-finite and
    // large values; the polymorphic path also handles valid u32 indices
    // beyond i32::MAX. NaN-boxed INT32 keys retain their existing decoding
    // in that dispatcher, rather than entering the raw-f64 path below.
    if !index.is_finite() || index < 0.0 || index > i32::MAX as f64 || index.fract() != 0.0 {
        return crate::object::js_object_get_index_polymorphic(raw_ptr as i64, index);
    }
    let idx_i32 = index as i32;
    // OBJ_FLAG_ARGUMENTS is set at an arguments object's birth: a receiver
    // whose header lacks it is no arguments object.
    if idx_i32 >= 0
        && receiver_tag.is_some_and(|(_, _, flags)| flags & crate::gc::OBJ_FLAG_ARGUMENTS != 0)
        && let Some(value) = unsafe {
            crate::object::arguments_object_get_index(
                raw_ptr as *const crate::object::ObjectHeader,
                idx_i32 as u32,
            )
        }
    {
        return value;
    }
    if let Some((obj_type, gc_flags, _)) = receiver_tag {
        if obj_type == crate::gc::GC_TYPE_LAZY_ARRAY
            || (gc_flags & crate::gc::GC_FLAG_FORWARDED) != 0
        {
            if idx_i32 < 0 {
                return f64::from_bits(TAG_UNDEFINED);
            }
            let arr = raw_ptr as *const crate::array::ArrayHeader;
            return crate::array::js_array_get_f64(arr, idx_i32 as u32);
        }
        // Issue #1069: bounds-check regular arrays so out-of-range reads
        // return TAG_UNDEFINED instead of whatever's in the slot. Without
        // this, an empty (or short) array — most visibly the synthetic
        // `arguments` array bundled by the call-site for caller arity 0 —
        // returns the raw 0.0 slot value because `js_array_alloc` rounds
        // capacity up to MIN_ARRAY_CAPACITY and the unchecked load reads
        // past `length` into zeroed-but-allocated storage. `arguments[0]`
        // on `function f() { arguments[0] }; f()` printed `0` instead of
        // `undefined`. The narrow gate (GC_TYPE_ARRAY) keeps object
        // numeric-key fast path unchanged.
        if crate::gc_type_is_array!(obj_type) {
            if idx_i32 < 0 {
                return f64::from_bits(TAG_UNDEFINED);
            }
            let arr = raw_ptr as *const crate::array::ArrayHeader;
            // Own descriptors are carried by this array's property-bag shape.
            // The existing indexed-prototype guard handles inherited indices.
            let header = unsafe {
                &*((arr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader)
            };
            if crate::array::array_has_element_descriptors(arr)
                || crate::array::array_index_fast_path_invalid_for(header._reserved)
            {
                return crate::array::js_array_get_f64(arr, idx_i32 as u32);
            }
            let (length, capacity) = unsafe { ((*arr).length, (*arr).capacity) };
            // A long sparse Array keeps a short store under its length: only
            // the complete accessor knows where such an element lives.
            if length > capacity {
                return crate::array::js_array_get_f64(arr, idx_i32 as u32);
            }
            if (idx_i32 as u32) >= length {
                return f64::from_bits(TAG_UNDEFINED);
            }
        } else {
            // Every other GC-headed receiver (an ordinary object, a function,
            // a Date, a Promise, an Error, a RegExp, a weak collection, a
            // boxed primitive, ...) has no element vector behind its header:
            // `o[i]` is the ordinary [[Get]] of ToString(i), own first, then
            // the [[Prototype]] chain. Nothing but an Array reaches the
            // element load at the end of this function.
            // An ordinary object's integral key (`record[id]`) is read by its
            // atom from the layouts first: no key string is allocated.
            let mut raw_ptr = raw_ptr;
            if crate::gc_type_is_object!(obj_type) && index == (idx_i32 as f64) {
                match unsafe {
                    crate::object::field_get_set::runtime_read_site::probe_integer_key(
                        raw_ptr as *mut crate::object::ObjectHeader,
                        i64::from(idx_i32),
                    )
                } {
                    Ok(value) => return value,
                    Err(obj) => raw_ptr = obj as usize,
                }
            }
            let s = if index == (idx_i32 as f64) {
                idx_i32.to_string()
            } else {
                format!("{}", index)
            };
            // #6935: `js_string_from_bytes` ALLOCATES, so the numeric→string key
            // conversion can trigger a GC that evacuates the receiver. `raw_ptr`
            // is a bare Rust local — neither a root nor a shadow slot — so it
            // must be re-read through a handle after the allocation.
            let scope = crate::gc::RuntimeHandleScope::new();
            let recv = scope.root_raw_mut_ptr(raw_ptr as *mut crate::object::ObjectHeader);
            let key = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            let v = recv.with_const_ptr::<crate::object::ObjectHeader, _>(|recv_ptr| {
                crate::object::js_object_get_field_by_name_f64(recv_ptr, key)
            });
            // An indexed property inherited from the canonical
            // `Object.prototype` (incl. a defineProperty accessor) shows
            // through any object/function receiver — e.g. `Array[1]` after
            // `Object.defineProperty(Object.prototype, "1", { get })`
            // (test262 filter/15.4.4.20-9-b-6).
            if v.to_bits() == crate::value::TAG_UNDEFINED
                && idx_i32 >= 0
                && index == (idx_i32 as f64)
                && crate::array::object_prototype_has_index_prop(idx_i32 as u32)
            {
                return crate::array::sort_object_prototype_index_get(idx_i32 as u32);
            }
            return v;
        }
    }
    // Only a live Array whose `idx_i32 < length <= capacity` was proven above
    // has an element to load. A receiver without a GC header (the allocator
    // does not vouch for the word) has no property to read: before, its
    // "slot" `raw_ptr + 8 + 8 * index` was loaded with no bound at all.
    if idx_i32 < 0
        || !receiver_tag.is_some_and(|(obj_type, _, _)| crate::gc_type_is_array!(obj_type))
    {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // A plain array's logical element 0 is not always physical slot 0: a
    // dense queue consumed by `shift`, or an array carrying named properties
    // (`array/named_props.rs`), keeps dead or reserved slack in front of it.
    // `array_elements_ptr` derives the base from `GcHeader.size` and
    // `capacity`, the same two words codegen's inline loads use.
    let elem_addr = unsafe {
        crate::array::array_elements_ptr(raw_ptr as *const crate::array::ArrayHeader)
            .add(idx_i32 as usize) as usize
    };
    let v = unsafe { *(elem_addr as *const f64) };
    if v.to_bits() == crate::value::TAG_HOLE {
        return f64::from_bits(TAG_UNDEFINED);
    }
    v
}

/// Issue #957 — sloppy-assignment-compatible dynamic index write counterpart
/// to `js_dyn_index_get`. Runtime callers retain this entry point; generated
/// computed assignments use [`js_dyn_index_set_strict`] below.
///
/// Routes by the receiver's `gc_type` byte: arrays go through
/// `js_array_set_index_or_string_with_strictness` (numeric/string-key spec
/// dispatch, carrying this entry's `strict` flag);
/// ordinary objects retain receiver-aware property `[[Set]]` semantics.
/// A primitive is asked through its prototype chain (`put_on_primitive`).
#[unsafe(no_mangle)]
pub extern "C" fn js_dyn_index_set(obj: f64, index: f64, value: f64) -> f64 {
    js_dyn_index_set_strict(obj, index, value, 0)
}

/// Whether a string key can be an array index: every one starts with a digit.
/// An empty text is none either, but is left to the complete store.
#[inline(always)]
fn may_be_index_text(key: u64) -> bool {
    let first = if crate::value::is_heap_string_bits(key) {
        let s = (key & POINTER_MASK) as *const crate::StringHeader;
        // SAFETY: a heap string word names a live flat string.
        unsafe {
            if s.is_null() || (*s).byte_len == 0 {
                return true;
            }
            *crate::string::string_data(s)
        }
    } else {
        let (len, data) = crate::value::short_string_parts(key);
        if len == 0 {
            return true;
        }
        data as u8
    };
    first.is_ascii_digit()
}

crate::cteval!(pure);
/// Strictness-aware entry point for generated computed assignments. Keep the
/// three-argument export above for runtime callers that intentionally retain
/// the historical sloppy-assignment behavior.
#[unsafe(no_mangle)]
pub extern "C" fn js_dyn_index_set_strict(obj: f64, index: f64, value: f64, strict: i32) -> f64 {
    // PutValue on a `null` / `undefined` base throws in strict and sloppy
    // code alike (ToObject, 7.1.18), after the key and the value were
    // evaluated (the caller did that).
    let bits = obj.to_bits();
    if bits == TAG_UNDEFINED || bits == TAG_NULL {
        return crate::object::property_ops::put_value::throw_nullish_base_access(
            bits, index, true,
        );
    }
    #[cfg(feature = "native-host-objects")]
    if let Some(result) = crate::object::host_mutation::assign(obj, index, value, obj, strict != 0)
    {
        return result;
    }
    // `o[name] = v` on an ordinary object: the store that a typed receiver's
    // site calls. The questions below are for other receivers and for index
    // texts: an index store into `Object.prototype` is refused there.
    if crate::value::is_string_bits(index.to_bits())
        && let Some(header) = crate::value::addr_class::pointer_value_header(bits)
        && header.obj_type == crate::gc::GC_TYPE_OBJECT
        && !may_be_index_text(index.to_bits())
    {
        return unsafe {
            crate::object::property_ops::put_value::js_put_value_set_dynamic(
                crate::object::shapes::ordinary_dir_addr(),
                obj,
                index,
                value,
                strict,
            )
        };
    }
    let bits = obj.to_bits();
    let jsval = JSValue::from_bits(bits);
    // Proxies use small tagged handles rather than heap addresses. They must
    // take their [[Set]] path before any direct-property fast path.
    if crate::proxy_hooks::proxy_is_proxy(obj) != 0 {
        return crate::typedarray_props::store_keeping_value(value, |value| {
            let scope = crate::gc::RuntimeHandleScope::new();
            let proxy = scope.root_nanbox_f64(obj);
            let key = scope.root_nanbox_f64(index);
            let stored = crate::proxy_hooks::proxy_set(obj, index, value());
            if strict != 0 && stored.to_bits() != crate::value::TAG_TRUE {
                crate::error::throw_refused_write(proxy.get_nanbox_f64(), key.get_nanbox_f64());
            }
        });
    }
    // A primitive holds no property: its prototype chain is asked for a setter,
    // and strict code throws when the write is refused.
    if let Some(kind) = crate::object::property_ops::primitive_base::PrimitiveBase::of(obj) {
        return crate::object::property_ops::primitive_base::put_on_primitive(
            kind, obj, index, value, strict,
        );
    }
    // #5525: a Symbol *index* (`obj[sym] = v`) routes to the symbol side-table,
    // mirroring the get side. Codegen sends all non-string-literal unknown-
    // receiver writes here, so the runtime owns the symbol triage.
    if unsafe { crate::symbol::js_is_symbol(index) } != 0 {
        return crate::typedarray_props::store_keeping_value(value, |value| unsafe {
            crate::symbol::set_symbol_property_with_strictness(obj, index, value(), strict);
        });
    }
    // #5525 hot fast path mirroring `js_dyn_index_get` — an owning numeric
    // typed array with a canonical index stores inline, skipping the dynamic
    // setter chain. Placed before the `note_object_prototype_index_write`
    // bookkeeping: that flag only governs plain-array hole/OOB reads, and a
    // typed array is never a plain array, so the fast-path store does not need
    // it (the slow path still flips it for the cases it owns).
    if jsval.is_pointer() {
        let raw_ptr = (bits & POINTER_MASK) as usize;
        // One ownership proof per store (R-ONE-PROBE).
        if let Some(cell) = crate::typedarray_hook_slots::TypedArrayCell::admit(raw_ptr)
            && crate::typedarray_hook_slots::typed_array_fast_index_set_cell(cell, index, value)
        {
            return value;
        }
    }
    // `Object.prototype[i] = v` (computed write) makes the index visible
    // through every array's hole/OOB reads — flip the global flag.
    if jsval.is_pointer() {
        crate::array::note_object_prototype_index_write((bits & POINTER_MASK) as usize);
    }
    // A `Temporal.*` value is an opaque immutable cell — a dynamic property
    // write (`temporalValue[key] = v`) is a no-op, never an ObjectHeader write.
    if crate::temporal::is_temporal_value(obj) {
        return value;
    }
    // Class-ref value (INT32-tagged, top16 == 0x7FFE): `C[key] = v` where `C` is
    // a runtime class-ref value (e.g. a function parameter). Route to the
    // by-name setter, which detects the class-ref tag and stores into the
    // static-field / CLASS_DYNAMIC_PROPS side table — matching the member-write
    // form (`C.key = v`). Without this the write was silently dropped, so
    // propertyHelper's `isWritable(C, name)` (`C[name] = v`) reported a static
    // method as non-writable. (Mirrors the get arm above.)
    if crate::object::class_value::class_ref_word(bits).is_some() {
        // The receiver is an INT32 class-ref and cannot move. The key
        // coercion (#6935) and a static setter run program code: the value
        // is read through its root at the store and after it.
        return crate::typedarray_props::store_keeping_value(value, |value| {
            let key_ptr = if crate::value::is_string_bits(index.to_bits()) {
                js_get_string_pointer_unified(index) as *const crate::StringHeader
            } else {
                crate::builtins::js_string_coerce(index) as *const crate::StringHeader
            };
            if !key_ptr.is_null() {
                crate::object::js_object_set_field_by_name(
                    bits as *mut crate::object::ObjectHeader,
                    key_ptr,
                    value(),
                );
            }
        });
    }
    // A native handle is an object with no indexed storage and no header:
    // every computed write is the ordinary receiver-aware [[Set]], which owns
    // key coercion and the handle's property dispatch (#12540). The probes
    // below are all for GC-headed or allocator-owned receivers.
    if jsval.is_handle() {
        return crate::proxy::js_put_value_set(obj, index, value, obj, strict);
    }
    let raw_ptr = if jsval.is_pointer() {
        (bits & POINTER_MASK) as usize
    } else {
        // PutValue owns ToObject for nullish bases and assignment
        // strictness for other primitives, including +0 and denormals.
        return crate::proxy::js_put_value_set(obj, index, value, obj, strict);
    };
    if raw_ptr < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return value;
    }
    // String-named computed writes use ordinary receiver-aware [[Set]]. This
    // must precede the raw buffer/view branches: DataView and ArrayBuffer carry
    // ordinary expandos in a side table, and returning from the byte-index
    // branch would otherwise swallow `view[name] = value`.
    if crate::value::is_string_bits(index.to_bits()) {
        // A lazy JSON array must become its ordinary array before [[Set]].
        // Use the tracked probe here: buffer/view receivers have not yet been
        // dispatched and do not necessarily have a GC header before their data.
        let receiver_bits = if jsval.is_pointer() {
            bits
        } else {
            raw_ptr as u64
        };
        let obj_type = crate::value::addr_class::tracked_header_of_bits(receiver_bits)
            .map(|h| unsafe { h.as_ref() }.obj_type);
        if obj_type == Some(crate::gc::GC_TYPE_LAZY_ARRAY) {
            return unsafe {
                crate::json_hooks::set_lazy_index(raw_ptr as *mut _, index, value, strict)
            };
        }
        // An ordinary object (object model §3.3) takes the same-receiver
        // computed-key store a typed receiver's `t[k] = v` site calls: the key
        // resolved to its atom once, an own key stored in place, an absent one
        // the receiver's layouts prove addable appended to its overflow, and
        // everything else the complete `[[Set]]` below it.
        if jsval.is_pointer() && obj_type == Some(crate::gc::GC_TYPE_OBJECT) {
            return unsafe {
                crate::object::property_ops::put_value::js_put_value_set_dynamic(
                    crate::object::shapes::ordinary_dir_addr(),
                    obj,
                    index,
                    value,
                    strict,
                )
            };
        }
        let (obj, index, value) =
            match unsafe { crate::buffer::named_key::try_put(obj, index, value) } {
                Ok(stored) => return stored,
                Err(operands) => operands,
            };
        let target = if jsval.is_pointer() {
            obj
        } else {
            f64::from_bits(crate::value::js_nanbox_pointer(raw_ptr as i64).to_bits())
        };
        // The built-in-member guard: a function receiver's run-time key.
        let (target, index, value) = crate::builtin_write_guard::checked_set(target, index, value);
        return crate::proxy::js_put_value_set(target, index, value, target, strict);
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw_ptr).is_some() {
        return crate::typedarray_props::set_dynamic(raw_ptr, index, value, strict);
    }
    // #10515: a Number stored at a canonical in-bounds index of an admitted
    // owning byte view (`Uint8Array` / `Buffer`) is one byte write, instead of
    // the buffer-registry probes below. Only a Number: any other value's
    // ToNumber may run user code, which the full path orders against the
    // bounds check.
    if crate::buffer::is_admitted_u8_cell(raw_ptr) && cached_u8_index_set(raw_ptr, index, value) {
        return value;
    }
    // #8149: an index STORE on an `ArrayBuffer` / `SharedArrayBuffer` /
    // `DataView` creates an ORDINARY own property — `dv[0] = 7` leaves the byte
    // at 0, and `Object.keys(dv)` afterwards is `["0"]`. Asked above the
    // byte-store arm, which writes unconditionally.
    if crate::buffer::is_registered_buffer(raw_ptr)
        && crate::buffer::is_non_indexed_buffer_view(raw_ptr)
        && let Some(key) = crate::buffer::canonical_index_key(index)
    {
        return crate::typedarray_props::store_keeping_value(value, |value| {
            crate::object::property_ops::set::set_buffer_index_property(
                raw_ptr,
                &key,
                value(),
                strict != 0,
            );
        });
    }
    if crate::buffer::is_registered_buffer(raw_ptr) {
        // The value converts before the bound is read and for an invalid
        // numeric index too (`u[-1] = obj` runs `valueOf`); the helper roots
        // the view across the conversion, which can run program code.
        return crate::typedarray_props::store_keeping_value(value, |value| {
            if let Some(idx_i32) = finite_nonnegative_i32_index(index) {
                crate::buffer::js_buffer_set_value(
                    raw_ptr as *mut crate::buffer::BufferHeader,
                    idx_i32,
                    value(),
                );
            } else if JSValue::from_bits(index.to_bits()).is_number() {
                let _ = crate::typedarray_hook_slots::jsvalue_to_uint8(value());
            } else if crate::typedarray_props::is_typed_array_owner(raw_ptr) {
                // A non-number can name an inherited setter, including
                // "undefined" from an out-of-bounds element read.
                let view = crate::value::js_nanbox_pointer(raw_ptr as i64);
                crate::proxy::js_put_value_set(view, index, value(), view, strict);
            }
        });
    }
    // #7865: reuse the header byte the array/object split below needs. Plain
    // receivers skip both registries; Map/Set tags still require confirmation.
    let receiver_tag = receiver_gc_tag(raw_ptr);
    // A Map/Set has no indexed own properties and its storage is no element
    // vector: `m[k] = v` is the ordinary [[Set]] of ToPropertyKey(k), so an
    // inherited setter runs with the receiver, otherwise an own property is
    // created (rejected on a frozen receiver). It is never a storage write,
    // and never dropped. (The read twin is `collection_keyed_get`.)
    if receiver_tag.is_some_and(|(obj_type, _, _)| is_registered_collection(raw_ptr, obj_type)) {
        let target = if jsval.is_pointer() {
            obj
        } else {
            crate::value::js_nanbox_pointer(raw_ptr as i64)
        };
        return crate::proxy::js_put_value_set(target, index, value, target, strict);
    }
    if receiver_tag.is_some_and(|(obj_type, _, _)| obj_type == crate::gc::GC_TYPE_LAZY_ARRAY) {
        return unsafe {
            crate::json_hooks::set_lazy_index(raw_ptr as *mut _, index, value, strict)
        };
    }
    // An ordinary receiver whose explicit [[Prototype]] is a TypedArray must
    // consult that integer-indexed exotic for canonical but INVALID numeric
    // keys. Such a write is a successful no-op and must not create an own
    // property on the receiver. Valid indices, however, continue through the
    // ordinary receiver path below: they create an own property (and therefore
    // reject a non-extensible receiver in strict code).
    if let Some(proto_bits) = crate::object::prototype_chain::object_static_prototype(raw_ptr) {
        let proto_addr = crate::value::js_nanbox_get_pointer(f64::from_bits(proto_bits)) as usize;
        if proto_addr != 0
            && crate::typedarray_hook_slots::lookup_typed_array_kind(proto_addr).is_some()
        {
            let length = unsafe {
                crate::typedarray_hook_slots::element_length(
                    proto_addr as *const crate::typedarray_hook_slots::TypedArrayHeader,
                )
            };
            let is_valid_index = finite_nonnegative_u32_index(index)
                .is_some_and(|numeric_index| numeric_index < length);
            if !is_valid_index {
                let target = if jsval.is_pointer() {
                    obj
                } else {
                    f64::from_bits(crate::value::js_nanbox_pointer(raw_ptr as i64).to_bits())
                };
                return crate::proxy::js_put_value_set(target, index, value, target, strict);
            }
        }
    }
    // #5579 / Issue #957 (set side): a STRING index (`obj["foo"] = v`) must
    // route through the ordinary receiver-aware `[[Set]]`, NOT the numeric
    // element path below. A NaN-boxed string index otherwise reached the
    // element path — for an arguments object that meant `args["gp"] = v`
    // clobbered `args[0]` (via `arguments_object_set_index`) and silently
    // dropped the named property, so test262 propertyHelper's
    // `isWritable(args, name)` (`args[name] = v` with an untyped `name`
    // param) reported a writable property as non-writable.
    // `js_put_value_set` is the canonical `[[Set]]` (#5544 sends unknown-receiver string-key
    // writes here): it invokes accessor setters with the correct
    // receiver and honours data-property writability across arrays / arguments
    // objects / plain objects / typed arrays, mirroring the IndexGet
    // string-index arm above (`js_object_get_field_by_name_f64`). Numeric
    // indices keep the fast element path below (gated by
    // `finite_nonnegative_u32_index`, so NaN/fractional keys fall through to
    // the ToString write instead of aliasing element 0), so the #5544 perf
    // win stands.
    // The receiver's type first: an array store opens no scope here.
    if let Some(idx_u32) = finite_nonnegative_u32_index(index).filter(|_| {
        crate::object::is_arguments_object(raw_ptr as *const crate::object::ObjectHeader)
    }) {
        // An arguments receiver completes even a missing-key store under its handles.
        if let Some(kept) = unsafe {
            crate::object::arguments_object_set_index(
                raw_ptr as *mut crate::object::ObjectHeader,
                idx_u32,
                value,
                strict,
            )
        } {
            return kept;
        }
    }
    let is_array = receiver_tag.is_some_and(|(obj_type, _, _)| crate::gc_type_is_array!(obj_type));
    if is_array {
        // #9394: this entry already carries the assignment's own `Throw`
        // flag (`js_dyn_index_set` passes 0 for the sloppy runtime callers);
        // the array arm forced `true` and threw on a frozen / non-writable /
        // non-extensible element write that Node silently drops.
        // A string key can reach an inherited setter, growth allocates.
        return crate::typedarray_props::store_keeping_value(value, |value| {
            crate::array::js_array_set_index_or_string_with_strictness(
                raw_ptr as *mut crate::array::ArrayHeader,
                index,
                value(),
                strict != 0,
            );
        });
    }
    // #8954: Non-array objects retain ordinary receiver-aware [[Set]] semantics.
    // Object-destructuring member targets reach this untyped dynamic-index
    // route, and a raw field write skips inherited accessors entirely.
    // `js_put_value_set` owns observable key coercion and its rooting window
    // (#6935/#6945), then walks the prototype chain with the real receiver.
    let target = if jsval.is_pointer() {
        obj
    } else {
        crate::value::js_nanbox_pointer(raw_ptr as i64)
    };
    crate::proxy::js_put_value_set(target, index, value, target, strict)
}

// --- #1561: force-keep the dynamic-index FFI exports under LTO ---
//
// `js_dyn_index_get` / `js_dyn_index_set` / `js_dyn_index_set_strict`
// are `#[unsafe(no_mangle)] pub extern "C"`, but they have **zero internal Rust
// callers** — they are only ever invoked from generated LLVM IR (codegen
// emits the calls in `perry-codegen/src/expr/index_get.rs` and
// `expr/instance_misc1.rs`). The default `.a` staticlib keeps them via
// staticlib-export semantics, but any build mode that round-trips the
// runtime through whole-program LLVM bitcode — cross-compile `-Zbuild-std`
// builds, or a future switch to fat LTO — is free to *internalize* an unreferenced
// `#[unsafe(no_mangle)]` symbol and dead-strip it, leaving the codegen-emitted call
// dangling: `Undefined symbols: _js_dyn_index_get` at final link.
//
// The feature-gated (`keepalive-anchors`) `#[used]` statics below take the
// address of each export, creating a retained reference edge that LTO and
// the linker's `-dead_strip` must honor (the entries land in `@llvm.used` /
// a `no_dead_strip` section) whenever that link mode is in play. The classic
// link keeps these exports via the program's own undefined references, so
// the anchors compile out there. Function-pointer types are `Sync`, so no
// wrapper is needed.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DYN_INDEX_GET: extern "C" fn(f64, f64) -> f64 = js_dyn_index_get;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DYN_INDEX_SET: extern "C" fn(f64, f64, f64) -> f64 = js_dyn_index_set;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_DYN_INDEX_SET_STRICT: extern "C" fn(f64, f64, f64, i32) -> f64 =
    js_dyn_index_set_strict;

#[cfg(test)]
#[path = "dyn_index_collection_tag_tests.rs"]
mod collection_tag_tests;

#[cfg(test)]
#[path = "dyn_index_uint8array_tests.rs"]
mod uint8array_tests;

#[cfg(test)]
#[path = "dyn_index_non_array_receiver_tests.rs"]
mod non_array_receiver_tests;
