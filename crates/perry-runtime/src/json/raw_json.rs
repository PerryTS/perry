//! `JSON.rawJSON(text)` / `JSON.isRawJSON(value)` (#2900).
//!
//! `JSON.rawJSON(text)` validates `text` as a single JSON *scalar* (number,
//! string, `true`, `false`, or `null` — no surrounding whitespace, no object
//! or array) and returns a wrapper object that `JSON.stringify` emits
//! verbatim. The wrapper carries:
//!   - a `rawJSON` own property holding the original text (Node exposes this
//!     so `wrapper.rawJSON === text`), and
//!   - a reserved `class_id` (`RAW_JSON_CLASS_ID`) so detection survives GC
//!     moves without a pointer side-table.
//!
//! `JSON.isRawJSON(value)` returns `true` iff `value` is such a wrapper.
//!
//! The stringify traversal (`stringify_value` / `stringify_value_depth`)
//! checks `class_id == RAW_JSON_CLASS_ID` before the generic object path and
//! writes the stored text directly into the output buffer.

use crate::{JSValue, ObjectHeader, StringHeader, js_string_from_bytes};

/// Reserved class id stamped onto raw-JSON wrapper objects. Kept distinct
/// from every other reserved id used by `instanceof` / typeof so it can't be
/// confused with a real user class or built-in.
///
/// #7587: this was `0xFFFF_00A0`, which is [`JSX_NODE_CLASS_ID`]. Two
/// independently written constants landed on the same slot — the second such
/// collision found in a week, after #7576's `ITERATOR_HELPER_CLASS_ID` /
/// `STRING_ITERATOR_CLASS_ID` pair. That one was inert-looking too, right up
/// until it turned out to have killed the entire TC39 iterator-helpers surface.
///
/// This pair was not inert either. `value/to_string.rs` discriminates on
/// `class_id` **alone** — no second condition — and returns field 0 as the
/// object's string. A raw-JSON wrapper is allocated with one field and keeps
/// its text in field 0, so `String(JSON.rawJSON("123"))` took the **JSX** arm
/// and stringified through it. It returned a plausible answer purely because
/// both types happen to store their payload in the same slot; any change to
/// either layout would have turned that into garbage or a fault.
///
/// `scripts/check/class_id_collisions.py` now scans for this shape across every
/// family, so a third pair cannot be introduced silently. A hand-maintained
/// list could not — it only covers the constants somebody remembered to add.
///
/// [`JSX_NODE_CLASS_ID`]: crate::jsx::JSX_NODE_CLASS_ID
pub(crate) const RAW_JSON_CLASS_ID: u32 = 0xFFFF_00A1;

/// True if `text` is an acceptable argument to `JSON.rawJSON` per Node: a
/// single JSON scalar with no leading/trailing whitespace, and not an object
/// or array. Empty strings and bare identifiers (`NaN`, `undefined`) are
/// rejected.
fn is_valid_raw_json_text(text: &str) -> bool {
    // Node rejects any surrounding whitespace and empty input.
    if text.is_empty() || text != text.trim() {
        return false;
    }
    // Object / array literals are rejected — only scalars are allowed.
    let first = text.as_bytes()[0];
    if first == b'{' || first == b'[' {
        return false;
    }
    // A number is checked against the JSON grammar only: its magnitude is
    // irrelevant (V8 accepts `JSON.rawJSON("1e1000")`; serde rejects it as an
    // out-of-range f64).
    if first == b'-' || first.is_ascii_digit() {
        return is_json_number_text(text.as_bytes());
    }
    // Must be valid JSON that parses to a scalar.
    match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Object(_)) | Ok(serde_json::Value::Array(_)) => false,
        Ok(_) => true,
        Err(_) => false,
    }
}

/// JSON `number` production: `-? (0 | [1-9][0-9]*) (. [0-9]+)? ([eE] [+-]? [0-9]+)?`.
fn is_json_number_text(bytes: &[u8]) -> bool {
    let mut i = 0;
    if bytes.get(i) == Some(&b'-') {
        i += 1;
    }
    match bytes.get(i) {
        Some(b'0') => i += 1,
        Some(b'1'..=b'9') => {
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
        _ => return false,
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        let start = i;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        if i == start {
            return false;
        }
    }
    i == bytes.len()
}

#[cfg(test)]
mod raw_json_number_tests {
    use super::is_valid_raw_json_text;

    #[test]
    fn numbers_follow_the_grammar_not_the_f64_range() {
        for ok in [
            "0",
            "-0",
            "1e1000",
            "12345678901234567890",
            "1.5e-7",
            "-1E+2",
        ] {
            assert!(is_valid_raw_json_text(ok), "{ok}");
        }
        for bad in ["01", "1.", ".5", "1e", "-", "+1", "1 ", "NaN", "0x10"] {
            assert!(!is_valid_raw_json_text(bad), "{bad}");
        }
    }
}

/// If `value` is a raw-JSON wrapper, return its stored text bytes.
pub(crate) unsafe fn raw_json_text_bytes(ptr: *const u8) -> Option<&'static [u8]> {
    let obj = ptr as *const ObjectHeader;
    if obj.is_null() || crate::value::addr_class::is_handle_band(ptr as usize) {
        return None;
    }
    if (*obj).class_id != RAW_JSON_CLASS_ID {
        return None;
    }
    let key = raw_json_key();
    let val = crate::object::js_object_get_field_by_name_f64(obj, key);
    let bits = crate::value::flat_string_bits(val.to_bits());
    if crate::value::is_heap_string_bits(bits) {
        let str_ptr = (bits & crate::value::POINTER_MASK) as *const StringHeader;
        if str_ptr.is_null() {
            return None;
        }
        let len = (*str_ptr).byte_len as usize;
        let data = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        return Some(std::slice::from_raw_parts(data, len));
    }
    None
}

/// Whether the value at `ptr` is a raw-JSON wrapper object (used by stringify
/// and `js_json_is_raw_json`).
pub(crate) unsafe fn ptr_is_raw_json_wrapper(ptr: *const u8) -> bool {
    let obj = ptr as *const ObjectHeader;
    !obj.is_null()
        && !crate::value::addr_class::is_handle_band(ptr as usize)
        && (*obj).class_id == RAW_JSON_CLASS_ID
}

// #7211: same defect as the `typeof` string cache, found by grepping for the
// shape once that one was diagnosed — a thread-local holding a raw nursery
// `StringHeader*` with nothing registering it as a root. Allocated once,
// referenced by nothing else, so the first minor sweeps or evacuates it and
// every later `JSON.rawJSON(...)` writes its own property under a from-space
// key. Hoisted out of the function body so `scan_raw_json_key_root_mut` can
// reach it.
thread_local! {
    static RAW_JSON_KEY: std::cell::Cell<*mut StringHeader> =
        const { std::cell::Cell::new(std::ptr::null_mut()) };
}

/// GC mutable-root scanner for the cached `"rawJSON"` key (#7211). Marks it so
/// it is not swept and rewrites it so an evacuating minor cannot leave the cell
/// naming from-space.
pub fn scan_raw_json_key_root_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    RAW_JSON_KEY.with(|cell| {
        let mut ptr = cell.get() as *const StringHeader;
        if ptr.is_null() {
            return;
        }
        if visitor.visit_tagged_raw_const_ptr_slot(&mut ptr, crate::value::STRING_TAG) {
            cell.set(ptr as *mut StringHeader);
        }
    });
}

/// Populate the cache the way `js_json_raw_json` does, and hand back the
/// pointer it cached. Test-only.
#[cfg(test)]
pub(crate) fn raw_json_key_populate_for_test() -> *mut StringHeader {
    raw_json_key() as *mut StringHeader
}

/// Read the cell WITHOUT populating it. Test-only.
#[cfg(test)]
pub(crate) fn raw_json_key_peek_for_test() -> *mut StringHeader {
    RAW_JSON_KEY.with(|c| c.get())
}

/// Drop the cached key. Test-only, and the mirror of
/// `builtins::arithmetic::reset_typeof_string_cache_for_test` — a rooting test
/// has to start from an empty cache so the string it then allocates is its
/// own, in a known arena.
#[cfg(test)]
pub(crate) fn reset_raw_json_key_cache_for_test() {
    RAW_JSON_KEY.with(|c| c.set(std::ptr::null_mut()));
}

/// Cached `"rawJSON"` key string used for the wrapper's own property.
fn raw_json_key() -> *const StringHeader {
    RAW_JSON_KEY.with(|c| {
        let p = c.get();
        if !p.is_null() {
            return p as *const StringHeader;
        }
        let np = js_string_from_bytes(b"rawJSON".as_ptr(), 7);
        c.set(np);
        np as *const StringHeader
    })
}

/// `JSON.rawJSON(text)` — validate and wrap. Throws `SyntaxError` for invalid
/// input (non-scalar, surrounding whitespace, empty, etc.).
///
/// Returns a NaN-boxed pointer to the wrapper object.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_json_raw_json(text: f64) -> f64 {
    let bits = crate::value::flat_string_bits(text.to_bits());
    let s: String = {
        if crate::value::is_heap_string_bits(bits) {
            let str_ptr = (bits & crate::value::POINTER_MASK) as *const StringHeader;
            super::stringify_api::string_from_header(str_ptr).unwrap_or_default()
        } else if crate::value::is_short_string_bits(bits) {
            let jv = JSValue::from_bits(bits);
            let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
            let n = jv.short_string_to_buf(&mut scratch);
            String::from_utf8_lossy(&scratch[..n]).into_owned()
        } else {
            // Non-string argument: Node coerces via ToString. Fall back to the
            // runtime string-conversion so e.g. a number argument behaves like
            // its decimal text. (Most call sites pass a string literal.)
            let sp = crate::js_jsvalue_to_string(text);
            super::stringify_api::string_from_header(sp).unwrap_or_default()
        }
    };

    if !is_valid_raw_json_text(&s) {
        throw_raw_json_syntax_error();
    }

    // The text and key allocations can move the young wrapper: root it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(crate::object::js_object_alloc_null_proto(
        RAW_JSON_CLASS_ID,
        1,
    ));
    let text_str = scope.root_string_ptr(js_string_from_bytes(s.as_ptr(), s.len() as u32));
    let key = raw_json_key();
    obj.with_mut_ptr::<ObjectHeader, _>(|obj_ptr| {
        crate::object::js_object_set_field_by_name(
            obj_ptr,
            key,
            f64::from_bits(
                text_str
                    .with_const_ptr::<StringHeader, _>(|text_str_ptr| {
                        JSValue::string_ptr(text_str_ptr as *mut StringHeader)
                    })
                    .bits(),
            ),
        )
    });
    // ECMA-262 JSON.rawJSON step 6: SetIntegrityLevel(internalSlotsList, frozen).
    let wrapper = f64::from_bits(
        obj.with_mut_ptr::<ObjectHeader, _>(|obj_ptr| JSValue::object_ptr(obj_ptr as *mut u8))
            .bits(),
    );
    crate::object::js_object_freeze(wrapper);
    f64::from_bits(
        obj.with_mut_ptr::<ObjectHeader, _>(|obj_ptr| JSValue::object_ptr(obj_ptr as *mut u8))
            .bits(),
    )
}

/// `JSON.isRawJSON(value)` — returns a NaN-boxed boolean.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_json_is_raw_json(value: f64) -> f64 {
    let true_val = f64::from_bits(crate::value::TAG_TRUE);
    let false_val = f64::from_bits(crate::value::TAG_FALSE);
    let bits = value.to_bits();
    let tag = bits & 0xFFFF_0000_0000_0000;
    // Only POINTER_TAG heap objects can be wrappers.
    if tag != crate::value::POINTER_TAG {
        return false_val;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as *const u8;
    if crate::value::addr_class::is_handle_band(ptr as usize) {
        return false_val;
    }
    if ptr_is_raw_json_wrapper(ptr) {
        true_val
    } else {
        false_val
    }
}

#[cold]
fn throw_raw_json_syntax_error() -> ! {
    let msg = b"Invalid value for JSON.rawJSON";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::syntax_error(s))
}

// Keepalive anchors: these `#[unsafe(no_mangle)]` entry points are called only from
// generated `.o`; the auto-optimize whole-program bitcode rebuild would
// otherwise dead-strip them (see project_auto_optimize_keepalive_3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_RAW_JSON: unsafe extern "C" fn(f64) -> f64 = js_json_raw_json;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_IS_RAW_JSON: unsafe extern "C" fn(f64) -> f64 = js_json_is_raw_json;
