//! `crypto.Hash` / `crypto.Hmac`: ordinary objects that own their digest
//! state (#11919 P0, `perry_runtime::native_payload`).
//!
//! `createHash` / `createHmac` return a `GC_TYPE_OBJECT` of the family's class
//! id whose prototype carries `update` / `digest` / `copy` and the small
//! stream surface (`write` / `end` / `on` / `pipe` / `setEncoding`). The
//! hasher lives in the object's native payload; `digest()` / `end()` close it,
//! which drops it at once, and a Hash that is never digested is dropped by the
//! collection that finds it dead. Stream listeners and pipe destinations are
//! JS values, so they live in the object's hidden JS-state object, never in
//! the payload, and the stream's events are delivered by a `process.nextTick`
//! closure that holds the object.
//!
//! The handle-free chain path (`hash_chain.rs`, #11516) shares the digest
//! helpers below and allocates no object at all.

use super::*;
use perry_runtime::closure::{js_closure_call0, js_closure_call1, ClosureHeader, JsThis};
use perry_runtime::native_class_ids::{CRYPTO_HASH, CRYPTO_HMAC, CRYPTO_MAC};
use perry_runtime::native_payload::{self, NativePayloadFamily, PayloadMiss, PayloadPrototype};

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

/// node `validateEncoding`, which `hash.update`/`hmac.update` run on string
/// data before touching the state: hex of odd length is rejected (the stream
/// `write`/`end` path does not run it; there the hex decode just stops early).
pub(super) unsafe fn validate_update_encoding(data: f64, encoding: f64) {
    if !JSValue::from_bits(data.to_bits()).is_any_string() || is_undefined(encoding) {
        return;
    }
    let encoding = arg_string(&[encoding], 0);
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

fn js_true() -> f64 {
    f64::from_bits(JSValue::bool(true).bits())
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
        None => Vec::new(),
    }
}

pub(super) fn latin1_string(bytes: &[u8]) -> String {
    bytes.iter().map(|&byte| char::from(byte)).collect()
}

fn encoded_digest(bytes: &[u8], encoding: &str) -> String {
    match encoding {
        "hex" => perry_hex::encode(bytes),
        "base64" => perry_base64::engine::general_purpose::STANDARD.encode(bytes),
        "base64url" => perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes),
        "binary" | "latin1" => latin1_string(bytes),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

unsafe fn digest_value(bytes: &[u8], encoding: Option<&str>) -> f64 {
    if let Some(enc) = encoding {
        let encoded = encoded_digest(bytes, &enc.to_ascii_lowercase());
        let s = js_string_from_bytes(encoded.as_ptr(), encoded.len() as u32);
        return nanbox_str(s);
    }
    nanbox_pointer_f64(alloc_buffer_from_slice(bytes) as usize)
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
}

/// The digest state `createHash(alg, options)` starts from, shared by the
/// handle path above and the handle-free chain path (`hash_chain.rs`, #11516)
/// so both accept exactly the same algorithms and options. An unsupported
/// algorithm throws node's `Error: Digest method not supported`.
pub(super) unsafe fn new_hash_state_or_throw(
    alg_ptr: i64,
    options_bits: f64,
) -> (HashState, Option<usize>) {
    let alg_bytes = bytes_from_ptr(alg_ptr);
    let alg = std::str::from_utf8(&alg_bytes)
        .unwrap_or("")
        .to_ascii_lowercase();
    let state = match alg.as_str() {
        "sha1" | "sha-1" => HashState::Sha1(Sha1::new()),
        "sha224" | "sha-224" => HashState::Sha224(Sha224::new()),
        "sha256" | "sha-256" => HashState::Sha256(Sha256::new()),
        "sha384" | "sha-384" => HashState::Sha2Wide(super::wide_digest::Context::new(
            super::wide_digest::Algorithm::Sha384,
        )),
        "sha512" | "sha-512" => HashState::Sha2Wide(super::wide_digest::Context::new(
            super::wide_digest::Algorithm::Sha512,
        )),
        "sha512-256" | "sha512_256" | "sha-512-256" => HashState::Sha512_256(Sha512_256::new()),
        "shake128" | "shake-128" => HashState::Shake128(Shake128::default()),
        "shake256" | "shake-256" => HashState::Shake256(Shake256::default()),
        "md5" => HashState::Md5(Md5::new()),
        _ => throw_plain_error("Digest method not supported"),
    };
    let output_len = object_field_bits(options_bits.to_bits(), b"outputLength")
        .and_then(|bits| nanboxed_to_usize(f64::from_bits(bits)));
    (state, output_len)
}

/// Throw a plain `Error` with no `code`, as node's native crypto binding does
/// for `createHash` with an unknown algorithm.
fn throw_plain_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(msg))
}

/// Validate and decode the `(data, inputEncoding?)` arguments of
/// `hash.update` / `hmac.update`. Shared with the chain path (#11516).
/// The consumer must not allocate in the JS heap, call JS, or reach a
/// safepoint. Only strings have an input encoding; byte views use their
/// visible span directly, just as Node's native update does.
pub(super) unsafe fn with_hash_update_bytes<R>(
    args: &[f64],
    consume: impl FnOnce(&[u8]) -> R,
) -> R {
    let data = validate_update_data(args);
    if JSValue::from_bits(data.to_bits()).is_any_string() {
        let encoding = arg_string(args, 1);
        let bytes = decode_hash_update_value(data, &encoding);
        consume(&bytes)
    } else {
        perry_runtime::buffer::bytes::no_gc(|scope| {
            let bytes = perry_runtime::buffer::bytes::bytes(data, scope).unwrap_or(&[]);
            consume(bytes)
        })
    }
}

/// `hash.digest(outputEncoding?)` on a taken state. Shared with the chain
/// path (#11516). `None` state means "already finalized"; callers throw
/// `ERR_CRYPTO_HASH_FINALIZED` before reaching here.
pub(super) unsafe fn hash_digest_value(
    state: Option<HashState>,
    output_len: Option<usize>,
    arg: Option<f64>,
) -> f64 {
    let enc = super::hash_chain::DigestEncoding::parse(arg);
    let Some(digest) = finalize_hash_state(state, output_len, enc.output_len) else {
        return f64::from_bits(0x7FFC_0000_0000_0001);
    };
    enc.output(&digest)
}

/// `hmac.digest(outputEncoding?)` on a taken state. A finalized HMAC digests
/// to an empty value in the requested shape, as node does. Shared with the
/// chain path (#11516).
pub(super) unsafe fn hmac_digest_value(state: Option<HmacState>, arg: Option<f64>) -> f64 {
    let digest = finalize_hmac_state(state);
    super::hash_chain::DigestEncoding::parse(arg).output(&digest)
}

pub enum HmacState {
    Sha1(hmac::Hmac<Sha1>),
    Sha224(hmac::Hmac<Sha224>),
    Sha256(hmac::Hmac<Sha256>),
    Sha2Wide(super::wide_digest::HmacContext),
    Sha512_256(hmac::Hmac<Sha512_256>),
    Md5(hmac::Hmac<Md5>),
}

/// The MAC state `createHmac(alg, key)` starts from, shared by the handle
/// path above and the handle-free chain path (`hash_chain.rs`, #11516). An
/// unsupported algorithm throws node's
/// `TypeError [ERR_CRYPTO_INVALID_DIGEST]: Invalid digest: <alg>`.
pub(super) unsafe fn new_hmac_state_or_throw(alg_ptr: i64, key_ptr: i64) -> HmacState {
    match new_hmac_state(alg_ptr, key_ptr) {
        Some(state) => state,
        None => {
            let alg_bytes = bytes_from_ptr(alg_ptr);
            let alg = String::from_utf8_lossy(&alg_bytes);
            perry_runtime::fs::validate::throw_type_error_with_code(
                &format!("Invalid digest: {alg}"),
                "ERR_CRYPTO_INVALID_DIGEST",
            )
        }
    }
}

unsafe fn new_hmac_state(alg_ptr: i64, key_ptr: i64) -> Option<HmacState> {
    use hmac::KeyInit;
    let alg_bytes = bytes_from_ptr(alg_ptr);
    let alg = std::str::from_utf8(&alg_bytes)
        .unwrap_or("")
        .to_ascii_lowercase();
    let key = secret_bytes_from_ptr(key_ptr);
    let state = match alg.as_str() {
        "sha1" | "sha-1" => match hmac::Hmac::<Sha1>::new_from_slice(&key) {
            Ok(m) => HmacState::Sha1(m),
            Err(_) => return None,
        },
        "sha224" | "sha-224" => match hmac::Hmac::<Sha224>::new_from_slice(&key) {
            Ok(m) => HmacState::Sha224(m),
            Err(_) => return None,
        },
        "sha256" | "sha-256" => match hmac::Hmac::<Sha256>::new_from_slice(&key) {
            Ok(m) => HmacState::Sha256(m),
            Err(_) => return None,
        },
        "sha384" | "sha-384" => HmacState::Sha2Wide(super::wide_digest::HmacContext::new(
            super::wide_digest::Algorithm::Sha384,
            &key,
        )),
        "sha512" | "sha-512" => HmacState::Sha2Wide(super::wide_digest::HmacContext::new(
            super::wide_digest::Algorithm::Sha512,
            &key,
        )),
        "sha512-256" | "sha512_256" | "sha-512-256" => {
            match hmac::Hmac::<Sha512_256>::new_from_slice(&key) {
                Ok(m) => HmacState::Sha512_256(m),
                Err(_) => return None,
            }
        }
        "md5" => match hmac::Hmac::<Md5>::new_from_slice(&key) {
            Ok(m) => HmacState::Md5(m),
            Err(_) => return None,
        },
        _ => return None,
    };
    Some(state)
}

// ---------------------------------------------------------------------------
// The two families.
// ---------------------------------------------------------------------------

/// The payload of a `Hash`. Closed by `digest()` / `end()`.
pub struct HashPayload {
    /// `Option` only so `digest()` can move the hasher out (sha1/sha2
    /// `finalize()` consumes `self`); it is `Some` while the payload is open.
    state: Option<HashState>,
    output_len: Option<usize>,
}

/// The payload of an `Hmac`. Closed by `digest()` / `end()`.
pub struct HmacPayload {
    state: Option<HmacState>,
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

/// The payload of a `Mac` (`crypto.createMac`). Closed by `final()` / `end()`
/// and by a failed update.
pub struct MacPayload {
    context: Option<super::mac::MacContext>,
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

fn install_stream_methods(proto: &mut PayloadPrototype, kind: DigestKind) {
    match kind {
        DigestKind::Hash => {
            proto.method("write", builtin!(hash_write_thunk, 2), 2);
            proto.method("end", builtin!(hash_end_thunk, 2), 2);
        }
        DigestKind::Hmac => {
            proto.method("write", builtin!(hmac_write_thunk, 2), 2);
            proto.method("end", builtin!(hmac_end_thunk, 2), 2);
        }
        DigestKind::Mac => {
            proto.method("write", builtin!(mac_write_thunk, 2), 2);
            proto.method("end", builtin!(mac_end_thunk, 2), 2);
        }
    }
    proto.method("on", builtin!(digest_on_thunk, 2), 2);
    proto.method("once", builtin!(digest_on_thunk, 2), 2);
    proto.method("addListener", builtin!(digest_on_thunk, 2), 2);
    proto.method(
        "removeListener",
        builtin!(digest_remove_listener_thunk, 2),
        2,
    );
    proto.method("listenerCount", builtin!(digest_listener_count_thunk, 2), 2);
    proto.method("pipe", builtin!(digest_pipe_thunk, 1), 1);
    proto.method("setEncoding", builtin!(digest_set_encoding_thunk, 1), 1);
    proto.method("destroy", builtin!(digest_destroy_thunk, 0), 0);
    proto.method("close", builtin!(digest_destroy_thunk, 0), 0);
}

// R-TOP-HOLDS (node 26 lib/internal/crypto/hash.js): `update(data, enc)`
// validates the encoding and takes a string or ArrayBufferView (a TypeError
// that describes anything else), feeds the native state and returns `this`;
// `digest(enc)` converts a truthy encoding with `${enc}` and returns a string
// or a fresh Buffer; `copy(options)` is `new Hash(this, options)`: it reads
// options.outputLength and keeps the options as `_options`. None of them
// calls program code beyond that conversion or keeps an argument elsewhere.
fn install_hash_prototype(proto: &mut PayloadPrototype) {
    // node's own names on Hash.prototype: copy, update, digest (+ the
    // stream internals); the stream methods node inherits from Transform
    // are installed here directly.
    proto.method("copy", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype.copy", effects = { reads(field(arg(0), outputLength)); coerce(field(arg(0), outputLength), ShallowInspect); stores(fresh); returns(fresh("node:crypto.Hash.prototype", fields = {_options: arg(0)})) })] export crate::crypto::hash_handles::hash_copy_thunk, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1);
    proto.method("update", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype.update", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); returns(this) })] export crate::crypto::hash_handles::hash_update_thunk, 2; with_declared(2), with_flags(perry_runtime::closure::FN_BUILTIN)), 2);
    proto.method("digest", perry_runtime::fn_info!(#[realm("node:crypto.Hash.prototype.digest", effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) })] export crate::crypto::hash_handles::hash_digest_thunk, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1);
    install_stream_methods(proto, DigestKind::Hash);
}

// R-TOP-HOLDS: Hmac's `update` and `digest` are Hash's (a finalized Hmac
// digests to an empty string or Buffer instead of throwing).
fn install_hmac_prototype(proto: &mut PayloadPrototype) {
    proto.method("update", perry_runtime::fn_info!(#[realm("node:crypto.Hmac.prototype.update", effects = { coerce(arg(0), ShallowInspect); coerce(arg(1), ShallowInspect); returns(this) })] export crate::crypto::hash_handles::hmac_update_thunk, 2; with_declared(2), with_flags(perry_runtime::closure::FN_BUILTIN)), 2);
    proto.method("digest", perry_runtime::fn_info!(#[realm("node:crypto.Hmac.prototype.digest", effects = { coerce(arg(0), ToPrimitive); stores(fresh); returns(prim(str) | fresh(Buffer.prototype)) })] export crate::crypto::hash_handles::hmac_digest_thunk, 1; with_declared(1), with_flags(perry_runtime::closure::FN_BUILTIN)), 1);
    install_stream_methods(proto, DigestKind::Hmac);
}

fn install_mac_prototype(proto: &mut PayloadPrototype) {
    proto.method("update", builtin!(mac_update_thunk, 2), 2);
    proto.method("final", builtin!(mac_final_thunk, 1), 1);
    install_stream_methods(proto, DigestKind::Mac);
}

#[derive(Clone, Copy)]
enum DigestKind {
    Hash,
    Hmac,
    Mac,
}

impl DigestKind {
    fn family(self) -> &'static NativePayloadFamily {
        match self {
            DigestKind::Hash => &HASH_FAMILY,
            DigestKind::Hmac => &HMAC_FAMILY,
            DigestKind::Mac => &MAC_FAMILY,
        }
    }

    fn of(value: f64) -> Option<DigestKind> {
        if native_payload::is_instance(value, &HASH_FAMILY) {
            Some(DigestKind::Hash)
        } else if native_payload::is_instance(value, &HMAC_FAMILY) {
            Some(DigestKind::Hmac)
        } else if native_payload::is_instance(value, &MAC_FAMILY) {
            Some(DigestKind::Mac)
        } else {
            None
        }
    }
}

/// node's own enumerable properties of a fresh Hash / Hmac: `_options` (the
/// options argument, `undefined` when none was passed).
fn digest_object<T: 'static>(
    family: &'static NativePayloadFamily,
    payload: T,
    options: f64,
) -> f64 {
    let bytes = std::mem::size_of::<T>();
    native_payload::alloc(family, payload, bytes, &[(b"_options", options)])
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
pub unsafe extern "C" fn js_crypto_create_hash(alg_ptr: i64) -> f64 {
    js_crypto_create_hash_options(alg_ptr, UNDEFINED)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_hash_options(alg_ptr: i64, options_bits: f64) -> f64 {
    let (state, output_len) = new_hash_state_or_throw(alg_ptr, options_bits);
    digest_object(
        &HASH_FAMILY,
        HashPayload {
            state: Some(state),
            output_len,
        },
        options_bits,
    )
}

/// `crypto.createMac(algorithm, key, options)` — a new `Mac`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_mac(algorithm: f64, key: f64, options: f64) -> f64 {
    let context = super::mac::MacContext::create(algorithm, key, options);
    digest_object(
        &MAC_FAMILY,
        MacPayload {
            context: Some(context),
        },
        options,
    )
}

/// `crypto.createHmac(alg, key)` — a new `Hmac`. An unsupported algorithm
/// throws node's `ERR_CRYPTO_INVALID_DIGEST`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_hmac(alg_ptr: i64, key_ptr: i64) -> f64 {
    let state = new_hmac_state_or_throw(alg_ptr, key_ptr);
    digest_object(&HMAC_FAMILY, HmacPayload { state: Some(state) }, UNDEFINED)
}

/// Feed `bytes` to an open payload. False when the payload is closed (or the
/// receiver is foreign).
unsafe fn feed(this: f64, kind: DigestKind, bytes: &[u8]) -> bool {
    match kind {
        DigestKind::Hash => match native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY) {
            Ok(p) => {
                if let Some(state) = p.state.as_mut() {
                    update_hash_state(state, bytes);
                }
                true
            }
            Err(_) => false,
        },
        DigestKind::Hmac => match native_payload::payload_mut::<HmacPayload>(this, &HMAC_FAMILY) {
            Ok(p) => {
                if let Some(state) = p.state.as_mut() {
                    update_hmac_state(state, bytes);
                }
                true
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

/// Close the payload and return its digest bytes (`None` when it was already
/// closed). The payload is dropped before the result is allocated.
unsafe fn finish(this: f64, kind: DigestKind, option_len: Option<usize>) -> Option<Vec<u8>> {
    let bytes = match kind {
        DigestKind::Hash => {
            let p = native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY).ok()?;
            let (state, output_len) = (p.state.take(), p.output_len);
            finalize_hash_state(state, output_len, option_len)
        }
        DigestKind::Hmac => {
            let p = native_payload::payload_mut::<HmacPayload>(this, &HMAC_FAMILY).ok()?;
            Some(finalize_hmac_state(p.state.take()))
        }
        DigestKind::Mac => {
            let p = native_payload::payload_mut::<MacPayload>(this, &MAC_FAMILY).ok()?;
            let context = p.context.take();
            native_payload::close(this, &MAC_FAMILY);
            return context.map(super::mac::MacContext::finish);
        }
    };
    native_payload::close(this, kind.family());
    bytes
}

fn payload_state(this: f64, kind: DigestKind) -> Result<(), PayloadMiss> {
    unsafe {
        match kind {
            DigestKind::Hash => {
                native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY).map(|_| ())
            }
            DigestKind::Hmac => {
                native_payload::payload_mut::<HmacPayload>(this, &HMAC_FAMILY).map(|_| ())
            }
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
    // Validation and string decoding precede the payload borrow. Feeding a
    // digest is native work only, so byte inputs stay in a B1 no-GC scope.
    unsafe { with_hash_update_bytes(passed_args(&args), |bytes| feed(this, kind, bytes)) };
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
/// update drops the context and throws once no payload is borrowed.
unsafe fn mac_feed(this: f64, data: f64, enc: f64) {
    let data = validate_update_data(&[data]);
    let bytes = match string_from_jsvalue(data.to_bits()) {
        Some(text) => {
            let tag = super::mac::mac_encoding(enc, "inputEncoding", false)
                .unwrap_or(super::util::EncodingTag(0));
            super::util::decode_string_bytes_with_tag(text.as_bytes(), tag)
        }
        None => super::mac::buffer_source_bytes(data).unwrap_or_default(),
    };
    feed(this, DigestKind::Mac, &bytes);
    if payload_state(this, DigestKind::Mac).is_err() {
        native_payload::close(this, &MAC_FAMILY);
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

/// node reports a `write()` / `end()` on a finalized Mac as an `error` event.
unsafe fn schedule_mac_finalized_error(this: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let message = "MAC already finalized";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::node_submodules::register_error_code_pub(msg, "ERR_CRYPTO_MAC_FINALIZED");
    let error = scope.root_nanbox_f64(perry_runtime::value::js_nanbox_pointer(
        perry_runtime::error::js_error_new_with_message(msg) as i64,
    ));
    let tick =
        perry_runtime::closure::js_closure_alloc(perry_runtime::fn_info!(mac_error_tick, 0), 2);
    perry_runtime::closure::js_closure_set_capture_f64(tick, 0, this.get_nanbox_f64());
    perry_runtime::closure::js_closure_set_capture_f64(tick, 1, error.get_nanbox_f64());
    perry_runtime::builtins::js_queue_next_tick(tick as i64);
}

extern "C" fn mac_error_tick(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let this = scope.root_nanbox_f64(perry_runtime::closure::js_closure_get_capture_f64(
            closure, 0,
        ));
        let error = scope.root_nanbox_f64(perry_runtime::closure::js_closure_get_capture_f64(
            closure, 1,
        ));
        let state = native_payload::js_state(this.get_nanbox_f64(), &MAC_FAMILY, false);
        let state = scope.root_nanbox_f64(state);
        let listening = JSValue::from_bits(state.get_nanbox_u64()).is_pointer();
        let listeners = if listening {
            state_list(state.get_nanbox_f64(), &listener_key("error"))
        } else {
            Vec::new()
        };
        // An `error` nobody listens for is uncaught, as an EventEmitter's is.
        if listeners.is_empty() {
            perry_runtime::exception::throw_open(error.get_nanbox_f64());
        }
        for cb in scope.root_nanbox_f64_slice(&listeners).iter() {
            emit_callback1(cb.get_nanbox_f64(), error.get_nanbox_f64());
        }
        let close = state_list(state.get_nanbox_f64(), &listener_key("close"));
        for cb in scope.root_nanbox_f64_slice(&close).iter() {
            emit_callback0(cb.get_nanbox_f64());
        }
    }
    UNDEFINED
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
    let tag = unsafe { finish(this, DigestKind::Mac, None) }.unwrap_or_default();
    unsafe { mac_tag_value(&tag, encoding) }
}

extern "C" fn hash_digest_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    let this = this.as_f64();
    match payload_state(this, DigestKind::Hash) {
        Err(PayloadMiss::Foreign) => return UNDEFINED,
        Err(PayloadMiss::Closed) => throw_digest_already_called(),
        Ok(()) => {}
    }
    let arg = (!is_undefined(enc)).then_some(enc);
    let encoding = unsafe { super::hash_chain::DigestEncoding::parse(arg) };
    let Some(digest) = (unsafe { finish(this, DigestKind::Hash, encoding.output_len) }) else {
        return UNDEFINED;
    };
    unsafe { encoding.output(&digest) }
}

/// `hmac.digest(enc?)`. node keeps a second `digest()` idempotent in shape:
/// an empty string for an encoded digest, an empty Buffer otherwise.
extern "C" fn hmac_digest_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    let this = this.as_f64();
    let arg = (!is_undefined(enc)).then_some(enc);
    match payload_state(this, DigestKind::Hmac) {
        Err(PayloadMiss::Foreign) => UNDEFINED,
        Err(PayloadMiss::Closed) => unsafe { hmac_digest_value(None, arg) },
        Ok(()) => {
            let digest = unsafe { finish(this, DigestKind::Hmac, None) }.unwrap_or_default();
            unsafe { super::hash_chain::DigestEncoding::parse(arg).output(&digest) }
        }
    }
}

/// `hash.copy()` (#1369): an independent Hash whose state is a snapshot of
/// this one. A digested hash throws `ERR_CRYPTO_HASH_FINALIZED`.
extern "C" fn hash_copy_thunk(_c: *const ClosureHeader, this: JsThis, options: f64) -> f64 {
    let this = this.as_f64();
    let snapshot = unsafe { native_payload::payload_mut::<HashPayload>(this, &HASH_FAMILY) }
        .map(|p| (p.state.clone(), p.output_len));
    match snapshot {
        Err(PayloadMiss::Foreign) => UNDEFINED,
        Err(PayloadMiss::Closed) | Ok((None, _)) => throw_digest_already_called(),
        Ok((Some(state), output_len)) => digest_object(
            &HASH_FAMILY,
            HashPayload {
                state: Some(state),
                output_len,
            },
            options,
        ),
    }
}

// ---------------------------------------------------------------------------
// The stream surface. Every JS value it keeps (listeners, pipe destinations,
// the output encoding, the ended flag) is a field of the object's hidden
// JS-state object, so the collector traces and moves it with the object.
// ---------------------------------------------------------------------------

/// `state[key]` for a runtime-chosen ASCII key. `state` is rooted across the
/// key's allocation.
unsafe fn state_get(state: f64, key: &str) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(state);
    let key = js_string_from_bytes(key.as_ptr(), key.len() as u32);
    let obj = (state.get_nanbox_f64().to_bits() & 0x0000_FFFF_FFFF_FFFF)
        as *mut perry_runtime::object::ObjectHeader;
    perry_runtime::object::js_object_get_field_by_name_f64(obj, key)
}

/// `state[key] = value`, with `state` and `value` rooted across the key's
/// allocation and the store.
unsafe fn state_set(state: f64, key: &str, value: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(state);
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(js_string_from_bytes(key.as_ptr(), key.len() as u32));
    key.with_const_ptr::<StringHeader, _>(|key| {
        let obj = (state.get_nanbox_f64().to_bits() & 0x0000_FFFF_FFFF_FFFF)
            as *mut perry_runtime::object::ObjectHeader;
        perry_runtime::object::js_object_set_field_by_name(obj, key, value.get_nanbox_f64())
    });
}

/// Append `value` to the array at `state[key]`, creating it.
unsafe fn state_push(state: f64, key: &str, value: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let state = scope.root_nanbox_f64(state);
    let value = scope.root_nanbox_f64(value);
    let existing = state_get(state.get_nanbox_f64(), key);
    let array = if JSValue::from_bits(existing.to_bits()).is_pointer() {
        (existing.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *mut perry_runtime::array::ArrayHeader
    } else {
        perry_runtime::array::js_array_alloc(2)
    };
    let array = perry_runtime::array::js_array_push_f64(array, value.get_nanbox_f64());
    state_set(
        state.get_nanbox_f64(),
        key,
        perry_runtime::value::js_nanbox_pointer(array as i64),
    );
}

/// The elements of the array at `state[key]` (empty when absent), copied
/// out so a listener that adds listeners cannot disturb the walk.
unsafe fn state_list(state: f64, key: &str) -> Vec<f64> {
    let existing = state_get(state, key);
    if !JSValue::from_bits(existing.to_bits()).is_pointer() {
        return Vec::new();
    }
    let array =
        (existing.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const perry_runtime::array::ArrayHeader;
    let len = perry_runtime::array::js_array_length(array);
    (0..len)
        .map(|i| perry_runtime::array::js_array_get_f64(array, i))
        .collect()
}

fn listener_key(event: &str) -> String {
    format!("on:{event}")
}

extern "C" fn digest_on_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    event: f64,
    listener: f64,
) -> f64 {
    let this = this.as_f64();
    let Some(kind) = DigestKind::of(this) else {
        return UNDEFINED;
    };
    let Some(event) = (unsafe { string_from_jsvalue(event.to_bits()) }) else {
        return this;
    };
    if !JSValue::from_bits(listener.to_bits()).is_pointer() {
        return this;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this_root = scope.root_nanbox_f64(this);
    let listener = scope.root_nanbox_f64(listener);
    let state = native_payload::js_state(this_root.get_nanbox_f64(), kind.family(), true);
    unsafe { state_push(state, &listener_key(&event), listener.get_nanbox_f64()) };
    this_root.get_nanbox_f64()
}

fn digest_listener_matches(entry: f64, listener: f64) -> bool {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let entry = scope.root_nanbox_f64(entry);
    let listener = scope.root_nanbox_f64(listener);
    if entry.get_nanbox_f64().to_bits() == listener.get_nanbox_f64().to_bits() {
        return true;
    }
    let value = JSValue::from_bits(entry.get_nanbox_f64().to_bits());
    if !value.is_pointer() {
        return false;
    }
    let ptr = (value.bits() & 0x0000_FFFF_FFFF_FFFF) as usize;
    perry_runtime::closure::is_closure_ptr(ptr)
        && perry_runtime::closure::closure_get_dynamic_prop(ptr, "listener").to_bits()
            == listener.get_nanbox_f64().to_bits()
}

extern "C" fn digest_remove_listener_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    event: f64,
    listener: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let event = scope.root_nanbox_f64(event);
    let listener = scope.root_nanbox_f64(listener);
    perry_runtime::validators::validate_function(listener.get_nanbox_f64(), "listener");
    let Some(kind) = DigestKind::of(this.get_nanbox_f64()) else {
        return UNDEFINED;
    };
    let Some(event) = (unsafe { string_from_jsvalue(event.get_nanbox_f64().to_bits()) }) else {
        return this.get_nanbox_f64();
    };
    let state = scope.root_nanbox_f64(native_payload::js_state(
        this.get_nanbox_f64(),
        kind.family(),
        false,
    ));
    if is_undefined(state.get_nanbox_f64()) {
        return this.get_nanbox_f64();
    }
    let key = listener_key(&event);
    let listeners =
        scope.root_nanbox_f64_slice(&unsafe { state_list(state.get_nanbox_f64(), &key) });
    let position = listeners.iter().rposition(|entry| {
        digest_listener_matches(entry.get_nanbox_f64(), listener.get_nanbox_f64())
    });
    let Some(position) = position else {
        return this.get_nanbox_f64();
    };
    // Keep current emissions' snapshots intact without invoking ArraySpeciesCreate.
    let kept = scope.root_raw_mut_ptr(perry_runtime::array::js_array_alloc(0));
    for (index, entry) in listeners.iter().enumerate() {
        if index != position {
            kept.set_raw_mut_ptr(kept.with_mut_ptr(|array| {
                perry_runtime::array::js_array_push_f64(array, entry.get_nanbox_f64())
            }));
        }
    }
    unsafe {
        state_set(
            state.get_nanbox_f64(),
            &key,
            perry_runtime::value::js_nanbox_pointer(
                kept.get_raw_mut_ptr::<perry_runtime::array::ArrayHeader>() as i64,
            ),
        );
    }
    this.get_nanbox_f64()
}

extern "C" fn digest_listener_count_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    event: f64,
    listener: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let event = scope.root_nanbox_f64(event);
    let listener = scope.root_nanbox_f64(listener);
    let Some(kind) = DigestKind::of(this.get_nanbox_f64()) else {
        return 0.0;
    };
    let Some(event) = (unsafe { string_from_jsvalue(event.get_nanbox_f64().to_bits()) }) else {
        return 0.0;
    };
    let state = scope.root_nanbox_f64(native_payload::js_state(
        this.get_nanbox_f64(),
        kind.family(),
        false,
    ));
    if is_undefined(state.get_nanbox_f64()) {
        return 0.0;
    }
    let listeners = scope.root_nanbox_f64_slice(&unsafe {
        state_list(state.get_nanbox_f64(), &listener_key(&event))
    });
    let filter = JSValue::from_bits(listener.get_nanbox_f64().to_bits());
    if filter.is_undefined() || filter.is_null() {
        return listeners.len() as f64;
    }
    listeners
        .iter()
        .filter(|entry| digest_listener_matches(entry.get_nanbox_f64(), listener.get_nanbox_f64()))
        .count() as f64
}

extern "C" fn digest_pipe_thunk(_c: *const ClosureHeader, this: JsThis, dest: f64) -> f64 {
    let this = this.as_f64();
    let Some(kind) = DigestKind::of(this) else {
        return UNDEFINED;
    };
    if is_undefined(dest) {
        return UNDEFINED;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let dest = scope.root_nanbox_f64(dest);
    let state = native_payload::js_state(this, kind.family(), true);
    unsafe { state_push(state, "pipes", dest.get_nanbox_f64()) };
    dest.get_nanbox_f64()
}

extern "C" fn digest_set_encoding_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    let this = this.as_f64();
    let Some(kind) = DigestKind::of(this) else {
        return UNDEFINED;
    };
    let encoding = unsafe { string_from_jsvalue(enc.to_bits()) }.map(|s| s.to_ascii_lowercase());
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this_root = scope.root_nanbox_f64(this);
    let value = match encoding {
        Some(enc) => nanbox_str(js_string_from_bytes(enc.as_ptr(), enc.len() as u32)),
        None => UNDEFINED,
    };
    let value = scope.root_nanbox_f64(value);
    let state = native_payload::js_state(this_root.get_nanbox_f64(), kind.family(), true);
    unsafe { state_set(state, "encoding", value.get_nanbox_f64()) };
    this_root.get_nanbox_f64()
}

/// `destroy()` / `close()`: release the hasher now.
extern "C" fn digest_destroy_thunk(_c: *const ClosureHeader, this: JsThis) -> f64 {
    let this = this.as_f64();
    if let Some(kind) = DigestKind::of(this) {
        native_payload::close(this, kind.family());
    }
    UNDEFINED
}

extern "C" fn hash_write_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    chunk: f64,
    enc: f64,
) -> f64 {
    digest_write(this.as_f64(), DigestKind::Hash, chunk, enc)
}

extern "C" fn hmac_write_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    chunk: f64,
    enc: f64,
) -> f64 {
    digest_write(this.as_f64(), DigestKind::Hmac, chunk, enc)
}

fn digest_write(this: f64, kind: DigestKind, chunk: f64, enc: f64) -> f64 {
    if DigestKind::of(this).is_none() || is_undefined(chunk) {
        return UNDEFINED;
    }
    if matches!(kind, DigestKind::Mac) {
        if payload_state(this, kind).is_err() {
            unsafe { schedule_mac_finalized_error(this) };
            return js_bool(false);
        }
        unsafe { mac_feed(this, chunk, enc) };
        return js_true();
    }
    let args = [chunk, enc];
    let args = passed_args(&args);
    unsafe { with_hash_update_bytes(args, |bytes| feed(this, kind, bytes)) };
    js_true()
}

extern "C" fn hash_end_thunk(_c: *const ClosureHeader, this: JsThis, chunk: f64, enc: f64) -> f64 {
    digest_end(this.as_f64(), DigestKind::Hash, chunk, enc)
}

extern "C" fn hmac_end_thunk(_c: *const ClosureHeader, this: JsThis, chunk: f64, enc: f64) -> f64 {
    digest_end(this.as_f64(), DigestKind::Hmac, chunk, enc)
}

extern "C" fn mac_write_thunk(_c: *const ClosureHeader, this: JsThis, chunk: f64, enc: f64) -> f64 {
    digest_write(this.as_f64(), DigestKind::Mac, chunk, enc)
}

extern "C" fn mac_end_thunk(_c: *const ClosureHeader, this: JsThis, chunk: f64, enc: f64) -> f64 {
    digest_end(this.as_f64(), DigestKind::Mac, chunk, enc)
}

/// `end(chunk?)`: feed the last chunk, close the payload, and deliver the
/// digest as one `data` event (and to every pipe), then `end` / `finish` /
/// `close`, on the next tick.
fn digest_end(this: f64, kind: DigestKind, chunk: f64, enc: f64) -> f64 {
    if DigestKind::of(this).is_none() {
        return UNDEFINED;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this_root = scope.root_nanbox_f64(this);
    let v = JSValue::from_bits(chunk.to_bits());
    let mac = matches!(kind, DigestKind::Mac);
    if mac && payload_state(this, kind).is_err() {
        // A second `end()` after the stream's own end is a no-op, as in node.
        let state = native_payload::js_state(this, kind.family(), false);
        let ended = JSValue::from_bits(state.to_bits()).is_pointer()
            && unsafe { state_get(state, "ended") }.to_bits() == js_true().to_bits();
        if !ended {
            unsafe { schedule_mac_finalized_error(this) };
        }
        return this;
    }
    if mac && !v.is_undefined() && !v.is_null() {
        unsafe { mac_feed(this, chunk, enc) };
    } else if !v.is_undefined() && !v.is_null() {
        let args = [chunk, enc];
        let args = passed_args(&args);
        unsafe {
            with_hash_update_bytes(args, |bytes| feed(this_root.get_nanbox_f64(), kind, bytes))
        };
    }
    let state = scope.root_nanbox_f64(native_payload::js_state(
        this_root.get_nanbox_f64(),
        kind.family(),
        true,
    ));
    let ended = unsafe { state_get(state.get_nanbox_f64(), "ended") };
    if JSValue::from_bits(ended.to_bits()).is_bool() && ended.to_bits() == js_true().to_bits() {
        return this_root.get_nanbox_f64();
    }
    unsafe { state_set(state.get_nanbox_f64(), "ended", js_true()) };
    let encoding_value = unsafe { state_get(state.get_nanbox_f64(), "encoding") };
    let encoding = unsafe { string_from_jsvalue(encoding_value.to_bits()) };
    let Some(digest) = (unsafe { finish(this_root.get_nanbox_f64(), kind, None) }) else {
        return this_root.get_nanbox_f64();
    };
    // node's streams emit no zero-length chunk (a MAC with `outputLength: 0`).
    let chunk = scope.root_nanbox_f64(if digest.is_empty() {
        UNDEFINED
    } else if mac {
        let tag = encoding
            .as_deref()
            .and_then(|name| super::util::encoding_tag_from_name(&name.to_ascii_lowercase()));
        unsafe { mac_tag_value(&digest, tag) }
    } else {
        unsafe { digest_value(&digest, encoding.as_deref()) }
    });
    let tick =
        perry_runtime::closure::js_closure_alloc(perry_runtime::fn_info!(digest_stream_tick, 0), 2);
    perry_runtime::closure::js_closure_set_capture_f64(tick, 0, this_root.get_nanbox_f64());
    perry_runtime::closure::js_closure_set_capture_f64(tick, 1, chunk.get_nanbox_f64());
    perry_runtime::builtins::js_queue_next_tick(tick as i64);
    this_root.get_nanbox_f64()
}

/// The next-tick delivery `end()` scheduled: `data` with the digest, a
/// `write` to every pipe, then `end` / `finish` / `close` and `end()` on
/// every pipe.
extern "C" fn digest_stream_tick(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let this = scope.root_nanbox_f64(perry_runtime::closure::js_closure_get_capture_f64(
            closure, 0,
        ));
        let chunk = scope.root_nanbox_f64(perry_runtime::closure::js_closure_get_capture_f64(
            closure, 1,
        ));
        let Some(kind) = DigestKind::of(this.get_nanbox_f64()) else {
            return UNDEFINED;
        };
        let state = native_payload::js_state(this.get_nanbox_f64(), kind.family(), false);
        if !JSValue::from_bits(state.to_bits()).is_pointer() {
            return UNDEFINED;
        }
        let state = scope.root_nanbox_f64(state);
        let data_listeners =
            scope.root_nanbox_f64_slice(&state_list(state.get_nanbox_f64(), &listener_key("data")));
        let pipes = scope.root_nanbox_f64_slice(&state_list(state.get_nanbox_f64(), "pipes"));
        if !is_undefined(chunk.get_nanbox_f64()) {
            for cb in data_listeners.iter() {
                emit_callback1(cb.get_nanbox_f64(), chunk.get_nanbox_f64());
            }
            for dest in pipes.iter() {
                forward_method(dest.get_nanbox_f64(), b"write", &[chunk.get_nanbox_f64()]);
            }
        }
        for event in ["end", "finish", "close"] {
            let listeners = state_list(state.get_nanbox_f64(), &listener_key(event));
            for cb in scope.root_nanbox_f64_slice(&listeners).iter() {
                emit_callback0(cb.get_nanbox_f64());
            }
        }
        for dest in pipes.iter() {
            forward_method(dest.get_nanbox_f64(), b"end", &[]);
        }
    }
    UNDEFINED
}

unsafe fn emit_callback0(cb: f64) {
    if JSValue::from_bits(cb.to_bits()).is_pointer() {
        let ptr = (cb.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const ClosureHeader;
        js_closure_call0(ptr, perry_runtime::closure::plain_call_receiver());
    }
}

unsafe fn emit_callback1(cb: f64, arg: f64) {
    if JSValue::from_bits(cb.to_bits()).is_pointer() {
        let ptr = (cb.to_bits() & 0x0000_FFFF_FFFF_FFFF) as *const ClosureHeader;
        js_closure_call1(ptr, perry_runtime::closure::plain_call_receiver(), arg);
    }
}

unsafe extern "C" {
    fn js_native_call_method_str_key(
        object: f64,
        name_handle: i64,
        args_ptr: *const f64,
        args_len: usize,
    ) -> f64;
}

unsafe fn forward_method(dest: f64, name: &[u8], args: &[f64]) {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    if key.is_null() {
        return;
    }
    js_native_call_method_str_key(dest, key as i64, args.as_ptr(), args.len());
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
