//! An empty ordinary object needs only its final allocation. Validate the
//! complete input before entering the allocator, so no source borrow or
//! intermediate managed value needs to survive collection.

use crate::codegen_abi::LayoutWord;
use crate::JSValue;

crate::perry_thread_local! {
    #[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__perry_json"))]
    static EMPTY_JSON_SHAPE_ID: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(crate) fn cached_shape_id() -> LayoutWord {
    LayoutWord(EMPTY_JSON_SHAPE_ID.with(std::cell::Cell::get))
}

#[inline(always)]
fn whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

#[inline(always)]
pub(super) fn is_empty_object(bytes: &[u8]) -> bool {
    if bytes == b"{}" {
        return true;
    }
    // Reject nonempty containers before a whitespace walk or an outlined call.
    // The padded form can start with whitespace, or with '{' followed by
    // whitespace / '}'. Every other input stays on the general parser.
    if bytes.len() < 3
        || !(whitespace(bytes[0])
            || (bytes[0] == b'{' && (whitespace(bytes[1]) || bytes[1] == b'}')))
    {
        return false;
    }
    padded_empty_object(bytes)
}

#[inline(never)]
fn padded_empty_object(mut bytes: &[u8]) -> bool {
    while bytes.first().copied().is_some_and(whitespace) {
        bytes = &bytes[1..];
    }
    let Some(mut bytes) = bytes.strip_prefix(b"{") else {
        return false;
    };
    while bytes.first().copied().is_some_and(whitespace) {
        bytes = &bytes[1..];
    }
    let Some(bytes) = bytes.strip_prefix(b"}") else {
        return false;
    };
    bytes.iter().copied().all(whitespace)
}

/// Call only after the entire input has been validated and is no longer used.
/// The ordinary allocator services its own trigger before publishing the new
/// object. Pressure scheduling below cannot collect.
// Keep the allocator's register frame off scalar and nonempty-object dispatch.
// All three callers can transfer control here after validation is complete.
#[inline(never)]
pub(super) unsafe fn allocate_empty_object() -> JSValue {
    crate::gc::gc_collect_pending_suppressed_parse();
    let shape_id = EMPTY_JSON_SHAPE_ID.with(std::cell::Cell::get);
    // Charter step 3: born marked plain-ordinary, so the cached id below is
    // the `Ordinary` one and every later birth stamps it directly.
    let object = if shape_id != 0 {
        crate::object::try_empty_json_object_preinstalled(LayoutWord(shape_id))
            .unwrap_or_else(|| crate::object::object_alloc_plain(0))
    } else {
        let object = crate::object::object_alloc_plain(0);
        let shape_id = crate::object::shapes::object_shape_stamp(object);
        debug_assert_ne!(shape_id, LayoutWord(0));
        EMPTY_JSON_SHAPE_ID.with(|cached| cached.set(shape_id.0));
        crate::object::shape_carriers::note_shape_id(shape_id);
        object
    };
    crate::object::shapes::store_kind::check_store_facts(object);
    super::parse_scalar::clear_oversized_key_cache();
    crate::gc::gc_schedule_tiny_parse_boundary_collection_if_pressure();
    JSValue::object_ptr(object as *mut u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_empty_object_recognizer_consumes_only_complete_json_grammar() {
        for prefix in ["", " ", "\t", "\r", "\n", " \t\r\n"] {
            for inside in ["", " ", "\t", "\r", "\n", " \t\r\n"] {
                for suffix in ["", " ", "\t", "\r", "\n", " \t\r\n"] {
                    let text = format!("{prefix}{{{inside}}}{suffix}");
                    assert!(is_empty_object(text.as_bytes()), "{text:?}");
                }
            }
        }
        for byte in 0..=255u8 {
            for input in [[byte, b'{', b'}'], [b'{', byte, b'}'], [b'{', b'}', byte]] {
                assert_eq!(is_empty_object(&input), whitespace(byte), "{input:?}");
            }
        }
        for text in [
            "",
            "{",
            "}",
            "{ }x",
            "{}{}",
            "{{}}",
            "{,}",
            "[]",
            "null",
            "{\"a\":1}",
            "{\u{a0}}",
            "{}\u{feff}",
        ] {
            assert!(!is_empty_object(text.as_bytes()), "{text:?}");
        }
        let padded = format!(
            "{}{{{}}}{}",
            " ".repeat(100_000),
            "\t".repeat(100_000),
            "\n".repeat(100_000)
        );
        assert!(is_empty_object(padded.as_bytes()));
        assert!(!is_empty_object(format!("{padded}x").as_bytes()));
    }
}
