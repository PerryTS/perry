//! `util.toUSVString(value)` (#2514) — coerce `value` to a string, then replace
//! each lone surrogate code unit with the Unicode replacement character U+FFFD.
//!
//! This is `ToString(value)` followed by the same lone-surrogate scrubbing that
//! `String.prototype.toWellFormed` performs: Perry stores lone surrogates
//! (U+D800..U+DFFF) as 3-byte WTF-8 sequences, and `js_string_to_well_formed`
//! replaces each *whole* sequence with one U+FFFD (a byte-wise `from_utf8_lossy`
//! would instead emit three). Unlike `stripVTControlCharacters`, `toUSVString`
//! coerces rather than throwing on non-string input (`toUSVString(123) === "123"`).

/// The text of a string's `bytes` for an output that is UTF-8: each lone
/// surrogate is one U+FFFD.
pub(crate) fn printable_text(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.into();
    }
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let (advance, _, code) = crate::string::wtf8_step(bytes, i);
        out.push(char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER));
        i += advance.max(1);
    }
    out.into()
}

/// `util.toUSVString(value)` → string with lone surrogates replaced by U+FFFD.
#[unsafe(no_mangle)]
pub extern "C" fn js_util_to_usv_string(value: f64) -> f64 {
    // ToString(value): reuse the runtime's canonical coercion (-> *mut StringHeader).
    let str_ptr = crate::value::js_jsvalue_to_string(value);
    // Replace each lone surrogate with a single U+FFFD (WTF-8-aware).
    let well_formed = crate::string::js_string_to_well_formed(str_ptr);
    f64::from_bits(crate::value::JSValue::string_ptr(well_formed).bits())
}

#[cfg(test)]
mod tests {
    use super::printable_text;

    #[test]
    fn a_lone_surrogate_prints_as_one_replacement() {
        assert_eq!(printable_text(b"\xED\xA0\x80a"), "\u{FFFD}a");
        assert_eq!(printable_text(b"x\xED\xB0\x80"), "x\u{FFFD}");
        assert_eq!(printable_text("é\u{1F600}".as_bytes()), "é\u{1F600}");
    }
}
