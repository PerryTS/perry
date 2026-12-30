//! `crypto.Hash` / `crypto.Hmac`: ordinary objects that own their digest
//! state (#11919 P0, `perry_runtime::native_payload`).
//!
//! `createHash` / `createHmac` / `createMac` return a `GC_TYPE_OBJECT` of the
//! family's class id whose prototype carries `update` / `digest` / `copy`
//! (`final` for a Mac) and inherits node's LazyTransform -> Transform. The
//! hasher lives in the object's native payload, which is also the stream's
//! codec (`StreamPayload`): written chunks update it and `end()` pushes its
//! digest, so `write`, `read`, `'readable'`, `'data'` and `pipe` are the
//! runtime's ordinary Transform. `digest()` / `end()` take the hasher out,
//! and the payload itself lives until the collection that finds it dead.
//!
//! The handle-free chain path (`hash_chain.rs`, #11516) shares the digest
//! helpers below and allocates no object at all.

use super::*;
use perry_runtime::closure::{ClosureHeader, JsThis};
use perry_runtime::native_class_ids::{CRYPTO_HASH, CRYPTO_HMAC, CRYPTO_MAC};
use perry_runtime::native_payload::{self, NativePayloadFamily, PayloadMiss, PayloadPrototype};
use std::ffi::c_void;

/// node validates the `data` arg of `hash.update`/`hmac.update` is a string
/// or `Buffer`/`TypedArray`/`DataView` before touching it. Without this a
/// number/null has its bit pattern masked into a bogus pointer and
/// dereferenced (segfault on `createHash('sha256').update(123)`). Returns the
/// validated value so the caller can decode it.
fn validate_update_data(args: &[f64]) -> f64 {
    let data = args
        .first()
        .copied()
        .unwrap_or_else(|| f64::from_bits(0x7FFC_0000_0000_0001));
    perry_runtime::validators::validate_string_or_buffer_view(
        data,
        "data",
        "of type string or an instance of Buffer, TypedArray, or DataView",
    );
    data
}

/// The input encoding of string data. As in Node's `update`, anything but the
/// name of an encoding is UTF-8.
unsafe fn update_encoding(encoding: f64) -> super::util::EncodingTag {
    super::util::string_from_jsvalue(encoding.to_bits())
        .and_then(|name| super::util::encoding_tag_from_name(&name.to_ascii_lowercase()))
        .unwrap_or(super::util::EncodingTag::Utf8)
}

/// node `validateEncoding`, which every crypto `update` runs on string
/// data before touching the state: hex of odd length is rejected (the stream
/// `write`/`end` path does not run it; there the hex decode just stops early).
pub(super) unsafe fn validate_update_encoding(data: f64, encoding: f64) {
    if !JSValue::from_bits(data.to_bits()).is_any_string() {
        return;
    }
    let Some(encoding) = super::util::string_from_jsvalue(encoding.to_bits()) else {
        return;
    };
    if !encoding.eq_ignore_ascii_case("hex") {
        return;
    }
    let length = perry_runtime::value::js_value_length_f64(data) as u32;
    if length % 2 != 0 {
        perry_runtime::validators::throw_invalid_arg_value(
            "encoding",
            &format!("is invalid for data of length {length}"),
            &format!("'{encoding}'"),
        );
    }
}

const UNDEFINED: f64 = f64::from_bits(0x7FFC_0000_0000_0001);

fn is_undefined(value: f64) -> bool {
    value.to_bits() == UNDEFINED.to_bits()
}

/// The arguments a fixed-arity prototype method received, without the
/// trailing `undefined`s the call padded it with, so the shared decoders see
/// the same slice the old variadic dispatch saw.
pub(super) fn passed_args(args: &[f64]) -> &[f64] {
    let mut len = args.len();
    while len > 0 && is_undefined(args[len - 1]) {
        len -= 1;
    }
    &args[..len]
}

pub(super) fn update_hash_state(state: &mut HashState, bytes: &[u8]) {
    match state {
        HashState::Sha1(x) => Sha256Digest::update(x, bytes),
        HashState::Sha224(x) => Sha256Digest::update(x, bytes),
        HashState::Sha256(x) => Sha256Digest::update(x, bytes),
        HashState::Sha2Wide(x) => x.update(bytes),
        HashState::Sha512_256(x) => Sha256Digest::update(x, bytes),
        HashState::Shake128(x) => shake::Update::update(x, bytes),
        HashState::Shake256(x) => shake::Update::update(x, bytes),
        HashState::Md5(x) => Md5Digest::update(x, bytes),
        HashState::Ripemd160(x) => Md5Digest::update(x, bytes),
    }
}

fn finalize_hash_state(
    state: Option<HashState>,
    output_len: Option<usize>,
    option_len: Option<usize>,
) -> Option<Vec<u8>> {
    Some(match state? {
        HashState::Sha1(x) => x.finalize().to_vec(),
        HashState::Sha224(x) => x.finalize().to_vec(),
        HashState::Sha256(x) => x.finalize().to_vec(),
        HashState::Sha2Wide(x) => x.finish().as_ref().to_vec(),
        HashState::Sha512_256(x) => x.finalize().to_vec(),
        HashState::Shake128(x) => {
            let mut out = vec![0u8; option_len.or(output_len).unwrap_or(16)];
            let mut reader = x.finalize_xof();
            reader.read(&mut out);
            out
        }
        HashState::Shake256(x) => {
            let mut out = vec![0u8; option_len.or(output_len).unwrap_or(32)];
            let mut reader = x.finalize_xof();
            reader.read(&mut out);
            out
        }
        HashState::Md5(x) => x.finalize().to_vec(),
        HashState::Ripemd160(x) => x.finalize().to_vec(),
    })
}

pub(super) fn update_hmac_state(state: &mut HmacState, bytes: &[u8]) {
    use hmac::Mac;
    match state {
        HmacState::Sha1(x) => Mac::update(x, bytes),
        HmacState::Sha224(x) => Mac::update(x, bytes),
        HmacState::Sha256(x) => Mac::update(x, bytes),
        HmacState::Sha2Wide(x) => x.update(bytes),
        HmacState::Sha512_256(x) => Mac::update(x, bytes),
        HmacState::Md5(x) => Mac::update(x, bytes),
        HmacState::Ripemd160(x) => Mac::update(x, bytes),
    }
}

fn finalize_hmac_state(state: Option<HmacState>) -> Vec<u8> {
    use hmac::Mac;
    match state {
        Some(HmacState::Sha1(x)) => x.finalize().into_bytes().to_vec(),
        Some(HmacState::Sha224(x)) => x.finalize().into_bytes().to_vec(),
        Some(HmacState::Sha256(x)) => x.finalize().into_bytes().to_vec(),
        Some(HmacState::Sha2Wide(x)) => x.sign().as_ref().to_vec(),
        Some(HmacState::Sha512_256(x)) => x.finalize().into_bytes().to_vec(),
        Some(HmacState::Md5(x)) => x.finalize().into_bytes().to_vec(),
        Some(HmacState::Ripemd160(x)) => x.finalize().into_bytes().to_vec(),
        None => Vec::new(),
    }
}

pub(super) fn latin1_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

#[derive(Clone)]
pub enum HashState {
    Sha1(Sha1),
    Sha224(Sha224),
    Sha256(Sha256),
    // The context owns the words, partial block and digest length. Both
    // wide algorithms and their HMACs use one CPU-dispatched provider.
    Sha2Wide(super::wide_digest::Context),
    Sha512_256(Sha512_256),
    Shake128(Shake128),
    Shake256(Shake256),
    Md5(Md5),
    Ripemd160(ripemd::Ripemd160),
}

/// The digest state `createHash(alg, options)` starts from, shared by the
/// handle path above and the handle-free chain path (`hash_chain.rs`, #11516)
/// so both accept exactly the same algorithms and options. An unsupported
/// algorithm throws node's `Error: Digest method not supported`.
pub(super) unsafe fn new_hash_state_or_throw(
    alg_ptr: i64,
    options_bits: f64,
) -> (HashState, Option<usize>) {
    let alg_bytes = name_bytes_from_ptr(alg_ptr);
    let alg = std::str::from_utf8(&alg_bytes)
        .unwrap_or("")
        .to_ascii_lowercase();
    let state = match alg.as_str() {
        "sha1" | "sha-1" | "rsa-sha1" => HashState::Sha1(Sha1::new()),
        "sha224" | "sha-224" | "rsa-sha224" => HashState::Sha224(Sha224::new()),
        "sha256" | "sha-256" | "rsa-sha256" => HashState::Sha256(Sha256::new()),
        "sha384" | "sha-384" | "rsa-sha384" => HashState::Sha2Wide(
            super::wide_digest::Context::new(super::wide_digest::Algorithm::Sha384),
        ),
        "sha512" | "sha-512" | "rsa-sha512" => HashState::Sha2Wide(
            super::wide_digest::Context::new(super::wide_digest::Algorithm::Sha512),
        ),
        "sha512-256" | "sha512_256" | "sha-512-256" => HashState::Sha512_256(Sha512_256::new()),
        "shake128" | "shake-128" => HashState::Shake128(Shake128::default()),
        "shake256" | "shake-256" => HashState::Shake256(Shake256::default()),
        "md5" | "rsa-md5" => HashState::Md5(Md5::new()),
        "ripemd160" | "ripemd-160" | "rmd160" | "rsa-ripemd160" => {
            HashState::Ripemd160(ripemd::Ripemd160::new())
        }
        _ => throw_plain_error("Digest method not supported"),
    };
    let output_len = uint32_option(options_bits, b"outputLength", "options.outputLength");
    (state, output_len.map(|length| length as usize))
}

/// Throw a plain `Error` with no `code`, as node's native crypto binding does
/// for `createHash` with an unknown algorithm.
fn throw_plain_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(msg))
}

/// Validate and decode the `(data, inputEncoding?)` arguments of a crypto
/// `update`. Shared with the chain path (#11516).
/// The consumer must not allocate in the JS heap, call JS, or reach a
/// safepoint. Only strings have an input encoding; byte views use their
/// visible span directly, just as Node's native update does.
pub(super) unsafe fn with_hash_update_bytes<R>(
    args: &[f64],
    consume: impl FnOnce(&[u8]) -> R,
) -> R {
    let data = validate_update_data(args);
    if JSValue::from_bits(data.to_bits()).is_any_string() {
        let tag = update_encoding(args.get(1).copied().unwrap_or(UNDEFINED));
        perry_runtime::string::with_string_value_bytes(data, |text| {
            consume(&perry_runtime::buffer::string_bytes_in_encoding(
                text, tag as i32,
            ))
        })
        .expect("a string has bytes")
    } else {
        use perry_runtime::buffer::bytes::{NotBytes, bytes, no_gc};
        no_gc(|scope| match bytes(data, scope) {
            Ok(bytes) => Ok(consume(bytes)),
            // A view that lost its memory has no bytes to add.
            Err(NotBytes::Detached) => Ok(consume(&[])),
            Err(_) => Err(()),
        })
        .unwrap_or_else(|()| super::util::throw_not_bytes(data, "data"))
    }
}

/// [`with_hash_update_bytes`] as owned bytes, after `validateEncoding`.
pub(super) unsafe fn update_bytes(args: &[f64]) -> Vec<u8> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(UNDEFINED);
    validate_update_encoding(arg(0), arg(1));
    with_hash_update_bytes(args, <[u8]>::to_vec)
}

/// `hash.digest(outputEncoding?)` on a taken state. Shared with the chain
/// path (#11516). `None` state means "already finalized"; callers throw
/// `ERR_CRYPTO_HASH_FINALIZED` before reaching here.
pub(super) unsafe fn hash_digest_value(
    state: Option<HashState>,
    output_len: Option<usize>,
    enc: super::hash_chain::DigestEncoding,
) -> f64 {
    let Some(digest) = finalize_hash_state(state, output_len, enc.output_len) else {
        return f64::from_bits(0x7FFC_0000_0000_0001);
    };
    enc.output(&digest)
}

/// `hmac.digest(outputEncoding?)` on a taken state. A finalized HMAC digests
/// to an empty value in the requested shape, as node does. Shared with the
/// chain path (#11516).
pub(super) unsafe fn hmac_digest_value(
    state: Option<HmacState>,
    enc: super::hash_chain::DigestEncoding,
) -> f64 {
    match state {
        Some(state) => enc.output(&finalize_hmac_state(Some(state))),
        None => enc.empty(),
    }
}

pub enum HmacState {
    Sha1(hmac::Hmac<Sha1>),
    Sha224(hmac::Hmac<Sha224>),
    Sha256(hmac::Hmac<Sha256>),
    Sha2Wide(super::wide_digest::HmacContext),
    Sha512_256(hmac::Hmac<Sha512_256>),
    Md5(hmac::Hmac<Md5>),
    Ripemd160(hmac::Hmac<ripemd::Ripemd160>),
}

/// The MAC state `createHmac(alg, key)` starts from, shared by the handle
/// path above and the handle-free chain path (`hash_chain.rs`, #11516). An
/// unsupported algorithm throws node's
/// `TypeError [ERR_CRYPTO_INVALID_DIGEST]: Invalid digest: <alg>`.
pub(super) unsafe fn new_hmac_state_or_throw(alg_ptr: i64, key: Zeroizing<Vec<u8>>) -> HmacState {
    let state = new_hmac_state(alg_ptr, &key);
    // A throw skips destructors.
    drop(key);
    match state {
        Some(state) => state,
        None => {
            let alg_bytes = super::util::name_argument(alg_ptr, "hmac");
            let alg = String::from_utf8_lossy(&alg_bytes);
            perry_runtime::fs::validate::throw_type_error_with_code(
                &format!("Invalid digest: {alg}"),
                "ERR_CRYPTO_INVALID_DIGEST",
            )
        }
    }
}

unsafe fn new_hmac_state(alg_ptr: i64, key: &[u8]) -> Option<HmacState> {
    use hmac::KeyInit;
    let alg_bytes = name_bytes_from_ptr(alg_ptr);
    let alg = std::str::from_utf8(&alg_bytes)
        .unwrap_or("")
        .to_ascii_lowercase();
    let state = match alg.as_str() {
        "sha1" | "sha-1" | "rsa-sha1" => match hmac::Hmac::<Sha1>::new_from_slice(key) {
            Ok(m) => HmacState::Sha1(m),
            Err(_) => return None,
        },
        "sha224" | "sha-224" | "rsa-sha224" => match hmac::Hmac::<Sha224>::new_from_slice(key) {
            Ok(m) => HmacState::Sha224(m),
            Err(_) => return None,
        },
        "sha256" | "sha-256" | "rsa-sha256" => match hmac::Hmac::<Sha256>::new_from_slice(key) {
            Ok(m) => HmacState::Sha256(m),
            Err(_) => return None,
        },
        "sha384" | "sha-384" | "rsa-sha384" => HmacState::Sha2Wide(
            super::wide_digest::HmacContext::new(super::wide_digest::Algorithm::Sha384, key),
        ),
        "sha512" | "sha-512" | "rsa-sha512" => HmacState::Sha2Wide(
            super::wide_digest::HmacContext::new(super::wide_digest::Algorithm::Sha512, key),
        ),
        "sha512-256" | "sha512_256" | "sha-512-256" => {
            match hmac::Hmac::<Sha512_256>::new_from_slice(key) {
                Ok(m) => HmacState::Sha512_256(m),
                Err(_) => return None,
            }
        }
        "md5" | "rsa-md5" => match hmac::Hmac::<Md5>::new_from_slice(key) {
            Ok(m) => HmacState::Md5(m),
            Err(_) => return None,
        },
        "ripemd160" | "ripemd-160" | "rmd160" | "rsa-ripemd160" => {
            match hmac::Hmac::<ripemd::Ripemd160>::new_from_slice(key) {
                Ok(m) => HmacState::Ripemd160(m),
                Err(_) => return None,
            }
        }
        _ => return None,
    };
    Some(state)
}

// ---------------------------------------------------------------------------
// The two families.
// ---------------------------------------------------------------------------

/// The payload of a `Hash`.
pub struct HashPayload {
    /// `Some` until `digest()` or the stream's `end()` finalizes it.
    state: Option<HashState>,
    output_len: Option<usize>,
    /// The finalized digest. node's native handle keeps it, so the first
    /// `digest()` after the stream ended, or an `end()` after `digest()`,
    /// still yields it.
    digest: Option<Vec<u8>>,
    /// `digest()` was called: every later `update` / `digest` / `copy`
    /// throws `ERR_CRYPTO_HASH_FINALIZED`. The stream's `end()` does not set it.
    finalized: bool,
    stream_out: Vec<u8>,
}
/// Digest state and buffers of its own.
impl perry_runtime::native_payload::Payload for HashPayload {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Leaf;
}

impl HashPayload {
    fn new(state: HashState, output_len: Option<usize>) -> Self {
        Self {
            state: Some(state),
            output_len,
            digest: None,
            finalized: false,
            stream_out: Vec::new(),
        }
    }

    /// Finalize the hasher (once) and return the digest.
    fn close_digest(&mut self) -> Vec<u8> {
        if let Some(state) = self.state.take() {
            let bytes = finalize_hash_state(Some(state), self.output_len, None).unwrap_or_default();
            self.digest = Some(bytes.clone());
            return bytes;
        }
        self.digest.clone().unwrap_or_default()
    }
}

/// The payload of an `Hmac`. `digest()` and the stream's `end()` both
/// finalize it.
pub struct HmacPayload {
    state: Option<HmacState>,
    // The native state is consumed before push, but a reentrant update
    // sees the JS finalized flag only after push returns.
    finalized: bool,
    stream_out: Vec<u8>,
}
/// Digest state and buffers of its own.
impl perry_runtime::native_payload::Payload for HmacPayload {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Leaf;
}

/// `crypto.Hash` / `crypto.Hmac` are node's deprecate() wrappers; the real
/// constructors are the internal `Hash` / `Hmac` (`#Hash` / `#Hmac`), whose
/// prototype the wrappers share. Instances are born on that prototype, so
/// `h.constructor` is the internal constructor, as in node.
pub(super) static HASH_FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: CRYPTO_HASH,
    name: "Hash",
    constructor_export: Some(("crypto", "#Hash")),
    constructor_length: 2,
    links_owner: false,
    install_prototype: install_hash_prototype,
};

pub(super) static HMAC_FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: CRYPTO_HMAC,
    name: "Hmac",
    constructor_export: Some(("crypto", "#Hmac")),
    constructor_length: 3,
    links_owner: false,
    install_prototype: install_hmac_prototype,
};

/// The payload of a `Mac` (`crypto.createMac`). `final()`, `end()` and a
/// failed update finalize it.
pub struct MacPayload {
    context: Option<super::mac::MacContext>,
    stream_out: Vec<u8>,
}
/// Digest state and buffers of its own.
impl perry_runtime::native_payload::Payload for MacPayload {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Leaf;
}

/// node does not export `Mac`; instances are born on the internal `#Mac`
/// constructor's prototype.
pub(super) static MAC_FAMILY: NativePayloadFamily = NativePayloadFamily {
    class_id: CRYPTO_MAC,
    name: "Mac",
    constructor_export: Some(("crypto", "#Mac")),
    constructor_length: 3,
    links_owner: false,
    install_prototype: install_mac_prototype,
};

macro_rules! builtin {
    ($body:path, $n:tt) => {
        perry_runtime::fn_info!($body, $n; with_declared($n), with_flags(perry_runtime::closure::FN_BUILTIN))
    };
}

// R-TOP-HOLDS (node 26 lib/internal/crypto/hash.js): `update(data, enc)`
// validates the encoding and takes a string or ArrayBufferView (a TypeError
// that describes anything else), feeds the native state and returns `this`;
// `digest(enc)` converts a truthy encoding with `${enc}` and returns a string
// or a fresh Buffer; `copy(options)` is `new Hash(this, options)`: it reads
// options.outputLength and keeps the options as `_options`. None of them
// calls program code beyond that conversion or keeps an argument elsewhere.
fn install_hash_prototype(proto: &mut PayloadPrototype) {
    proto.data("copy", native_payload::ordinary_function("copy", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype.copy", effects = { reads(field(arg(0), outputLength)); coerce(field(arg(0), outputLength), ShallowInspect); stores(fresh); returns(fresh("node:crypto.Hash.prototype", fields = {_options: arg(0)})) })] export crate::crypto::hash_handles::hash_copy_thunk, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1), true, true, true);
    proto.data("_transform", native_payload::ordinary_function("_transform", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype._transform")] export crate::crypto::hash_handles::digest_transform, 3; with_declared(3), with_flags(perry_runtime::closure::FN_BUILTIN)), 3), true, true, true);
    proto.data("_flush", native_payload::ordinary_function("_flush", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype._flush")] export crate::crypto::hash_handles::digest_flush, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1), true, true, true);
    proto.data("update", native_payload::ordinary_function("update", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype.update", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); returns(this) })] export crate::crypto::hash_handles::hash_update_thunk, 2; with_declared(2), with_flags(perry_runtime::closure::FN_BUILTIN)), 2), true, true, true);
    proto.data("digest", native_payload::ordinary_function("digest", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype.digest", effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) })] export crate::crypto::hash_handles::hash_digest_thunk, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1), true, true, true);
}

// R-TOP-HOLDS: Hmac's `update` and `digest` are Hash's (a finalized Hmac
// digests to an empty string or Buffer instead of throwing).
fn install_hmac_prototype(proto: &mut PayloadPrototype) {
    proto.data("update", native_payload::ordinary_function("update", perry_runtime::fn_info!(#[realm("node:crypto.Hmac.prototype.update", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); returns(this) })] export crate::crypto::hash_handles::hmac_update_thunk, 2; with_declared(2), with_flags(perry_runtime::closure::FN_BUILTIN)), 2), true, true, true);
    proto.data("digest", native_payload::ordinary_function("digest", perry_runtime::fn_info!(#[realm("node:crypto.Hmac.prototype.digest", effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) })] export crate::crypto::hash_handles::hmac_digest_thunk, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1), true, true, true);
    proto.data("_flush", native_payload::ordinary_function("_flush", perry_runtime::fn_info!(#[realm("node:crypto.Hmac.prototype._flush")] export crate::crypto::hash_handles::hmac_flush, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1), true, true, true);
    let hash = native_payload::prototype_value(&HASH_FAMILY);
    proto.data(
        "_transform",
        digest_member(hash, "_transform"),
        true,
        true,
        true,
    );
}

fn install_mac_prototype(proto: &mut PayloadPrototype) {
    proto.method("update", builtin!(mac_update_thunk, 2), 2);
    proto.method("final", builtin!(mac_final_thunk, 1), 1);
}

#[derive(Clone, Copy)]
enum DigestKind {
    Hash,
    Hmac,
    Mac,
}

/// node's own enumerable properties of a fresh Hash / Hmac: `_options` (the
/// options argument, `undefined` when none was passed).
fn digest_object<T: StreamPayload>(
    family: &'static NativePayloadFamily,
    payload: T,
    options: f64,
) -> f64 {
    // The family prototype sits under LazyTransform -> Transform only once
    // the crypto module's constructor attach is installed, and a program can
    // reach `createHash` without touching the namespace.
    unsafe { js_nm_install_crypto() };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let bytes = std::mem::size_of::<T>();
    let object = scope.root_nanbox_f64(native_payload::alloc_stream(
        family,
        payload,
        bytes,
        &[(b"_options", options.get_nanbox_f64())],
    ));
    perry_runtime::native_payload_stream_abi::js_perry_stream_init_transform(
        object.get_nanbox_f64(),
        options.get_nanbox_f64(),
    );
    object.get_nanbox_f64()
}

unsafe extern "C" {
    fn js_nm_install_crypto();
}

fn throw_digest_already_called() -> ! {
    perry_runtime::fs::validate::throw_error_with_code(
        "Digest already called",
        "ERR_CRYPTO_HASH_FINALIZED",
    )
}

/// `crypto.createHash(alg)` — a new `Hash`. An unsupported algorithm throws
/// node's `Error: Digest method not supported`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_create_hash(alg_ptr: i64) -> f64 {
    js_crypto_create_hash_options(alg_ptr, UNDEFINED)
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_create_hash_options(
    alg_ptr: i64,
    options_bits: f64,
) -> f64 {
    let (state, output_len) = new_hash_state_or_throw(alg_ptr, options_bits);
    digest_object(
        &HASH_FAMILY,
        HashPayload::new(state, output_len),
        options_bits,
    )
}

/// `crypto.createMac(algorithm, key, options)` — a new `Mac`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_create_mac(
    algorithm: f64,
    key: f64,
    options: f64,
) -> f64 {
    let context = super::mac::MacContext::create(algorithm, key, options);
    digest_object(
        &MAC_FAMILY,
        MacPayload {
            context: Some(context),
            stream_out: Vec::new(),
        },
        options,
    )
}

/// `crypto.createHmac(alg, key)` — a new `Hmac`. An unsupported algorithm
/// throws node's `ERR_CRYPTO_INVALID_DIGEST`.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_create_hmac(alg_ptr: i64, key_ptr: i64) -> f64 {
    let state = new_hmac_state_or_throw(alg_ptr, secret_bytes_from_ptr(key_ptr));
    hmac_object(state, UNDEFINED)
}

/// `crypto.createHmac(alg, key, options)`: `options.encoding` is the encoding of
/// a string key. Checks its arguments in node's order.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_create_hmac_options(
    alg: f64,
    key: f64,
    options: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let alg = scope.root_nanbox_f64(alg);
    let key = scope.root_nanbox_f64(key);
    let options = scope.root_nanbox_f64(options);
    perry_runtime::validators::validate_string(alg.get_nanbox_f64(), "hmac");
    let encoding = encoding_option(options.get_nanbox_f64());
    let key = key.get_nanbox_f64();
    perry_runtime::validators::js_runtime_validate_crypto_key_arg(key, b"key".as_ptr(), 3);
    let encoding = string_encoding(key, encoding);
    let state = new_hmac_state_or_throw(
        perry_runtime::value::js_ffi_arg_ptr(alg.get_nanbox_f64()),
        key_argument_bytes(key, encoding),
    );
    hmac_object(state, options.get_nanbox_f64())
}

fn hmac_object(state: HmacState, options: f64) -> f64 {
    digest_object(
        &HMAC_FAMILY,
        HmacPayload {
            state: Some(state),
            finalized: false,
            stream_out: Vec::new(),
        },
        options,
    )
}

/// Feed `bytes` to an open payload. False when the receiver is foreign.
unsafe fn feed(this: f64, kind: DigestKind, bytes: &[u8]) -> bool {
    match kind {
        DigestKind::Hash => match native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY) {
            Ok(p) => {
                if let Some(state) = p.state.as_mut() {
                    update_hash_state(state, bytes);
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        },
        DigestKind::Hmac => match native_payload::payload_mut::<HmacPayload>(this, &HMAC_FAMILY) {
            Ok(p) => {
                if let Some(state) = p.state.as_mut() {
                    update_hmac_state(state, bytes);
                    true
                } else {
                    false
                }
            }
            Err(_) => false,
        },
        DigestKind::Mac => match native_payload::payload_mut::<MacPayload>(this, &MAC_FAMILY) {
            Ok(p) => {
                if p.context
                    .as_mut()
                    .is_some_and(|context| !context.update(bytes))
                {
                    p.context = None;
                }
                true
            }
            Err(_) => false,
        },
    }
}

/// Finalize the payload as its `digest()` / `final()` method does and return
/// the digest bytes (`None` for a foreign receiver or a finalized Mac). The
/// payload stays: the stream side still reads it.
unsafe fn finish(this: f64, kind: DigestKind) -> Option<Vec<u8>> {
    match kind {
        DigestKind::Hash => {
            let p = native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY).ok()?;
            p.finalized = true;
            Some(p.close_digest())
        }
        DigestKind::Hmac => {
            let p = native_payload::payload_mut::<HmacPayload>(this, &HMAC_FAMILY).ok()?;
            p.finalized = true;
            Some(finalize_hmac_state(p.state.take()))
        }
        DigestKind::Mac => {
            let p = native_payload::payload_mut::<MacPayload>(this, &MAC_FAMILY).ok()?;
            p.context.take().map(super::mac::MacContext::finish)
        }
    }
}

/// `Closed` once the family's method finalized the payload: `digest()` for a
/// Hash; `digest()`, `final()` or the stream's `end()` for an Hmac or Mac.
fn payload_state(this: f64, kind: DigestKind) -> Result<(), PayloadMiss> {
    unsafe {
        match kind {
            DigestKind::Hash => native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY)
                .and_then(|p| (!p.finalized).then_some(()).ok_or(PayloadMiss::Closed)),
            DigestKind::Hmac => native_payload::payload_mut::<HmacPayload>(this, &HMAC_FAMILY)
                .and_then(|p| (!p.finalized).then_some(()).ok_or(PayloadMiss::Closed)),
            DigestKind::Mac => native_payload::payload_mut::<MacPayload>(this, &MAC_FAMILY)
                .and_then(|p| p.context.as_ref().map(|_| ()).ok_or(PayloadMiss::Closed)),
        }
    }
}

extern "C" fn hash_update_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    data: f64,
    enc: f64,
) -> f64 {
    digest_update(this.as_f64(), DigestKind::Hash, data, enc)
}

extern "C" fn hmac_update_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    data: f64,
    enc: f64,
) -> f64 {
    digest_update(this.as_f64(), DigestKind::Hmac, data, enc)
}

/// `update(data, inputEncoding?)` returns `this`. After `digest()` both
/// families throw `ERR_CRYPTO_HASH_FINALIZED` (#2944 / #2945).
fn digest_update(this: f64, kind: DigestKind, data: f64, enc: f64) -> f64 {
    match payload_state(this, kind) {
        Err(PayloadMiss::Foreign) => return UNDEFINED,
        Err(PayloadMiss::Closed) => throw_finalized(kind),
        Ok(()) => {}
    }
    let args = [data, enc];
    unsafe { validate_update_encoding(data, enc) };
    // A stream can consume the native state before JS marks it finalized.
    let ok = unsafe { with_hash_update_bytes(passed_args(&args), |bytes| feed(this, kind, bytes)) };
    if !ok {
        perry_runtime::fs::validate::throw_error_with_code(
            "Hash update failed",
            "ERR_CRYPTO_HASH_UPDATE_FAILED",
        );
    }
    this
}

fn throw_finalized(kind: DigestKind) -> ! {
    match kind {
        DigestKind::Mac => perry_runtime::fs::validate::throw_error_with_code(
            "MAC already finalized",
            "ERR_CRYPTO_MAC_FINALIZED",
        ),
        _ => throw_digest_already_called(),
    }
}

extern "C" fn mac_update_thunk(_c: *const ClosureHeader, this: JsThis, data: f64, enc: f64) -> f64 {
    let this = this.as_f64();
    match payload_state(this, DigestKind::Mac) {
        Err(PayloadMiss::Foreign) => return UNDEFINED,
        Err(PayloadMiss::Closed) => throw_finalized(DigestKind::Mac),
        Ok(()) => {}
    }
    unsafe {
        validate_update_encoding(data, enc);
        mac_feed(this, data, enc);
    }
    this
}

/// Feed `data` to an open Mac. A string is decoded per `inputEncoding`, which
/// is validated first (node ignores it for byte views); a failed provider
/// update drops the context and throws.
unsafe fn mac_feed(this: f64, data: f64, enc: f64) {
    let data = validate_update_data(&[data]);
    let bytes = match super::util::js_string_bytes(data.to_bits()) {
        Some(text) => {
            let tag = super::mac::mac_encoding(enc, "inputEncoding", false)
                .unwrap_or(super::util::EncodingTag::Utf8);
            super::util::decode_string_bytes_with_tag(&text, tag)
        }
        None => super::util::argument_bytes(data),
    };
    feed(this, DigestKind::Mac, &bytes);
    if payload_state(this, DigestKind::Mac).is_err() {
        super::mac::throw_openssl_error(("ERR_CRYPTO_OPERATION_FAILED", "MAC update failed"));
    }
}

/// A Mac tag as `final()` returns it: a Buffer, or encoded per `tag`.
unsafe fn mac_tag_value(tag_bytes: &[u8], tag: Option<super::util::EncodingTag>) -> f64 {
    match tag {
        Some(tag) => super::util::encode_bytes_with_tag(tag_bytes, tag),
        None => f64::from_bits(
            JSValue::pointer(super::util::alloc_buffer_from_slice(tag_bytes) as *const u8).bits(),
        ),
    }
}

/// `mac.final(enc?)`: the tag as a Buffer, or encoded. Any later `update` or
/// `final` throws `ERR_CRYPTO_MAC_FINALIZED`.
extern "C" fn mac_final_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    let this = this.as_f64();
    match payload_state(this, DigestKind::Mac) {
        Err(PayloadMiss::Foreign) => return UNDEFINED,
        Err(PayloadMiss::Closed) => throw_finalized(DigestKind::Mac),
        Ok(()) => {}
    }
    let encoding = unsafe { super::mac::mac_encoding(enc, "outputEncoding", true) };
    let tag = unsafe { finish(this, DigestKind::Mac) }.unwrap_or_default();
    unsafe { mac_tag_value(&tag, encoding) }
}

extern "C" fn hash_digest_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    match payload_state(this.get_nanbox_f64(), DigestKind::Hash) {
        Err(PayloadMiss::Foreign) => return UNDEFINED,
        Err(PayloadMiss::Closed) => throw_digest_already_called(),
        Ok(()) => {}
    }
    let encoding = unsafe { super::hash_chain::DigestEncoding::from_argument(enc) };
    // The conversion can run a `toString` that finalizes this hash.
    let this = this.get_nanbox_f64();
    if payload_state(this, DigestKind::Hash).is_err() {
        throw_digest_already_called();
    }
    let digest = unsafe { finish(this, DigestKind::Hash) };
    unsafe { encoding.output(&digest.unwrap_or_default()) }
}

/// `hmac.digest(enc?)`. node keeps a second `digest()` idempotent in shape:
/// an empty string for an encoded digest, an empty Buffer otherwise.
extern "C" fn hmac_digest_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    match payload_state(this.get_nanbox_f64(), DigestKind::Hmac) {
        Err(PayloadMiss::Foreign) => return UNDEFINED,
        Err(PayloadMiss::Closed) => {
            return unsafe { super::hash_chain::DigestEncoding::of_used_hmac(enc) };
        }
        Ok(()) => {}
    }
    let encoding = unsafe { super::hash_chain::DigestEncoding::from_argument(enc) };
    // The conversion can run a `toString` that finalizes this Hmac.
    let this = this.get_nanbox_f64();
    if payload_state(this, DigestKind::Hmac).is_err() {
        return unsafe { encoding.empty() };
    }
    let digest = unsafe { finish(this, DigestKind::Hmac) }.unwrap_or_default();
    unsafe { encoding.output(&digest) }
}

/// `hash.copy()` (#1369): an independent Hash whose state is a snapshot of
/// this one. A finalized hash throws `ERR_CRYPTO_HASH_FINALIZED`.
extern "C" fn hash_copy_thunk(_c: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    let this = this.as_f64();
    let snapshot = unsafe { native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY) }
        .map(|p| (p.state.clone().filter(|_| !p.finalized), p.output_len));
    match snapshot {
        Err(PayloadMiss::Foreign) => UNDEFINED,
        Err(PayloadMiss::Closed) | Ok((None, _)) => throw_digest_already_called(),
        Ok((Some(state), output_len)) => {
            digest_object(&HASH_FAMILY, HashPayload::new(state, output_len), options)
        }
    }
}

// ---------------------------------------------------------------------------
// The stream side (node's LazyTransform `_transform` / `_flush`). A Hash, Hmac
// or Mac is an ordinary runtime Transform whose writes reach the family's step
// through its payload hooks (`native_hooks.rs`): a written chunk is the
// handle's update, `end()` its digest, pushed before `end()` returns as node's
// synchronous `_flush` does. The stream state is built on first stream use,
// so a digest used only through `update()` / `digest()` never builds one.
// ---------------------------------------------------------------------------

use perry_runtime::native_payload::{
    StepIn, StepOut, StepStatus, StepTiming, StreamHooks, StreamKind, StreamOp, StreamPayload,
};

fn digest_member(owner: f64, name: &str) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    perry_runtime::object::js_object_get_field_by_name_f64(
        perry_runtime::value::js_nanbox_get_pointer(owner.get_nanbox_f64()) as *const _,
        key,
    )
}

// A direct call (including super) completes the supplied callback. Only
// write/end own the stream's pending write and finish bookkeeping.
extern "C" fn digest_transform(
    _: *const ClosureHeader,
    this: JsThis,
    chunk: f64,
    encoding: f64,
    callback: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let callback = scope.root_nanbox_f64(callback);
    let kind = if native_payload::is_instance(this.as_f64(), &HASH_FAMILY) {
        DigestKind::Hash
    } else {
        native_payload::require_brand(this, &HMAC_FAMILY);
        DigestKind::Hmac
    };
    unsafe {
        let ok = with_hash_update_bytes(passed_args(&[chunk, encoding]), |bytes| {
            feed(owner.get_nanbox_f64(), kind, bytes)
        });
        let error = (!ok).then(|| digest_stream_error(owner.get_nanbox_f64(), UPDATE_FAILED_CODE));
        let result = perry_runtime::closure::call_value(
            callback.get_nanbox_f64(),
            JsThis::from_f64(UNDEFINED),
            error.as_slice(),
        );
        if ok { UNDEFINED } else { result }
    }
}

extern "C" fn digest_flush(_: *const ClosureHeader, this: JsThis, callback: f64) -> f64 {
    flush_digest(this, callback, false)
}

extern "C" fn hmac_flush(_: *const ClosureHeader, this: JsThis, callback: f64) -> f64 {
    flush_digest(this, callback, true)
}

// Both methods can be borrowed. The receiver supplies the digest, but only
// Hmac.prototype._flush sets the JS finalized flag (Node DEP0206).
fn flush_digest(this: JsThis, callback: f64, finalize: bool) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(this.as_f64());
    let callback = scope.root_nanbox_f64(callback);
    let hash = native_payload::is_instance(this.as_f64(), &HASH_FAMILY);
    if !hash {
        native_payload::require_brand(this, &HMAC_FAMILY);
    }
    let push = scope.root_nanbox_f64(digest_member(owner.get_nanbox_f64(), "push"));
    let receiver = owner.get_nanbox_f64();
    let digest = unsafe {
        if hash {
            native_payload::payload_mut::<HashPayload>(receiver, &HASH_FAMILY)
                .map(|p| p.close_digest())
        } else {
            native_payload::payload_mut::<HmacPayload>(receiver, &HMAC_FAMILY)
                .map(|p| finalize_hmac_state(p.state.take()))
        }
    }
    .unwrap_or_default();
    unsafe {
        let buffer = perry_runtime::value::js_nanbox_pointer(super::util::alloc_buffer_from_slice(
            &digest,
        ) as i64);
        perry_runtime::closure::call_value(
            push.get_nanbox_f64(),
            JsThis::from_f64(owner.get_nanbox_f64()),
            &[buffer],
        );
        if finalize {
            let receiver = owner.get_nanbox_f64();
            if let Ok(p) = native_payload::payload_mut::<HashPayload>(receiver, &HASH_FAMILY) {
                p.finalized = true;
            } else if let Ok(p) = native_payload::payload_mut::<HmacPayload>(receiver, &HMAC_FAMILY)
            {
                p.finalized = true;
            }
        }
        perry_runtime::closure::call_value(
            callback.get_nanbox_f64(),
            JsThis::from_f64(UNDEFINED),
            &[],
        );
    }
    UNDEFINED
}

/// node's native update on a finalized Hash / Hmac.
const UPDATE_FAILED_CODE: u32 = 1;
const MAC_FINALIZED_CODE: u32 = 2;
const MAC_UPDATE_FAILED_CODE: u32 = 3;

macro_rules! digest_stream_hooks {
    ($payload:ty, $hooks:ident, $step:ident) => {
        impl StreamPayload for $payload {
            const HOOKS: &'static StreamHooks = &$hooks;
        }

        static $hooks: StreamHooks = StreamHooks {
            kind: StreamKind::TRANSFORM,
            timing: StepTiming::INLINE,
            lazy: true,
            step: $step,
            error: digest_stream_error,
            release: digest_stream_release,
            after_step: None,
        };
    };
}

digest_stream_hooks!(HashPayload, HASH_STREAM_HOOKS, hash_stream_step);
digest_stream_hooks!(HmacPayload, HMAC_STREAM_HOOKS, hmac_stream_step);
digest_stream_hooks!(MacPayload, MAC_STREAM_HOOKS, mac_stream_step);

unsafe fn step_input(op: &StepIn) -> &[u8] {
    if op.input.is_null() || op.len == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(op.input, op.len)
    }
}

/// Publish one step's result: `Ok` bytes are its output (kept in the
/// payload's `scratch` until the runner copies them), `Err` its error code.
fn report_step(
    scratch: &mut Vec<u8>,
    op: &StepIn,
    out: &mut StepOut,
    result: Result<Vec<u8>, u32>,
    payload_bytes: usize,
) {
    if op.op == StreamOp::WRITE {
        out.consumed = op.len;
    }
    match result {
        Ok(bytes) => {
            *scratch = bytes;
            out.status = if op.op == StreamOp::FINAL {
                StepStatus::ENDED
            } else {
                StepStatus::NEED_INPUT
            };
        }
        Err(code) => {
            scratch.clear();
            out.status = StepStatus::ERROR;
            out.code = code;
        }
    }
    out.out = scratch.as_ptr();
    out.out_len = scratch.len();
    out.external_bytes = payload_bytes + scratch.capacity();
}

unsafe extern "C" fn hash_stream_step(payload: *mut c_void, op: &StepIn, out: &mut StepOut) {
    let p = &mut *(payload as *mut HashPayload);
    let result = match op.op {
        StreamOp::WRITE => match p.state.as_mut() {
            Some(state) => {
                update_hash_state(state, step_input(op));
                Ok(Vec::new())
            }
            None => Err(UPDATE_FAILED_CODE),
        },
        StreamOp::FINAL => Ok(p.close_digest()),
        _ => Ok(Vec::new()),
    };
    report_step(
        &mut p.stream_out,
        op,
        out,
        result,
        std::mem::size_of::<HashPayload>(),
    );
}

unsafe extern "C" fn hmac_stream_step(payload: *mut c_void, op: &StepIn, out: &mut StepOut) {
    let p = &mut *(payload as *mut HmacPayload);
    let result = match op.op {
        StreamOp::WRITE => match p.state.as_mut() {
            Some(state) => {
                update_hmac_state(state, step_input(op));
                Ok(Vec::new())
            }
            None => Err(UPDATE_FAILED_CODE),
        },
        // A finalized Hmac digests to nothing, so its stream ends with no data.
        StreamOp::FINAL => {
            p.finalized = true;
            Ok(finalize_hmac_state(p.state.take()))
        }
        _ => Ok(Vec::new()),
    };
    report_step(
        &mut p.stream_out,
        op,
        out,
        result,
        std::mem::size_of::<HmacPayload>(),
    );
}

unsafe extern "C" fn mac_stream_step(payload: *mut c_void, op: &StepIn, out: &mut StepOut) {
    let p = &mut *(payload as *mut MacPayload);
    let result = match (op.op, p.context.as_mut()) {
        (StreamOp::WRITE, Some(context)) => {
            if context.update(step_input(op)) {
                Ok(Vec::new())
            } else {
                p.context = None;
                Err(MAC_UPDATE_FAILED_CODE)
            }
        }
        (StreamOp::FINAL, Some(_)) => Ok(p
            .context
            .take()
            .map(super::mac::MacContext::finish)
            .unwrap_or_default()),
        (StreamOp::WRITE | StreamOp::FINAL, None) => Err(MAC_FINALIZED_CODE),
        _ => Ok(Vec::new()),
    };
    report_step(
        &mut p.stream_out,
        op,
        out,
        result,
        std::mem::size_of::<MacPayload>(),
    );
}

/// node's error for a failed step, as its native handle raises it.
unsafe extern "C" fn digest_stream_error(_owner: f64, code: u32) -> f64 {
    let (message, error_code) = match code {
        MAC_FINALIZED_CODE => ("MAC already finalized", "ERR_CRYPTO_MAC_FINALIZED"),
        MAC_UPDATE_FAILED_CODE => ("MAC update failed", "ERR_CRYPTO_OPERATION_FAILED"),
        _ => ("Hash update failed", "ERR_CRYPTO_HASH_UPDATE_FAILED"),
    };
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, error_code);
    perry_runtime::value::js_nanbox_pointer(
        perry_runtime::error::js_error_new_with_message(msg) as i64
    )
}

/// `destroy()` (including autoDestroy after `end`) keeps the digest state:
/// node's `digest()` still answers on a destroyed Hash. Only the step scratch
/// is released.
unsafe extern "C" fn digest_stream_release(owner: f64) {
    unsafe fn release<T: 'static>(
        owner: f64,
        family: &'static NativePayloadFamily,
        scratch: impl FnOnce(&mut T) -> &mut Vec<u8>,
    ) -> bool {
        let Ok(p) = native_payload::payload_mut::<T>(owner, family) else {
            return false;
        };
        *scratch(p) = Vec::new();
        native_payload::set_external_bytes(owner, family, std::mem::size_of::<T>());
        true
    }
    let _ = release::<HashPayload>(owner, &HASH_FAMILY, |p| &mut p.stream_out)
        || release::<HmacPayload>(owner, &HMAC_FAMILY, |p| &mut p.stream_out)
        || release::<MacPayload>(owner, &MAC_FAMILY, |p| &mut p.stream_out);
}

/// The internal `Hash` / `Hmac` constructor export was created: install the
/// family methods on its prototype now, so `crypto.Hash.prototype.update`
/// exists before the first `createHash`.
pub(super) fn adopt_digest_prototype(family: &'static NativePayloadFamily, proto: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let proto = scope.root_nanbox_f64(proto);
    if !JSValue::from_bits(proto.get_nanbox_u64()).is_pointer() {
        return;
    }
    native_payload::adopt_prototype(
        family,
        perry_runtime::value::js_nanbox_get_pointer(proto.get_nanbox_f64())
            as *mut perry_runtime::object::ObjectHeader,
    );
}

#[cfg(test)]
#[path = "hash_handles_stream_tests.rs"]
mod stream_step_tests;

#[cfg(test)]
mod string_argument_tests {
    use super::*;

    #[test]
    fn a_lone_surrogate_is_replaced_and_bytes_are_kept() {
        let text = b"a\xed\xa0\x80b";
        unsafe {
            let string = js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64;
            assert_eq!(utf8_bytes_from_ptr(string), "a\u{fffd}b".as_bytes());
            assert_eq!(bytes_from_ptr(string), text);
            let buffer = alloc_buffer_from_slice(text) as i64;
            assert_eq!(utf8_bytes_from_ptr(buffer), text);
            // `null` and `undefined` unbox to these.
            for absent in [0, 1, 2] {
                assert!(name_bytes_from_ptr(absent).is_empty());
            }
        }
    }
}
