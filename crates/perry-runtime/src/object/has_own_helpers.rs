//! Helpers for `Object.hasOwn` ToObject and primitive own-key handling.

/// #3655: is `key` an OWN property of the function/closure at `ptr`?
///
/// Every function carries built-in own data properties `name` and `length`
/// (`{ writable:false, enumerable:false, configurable:true }`); constructors
/// also carry `prototype`. These are synthesized from the name/arity
/// registries rather than stored as object fields, so the generic
/// `own_key_present` (which reads `ObjectHeader.keys_array`) can't see them —
/// and reading that offset off a closure is out-of-bounds. User-attached
/// props (`fn.x = 1`) live in the closure dynamic-prop side table. A `delete`d
/// slot (`closure_is_key_deleted`) is no longer own. Mirrors the value-read
/// closure arm in `field_get_set.rs`.
pub(crate) fn closure_own_key_present(ptr: usize, key: &str) -> bool {
    use crate::object::runtime_layouts::atom_hash;
    use crate::object::runtime_layouts::{BP_ATOM_LENGTH, BP_ATOM_NAME, BP_ATOM_PROTOTYPE};
    let (atom, hash) = match key {
        "length" => (BP_ATOM_LENGTH.string as usize, atom_hash(b"length")),
        "name" => (BP_ATOM_NAME.string as usize, atom_hash(b"name")),
        "prototype" => (BP_ATOM_PROTOTYPE.string as usize, atom_hash(b"prototype")),
        // User props are real own dynamic props in the side table.
        _ => {
            return !crate::closure::closure_is_key_deleted(ptr, key)
                && (super::get_accessor_descriptor(ptr, key).is_some()
                    || crate::closure::closure_has_own_dynamic_prop(ptr, key));
        }
    };
    if ptr != 0 && crate::closure::is_closure_ptr(ptr) {
        // SAFETY: `ptr` is a live closure cell (checked above).
        unsafe {
            // A bag-less plain function answers from its family record: it
            // has no delete, accessor or redefinition (each gives it a bag).
            if let Some(present) = crate::object::layout_probe::bagless_family_has_own(
                ptr as *const crate::closure::ClosureHeader,
                atom as u64 | crate::value::STRING_TAG,
                hash,
            ) {
                return present;
            }
            if crate::closure::props::state_is_deleted(ptr, key) {
                return false;
            }
        }
    }
    if super::get_accessor_descriptor(ptr, key).is_some() {
        return true;
    }
    // `name` and `length` are always-present built-in function slots. A
    // constructor-capable function's `.prototype` is an own property from
    // birth even though Perry materializes the object lazily: predicate
    // only, materializing here would lock the slot's attributes ahead of a
    // later `defineProperty(fn, "prototype", …)`.
    hash != atom_hash(b"prototype")
        || crate::closure::closure_has_own_dynamic_prop(ptr, key)
        || super::class_registry::function_would_have_own_prototype(
            crate::value::js_nanbox_pointer(ptr as i64),
        )
}

/// A bag-less plain function's `length`, `name` or `prototype`: present iff
/// its family record lists it (a bag-less function has no delete, accessor
/// or redefinition: each of those gives it a bag). `None` for any other key
/// or closure (the general check answers).
pub(crate) fn family_key_present(ptr: usize, key: &str) -> Option<bool> {
    use crate::object::runtime_layouts::atom_hash;
    use crate::object::runtime_layouts::{BP_ATOM_LENGTH, BP_ATOM_NAME, BP_ATOM_PROTOTYPE};
    let (atom, hash) = match key {
        "length" => (BP_ATOM_LENGTH.string as usize, atom_hash(b"length")),
        "name" => (BP_ATOM_NAME.string as usize, atom_hash(b"name")),
        "prototype" => (BP_ATOM_PROTOTYPE.string as usize, atom_hash(b"prototype")),
        _ => return None,
    };
    if ptr == 0 || !crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    // SAFETY: `ptr` is a live closure cell (checked above).
    unsafe {
        crate::object::layout_probe::bagless_family_has_own(
            ptr as *const crate::closure::ClosureHeader,
            atom as u64 | crate::value::STRING_TAG,
            hash,
        )
    }
}

/// `RequireObjectCoercible(value)` for object destructuring binding/assignment
/// (`let {a} = src`, `method({a}) {}`). Throws a TypeError when `value` is
/// `null` or `undefined` (so even an empty pattern `{}` rejects nullish input),
/// otherwise returns the value unchanged. Property reads happen afterward via
/// the ordinary `[[Get]]` path, which boxes primitives as needed.
#[unsafe(no_mangle)]
pub extern "C" fn js_require_object_coercible(value: f64) -> f64 {
    let bits = value.to_bits();
    if bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        throw_to_object_nullish_type_error();
    }
    value
}

/// [`js_require_object_coercible`] for a destructuring pattern. `text` is a
/// static NUL-terminated string that words the TypeError
/// (`perry_hir::destructuring::source_text`); a source that is not nullish
/// never reads it.
#[unsafe(no_mangle)]
pub extern "C" fn js_require_object_coercible_at(value: f64, text: *const std::ffi::c_char) -> f64 {
    let bits = value.to_bits();
    if bits == crate::value::TAG_UNDEFINED || bits == crate::value::TAG_NULL {
        // SAFETY: the compiler passes the address of a string constant.
        let text = unsafe { std::ffi::CStr::from_ptr(text) };
        throw_nullish_pattern_source(bits == crate::value::TAG_NULL, text);
    }
    value
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn throw_nullish_pattern_source(null: bool, text: &std::ffi::CStr) -> ! {
    let message = nullish_pattern_source_message(null, &text.to_string_lossy());
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    drop(message); // the throw skips it
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// Undoes `escape` of `perry_hir::destructuring::source_text`.
fn unescape(text: &str) -> String {
    let mut chars = text.chars();
    let mut out = String::new();
    while let Some(c) = chars.next() {
        if c != '\x02' {
            out.push(c);
        } else if let Some(code) = chars.next() {
            out.push(char::from(code as u8 - b'0'));
        }
    }
    out
}

fn nullish_pattern_source_message(null: bool, text: &str) -> String {
    let value = if null { "null" } else { "undefined" };
    let Some((property, source)) = text.split_once('\x01') else {
        let read = format!("Cannot read properties of {value}");
        return if text.is_empty() {
            read
        } else {
            format!("{read} (reading '{}')", unescape(text))
        };
    };
    let source = match (source, null) {
        ("", true) => "object null",
        ("", false) => "undefined",
        _ => &unescape(source),
    };
    if property.is_empty() {
        format!("Cannot destructure '{source}' as it is {value}.")
    } else {
        let property = unescape(property);
        format!("Cannot destructure property '{property}' of '{source}' as it is {value}.")
    }
}

pub(crate) fn throw_to_object_nullish_type_error() -> ! {
    let message = "Cannot convert undefined or null to object";
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

/// #3655: borrow a `StringHeader` key as `&str` (UTF-8 validated). Public
/// sibling of the private `string_header_as_str` for the closure-key callers
/// in `object_ops.rs` / `descriptors.rs`.
pub(crate) unsafe fn str_from_string_header<'a>(
    key: *const crate::StringHeader,
) -> Option<&'a str> {
    string_header_as_str(key)
}

unsafe fn string_header_as_str<'a>(key: *const crate::StringHeader) -> Option<&'a str> {
    if key.is_null() {
        return None;
    }
    crate::string::header_str_checked(key)
}

pub(super) unsafe fn string_primitive_own_key_present(
    value: f64,
    key: *const crate::StringHeader,
) -> bool {
    let Some(key_name) = string_header_as_str(key) else {
        return false;
    };
    if key_name == "length" {
        return true;
    }
    let Some(index) = super::canonical_array_index(key_name) else {
        return false;
    };
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    let Some((ptr, blen)) = crate::string::str_bytes_from_jsvalue(value, &mut scratch) else {
        return false;
    };
    if ptr.is_null() {
        return false;
    }
    index < crate::string::compute_utf16_len(ptr, blen)
}

pub(super) unsafe fn array_own_key_present(
    arr: *const crate::array::ArrayHeader,
    key: *const crate::StringHeader,
) -> bool {
    // Issue #233: resolve a grow forwarding pointer so `arr.hasOwnProperty(i)` /
    // `getOwnPropertyDescriptor` stay correct after `arr.length = N` reallocated
    // the buffer (the `in` path already does this; the named-method paths reach
    // here with the stale pre-grow pointer otherwise).
    let arr = crate::array::clean_arr_ptr(arr);
    let Some(key_name) = string_header_as_str(key) else {
        return false;
    };
    if key_name == "length" {
        return true;
    }
    if super::get_accessor_descriptor(arr as usize, key_name).is_some() {
        return true;
    }
    if crate::array::array_named_property_has(arr, key) {
        return true;
    }
    let Some(index) = super::canonical_array_index(key_name) else {
        return false;
    };
    let length = (*arr).length;
    if index >= length {
        return false;
    }
    if index >= (*arr).capacity {
        return false;
    }
    let elements =
        crate::array::array_elements_ptr(arr as *const crate::array::ArrayHeader) as *const u64;
    std::ptr::read(elements.add(index as usize)) != crate::value::TAG_HOLE
}

pub(super) unsafe fn buffer_own_key_present(
    buf: *const crate::buffer::BufferHeader,
    key: *const crate::StringHeader,
) -> bool {
    let Some(key_name) = string_header_as_str(key) else {
        return false;
    };
    // #8149: an `ArrayBuffer` / `SharedArrayBuffer` / `DataView` is a registered
    // buffer with NO integer-indexed own properties, so
    // `Object.prototype.hasOwnProperty.call(dv, "0")` is `false` in node. Asked
    // ABOVE the bounds test, which answers `true` for every in-range index. An
    // index STORE does create an ordinary own property, so consult the expando
    // table rather than answering a flat `false`.
    if crate::buffer::is_non_indexed_buffer_view(buf as usize) {
        return crate::buffer::buffer_has_own_prop(buf as usize, key_name);
    }
    if crate::buffer::buffer_has_own_prop(buf as usize, key_name) {
        return true;
    }
    let Some(index) = super::canonical_array_index(key_name) else {
        return false;
    };
    (index as usize) < crate::buffer::store::length(buf as usize)
}

#[cfg(test)]
mod nullish_pattern_source_tests {
    use super::nullish_pattern_source_message as message;

    #[test]
    fn words_the_type_error_as_v8() {
        assert_eq!(
            message(true, "n\x01obj.x"),
            "Cannot destructure property 'n' of 'obj.x' as it is null."
        );
        assert_eq!(
            message(false, "\x01obj"),
            "Cannot destructure 'obj' as it is undefined."
        );
        assert_eq!(
            message(true, "n\x01"),
            "Cannot destructure property 'n' of 'object null' as it is null."
        );
        assert_eq!(
            message(false, "\x01"),
            "Cannot destructure 'undefined' as it is undefined."
        );
        assert_eq!(
            message(true, "n"),
            "Cannot read properties of null (reading 'n')"
        );
        assert_eq!(message(false, ""), "Cannot read properties of undefined");
        assert_eq!(
            message(true, "\x02\x01null"),
            "Cannot destructure property '' of 'null' as it is null."
        );
        assert_eq!(
            message(true, "\x02"),
            "Cannot read properties of null (reading '')"
        );
        assert_eq!(
            message(true, "a\x020\x021\x022b\x01o"),
            "Cannot destructure property 'a\0\x01\x02b' of 'o' as it is null."
        );
    }
}
