//! Annex B §B.2.2 — `String.prototype` HTML wrapper methods.
//!
//! These legacy, web-compat methods wrap the receiver string in an HTML tag.
//! Per the `CreateHTML` abstract operation (§B.2.2.1) the receiver is
//! `ToString(this)` (the *body*, never escaped) and the optional attribute
//! value is `ToString(value)` with every `"` replaced by `&quot;`.
//!
//! The caller (codegen fast path or the `js_native_call_method` string tower)
//! supplies the already-coerced attribute-value `StringHeader`; a null value
//! is treated as the empty string.

use super::*;

/// `CreateHTML(string, tag, attribute, value)` (ECMA-262 Annex B §B.2.2.1).
/// `attr == ""` means no attribute (`big`/`bold`/…); otherwise the attribute
/// is emitted as `attr="<escaped value>"`.
fn create_html(
    s: *const StringHeader,
    tag: &str,
    attr: &str,
    value: *const StringHeader,
) -> *mut StringHeader {
    // Bytes, not `&str`: a lone surrogate in either string is WTF-8 and is
    // copied through unchanged.
    let body: &[u8] = if is_valid_string_ptr(s) {
        string_as_bytes(s)
    } else {
        b""
    };
    let mut out = Vec::with_capacity(body.len() + tag.len() * 2 + attr.len() + 8);
    out.push(b'<');
    out.extend_from_slice(tag.as_bytes());
    if !attr.is_empty() {
        let v: &[u8] = if is_valid_string_ptr(value) {
            string_as_bytes(value)
        } else {
            b""
        };
        out.push(b' ');
        out.extend_from_slice(attr.as_bytes());
        out.extend_from_slice(b"=\"");
        // Only `"` is escaped (to `&quot;`); `<`, `>`, `&` pass through, per spec.
        for &byte in v {
            if byte == b'"' {
                out.extend_from_slice(b"&quot;");
            } else {
                out.push(byte);
            }
        }
        out.push(b'"');
    }
    out.push(b'>');
    out.extend_from_slice(body);
    out.extend_from_slice(b"</");
    out.extend_from_slice(tag.as_bytes());
    out.push(b'>');
    js_string_from_bytes(out.as_ptr(), out.len() as u32)
}

macro_rules! html_noarg {
    ($name:ident, $tag:literal) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(s: *const StringHeader) -> *mut StringHeader {
            create_html(s, $tag, "", ptr::null())
        }
    };
}

macro_rules! html_attr {
    ($name:ident, $tag:literal, $attr:literal) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $name(
            s: *const StringHeader,
            value: *const StringHeader,
        ) -> *mut StringHeader {
            create_html(s, $tag, $attr, value)
        }
    };
}

html_noarg!(js_string_big, "big");
html_noarg!(js_string_blink, "blink");
html_noarg!(js_string_bold, "b");
html_noarg!(js_string_fixed, "tt");
html_noarg!(js_string_italics, "i");
html_noarg!(js_string_small, "small");
html_noarg!(js_string_strike, "strike");
html_noarg!(js_string_sub, "sub");
html_noarg!(js_string_sup, "sup");

html_attr!(js_string_anchor, "a", "name");
html_attr!(js_string_link, "a", "href");
html_attr!(js_string_fontcolor, "font", "color");
html_attr!(js_string_fontsize, "font", "size");
