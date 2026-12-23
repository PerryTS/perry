//! TC39 Uint8Array base64/hex conversion APIs (issue #2901).
//!
//! Implements the instance methods `toBase64({alphabet, omitPadding})`,
//! `toHex()`, `setFromBase64(str, {alphabet, lastChunkHandling})`,
//! `setFromHex(str)` and the static factories `Uint8Array.fromBase64` /
//! `Uint8Array.fromHex`. Perry aliases `Uint8Array` to its `Buffer`
//! representation (#2447), so the receiver of the instance methods is a
//! `BufferHeader` and the static factories return a fresh `BufferHeader`.
//!
//! These differ from the existing permissive Buffer hex/base64 codecs
//! (`coding.rs`) in that TC39 mandates *strict* validation: an invalid
//! character or an odd-length hex string throws a `SyntaxError`, and the
//! base64 alphabet is selected explicitly (standard `+/` vs. url `-_`)
//! rather than accepting both. Interior/trailing ASCII whitespace is
//! tolerated in base64 input.

use super::header::BufferHeader;
fn codec_output_alloc(len: u32) -> *mut BufferHeader {
    #[cfg(feature = "native-host-objects")]
    if crate::gc::host_active() {
        return crate::typedarray::typed_array_alloc(crate::typedarray::KIND_UINT8, len);
    }
    super::js_uint8array_alloc(len as i32)
}

use crate::object::{js_object_alloc, js_object_set_field_by_name};
use crate::string::{
    compute_utf16_len_wtf8, js_string_alloc_ascii_uninit, js_string_from_ascii_bytes, StringHeader,
};
use crate::value::JSValue;

const HEX_ENCODE: &[u8; 16] = b"0123456789abcdef";

/// 0..=63 valid, 255 invalid. Standard alphabet (`+` = 62, `/` = 63).
const STD_DECODE: [u8; 256] = build_b64_decode(false);
/// Url-safe alphabet (`-` = 62, `_` = 63).
const URL_DECODE: [u8; 256] = build_b64_decode(true);

const fn build_b64_decode(url: bool) -> [u8; 256] {
    let mut t = [255u8; 256];
    let mut i = 0u8;
    while i < 26 {
        t[(b'A' + i) as usize] = i;
        t[(b'a' + i) as usize] = i + 26;
        i += 1;
    }
    let mut i = 0u8;
    while i < 10 {
        t[(b'0' + i) as usize] = i + 52;
        i += 1;
    }
    if url {
        t[b'-' as usize] = 62;
        t[b'_' as usize] = 63;
    } else {
        t[b'+' as usize] = 62;
        t[b'/' as usize] = 63;
    }
    t
}

const HEX_DECODE: [u8; 256] = {
    let mut t = [255u8; 256];
    let mut i = 0u8;
    while i < 10 {
        t[(b'0' + i) as usize] = i;
        i += 1;
    }
    let mut i = 0u8;
    while i < 6 {
        t[(b'a' + i) as usize] = 10 + i;
        t[(b'A' + i) as usize] = 10 + i;
        i += 1;
    }
    t
};

#[inline]
fn is_b64_whitespace(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0c)
}

// ---------------------------------------------------------------------------
// Helpers: unbox pointers, read input strings, throw, build result objects.
// ---------------------------------------------------------------------------

#[inline]
fn unbox_ptr(raw: u64) -> usize {
    let top16 = raw >> 48;
    if top16 >= 0x7FF8 {
        (raw & 0x0000_FFFF_FFFF_FFFF) as usize
    } else {
        raw as usize
    }
}

unsafe fn buffer_from_addr(addr: usize) -> *mut BufferHeader {
    unbox_ptr(addr as u64) as *mut BufferHeader
}

/// The bytes of the `string` argument, or a TypeError when `value` is not a
/// String (heap or inline). Every other value is refused by its tag, before
/// anything it names is read. The copy keeps the bytes valid while an option
/// getter runs and while the result is allocated. Payloads up to 64 bytes are
/// copied without allocating.
fn string_argument(value: f64) -> crate::string::OwnedStringBytes {
    crate::string::with_string_value_bytes(value, crate::string::OwnedStringBytes::copy_from_slice)
        .unwrap_or_else(|| throw_type(b"input argument must be a string"))
}

fn throw_syntax(message: &[u8]) -> ! {
    let s = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = crate::error::CoreError::syntax_error(s);
    crate::exception::throw_core(err)
}

fn throw_type(message: &[u8]) -> ! {
    let s = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = crate::error::CoreError::type_error(s);
    crate::exception::throw_core(err)
}

/// Build a `{ read, written }` result object as Node returns for `setFrom*`.
unsafe fn read_written_object(read: usize, written: usize) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 2));
    let read_key = crate::string::js_string_from_bytes(b"read".as_ptr(), 4);
    obj.with_mut_ptr(|obj| js_object_set_field_by_name(obj, read_key, read as f64));
    let written_key = crate::string::js_string_from_bytes(b"written".as_ptr(), 7);
    obj.with_mut_ptr(|obj| js_object_set_field_by_name(obj, written_key, written as f64));
    obj.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj_ptr| {
        crate::value::js_nanbox_pointer(obj_ptr as i64)
    })
}

/// The options object of a codec call, rooted across the getters it runs.
struct CodecOptions<'s>(Option<crate::gc::RuntimeHandle<'s>>);

impl<'s> CodecOptions<'s> {
    /// GetOptionsObject: `undefined` is an empty bag, an Object is itself, any
    /// other value is a TypeError.
    fn new(scope: &'s crate::gc::RuntimeHandleScope, options: f64) -> Self {
        if JSValue::from_bits(options.to_bits()).is_undefined() {
            return Self(None);
        }
        if !crate::builtins::arithmetic::js_value_is_object(options) {
            throw_type(b"options argument must be an object");
        }
        Self(Some(scope.root_nanbox_f64(options)))
    }

    /// `Get(options, name)`.
    fn get(&self, name: &'static [u8]) -> f64 {
        match &self.0 {
            Some(options) => unsafe {
                crate::iterator_helpers::get(options.get_nanbox_f64(), name)
            },
            None => f64::from_bits(crate::value::TAG_UNDEFINED),
        }
    }

    /// `alphabet`: "base64" (the default) or "base64url". True for the latter.
    fn is_base64url(&self) -> bool {
        let value = self.get(b"alphabet");
        if JSValue::from_bits(value.to_bits()).is_undefined() {
            return false;
        }
        crate::string::with_string_value_bytes(value, |name| match name {
            b"base64" => Some(false),
            b"base64url" => Some(true),
            _ => None,
        })
        .flatten()
        .unwrap_or_else(|| throw_type(b"alphabet option must be \"base64\" or \"base64url\""))
    }

    /// `lastChunkHandling`: 0 = loose (default), 1 = strict,
    /// 2 = stop-before-partial.
    fn last_chunk_handling(&self) -> u8 {
        let value = self.get(b"lastChunkHandling");
        if JSValue::from_bits(value.to_bits()).is_undefined() {
            return 0;
        }
        crate::string::with_string_value_bytes(value, |name| match name {
            b"loose" => Some(0),
            b"strict" => Some(1),
            b"stop-before-partial" => Some(2),
            _ => None,
        })
        .flatten()
        .unwrap_or_else(|| {
            throw_type(
                b"lastChunkHandling option must be \"loose\", \"strict\" or \"stop-before-partial\"",
            )
        })
    }

    fn omit_padding(&self) -> bool {
        crate::value::js_is_truthy(self.get(b"omitPadding")) != 0
    }
}

// ---------------------------------------------------------------------------
// Encoders.
// ---------------------------------------------------------------------------

fn hex_encode(bytes: &[u8]) -> *mut StringHeader {
    let out_len = bytes.len() * 2;
    if out_len == 0 {
        return js_string_from_ascii_bytes(std::ptr::null(), 0);
    }
    let (hdr, dst) = js_string_alloc_ascii_uninit(out_len as u32);
    unsafe {
        for (i, &b) in bytes.iter().enumerate() {
            *dst.add(i * 2) = *HEX_ENCODE.get_unchecked((b >> 4) as usize);
            *dst.add(i * 2 + 1) = *HEX_ENCODE.get_unchecked((b & 0xF) as usize);
        }
    }
    hdr
}

// ---------------------------------------------------------------------------
// Strict decoders (write into a caller-provided slice, bounded by `max`).
// ---------------------------------------------------------------------------

struct DecodeResult {
    read: usize,    // bytes consumed from the input string
    written: usize, // bytes written to the output
}

/// Strict TC39 hex decode. Throws SyntaxError on odd length or invalid char.
/// Writes up to `dst.len()` bytes; returns chars-read / bytes-written. The
/// length is in code units, and characters past a full `dst` are not looked at.
fn hex_decode_strict(input: &[u8], dst: &mut [u8]) -> Result<DecodeResult, &'static [u8]> {
    if !compute_utf16_len_wtf8(input).is_multiple_of(2) {
        return Err(b"Input string must contain hex characters in even length");
    }
    let mut written = 0usize;
    let mut read = 0usize;
    let mut i = 0usize;
    while i + 2 <= input.len() && written < dst.len() {
        let hi = HEX_DECODE[input[i] as usize];
        let lo = HEX_DECODE[input[i + 1] as usize];
        if hi == 255 || lo == 255 {
            return Err(b"Input string must contain only hex characters");
        }
        dst[written] = (hi << 4) | lo;
        written += 1;
        read += 2;
        i += 2;
    }
    Ok(DecodeResult { read, written })
}

/// Strict TC39 base64 decode bounded by `dst.len()`.
///
/// `bounded` controls the partial-final-chunk behavior for `setFromBase64`:
/// when true, a final group whose decoded bytes would overflow `dst` is not
/// written at all (matching Node's chunk-boundary `{read, written}`), and
/// an empty `dst` ends the decode before the input is looked at.
fn base64_decode_strict(
    input: &[u8],
    url: bool,
    last_chunk: u8,
    dst: &mut [u8],
    bounded: bool,
) -> Result<DecodeResult, &'static [u8]> {
    let table = if url { &URL_DECODE } else { &STD_DECODE };
    // Collect the 6-bit values of significant characters, tracking input
    // offsets so `read` reflects characters consumed from the source string.
    let mut written = 0usize;
    if bounded && dst.is_empty() {
        return Ok(DecodeResult {
            read: 0,
            written: 0,
        });
    }
    // Sextet accumulator for the current 4-char group.
    let mut group: [u8; 4] = [0; 4];
    let mut group_len = 0usize;
    // Offset just past the last fully-consumed group.
    let mut last_group_end = 0usize;
    let mut i = 0usize;
    let mut saw_padding = false;
    let mut pad_count = 0usize;

    while i < input.len() {
        let b = input[i];
        i += 1;
        if is_b64_whitespace(b) {
            continue;
        }
        if b == b'=' {
            saw_padding = true;
            pad_count += 1;
            // Padding only valid in the last group (group_len 2 or 3).
            if group_len < 2 || pad_count > 2 {
                return Err(b"Invalid base64 padding");
            }
            if (group_len == 2 && pad_count == 2) || group_len == 3 {
                // Group complete with padding; flush the final partial group.
                break;
            }
            continue;
        }
        if saw_padding {
            return Err(b"Found a character after end of padding");
        }
        let v = table[b as usize];
        if v == 255 {
            return Err(b"Found a character that cannot be part of a valid base64 string.");
        }
        group[group_len] = v;
        group_len += 1;
        if group_len == 4 {
            // Emit a full 3-byte group if it fits.
            let out = [
                (group[0] << 2) | (group[1] >> 4),
                (group[1] << 4) | (group[2] >> 2),
                (group[2] << 6) | group[3],
            ];
            if written + 3 > dst.len() {
                if bounded {
                    // Stop before this group; do not consume it.
                    return Ok(DecodeResult {
                        read: last_group_end,
                        written,
                    });
                }
                // Unbounded (fromBase64): dst is sized exactly, so this is
                // unreachable, but be defensive.
                let room = dst.len() - written;
                dst[written..].copy_from_slice(&out[..room]);
                written += room;
                last_group_end = i;
                return Ok(DecodeResult {
                    read: last_group_end,
                    written,
                });
            }
            dst[written] = out[0];
            dst[written + 1] = out[1];
            dst[written + 2] = out[2];
            written += 3;
            group_len = 0;
            last_group_end = i;
        }
    }

    // Handle the trailing partial group (group_len 1..=3, or padded).
    if group_len == 0 {
        return Ok(DecodeResult {
            read: last_group_end,
            written,
        });
    }
    if group_len == 1 {
        // A single trailing sextet can't form a byte.
        if last_chunk == 1 {
            return Err(
                b"The base64 input terminates with a single character, excluding padding (=).",
            );
        }
        // loose / stop-before-partial: drop it.
        return Ok(DecodeResult {
            read: last_group_end,
            written,
        });
    }
    // group_len is 2 or 3.
    if last_chunk == 2 && !saw_padding {
        // stop-before-partial: leave the partial chunk unconsumed.
        return Ok(DecodeResult {
            read: last_group_end,
            written,
        });
    }
    if last_chunk == 1 && !saw_padding {
        return Err(b"Missing padding character in base64 string");
    }
    let produced = group_len - 1; // 2 sextets -> 1 byte, 3 sextets -> 2 bytes
    let out = [
        (group[0] << 2) | (group[1] >> 4),
        (group[1] << 4) | (group[2] >> 2),
    ];
    if last_chunk == 1 {
        // strict: the unused trailing bits must be zero.
        let extra_bits_zero = if group_len == 2 {
            (group[1] & 0x0F) == 0
        } else {
            (group[2] & 0x03) == 0
        };
        if !extra_bits_zero {
            return Err(b"The base64 input contains non-zero bits after the final character");
        }
    }
    let room = dst.len().saturating_sub(written);
    let to_write = produced.min(room);
    if bounded && to_write < produced {
        // Final partial group doesn't fully fit; write nothing more.
        return Ok(DecodeResult {
            read: last_group_end,
            written,
        });
    }
    dst[written..written + to_write].copy_from_slice(&out[..to_write]);
    written += to_write;
    Ok(DecodeResult { read: i, written })
}

/// Count the decoded byte length of a (validated) base64 string for the
/// unbounded `fromBase64` allocation. We over-allocate to the maximum and
/// trim afterwards, so a cheap upper bound suffices.
fn base64_max_bytes(input: &[u8]) -> usize {
    input.len().saturating_mul(3) / 4 + 3
}

// ---------------------------------------------------------------------------
// Public FFI entry points.
// ---------------------------------------------------------------------------

/// `Uint8Array.prototype.toBase64({ alphabet?, omitPadding? })`.
#[unsafe(no_mangle)]
pub extern "C" fn js_u8_to_base64(addr: i64, opts_bits: f64) -> *mut StringHeader {
    unsafe {
        let buf = buffer_from_addr(addr as usize);
        if buf.is_null() || (buf as usize) < 0x1000 {
            return js_string_from_ascii_bytes(std::ptr::null(), 0);
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let receiver = scope.root_nanbox_u64(JSValue::pointer(buf as *mut u8).bits());
        let opts = CodecOptions::new(&scope, opts_bits);
        let url = opts.is_base64url();
        let omit = opts.omit_padding();
        let bytes = super::bytes::ReadLease::new(f64::from_bits(receiver.get_nanbox_u64()))
            .unwrap_or_else(|_| throw_type(b"Invalid Uint8Array receiver"));
        super::coding::encode_base64_string(&bytes, url, omit)
    }
}

/// `Uint8Array.prototype.toHex()`.
#[unsafe(no_mangle)]
pub extern "C" fn js_u8_to_hex(addr: i64) -> *mut StringHeader {
    unsafe {
        let buf = buffer_from_addr(addr as usize);
        if buf.is_null() || (buf as usize) < 0x1000 {
            return js_string_from_ascii_bytes(std::ptr::null(), 0);
        }
        let bytes = super::bytes::ReadLease::new(crate::value::js_nanbox_pointer(buf as i64))
            .unwrap_or_else(|_| throw_type(b"Invalid Uint8Array receiver"));
        hex_encode(&bytes)
    }
}

/// `Uint8Array.fromBase64(str, { alphabet?, lastChunkHandling? })`.
/// `str_handle` is the argument's value bits, whatever its type.
#[unsafe(no_mangle)]
pub extern "C" fn js_u8_from_base64(str_handle: i64, opts_bits: f64) -> *mut BufferHeader {
    unsafe {
        let input = string_argument(f64::from_bits(str_handle as u64));
        let input = input.as_bytes();
        let scope = crate::gc::RuntimeHandleScope::new();
        let opts = CodecOptions::new(&scope, opts_bits);
        let url = opts.is_base64url();
        let last_chunk = opts.last_chunk_handling();
        let max = base64_max_bytes(input);
        let buf = codec_output_alloc(max as u32);
        super::store::set_length(buf as usize, max as u32);
        let res = super::bytes::no_gc(|scope| {
            let dst = super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                .unwrap();
            base64_decode_strict(input, url, last_chunk, dst, false)
        })
        .unwrap_or_else(|message| throw_syntax(message));
        super::store::set_length(buf as usize, res.written as u32);
        buf
    }
}

/// `Uint8Array.fromHex(str)`. `str_handle` is the argument's value bits.
#[unsafe(no_mangle)]
pub extern "C" fn js_u8_from_hex(str_handle: i64) -> *mut BufferHeader {
    unsafe {
        let input = string_argument(f64::from_bits(str_handle as u64));
        let input = input.as_bytes();
        let max = input.len() / 2;
        let buf = codec_output_alloc(max as u32);
        super::store::set_length(buf as usize, max as u32);
        let res = super::bytes::no_gc(|scope| {
            let dst = super::bytes::bytes_mut(crate::value::js_nanbox_pointer(buf as i64), scope)
                .unwrap();
            hex_decode_strict(input, dst)
        })
        .unwrap_or_else(|message| throw_syntax(message));
        super::store::set_length(buf as usize, res.written as u32);
        buf
    }
}

/// `Uint8Array.prototype.setFromBase64(str, { alphabet?, lastChunkHandling? })`.
/// Returns `{ read, written }`. `str_handle` is the argument's value bits. The
/// receiver's bytes are looked up after the option getters, which can detach
/// or resize its buffer.
#[unsafe(no_mangle)]
pub extern "C" fn js_u8_set_from_base64(addr: i64, str_handle: i64, opts_bits: f64) -> f64 {
    unsafe {
        let buf = buffer_from_addr(addr as usize);
        if buf.is_null() || (buf as usize) < 0x1000 {
            return read_written_object(0, 0);
        }
        let receiver_scope = crate::gc::RuntimeHandleScope::new();
        let receiver = receiver_scope.root_nanbox_u64(JSValue::pointer(buf as *mut u8).bits());
        let input = string_argument(f64::from_bits(str_handle as u64));
        let input = input.as_bytes();
        let scope = crate::gc::RuntimeHandleScope::new();
        let opts = CodecOptions::new(&scope, opts_bits);
        let url = opts.is_base64url();
        let last_chunk = opts.last_chunk_handling();
        let res = super::bytes::no_gc(|scope| {
            super::bytes::bytes_mut(f64::from_bits(receiver.get_nanbox_u64()), scope)
                .map(|dst| base64_decode_strict(input, url, last_chunk, dst, true))
        })
        .unwrap_or_else(|_| throw_type(b"Invalid Uint8Array receiver"))
        .unwrap_or_else(|message| throw_syntax(message));
        read_written_object(res.read, res.written)
    }
}

/// `Uint8Array.prototype.setFromHex(str)`. Returns `{ read, written }`.
/// `str_handle` is the argument's value bits.
#[unsafe(no_mangle)]
pub extern "C" fn js_u8_set_from_hex(addr: i64, str_handle: i64) -> f64 {
    unsafe {
        let buf = buffer_from_addr(addr as usize);
        if buf.is_null() || (buf as usize) < 0x1000 {
            return read_written_object(0, 0);
        }
        let receiver_scope = crate::gc::RuntimeHandleScope::new();
        let receiver = receiver_scope.root_nanbox_u64(JSValue::pointer(buf as *mut u8).bits());
        let input = string_argument(f64::from_bits(str_handle as u64));
        let input = input.as_bytes();
        let res = super::bytes::no_gc(|scope| {
            super::bytes::bytes_mut(f64::from_bits(receiver.get_nanbox_u64()), scope)
                .map(|dst| hex_decode_strict(input, dst))
        })
        .unwrap_or_else(|_| throw_type(b"Invalid Uint8Array receiver"))
        .unwrap_or_else(|message| throw_syntax(message));
        read_written_object(res.read, res.written)
    }
}

// Keepalive anchors: these `#[unsafe(no_mangle)]` symbols are only referenced from
// generated `.o` files, so the auto-optimize whole-program-LLVM bitcode
// rebuild would dead-strip them without an `#[used]` reference. See
// project_auto_optimize_keepalive_3320.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_U8_TO_BASE64: extern "C" fn(i64, f64) -> *mut StringHeader = js_u8_to_base64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_U8_TO_HEX: extern "C" fn(i64) -> *mut StringHeader = js_u8_to_hex;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_U8_FROM_BASE64: extern "C" fn(i64, f64) -> *mut BufferHeader = js_u8_from_base64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_U8_FROM_HEX: extern "C" fn(i64) -> *mut BufferHeader = js_u8_from_hex;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_U8_SET_FROM_BASE64: extern "C" fn(i64, i64, f64) -> f64 = js_u8_set_from_base64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_U8_SET_FROM_HEX: extern "C" fn(i64, i64) -> f64 = js_u8_set_from_hex;
