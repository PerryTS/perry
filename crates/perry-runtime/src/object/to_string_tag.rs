//! `Object.prototype.toString` brand detection and `Symbol.toStringTag`
//! resolution (split out of `object/mod.rs`, behavior-preserving).

use super::*;

#[cfg(test)]
mod fetch_handle_tests;

pub(crate) fn web_stream_to_string_tag(value: f64) -> Option<&'static str> {
    web_stream_interface_name(stream_handle_id(value)?)
}

/// The prototype of the Web Streams handle `id` (registry id): its
/// interface's, born on first observation for the lazy stream families;
/// `undefined` when `id` is no stream. Called by the streams provider's
/// handle prototype hook, so a program without streams links none of it.
pub fn web_stream_prototype_value(id: usize) -> f64 {
    match web_stream_interface_name(id) {
        Some(name) => crate::object::builtin_prototype_value(name),
        None => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// The Web Streams interface stream registry id `id` is an instance of: the
/// one map behind its tag and its prototype. Kind 3 is a default reader,
/// 4 a writer, 9 a BYOB reader, 10 a BYOB request; 6/7/8/11 are the
/// controller families.
/// Inlined into its callers (the tag and prototype readers), as the per-site
/// tag matches it replaced were: no function of its own in a program.
#[inline(always)]
pub(crate) fn web_stream_interface_name(id: usize) -> Option<&'static str> {
    let kind_probe = stream_handle_kind_probe()?;
    match unsafe { kind_probe(id) } {
        1 => Some("ReadableStream"),
        2 => Some("WritableStream"),
        3 => Some("ReadableStreamDefaultReader"),
        4 => Some("WritableStreamDefaultWriter"),
        5 => Some("TransformStream"),
        6 => Some("ReadableStreamDefaultController"),
        7 => Some("TransformStreamDefaultController"),
        8 => Some("ReadableByteStreamController"),
        9 => Some("ReadableStreamBYOBReader"),
        10 => Some("ReadableStreamBYOBRequest"),
        11 => Some("WritableStreamDefaultController"),
        _ => None,
    }
}

/// The Web Fetch interface a registry handle id is an instance of, if any.
pub(crate) fn fetch_handle_interface_name(addr: usize) -> Option<&'static str> {
    let probe = crate::object::fetch_handle_kind_probe()?;
    match unsafe { probe(addr) } {
        1 => Some("Response"),
        2 => Some("Request"),
        4 => Some("Blob"),
        5 => Some("File"),
        6 => Some("FormData"),
        _ => None,
    }
}

/// Own properties shadow the actual prototype, even when their value is undefined.
pub(crate) fn fetch_handle_constructor_value(addr: usize) -> Option<crate::value::JSValue> {
    let name = fetch_handle_interface_name(addr)?;
    Some(fetch_handle_property(addr, name, b"constructor"))
}

/// A provider that knows the handle's interface still observes its own
/// properties and its actual prototype, including an explicit null.
pub fn fetch_handle_property(addr: usize, name: &str, key: &[u8]) -> crate::value::JSValue {
    if let Some(value) = unsafe {
        super::handle_expando::handle_own_property_get(addr as i64, key.as_ptr(), key.len())
    } {
        return crate::value::JSValue::from_bits(value.to_bits());
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let prototype = super::prototype_chain::object_static_prototype(addr)
        .map(f64::from_bits)
        .unwrap_or_else(|| super::builtin_prototype_value(name));
    let prototype = scope.root_nanbox_f64(prototype);
    let prototype_value = crate::value::JSValue::from_bits(prototype.get_nanbox_u64());
    if prototype_value.is_null() || prototype_value.is_undefined() {
        return crate::value::JSValue::undefined();
    }
    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let key = crate::value::js_nanbox_string(key as i64);
    let receiver = f64::from_bits(crate::value::HANDLE_TAG | addr as u64);
    let value = crate::proxy::js_reflect_get_with_explicit_receiver(
        prototype.get_nanbox_f64(),
        key,
        receiver,
    );
    crate::value::JSValue::from_bits(value.to_bits())
}

/// Remaining Web built-ins without a recorded prototype chain. Migrated
/// event and text objects resolve their tags through their real prototypes.
pub(crate) fn web_builtin_to_string_tag(value: f64) -> Option<&'static str> {
    let bits = value.to_bits();
    let top16 = bits >> 48;
    if top16 != 0x7FFD && top16 != (crate::value::HANDLE_TAG >> 48) {
        return None;
    }
    let addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if top16 == (crate::value::HANDLE_TAG >> 48) {
        // Web Fetch handle family — one shared id counter, disjoint registries
        // (see `js_fetch_handle_kind`'s own doc comment).
        if let Some(name) = fetch_handle_interface_name(addr) {
            return Some(name);
        }
        // #340/#341: TextEncoder/TextDecoder are ordinary objects linked to their prototypes, so
        // the generic own/inherited walk finds the `Symbol.toStringTag`
        // installed there and no arm is needed.
        return None;
    }
    // #10555 lint: `is_valid_obj_ptr` alone is not a sufficient handle-band
    // guard (its own doc says so -- the Linux/Android/iOS/Windows HEAP_MIN
    // floor sits below the handle band). The `is_small_handle` branch above
    // already excludes that band, but it is too far above this line for the
    // addr-class ratchet's pairing window, so re-validate right here with
    // `try_read_gc_header` -- the same idiom `is_url_object_shape` /
    // `shape_is_url_search_params` already use for this exact receiver kind.
    let obj = match unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
        Some(h) if crate::gc_type_is_object!(h.obj_type) => addr as *const ObjectHeader,
        _ => return None,
    };
    if crate::object::url_layout::is_url_object_shape(obj as *mut ObjectHeader) {
        return Some("URL");
    }
    if crate::node_submodules::blob::is_blob_object(obj) {
        return Some("Blob");
    }
    if crate::url_hooks::shape_is_url_search_params(obj) {
        return Some("URLSearchParams");
    }
    None
}

unsafe fn string_value_to_owned(value: f64) -> Option<String> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if !jv.is_any_string() {
        return None;
    }
    let s = crate::builtins::js_string_coerce(value);
    if s.is_null() {
        return None;
    }
    let len = (*s).byte_len as usize;
    let data = (s as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
    std::str::from_utf8(std::slice::from_raw_parts(data, len))
        .ok()
        .map(ToOwned::to_owned)
}

/// A built-in instance whose brand arm in [`object_prototype_to_string`]
/// returns before the generic `@@toStringTag` read: Date, the buffers
/// (ArrayBuffer, SharedArrayBuffer, DataView, Buffer), Map, Set, RegExp,
/// typed arrays, WeakMap/WeakSet/WeakRef/FinalizationRegistry, Promise and
/// the primitive wrappers. Symbols keep their arm (a Symbol value is a
/// primitive: its tag is `Symbol.prototype`'s).
///
/// # Safety
/// `raw_addr` is the pointer payload of `value`.
unsafe fn builtin_instance_without_object_tail(raw_addr: usize, value: f64) -> bool {
    if crate::symbol::is_registered_symbol(raw_addr) {
        return false;
    }
    crate::date::is_date_cell_addr(raw_addr)
        || crate::buffer::is_registered_buffer(raw_addr)
        || crate::map::is_registered_map(raw_addr)
        || crate::set::is_registered_set(raw_addr)
        || crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr).is_some()
        || crate::regex::regexp_data_of(value).is_some()
        || crate::object::weak_wrapper_class_id(value).is_some()
        || crate::promise::js_value_is_promise(value) != 0
        || crate::builtins::boxed_primitive_to_string_tag(value).is_some()
}

/// `Get(O, @@toStringTag)` of a built-in instance, when it is a String.
unsafe fn builtin_instance_to_string_tag(value: f64) -> Option<String> {
    let sym = crate::symbol::well_known_symbol("toStringTag");
    if sym.is_null() {
        return None;
    }
    let sym_f64 = f64::from_bits(0x7FFD_0000_0000_0000 | (sym as u64 & 0x0000_FFFF_FFFF_FFFF));
    string_value_to_owned(crate::symbol::js_object_get_symbol_property(value, sym_f64))
}

unsafe fn object_to_string_tag_property(value: f64) -> Option<String> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    let bits = value.to_bits();
    if (bits & 0xFFFF_0000_0000_0000) != 0x7FFD_0000_0000_0000 {
        return None;
    }
    let raw_addr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if raw_addr < 0x1000 {
        return None;
    }
    let sym = crate::symbol::well_known_symbol("toStringTag");
    if sym.is_null() {
        return None;
    }
    let sym_f64 = f64::from_bits(0x7FFD_0000_0000_0000 | (sym as u64 & 0x0000_FFFF_FFFF_FFFF));
    // Spec §20.1.3.6 step 6: Get(O, @@toStringTag) — own property first, then
    // the explicit prototype chain (set via Object.setPrototypeOf or the
    // runtime's object_set_static_prototype).
    let tag_value = crate::symbol::own_symbol_property(receiver.get_nanbox_f64(), sym_f64)
        .or_else(|| crate::symbol::inherited_symbol_property(receiver.get_nanbox_f64(), sym_f64))?;
    string_value_to_owned(tag_value)
}

/// The `%TypedArray%.prototype [ @@toStringTag ]` value for `value` if it is a
/// TypedArray (the constructor name, e.g. `"Int8Array"` / `"Uint8Array"`),
/// else `None`. Covers both the raw-pointer typed-array representation and
/// Perry's buffer-backed `Uint8Array`/`Uint8ClampedArray` (Node's `Buffer` is
/// a `Uint8Array`, so it too reports `"Uint8Array"`). `ArrayBuffer` /
/// `SharedArrayBuffer` / `DataView` / `CryptoKey` are NOT typed arrays and
/// return `None` (their `@@toStringTag` getter yields `undefined`). Shared by
/// `js_object_to_string`'s typed-array brand arm and the public
/// `%TypedArray%.prototype[@@toStringTag]` accessor getter.
pub(crate) fn typed_array_to_string_tag_name(value: f64) -> Option<&'static str> {
    use crate::value::JSValue;
    let bits = value.to_bits();
    let jsv = JSValue::from_bits(bits);
    let raw_addr = if jsv.is_pointer() {
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if bits > 0x1000 && (bits >> 48) == 0 && crate::buffer::header_is_owned(bits as usize) {
        // #10694: a raw word must be allocator-owned before the brand read.
        bits as usize
    } else {
        return None;
    };
    if raw_addr < 0x1000 {
        return None;
    }
    if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr) {
        return Some(crate::typedarray_hook_slots::name_for_kind(kind));
    }
    // Buffer-backed `Uint8Array` (and Node `Buffer`) — registered as a buffer
    // but still a TypedArray. Exclude the non-TypedArray buffer flavours.
    if crate::buffer::is_registered_buffer(raw_addr)
        && crate::buffer::crypto_key_meta(raw_addr).is_none()
        && !crate::buffer::is_array_buffer(raw_addr)
        && !crate::buffer::is_shared_array_buffer(raw_addr)
        && !crate::buffer::is_data_view(raw_addr)
    {
        return Some("Uint8Array");
    }
    None
}

/// `Object.prototype.toString.call(x)` — returns `[object <tag>]` where
/// `<tag>` is read from the value's class-level `Symbol.toStringTag` getter
/// if registered, otherwise `Object` (matching Node for plain objects).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_object_to_string(value: f64) -> f64 {
    object_prototype_to_string(value)
}

/// Intrinsic entry for Rust callers whose exception boundary admits throwing
/// tag getters, without crossing the non-unwinding C export wrapper.
pub unsafe fn object_prototype_to_string(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    use crate::value::JSValue;
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;
    let bits = value.to_bits();
    let jsv = JSValue::from_bits(bits);
    // Spec-defined primitive tags (ramda's `_isString.js` / `_isObject.js`
    // / `_isRegExp.js` / `_isArguments.js` IIFEs distinguish on these
    // exact strings; returning `[object Object]` everywhere folded all
    // five branches into the catch-all).
    if jsv.is_undefined() {
        let bytes = b"[object Undefined]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if jsv.is_null() {
        let bytes = b"[object Null]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if jsv.is_bool() {
        let bytes = b"[object Boolean]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if jsv.is_any_string() {
        let bytes = b"[object String]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if jsv.is_bigint() {
        // BigInt is BIGINT_TAG-tagged (not POINTER_TAG), so it bypasses the
        // pointer brand block below; Node tags it `[object BigInt]`.
        let bytes = b"[object BigInt]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    let raw_addr = if jsv.is_pointer() {
        (bits & POINTER_MASK) as usize
    } else if bits > 0x1000 && (bits >> 48) == 0 && crate::buffer::header_is_owned(bits as usize) {
        // #10694: a raw word must be allocator-owned before the brand read.
        bits as usize
    } else {
        0
    };
    // Proxy receiver (§20.1.3.6). A Proxy cell has no object storage, so it
    // must be handled before the brand blocks below read `raw_addr`.
    // Spec order: (1) IsArray(O) — recurses through the [[ProxyTarget]] chain
    // and throws a TypeError if any link is revoked (test262 proxy-revoked);
    // (2) builtinTag from arrayness/callability; (3) Get(O, @@toStringTag)
    // through the get trap, falling back to builtinTag when it is not a String
    // (a proxy revoked DURING that Get returns undefined, so it does not throw —
    // test262 proxy-revoked-during-get-call).
    if jsv.is_pointer()
        && crate::value::addr_class::is_proxy_cell(raw_addr)
        && crate::proxy_hooks::proxy_is_proxy(value) != 0
    {
        const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
        let is_array = crate::array::js_array_is_array(value).to_bits() == TAG_TRUE;
        let builtin_tag = if is_array {
            "Array"
        } else if crate::proxy_hooks::proxy_wraps_callable(value) {
            "Function"
        } else {
            "Object"
        };
        let sym = crate::symbol::well_known_symbol("toStringTag");
        let tag = if sym.is_null() {
            None
        } else {
            let sym_f64 = f64::from_bits(POINTER_TAG | (sym as u64 & POINTER_MASK));
            string_value_to_owned(crate::proxy_hooks::proxy_get(value, sym_f64))
        };
        let formatted = match tag {
            Some(tag) => format!("[object {}]", tag),
            None => format!("[object {}]", builtin_tag),
        };
        let str_ptr =
            crate::string::js_string_from_bytes(formatted.as_ptr(), formatted.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    // Steps 15-16: `Get(O, @@toStringTag)`, a String wins over the builtinTag.
    // A built-in instance is read through [[Get]] too: an own tag or a
    // subclass's shadows its prototype's (`Map.prototype[@@toStringTag]`,
    // the `%TypedArray%` getter), and Date/RegExp/wrappers have none of
    // their own to fall back on. The brand arms below answer only when the
    // Get yields no String.
    if jsv.is_pointer()
        && raw_addr >= 0x1000
        && builtin_instance_without_object_tail(raw_addr, value)
    {
        if let Some(tag) = builtin_instance_to_string_tag(receiver.get_nanbox_f64()) {
            let formatted = format!("[object {}]", tag);
            let str_ptr =
                crate::string::js_string_from_bytes(formatted.as_ptr(), formatted.len() as u32);
            return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
        }
        // Step 14: a Promise, a typed array or a buffer has no builtinTag of
        // its own, so a chain without a tag (a relinked one) reads "Object".
        if super::native_call_method::named_method_cell(receiver.get_nanbox_f64()).is_some() {
            let str_ptr = crate::string::js_string_from_bytes(b"[object Object]".as_ptr(), 15);
            return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
        }
    }
    // A tag getter may have run and moved the receiver: re-read it.
    let value = receiver.get_nanbox_f64();
    let raw_addr = if jsv.is_pointer() {
        (value.to_bits() & POINTER_MASK) as usize
    } else {
        raw_addr
    };
    if raw_addr >= 0x1000 && crate::date::is_date_cell_addr(raw_addr) {
        let str_ptr = crate::string::js_string_from_bytes(b"[object Date]".as_ptr(), 13);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if raw_addr >= 0x1000 && crate::buffer::is_registered_buffer(raw_addr) {
        let tag = if crate::buffer::crypto_key_meta(raw_addr).is_some() {
            "CryptoKey"
        } else if crate::buffer::is_array_buffer(raw_addr) {
            "ArrayBuffer"
        } else if crate::buffer::is_shared_array_buffer(raw_addr) {
            "SharedArrayBuffer"
        } else if crate::buffer::is_data_view(raw_addr) {
            "DataView"
        } else {
            "Uint8Array"
        };
        let formatted = format!("[object {}]", tag);
        let bytes = formatted.as_bytes();
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    // Map / Set / WeakMap / WeakSet / Promise brands. Node tags these
    // `[object Map]` / `[object Set]` / `[object WeakMap]` / `[object WeakSet]`
    // / `[object Promise]`; without per-type detection they fall through to the
    // generic `[object Object]`. Map/Set are raw-alloc'd (no GcHeader) so detect
    // via their registries before the GC-header object discrimination below.
    if raw_addr >= 0x1000 {
        let tag: Option<&str> = if crate::map::is_registered_map(raw_addr) {
            Some("Map")
        } else if crate::set::is_registered_set(raw_addr) {
            Some("Set")
        } else if crate::regex::regexp_data_of(crate::value::js_nanbox_pointer(
            (raw_addr as *const u8) as i64,
        ))
        .is_some()
        {
            // `Object.prototype.toString.call(/a/)` is `[object RegExp]` (the
            // brand) — distinct from `/a/.toString()` which is `/a/` (the value).
            Some("RegExp")
        } else if crate::symbol::is_registered_symbol(raw_addr) {
            Some("Symbol")
        } else if let Some(kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw_addr) {
            // Typed arrays are raw-i64 pointers with no brand arm; without this
            // they fall through to the `is_number()` fallback below (a small
            // raw-pointer bit pattern reads as a finite f64) → `[object Number]`.
            Some(crate::typedarray_hook_slots::name_for_kind(kind))
        } else {
            None
        };
        if let Some(tag) = tag {
            let formatted = format!("[object {}]", tag);
            let str_ptr =
                crate::string::js_string_from_bytes(formatted.as_ptr(), formatted.len() as u32);
            return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
        }
    }
    // #7947: `WeakRef` / `FinalizationRegistry` were missing here, so
    // `Object.prototype.toString.call(new WeakRef(x))` answered
    // `[object Object]` instead of `[object WeakRef]`. Same reserved-class_id
    // question as WeakMap/WeakSet, just two more arms.
    if let Some(cid) = crate::object::weak_wrapper_class_id(value) {
        let tag = match cid {
            crate::weakref::CLASS_ID_WEAKSET => "WeakSet",
            crate::weakref::CLASS_ID_WEAKREF => "WeakRef",
            crate::weakref::CLASS_ID_FINALIZATION_REGISTRY => "FinalizationRegistry",
            _ => "WeakMap",
        };
        let formatted = format!("[object {}]", tag);
        let str_ptr =
            crate::string::js_string_from_bytes(formatted.as_ptr(), formatted.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if crate::promise::js_value_is_promise(value) != 0 {
        let str_ptr = crate::string::js_string_from_bytes(b"[object Promise]".as_ptr(), 16);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if let Some(tag) = web_stream_to_string_tag(value) {
        let formatted = format!("[object {}]", tag);
        let bytes = formatted.as_bytes();
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if let Some(tag) = crate::builtins::boxed_primitive_to_string_tag(value) {
        let formatted = format!("[object {}]", tag);
        let bytes = formatted.as_bytes();
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if let Some(tag) = object_to_string_tag_property(value) {
        let formatted = format!("[object {}]", tag);
        let bytes = formatted.as_bytes();
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    let value = receiver.get_nanbox_f64();
    // After the property: a tag of the instance's own wins.
    if let Some(tag) = web_builtin_to_string_tag(value) {
        let formatted = format!("[object {}]", tag);
        let bytes = formatted.as_bytes();
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    let bits = value.to_bits();
    let jsv = JSValue::from_bits(bits);
    // Intrinsic primitive-wrapper prototypes carry the corresponding internal
    // slot: `%Number.prototype%` has `[[NumberData]]` (+0), `%Boolean.prototype%`
    // has `[[BooleanData]]` (false), `%String.prototype%` has `[[StringData]]`
    // (""). ECMA-262 20.1.3.6 (`Object.prototype.toString`) therefore brands them
    // `[object Number]` / `[object Boolean]` / `[object String]` rather than the
    // generic `[object Object]` — observable once their own `toString` is deleted
    // or overwritten with `Object.prototype.toString` (test262
    // Number/prototype/S15.7.3.1_A2_T1, Boolean/prototype/S15.6.3.1_A1). This is
    // placed after the `@@toStringTag` check so a user-installed tag still wins.
    if jsv.is_pointer() {
        for (name, tag) in [
            ("Number", b"[object Number]".as_slice()),
            ("Boolean", b"[object Boolean]".as_slice()),
            ("String", b"[object String]".as_slice()),
        ] {
            if value.to_bits() == crate::object::builtin_prototype_value(name).to_bits() {
                let str_ptr = crate::string::js_string_from_bytes(tag.as_ptr(), tag.len() as u32);
                return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
            }
        }
    }
    if (raw_addr >= 0x10000 && crate::closure::is_closure_ptr(raw_addr))
        || crate::object::is_class_object_ptr(raw_addr as *const u8)
        || is_function_prototype_object_value(value)
    {
        // %Function.prototype% is itself a (callable) Function object, so
        // `Object.prototype.toString.call(Function.prototype)` is
        // "[object Function]" even though Perry stores it as a plain object.
        let bytes = b"[object Function]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    if jsv.is_number() {
        let bytes = b"[object Number]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    // A Date is a NaN-boxed pointer to a `DateCell` (#2089). Node tags it
    // `[object Date]`; without this it falls through to `[object Object]`.
    if crate::date::is_date_value(value) {
        let bytes = b"[object Date]";
        let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
        return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
    }
    // Heap-allocated pointers: discriminate Array / Error from generic
    // Object via the GC header type byte.
    //
    // A handle-band value (`< 0x200000`: Web Fetch `Headers`/`Request`/
    // `Response`/`Blob` ids, net/http small handles, …) is a registry id, NOT a
    // heap pointer. It reaches here when the SDK coerces such a handle to a
    // string — e.g. an implicit `ToString(headers)` while assembling a request —
    // and the bare id lands in `raw_addr`. The `>= GC_HEADER_SIZE + 0x1000`
    // floor below only rejects sub-`0x1008` addresses, so a fetch handle
    // (`0x40000`+) sails through and the `(*gc_header).obj_type` back-read
    // dereferences `id - 8` (the unmapped `0x3FFFB` in the `claude -p` SIGSEGV).
    // Treat the whole handle band as a non-heap value so it falls through to the
    // generic `[object Object]` tag instead of being dereferenced (same
    // #5559/#5560 family as `string_from_header` / `gc_obj_type`).
    let raw_ptr = raw_addr as *const u8;
    if !raw_ptr.is_null()
        && (raw_ptr as usize) >= crate::gc::GC_HEADER_SIZE + 0x1000
        && !crate::value::addr_class::is_handle_band(raw_addr)
    {
        if let Some(tag) = arguments_object_to_string_tag(value) {
            return tag;
        }
        let gc_header = raw_ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let gc_type = (*gc_header).obj_type;
        if crate::gc_type_is_array!(gc_type) || gc_type == crate::gc::GC_TYPE_LAZY_ARRAY {
            // #3553: a function's `arguments` object is represented as an array
            // carrying the GC_ARRAY_ARGUMENTS_OBJECT flag. Node tags it
            // `[object Arguments]`, not `[object Array]`.
            let bytes: &[u8] = if crate::array::array_has_arguments_object_flag(
                raw_addr as *const crate::array::ArrayHeader,
            ) {
                b"[object Arguments]"
            } else {
                b"[object Array]"
            };
            let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
        }
        if gc_type == crate::gc::GC_TYPE_ERROR {
            let bytes = b"[object Error]";
            let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            return f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK));
        }
    }
    let mut tag_str: Option<String> = None;
    if (bits & 0xFFFF_0000_0000_0000) == POINTER_TAG {
        let obj_ptr = (bits & POINTER_MASK) as *const ObjectHeader;
        // Skip handle-band ids (Web Fetch / net / http registry handles) — they
        // are POINTER_TAG-boxed but are NOT `ObjectHeader` pointers, so reading
        // `(*obj_ptr).class_id` would dereference the bare id (the same fetch
        // handle that faults at the GcHeader back-read above).
        if !obj_ptr.is_null()
            && (obj_ptr as usize) >= 0x1000
            && !crate::value::addr_class::is_handle_band(obj_ptr as usize)
        {
            let class_id = (*obj_ptr).class_id;
            if class_id == crate::object::CLASS_ID_COMPRESSION_STREAM {
                tag_str = Some("CompressionStream".to_string());
            } else if class_id == crate::object::CLASS_ID_DECOMPRESSION_STREAM {
                tag_str = Some("DecompressionStream".to_string());
            } else if class_id == crate::regex::REGEXP_STRING_ITERATOR_CLASS_ID {
                tag_str = Some("RegExp String Iterator".to_string());
            } else if class_id == crate::object::namespace_create::MODULE_NAMESPACE_CLASS_ID {
                tag_str = Some("Module".to_string());
            } else if class_id != 0 && crate::object::extends_builtin_error(class_id) {
                // #9410: §20.1.3.6 picks `builtinTag` from the internal slot,
                // and an Error SUBCLASS instance has [[ErrorData]] — it is
                // just not a `GC_TYPE_ERROR` cell here (it is an ordinary
                // class instance, so the subclass's own fields have somewhere
                // to live), which is why the header-typed branch above misses
                // it and `Object.prototype.toString.call(new (class extends
                // Error {})())` reported "[object Object]" while the base
                // `Error` reported "[object Error]".
                //
                // Set BEFORE the `Symbol.toStringTag` hook below, not after:
                // the spec consults the tag property last and lets it win, so
                // a subclass that declares `[Symbol.toStringTag]` still
                // overrides this. `extends_builtin_error` is the same
                // class-id chain walk that already backs `instanceof Error`,
                // `util.types.isNativeError` and `Error.prototype.toString`
                // for these instances.
                tag_str = Some("Error".to_string());
            }
            if let Some(func_ptr) = lookup_to_string_tag_hook(class_id) {
                let getter = crate::closure::body_call::js_bare_body_fn!(func_ptr as *const u8; a0);
                let result_f64 = getter(value);
                let rbits = result_f64.to_bits();
                if (rbits & 0xFFFF_0000_0000_0000) == STRING_TAG {
                    let str_ptr = (rbits & POINTER_MASK) as *const crate::string::StringHeader;
                    if !str_ptr.is_null() {
                        let len = (*str_ptr).byte_len as usize;
                        let data = (str_ptr as *const u8)
                            .add(std::mem::size_of::<crate::string::StringHeader>());
                        let bytes = std::slice::from_raw_parts(data, len);
                        if let Ok(s) = std::str::from_utf8(bytes) {
                            tag_str = Some(s.to_string());
                        }
                    }
                }
            }
            // #1479: native-module namespaces don't go through the
            // class toStringTag hook (they share one synthetic
            // class_id), so look them up by module name. Node tags
            // `performance` as "Performance" — wire that up here so
            // `Object.prototype.toString.call(performance)` matches.
            if tag_str.is_none() && class_id == crate::object::native_module::NATIVE_MODULE_CLASS_ID
            {
                if let Some(module_name) =
                    crate::object::native_module::read_native_module_name(obj_ptr)
                {
                    if let Some(tag) = native_module_to_string_tag(&module_name) {
                        tag_str = Some(tag.to_string());
                    }
                }
            }
        }
    }
    let formatted = match tag_str {
        Some(tag) => format!("[object {}]", tag),
        None => "[object Object]".to_string(),
    };
    let bytes = formatted.as_bytes();
    let str_ptr = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(STRING_TAG | (str_ptr as u64 & POINTER_MASK))
}

/// #1479: Map a native-module name (as stored in the namespace
/// ObjectHeader's field 0) to its `Symbol.toStringTag` value. Only
/// modules whose namespace is exposed as a singleton with a defined
/// Node tag belong here — others fall back to "Object" via the
/// caller's `None` arm.
fn native_module_to_string_tag(module: &str) -> Option<&'static str> {
    match module {
        "module" | "async_hooks" => Some("Module"),
        // `Object.prototype.toString.call(performance)` is
        // "[object Performance]" in Node.
        "perf_hooks" => Some("Performance"),
        "crypto.webcrypto" => Some("Crypto"),
        "crypto.subtle" => Some("SubtleCrypto"),
        _ => None,
    }
}
#[cfg(test)]
#[path = "to_string_tag_override_tests.rs"]
mod override_tests;
