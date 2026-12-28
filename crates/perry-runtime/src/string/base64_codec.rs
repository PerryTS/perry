//! `atob` / `btoa` — base64 codec entry points.
//!
//! Filename is `base64_codec.rs` (not `base64.rs`) to avoid shadowing the
//! external `base64` crate.

use super::*;

fn value_to_string_bytes(value: f64) -> &'static [u8] {
    if unsafe { crate::symbol::js_is_symbol(value) } != 0 {
        let msg = b"Cannot convert a Symbol value to a string";
        let msg = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(msg));
    }
    let str_ptr = crate::value::js_jsvalue_to_string(value) as *const StringHeader;
    if !is_valid_string_ptr(str_ptr) {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(string_data(str_ptr), (*str_ptr).byte_len as usize) }
}

fn throw_invalid_character() -> ! {
    let msg = b"The string to be decoded is not correctly encoded.";
    let msg_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let err = crate::error::CoreError::named(b"InvalidCharacterError", msg_ptr);
    crate::node_submodules::set_error_user_prop(err.header_addr(), "code", 5.0);
    crate::exception::throw_core(err)
}

fn is_base64_alphabet(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/')
}

/// The Infra standard's forgiving-base64 decode: ASCII whitespace is
/// dropped, one or two trailing `=` are accepted only when they complete a
/// four-character group, and anything else outside the alphabet is failure
/// (`None`). `atob` and the `data:` URL processor both decode with it.
/// Inline: `atob` stays one function in every program, which links it.
#[inline]
pub fn forgiving_base64_decode(input: &[u8]) -> Option<Vec<u8>> {
    use perry_codec::base64::Engine as _;

    let mut cleaned = Vec::with_capacity(input.len());
    for &byte in input {
        if !matches!(byte, b'\t' | b'\n' | 0x0c | b'\r' | b' ') {
            cleaned.push(byte);
        }
    }
    if cleaned.len() % 4 == 0 {
        if cleaned.ends_with(b"==") {
            cleaned.truncate(cleaned.len() - 2);
        } else if cleaned.ends_with(b"=") {
            cleaned.truncate(cleaned.len() - 1);
        }
    }
    if cleaned.len() % 4 == 1 || cleaned.iter().any(|&byte| !is_base64_alphabet(byte)) {
        return None;
    }
    perry_codec::base64::engine::general_purpose::STANDARD_NO_PAD
        .decode(&cleaned)
        .ok()
}

/// atob(base64) — decode a base64-encoded string to a binary string.
/// Output is a raw *const StringHeader (codegen NaN-boxes).
#[unsafe(no_mangle)]
pub extern "C" fn js_atob(value: f64) -> *const StringHeader {
    match forgiving_base64_decode(value_to_string_bytes(value)) {
        Some(decoded) => {
            // Spec (`atob`): the result is a "binary string" — each UTF-16
            // code unit equals one decoded byte (0-255), so `charCodeAt(i)`
            // returns byte `i`. Perry strings are UTF-8 backed, so the raw
            // decoded bytes CANNOT be handed straight to `js_string_from_bytes`:
            // any byte >= 0x80 is invalid UTF-8 on its own and `charCodeAt`
            // then mis-decodes it (jose/Auth.js decode a JWE's random binary
            // IV/ciphertext/tag through `atob`, so high bytes silently
            // corrupted the session token → login "JWTSessionError"). Map each
            // byte to its Latin-1 code point (U+0000..U+00FF) and encode THAT
            // as UTF-8, which round-trips back to the byte value under
            // `charCodeAt`. `btoa` already reads char code points and rejects
            // > 0xff, so this is its exact inverse.
            let s: String = decoded.iter().map(|&b| b as char).collect();
            js_string_from_bytes(s.as_ptr(), s.len() as u32)
        }
        None => throw_invalid_character(),
    }
}

/// btoa(string) — base64-encode a binary string.
#[unsafe(no_mangle)]
pub extern "C" fn js_btoa(value: f64) -> *const StringHeader {
    use perry_codec::base64::Engine as _;

    let input = value_to_string_bytes(value);
    let mut bytes = Vec::with_capacity(input.len());
    match std::str::from_utf8(input) {
        Ok(s) => {
            for ch in s.chars() {
                let code = ch as u32;
                if code > 0xff {
                    throw_invalid_character();
                }
                bytes.push(code as u8);
            }
        }
        Err(_) => bytes.extend_from_slice(input),
    }
    let encoded = perry_codec::base64::engine::general_purpose::STANDARD.encode(&bytes);
    js_string_from_bytes(encoded.as_ptr(), encoded.len() as u32)
}
