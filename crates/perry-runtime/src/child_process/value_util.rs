use super::*;

use crate::closure::{js_closure_get_capture_ptr, ClosureHeader};
use crate::object::{js_object_get_field_by_name_f64, js_object_set_field_by_name, ObjectHeader};
use crate::string::{js_string_from_bytes, StringHeader};
use crate::value::JSValue;

#[inline]
pub(crate) fn cp_undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED_BITS)
}

#[inline]
pub(crate) fn cp_box_ptr(ptr: *const u8) -> f64 {
    f64::from_bits(JSValue::pointer(ptr).bits())
}

/// Recover the host object value captured in closure slot 0 by `cp_build_object`.
#[inline]
pub(crate) fn cp_this(this: crate::closure::JsThis, closure: *const ClosureHeader) -> f64 {
    if closure.is_null() {
        return this.as_f64();
    }
    f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64)
}

/// Resolve a NaN-boxed value to an `ObjectHeader*` iff it is a heap object.
pub(crate) fn cp_object_ptr(value: f64) -> Option<*mut ObjectHeader> {
    let bits = value.to_bits();
    if !JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if raw < 0x10000 || crate::buffer::is_registered_buffer(raw) {
        return None;
    }
    unsafe {
        let header =
            (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        if crate::gc_type_is_not_object!((*header).obj_type) {
            return None;
        }
    }
    Some(raw as *mut ObjectHeader)
}

/// Resolve a NaN-boxed value to an `ArrayHeader*` iff it is a heap array.
pub(crate) fn cp_array_ptr(value: f64) -> Option<*mut crate::array::ArrayHeader> {
    let bits = value.to_bits();
    if !JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if raw < 0x10000 {
        return None;
    }
    unsafe {
        let header =
            (raw as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        let t = (*header).obj_type;
        if crate::gc_type_is_array!(t) || t == crate::gc::GC_TYPE_LAZY_ARRAY {
            // Resolve a forwarding stub left by a grown array (#233).
            let live = crate::array::clean_arr_ptr_mut(raw as *mut crate::array::ArrayHeader);
            if live.is_null() {
                None
            } else {
                Some(live)
            }
        } else {
            None
        }
    }
}

#[inline]
pub(crate) fn cp_str_key(bytes: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

pub(crate) fn cp_get_field(value: f64, name: &[u8]) -> f64 {
    if cp_object_ptr(value).is_none() {
        return cp_undefined();
    }
    // Making the key string allocates and may collect: the object is rooted
    // across it and resolved from the root's current value.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(value);
    let (key, value) = object.across_nanbox(|| cp_str_key(name));
    match cp_object_ptr(value) {
        Some(obj) => js_object_get_field_by_name_f64(obj, key),
        None => cp_undefined(),
    }
}

pub(crate) fn cp_set_field(value: f64, name: &[u8], field_value: f64) {
    if cp_object_ptr(value).is_none() {
        return;
    }
    // Making the key string allocates and may collect: the object and the
    // value are rooted across it and stored from the roots' current values.
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(value);
    let field_value = scope.root_nanbox_f64(field_value);
    let key = cp_str_key(name);
    if let Some(obj) = cp_object_ptr(object.get_nanbox_f64()) {
        js_object_set_field_by_name(obj, key, field_value.get_nanbox_f64());
    }
}

/// A fresh array of fresh strings, one per item. Each string allocates and may
/// collect: the array is rooted across it and pushed to through the root.
pub(crate) fn cp_box_string_array(items: &[&str]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let array = scope.root_nanbox_f64(cp_box_ptr(
        crate::array::js_array_alloc(items.len() as u32) as *const u8
    ));
    for &item in items {
        let value = cp_box_string(item);
        let current = cp_array_ptr(array.get_nanbox_f64()).expect("fresh array");
        let grown = crate::array::js_array_push_f64(current, value);
        array.set_nanbox_f64(cp_box_ptr(grown as *const u8));
    }
    array.get_nanbox_f64()
}

#[inline]
pub(crate) fn cp_box_string(s: &str) -> f64 {
    let sh = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    crate::value::js_nanbox_string(sh as i64)
}

/// SSO-safe extraction of a JS string value to an owned Rust string. The fixed
/// child_process event names (`data`/`end`/`exit`/`close`/`spawn`/`error`) and
/// many argv entries are ≤5 bytes — i.e. SSO short strings — which the file's
/// `extract_string_from_nanboxed` (STRING_TAG + StringHeader only) misses, so
/// route through the unified accessor which materializes SSO bytes.
pub(crate) fn cp_value_to_string(value: f64) -> Option<String> {
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    // #7259: `js_get_string_pointer_unified` forwards a POINTER_TAG payload
    // verbatim, and those payloads carry registry handle ids as well as heap
    // pointers. The old `< 0x1000` floor sat an order of magnitude below
    // `HANDLE_BAND_MAX`, so a fetch/zlib/proxy id sailed through into the
    // `(*ptr).byte_len` read below — the Linux-only segfault class of #1843 /
    // #4004 / #6271, which macOS's high allocation base hides.
    if !crate::value::addr_class::is_above_handle_band(ptr as usize) {
        return None;
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        std::str::from_utf8(std::slice::from_raw_parts(data, len))
            .ok()
            .map(|s| s.to_string())
    }
}

/// Best-effort decode of a `write()` chunk (Buffer or string) to raw bytes.
pub(crate) fn cp_value_to_bytes(value: f64) -> Vec<u8> {
    // Buffer fast-path.
    let bits = value.to_bits();
    if JSValue::from_bits(bits).is_pointer() {
        let raw = (bits & crate::value::POINTER_MASK) as usize;
        if raw >= 0x10000 {
            if let Some(bytes) = crate::buffer::bytes::no_gc(|scope| {
                crate::buffer::bytes::bytes(value, scope)
                    .ok()
                    .map(<[u8]>::to_vec)
            }) {
                return bytes;
            }
        }
    }
    // Otherwise stringify.
    cp_value_to_string(value)
        .or_else(|| Some(cp_coerce_string(value)))
        .unwrap_or_default()
        .into_bytes()
}

/// NaN-boxed `Buffer` value holding `bytes`.
pub(crate) fn cp_make_buffer(bytes: &[u8]) -> f64 {
    crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::Buffer, bytes)
}

pub(crate) unsafe fn cp_read_string_header(ptr: i64) -> String {
    if ptr == 0 {
        return String::new();
    }
    let sh = ptr as *const StringHeader;
    let len = (*sh).byte_len as usize;
    let data = (sh as *const u8).add(std::mem::size_of::<StringHeader>());
    String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
}

/// Collect a NaN-boxed args value (array of strings) into owned Rust strings.
pub(crate) fn cp_args_from_value(value: f64) -> Vec<String> {
    // An element can be an accessor, and its getter can collect and move the
    // list: the list is rooted and looked up again for every element.
    let scope = crate::gc::RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(value);
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(arr) = cp_array_ptr(list.get_nanbox_f64()) {
        if i >= unsafe { (*arr).length } {
            break;
        }
        if let Some(s) = cp_value_to_string(crate::array::js_array_get_f64(arr, i)) {
            out.push(s);
        }
        i += 1;
    }
    out
}

/// The option bag `value` names, or `undefined` when it names none: an
/// option is read only off a heap object (a plain object, an array, a
/// function), never off a primitive. Node's `execSync`/`exec` spread a string
/// option operand into an object of index keys, which names no option.
///
/// The operand arrives as the JS value codegen re-read from its rooted slot,
/// never as a stripped pointer: an inline string has no heap address, and
/// boxing a stripped one again as a pointer would name non-GC memory.
pub(crate) fn cp_options_value(value: f64) -> f64 {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_pointer()
        && crate::value::addr_class::is_above_handle_band(
            (value.to_bits() & crate::value::POINTER_MASK) as usize,
        )
    {
        value
    } else {
        cp_undefined()
    }
}

/// Normalize `spawn*`/`fork`'s optional `(args, options)` operands: when the
/// third argument is absent, a plain object in the second slot is the options
/// object, not an argv list.
pub(crate) fn cp_options_from_args(args: f64, opts: f64) -> f64 {
    let opts = cp_options_value(opts);
    if !JSValue::from_bits(opts.to_bits()).is_undefined() {
        return opts;
    }
    let args = cp_options_value(args);
    if cp_array_ptr(args).is_none() && cp_object_ptr(args).is_some() {
        args
    } else {
        cp_undefined()
    }
}

/// Coerce any JS value to an owned Rust string — string fast-path, else
/// `js_jsvalue_to_string`. Used for `env` values, which Node stringifies.
pub(crate) fn cp_coerce_string(value: f64) -> String {
    if let Some(s) = cp_value_to_string(value) {
        return s;
    }
    let p = crate::value::js_jsvalue_to_string(value);
    if p.is_null() {
        return String::new();
    }
    unsafe { cp_read_string_header(p as i64) }
}

#[inline]
pub(crate) fn cp_box_string_bytes(bytes: &[u8]) -> f64 {
    let p = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    crate::value::js_nanbox_string(p as i64)
}
