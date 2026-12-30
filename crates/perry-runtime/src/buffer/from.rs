use super::*;
use std::borrow::Cow;

fn throw_invalid_buffer_from_first_arg(value: f64) -> ! {
    let message = format!(
        "The first argument must be of type string or an instance of Buffer, ArrayBuffer, or \
         Array or an Array-like Object. Received {}",
        crate::validators::received::describe_received(value)
    );
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "ERR_INVALID_ARG_TYPE");
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Create a Buffer from a string
/// encoding: 0 = utf8 (default), 1 = hex, 2 = base64, 3 = base64url,
/// 4 = latin1/binary, 5 = ascii, 6 = utf16le/ucs2.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_from_string(
    str_ptr: *const StringHeader,
    encoding: i32,
) -> *mut BufferHeader {
    if str_ptr.is_null() || (str_ptr as usize) < 0x1000 {
        return super::pool::copy(0);
    }

    // #7341: `str_bytes` borrows the StringHeader's payload, and every arm of
    // `buffer_from_str_bytes` allocates before reading it — the UTF-8 arm most
    // plainly: `super::pool::copy(len)` then `copy_nonoverlapping(str_bytes...)`.
    // An evacuating minor inside that allocation relocates the string, leaving
    // the slice pointing at retired from-space, and the copy reads it. That is
    // the stale-`memmove` fault the from-space quarantine reports.
    //
    // A no-move window rather than a root: the borrow is not a value we can
    // reload, it is a raw slice handed to a callee that reads it at an
    // arbitrary point, so rooting the header would still leave the slice
    // stale. The window covers one bounded allocate-and-copy — the same
    // argument #7249 made for the globalThis bootstrap.
    let _no_move = crate::gc::GcSuppressScope::new();
    unsafe {
        let len = (*str_ptr).byte_len as usize;
        let data_ptr = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let str_bytes = std::slice::from_raw_parts(data_ptr, len);
        buffer_from_str_bytes(str_bytes, encoding)
    }
}

/// Decode a raw string byte-slice into a Buffer according to the encoding
/// tag (see `js_buffer_from_string` for the tag legend). Shared by the heap
/// `StringHeader` path and the inline SSO short-string path so both honor
/// the same hex / base64 / latin1 / utf8 semantics.
fn buffer_from_str_bytes(str_bytes: &[u8], encoding: i32) -> *mut BufferHeader {
    unsafe {
        match encoding {
            // v0.5.772 perf: decode directly into the BufferHeader instead of
            // routing through `decode_hex(&[u8]) -> Vec<u8>` + a follow-up
            // copy_nonoverlapping. Each Vec push had a bounds + capacity check
            // and the final `to_vec` (legacy helper) was a 2nd allocation; the
            // in-place writer skips both. ~2× speedup on 4 KB hex round-trips.
            1 => hex_decode_into_buffer(str_bytes),
            2 | 3 => base64_decode_into_buffer(str_bytes),
            _ => {
                let bytes = string_bytes_in_encoding(str_bytes, encoding);
                let buf = super::pool::copy(bytes.len() as u32);
                super::store::set_length(buf as usize, bytes.len() as u32);
                super::bytes::no_gc(|scope| {
                    super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                        .unwrap()
                        .copy_from_slice(&bytes);
                });
                buf
            }
        }
    }
}

/// The bytes of a JS string, given as stored, in the encoding `encoding` tags
/// (see `js_buffer_from_string`). `latin1` and `ascii` keep the low byte of
/// each UTF-16 code unit, and a lone surrogate is U+FFFD in UTF-8.
pub fn string_bytes_in_encoding(text: &[u8], encoding: i32) -> Cow<'_, [u8]> {
    let units = || crate::punycode::decode_wtf8_to_utf16_units(text);
    match encoding {
        1 => Cow::Owned(decode_hex(text)),
        2 | 3 => Cow::Owned(decode_base64(text)),
        4 | 5 if text.is_ascii() => Cow::Borrowed(text),
        4 | 5 => Cow::Owned(units().iter().map(|&unit| unit as u8).collect()),
        6 => Cow::Owned(units().iter().flat_map(|unit| unit.to_le_bytes()).collect()),
        _ if crate::string::is_utf8(text) => Cow::Borrowed(text),
        _ => Cow::Owned(String::from_utf16_lossy(&units()).into_bytes()),
    }
}

/// Map a JS string value (heap or inline) to the integer encoding tag expected by `js_buffer_from_string`
/// and `js_buffer_to_string`:
/// - 0 = utf8 / utf-8 (fallback default)
/// - 1 = hex
/// - 2 = base64 decode-compatible
/// - 3 = base64url encode tag (decode uses the same permissive table)
/// - 4 = latin1 / binary
/// - 5 = ascii
/// - 6 = utf16le / utf-16le / ucs2 / ucs-2
///
/// Used by codegen for non-literal encoding arguments to `Buffer.from(str, enc)`
/// and `buf.toString(enc)` where the encoding expression cannot be statically
/// resolved to a string literal.
#[unsafe(no_mangle)]
pub extern "C" fn js_encoding_tag_from_value(value: f64) -> i32 {
    // Only a String names an encoding; no other value is read as one.
    if !crate::value::JSValue::from_bits(value.to_bits()).is_any_string() {
        return 0;
    }
    let str_ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if str_ptr.is_null() || (str_ptr as usize) < 0x1000 {
        return 0;
    }
    unsafe {
        let len = (*str_ptr).byte_len as usize;
        // Cap at a reasonable upper bound to avoid pathological reads on garbage inputs.
        if len == 0 || len > 32 {
            return 0;
        }
        let data_ptr = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let bytes = std::slice::from_raw_parts(data_ptr, len);
        // Case-insensitive compare against known encoding names.
        // Avoid heap allocation: compare byte-by-byte with ASCII lowercase fold.
        fn eq_ascii_lower(a: &[u8], b: &[u8]) -> bool {
            if a.len() != b.len() {
                return false;
            }
            a.iter()
                .zip(b.iter())
                .all(|(x, y)| x.to_ascii_lowercase() == *y)
        }
        if eq_ascii_lower(bytes, b"hex") {
            1
        } else if eq_ascii_lower(bytes, b"base64") {
            2
        } else if eq_ascii_lower(bytes, b"base64url") {
            3
        } else if eq_ascii_lower(bytes, b"latin1") || eq_ascii_lower(bytes, b"binary") {
            4
        } else if eq_ascii_lower(bytes, b"ascii") {
            5
        } else if eq_ascii_lower(bytes, b"utf16le")
            || eq_ascii_lower(bytes, b"utf-16le")
            || eq_ascii_lower(bytes, b"ucs2")
            || eq_ascii_lower(bytes, b"ucs-2")
        {
            6
        } else {
            // utf8, utf-8, and unknown fall through to UTF-8.
            // Matches the runtime's `_ =>` arm in js_buffer_from_string/js_buffer_to_string.
            0
        }
    }
}

fn buffer_byte_from_js_value(value: f64) -> u8 {
    let number = crate::builtins::js_number_coerce(value);
    super::dataview::wrap_to_u64(number, 8) as u8
}

unsafe fn buffer_from_object_value_of(
    ptr: usize,
    original_value: f64,
    encoding: i32,
) -> Option<*mut BufferHeader> {
    if ptr < 0x1000 {
        return None;
    }
    let gc_type = *((ptr - crate::gc::GC_HEADER_SIZE) as *const u8);
    if crate::gc_type_is_not_object!(gc_type) {
        return None;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(original_value);
    let value_of_key = js_string_from_bytes(b"valueOf".as_ptr(), 7);
    let value_of = crate::object::js_object_get_field_by_name(
        crate::value::js_nanbox_get_pointer(source.get_nanbox_f64())
            as *const crate::object::ObjectHeader,
        value_of_key,
    );
    if !value_of.is_pointer() {
        return None;
    }
    let closure_ptr = value_of.as_pointer::<u8>() as usize;
    if !crate::closure::is_closure_ptr(closure_ptr) {
        return None;
    }

    let converted = crate::object::js_native_call_method(
        source.get_nanbox_f64(),
        b"valueOf".as_ptr() as *const i8,
        7,
        ptr::null(),
        0,
    );
    if converted.to_bits() == source.get_nanbox_f64().to_bits() {
        return None;
    }
    let converted_value = crate::JSValue::from_bits(converted.to_bits());
    if converted_value.is_null() || converted_value.is_undefined() {
        return None;
    }
    if converted_value.is_any_string() || converted_value.is_pointer() {
        return Some(js_buffer_from_value(converted.to_bits() as i64, encoding));
    }
    None
}

/// Node's `fromObject`. An object with a `length`, or with an ArrayBuffer in
/// `buffer`, is array-like, and one whose `length` is no number is empty.
/// Without them, the JSON form of a Buffer (`{ type: "Buffer", data: [..] }`)
/// gives its `data`. `None`: `value` is none of these.
unsafe fn buffer_from_array_like_object(value: f64) -> Option<*mut BufferHeader> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(value);
    let ptr = || crate::value::js_nanbox_get_pointer(source.get_nanbox_f64()) as usize;
    if crate::typedarray_hook_slots::lookup_typed_array_kind(ptr()).is_some() {
        let length = crate::typedarray_hook_slots::js_typed_array_length(ptr() as *const _);
        return Some(buffer_from_elements(value, f64::from(length)));
    }
    let gc_type = *((ptr() - crate::gc::GC_HEADER_SIZE) as *const u8);
    if crate::gc_type_is_not_object!(gc_type) {
        return None;
    }
    let get = |name: &str| {
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        crate::object::js_object_get_field_by_name(ptr() as *const crate::object::ObjectHeader, key)
    };

    let length = get("length");
    if !length.is_undefined() {
        let length = if length.is_number() {
            length.as_number()
        } else {
            0.0
        };
        return Some(buffer_from_elements(source.get_nanbox_f64(), length));
    }
    let buffer = get("buffer");
    if buffer.is_pointer() && is_any_array_buffer(buffer.as_pointer::<u8>() as usize) {
        return Some(super::pool::copy(0));
    }
    let kind = f64::from_bits(get("type").bits());
    if crate::node_submodules::blob::string_from_value(kind).as_deref() != Some("Buffer") {
        return None;
    }
    let data = scope.root_nanbox_f64(f64::from_bits(get("data").bits()));
    if crate::array::js_array_is_array(data.get_nanbox_f64()).to_bits() != crate::value::TAG_TRUE {
        return None;
    }
    let length = crate::value::js_get_property(data.get_nanbox_f64(), b"length".as_ptr() as i64, 6);
    let length = crate::builtins::js_number_coerce(length);
    Some(buffer_from_elements(data.get_nanbox_f64(), length))
}

/// A Buffer of the first `length` elements of `source`, each as a byte.
fn buffer_from_elements(source: f64, length: f64) -> *mut BufferHeader {
    if !length.is_finite() || length <= 0.0 {
        return super::pool::copy(0);
    }
    // An element read or its conversion can run the program's code.
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_nanbox_f64(source);
    let len = length.trunc().min(u32::MAX as f64) as u32;
    let buf = super::pool::copy(len);
    unsafe { super::store::set_length(buf as usize, len) };
    let result = scope.root_raw_mut_ptr(buf);
    for i in 0..len {
        let value = crate::value::js_dyn_index_get(source.get_nanbox_f64(), f64::from(i));
        let byte = buffer_byte_from_js_value(value);
        result.with_mut_ptr(|r| js_buffer_set(r, i as i32, byte as i32));
    }
    result.with_mut_ptr(|r| r)
}

/// Node's `Buffer.from` only calls a callable `@@toPrimitive` and only takes a
/// string result; anything else falls through to its argument-type error.
unsafe fn buffer_from_object_to_primitive(value: f64, encoding: i32) -> Option<*mut BufferHeader> {
    let crate::value::to_string_class_ref::CustomToPrimitiveOutcome::Primitive(primitive) =
        crate::value::to_string_class_ref::custom_to_primitive(value, b"string")
    else {
        return None;
    };
    let primitive_value = crate::JSValue::from_bits(primitive.to_bits());
    if primitive_value.is_any_string() {
        return Some(js_buffer_from_value(primitive.to_bits() as i64, encoding));
    }
    None
}

/// Create a Buffer from a value (auto-detects string vs array vs buffer)
/// This is used by Buffer.from() which accepts multiple input types.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_from_value(value: i64, encoding: i32) -> *mut BufferHeader {
    let bits = value as u64;
    let jsval = crate::JSValue::from_bits(bits);
    let value_f64 = f64::from_bits(bits);

    // Check if it's a NaN-boxed heap string
    if jsval.is_string() {
        let str_ptr = jsval.as_string_ptr();
        return js_buffer_from_string(str_ptr, encoding);
    }

    // Inline SSO short string (SHORT_STRING_TAG = 0x7FF9): strings of length
    // 0..=5 carry their bytes inside the NaN-box payload instead of a heap
    // `StringHeader`. `is_string()` above is STRING_TAG-only and rejects
    // these, so without this branch the SSO value would fall through to the
    // pointer-extraction path below, where its inline bytes (e.g. the ASCII
    // of a 5-char `apiKey`) are misread as an array/buffer pointer and
    // dereferenced — the #1767 SIGSEGV in `Buffer.from(shortString)` reached
    // from `@perryts/mysql`'s prepared-statement param encoder. Decode the
    // inline bytes and route through the shared encoder.
    if jsval.is_short_string() {
        let mut tmp = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let len = jsval.short_string_to_buf(&mut tmp);
        return buffer_from_str_bytes(&tmp[..len], encoding);
    }

    if jsval.is_undefined()
        || jsval.is_null()
        || jsval.is_bool()
        || jsval.is_number()
        || jsval.is_bigint()
        || unsafe { crate::symbol::js_is_symbol(f64::from_bits(bits)) != 0 }
    {
        throw_invalid_buffer_from_first_arg(value_f64);
    }

    // Extract the raw pointer
    let ptr = if bits >> 48 >= 0x7FF8 {
        // NaN-boxed pointer
        (bits & 0x0000_FFFF_FFFF_FFFF) as usize
    } else if super::header_is_owned(bits as usize) {
        // #10694: a raw word must be allocator-owned before a brand probe
        // reads its header.
        bits as usize
    } else {
        0
    };

    if ptr < 0x1000 {
        return super::pool::copy(0);
    }

    // A Request, Response, Blob, FormData or web stream is a registry id, not
    // an address: there is no header to probe, and none of them is array-like.
    if crate::value::addr_class::is_handle_band(ptr) {
        throw_invalid_buffer_from_first_arg(value_f64);
    }

    // ArrayBuffer / SharedArrayBuffer inputs create a Buffer view over the
    // same backing storage. TypedArray and Buffer inputs still copy below.
    if is_any_array_buffer(ptr) {
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        return from_array_buffer(value_f64, undefined, undefined);
    }

    // A DataView has a `buffer` and no `length`: Node takes it as empty.
    if is_data_view(ptr) {
        return super::pool::copy(0);
    }

    // Check if it's a buffer (copy it)
    if is_registered_buffer(ptr) {
        let source = super::bytes::ReadLease::buffer_or_empty(value_f64);
        let buf = super::pool::copy(source.len() as u32);
        unsafe {
            super::store::set_length(buf as usize, source.len() as u32);
        }
        super::bytes::no_gc(|scope| unsafe {
            super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                .unwrap()
                .copy_from_slice(&source);
        });
        buf
    } else {
        // Each step can allocate or run the program's code, and move the object.
        let scope = crate::gc::RuntimeHandleScope::new();
        let source = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(ptr as i64));
        let ptr = || crate::value::js_nanbox_get_pointer(source.get_nanbox_f64()) as usize;
        if let Some(buf) =
            unsafe { buffer_from_object_value_of(ptr(), source.get_nanbox_f64(), encoding) }
        {
            buf
        } else if let Some(buf) = unsafe { buffer_from_array_like_object(source.get_nanbox_f64()) }
        {
            buf
        } else if let Some(buf) =
            unsafe { buffer_from_object_to_primitive(source.get_nanbox_f64(), encoding) }
        {
            buf
        } else if crate::array::clean_arr_ptr(ptr() as *const ArrayHeader).is_null() {
            throw_invalid_buffer_from_first_arg(source.get_nanbox_f64())
        } else {
            js_buffer_from_array(ptr() as *const ArrayHeader)
        }
    }
}

/// Create a Buffer from an array of numbers
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_from_array(arr_ptr: *const ArrayHeader) -> *mut BufferHeader {
    buffer_from_array_with_brand(arr_ptr, crate::gc::GC_TYPE_BUFFER, false)
}

/// The bytes of the first `len` elements of `arr`. An element's `valueOf` can
/// collect and can change the array, so every read goes through the root.
/// `list_first` reads every element before it converts the first one (a typed
/// array's constructor lists its source's values); otherwise each element is
/// read and converted in turn (`%TypedArray%.prototype.set`, `Buffer.from`).
fn array_element_bytes(arr: *const ArrayHeader, len: u32, list_first: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(len as usize);
    // Converting a Number runs no code: only from the first other value on can
    // the array move or change, and does the order of the reads show.
    let done = crate::array::dense_number_prefix(arr, |n| bytes.push(buffer_byte_from_js_value(n)));
    if done == len {
        return bytes;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let source = scope.root_raw_const_ptr(arr);
    let get = |i: u32| {
        source.with_const_ptr::<ArrayHeader, _>(|arr| crate::array::js_array_get_f64(arr, i))
    };
    if list_first {
        let values: crate::gc::RootedSlice<'_> =
            (done..len).map(|i| scope.root_nanbox_f64(get(i))).collect();
        for value in &values {
            bytes.push(buffer_byte_from_js_value(value.get_nanbox_f64()));
        }
    } else {
        for i in done..len {
            bytes.push(buffer_byte_from_js_value(get(i)));
        }
    }
    bytes
}

fn buffer_from_array_with_brand(
    arr_ptr: *const ArrayHeader,
    brand: u8,
    list_first: bool,
) -> *mut BufferHeader {
    // #6486: `clean_arr_ptr` (rather than a manual tag strip + raw deref)
    // follows the GC_FLAG_FORWARDED chain a `push`-grown array leaves at its
    // old address (#233). A caller holding the stale pre-grow pointer —
    // `new Uint8Array(arr)` / `Buffer.from(arr)` after a helper's for-of
    // push loop grew `arr` past its inline capacity — otherwise reads the
    // forwarding pointer's bytes as length/capacity and allocates a garbage-
    // sized buffer. It also validates the header and materializes lazy arrays.
    let arr_ptr = crate::array::clean_arr_ptr(arr_ptr);
    if arr_ptr.is_null() {
        return super::pool::place(brand, super::pool::Init::PoolCopy, 0);
    }

    unsafe {
        let len = (*arr_ptr).length;
        // Snapshot the bytes BEFORE `buffer_alloc` — the alloc is a GC point
        // that can move the source array (same rule as the #871 snapshot in
        // `js_typed_array_new_from_array`). Per-element `js_array_get_f64`
        // rather than a raw slot walk: `clean_arr_ptr` admits sparse arrays
        // whose logical length exceeds dense capacity (far slots live in
        // the named properties), so walking `length` raw slots reads out of
        // bounds; the getter bounds-checks and resolves far indices.
        let bytes = array_element_bytes(arr_ptr, len, list_first);

        let buf = super::pool::place(brand, super::pool::Init::PoolCopy, len);
        super::store::set_length(buf as usize, len);
        if !bytes.is_empty() {
            super::bytes::no_gc(|scope| {
                super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                    .unwrap()
                    .copy_from_slice(&bytes);
            });
        }

        buf
    }
}

/// `Buffer.from(value, encodingOrOffset, length)`, with `undefined` for what
/// the call leaves out: over an ArrayBuffer the second argument is an offset,
/// for every other value an encoding, and one that is not a String is ignored.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_from_args(value: f64, second: f64, length: f64) -> *mut BufferHeader {
    let jsval = crate::JSValue::from_bits(value.to_bits());
    let owner = jsval
        .is_pointer()
        .then(|| jsval.as_pointer::<u8>() as usize);
    if owner.is_some_and(is_any_array_buffer) {
        return from_array_buffer(value, second, length);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let second = scope.root_nanbox_f64(second);
    let is_string = |v: f64| crate::JSValue::from_bits(v.to_bits()).is_any_string();
    // Only a string is decoded, and the empty name stands for utf8.
    if is_string(value.get_nanbox_f64())
        && is_string(second.get_nanbox_f64())
        && super::js_buffer_is_encoding(second.get_nanbox_f64()) == 0
        && crate::value::js_is_truthy(second.get_nanbox_f64()) != 0
    {
        crate::validators::throw_unknown_encoding(second.get_nanbox_f64());
    }
    let encoding = js_encoding_tag_from_value(second.get_nanbox_f64());
    js_buffer_from_value(value.get_nanbox_u64() as i64, encoding)
}

/// A Buffer over the storage of an ArrayBuffer. Without a length it follows a
/// resizable one, as node's `FastBuffer` does.
fn from_array_buffer(value: f64, offset: f64, length: f64) -> *mut BufferHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let length = scope.root_nanbox_f64(length);
    let is_undefined = |v: f64| v.to_bits() == crate::value::TAG_UNDEFINED;
    let integer = |v: f64| if v.is_nan() { 0.0 } else { v.trunc() };
    let offset = if is_undefined(offset) {
        0.0
    } else {
        integer(crate::builtins::js_number_coerce(offset))
    };
    let tracking = is_undefined(length.get_nanbox_f64());
    let owner = || crate::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as usize;
    // `byteLength` of a detached ArrayBuffer is 0.
    let available = unsafe { super::store::length(owner()) } as f64 - offset;
    if available < 0.0 {
        super::numeric::throw_buffer_argument_out_of_bounds("offset");
    }
    let length = if tracking {
        available
    } else {
        integer(crate::builtins::js_number_coerce(length.get_nanbox_f64())).max(0.0)
    };
    if length > available {
        super::numeric::throw_buffer_argument_out_of_bounds("length");
    }
    let owner = owner();
    // The conversion of the length can have resized it since.
    if offset < 0.0 || offset + length > unsafe { super::store::validated_length(owner) } as f64 {
        crate::typedarray_hook_slots::throw_range_error(
            b"Start offset is outside the bounds of the buffer",
        );
    }
    let view = view_over_array_buffer(owner, offset as u32, length as u32);
    if tracking {
        super::view::mark_length_tracking(view as usize);
    }
    view
}

/// A Buffer of `length` bytes at `offset` of the ArrayBuffer cell `owner`,
/// which holds that window.
pub fn view_over_array_buffer(owner: usize, offset: u32, length: u32) -> *mut BufferHeader {
    super::view::alloc(owner as *const BufferHeader, offset, length)
}

/// `new Uint8Array(arr)` — same as `js_buffer_from_array` but additionally
/// marks the resulting buffer so it formats as `Uint8Array(N) [ ... ]`.
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_from_array(arr_ptr: *const ArrayHeader) -> *mut BufferHeader {
    buffer_from_array_with_brand(arr_ptr, crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, true)
}

/// Materialize non-Array Uint8Array sources through the shared TypedArray path.
fn js_uint8array_from_source(source: f64) -> *mut BufferHeader {
    let raw = unsafe { crate::typedarray_hook_slots::typed_array_from_source_raw_values(source) };

    // Coercion can collect, so retain the snapshot in runtime roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let raw_handles = scope.root_nanbox_f64_slice(&raw);
    let bytes: Vec<u8> = raw_handles
        .iter()
        .map(|value| buffer_byte_from_js_value(value.get_nanbox_f64()))
        .collect();

    unsafe {
        let buf = super::store::store_alloc(
            crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
            bytes.len() as u32,
            super::store::Init::Uninit,
        );
        super::store::set_length(buf as usize, bytes.len() as u32);
        if !bytes.is_empty() {
            super::bytes::no_gc(|scope| {
                super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                    .unwrap()
                    .copy_from_slice(&bytes);
            });
        }

        buf
    }
}

/// Validate a `new Uint8Array(length)` argument with `ToIndex` semantics and
/// throw the spec `RangeError: Invalid typed array length: <n>` on a negative
/// or out-of-range length, matching Node (#3662). `Uint8Array` is backed by a
/// `BufferHeader` in Perry, so this lives here rather than in `typedarray.rs`.
#[inline]
fn uint8array_length_or_throw(val: f64) -> u32 {
    let integer = if val.is_nan() { 0.0 } else { val.trunc() };
    if !(0.0..=9_007_199_254_740_991.0).contains(&integer) {
        // Node reports the ORIGINAL argument, not the truncated integer
        // (`new Uint8Array(-1.5)` → "Invalid typed array length: -1.5"), with
        // integral values shown without a decimal point (#3146).
        let shown = if val.is_infinite() {
            if val > 0.0 { "Infinity" } else { "-Infinity" }.to_string()
        } else if val.fract() == 0.0 && val.abs() < (i64::MAX as f64) {
            format!("{}", val as i64)
        } else {
            format!("{val}")
        };
        let msg = format!("Invalid typed array length: {shown}");
        let m = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::range_error(m));
    }
    // #5067 — a `Uint8Array` is backed by an `i32`-capacity `BufferHeader`, so
    // a length above `i32::MAX` (~2 GiB) cannot be allocated. Node passes the
    // `<= 2**53-1` length check for these and then fails the real allocation,
    // so match its `RangeError: Array buffer allocation failed` rather than
    // silently capping the length (which produced a wrong-size buffer).
    if integer > i32::MAX as f64 {
        crate::error::throw_allocation_failed();
    }
    integer as u32
}

crate::cteval!(pure);
/// `new Uint8Array(length)` — zero-filled buffer marked as Uint8Array.
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_alloc(length: i32) -> *mut BufferHeader {
    let length = uint8array_length_or_throw(length as f64);
    super::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
        length,
        super::store::Init::Zero,
    )
}

/// `new Uint8Array(x)` runtime dispatch.
///
/// The codegen can't always statically distinguish `new Uint8Array(n)` (numeric
/// length) from `new Uint8Array(arr)` (source array) when `n` is not a literal,
/// so this entry point inspects the NaN-box tag on the incoming value and
/// routes accordingly. Before this helper the catch-all codegen arm always
/// called `js_uint8array_from_array`, which treated numeric lengths as
/// `ArrayHeader*` and silently produced a zero-length buffer (closes #38).
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_new(val: f64) -> *mut BufferHeader {
    let bits = val.to_bits();
    let top16 = (bits >> 48) as u16;
    // ToIndex rejects BigInt and Symbol.
    if top16 == 0x7FFA {
        crate::collection_iter::throw_type_error("Cannot convert a BigInt value to a number");
    }
    if top16 == 0x7FFD && unsafe { crate::symbol::js_is_symbol(val) } != 0 {
        crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a number");
    }
    // POINTER_TAG (0x7FFD) — an object/array/buffer pointer.
    if top16 == 0x7FFD {
        let raw = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        if is_registered_buffer(raw) {
            // Issue #579: ArrayBuffer / SharedArrayBuffer sources alias
            // the storage via a registered view so writes through the
            // Uint8Array are visible through the backing ArrayBuffer while
            // the original value still formats as ArrayBuffer.
            //
            // Issue #227 (the prior memcpy branch) was about avoiding
            // f64-misinterpretation; aliasing also avoids it.
            if is_any_array_buffer(raw) {
                if super::detach::is_detached_buffer(raw) {
                    crate::collection_iter::throw_type_error(
                        "Cannot perform Construct on a detached ArrayBuffer",
                    );
                }
                let src = raw as *const BufferHeader;
                unsafe {
                    let len = (super::store::length(src as usize) as u32) as i32;
                    let view = super::store::new_view(
                        crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
                        src as usize,
                        0,
                        len as u32,
                        false,
                    );

                    // No explicit length: over a resizable ArrayBuffer the
                    // view's length follows `byteLength` (#10873).
                    super::view::mark_length_tracking(view as usize);
                    return view;
                }
            }
            // Source is itself a Uint8Array → ECMAScript spec copies the
            // bytes into a fresh storage region.
            let source = super::bytes::ReadLease::new(crate::value::js_nanbox_pointer(raw as i64))
                .unwrap_or_else(|_| super::store::invalid_view());
            let dst = super::store::store_alloc(
                crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
                source.len() as u32,
                super::store::Init::Uninit,
            );
            unsafe {
                super::store::set_length(dst as usize, source.len() as u32);
            }

            super::bytes::no_gc(|scope| unsafe {
                super::bytes::bytes_mut(crate::value::js_nanbox_pointer(dst as i64), scope)
                    .unwrap()
                    .copy_from_slice(&source);
            });
            return dst;
        }
        if let Some(src_kind) = crate::typedarray_hook_slots::lookup_typed_array_kind(raw) {
            if crate::typedarray_hook_slots::bigint::is_bigint_kind(src_kind) {
                crate::typedarray_hook_slots::bigint::throw_bigint_number_mix();
            }
            let src = raw as *const crate::typedarray_hook_slots::TypedArrayHeader;
            unsafe {
                let roots = crate::gc::RuntimeHandleScope::new();
                let source = roots.root_raw_const_ptr(src);
                let len = super::store::validated_length(raw) as u32;
                let result = roots.root_raw_mut_ptr(super::store::store_alloc(
                    crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
                    len,
                    super::store::Init::Uninit,
                ));
                result
                    .with_mut_ptr::<BufferHeader, _>(|r| super::store::set_length(r as usize, len));
                for i in 0..len as usize {
                    let value = source.with_const_ptr(|src| {
                        crate::typedarray_hook_slots::js_typed_array_get(src, i as i32)
                    });
                    let byte = buffer_byte_from_js_value(value);
                    result.with_mut_ptr(|r| js_buffer_set(r, i as i32, byte as i32));
                }
                return result.with_mut_ptr(|r| r);
            }
        }
        // An Array whose iteration nobody can observe lists exactly its
        // elements. Any other one (its own `@@iterator`, an index getter) goes
        // through the iterator below.
        if crate::array::dense_spread_source(val).is_some() {
            return js_uint8array_from_array(raw as *const ArrayHeader);
        }
        return js_uint8array_from_source(val);
    }
    // Plain IEEE double (upper16 < 0x7FFC or > 0x7FFF) — numeric length.
    // Node applies ToIndex (NaN → 0, truncate toward zero) and throws a
    // RangeError on a negative / out-of-range length (#3662).
    if crate::value::JSValue::from_bits(bits).is_number() {
        // `uint8array_length_or_throw` already throws for lengths above
        // `i32::MAX` (#5067), so the cast is in range here.
        let len = uint8array_length_or_throw(val);
        return js_uint8array_alloc(len as i32);
    }
    if bits == crate::value::TAG_UNDEFINED {
        return js_uint8array_alloc(0);
    }
    let len = uint8array_length_or_throw(crate::typedarray_hook_slots::jsvalue_to_f64(val));
    js_uint8array_alloc(len as i32)
}

/// `new Uint8Array(buffer, byteOffset, length)` — create a Uint8Array view
/// over ArrayBuffer-like storage. Perry's BufferHeader model represents the
/// view with a sliced buffer registered against the original backing store.
///
/// `offset_value` / `length_value` are the raw NaN-boxed arguments
/// (`undefined` when absent), matching the other typed-array view kinds:
/// ToIndex runs here — it can execute user code (`valueOf`) that detaches
/// the source — and per spec the IsDetachedBuffer check and all bounds
/// validation happen after both coercions.
#[unsafe(no_mangle)]
pub extern "C" fn js_uint8array_view(
    source: f64,
    offset_value: f64,
    length_value: f64,
) -> *mut BufferHeader {
    let bits = source.to_bits();
    if (bits >> 48) != 0x7FFD {
        return js_uint8array_new(source);
    }
    let raw = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    if !is_registered_buffer(raw) || !is_any_array_buffer(raw) {
        return js_uint8array_new(source);
    }
    let byte_offset = crate::typedarray_view::typed_array_view_to_index(offset_value);
    let length_jv = crate::value::JSValue::from_bits(length_value.to_bits());
    let requested = if length_jv.is_undefined() {
        None
    } else {
        Some(crate::typedarray_view::typed_array_view_to_index(
            length_value,
        ))
    };
    if super::detach::is_detached_buffer(raw) {
        crate::collection_iter::throw_type_error(
            "Cannot perform Construct on a detached ArrayBuffer",
        );
    }
    let src = raw as *const BufferHeader;
    unsafe {
        let total_len = (super::store::length(src as usize) as u32) as i64;
        // #4103: spec `RangeError` for an out-of-range view. `BYTES_PER_ELEMENT`
        // is 1 for `Uint8Array`, so there is no alignment constraint — only the
        // offset and (offset + length) bounds against the backing buffer.
        if byte_offset > total_len {
            crate::fs::validate::throw_range_error_with_code(&format!(
                "Start offset {byte_offset} is outside the bounds of the buffer"
            ));
        }
        if let Some(requested) = requested
            && byte_offset.saturating_add(requested) > total_len
        {
            crate::fs::validate::throw_range_error_with_code(&format!(
                "Invalid typed array length: {requested}"
            ));
        }
        let start = byte_offset.clamp(0, total_len) as i32;
        let len = match requested {
            None => (total_len - byte_offset).max(0) as i32,
            Some(requested) => requested.max(0) as i32,
        };
        let end = start.saturating_add(len).min(total_len as i32);
        let view = super::store::new_view(
            crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
            src as usize,
            start as u32,
            (end - start) as u32,
            false,
        );

        if requested.is_none() {
            super::view::mark_length_tracking(view as usize);
        }
        view
    }
}

pub(super) fn zeroed_array_buffer_storage(size: i32) -> *mut BufferHeader {
    let size = size.max(0) as u32;
    super::store::store_alloc(
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        size,
        super::store::Init::Zero,
    )
}

fn throw_array_buffer_range_error() -> ! {
    crate::fs::validate::throw_range_error_with_code("Invalid array buffer length")
}

pub(super) fn array_buffer_to_index(value: f64) -> i32 {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        return 0;
    }
    // ToIndex(length) → ToNumber: a BigInt throws TypeError; `js_number_coerce`
    // is the full ToNumber — it runs an object's `valueOf`/`toString` (so a
    // throwing one propagates) and throws TypeError on a Symbol.
    let n = crate::builtins::js_number_coerce(value);
    // ToIndex truncates toward zero (ToIntegerOrInfinity) BEFORE the range
    // check, so a fractional value in (-1, 0] like `-0.1` or `-0.99999` maps to
    // +0 rather than tripping the negativity guard (test262
    // SharedArrayBuffer/toindex-length). NaN → 0.
    let integer = if n.is_nan() { 0.0 } else { n.trunc() };
    if integer < 0.0 || integer > i32::MAX as f64 {
        throw_array_buffer_range_error();
    }
    integer as i32
}

/// `new ArrayBuffer(size)` — allocate a zero-filled buffer of `size` bytes.
/// Issue #579: pre-fix, `ArrayBuffer` had no constructor handler so it fell
/// through to the empty-ObjectHeader placeholder path, and `new Uint8Array(ab)`
/// silently produced a 1-byte buffer with no aliasing. The runtime treats
/// ArrayBuffer and the Uint8Array's storage as the same `BufferHeader`
/// shape (see comment at `value.rs::js_object_get_field_by_name` —
/// "Perry doesn't separate ArrayBuffer"); this constructor allocates a
/// real buffer that subsequent `new Uint8Array(ab)` views can ALIAS by
/// sharing the same pointer.
#[unsafe(no_mangle)]
pub extern "C" fn js_array_buffer_new(size: i32) -> *mut BufferHeader {
    zeroed_array_buffer_storage(size)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_array_buffer_new_value(size_value: f64) -> *mut BufferHeader {
    js_array_buffer_new(array_buffer_to_index(size_value))
}

/// `new SharedArrayBuffer(size)` — same `BufferHeader` shape as ArrayBuffer,
/// tracked in a distinct side registry for util.types predicates.
///
/// Unlike a plain ArrayBuffer, the backing store is allocated process-globally
/// (never freed, stable address valid from every thread — see
/// `crate::shared_sab`) instead of from the thread-local slab. That is what
/// lets the same SAB alias the same physical bytes across `perry/thread`
/// agents, so cross-agent `Atomics.wait`/`notify` actually coordinate (#4913).
#[unsafe(no_mangle)]
pub extern "C" fn js_shared_array_buffer_new(size: i32) -> *mut BufferHeader {
    let size = size.max(0) as u32;
    let buf = crate::shared_sab::alloc_shared_sab(size);
    // Register in the creating thread's tables too so local predicates
    // (`is_registered_buffer`, `is_shared_array_buffer`, views) work without a
    // round-trip through the process-global registry.
    register_buffer(buf);

    buf
}

#[unsafe(no_mangle)]
pub extern "C" fn js_shared_array_buffer_new_value(size_value: f64) -> *mut BufferHeader {
    js_shared_array_buffer_new(array_buffer_to_index(size_value))
}

/// `Type(buffer) is not Object` → `TypeError` (DataView spec step 2). Also
/// raised when `buffer` is a non-buffer pointer (Symbol, plain object, …) —
/// Perry only models ArrayBuffer/SharedArrayBuffer storage as a registered
/// `BufferHeader`.
fn throw_dataview_buffer_not_object() -> ! {
    crate::fs::validate::throw_type_error_with_code(
        "First argument to DataView constructor must be an ArrayBuffer",
        "ERR_INVALID_ARG_TYPE",
    )
}

/// `ToIndex`/range validation failure → `RangeError` (DataView spec steps 6,
/// 9, 11, and the `ToIndex` abstract operation: negative or non-integral
/// indices, and offsets/lengths that escape the backing buffer).
fn throw_dataview_range_error(message: &str) -> ! {
    crate::fs::validate::throw_range_error_with_code(message)
}

/// `ToIndex(value)` for the `DataView` constructor's `byteOffset`/`byteLength`
/// arguments: `undefined` → 0; otherwise `ToIntegerOrInfinity` with a
/// `RangeError` for negative or out-of-`[[0, 2^53-1]]` results. `what` names
/// the argument for the thrown message.
fn dataview_to_index(value: f64, what: &str) -> i64 {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if jv.is_undefined() {
        return 0;
    }
    // ToIndex → ToNumber: a BigInt throws a TypeError (ToNumber rejects it), and
    // `js_number_coerce` is the full ToNumber — it throws a TypeError on a Symbol
    // and runs an object's `valueOf`/`toString`.
    let n = crate::builtins::js_number_coerce(value);
    if n.is_nan() {
        // ToIntegerOrInfinity(NaN) = 0.
        return 0;
    }
    // ToIndex truncates toward zero (ToIntegerOrInfinity) *before* the sign and
    // range checks, so e.g. `-0.1`/`-0.99999` become `-0` (== 0), not a
    // RangeError (test262 toindex-byteoffset/-bytelength).
    let int = n.trunc();
    if int < 0.0 {
        throw_dataview_range_error(&format!("Invalid DataView {what}"));
    }
    // ToIndex rejects values above 2^53-1 (and thus +Infinity).
    if int > 9_007_199_254_740_991.0 {
        throw_dataview_range_error(&format!("Invalid DataView {what}"));
    }
    int as i64
}

/// `new DataView(buffer, byteOffset?, byteLength?)` — Perry models a DataView
/// as a `BufferHeader` view over the backing `ArrayBuffer`. Even a full-span
/// `new DataView(buffer)` gets its own registered view header so brand checks
/// can distinguish the DataView receiver from the backing ArrayBuffer while
/// preserving write propagation through the shared view registry.
///
/// `offset_value` / `length_value` are NaN-boxed JS values (the raw arguments,
/// `undefined` when absent) so the spec's `ToIndex`/range validation can run
/// here (#3657): a non-object `buffer` throws `TypeError`; negative or
/// out-of-range `byteOffset`/`byteLength` throw `RangeError`.
#[unsafe(no_mangle)]
pub extern "C" fn js_data_view_new(value: f64, offset_value: f64, length_value: f64) -> f64 {
    let v = crate::value::JSValue::from_bits(value.to_bits());
    // Step 2: Type(buffer) must be Object holding [[ArrayBufferData]].
    if !v.is_pointer() {
        throw_dataview_buffer_not_object();
    }
    let addr = v.as_pointer::<u8>() as usize;
    if addr == 0 || !is_registered_buffer(addr) || !is_any_array_buffer(addr) {
        throw_dataview_buffer_not_object();
    }
    // Steps 4-6: offset = ToIndex(byteOffset) (RangeError if negative). Runs
    // BEFORE the detached check — ToIndex can execute user code (`valueOf`)
    // that detaches the buffer, and the spec checks IsDetachedBuffer after.
    let offset = dataview_to_index(offset_value, "byteOffset");
    if super::detach::is_detached_buffer(addr) {
        crate::collection_iter::throw_type_error(
            "Cannot perform Construct on a detached ArrayBuffer",
        );
    }

    let src = addr as *const BufferHeader;
    let total_len = unsafe { (super::store::length(src as usize) as u32) as i64 };

    // Step 9: offset must not exceed the backing buffer's byteLength.
    if offset > total_len {
        throw_dataview_range_error("Start offset is outside the bounds of the buffer");
    }

    // Steps 10-12: byteLength defaults to the remainder; an explicit length is
    // ToIndex-validated and must not escape the buffer.
    let length_jv = crate::value::JSValue::from_bits(length_value.to_bits());
    let view_len = if length_jv.is_undefined() {
        total_len - offset
    } else {
        let requested = dataview_to_index(length_value, "byteLength");
        if offset + requested > total_len {
            throw_dataview_range_error("Invalid DataView length");
        }
        requested
    };

    // Steps 11-14: ToIndex(byteLength) above can also run user code that
    // detaches or shrinks the buffer, so its state is checked again.
    if super::detach::is_detached_buffer(addr) {
        crate::collection_iter::throw_type_error(
            "Cannot perform Construct on a detached ArrayBuffer",
        );
    }
    let total_len = unsafe { super::store::length(src as usize) } as i64;
    if offset > total_len {
        throw_dataview_range_error("Start offset is outside the bounds of the buffer");
    }
    if offset + view_len > total_len {
        throw_dataview_range_error("Invalid DataView length");
    }

    // Build a registered view so the numeric accessors index
    // relative to the view start and `.byteOffset`/`.byteLength`/`.buffer`
    // report the right values, including zero-length views at the end.
    let start = offset as u32;
    let len = view_len as u32;
    let view = super::view::alloc_data_view(src, start, len);
    if length_jv.is_undefined() {
        super::view::mark_length_tracking(view as usize);
    }

    f64::from_bits(crate::value::JSValue::pointer(view as *mut u8).bits())
}

pub(super) fn throw_buffer_alloc_size_out_of_range() -> ! {
    crate::exception::throw_core(crate::error::CoreError::range_error_with_own_code(
        b"The value of \"size\" is out of range",
        b"ERR_OUT_OF_RANGE",
    ))
}

fn validate_buffer_alloc_size(size: i32) -> u32 {
    if size < 0 {
        throw_buffer_alloc_size_out_of_range();
    }
    size as u32
}

/// Allocate a zero-filled buffer
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_alloc(size: i32, fill: i32) -> *mut BufferHeader {
    let size = validate_buffer_alloc_size(size);
    let buf = super::pool::place(crate::gc::GC_TYPE_BUFFER, super::pool::Init::Zero, size);
    unsafe {
        super::store::set_length(buf as usize, size);
        super::bytes::no_gc(|scope| {
            super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                .unwrap()
                .fill(fill as u8);
        });
    }
    buf
}

/// Allocate a buffer and repeat/truncate a Node-compatible fill value.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_alloc_fill_value(
    size: i32,
    fill_value: f64,
    encoding: f64,
) -> *mut BufferHeader {
    let size = validate_buffer_alloc_size(size);
    // Rooted first: reading the encoding can run its `toString`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let is_string = crate::JSValue::from_bits(fill_value.to_bits()).is_any_string();
    let fill_value = scope.root_nanbox_f64(fill_value);
    let encoding = if size > 0 && is_string {
        crate::object::fill_encoding_tag(fill_value.get_nanbox_f64(), encoding)
    } else {
        0
    };
    let buf = buffer_alloc(size);
    unsafe {
        super::store::set_length(buf as usize, size);
    }
    unsafe { fill_value_range(buf, fill_value.get_nanbox_f64(), 0, i32::MAX, encoding) }
}

/// The buffer cell a receiver word names (a pointer value or a raw address), or
/// `None` when it names no byte buffer.
#[inline]
pub(super) fn buffer_receiver(buf: *mut BufferHeader) -> Option<*mut BufferHeader> {
    let addr = crate::value::addr_class::receiver_addr(buf as u64);
    super::is_registered_buffer(addr).then_some(addr as *mut BufferHeader)
}

/// Fill an existing buffer with a byte value over a clamped [start, end) range.
/// Implements the deterministic numeric subset of Buffer.prototype.fill.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_fill_range(
    buf: *mut BufferHeader,
    value: i32,
    start: i32,
    end: i32,
) -> *mut BufferHeader {
    match buffer_receiver(buf) {
        Some(buf) => unsafe { fill_byte_range(buf, value, start, end) },
        None => buf,
    }
}

/// # Safety
/// `buf` is a byte cell.
unsafe fn fill_byte_range(
    buf: *mut BufferHeader,
    value: i32,
    start: i32,
    end: i32,
) -> *mut BufferHeader {
    unsafe {
        let len = super::store::validated_length(buf as usize);
        let start = if start < 0 {
            ((len as i32) + start).max(0) as usize
        } else {
            (start as usize).min(len)
        };
        let end = if end < 0 {
            ((len as i32) + end).max(0) as usize
        } else {
            (end as usize).min(len)
        };
        if start >= end {
            return buf;
        }
        super::bytes::no_gc(|scope| {
            super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                .map(|bytes| bytes[start..end].fill(value as u8))
        })
        .unwrap_or_else(|_| super::store::invalid_view());
    }
    buf
}

/// Fill an existing buffer by repeating/truncating a Node-compatible fill value.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_fill_value_range(
    buf: *mut BufferHeader,
    fill_value: f64,
    start: i32,
    end: i32,
    encoding: i32,
) -> *mut BufferHeader {
    match buffer_receiver(buf) {
        Some(buf) => unsafe { fill_value_range(buf, fill_value, start, end, encoding) },
        None => buf,
    }
}

/// [`js_buffer_fill_value_range`] of a receiver the caller has classified.
///
/// # Safety
/// `buf` is a byte cell.
pub(crate) unsafe fn fill_value_range(
    buf: *mut BufferHeader,
    fill_value: f64,
    start: i32,
    end: i32,
    encoding: i32,
) -> *mut BufferHeader {
    let value = crate::JSValue::from_bits(fill_value.to_bits());
    // Node repeats encoded strings and the raw byte window of a view.
    // Everything else goes through ToNumber once, before borrowing the
    // destination: a coercion hook can throw, collect or mutate the buffer.
    let source = if let Some(bytes) = crate::string::with_string_value_bytes(fill_value, |s| {
        if s.is_empty() {
            vec![0]
        } else {
            string_bytes_in_encoding(s, encoding).into_owned()
        }
    }) {
        bytes
    } else if value.is_pointer()
        && crate::object::view_brand::view_brand(fill_value)
            .is_some_and(|brand| brand.has_storage())
    {
        // Snapshot the view before a possibly overlapping write.
        super::bytes::no_gc(|scope| {
            super::bytes::bytes(fill_value, scope)
                .unwrap_or(&[])
                .to_vec()
        })
    } else {
        let handles = crate::gc::RuntimeHandleScope::new();
        let target = handles.root_raw_mut_ptr(buf);
        let number = crate::builtins::js_number_coerce(fill_value);
        let bits = crate::value::dyn_to_int32(number);
        return target.with_mut_ptr(|buf| unsafe { fill_byte_range(buf, bits, start, end) });
    };
    // Nothing to fill, also where the memory of the view is gone.
    if unsafe { super::store::length(buf as usize) } == 0 {
        return buf;
    }
    if source.is_empty() {
        if start < end {
            crate::validators::throw_invalid_arg_value_inspected("value", "is invalid", fill_value);
        }
        return buf;
    }
    super::bytes::no_gc(|scope| unsafe {
        let dst = super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)?;
        let clamp = |x: i32| {
            if x < 0 {
                (dst.len() as i64 + x as i64).max(0) as usize
            } else {
                (x as usize).min(dst.len())
            }
        };
        let start = clamp(start);
        let end = clamp(end);
        if start < end {
            for (i, byte) in dst[start..end].iter_mut().enumerate() {
                *byte = source[i % source.len()];
            }
        }
        Ok::<_, super::bytes::NotBytes>(())
    })
    .unwrap_or_else(|_| super::store::invalid_view());
    buf
}

/// Allocate an uninitialized buffer
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_alloc_unsafe(size: i32) -> *mut BufferHeader {
    let size = validate_buffer_alloc_size(size);
    let buf = super::pool::place(
        crate::gc::GC_TYPE_BUFFER,
        super::pool::Init::PoolUnsafe,
        size,
    );
    unsafe {
        super::store::set_length(buf as usize, size);
    }
    buf
}

/// allocUnsafeSlow has unpooled provenance even when it fits in a pool.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_alloc_unsafe_slow(size: f64) -> *mut BufferHeader {
    let size = super::js_buffer_validate_size(size) as u32;
    super::store::store_alloc(crate::gc::GC_TYPE_BUFFER, size, super::store::Init::Uninit)
}

pub(super) fn throw_buffer_concat_invalid_arg_type(index: usize, element: f64) -> ! {
    let mut message = format!(
        "The \"list[{index}]\" argument must be an instance of Buffer or Uint8Array. Received "
    )
    .into_bytes();
    let received = crate::validators::received::describe_received_js(element);
    crate::string::with_string_value_bytes(
        f64::from_bits(crate::JSValue::string_ptr(received).bits()),
        |text| message.extend_from_slice(text),
    );
    crate::exception::throw_core(crate::error::CoreError::type_error_with_own_code(
        &message,
        b"ERR_INVALID_ARG_TYPE",
    ))
}

fn normalize_buffer_concat_total_length(total_length: f64) -> Option<usize> {
    let jsval = crate::JSValue::from_bits(total_length.to_bits());
    if jsval.is_undefined() {
        return None;
    }
    if jsval.is_bool() {
        return Some(if jsval.as_bool() { 1 } else { 0 });
    }
    if jsval.is_null() || total_length.is_nan() || !total_length.is_finite() || total_length <= 0.0
    {
        return Some(0);
    }
    Some((total_length.trunc() as usize).min(u32::MAX as usize))
}

fn js_buffer_concat_impl(
    arr_ptr: *const ArrayHeader,
    requested_total_length: Option<usize>,
) -> *mut BufferHeader {
    // Strip NaN-boxing tags if present
    let arr_ptr = {
        let bits = arr_ptr as u64;
        let top16 = (bits >> 48) as u16;
        if top16 >= 0x7FF8 {
            (bits & 0x0000_FFFF_FFFF_FFFF) as *const ArrayHeader
        } else {
            arr_ptr
        }
    };
    if !crate::value::addr_class::is_above_handle_band(arr_ptr as usize) {
        return buffer_alloc(0);
    }
    // The list may be a forwarding stub: an array that outgrew its storage
    // (`[chunk]` built at exact capacity, then `push`ed) leaves its old
    // header behind pointing at the grown one. Reading the stub's element
    // slots read past its one-slot storage, so `Buffer.concat` rejected
    // `list[1]` as a number (effect's NodeStream pull does exactly this:
    // `Arr.of(item)`, then `push`). Resolve to the live array first.
    let arr_ptr = crate::array::clean_arr_ptr(arr_ptr);
    if arr_ptr.is_null() {
        return buffer_alloc(0);
    }

    let handles = crate::gc::RuntimeHandleScope::new();
    let array_root = handles.root_raw_const_ptr(arr_ptr);
    unsafe {
        let len = (*arr_ptr).length as usize;
        let arr_data = crate::array::array_elements_ptr(arr_ptr) as *const f64;

        // A list element names a buffer by its tag alone: a POINTER_TAG'd
        // value gives its payload, every other word (a Number, also one whose
        // bits look like an address, a string, a handle) gives 0, which the
        // check below rejects with ERR_INVALID_ARG_TYPE.
        let strip_nanbox = |bits: u64| -> u64 {
            if bits & crate::value::TAG_MASK == crate::value::POINTER_TAG {
                bits & crate::value::POINTER_MASK
            } else {
                0
            }
        };

        let mut actual_total_size: usize = 0;
        // node copies the elements in order, up to the one that fills the
        // result: a copy of a view without its bytes throws.
        let limit = requested_total_length.unwrap_or(usize::MAX);
        let mut copies_invalid_view = false;
        for i in 0..len {
            let element = *arr_data.add(i);
            let raw_bits = strip_nanbox(element.to_bits());
            if raw_bits < 0x1000
                || !is_registered_buffer(raw_bits as usize)
                || super::is_data_view(raw_bits as usize)
            {
                throw_buffer_concat_invalid_arg_type(i, element);
            }
            let addr = raw_bits as usize;
            copies_invalid_view |= actual_total_size <= limit
                && (super::view::is_out_of_bounds_view(addr) || super::is_detached_buffer(addr));
            actual_total_size =
                actual_total_size.saturating_add((super::store::length(addr) as u32) as usize);
        }
        if copies_invalid_view {
            crate::collection_iter::throw_type_error(
                "Cannot perform %TypedArray%.prototype.set on a detached or out-of-bounds ArrayBuffer",
            );
        }
        let total_size = requested_total_length.unwrap_or(actual_total_size);
        let total_size = total_size.min(u32::MAX as usize);

        // Allocate result buffer
        let result = super::pool::place(
            crate::gc::GC_TYPE_BUFFER,
            super::pool::Init::PoolUnsafe,
            total_size as u32,
        );
        super::store::set_length(result as usize, total_size as u32);
        super::bytes::no_gc(|scope| {
            let dst =
                super::bytes::bytes_mut(crate::value::js_nanbox_pointer(result as i64), scope)
                    .unwrap();
            dst.fill(0);
            let arr_data = array_root
                .with_const_ptr::<ArrayHeader, _>(|arr| crate::array::array_elements_ptr(arr))
                as *const f64;
            let mut offset = 0;
            for i in 0..len {
                let raw = strip_nanbox((*arr_data.add(i)).to_bits());
                let source =
                    super::bytes::bytes(crate::value::js_nanbox_pointer(raw as i64), scope)
                        .unwrap_or(&[]);
                let count = source.len().min(total_size.saturating_sub(offset));
                if count == 0 {
                    continue;
                }
                dst[offset..offset + count].copy_from_slice(&source[..count]);
                offset += count;
            }
        });

        result
    }
}

/// Concatenate multiple buffers.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_concat(arr_ptr: *const ArrayHeader) -> *mut BufferHeader {
    js_buffer_concat_impl(arr_ptr, None)
}

/// Concatenate multiple buffers using Node's optional totalLength semantics.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_concat_with_length(
    arr_ptr: *const ArrayHeader,
    total_length: f64,
) -> *mut BufferHeader {
    // #2013: a provided `totalLength` must be a non-negative integer; Node
    // throws `ERR_INVALID_ARG_TYPE` / `ERR_OUT_OF_RANGE` otherwise.
    super::validate::validate_concat_length(total_length);
    js_buffer_concat_impl(arr_ptr, normalize_buffer_concat_total_length(total_length))
}
