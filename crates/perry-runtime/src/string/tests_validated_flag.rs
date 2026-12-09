//! One encoding/count proof is shared by string producers and regex binding.
//! Unknown input is the negative control for every combining writer.
use super::*;

#[cfg(feature = "regex-engine")]
#[test]
fn checked_regex_binding_certifies_a_legacy_headers_surrogate_metadata() {
    let bytes = [0xed, 0xa0, 0x80];
    // Negative control: a producer supplied the exact length but no encoding
    // or surrogate proof. Regex's checked binding can establish both together.
    let s = js_string_from_bytes_known_utf16(bytes.as_ptr(), 3, 1, 0);
    assert!(!carries(s));
    let bound = perex::binding::BoundSubject::new(&bytes[..]).unwrap();
    assert_eq!(bound.with_view(|view| view.len_utf16()).unwrap(), 1);
    unsafe {
        mark_wtf8_validated(s);
    }
    assert!(carries(s));
    assert!(unsafe { header_str_checked(s) }.is_none());
    assert_ne!(unsafe { (*s).flags } & STRING_FLAG_HAS_LONE_SURROGATES, 0);
}

fn heap(text: &str) -> *mut StringHeader {
    js_string_from_str(text)
}

fn carries(s: *const StringHeader) -> bool {
    unsafe { (*s).flags & STRING_FLAG_WTF8_VALIDATED != 0 }
}

#[test]
fn exact_string_transformations_preserve_encoding_and_count_proof() {
    let v = heap("abcdef");
    let w = heap("xyz");
    assert!(carries(v) && carries(w));
    for result in [
        js_string_slice(v, 1, 4),
        js_string_substring(v, 0, 2),
        js_string_concat(v, w),
        js_string_repeat(v, 3.0),
        crate::string::js_string_to_upper_case(v),
    ] {
        assert!(carries(result));
        let bytes =
            unsafe { slice::from_raw_parts(string_data(result), (*result).byte_len as usize) };
        #[cfg(feature = "regex-engine")]
        {
            let validated = perex::binding::BoundSubject::new(bytes).unwrap();
            let counted = perex::binding::BoundSubject::new_counted(bytes, unsafe {
                (*result).utf16_len as usize
            })
            .unwrap();
            assert_eq!(
                validated.with_view(|v| v.len_utf16()).unwrap(),
                counted.with_view(|v| v.len_utf16()).unwrap()
            );
        }
        #[cfg(not(feature = "regex-engine"))]
        assert_eq!(
            std::str::from_utf8(bytes).unwrap().encode_utf16().count(),
            unsafe { (*result).utf16_len as usize }
        );
    }
}

#[test]
fn append_and_append_chain_recompute_the_proof_for_the_written_payload() {
    for known in [false, true] {
        let dest = js_string_from_bytes_with_capacity(b"ab".as_ptr(), 2, 64);
        let piece = if known {
            heap("cd")
        } else {
            js_string_from_bytes([0xc3].as_ptr(), 1)
        };
        unsafe {
            (*dest).refcount = 1;
        }
        let appended = js_string_append(dest, piece);
        assert_eq!(appended, dest, "the test needs the in-place path");
        assert_eq!(carries(appended), known);

        let dest = js_string_from_bytes_with_capacity(b"ab".as_ptr(), 2, 64);
        unsafe {
            (*dest).refcount = 1;
        }
        let parts = [
            crate::value::js_nanbox_string(dest as i64),
            crate::value::js_nanbox_string(piece as i64),
            crate::value::js_nanbox_string(heap("ef") as i64),
        ];
        let chained = js_string_append_chain(parts.as_ptr(), 3);
        assert_eq!(chained, dest, "the test needs the in-place chain path");
        assert_eq!(carries(chained), known);
    }
}

/// The string (not array) element `index` of `arr`, as a heap header.
fn element(arr: *const crate::array::ArrayHeader, index: u32) -> *const StringHeader {
    let value =
        crate::value::JSValue::from_bits(crate::array::js_array_get_f64(arr, index).to_bits());
    assert!(value.is_string(), "the test needs a heap string element");
    value.as_string_ptr()
}

const LONG: &str = "abcdefghijklmnopqrstuvwxyz0123456789";

#[test]
fn trim_and_split_parts_carry_the_source_proof() {
    let padded = heap(&format!("  {LONG}\t"));
    assert!(carries(js_string_trim(padded)));
    assert!(carries(js_string_trim_start(padded)));
    assert!(carries(js_string_trim_end(padded)));
    let wide = heap(&format!(" {LONG}\u{e9}\u{3000}"));
    let trimmed = js_string_trim(wide);
    assert!(carries(trimmed));
    assert_eq!(unsafe { (*trimmed).utf16_len }, LONG.len() as u32 + 1);

    let comma = heap(",");
    let e_acute = heap("\u{e9}");
    for (source, delimiter) in [
        (format!("{LONG},{LONG},x"), comma),
        (format!("{LONG}\u{e9},\u{1F600}{LONG}"), comma),
        (format!("{LONG}\u{e9}{LONG}"), e_acute),
    ] {
        let s = heap(&source);
        let parts = js_string_split(s, delimiter);
        assert!(carries(element(parts, 0)), "{source}");
        assert!(carries(element(parts, 1)), "{source}");
        let part = crate::value::JSValue::from_bits(
            super::split::js_string_split_part_value(s, delimiter, 0).to_bits(),
        );
        assert!(carries(part.as_string_ptr()), "{source}");
        // A join of proven parts is proven: the charCodeAt walk stays O(1) per read.
        let joined = crate::array::js_array_join(parts, comma);
        assert!(carries(joined), "{source}");
    }

    // Negative controls: an unproven source, or a delimiter that is not
    // well-formed UTF-8 (it could cut a code point), yields no proof.
    let mut raw = LONG.as_bytes().to_vec();
    raw.push(0xc3);
    raw.extend_from_slice(b",");
    raw.extend_from_slice(LONG.as_bytes());
    let unproven = js_string_from_bytes(raw.as_ptr(), raw.len() as u32);
    assert!(!carries(unproven));
    assert!(!carries(element(js_string_split(unproven, comma), 1)));
    let source = heap(&format!("{LONG}\u{e9}{LONG}\u{e9}{LONG}"));
    let continuation = js_string_from_bytes([0xa9].as_ptr(), 1);
    assert!(!carries(continuation));
    let parts = js_string_split(source, continuation);
    assert!(!carries(element(parts, 0)));
}

#[cfg(feature = "regex-engine")]
#[test]
fn regex_capture_and_split_pieces_carry_the_proof() {
    use crate::regex::{js_regexp_exec, js_regexp_new, js_string_split_regex_n};
    let empty = heap("");
    // ASCII subject: the one-copy span path.
    let ascii = heap(&format!("x;{LONG};{LONG}"));
    let semicolon = js_regexp_new(heap(";"), empty);
    let parts = js_string_split_regex_n(ascii, semicolon, -1);
    assert!(carries(element(parts, 1)));
    let any = js_regexp_new(heap("a.*"), empty);
    let found = js_regexp_exec(any, ascii);
    assert!(carries(element(found, 0)));
    // Non-ASCII subject: the unit encoder path, including an astral pair.
    let wide = heap(&format!("x;{LONG}\u{e9}\u{1F600};{LONG}"));
    let parts = js_string_split_regex_n(wide, semicolon, -1);
    let piece = element(parts, 1);
    assert!(carries(piece));
    assert_eq!(
        unsafe { (*piece).flags } & STRING_FLAG_HAS_LONE_SURROGATES,
        0
    );
    let found = js_regexp_exec(any, wide);
    assert!(carries(element(found, 0)));
}

#[cfg(feature = "regex-engine")]
#[test]
fn literal_byte_pieces_earn_the_proof_their_bytes_have() {
    use crate::regex::perex_literal_bytes::copy_bytes;
    let scope = crate::gc::RuntimeHandleScope::new();
    let mut raw = LONG.as_bytes().to_vec();
    raw.extend_from_slice("\u{e9}".as_bytes());
    let good = raw.len();
    raw.push(0x80);
    raw.extend_from_slice(LONG.as_bytes());
    let input = scope.root_string_ptr(js_string_from_bytes(raw.as_ptr(), raw.len() as u32));
    let mut budget = perex::Budget::new(1_000_000);
    let well_formed = copy_bytes(&input, 0, good, &mut budget, 64, &mut || Ok(())).unwrap();
    assert!(carries(well_formed));
    assert_eq!(unsafe { (*well_formed).utf16_len }, LONG.len() as u32 + 1);
    let malformed = copy_bytes(&input, 0, good + 1, &mut budget, 64, &mut || Ok(())).unwrap();
    assert!(!carries(malformed));
}
