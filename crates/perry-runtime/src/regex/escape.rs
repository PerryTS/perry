//! `RegExp.escape(str)` (ECMAScript `EncodeForRegExpEscape`) and its helpers.
//!
//! Split out of `regex.rs` to keep that file under the 2000-line size gate.

use super::js_string_from_str;
use crate::string::StringHeader;
use crate::value::js_nanbox_string;

/// ECMAScript `WhiteSpace` set: TAB/VT/FF/SP, NBSP, ZWNBSP, and all
/// Unicode `Space_Separator` (Zs) code points. (TAB/VT/FF are handled by
/// the named control-escape table first; included here for completeness.)
fn regexp_escape_is_whitespace(cp: u32) -> bool {
    matches!(
        cp,
        0x0009 // TAB
            | 0x000B // VT
            | 0x000C // FF
            | 0x0020 // SP
            | 0x00A0 // NBSP
            | 0xFEFF // ZWNBSP
            // Unicode Space_Separator (Zs):
            | 0x1680
            | 0x2000..=0x200A | 0x202F | 0x205F | 0x3000
    )
}

/// ECMAScript `LineTerminator` set: LF, CR, LS (U+2028), PS (U+2029).
fn regexp_escape_is_line_terminator(cp: u32) -> bool {
    matches!(cp, 0x000A | 0x000D | 0x2028 | 0x2029)
}

/// `EncodeForRegExpEscape` unicode-escape emitter: `\xHH` for ≤ 0xFF,
/// `\uHHHH` otherwise (callers only pass BMP code units here).
fn regexp_escape_unicode(out: &mut String, unit: u16) {
    if unit <= 0xFF {
        out.push_str(&format!("\\x{:02x}", unit));
    } else {
        out.push_str(&format!("\\u{:04x}", unit));
    }
}

/// `RegExp.escape(str)` — escape `str` so it can be embedded literally in a
/// regular expression pattern without changing match semantics. Walks the
/// string's code points (`StringToCodePoints`) straight off its WTF-8 bytes:
/// a surrogate pair is one code point, and a lone surrogate is its own code
/// point, escaped as `\uXXXX` (`EncodeForRegExpEscape` step 5). The argument
/// MUST be a string (TypeError otherwise). Returns a NaN-boxed string.
#[unsafe(no_mangle)]
pub extern "C" fn js_regexp_escape(input: f64) -> f64 {
    let jsv = crate::value::JSValue::from_bits(input.to_bits());
    if !jsv.is_any_string() {
        let msg = js_string_from_str("input argument must be a string");
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }

    let str_ptr = crate::value::js_get_string_pointer_unified(input) as *const StringHeader;
    // Nothing allocates on the heap until the result below, so the borrowed
    // payload stays valid for the whole walk.
    let bytes = if str_ptr.is_null() {
        &[][..]
    } else {
        unsafe {
            std::slice::from_raw_parts(
                crate::string::string_data(str_ptr),
                (*str_ptr).byte_len as usize,
            )
        }
    };
    let mut out = String::with_capacity(bytes.len() * 2);
    let mut i = 0;
    while i < bytes.len() {
        let (advance, _, mut cp) = crate::string::wtf8_step(bytes, i);
        i = (i + advance).min(bytes.len());
        // Two 3-byte surrogate sequences that form a pair are one code point.
        if (0xD800..=0xDBFF).contains(&cp) && i < bytes.len() {
            let (next_advance, _, next) = crate::string::wtf8_step(bytes, i);
            if (0xDC00..=0xDFFF).contains(&next) {
                cp = 0x10000 + ((cp - 0xD800) << 10) + (next - 0xDC00);
                i = (i + next_advance).min(bytes.len());
            }
        }
        // A leading ASCII letter or digit is escaped so it cannot extend a
        // preceding escape when concatenated (`\c`, `\1`, ...).
        if out.is_empty() && char::from_u32(cp).is_some_and(|c| c.is_ascii_alphanumeric()) {
            regexp_escape_unicode(&mut out, cp as u16);
            continue;
        }
        encode_for_regexp_escape(&mut out, cp);
    }

    let result = js_string_from_str(&out);
    js_nanbox_string(result as i64)
}

/// `EncodeForRegExpEscape(c)` for one code point.
fn encode_for_regexp_escape(out: &mut String, cp: u32) {
    let Some(c) = char::from_u32(cp) else {
        // A lone surrogate: not a scalar value, always `\uXXXX`.
        regexp_escape_unicode(out, cp as u16);
        return;
    };
    match c {
        // Syntax characters and `/` → backslash escape.
        '^' | '$' | '\\' | '.' | '*' | '+' | '?' | '(' | ')' | '[' | ']' | '{' | '}' | '|'
        | '/' => {
            out.push('\\');
            out.push(c);
        }
        // Named control escapes.
        '\t' => out.push_str("\\t"),
        '\n' => out.push_str("\\n"),
        '\u{000B}' => out.push_str("\\v"),
        '\u{000C}' => out.push_str("\\f"),
        '\r' => out.push_str("\\r"),
        ',' | '-' | '=' | '<' | '>' | '#' | '&' | '!' | '%' | ':' | ';' | '@' | '~' | '\''
        | '`' | '"' => regexp_escape_unicode(out, cp as u16),
        // WhiteSpace and LineTerminator are all BMP code points.
        _ if regexp_escape_is_whitespace(cp) || regexp_escape_is_line_terminator(cp) => {
            regexp_escape_unicode(out, cp as u16)
        }
        _ => out.push(c),
    }
}

/// Keepalive anchor: `js_regexp_escape` is only called from codegen-emitted
/// `.o`, so the auto-optimize whole-program LLVM rebuild would dead-strip it
/// without this `#[used]` reference (see #3320).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_REGEXP_ESCAPE: extern "C" fn(f64) -> f64 = js_regexp_escape;

/// ECMA-262 22.2.6.10 EscapeRegExpPattern for a valid UTF-8 pattern.
#[cfg(not(feature = "regex-engine"))]
fn escape_regexp_source_utf8(pattern: &str) -> String {
    if pattern.is_empty() {
        return "(?:)".to_string();
    }
    let mut out = String::with_capacity(pattern.len() + 2);
    let mut in_class = false;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                out.push('\\');
                if let Some(&next) = chars.peek() {
                    out.push(next);
                    chars.next();
                }
            }
            '[' if !in_class => {
                in_class = true;
                out.push('[');
            }
            ']' if in_class => {
                in_class = false;
                out.push(']');
            }
            '/' if !in_class => out.push_str("\\/"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            _ => out.push(c),
        }
    }
    out
}

/// ECMA-262 22.2.6.10 EscapeRegExpPattern: produce WTF-8 bytes that, placed
/// between two `/` characters, parse as the same pattern. JavaScript strings
/// may contain lone UTF-16 surrogates, represented by Perry as WTF-8; those
/// bytes must round-trip rather than pass through Rust's `str::chars()`.
#[cfg(not(feature = "regex-engine"))]
pub(super) fn escape_regexp_source(pattern: &[u8]) -> Vec<u8> {
    if let Ok(pattern) = std::str::from_utf8(pattern) {
        return escape_regexp_source_utf8(pattern).into_bytes();
    }
    if pattern.is_empty() {
        return b"(?:)".to_vec();
    }

    let mut out = Vec::with_capacity(pattern.len() + 2);
    let mut in_class = false;
    let mut i = 0;
    while i < pattern.len() {
        match pattern[i] {
            b'\\' => {
                out.push(b'\\');
                i += 1;
                if i < pattern.len() {
                    let (advance, _, _) = crate::string::wtf8_step(pattern, i);
                    let end = i.saturating_add(advance).min(pattern.len());
                    out.extend_from_slice(&pattern[i..end]);
                    i = end;
                }
            }
            b'[' if !in_class => {
                in_class = true;
                out.push(b'[');
                i += 1;
            }
            b']' if in_class => {
                in_class = false;
                out.push(b']');
                i += 1;
            }
            b'/' if !in_class => {
                out.extend_from_slice(b"\\/");
                i += 1;
            }
            b'\n' => {
                out.extend_from_slice(b"\\n");
                i += 1;
            }
            b'\r' => {
                out.extend_from_slice(b"\\r");
                i += 1;
            }
            0xE2 if pattern.get(i..i + 3) == Some(&[0xE2, 0x80, 0xA8])
                || pattern.get(i..i + 3) == Some(&[0xE2, 0x80, 0xA9]) =>
            {
                out.extend_from_slice(if pattern[i + 2] == 0xA8 {
                    b"\\u2028"
                } else {
                    b"\\u2029"
                });
                i += 3;
            }
            _ => {
                let (advance, _, _) = crate::string::wtf8_step(pattern, i);
                let end = i.saturating_add(advance).min(pattern.len());
                out.extend_from_slice(&pattern[i..end]);
                i = end;
            }
        }
    }
    out
}
