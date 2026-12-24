//! Issue #1210: `buffer.transcode(source, fromEnc, toEnc)`.
//!
//! Node's `node:buffer` module exports a `transcode` helper that
//! re-encodes the bytes of a Buffer from one encoding into another. Node's
//! matrix is ICU-backed; this covers every pair of `utf8`, `utf16le`,
//! `latin1` and `ascii` (and their aliases) without an ICU dependency.
//!
//! Unsupported encodings/pairs throw Node's ICU-style
//! `U_ILLEGAL_ARGUMENT_ERROR`, while invalid sources throw
//! `ERR_INVALID_ARG_TYPE` for the `source` argument.

use super::*;

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum TranscodeEnc {
    Utf8,
    Utf16Le,
    Latin1,
    Ascii,
    Other,
}

fn classify_encoding(value: f64) -> TranscodeEnc {
    // Only a String names an encoding; no other value is read as one.
    if !crate::value::JSValue::from_bits(value.to_bits()).is_any_string() {
        return TranscodeEnc::Other;
    }
    let str_ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if str_ptr.is_null() || (str_ptr as usize) < 0x1000 {
        return TranscodeEnc::Other;
    }
    unsafe {
        let len = (*str_ptr).byte_len as usize;
        if len == 0 || len > 16 {
            return TranscodeEnc::Other;
        }
        let data = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let bytes = std::slice::from_raw_parts(data, len);
        let mut lower = [0u8; 16];
        for (i, b) in bytes.iter().enumerate() {
            lower[i] = b.to_ascii_lowercase();
        }
        let lower = &lower[..len];
        match lower {
            b"utf8" | b"utf-8" => TranscodeEnc::Utf8,
            b"utf16le" | b"utf-16le" | b"ucs2" | b"ucs-2" => TranscodeEnc::Utf16Le,
            b"latin1" | b"binary" => TranscodeEnc::Latin1,
            b"ascii" => TranscodeEnc::Ascii,
            _ => TranscodeEnc::Other,
        }
    }
}

fn raw_addr_from_value(value: f64) -> usize {
    // #10694: the brand probes read the cell's header, so only a POINTER
    // payload or an allocator-owned raw word is an address here.
    crate::value::addr_class::object_ref_addr(value)
}

fn describe_source(value: f64) -> String {
    let addr = raw_addr_from_value(value);
    if addr != 0 {
        if is_data_view(addr) {
            return "an instance of DataView".to_string();
        }
        if is_array_buffer(addr) {
            return "an instance of ArrayBuffer".to_string();
        }
        if is_shared_array_buffer(addr) {
            return "an instance of SharedArrayBuffer".to_string();
        }
    }
    crate::fs::validate::describe_received(value)
}

fn throw_invalid_source(value: f64) -> ! {
    let message = format!(
        "The \"source\" argument must be an instance of Buffer or Uint8Array. Received {}",
        describe_source(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_transcode_error() -> ! {
    let message = b"Unable to transcode Buffer [U_ILLEGAL_ARGUMENT_ERROR]";
    let msg = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(msg, "U_ILLEGAL_ARGUMENT_ERROR");
    crate::exception::throw_core(crate::error::CoreError::error(msg))
}

fn source_bytes(value: f64) -> Vec<u8> {
    let addr = raw_addr_from_value(value);
    let accepted = addr != 0
        && (is_uint8array_buffer(addr)
            || (is_registered_buffer(addr) && !is_any_array_buffer(addr) && !is_data_view(addr))
            || crate::typedarray_hook_slots::lookup_typed_array_kind(addr)
                == Some(crate::typedarray_hook_slots::KIND_UINT8));
    if !accepted {
        throw_invalid_source(value);
    }
    super::bytes::no_gc(|scope| {
        super::bytes::bytes(crate::value::js_nanbox_pointer(addr as i64), scope)
            .ok()
            .map(<[u8]>::to_vec)
    })
    .unwrap_or_else(|| throw_invalid_source(value))
}

fn buffer_from_bytes(out: &[u8]) -> *mut BufferHeader {
    crate::value::JSValue::from_bits(
        super::bytes::from_slice(super::bytes::Brand::Buffer, out).to_bits(),
    )
    .as_pointer::<BufferHeader>()
    .cast_mut()
}

fn utf16le_decode(bytes: &[u8]) -> String {
    // Walk u16 code units, lossy-decode (unpaired surrogates → U+FFFD)
    // to mirror Node/ICU's "lossy" default for the buffer.transcode
    // path. Odd-length input drops the trailing byte, matching Node.
    let chunks = bytes.chunks_exact(2);
    let u16_iter = chunks.map(|c| u16::from_le_bytes([c[0], c[1]]));
    char::decode_utf16(u16_iter)
        .map(|r| r.unwrap_or('\u{FFFD}'))
        .collect()
}

fn utf8_to_utf16le(bytes: &[u8]) -> Vec<u8> {
    let cow = String::from_utf8_lossy(bytes);
    let mut out = Vec::with_capacity(cow.len() * 2);
    for unit in cow.encode_utf16() {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn latin1_to_utf16le(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.extend_from_slice(&(b as u16).to_le_bytes());
    }
    out
}

crate::realm_decl! { "node:buffer.transcode", effects = { coerce(arg(0), ShallowInspect); stores(fresh); returns(fresh(Buffer.prototype)) } }
/// `buffer.transcode(source, fromEnc, toEnc)` — re-encode Buffer bytes.
///
/// `source_f64` is a NaN-boxed Buffer pointer; `from_enc_f64`/`to_enc_f64`
/// are NaN-boxed encoding-name strings.  Returns a freshly-allocated
/// Buffer holding the re-encoded bytes.  Unsupported encoding pairs throw.
/// The error for a wrong `source` names it (`describe_received`); an encoding
/// that is no String is an unsupported one: no program code runs.
#[unsafe(no_mangle)]
pub extern "C" fn js_buffer_transcode(
    source_f64: f64,
    from_enc_f64: f64,
    to_enc_f64: f64,
) -> *mut BufferHeader {
    let src_bytes = source_bytes(source_f64);
    let from = classify_encoding(from_enc_f64);
    let to = classify_encoding(to_enc_f64);
    if from == TranscodeEnc::Other || to == TranscodeEnc::Other {
        throw_transcode_error();
    }

    buffer_from_bytes(&transcode_bytes(&src_bytes, from, to))
}

/// Decodes `src_bytes` to code points and re-encodes them, as ICU does, so
/// invalid input becomes U+FFFD (or `?` in a single-byte target) even when
/// both encodings are the same. Latin-1 and ASCII sources widen byte for byte
/// into UTF-16LE, and only a UTF-16LE target keeps an odd trailing byte (as
/// U+FFFD).
fn transcode_bytes(src_bytes: &[u8], from: TranscodeEnc, to: TranscodeEnc) -> Vec<u8> {
    use TranscodeEnc::*;
    let text: String = match (from, to) {
        (Latin1 | Ascii, Utf16Le) => return latin1_to_utf16le(src_bytes),
        (Utf8, _) => String::from_utf8_lossy(src_bytes).into_owned(),
        (Latin1, _) => src_bytes.iter().map(|&b| b as char).collect(),
        (Ascii, _) => src_bytes
            .iter()
            .map(|&b| if b < 0x80 { b as char } else { '\u{FFFD}' })
            .collect(),
        (Utf16Le, _) => {
            let mut text = utf16le_decode(src_bytes);
            if to == Utf16Le && src_bytes.len() % 2 == 1 {
                text.push('\u{FFFD}');
            }
            text
        }
        (Other, _) => throw_transcode_error(),
    };
    let narrow = |max: u32| -> Vec<u8> {
        text.chars()
            .map(|ch| if ch as u32 <= max { ch as u8 } else { b'?' })
            .collect()
    };
    match to {
        Utf8 => text.into_bytes(),
        Utf16Le => utf8_to_utf16le(text.as_bytes()),
        Latin1 => narrow(0xFF),
        Ascii => narrow(0x7F),
        Other => throw_transcode_error(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16le_to_utf8_basic() {
        // "Hi" as UTF-16LE: H=0x48 0x00, i=0x69 0x00
        let bytes = [0x48u8, 0x00, 0x69, 0x00];
        let out = utf16le_decode(&bytes);
        assert_eq!(out, "Hi");
    }

    #[test]
    fn utf16le_to_utf8_odd_length_drops_trailing() {
        let bytes = [0x48u8, 0x00, 0x69];
        let out = utf16le_decode(&bytes);
        assert_eq!(out, "H");
    }

    #[test]
    fn utf8_to_utf16le_basic() {
        let out = utf8_to_utf16le(b"Hi");
        assert_eq!(out, [0x48, 0x00, 0x69, 0x00]);
    }

    /// Expected bytes are Node 26.12.1's `transcode(...).toString("hex")`.
    #[test]
    fn transcode_matches_node_on_invalid_and_narrowed_input() {
        use TranscodeEnc::*;
        let cases: &[(&[u8], TranscodeEnc, TranscodeEnc, &[u8])] = &[
            (&[0xff], Utf8, Utf8, &[0xef, 0xbf, 0xbd]),
            (
                &[0x61, 0xff, 0x62],
                Utf8,
                Utf8,
                &[0x61, 0xef, 0xbf, 0xbd, 0x62],
            ),
            (&[0x00, 0xd8], Utf16Le, Utf16Le, &[0xfd, 0xff]),
            (
                &[0x61, 0x00, 0x00],
                Utf16Le,
                Utf16Le,
                &[0x61, 0x00, 0xfd, 0xff],
            ),
            (&[0x3d, 0xd8, 0x00, 0xde], Utf16Le, Latin1, b"?"),
            (&[0x48, 0x00, 0x69], Utf16Le, Latin1, b"H"),
            (&[0xff], Latin1, Latin1, &[0xff]),
            (&[0xe9], Latin1, Utf8, &[0xc3, 0xa9]),
            (&[0x41, 0x80], Ascii, Ascii, b"A?"),
            (&[0xff, 0x41], Ascii, Utf8, &[0xef, 0xbf, 0xbd, 0x41]),
            (&[0xff, 0x41], Ascii, Utf16Le, &[0xff, 0x00, 0x41, 0x00]),
            (&[0xff, 0x41], Ascii, Latin1, b"?A"),
            (&[0xff, 0x41], Latin1, Ascii, b"?A"),
            (&[0xc3, 0xa9], Utf8, Ascii, b"?"),
            (&[0xe9, 0x00], Utf16Le, Ascii, b"?"),
        ];
        for &(src, from, to, want) in cases {
            assert_eq!(transcode_bytes(src, from, to), want, "{src:02x?}");
        }
    }
}
