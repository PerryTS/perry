//! Handle-free `createHash` / `createHmac` chains (#11516).
//!
//! `perry_transform::crypto_hash_chain` proves that a hash or HMAC object
//! never escapes: it is a pure `crypto.createHash(a).update(x).digest(e)`
//! chain, or a block-local `const h = crypto.createHash(a)` whose only uses
//! are `h.update(...)` / `h.digest(...)` in the same frame. Codegen then gives
//! each such site a stack slot of [`CHAIN_STATE_BYTES`] bytes, and these entry
//! points keep the digest state in that slot instead of in the common handle
//! registry.
//!
//! Nothing is registered, so no handle id is consumed, parked, or proven dead
//! by a full trace (#11515's reclamation cost), and nothing needs freeing: the
//! state holds no heap memory, and an exception that abandons the chain just
//! leaves dead bytes in a frame that is unwinding anyway.
//!
//! Semantics are the handle path's, by construction: state creation, update
//! decoding and digest encoding are the same functions the `Hash` /
//! `Hmac` object methods call. A second `digest()` or an `update()` after `digest()`
//! still observes the finalized state and throws `ERR_CRYPTO_HASH_FINALIZED`
//! (an HMAC's second `digest()` returns an empty value), exactly as on a
//! registered handle.

use super::hash_handles::{
    HashState, HmacState, hash_digest_value, hmac_digest_value, latin1_string,
    new_hash_state_or_throw, new_hmac_state_or_throw, update_hash_state, update_hmac_state,
    validate_update_encoding, with_hash_update_bytes,
};
use super::*;

/// Size of the per-site stack slot codegen reserves for a chain state.
/// Mirrored by `perry-codegen`'s `CRYPTO_CHAIN_STATE_BYTES`; the const
/// assertions below fail the build if the state outgrows it.
pub const CHAIN_STATE_BYTES: usize = 1024;
/// Alignment of that slot (`u128` block counters in SHA-384/512 need 16).
pub const CHAIN_STATE_ALIGN: usize = 16;

/// The chain holds one of the two digests, and none once `digest()` consumed it.
struct ChainState {
    hash: Option<HashState>,
    hmac: Option<HmacState>,
    is_hmac: bool,
    output_len: Option<usize>,
}

const _: () = assert!(std::mem::size_of::<ChainState>() <= CHAIN_STATE_BYTES);
const _: () = assert!(std::mem::align_of::<ChainState>() <= CHAIN_STATE_ALIGN);

#[inline]
unsafe fn chain_state<'a>(state: f64) -> &'a mut ChainState {
    &mut *(state.to_bits() as usize as *mut ChainState)
}

#[inline]
fn chain_value(slot: *mut u8) -> f64 {
    // A raw frame address: its top 16 bits are zero, so it reads as a plain
    // (subnormal) number and never as a NaN-boxed heap reference.
    f64::from_bits(slot as u64)
}

fn throw_finalized() -> ! {
    perry_runtime::fs::validate::throw_error_with_code(
        "Digest already called",
        "ERR_CRYPTO_HASH_FINALIZED",
    )
}

/// `crypto.createHash(alg, options)` into the frame slot `slot`. Returns the
/// opaque state value the chain's `update`/`digest` calls take.
///
/// # Safety
/// `slot` is a frame slot, large enough and aligned for a `ChainState`, that stays in place
/// until the chain ends. `alg_ptr` is the unboxed address of a live string or byte object.
/// `options` is a live value of the calling agent.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_chain_hash_init(
    slot: *mut u8,
    alg_ptr: i64,
    options: f64,
) -> f64 {
    let (state, output_len) = new_hash_state_or_throw(alg_ptr, options);
    // GC_STORE_AUDIT(POINTER_FREE): the chain state is plain digest words in a
    // codegen-owned frame slot; it holds no GC reference.
    std::ptr::write(
        slot as *mut ChainState,
        ChainState {
            hash: Some(state),
            hmac: None,
            is_hmac: false,
            output_len,
        },
    );
    chain_value(slot)
}

/// `crypto.createHmac(alg, key)` into the frame slot `slot`.
///
/// # Safety
/// `slot` is a frame slot, large enough and aligned for a `ChainState`, that stays in place
/// until the chain ends. `alg_ptr` and `key_ptr` are the unboxed addresses of live strings or
/// byte objects.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_chain_hmac_init(
    slot: *mut u8,
    alg_ptr: i64,
    key_ptr: i64,
) -> f64 {
    let state = new_hmac_state_or_throw(alg_ptr, secret_bytes_from_ptr(key_ptr));
    // GC_STORE_AUDIT(POINTER_FREE): the chain state is plain digest words in a
    // codegen-owned frame slot; it holds no GC reference.
    std::ptr::write(
        slot as *mut ChainState,
        ChainState {
            hash: None,
            hmac: Some(state),
            is_hmac: true,
            output_len: None,
        },
    );
    chain_value(slot)
}

/// `.update(data, inputEncoding)`; `inputEncoding` is `undefined` when the
/// call site passed none. Returns `state`, like `update` returns `this`.
///
/// # Safety
/// `state` is what a chain's init returned, and its frame slot is still in place. `data` and
/// `encoding` are live values of the calling agent.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_chain_update(
    state: f64,
    data: f64,
    encoding: f64,
) -> f64 {
    let chain = chain_state(state);
    if let Some(s) = chain.hash.as_mut() {
        validate_update_encoding(data, encoding);
        with_hash_update_bytes(&[data, encoding], |bytes| update_hash_state(s, bytes));
    } else if let Some(s) = chain.hmac.as_mut() {
        validate_update_encoding(data, encoding);
        with_hash_update_bytes(&[data, encoding], |bytes| update_hmac_state(s, bytes));
    } else {
        throw_finalized();
    }
    state
}

/// `.digest(outputEncoding)`; `outputEncoding` is `undefined` when the call
/// site passed none (a Buffer result).
///
/// # Safety
/// `state` is what a chain's init returned, and its frame slot is still in place. `encoding`
/// is a live value of the calling agent.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_chain_digest(state: f64, encoding: f64) -> f64 {
    let chain = chain_state(state);
    if chain.hash.is_some() {
        let encoding = DigestEncoding::from_argument(encoding);
        hash_digest_value(chain.hash.take(), chain.output_len, encoding)
    } else if chain.hmac.is_some() {
        let encoding = DigestEncoding::from_argument(encoding);
        hmac_digest_value(chain.hmac.take(), encoding)
    } else if chain.is_hmac {
        DigestEncoding::of_used_hmac(encoding)
    } else {
        throw_finalized()
    }
}

/// How `digest(outputEncoding)` renders its bytes. Mirrors node's
/// `outputEncoding && \`${outputEncoding}\``, then `ParseEncoding(..., BUFFER)`:
/// a missing, falsy or unrecognised encoding yields a `Buffer`.
pub(super) struct DigestEncoding {
    kind: DigestKind,
    /// The argument was truthy and not `buffer`: the second `digest()` of an
    /// Hmac is then an empty string, also for a name of no encoding.
    text: bool,
    pub(super) output_len: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DigestKind {
    Buffer,
    Hex,
    Base64,
    Base64Url,
    Latin1,
    Utf8,
    Utf16le,
    Ascii,
}

fn digest_kind(name: &str) -> DigestKind {
    match name.to_ascii_lowercase().as_str() {
        "hex" => DigestKind::Hex,
        "base64" => DigestKind::Base64,
        "base64url" => DigestKind::Base64Url,
        "latin1" | "binary" => DigestKind::Latin1,
        "utf8" | "utf-8" => DigestKind::Utf8,
        "ucs2" | "ucs-2" | "utf16le" | "utf-16le" => DigestKind::Utf16le,
        "ascii" => DigestKind::Ascii,
        _ => DigestKind::Buffer,
    }
}

impl DigestEncoding {
    const BUFFER: Self = DigestEncoding {
        kind: DigestKind::Buffer,
        text: false,
        output_len: None,
    };

    fn named(name: &str) -> Self {
        DigestEncoding {
            kind: digest_kind(name),
            text: !name.is_empty() && name != "buffer",
            output_len: None,
        }
    }

    /// The argument of `digest()`, converted to a string as node does. That
    /// can throw and run a `toString` of the program, so a caller converts
    /// before it takes the state.
    pub(super) unsafe fn from_argument(arg: f64) -> Self {
        if perry_runtime::value::js_is_truthy(arg) == 0 {
            return Self::BUFFER;
        }
        // Perry stores a key as its text or bytes, which are not its string.
        if perry_runtime::validators::is_key(arg) {
            return Self::named("[object KeyObject]");
        }
        let text = perry_runtime::builtins::js_template_string_coerce(arg);
        let name = string_from_jsvalue(JSValue::string_ptr(text).bits());
        Self::named(name.as_deref().unwrap_or("\u{FFFD}"))
    }

    /// The third argument of `crypto.hash()`: the name of an encoding, or an
    /// options object with `outputEncoding` (default `hex`) and the XOF
    /// `outputLength`. Checked in node's order.
    pub(super) unsafe fn from_hash_options(arg: f64) -> Self {
        use perry_runtime::validators;
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let options = scope.root_nanbox_f64(arg);
        let is_string = |value: f64| JSValue::from_bits(value.to_bits()).is_any_string();
        let is_undefined = |value: f64| JSValue::from_bits(value.to_bits()).is_undefined();
        let mut output_len = scope.root_nanbox_f64(f64::from_bits(JSValue::undefined().bits()));
        let encoding = if is_string(arg) || is_undefined(arg) {
            arg
        } else {
            validators::validate_object_or_exotic(arg, "options");
            let length = object_field_value(options.get_nanbox_u64(), b"outputLength");
            output_len = scope.root_nanbox_f64(f64::from_bits(length.bits()));
            let encoding = object_field_value(options.get_nanbox_u64(), b"outputEncoding");
            f64::from_bits(encoding.bits())
        };
        let is_absent = is_undefined(encoding) || JSValue::from_bits(encoding.to_bits()).is_null();
        let kind = if is_absent {
            DigestKind::Hex
        } else {
            validators::validate_string(encoding, "outputEncoding");
            // A name with a lone surrogate is no Rust string, and no encoding.
            let name = string_from_jsvalue(encoding.to_bits());
            match name.as_deref().map(|name| (name, digest_kind(name))) {
                Some(("", _)) => DigestKind::Utf8,
                Some((name, kind))
                    if kind != DigestKind::Buffer || name.eq_ignore_ascii_case("buffer") =>
                {
                    kind
                }
                _ => validators::throw_invalid_arg_value_inspected(
                    "outputEncoding",
                    "is invalid",
                    encoding,
                ),
            }
        };
        let output_len = output_len.get_nanbox_f64();
        DigestEncoding {
            kind,
            text: true,
            output_len: (!is_undefined(output_len))
                .then(|| validators::validate_uint32(output_len, "outputLength") as usize),
        }
    }

    /// `digest(arg)` of an Hmac that is already finalized, which node answers
    /// without converting `arg`.
    pub(super) unsafe fn of_used_hmac(arg: f64) -> f64 {
        let text = perry_runtime::value::js_is_truthy(arg) != 0
            && string_from_jsvalue(arg.to_bits()).as_deref() != Some("buffer");
        DigestEncoding {
            text,
            ..Self::BUFFER
        }
        .empty()
    }

    /// The empty result of an Hmac that is already finalized.
    pub(super) unsafe fn empty(&self) -> f64 {
        let kind = if self.text {
            DigestKind::Utf8
        } else {
            DigestKind::Buffer
        };
        DigestEncoding { kind, ..*self }.output(&[])
    }

    pub(super) unsafe fn output(&self, bytes: &[u8]) -> f64 {
        let text = match self.kind {
            DigestKind::Buffer => {
                let buf = alloc_buffer_from_slice(bytes);
                return perry_runtime::value::js_nanbox_pointer(buf as i64);
            }
            DigestKind::Utf16le => {
                let wtf8 = utf16le_to_wtf8(bytes);
                let s = perry_runtime::string::js_string_from_wtf8_bytes(
                    wtf8.as_ptr(),
                    wtf8.len() as u32,
                );
                return f64::from_bits(
                    0x7FFF_0000_0000_0000u64 | ((s as u64) & 0x0000_FFFF_FFFF_FFFF),
                );
            }
            DigestKind::Hex => perry_codec::hex::encode(bytes),
            DigestKind::Base64 => {
                perry_codec::base64::engine::general_purpose::STANDARD.encode(bytes)
            }
            DigestKind::Base64Url => {
                perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
            }
            DigestKind::Latin1 => latin1_string(bytes),
            DigestKind::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            // node's ASCII decode clears the high bit of every byte.
            DigestKind::Ascii => bytes.iter().map(|&b| char::from(b & 0x7F)).collect(),
        };
        let s = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(0x7FFF_0000_0000_0000u64 | ((s as u64) & 0x0000_FFFF_FFFF_FFFF))
    }
}

/// Little-endian UTF-16 code units to WTF-8: a lone surrogate survives as its
/// three-byte generalized-UTF-8 form, as it does in a JS string. A trailing odd
/// byte is dropped, like `Buffer#toString('utf16le')`.
fn utf16le_to_wtf8(bytes: &[u8]) -> Vec<u8> {
    let units = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair));
    let mut out = Vec::with_capacity(bytes.len() * 3 / 2);
    for decoded in char::decode_utf16(units) {
        match decoded {
            Ok(c) => {
                let mut buf = [0u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            Err(e) => {
                let u = e.unpaired_surrogate();
                out.push(0xE0 | (u >> 12) as u8);
                out.push(0x80 | ((u >> 6) & 0x3F) as u8);
                out.push(0x80 | (u & 0x3F) as u8);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_kind_matches_node_parse_encoding() {
        assert_eq!(digest_kind("HEX"), DigestKind::Hex);
        assert_eq!(digest_kind("UTF-8"), DigestKind::Utf8);
        assert_eq!(digest_kind("ucs-2"), DigestKind::Utf16le);
        assert_eq!(digest_kind("binary"), DigestKind::Latin1);
        // node: an unknown encoding falls back to BUFFER.
        assert_eq!(digest_kind("nope"), DigestKind::Buffer);
        assert_eq!(digest_kind(""), DigestKind::Buffer);
        assert_eq!(digest_kind("buffer"), DigestKind::Buffer);
    }

    #[test]
    fn utf16le_keeps_lone_surrogates_and_drops_odd_byte() {
        // U+0041, lone high surrogate U+D800, then an odd trailing byte.
        let out = utf16le_to_wtf8(&[0x41, 0x00, 0x00, 0xD8, 0x7F]);
        assert_eq!(out, vec![0x41, 0xED, 0xA0, 0x80]);
        // A valid pair decodes to one supplementary code point.
        let pair = utf16le_to_wtf8(&[0x3D, 0xD8, 0x00, 0xDE]);
        assert_eq!(pair, "\u{1F600}".as_bytes());
    }

    #[test]
    fn chain_state_fits_the_codegen_slot() {
        assert!(std::mem::size_of::<ChainState>() <= CHAIN_STATE_BYTES);
        assert!(std::mem::align_of::<ChainState>() <= CHAIN_STATE_ALIGN);
    }
}
