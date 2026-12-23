//! Polymorphic numeric-key index accessors: `obj[idx]` reads and writes
//! where `idx` is a number and the receiver type isn't statically narrowed.
//!
//! Dispatches by GC type (array / object / closure / buffer / typed-array)
//! and routes through the appropriate per-kind getter or setter. Closes
//! issue #471 (both read and write sides) — see per-function docs.
//!
//! Split out of `field_get_set.rs` (issue #1103 follow-up). Pure
//! relocation — no logic changes.

use super::*;

/// `obj[key]` READ through a non-canonical (object / exotic) key, with the
/// receiver rooted across the coercion (#6935).
///
/// Both entry points below reach the key coercion only on their
/// NON-canonical-key arms — which is exactly where an object key lands.
/// `ToPropertyKey` then runs a user `Symbol.toPrimitive` / `toString` /
/// `valueOf`, allocates, and can trigger a GC that **evacuates** the receiver.
/// `raw` is a bare `u64` address in a Rust local — not a GC root and not a
/// shadow slot — so it has to be re-read through a handle afterwards.
///
/// #6945 / CodeRabbit: if ToPropertyKey yields a Symbol (e.g. `@@toPrimitive`
/// returns one), route through the symbol side-table — never stringify the
/// Symbol and never treat the Symbol case as "no key" (the old
/// `property_key_string_ptr` null-out silently returned `undefined`).
unsafe fn rooted_property_key_get(raw: u64, idx: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_raw_mut_ptr(raw as *mut ObjectHeader);
    let key = crate::object::js_to_property_key(idx);
    let key_h = scope.root_nanbox_f64(key);
    let key = key_h.get_nanbox_f64();
    let recv_bits =
        crate::value::js_nanbox_pointer(recv.get_raw_const_ptr::<ObjectHeader>() as i64);
    if crate::symbol::js_is_symbol(key) != 0 {
        return crate::symbol::js_object_get_symbol_property(recv_bits, key);
    }
    let key_ptr = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let key_handle = scope.root_string_ptr(key_ptr);
    let v = js_object_get_field_by_name(
        recv.get_raw_mut_ptr::<ObjectHeader>(),
        key_handle.get_raw_const_ptr::<crate::StringHeader>(),
    );
    f64::from_bits(v.bits())
}

/// `obj[key] = value` WRITE counterpart of [`rooted_property_key_get`].
///
/// This is the corruption half: the coercion sits between the receiver/value
/// arriving and the store, so pre-fix a stale receiver dropped the write onto a
/// forwarding stub and a stale `value` planted a dangling pointer *inside* a
/// live object, outliving the call. Symbol-yielding ToPropertyKey routes to
/// the symbol store (#6945 / CodeRabbit).
unsafe fn rooted_property_key_set(raw: u64, idx: f64, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let recv = scope.root_raw_mut_ptr(raw as *mut ObjectHeader);
    let value_handle = scope.root_nanbox_f64(value);
    let key = crate::object::js_to_property_key(idx);
    let key_h = scope.root_nanbox_f64(key);
    // The built-in-member guard: `idx` is a run-time key.
    crate::builtin_write_guard::checked_set(
        crate::value::js_nanbox_pointer(recv.get_raw_const_ptr::<ObjectHeader>() as i64),
        key_h.get_nanbox_f64(),
        value_handle.get_nanbox_f64(),
    );
    let key = key_h.get_nanbox_f64();
    let value = value_handle.get_nanbox_f64();
    let recv_bits =
        crate::value::js_nanbox_pointer(recv.get_raw_const_ptr::<ObjectHeader>() as i64);
    if crate::symbol::js_is_symbol(key) != 0 {
        crate::symbol::js_object_set_symbol_property(recv_bits, key, value);
        return;
    }
    let key_ptr = crate::value::js_get_string_pointer_unified(key) as *const crate::StringHeader;
    if key_ptr.is_null() {
        return;
    }
    let key_handle = scope.root_string_ptr(key_ptr);
    js_object_set_field_by_name(
        recv.get_raw_mut_ptr::<ObjectHeader>(),
        key_handle.get_raw_const_ptr::<crate::StringHeader>(),
        value,
    );
}

/// The layouts' answer for an integral Number key on a plain Array or
/// ordinary object (`runtime_read_site::probe_integer_key`), or the
/// receiver's current address for the complete read.
fn integer_key_probe(raw: u64, idx: f64) -> Result<f64, u64> {
    let Some(n) = super::field_get_set::runtime_read_site::integer_key(idx) else {
        return Err(raw);
    };
    // SAFETY: the callers classified `raw` as a live, valid heap object.
    unsafe {
        super::field_get_set::runtime_read_site::probe_integer_key(raw as *mut ObjectHeader, n)
            .map_err(|obj| obj as u64)
    }
}

fn numeric_key_u32_index(value: f64) -> Option<u32> {
    if value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value < u32::MAX as f64 {
        Some(value as u32)
    } else {
        None
    }
}

fn numeric_key_i32_index(value: f64) -> Option<i32> {
    if value.is_finite() && value >= 0.0 && value.fract() == 0.0 && value <= i32::MAX as f64 {
        Some(value as i32)
    } else {
        None
    }
}

/// Polymorphic numeric-key get: companion of `js_object_set_index_polymorphic`.
/// Reads `obj[idx]` where `idx` is a number and the receiver type isn't
/// statically narrowed. Dispatches by GC type:
///
/// - `GC_TYPE_ARRAY` (and forwarded / lazy variants) → `js_array_get_f64`,
///   which routes through `clean_arr_ptr` for forwarding-chain follow.
/// - `GC_TYPE_OBJECT` / `GC_TYPE_CLOSURE`            → stringify `idx` and
///   delegate to `js_object_get_field_by_name_f64`. JS treats `obj[0]` as
///   `obj["0"]`, so the stringification matches spec semantics.
///
/// Closes #471 (read side): paired with the IndexSet polymorphic fix so
/// `Record<number, T>` stores and reads through the same path. Without
/// this, `constMap[i] = v; constMap[i]` would set via the object setter
/// but read from `obj+8+i*8` (stale ObjectHeader fields), returning
/// garbage f64 values.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_get_index_polymorphic(obj_handle: i64, idx: f64) -> f64 {
    // A plain object's index key is an element of its store: answered here,
    // ahead of the receiver ladder's frame.
    let bits = obj_handle as u64;
    let tag = bits >> 48;
    if tag == 0x7FFD || tag == 0 {
        if let Some(obj) = super::field_get_set::runtime_read_site::object_receiver(f64::from_bits(
            crate::value::POINTER_TAG | (bits & crate::value::POINTER_MASK),
        )) {
            if let Some(value) = unsafe { crate::array::plain_elements::get_number_key(obj, idx) } {
                return value;
            }
        }
    }
    get_index_polymorphic_rest(obj_handle, idx)
}

/// [`js_object_get_index_polymorphic`] for every receiver its store arm does
/// not answer.
#[inline(never)]
fn get_index_polymorphic_rest(obj_handle: i64, idx: f64) -> f64 {
    let raw = if (obj_handle as u64) >> 48 >= 0x7FF8 {
        // NaN-boxed: only POINTER_TAG (0x7FFD) and STRING_TAG (0x7FFF) carry a
        // heap pointer in the low 48 bits. INT32 (0x7FFE) is usually a primitive
        // number — BUT a registered **class-ref** is also INT32-tagged, and
        // `C[k]` with a non-string key (object ToPropertyKey, numeric static
        // name, …) reaches this helper from codegen's IndexGet last-resort
        // path. Class refs must NOT be rejected as primitives: route them
        // through `js_dyn_index_get`, which has the dedicated class-ref arm
        // (static methods / CLASS_DYNAMIC_PROPS / ToString key). (#6945)
        // BIGINT (0x7FFA) and the undefined/null/bool tags (0x7FFC) remain
        // primitives — indexing them yields `undefined` per JS. Treating an
        // INT32 *number* payload as a pointer would SIGSEGV (Next.js
        // app-page-turbo: 0xf000f indexed inside a class `get`); only a
        // *registered* class-id takes the class-ref arm.
        match (obj_handle as u64) >> 48 {
            0x7FFD | 0x7FFF | 0xFFF9 => (obj_handle as u64) & 0x0000_FFFF_FFFF_FFFF,
            // SHORT_STRING_TAG (0x7FF9): an SSO string IS a string receiver,
            // it just carries its characters inline instead of a heap address
            // (#6887/#8117). The question this match asks is "does the low 48
            // hold a heap pointer?", and answering `undefined` for everything
            // that does not conflates "not a pointer" with "not indexable" —
            // so `("ab" + "c")[0]` read `undefined` while the byte-identical
            // heap string read `"a"`. Codegen hands this helper the receiver's
            // RAW NaN-boxed bits whenever the tag is not POINTER_TAG (see the
            // `select` in `index_get.rs`'s generic dispatcher), so the value is
            // intact here and the string question can still be asked.
            //
            // Delegate to the boxed string entry point, which materializes the
            // SSO payload onto the heap and lands in exactly the
            // `js_string_index_get` the 0x7FFF arm reaches below via
            // `GC_TYPE_STRING` — so both string representations share one copy
            // of the CanonicalNumericIndexString key semantics.
            0x7FF9 => {
                return crate::string::js_string_index_get_boxed(
                    f64::from_bits(obj_handle as u64),
                    idx,
                );
            }
            _ => return f64::from_bits(crate::value::TAG_UNDEFINED),
        }
    } else if (obj_handle as u64) >> 48 != 0 {
        // A Number: codegen hands a receiver that is no heap pointer over
        // with its own bits (`classref_preserving_handle`), and a positive
        // double has top bits below the NaN-box band. No heap address has
        // them, so its low 48 bits are no object; a Number has no own index.
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    } else {
        obj_handle as u64
    };
    // An ordinary object (no arguments object, whose mapped indices are its
    // own): an integral key its layouts hold answers before the exotic
    // receiver ladder below, none of whose kinds is a `GC_TYPE_OBJECT` cell.
    // The probe itself declines Array-subclass instances and objects with an
    // elements store.
    if let Some(obj) = super::field_get_set::runtime_read_site::object_receiver(f64::from_bits(
        crate::value::POINTER_TAG | raw,
    )) {
        let flags =
            unsafe { (*crate::gc::header_from_trusted_user_ptr(obj as *const u8))._reserved };
        if flags & crate::gc::OBJ_FLAG_ARGUMENTS == 0 {
            if let Ok(value) = integer_key_probe(obj as u64, idx) {
                return value;
            }
        }
    }
    // Array.from's array-like fallback can receive a Proxy record. Its id is
    // not a heap header; route it inside the existing low-address guard so
    // ordinary heap receivers do not perform a proxy registry lookup.
    // #10515: a receiver admitted to the byte-view cache (a live, owning,
    // inline-storage Uint8Array) answers an in-bounds integer index with its
    // byte, before the receiver-classification ladder below re-derives the
    // same fact from the buffer registries. A miss changes nothing.
    if let Some(index) = numeric_key_i32_index(idx) {
        if let Some(byte) = crate::buffer::admitted_u8_read(raw as usize, index) {
            return byte as f64;
        }
    }
    if crate::value::addr_class::is_handle_band(raw as usize) {
        if let Some(proxy) =
            crate::array::array_ptr_as_proxy(raw as *const crate::array::ArrayHeader)
        {
            return crate::proxy_hooks::proxy_get(proxy, idx);
        }
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // Symbols share GC_TYPE_STRING storage for tracing, but they are primitive
    // values, not String exotic objects. A numeric property access boxes the
    // Symbol transiently and therefore observes no indexed property.
    if crate::symbol::is_registered_symbol(raw as usize) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // #5525 fast path: cached typed-array kind lookup + inline load, ahead of
    // the thread-local `typed_array_get_numeric_index` registry dispatch.
    // `typed_array_fast_index_get` returns `Some(value)` for an in-bounds read
    // or `Some(undefined)` for an in-range OOB index, `None` for the BigInt /
    // non-canonical-key cases the slow path still owns.
    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw as usize) {
        if let Some(value) =
            crate::typedarray_hook_slots::typed_array_fast_index_get(raw as usize, kind, idx)
        {
            return value;
        }
    }
    // A Node `Buffer` takes its own arm below, which also answers method and
    // expando names.
    if !crate::buffer::is_node_buffer(raw as usize) {
        if let Some(value) =
            unsafe { crate::typedarray_props::typed_array_get_numeric_index(raw as usize, idx) }
        {
            return value;
        }
    }
    // #8149: `ArrayBuffer` / `SharedArrayBuffer` / `DataView` share the buffer
    // registry with `Buffer`/`Uint8Array` but have NO integer-indexed own
    // properties — node answers `undefined` for `dv[0]`. Asked ABOVE the byte
    // arm, which answers unconditionally. An index store put an ordinary own
    // property there (`js_object_set_index_polymorphic`), so read that first.
    if crate::buffer::is_registered_buffer(raw as usize)
        && crate::buffer::is_non_indexed_buffer_view(raw as usize)
    {
        if let Some(key) = crate::buffer::canonical_index_key(idx) {
            return crate::buffer::buffer_read_own_prop(raw as usize, &key)
                .unwrap_or_else(|| crate::buffer::buffer_inherited_get(raw as usize, &key));
        }
    }
    if crate::buffer::is_registered_buffer(raw as usize) {
        let Some(index) = numeric_key_i32_index(idx) else {
            // A NON-numeric computed key on a Buffer (`buf[k]` where `k` is a
            // method/expando name — mysql2's `MockBuffer` probes
            // `typeof mock[k] === "function"` over `Packet.prototype`'s names).
            // Node's Buffer is an ordinary Uint8Array, so this reads the own
            // property, else the prototype method. Perry returned `undefined`,
            // so the MockBuffer no-op swap never happened and the packet-sizing
            // pass wrote into a zero-length Buffer (RangeError
            // [ERR_OUT_OF_RANGE] at the MySQL handshake).
            // #BUFNS: an ArrayBuffer / SharedArrayBuffer / DataView reads
            // own, then its [[Prototype]] chain, never the Buffer table.
            if crate::buffer::is_non_indexed_buffer_view(raw as usize) {
                if let Some(name) = buffer_key_name(idx) {
                    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
                    let v = crate::object::view_get(raw as *const crate::object::ObjectHeader, key);
                    return f64::from_bits(v.bits());
                }
            }
            let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            if let Some(bytes) = unsafe {
                crate::string::js_string_key_bytes(
                    crate::value::JSValue::from_bits(idx.to_bits()),
                    &mut short,
                )
            } {
                if let Ok(name) = std::str::from_utf8(bytes) {
                    if let Some(v) = crate::buffer::buffer_read_own_prop(raw as usize, name) {
                        return v;
                    }
                    if let Some(member) =
                        crate::object::buffer_dispatch::buffer_written_member(raw as usize, name)
                    {
                        return f64::from_bits(member.bits());
                    }
                    // #10527: return the canonical `Buffer.prototype` closure
                    // without allocating a bound closure or key String per read.
                    if let Some(method) =
                        crate::object::buffer_dispatch::buffer_prototype_method(raw as usize, name)
                    {
                        return f64::from_bits(method.bits());
                    }
                    // An inherited method is the function the chain holds.
                    let inherited = crate::object::field_get_set::byte_view_inherited(
                        raw as usize,
                        name.as_bytes(),
                    );
                    if !inherited.is_undefined() || !crate::buffer::is_key_cell(raw as usize) {
                        return f64::from_bits(inherited.bits());
                    }
                    // The bound closure keeps the name POINTER and re-reads it at
                    // call time, so it must not borrow from `bytes` (stack/GC).
                    if let Some(method) =
                        crate::object::buffer_dispatch::buffer_method_name_static(name)
                    {
                        return crate::object::js_class_method_bind(
                            crate::value::js_nanbox_pointer(raw as i64),
                            method.as_ptr(),
                            method.len(),
                        );
                    }
                } else {
                    let name = String::from_utf8_lossy(bytes);
                    if let Some(v) = crate::buffer::buffer_read_own_prop(raw as usize, &name) {
                        return v;
                    }
                }
            }
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        };
        return crate::buffer::js_buffer_index_get_value(
            raw as *const crate::buffer::BufferHeader,
            index,
        );
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw as usize).is_some() {
        return crate::typedarray_hook_slots::js_typed_array_index_get_dynamic(
            raw as *const crate::typedarray_hook_slots::TypedArrayHeader,
            idx,
        );
    }

    // #wall5-render: `obj[idx]` where `obj` is a mis-boxed / non-heap value
    // (e.g. a small bogus pointer like 0xf000f produced upstream) must NOT
    // dereference the GcHeader at `raw-8` — that's a wild read → SIGSEGV. The
    // `raw < 0x1000` guards above are too weak (0xf000f passes). Typed-array /
    // buffer / string receivers were already handled before this point, so a
    // value reaching here that isn't a valid arena/old-gen object pointer is
    // not indexable → `undefined` (matches JS `(5)[0]` etc.). Mirrors the
    // is_closure_ptr heap-range guard (wall #2). Next.js app-page-turbo's
    // `u_i_24_6.get` indexed such a value during the app render → crash.
    if !crate::value::addr_class::is_valid_obj_ptr(raw as *const u8) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let Some(header) = (unsafe { crate::value::addr_class::try_read_gc_header(raw as usize) })
    else {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    };
    let (gc_type, header_flags) = (header.obj_type, header._reserved);

    if gc_type == crate::gc::GC_TYPE_STRING {
        return crate::string::js_string_index_get_boxed(
            crate::value::js_nanbox_string(raw as i64),
            idx,
        );
    }

    // OBJ_FLAG_ARGUMENTS is set at an arguments object's birth: a header
    // without it is no arguments object, so the full admission is skipped.
    if let Some(index) = (header_flags & crate::gc::OBJ_FLAG_ARGUMENTS != 0)
        .then(|| numeric_key_u32_index(idx))
        .flatten()
    {
        if let Some(value) =
            unsafe { arguments_object_get_index(raw as *const ObjectHeader, index) }
        {
            return value;
        }
    }

    if crate::gc_type_is_array!(gc_type) || gc_type == crate::gc::GC_TYPE_LAZY_ARRAY {
        if let Some(index) = numeric_key_u32_index(idx) {
            return crate::array::js_array_get_f64(raw as *mut crate::array::ArrayHeader, index);
        }
        // A non-index Number key (`a[a.length - 1]` on an empty array reads
        // `"-1"`) is an ordinary named key: the layouts answer it by its atom.
        let raw = match integer_key_probe(raw, idx) {
            Ok(value) => return value,
            Err(raw) => raw,
        };
        return unsafe { rooted_property_key_get(raw, idx) };
    }
    if crate::gc_type_is_object!(gc_type) {
        if let Some(index) = numeric_key_u32_index(idx) {
            let receiver = f64::from_bits(crate::value::POINTER_TAG | raw);
            if let Some(value) = crate::array::array_subclass_fast_index_get(receiver, index) {
                return value;
            }
        }
        let raw = match integer_key_probe(raw, idx) {
            Ok(value) => return value,
            Err(raw) => raw,
        };
        return unsafe { rooted_property_key_get(raw, idx) };
    }
    if gc_type == crate::gc::GC_TYPE_CLOSURE {
        return unsafe { rooted_property_key_get(raw, idx) };
    }
    // A Map/Set has no indexed own properties and its storage is no element
    // vector: `s[7]` is the ordinary [[Get]] of "7" (own expandos, then the
    // receiver's chain), the one keyed read `js_dyn_index_get` owns.
    if crate::set::is_registered_set(raw as usize) || crate::map::is_registered_map(raw as usize) {
        return crate::value::js_dyn_index_get(
            f64::from_bits(crate::value::POINTER_TAG | raw),
            idx,
        );
    }
    // An object's overflow table read as its key list (a runtime caller):
    // the array getter owns that layout.
    if gc_type == crate::gc::GC_TYPE_OVERFLOW {
        let Some(index) = numeric_key_u32_index(idx) else {
            return f64::from_bits(crate::value::TAG_UNDEFINED);
        };
        return crate::array::js_array_get_f64(raw as *mut crate::array::ArrayHeader, index);
    }
    // Every other GC-headed receiver (a Date, a Promise, an Error, a RegExp,
    // a weak collection, ...) is an object with no element vector: `o[i]` is
    // the ordinary [[Get]] of ToPropertyKey(i). The array getter refused such
    // a receiver and answered NaN.
    unsafe { rooted_property_key_get(raw, idx) }
}

/// Polymorphic numeric-key set: `obj[idx] = value` where `idx` is a number
/// and the receiver type isn't statically known. Dispatches by GC type:
///
/// - `GC_TYPE_ARRAY` / buffer / typed-array → `js_array_set_f64_extend_strict`,
///   which preserves the array fast-path (forwarding chain follow + grow).
/// - `GC_TYPE_OBJECT` / `GC_TYPE_CLOSURE`   → stringify `idx` and delegate
///   to `js_object_set_field_by_name`. JS treats `obj[0] = v` as `obj["0"] = v`,
///   so the stringification matches spec semantics.
///
/// Closes #471: codegen's previous IndexSet numeric-key fallback emitted
/// an inline `obj+8+idx*8` store. That layout assumes an `ArrayHeader`
/// (8-byte header) but `ObjectHeader` is `size_of::<ObjectHeader>()` bytes (target-dependent) followed by `max(field_count, 8)`
/// inline slots, so any `idMap[i] = v` on an object with i ≥ 7 wrote past
/// the object's allocation, corrupting whatever heap memory followed.
/// In the @perryts/mongodb repro, that memory happened to be doc[0]'s
/// `keys_array` pointer — Object.keys returned a stale string pointer
/// the BSON encoder read as an empty array, emitting empty BSON docs
/// over the wire.
///
/// Receiver layout other than array/object (e.g. raw pointer below the heap
/// or a small handle) silently no-ops, matching the existing tolerant-on-
/// bad-args contract of `js_array_set_f64` / `js_object_set_field_by_name`.
#[unsafe(no_mangle)]
pub extern "C" fn js_object_set_index_polymorphic(obj_handle: i64, idx: f64, value: f64) {
    // `Object.prototype[i] = v` makes the index visible through every array's
    // hole/OOB reads — flip the global flag (cheap compare; see
    // `note_object_prototype_index_write`).
    crate::array::note_object_prototype_index_write(
        (obj_handle as u64 & 0x0000_FFFF_FFFF_FFFF) as usize,
    );
    // Strip NaN-box tags defensively. Codegen calls this with the lower-48
    // bits already extracted via `unbox_to_i64`, but match the convention
    // of every other entry-point so a stray un-stripped caller (or a JIT
    // that forgets the mask) still works.
    let raw = if (obj_handle as u64) >> 48 >= 0x7FF8 {
        (obj_handle as u64) & 0x0000_FFFF_FFFF_FFFF
    } else {
        obj_handle as u64
    };
    // Resolve ids only at this legacy raw-receiver boundary.
    if let Some(proxy) = crate::array::array_ptr_as_proxy(raw as *const crate::array::ArrayHeader) {
        crate::proxy_hooks::proxy_set(proxy, idx, value);
        return;
    }
    if raw < 0x1000 {
        return;
    }
    let boxed = crate::value::js_nanbox_pointer(raw as i64);
    // Ask the KEY-KIND question before either typed-array arm claims the
    // receiver. A Symbol is definitionally not a CanonicalNumericIndexString,
    // so ECMA-262 §10.4.5.5 requires OrdinarySet — the symbol side table, the
    // same place `js_put_value_set` and `js_array_set_index_or_string` already
    // put it. Without this, `typed_array_set_numeric_index` read the NaN-boxed
    // symbol pointer as a non-finite f64, classified it "canonical-invalid
    // index", and returned "handled" — so `u8[sym] = v` was dropped silently:
    // the store never landed, `u8[sym]` read back `undefined`, and
    // `Object.getOwnPropertySymbols(u8)` stayed empty while the same code on a
    // plain object, a plain array and a Buffer all worked.
    //
    // The visible consequence was `@@isConcatSpreadable`: `concat` honours the
    // opt-in correctly (`Object.defineProperty` proves it), but the assignment
    // form could never install the property, so a typed array could not opt in.
    //
    // Gated on the receiver so only the broken case changes: BOTH registries
    // are consulted, because either arm alone would still claim the write.
    if unsafe { crate::symbol::js_is_symbol(idx) } != 0
        && (crate::typedarray_hook_slots::lookup_typed_array_kind(raw as usize).is_some()
            || crate::typedarray_props::is_typed_array_owner(raw as usize))
    {
        unsafe { crate::symbol::js_object_set_symbol_property(boxed, idx, value) };
        return;
    }
    // #5525 fast path: a cached typed-array kind lookup + inline store, before
    // the thread-local `typed_array_set_numeric_index` registry dispatch
    // (`typed_array_owner_*` → `_tlv_get_addr`) that dominated the bcrypt
    // profile. `typed_array_fast_index_set` returns `true` when it fully handled
    // the write (in-bounds store or spec-correct OOB-canonical drop), `false`
    // for the BigInt / non-canonical-key cases the slow dispatch still owns.
    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw as usize) {
        if crate::typedarray_hook_slots::typed_array_fast_index_set(raw as usize, kind, idx, value)
        {
            return;
        }
    }
    if unsafe { crate::typedarray_props::typed_array_set_numeric_index(raw as usize, idx, value) } {
        return;
    }

    if let Some(index) = numeric_key_u32_index(idx) {
        if unsafe { arguments_object_set_index(raw as *mut ObjectHeader, index, value, 0) }
            .is_some()
        {
            return;
        }
    }

    // #8149: an index STORE on an `ArrayBuffer` / `SharedArrayBuffer` /
    // `DataView` creates an ordinary own property in node — `dv[0] = 7` leaves
    // the byte at 0 and makes `Object.keys(dv)` report `"0"`. Asked ABOVE the
    // byte-store arm for the same reason the read side is: that arm writes
    // unconditionally.
    if crate::buffer::is_registered_buffer(raw as usize)
        && crate::buffer::is_non_indexed_buffer_view(raw as usize)
    {
        if let Some(key) = crate::buffer::canonical_index_key(idx) {
            crate::buffer::buffer_set_own_prop(raw as usize, &key, value);
            return;
        }
    }
    if crate::buffer::is_registered_buffer(raw as usize) {
        if let Some(index) = numeric_key_i32_index(idx) {
            crate::buffer::js_buffer_set_value(
                raw as *mut crate::buffer::BufferHeader,
                index,
                value,
            );
            return;
        }
        // NON-numeric computed key: an expando / method override
        // (`mock[k] = noop` — mysql2's MockBuffer neutralizes the write methods
        // of a zero-length Buffer to MEASURE a packet before allocating it).
        // Node's Buffer is an ordinary object, so the own key shadows the
        // prototype method, so the write must be kept.
        if let Some(name) = buffer_key_name(idx) {
            if crate::typedarray_props::is_typed_array_owner(raw as usize) {
                unsafe {
                    crate::typedarray_props::typed_array_set_property_by_name(
                        raw as usize,
                        &name,
                        value,
                    );
                }
            } else {
                crate::buffer::buffer_set_own_prop(raw as usize, &name, value);
            }
        }
        return;
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw as usize).is_some() {
        crate::typedarray_hook_slots::js_typed_array_index_set_dynamic(
            raw as *mut crate::typedarray_hook_slots::TypedArrayHeader,
            idx,
            value,
        );
        return;
    }
    // A Map/Set: the ordinary [[Set]] of the property key (the store twin of
    // the read above), never a storage write and never dropped.
    if crate::set::is_registered_set(raw as usize) || crate::map::is_registered_map(raw as usize) {
        crate::value::js_dyn_index_set(f64::from_bits(crate::value::POINTER_TAG | raw), idx, value);
        return;
    }

    // Read GC type byte (offset 0 of GcHeader, which lives at obj-8).
    let gc_type = unsafe {
        let gc_header_addr = raw.wrapping_sub(crate::gc::GC_HEADER_SIZE as u64) as usize;
        if gc_header_addr < 0x1000 {
            return;
        }
        *(gc_header_addr as *const u8)
    };

    if crate::gc_type_is_array!(gc_type) {
        if let Some(index) = numeric_key_u32_index(idx) {
            // Includes lazy/forwarded — js_array_set_f64_extend_strict's clean_arr_ptr_mut
            // walks the forwarding chain and routes buffers/typed-arrays through
            // their per-kind setter.
            crate::array::js_array_set_f64_extend_strict(
                raw as *mut crate::array::ArrayHeader,
                index,
                value,
            );
            return;
        } else {
            unsafe { rooted_property_key_set(raw, idx, value) };
            return;
        }
    }
    if crate::gc_type_is_object!(gc_type) || gc_type == crate::gc::GC_TYPE_CLOSURE {
        // Stringify the index and route through the object field setter,
        // which handles shape transitions, frozen/sealed/extensible checks,
        // overflow into out-of-line storage, and accessor descriptors.
        // Keep the receiver/key alive because the setter can allocate and the
        // An Array-subclass instance with an in-bounds or appending index:
        // the dense/elements store takes it without minting a key string
        // (the keyed path below allocates one per store — on the wolf-ecs
        // `packed[sparse[x]] = last` that was an allocation per swap).
        if let Some(index) = numeric_key_u32_index(idx) {
            if crate::array::array_subclass_fast_index_set(boxed, index, value) {
                return;
            }
        }
        // An element of a plain object's index store: its own data property.
        if let Some(obj) = super::field_get_set::runtime_read_site::object_receiver(boxed) {
            if unsafe { crate::array::plain_elements::set_existing_number_key(obj, idx, value) } {
                return;
            }
        }
        // Array-subclass post-step below must observe their evacuated values.
        let scope = crate::gc::RuntimeHandleScope::new();
        let recv_h = scope.root_nanbox_f64(boxed);
        let key_h = scope.root_nanbox_f64(idx);
        unsafe { rooted_property_key_set(raw, idx, value) };
        // #7574: a `class X extends Array` instance IS an Array in JavaScript,
        // so `sub[3] = v` runs the Array-exotic `[[DefineOwnProperty]]` and
        // bumps `length` to 4 (ECMA-262 §10.4.2.1). Perry models the instance
        // as a plain object, whose `[[DefineOwnProperty]]` has no such step —
        // pre-fix `sub[0] = 10; sub.length` read back `0` (node: `1`), which
        // then made the next `sub.push(v)` append at index 0 and overwrite it.
        // Ordinary objects and object literals never reach the chain walk: the
        // `class_id == 0` test short-circuits first.
        crate::array::note_array_subclass_index_write(
            recv_h.get_nanbox_f64(),
            key_h.get_nanbox_f64(),
        );
        return;
    }
    // A lazy JSON array becomes its ordinary Array inside the array setter.
    if gc_type == crate::gc::GC_TYPE_LAZY_ARRAY {
        if let Some(index) = numeric_key_u32_index(idx) {
            crate::array::js_array_set_f64_extend_strict(
                raw as *mut crate::array::ArrayHeader,
                index,
                value,
            );
        }
        return;
    }
    // Buffer / typed-array / Map / Set were handled above. Every other
    // GC-headed receiver (a Date, a Promise, an Error, a RegExp, a weak
    // collection, ...) is an object with no element vector: `o[i] = v` is the
    // ordinary [[Set]] of ToPropertyKey(i). The array setter refused such a
    // receiver and dropped the store.
    crate::proxy::js_put_value_set(boxed, idx, value, boxed, 0);
}

/// A NON-numeric computed key as a Rust string (`buf["writeInt8"]`), or `None`
/// when the key isn't a string value. Used by the Buffer own-prop / method-value
/// arms above.
fn buffer_key_name(idx: f64) -> Option<String> {
    let jv = crate::value::JSValue::from_bits(idx.to_bits());
    if !jv.is_any_string() {
        return None;
    }
    let ptr = crate::value::js_get_string_pointer_unified(idx) as *const crate::StringHeader;
    if ptr.is_null() {
        return None;
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        let bytes = std::slice::from_raw_parts(data, len);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

#[cfg(test)]
#[path = "polymorphic_index_int32_exact_tests.rs"]
mod int32_exact_tests;
