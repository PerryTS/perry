use super::*;
use crate::string_decoder::{DecodingMode, StringDecoderHandle, canonical_encoding_name};

/// Per-handle cipher state. `buffer` holds the input `update()` has not
/// emitted yet: a CBC/ECB partial (or held-back) block, or the whole input
/// of key wrap and AEAD decryption, which `final()` needs at once.
/// The payload of a `Cipheriv` / `Decipheriv` object (#11919 P0,
/// `perry_runtime::native_payload`): plain Rust data, no JS values.
pub struct CipherState {
    kind: CipherKind,
    encrypt: bool,
    key: Zeroizing<Vec<u8>>,
    iv: Vec<u8>,
    auth_tag_len: usize,
    /// `final()` of a decipher fails without a tag. ChaCha20-Poly1305 created
    /// without `authTagLength` is the exception: as in node, it then returns the
    /// unauthenticated plaintext.
    tag_required: bool,
    buffer: Vec<u8>,
    /// For GCM encrypt: filled in by `.final()`, read by `.getAuthTag()`.
    /// For GCM decrypt: set by `.setAuthTag(tag)` and consumed at `.final()`.
    auth_tag: Option<Vec<u8>>,
    aad: Vec<u8>,
    auto_padding: bool,
    finished: bool,
    /// True once `.update()` has been called. Node rejects `setAAD()` after
    /// any cipher data has been fed in (#2962).
    updated: bool,
    /// The last stream step's output; the runner copies it out before
    /// anything else runs (`StepOut::out` points here).
    stream_out: Vec<u8>,
    /// AEAD encryption: the authenticator, built at the first `update()`
    /// (AAD is fixed from then on) and consumed by `final()`.
    aead_mac: Option<AeadMac>,
    /// Key wrap: an `update()` wrapped or unwrapped its input. OpenSSL wraps
    /// each `update()` as one message, so later ones are rejected.
    wrapped: bool,
    /// Set by the first `update()` or `final()` that asks for a string: it
    /// carries the characters a chunk leaves incomplete into the next one.
    decoder: Option<StringDecoderHandle>,
}

impl CipherState {
    fn misses_tag(&self) -> bool {
        self.tag_required && !self.encrypt && self.auth_tag.is_none()
    }
}

#[inline]
pub(super) fn nanbox_pointer_f64(ptr: usize) -> f64 {
    perry_runtime::value::js_nanbox_pointer(ptr as i64)
}

#[inline]
pub(super) fn nanbox_undefined() -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

/// Throw `Error [ERR_CRYPTO_INVALID_STATE]: Invalid state for operation <op>`
/// — Node's shape for `setAutoPadding`/`getAuthTag`/`setAuthTag`/`setAAD`
/// called in the wrong order (#2962).
fn throw_invalid_state_for(op: &str) -> ! {
    let message = format!("Invalid state for operation {op}");
    perry_runtime::fs::validate::throw_error_with_code(&message, "ERR_CRYPTO_INVALID_STATE")
}

/// Throw a plain `Error` (no `.code`) with the given message — Node uses this
/// shape for `cipher.update()` after `final()` (#2962).
unsafe fn throw_plain_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(msg))
}

const GCM_AUTH_FAILURE_MESSAGE: &str = "Unsupported state or unable to authenticate data";

const UPDATE_REJECTED_MESSAGE: &str = "Trying to add data in unsupported state";

/// The two OpenSSL errors a block-mode `final()` raises in node:
/// `(code, message, reason)`.
const BAD_DECRYPT: (&str, &str, &str) = (
    "ERR_OSSL_BAD_DECRYPT",
    "error:1C800064:Provider routines::bad decrypt",
    "bad decrypt",
);
const WRONG_FINAL_BLOCK_LENGTH: (&str, &str, &str) = (
    "ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH",
    "error:1C80006B:Provider routines::wrong final block length",
    "wrong final block length",
);

/// node's shape for an OpenSSL provider error: an `Error` whose own
/// enumerable properties are, in order, `opensslErrorStack`, `library`,
/// `reason` and `code`.
unsafe fn openssl_cipher_error(error: (&str, &str, &str)) -> perry_runtime::error::CoreError {
    let (code, message, reason) = error;
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = perry_runtime::error::CoreError::error(msg).root(&scope);
    let obj = || perry_runtime::value::js_nanbox_get_pointer(err.value()) as *mut ObjectHeader;
    let stack = scope.root_raw_mut_ptr(perry_runtime::array::js_array_alloc(1));
    let line = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let grown = perry_runtime::array::js_array_push_f64(stack.get_raw_mut_ptr(), nanbox_str(line));
    stack.set_raw_mut_ptr(grown);
    set_object_value_field(
        obj(),
        b"opensslErrorStack",
        perry_runtime::value::js_nanbox_pointer(stack.get_raw_mut_ptr::<u8>() as i64),
    );
    set_object_string_field(obj(), b"library", "Provider routines");
    set_object_string_field(obj(), b"reason", reason);
    set_object_string_field(obj(), b"code", code);
    err.error()
}

pub(super) unsafe fn create_cipher_handle(
    alg_ptr: i64,
    key: Zeroizing<Vec<u8>>,
    iv_ptr: i64,
    auth_tag_len: Option<usize>,
    options_bits: f64,
    encrypt: bool,
) -> f64 {
    // A throw skips Rust drops, so every copied input is released first.
    let alg_bytes = name_bytes_from_ptr(alg_ptr);
    let kind = CipherKind::parse(std::str::from_utf8(&alg_bytes).unwrap_or(""));
    drop(alg_bytes);
    let Some(kind) = kind else {
        drop(key);
        perry_runtime::fs::validate::throw_error_with_code(
            "Unknown cipher",
            "ERR_CRYPTO_UNKNOWN_CIPHER",
        );
    };
    // `null` stands for no IV.
    let iv = if is_absent(iv_ptr) {
        Vec::new()
    } else {
        utf8_bytes_from_ptr(iv_ptr)
    };
    // node validates the IV before the key. GCM accepts any non-empty IV,
    // ChaCha20-Poly1305 a 96-bit nonce (RFC 8439), ECB none, key wrap 8
    // bytes and CBC one block.
    let iv_ok = if kind.is_gcm() {
        !iv.is_empty()
    } else if kind == CipherKind::ChaCha20Poly1305 {
        iv.len() == 12
    } else if kind.is_ecb() {
        iv.is_empty()
    } else if kind.is_wrap() {
        iv.len() == 8
    } else {
        iv.len() == 16
    };
    let tag_required = kind.is_gcm() || (kind.is_aead() && auth_tag_len.is_some());
    let auth_tag_len = match auth_tag_len {
        Some(len) if kind.is_aead() => len,
        _ if kind.is_aead() => 16,
        _ => 0,
    };
    let tag_ok = match kind {
        _ if kind.is_gcm() => matches!(auth_tag_len, 4 | 8 | 12..=16),
        CipherKind::ChaCha20Poly1305 => matches!(auth_tag_len, 1..=16),
        _ => true,
    };
    if !iv_ok || !tag_ok || key.len() != kind.key_len() {
        drop((key, iv));
        if !iv_ok {
            perry_runtime::fs::validate::throw_type_error_with_code(
                "Invalid initialization vector",
                "ERR_CRYPTO_INVALID_IV",
            );
        }
        if !tag_ok {
            throw_auth_tag_length(auth_tag_len);
        }
        perry_runtime::fs::validate::throw_range_error_named(
            "Invalid key length",
            "ERR_CRYPTO_INVALID_KEYLEN",
        );
    }
    let state = CipherState {
        kind,
        encrypt,
        key,
        iv,
        auth_tag_len,
        tag_required,
        buffer: Vec::new(),
        auth_tag: None,
        aad: Vec::new(),
        auto_padding: true,
        finished: false,
        updated: false,
        stream_out: Vec::new(),
        aead_mac: None,
        wrapped: false,
        decoder: None,
    };
    let bytes = cipher_external_bytes(&state);
    let family = if encrypt {
        &CIPHERIV_FAMILY
    } else {
        &DECIPHERIV_FAMILY
    };
    // The family prototype is node's `Cipheriv.prototype`, linked under
    // LazyTransform -> Transform by the crypto module's constructor attach,
    // which only an installed crypto module runs; a program that reaches
    // `createCipheriv` without touching the namespace has not installed it.
    js_nm_install_crypto();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options_bits);
    // node's own enumerable properties of a fresh Cipheriv / Decipheriv.
    // `_decoder` stays null here: the decoder lives in the payload.
    let object = scope.root_nanbox_f64(perry_runtime::native_payload::alloc_stream(
        family,
        state,
        bytes,
        &[
            (b"_decoder", f64::from_bits(0x7FFC_0000_0000_0002)),
            (b"_options", options.get_nanbox_f64()),
        ],
    ));
    // LazyTransform: keeps the options; the stream state is built on first use.
    perry_runtime::native_payload_stream_abi::js_perry_stream_init_transform(
        object.get_nanbox_f64(),
        options.get_nanbox_f64(),
    );
    object.get_nanbox_f64()
}

unsafe extern "C" {
    fn js_nm_install_crypto();
}

/// The native bytes a cipher payload really retains: the state itself plus
/// its heap buffers (key, IV, buffered input, AAD, tag). Re-stated after
/// every call, since `update` grows `buffer` and `final` empties it.
fn cipher_external_bytes(state: &CipherState) -> usize {
    std::mem::size_of::<CipherState>()
        + state.key.capacity()
        + state.iv.capacity()
        + state.buffer.capacity()
        + state.aad.capacity()
        + state.auth_tag.as_ref().map_or(0, Vec::capacity)
        + state.stream_out.capacity()
        + state
            .aead_mac
            .as_ref()
            .map_or(0, |mac| mac.pending.capacity())
}

pub(super) static CIPHERIV_FAMILY: perry_runtime::native_payload::NativePayloadFamily =
    perry_runtime::native_payload::NativePayloadFamily {
        class_id: perry_runtime::native_class_ids::CRYPTO_CIPHERIV,
        name: "Cipheriv",
        constructor_export: Some(("crypto", "Cipheriv")),
        constructor_length: 4,
        links_owner: false,
        install_prototype: install_cipheriv_prototype,
    };

pub(super) static DECIPHERIV_FAMILY: perry_runtime::native_payload::NativePayloadFamily =
    perry_runtime::native_payload::NativePayloadFamily {
        class_id: perry_runtime::native_class_ids::CRYPTO_DECIPHERIV,
        name: "Decipheriv",
        constructor_export: Some(("crypto", "Decipheriv")),
        constructor_length: 4,
        links_owner: false,
        install_prototype: install_decipheriv_prototype,
    };

#[rustfmt::skip] macro_rules! cipher_method {
    ($proto:expr_2021, $name:literal, $body:ident, $n:tt) => {
        $proto.method(
            $name,
            perry_runtime::fn_info!(
                $body, $n;
                with_declared($n),
                with_flags(perry_runtime::closure::FN_BUILTIN)
            ),
            $n,
        )
    };
}

/// node's own names: `Cipheriv.prototype` has `update`, `final`,
/// `setAutoPadding`, `getAuthTag`, `setAAD`; `Decipheriv.prototype` has
/// `setAuthTag` in place of `getAuthTag`.
fn install_cipheriv_prototype(proto: &mut perry_runtime::native_payload::PayloadPrototype) {
    cipher_method!(proto, "update", cipher_update_thunk, 3);
    cipher_method!(proto, "final", cipher_final_thunk, 1);
    cipher_method!(proto, "setAutoPadding", cipher_set_auto_padding_thunk, 1);
    cipher_method!(proto, "getAuthTag", cipher_get_auth_tag_thunk, 0);
    cipher_method!(proto, "setAAD", cipher_set_aad_thunk, 2);
}

fn install_decipheriv_prototype(proto: &mut perry_runtime::native_payload::PayloadPrototype) {
    cipher_method!(proto, "update", cipher_update_thunk, 3);
    cipher_method!(proto, "final", cipher_final_thunk, 1);
    cipher_method!(proto, "setAutoPadding", cipher_set_auto_padding_thunk, 1);
    cipher_method!(proto, "setAuthTag", cipher_set_auth_tag_thunk, 2);
    cipher_method!(proto, "setAAD", cipher_set_aad_thunk, 2);
}

use perry_runtime::closure::{ClosureHeader, JsThis};

extern "C" fn cipher_update_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    data: f64,
    input_encoding: f64,
    output_encoding: f64,
) -> f64 {
    let args = [data, input_encoding, output_encoding];
    unsafe { dispatch_cipher(this.as_f64(), "update", &args) }
}

extern "C" fn cipher_final_thunk(_c: *const ClosureHeader, this: JsThis, enc: f64) -> f64 {
    unsafe { dispatch_cipher(this.as_f64(), "final", &[enc]) }
}

extern "C" fn cipher_set_auto_padding_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    on: f64,
) -> f64 {
    unsafe { dispatch_cipher(this.as_f64(), "setAutoPadding", &[on]) }
}

extern "C" fn cipher_get_auth_tag_thunk(_c: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { dispatch_cipher(this.as_f64(), "getAuthTag", &[]) }
}

extern "C" fn cipher_set_auth_tag_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    tag: f64,
    enc: f64,
) -> f64 {
    unsafe { dispatch_decoded(this.as_f64(), "setAuthTag", tag, enc) }
}

extern "C" fn cipher_set_aad_thunk(
    _c: *const ClosureHeader,
    this: JsThis,
    aad: f64,
    options: f64,
) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let aad = scope.root_nanbox_f64(aad);
    let options = scope.root_nanbox_f64(options);
    unsafe {
        let encoding = scope.root_nanbox_f64(encoding_option(options.get_nanbox_f64()));
        uint_option(options.get_nanbox_f64(), "plaintextLength");
        let encoding = encoding.get_nanbox_f64();
        dispatch_decoded(
            this.get_nanbox_f64(),
            "setAAD",
            aad.get_nanbox_f64(),
            encoding,
        )
    }
}

/// Calls `method` with a string `data` replaced by the Buffer of its bytes in
/// `encoding`. node checks both before it looks at the cipher's state.
unsafe fn dispatch_decoded(this: f64, method: &str, data: f64, encoding: f64) -> f64 {
    let name = if method == "setAAD" {
        "aadbuf"
    } else {
        "buffer"
    };
    check_bytes_argument(data, name);
    let Some(tag) = string_encoding(data, encoding) else {
        return dispatch_cipher(this, method, &[data]);
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    // The copy is gone before the call, which can throw.
    let data = nanbox_pointer_f64(
        alloc_buffer_from_slice(&encoded_argument_bytes(data, Some(tag))) as usize,
    );
    dispatch_cipher(this.get_nanbox_f64(), method, &[data])
}

/// `createCipheriv`/`createDecipheriv` after node's argument checks, in its
/// order and on the boxed values: `bytes_from_ptr` reads any other value as a
/// `StringHeader`. A `null` IV unboxes to an empty one, which only ECB accepts.
unsafe fn create_checked_cipher(alg: f64, key: f64, iv: f64, options: f64, encrypt: bool) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let alg = scope.root_nanbox_f64(alg);
    let key = scope.root_nanbox_f64(key);
    let iv = scope.root_nanbox_f64(iv);
    let options = scope.root_nanbox_f64(options);
    perry_runtime::validators::validate_string(alg.get_nanbox_f64(), "cipher");
    let encoding = encoding_option(options.get_nanbox_f64());
    let key_value = key.get_nanbox_f64();
    perry_runtime::validators::js_runtime_validate_crypto_key_arg(key_value, b"key".as_ptr(), 3);
    let key_encoding = string_encoding(key_value, encoding);
    let iv_root = iv;
    let iv = iv_root.get_nanbox_f64();
    let iv_value = JSValue::from_bits(iv.to_bits());
    if !iv_value.is_null()
        && !iv_value.is_any_string()
        && !perry_runtime::validators::is_buffer_like(iv)
        && !perry_runtime::buffer::object_address(iv)
            .is_some_and(perry_runtime::buffer::is_any_array_buffer)
    {
        perry_runtime::validators::throw_invalid_arg_type(
            "iv",
            "of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView",
            iv,
        );
    }
    let auth_tag_len = uint_option(options.get_nanbox_f64(), "authTagLength");
    let ptr = perry_runtime::value::js_ffi_arg_ptr;
    create_cipher_handle(
        ptr(alg.get_nanbox_f64()),
        key_argument_bytes(key.get_nanbox_f64(), key_encoding),
        match iv_root.get_nanbox_f64() {
            iv if JSValue::from_bits(iv.to_bits()).is_null() => 0,
            iv => ptr(iv),
        },
        auth_tag_len,
        options.get_nanbox_f64(),
        encrypt,
    )
}

/// `crypto.createCipheriv(alg, key, iv)` — a new `Cipheriv` object for
/// encryption and return its handle NaN-boxed as POINTER_TAG.
///
/// # Safety
/// Called with NaN-boxed JS values; `options_bits` may be undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_cipheriv(
    alg: f64,
    key: f64,
    iv: f64,
    options_bits: f64,
) -> f64 {
    create_checked_cipher(alg, key, iv, options_bits, true)
}

/// `crypto.createDecipheriv(alg, key, iv)` — a new `Decipheriv` object for
/// decryption and return its handle NaN-boxed as POINTER_TAG.
///
/// # Safety
/// Called with NaN-boxed JS values; `options_bits` may be undefined.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_decipheriv(
    alg: f64,
    key: f64,
    iv: f64,
    options_bits: f64,
) -> f64 {
    create_checked_cipher(alg, key, iv, options_bits, false)
}

/// Run `update` / `final` / `getAuthTag` / `setAuthTag` / `setAAD` /
/// `setAutoPadding` on a Cipheriv / Decipheriv object, then re-state the
/// native bytes its payload retains.
pub(super) unsafe fn dispatch_cipher(this: f64, method: &str, args: &[f64]) -> f64 {
    let family = if perry_runtime::native_payload::is_instance(this, &CIPHERIV_FAMILY) {
        &CIPHERIV_FAMILY
    } else if perry_runtime::native_payload::is_instance(this, &DECIPHERIV_FAMILY) {
        &DECIPHERIV_FAMILY
    } else {
        return nanbox_undefined();
    };
    // The methods allocate their results while the payload is borrowed, so
    // the receiver is rooted for the whole call (the payload lives as long as
    // the object does) and `this` is re-read from the root when returned.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this_root = scope.root_nanbox_f64(this);
    let args = super::hash_handles::passed_args(args);
    let state = match perry_runtime::native_payload::payload_mut::<CipherState>(this, family) {
        Ok(state) => state as *mut CipherState,
        Err(_) => return nanbox_undefined(),
    };
    let result = cipher_step(&mut *state, &this_root, method, args);
    let bytes = cipher_external_bytes(&*state);
    perry_runtime::native_payload::set_external_bytes(this_root.get_nanbox_f64(), family, bytes);
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CipherFailure {
    /// GCM / ChaCha20-Poly1305 authentication failed.
    Auth,
    /// The codec rejected the input (bad padding).
    Failed,
    /// A CBC/ECB input that is not whole blocks where no padding fills it.
    WrongLength,
    /// A key-wrap `final()` with no successful `update()` before it.
    Unsupported,
}

impl CipherFailure {
    const AUTH_CODE: u32 = 1;
    const FAILED_CODE: u32 = 2;
    const UPDATE_REJECTED_CODE: u32 = 3;
    const WRONG_LENGTH_CODE: u32 = 4;
    const FINAL_AFTER_FINAL_CODE: u32 = 5;
    const UNSUPPORTED_CODE: u32 = 6;

    fn code(self) -> u32 {
        match self {
            CipherFailure::Auth => Self::AUTH_CODE,
            CipherFailure::Failed => Self::FAILED_CODE,
            CipherFailure::WrongLength => Self::WRONG_LENGTH_CODE,
            CipherFailure::Unsupported => Self::UNSUPPORTED_CODE,
        }
    }
}

/// The output of `update(bytes)`, as OpenSSL emits it: AEAD encryption
/// emits every byte, CBC/ECB every whole block (decryption with padding
/// holds the last one back for `final()` to unpad). Key wrap and AEAD
/// decryption buffer their input until `final()`, which unwraps or
/// authenticates the whole of it.
fn update_output(state: &mut CipherState, bytes: &[u8]) -> Option<Vec<u8>> {
    if state.kind.is_aead() && state.encrypt {
        if state.aead_mac.is_none() {
            state.aead_mac = Some(AeadMac::new(state.kind, &state.key, &state.iv, &state.aad)?);
        }
        let mac = state.aead_mac.as_mut()?;
        let mut output = bytes.to_vec();
        aead_keystream(state.kind, &state.key, &state.iv, mac.ct_len, &mut output)?;
        mac.absorb(&output);
        return Some(output);
    }
    if state.kind.is_wrap() {
        if state.wrapped {
            return None;
        }
        let output = if bytes.is_empty() {
            Vec::new()
        } else {
            key_wrap(state.kind, state.encrypt, &state.key, &state.iv, bytes)?
        };
        state.wrapped = true;
        return Some(output);
    }
    state.buffer.extend_from_slice(bytes);
    if state.kind.is_aead() {
        return Some(Vec::new());
    }
    let len = state.buffer.len();
    let ready = if !state.encrypt && state.auto_padding {
        len.saturating_sub(1) / 16 * 16
    } else {
        len / 16 * 16
    };
    let mut output: Vec<u8> = state.buffer.drain(..ready).collect();
    block_crypt(
        state.kind,
        &state.key,
        &mut state.iv,
        state.encrypt,
        &mut output,
    )?;
    Some(output)
}

// ─── the stream side (node's LazyTransform `_transform` / `_flush`) ────────
//
// A Cipheriv / Decipheriv is an ordinary runtime Transform whose writes reach
// `cipher_stream_step` through the payload's hooks (`native_hooks.rs`): a
// written chunk is `update()`, `end()` is `final()`. The stream's state is
// built on first stream use, so a cipher used only through `update()` /
// `final()` never builds one.

impl perry_runtime::native_payload::StreamPayload for CipherState {
    const HOOKS: &'static perry_runtime::native_payload::StreamHooks = &CIPHER_STREAM_HOOKS;
}

static CIPHER_STREAM_HOOKS: perry_runtime::native_payload::StreamHooks =
    perry_runtime::native_payload::StreamHooks {
        kind: perry_runtime::native_payload::StreamKind::TRANSFORM,
        timing: perry_runtime::native_payload::StepTiming::INLINE,
        lazy: true,
        step: cipher_stream_step,
        error: cipher_stream_error,
        release: cipher_stream_release,
        after_step: None,
    };

/// One step for the stream runner: never calls JS, never allocates on the GC
/// heap. `final()` runs the same `final_output` the method does, so the tag
/// is ready for `getAuthTag()` once the stream has finished.
unsafe extern "C" fn cipher_stream_step(
    payload: *mut std::ffi::c_void,
    op: &perry_runtime::native_payload::StepIn,
    out: &mut perry_runtime::native_payload::StepOut,
) {
    use perry_runtime::native_payload::{StepStatus, StreamOp};
    let state = &mut *(payload as *mut CipherState);
    state.stream_out.clear();
    let result: Result<Vec<u8>, u32> = match op.op {
        StreamOp::WRITE => {
            out.consumed = op.len;
            if state.finished {
                Err(CipherFailure::UPDATE_REJECTED_CODE)
            } else {
                state.updated = true;
                let input: &[u8] = if op.input.is_null() || op.len == 0 {
                    &[]
                } else {
                    std::slice::from_raw_parts(op.input, op.len)
                };
                update_output(state, input).ok_or(CipherFailure::UPDATE_REJECTED_CODE)
            }
        }
        StreamOp::FINAL => {
            if state.finished {
                Err(CipherFailure::FINAL_AFTER_FINAL_CODE)
            } else if state.misses_tag() {
                state.finished = true;
                Err(CipherFailure::AUTH_CODE)
            } else {
                final_output(state).map_err(CipherFailure::code)
            }
        }
        _ => Ok(Vec::new()),
    };
    match result {
        Ok(bytes) => {
            state.stream_out = bytes;
            out.status = if op.op == StreamOp::FINAL {
                StepStatus::ENDED
            } else {
                StepStatus::NEED_INPUT
            };
        }
        Err(code) => {
            out.status = StepStatus::ERROR;
            out.code = code;
        }
    }
    out.out = state.stream_out.as_ptr();
    out.out_len = state.stream_out.len();
    out.external_bytes = cipher_external_bytes(state);
}

unsafe extern "C" fn cipher_stream_error(_owner: f64, code: u32) -> f64 {
    cipher_failure_error(code).value()
}

/// node's error for a failed step, streamed or a direct `final()`: a GCM
/// authentication failure and an `update()` after `final()` are plain Errors
/// (no `code`), a rejected padding or length is an OpenSSL provider error.
unsafe fn cipher_failure_error(code: u32) -> perry_runtime::error::CoreError {
    let (message, error_code) = match code {
        CipherFailure::AUTH_CODE => (GCM_AUTH_FAILURE_MESSAGE, None),
        CipherFailure::UPDATE_REJECTED_CODE => (UPDATE_REJECTED_MESSAGE, None),
        CipherFailure::UNSUPPORTED_CODE => ("Unsupported state", None),
        CipherFailure::FINAL_AFTER_FINAL_CODE => {
            ("Invalid state", Some("ERR_CRYPTO_INVALID_STATE"))
        }
        CipherFailure::WRONG_LENGTH_CODE => return openssl_cipher_error(WRONG_FINAL_BLOCK_LENGTH),
        _ => return openssl_cipher_error(BAD_DECRYPT),
    };
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    if let Some(error_code) = error_code {
        perry_runtime::node_submodules::register_error_code_pub(msg, error_code);
    }
    perry_runtime::error::CoreError::error(msg)
}

/// `destroy()` (including autoDestroy after `finish`/`end`) keeps the
/// payload: node's `getAuthTag()` still answers after the stream is done,
/// and a direct `final()` after an early `destroy()` still sees the buffered
/// input. Only the step scratch is released.
unsafe extern "C" fn cipher_stream_release(owner: f64) {
    for family in [&CIPHERIV_FAMILY, &DECIPHERIV_FAMILY] {
        if let Ok(state) = perry_runtime::native_payload::payload_mut::<CipherState>(owner, family)
        {
            state.stream_out = Vec::new();
            let bytes = cipher_external_bytes(state);
            perry_runtime::native_payload::set_external_bytes(owner, family, bytes);
            return;
        }
    }
}

/// The output of `final()` for `state` (which it finishes): no JS, no GC,
/// so the stream step and the `final()` method share it.
fn final_output(state: &mut CipherState) -> Result<Vec<u8>, CipherFailure> {
    state.finished = true;
    let plaintext_or_ct = std::mem::take(&mut state.buffer);
    let block_mode = !state.kind.is_aead() && !state.kind.is_wrap();
    // Padded decryption also needs one whole block to strip the padding from.
    let len = plaintext_or_ct.len();
    let unpadded = !state.encrypt && state.auto_padding && len == 0;
    if block_mode && (((!state.encrypt || !state.auto_padding) && len % 16 != 0) || unpadded) {
        return Err(CipherFailure::WrongLength);
    }
    let mut gcm_auth_failed = false;
    let output: Vec<u8> = match (state.kind, state.encrypt) {
        (CipherKind::Aes256Cbc, true) => {
            let block_size = 16;
            let padded_len = if state.auto_padding {
                (plaintext_or_ct.len() / block_size + 1) * block_size
            } else {
                plaintext_or_ct.len()
            };
            let mut buf = vec![0u8; padded_len];
            buf[..plaintext_or_ct.len()].copy_from_slice(&plaintext_or_ct);
            let cipher = match Aes256CbcEnc::new_from_slices(&state.key, &state.iv) {
                Ok(c) => c,
                Err(_) => return Err(CipherFailure::Failed),
            };
            if state.auto_padding {
                match cipher.encrypt_padded::<Pkcs7>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.encrypt_padded::<NoPadding>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes128Cbc, true) => {
            let block_size = 16;
            let padded_len = if state.auto_padding {
                (plaintext_or_ct.len() / block_size + 1) * block_size
            } else {
                plaintext_or_ct.len()
            };
            let mut buf = vec![0u8; padded_len];
            buf[..plaintext_or_ct.len()].copy_from_slice(&plaintext_or_ct);
            let cipher = match Aes128CbcEnc::new_from_slices(&state.key, &state.iv) {
                Ok(c) => c,
                Err(_) => return Err(CipherFailure::Failed),
            };
            if state.auto_padding {
                match cipher.encrypt_padded::<Pkcs7>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.encrypt_padded::<NoPadding>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes192Cbc, true) => {
            let block_size = 16;
            let padded_len = if state.auto_padding {
                (plaintext_or_ct.len() / block_size + 1) * block_size
            } else {
                plaintext_or_ct.len()
            };
            let mut buf = vec![0u8; padded_len];
            buf[..plaintext_or_ct.len()].copy_from_slice(&plaintext_or_ct);
            let cipher = match Aes192CbcEnc::new_from_slices(&state.key, &state.iv) {
                Ok(c) => c,
                Err(_) => return Err(CipherFailure::Failed),
            };
            if state.auto_padding {
                match cipher.encrypt_padded::<Pkcs7>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.encrypt_padded::<NoPadding>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes256Ecb, true) => {
            let block_size = 16;
            let padded_len = if state.auto_padding {
                (plaintext_or_ct.len() / block_size + 1) * block_size
            } else {
                plaintext_or_ct.len()
            };
            let mut buf = vec![0u8; padded_len];
            buf[..plaintext_or_ct.len()].copy_from_slice(&plaintext_or_ct);
            let cipher =
                Aes256EcbEnc::new_from_slice(&state.key).unwrap_or_else(|_| unreachable!());
            if state.auto_padding {
                match cipher.encrypt_padded::<EcbPkcs7>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.encrypt_padded::<EcbNoPadding>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes192Ecb, true) => {
            let block_size = 16;
            let padded_len = if state.auto_padding {
                (plaintext_or_ct.len() / block_size + 1) * block_size
            } else {
                plaintext_or_ct.len()
            };
            let mut buf = vec![0u8; padded_len];
            buf[..plaintext_or_ct.len()].copy_from_slice(&plaintext_or_ct);
            let cipher =
                Aes192EcbEnc::new_from_slice(&state.key).unwrap_or_else(|_| unreachable!());
            if state.auto_padding {
                match cipher.encrypt_padded::<EcbPkcs7>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.encrypt_padded::<EcbNoPadding>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes128Ecb, true) => {
            let block_size = 16;
            let padded_len = if state.auto_padding {
                (plaintext_or_ct.len() / block_size + 1) * block_size
            } else {
                plaintext_or_ct.len()
            };
            let mut buf = vec![0u8; padded_len];
            buf[..plaintext_or_ct.len()].copy_from_slice(&plaintext_or_ct);
            let cipher =
                Aes128EcbEnc::new_from_slice(&state.key).unwrap_or_else(|_| unreachable!());
            if state.auto_padding {
                match cipher.encrypt_padded::<EcbPkcs7>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.encrypt_padded::<EcbNoPadding>(&mut buf, plaintext_or_ct.len()) {
                    Ok(ct) => ct.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes256Cbc, false) => {
            let mut buf = plaintext_or_ct.clone();
            let cipher = match Aes256CbcDec::new_from_slices(&state.key, &state.iv) {
                Ok(c) => c,
                Err(_) => return Err(CipherFailure::Failed),
            };
            if state.auto_padding {
                match cipher.decrypt_padded::<Pkcs7>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.decrypt_padded::<NoPadding>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes128Cbc, false) => {
            let mut buf = plaintext_or_ct.clone();
            let cipher = match Aes128CbcDec::new_from_slices(&state.key, &state.iv) {
                Ok(c) => c,
                Err(_) => return Err(CipherFailure::Failed),
            };
            if state.auto_padding {
                match cipher.decrypt_padded::<Pkcs7>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.decrypt_padded::<NoPadding>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes192Cbc, false) => {
            let mut buf = plaintext_or_ct.clone();
            let cipher = match Aes192CbcDec::new_from_slices(&state.key, &state.iv) {
                Ok(c) => c,
                Err(_) => return Err(CipherFailure::Failed),
            };
            if state.auto_padding {
                match cipher.decrypt_padded::<Pkcs7>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.decrypt_padded::<NoPadding>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes256Ecb, false) => {
            let mut buf = plaintext_or_ct.clone();
            let cipher =
                Aes256EcbDec::new_from_slice(&state.key).unwrap_or_else(|_| unreachable!());
            if state.auto_padding {
                match cipher.decrypt_padded::<EcbPkcs7>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.decrypt_padded::<EcbNoPadding>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes192Ecb, false) => {
            let mut buf = plaintext_or_ct.clone();
            let cipher =
                Aes192EcbDec::new_from_slice(&state.key).unwrap_or_else(|_| unreachable!());
            if state.auto_padding {
                match cipher.decrypt_padded::<EcbPkcs7>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.decrypt_padded::<EcbNoPadding>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        (CipherKind::Aes128Ecb, false) => {
            let mut buf = plaintext_or_ct.clone();
            let cipher =
                Aes128EcbDec::new_from_slice(&state.key).unwrap_or_else(|_| unreachable!());
            if state.auto_padding {
                match cipher.decrypt_padded::<EcbPkcs7>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            } else {
                match cipher.decrypt_padded::<EcbNoPadding>(&mut buf) {
                    Ok(pt) => pt.to_vec(),
                    Err(_) => return Err(CipherFailure::Failed),
                }
            }
        }
        // Key wrap ran at `update()`; final only fails when none succeeded.
        (kind, _) if kind.is_wrap() => {
            if !state.wrapped {
                return Err(CipherFailure::Unsupported);
            }
            Vec::new()
        }
        // AEAD encrypt: update emitted all the ciphertext, so final only
        // finishes the running authenticator into the tag for getAuthTag().
        (kind, true) if kind.is_aead() => {
            let mac = match state.aead_mac.take() {
                Some(mac) => mac,
                None => match AeadMac::new(kind, &state.key, &state.iv, &state.aad) {
                    Some(mac) => mac,
                    None => return Err(CipherFailure::Failed),
                },
            };
            state.auth_tag = Some(mac.finish()[..state.auth_tag_len].to_vec());
            Vec::new()
        }
        (CipherKind::ChaCha20Poly1305, false) if state.auth_tag.is_none() => {
            match encrypt_chacha20_poly1305(&state.key, &state.iv, &[], &plaintext_or_ct) {
                Some((plaintext, _)) => plaintext,
                None => return Err(CipherFailure::Failed),
            }
        }
        (kind, false) if kind.is_aead() => {
            let tag = match state.auth_tag.as_ref() {
                Some(t) if t.len() == state.auth_tag_len => t.clone(),
                _ => {
                    gcm_auth_failed = true;
                    Vec::new()
                }
            };
            match decrypt_gcm_for_kind(
                kind,
                &state.key,
                &state.iv,
                &state.aad,
                &plaintext_or_ct,
                &tag,
            ) {
                Some(pt) => pt,
                None => {
                    gcm_auth_failed = true;
                    Vec::new()
                }
            }
        }
        _ => return Err(CipherFailure::Failed),
    };
    if gcm_auth_failed {
        return Err(CipherFailure::Auth);
    }
    Ok(output)
}

fn decoding_mode(tag: EncodingTag) -> DecodingMode {
    match tag {
        EncodingTag::Utf8 => DecodingMode::Utf8,
        EncodingTag::Hex => DecodingMode::Hex,
        EncodingTag::Base64 => DecodingMode::Base64,
        EncodingTag::Base64Url => DecodingMode::Base64Url,
        EncodingTag::Latin1 => DecodingMode::Latin1,
        EncodingTag::Ascii => DecodingMode::Ascii,
        EncodingTag::Utf16Le => DecodingMode::Utf16Le,
    }
}

/// The output encoding; `None` stands for a Buffer. Node converts ECDH's to a
/// string, but here it refuses any truthy value that is not a string or a
/// String object.
unsafe fn output_encoding(value: f64) -> Result<Option<DecodingMode>, super::ecdh::EcdhError> {
    if perry_runtime::value::js_is_truthy(value) != 0
        && !JSValue::from_bits(value.to_bits()).is_any_string()
        && !js_truthy(perry_runtime::object::js_util_types_is_string_object(value))
    {
        return Err(super::ecdh::EcdhError::Encoding(value));
    }
    Ok(super::ecdh::ecdh_output_encoding(value)?.map(decoding_mode))
}

/// Re-state the payload's native bytes before a throw, which skips the
/// accounting in `dispatch_cipher`.
unsafe fn restate_external_bytes(
    state: &CipherState,
    this_root: &perry_runtime::gc::RuntimeHandle<'_>,
) {
    let family = if state.encrypt {
        &CIPHERIV_FAMILY
    } else {
        &DECIPHERIV_FAMILY
    };
    let bytes = cipher_external_bytes(state);
    perry_runtime::native_payload::set_external_bytes(this_root.get_nanbox_f64(), family, bytes);
}

/// What `update()` (`last` false) or `final()` returns for `output`: a Buffer,
/// or the text the object's decoder makes of it. As in Node, the encoding is
/// checked after the cipher has consumed the input, and the first one stays.
///
/// `state` is a raw pointer because reading a String object can run its own
/// `toString`, which may call back into this object.
unsafe fn output_value(
    state: *mut CipherState,
    this_root: &perry_runtime::gc::RuntimeHandle<'_>,
    output: Vec<u8>,
    encoding: &perry_runtime::gc::RuntimeHandle<'_>,
    last: bool,
) -> f64 {
    let mode = match output_encoding(encoding.get_nanbox_f64()) {
        Ok(Some(mode)) => mode,
        Ok(None) => return nanbox_pointer_f64(alloc_buffer_from_slice(&output) as usize),
        Err(error) => {
            // A throw skips Rust drops.
            drop(output);
            restate_external_bytes(&*state, this_root);
            error.throw()
        }
    };
    let decoder = (*state)
        .decoder
        .get_or_insert_with(|| StringDecoderHandle::with_mode(mode));
    let current = decoder.mode();
    if current != mode {
        drop(output);
        restate_external_bytes(&*state, this_root);
        throw_encoding_change(current, encoding.get_nanbox_f64())
    }
    let text = if last {
        decoder.end(&output)
    } else {
        decoder.write(&output)
    };
    drop(output);
    nanbox_str(text.unwrap_or_else(|error| {
        restate_external_bytes(&*state, this_root);
        error.throw()
    }))
}

unsafe fn throw_encoding_change(current: DecodingMode, encoding: f64) -> ! {
    let message = format!(
        "The argument 'outputEncoding' cannot be changed from '{}'. Received {}",
        canonical_encoding_name(current),
        super::mac::inspected(encoding)
    );
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
}

/// Throws unless a byte tag has the length the decipher was created with.
unsafe fn check_auth_tag_length(args: &[f64], expected: usize) {
    let length = args.first().and_then(|&tag| {
        perry_runtime::buffer::bytes::no_gc(|scope| {
            let bytes = perry_runtime::buffer::bytes::bytes(tag, scope);
            bytes.ok().map(<[u8]>::len)
        })
    });
    if let Some(length) = length.filter(|&length| length != expected) {
        throw_auth_tag_length(length);
    }
}

fn throw_auth_tag_length(length: usize) -> ! {
    perry_runtime::fs::validate::throw_type_error_with_code(
        &format!("Invalid authentication tag length: {length}"),
        "ERR_CRYPTO_INVALID_AUTH_TAG",
    )
}

unsafe fn cipher_step(
    state_ptr: &mut CipherState,
    this_root: &perry_runtime::gc::RuntimeHandle<'_>,
    method: &str,
    args: &[f64],
) -> f64 {
    let state_ptr: *mut CipherState = state_ptr;
    // #2962 — validate the Node Cipher/Decipher state machine BEFORE taking
    // the working lock below. The `throw_*` helpers `longjmp` out of this
    // frame, which would otherwise leave the per-handle `Mutex` locked on this
    // thread and deadlock the next dispatch call. Read the flags under a
    // short-lived guard, drop it, then throw.
    let mut invalid_state = false;
    let mut invalid_state_for: Option<&'static str> = None;
    let mut plain_error: Option<&'static str> = None;
    {
        let g = &mut *state_ptr;
        match method {
            "final" if g.finished => invalid_state = true,
            "final" if g.misses_tag() => {
                g.finished = true;
                plain_error = Some(GCM_AUTH_FAILURE_MESSAGE);
            }
            "update" if g.finished => plain_error = Some(UPDATE_REJECTED_MESSAGE),
            "setAutoPadding" if g.finished => invalid_state_for = Some("setAutoPadding"),
            "setAuthTag"
                if g.finished || g.encrypt || !g.kind.is_aead() || g.auth_tag.is_some() =>
            {
                invalid_state_for = Some("setAuthTag")
            }
            "getAuthTag" if !g.finished || !g.encrypt || !g.kind.is_aead() => {
                invalid_state_for = Some("getAuthTag")
            }
            "setAAD" if g.updated || g.finished || !g.kind.is_aead() => {
                invalid_state_for = Some("setAAD")
            }
            _ => {}
        }
    }
    if invalid_state {
        perry_runtime::fs::validate::throw_error_with_code(
            "Invalid state",
            "ERR_CRYPTO_INVALID_STATE",
        );
    }
    if let Some(op) = invalid_state_for {
        throw_invalid_state_for(op);
    }
    if let Some(message) = plain_error {
        throw_plain_error(message);
    }
    if method == "setAuthTag" {
        check_auth_tag_length(args, (*state_ptr).auth_tag_len);
    }
    let state = &mut *state_ptr;
    match method {
        // `update(data, inputEncoding, outputEncoding)`. An update after
        // `final()` is rejected in the guard above.
        "update" => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let encoding =
                scope.root_nanbox_f64(args.get(2).copied().unwrap_or_else(nanbox_undefined));
            let bytes = super::hash_handles::update_bytes(args);
            state.updated = true;
            let output = update_output(state, &bytes);
            drop(bytes);
            let Some(output) = output else {
                throw_plain_error(UPDATE_REJECTED_MESSAGE)
            };
            output_value(state_ptr, this_root, output, &encoding, false)
        }
        // `final(outputEncoding)`. For AEAD encryption `final_output` also
        // stores the tag `getAuthTag()` returns. A repeated `final()` is
        // rejected in the guard above.
        "final" => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let encoding =
                scope.root_nanbox_f64(args.first().copied().unwrap_or_else(nanbox_undefined));
            let output = match final_output(state) {
                Ok(v) => v,
                Err(failure) => {
                    restate_external_bytes(state, this_root);
                    perry_runtime::exception::throw_core(cipher_failure_error(failure.code()))
                }
            };
            output_value(state_ptr, this_root, output, &encoding, true)
        }
        // `.getAuthTag()` — GCM-encrypt only. Returns the 16-byte tag
        // that `.final()` stashed. Calling this before `.final()` (or on
        // a non-GCM cipher) yields undefined.
        "getAuthTag" => {
            // Before-final rejection handled in the pre-lock guard above;
            // after `final()` the stashed tag is returned.
            match state.auth_tag.as_ref() {
                Some(tag) => {
                    let buf = alloc_buffer_from_slice(tag);
                    nanbox_pointer_f64(buf as usize)
                }
                None => nanbox_undefined(),
            }
        }
        // `.setAuthTag(tag)` — GCM-decrypt only. Stores the tag so
        // `.final()` can authenticate. Returns the handle (Node returns
        // `this`); the chain-call surface in Perry doesn't rely on the
        // return shape, but mirroring Node's API matters for the rare
        // chained `d.setAuthTag(t).update(x).final()` case.
        "setAuthTag" => {
            // After-final rejection handled in the pre-lock guard above.
            if state.encrypt || !state.kind.is_aead() {
                return nanbox_undefined();
            }
            let tag = args.first().copied().unwrap_or_else(nanbox_undefined);
            check_bytes_argument(tag, "buffer");
            state.auth_tag = Some(argument_bytes(tag));
            this_root.get_nanbox_f64()
        }
        // `.setAAD(buf)` — bind additional authenticated data. Each call adds
        // to the data of the calls before it.
        "setAAD" => {
            // After-update / after-final rejection handled in the pre-lock
            // guard above.
            let aad = args.first().copied().unwrap_or_else(nanbox_undefined);
            check_bytes_argument(aad, "aadbuf");
            state.aad.extend_from_slice(&argument_bytes(aad));
            this_root.get_nanbox_f64()
        }
        // `.setAutoPadding([autoPadding])` — Node defaults to PKCS#7
        // padding for CBC/ECB and allows callers to disable it for exact
        // block-size inputs. Return `this` for chaining.
        "setAutoPadding" => {
            // After-final rejection handled in the pre-lock guard above.
            state.auto_padding = args.first().copied().map(js_truthy).unwrap_or(true);
            this_root.get_nanbox_f64()
        }
        _ => nanbox_undefined(),
    }
}

#[cfg(test)]
mod zeroize_tests {
    use super::*;

    /// #15740: the cipher's copy of the key clears when the payload drops.
    #[test]
    fn cipher_key_copy_is_cleared_on_drop() {
        let _: fn(&CipherState) -> &Zeroizing<Vec<u8>> = |state| &state.key;
    }
}

#[cfg(test)]
mod ecb_tests {
    use super::*;

    #[test]
    fn aes_128_ecb_matches_the_fips_197_block_vector() {
        let key = perry_hex::decode("000102030405060708090a0b0c0d0e0f").unwrap();
        let mut block = perry_hex::decode("00112233445566778899aabbccddeeff").unwrap();
        let expected = perry_hex::decode("69c4e0d86a7b0430d8cdb78070b4c55a").unwrap();

        let encrypted = Aes128EcbEnc::new_from_slice(&key)
            .unwrap()
            .encrypt_padded::<EcbNoPadding>(&mut block, 16)
            .unwrap()
            .to_vec();
        assert_eq!(encrypted, expected);

        let mut encrypted = encrypted;
        let decrypted = Aes128EcbDec::new_from_slice(&key)
            .unwrap()
            .decrypt_padded::<EcbNoPadding>(&mut encrypted)
            .unwrap();
        assert_eq!(
            decrypted,
            perry_hex::decode("00112233445566778899aabbccddeeff").unwrap()
        );
    }

    #[test]
    fn aes_ecb_pkcs7_round_trips_all_supported_key_widths() {
        let plaintext = b"Perry ECB 0.2";

        let mut aes128 = vec![0; 16];
        aes128[..plaintext.len()].copy_from_slice(plaintext);
        let encrypted = Aes128EcbEnc::new_from_slice(&[0x11; 16])
            .unwrap()
            .encrypt_padded::<EcbPkcs7>(&mut aes128, plaintext.len())
            .unwrap()
            .to_vec();
        let mut encrypted128 = encrypted;
        assert_eq!(
            Aes128EcbDec::new_from_slice(&[0x11; 16])
                .unwrap()
                .decrypt_padded::<EcbPkcs7>(&mut encrypted128)
                .unwrap(),
            plaintext
        );

        let mut aes192 = vec![0; 16];
        aes192[..plaintext.len()].copy_from_slice(plaintext);
        let encrypted = Aes192EcbEnc::new_from_slice(&[0x22; 24])
            .unwrap()
            .encrypt_padded::<EcbPkcs7>(&mut aes192, plaintext.len())
            .unwrap()
            .to_vec();
        let mut encrypted192 = encrypted;
        assert_eq!(
            Aes192EcbDec::new_from_slice(&[0x22; 24])
                .unwrap()
                .decrypt_padded::<EcbPkcs7>(&mut encrypted192)
                .unwrap(),
            plaintext
        );

        let mut aes256 = vec![0; 16];
        aes256[..plaintext.len()].copy_from_slice(plaintext);
        let encrypted = Aes256EcbEnc::new_from_slice(&[0x33; 32])
            .unwrap()
            .encrypt_padded::<EcbPkcs7>(&mut aes256, plaintext.len())
            .unwrap()
            .to_vec();
        let mut encrypted256 = encrypted;
        assert_eq!(
            Aes256EcbDec::new_from_slice(&[0x33; 32])
                .unwrap()
                .decrypt_padded::<EcbPkcs7>(&mut encrypted256)
                .unwrap(),
            plaintext
        );
    }
}

#[cfg(test)]
#[path = "cipher_error_tests.rs"]
mod cipher_error_tests;

#[cfg(test)]
mod stream_step_tests {
    use super::*;
    use perry_runtime::native_payload::{StepIn, StepOut, StepStatus, StreamOp};

    fn gcm_state(encrypt: bool) -> CipherState {
        CipherState {
            kind: CipherKind::Aes256Gcm,
            encrypt,
            key: Zeroizing::new(vec![0; 32]),
            iv: vec![0; 12],
            auth_tag_len: 16,
            tag_required: true,
            buffer: Vec::new(),
            auth_tag: None,
            aad: Vec::new(),
            auto_padding: true,
            finished: false,
            updated: false,
            stream_out: Vec::new(),
            aead_mac: None,
            wrapped: false,
            decoder: None,
        }
    }

    fn step(state: &mut CipherState, op: StreamOp, input: &[u8]) -> (StepStatus, u32, Vec<u8>) {
        let step_in = StepIn {
            op,
            flush_kind: 0,
            input: input.as_ptr(),
            len: input.len(),
        };
        let mut out = StepOut {
            consumed: 0,
            out: std::ptr::null(),
            out_len: 0,
            status: StepStatus::NEED_INPUT,
            code: 0,
            external_bytes: 0,
        };
        unsafe {
            cipher_stream_step(
                state as *mut CipherState as *mut std::ffi::c_void,
                &step_in,
                &mut out,
            )
        };
        let bytes = unsafe { std::slice::from_raw_parts(out.out, out.out_len) }.to_vec();
        (out.status, out.code, bytes)
    }

    #[test]
    fn stream_steps_match_update_final_and_keep_the_tag() {
        let plain = b"0123456789abcdef".repeat(40);
        let mut reference = gcm_state(true);
        let mut expected = update_output(&mut reference, &plain).unwrap();
        expected.extend(final_output(&mut reference).unwrap());

        let mut state = gcm_state(true);
        let (s1, _, a) = step(&mut state, StreamOp::WRITE, &plain[..100]);
        let (s2, _, b) = step(&mut state, StreamOp::WRITE, &plain[100..]);
        let (s3, _, c) = step(&mut state, StreamOp::FINAL, &[]);
        assert_eq!(
            (s1, s2, s3),
            (
                StepStatus::NEED_INPUT,
                StepStatus::NEED_INPUT,
                StepStatus::ENDED
            )
        );
        assert_eq!([a, b, c].concat(), expected);
        assert_eq!(state.auth_tag, reference.auth_tag);

        // A write after the end is node's "unsupported state" error.
        let (s4, code, _) = step(&mut state, StreamOp::WRITE, b"x");
        assert_eq!(
            (s4, code),
            (StepStatus::ERROR, CipherFailure::UPDATE_REJECTED_CODE)
        );
    }

    #[test]
    fn gcm_decrypt_without_a_tag_or_with_a_bad_one_is_an_auth_error() {
        let mut enc = gcm_state(true);
        let mut ct = update_output(&mut enc, b"hello").unwrap();
        ct.extend(final_output(&mut enc).unwrap());

        let mut untagged = gcm_state(false);
        step(&mut untagged, StreamOp::WRITE, &ct);
        let (status, code, _) = step(&mut untagged, StreamOp::FINAL, &[]);
        assert_eq!(
            (status, code),
            (StepStatus::ERROR, CipherFailure::AUTH_CODE)
        );
        // A second finalization is node's ERR_CRYPTO_INVALID_STATE, not a clean end.
        let (status, code, _) = step(&mut untagged, StreamOp::FINAL, &[]);
        assert_eq!(
            (status, code),
            (StepStatus::ERROR, CipherFailure::FINAL_AFTER_FINAL_CODE)
        );

        let mut tampered = gcm_state(false);
        let mut tag = enc.auth_tag.clone().unwrap();
        tag[0] ^= 1;
        tampered.auth_tag = Some(tag);
        step(&mut tampered, StreamOp::WRITE, &ct);
        let (status, code, _) = step(&mut tampered, StreamOp::FINAL, &[]);
        assert_eq!(
            (status, code),
            (StepStatus::ERROR, CipherFailure::AUTH_CODE)
        );

        let mut good = gcm_state(false);
        good.auth_tag = enc.auth_tag.clone();
        step(&mut good, StreamOp::WRITE, &ct);
        let (status, _, plain) = step(&mut good, StreamOp::FINAL, &[]);
        assert_eq!(
            (status, plain.as_slice()),
            (StepStatus::ENDED, &b"hello"[..])
        );
    }

    #[test]
    fn cbc_decrypt_of_a_partial_block_is_a_length_error_not_bad_decrypt() {
        let cbc = |encrypt| CipherState {
            kind: CipherKind::Aes128Cbc,
            key: vec![0; 16].into(),
            iv: vec![0; 16],
            tag_required: false,
            ..gcm_state(encrypt)
        };
        let mut partial = cbc(false);
        step(&mut partial, StreamOp::WRITE, &[0]);
        let (status, code, _) = step(&mut partial, StreamOp::FINAL, &[]);
        assert_eq!(
            (status, code),
            (StepStatus::ERROR, CipherFailure::WRONG_LENGTH_CODE)
        );

        let mut bad_padding = cbc(false);
        step(&mut bad_padding, StreamOp::WRITE, &[0; 16]);
        let (status, code, _) = step(&mut bad_padding, StreamOp::FINAL, &[]);
        assert_eq!(
            (status, code),
            (StepStatus::ERROR, CipherFailure::FAILED_CODE)
        );
    }

    fn chunked(state: &mut CipherState, input: &[u8], sizes: &[usize]) -> (Vec<Vec<u8>>, Vec<u8>) {
        let mut writes = Vec::new();
        let mut rest = input;
        for &n in sizes.iter().cycle() {
            if rest.is_empty() {
                break;
            }
            let (head, tail) = rest.split_at(n.min(rest.len()));
            writes.push(update_output(state, head).unwrap());
            rest = tail;
        }
        let last = final_output(state).unwrap();
        (writes, last)
    }

    #[test]
    fn aead_encryption_is_incremental_and_matches_the_one_shot_tag() {
        let plain: Vec<u8> = (0..1000u32).map(|i| i as u8).collect();
        for (kind, key_len, iv) in [
            (CipherKind::Aes128Gcm, 16, vec![7; 12]),
            (CipherKind::Aes256Gcm, 32, vec![7; 12]),
            (CipherKind::Aes192Gcm, 24, vec![7; 20]),
            (CipherKind::ChaCha20Poly1305, 32, vec![7; 12]),
        ] {
            let key = vec![3; key_len];
            let aad = b"header".to_vec();
            let (ct, tag) = encrypt_gcm_for_kind(kind, &key, &iv, &aad, &plain, 16).unwrap();
            let mut state = CipherState {
                kind,
                key: key.into(),
                iv,
                aad,
                ..gcm_state(true)
            };
            let (writes, last) = chunked(&mut state, &plain, &[1, 15, 16, 17, 100]);
            assert!(
                writes
                    .iter()
                    .zip([1, 15, 16, 17, 100])
                    .all(|(w, n)| w.len() == n)
            );
            assert_eq!([writes.concat(), last].concat(), ct);
            assert_eq!(state.auth_tag, Some(tag));
        }
    }

    #[test]
    fn cbc_and_ecb_emit_whole_blocks_per_update() {
        let plain: Vec<u8> = (0..100u32).map(|i| i as u8).collect();
        for kind in [CipherKind::Aes128Cbc, CipherKind::Aes256Ecb] {
            let block_state = |encrypt| CipherState {
                kind,
                key: vec![
                    5;
                    if kind == CipherKind::Aes128Cbc {
                        16
                    } else {
                        32
                    }
                ]
                .into(),
                iv: if kind.is_ecb() {
                    Vec::new()
                } else {
                    vec![9; 16]
                },
                tag_required: false,
                ..gcm_state(encrypt)
            };
            let mut whole = block_state(true);
            whole.buffer = plain.clone();
            let one_shot = final_output(&mut whole).unwrap();

            let mut enc = block_state(true);
            let (writes, last) = chunked(&mut enc, &plain, &[16, 5, 30]);
            let lens: Vec<usize> = writes.iter().map(Vec::len).collect();
            assert_eq!(lens, [16, 0, 32, 16, 0, 32]);
            let ct = [writes.concat(), last].concat();
            assert_eq!(ct, one_shot);

            // Decryption with padding holds the last whole block for final().
            let mut dec = block_state(false);
            let first = update_output(&mut dec, &ct[..32]).unwrap();
            assert_eq!(first.len(), 16);
            let (writes, last) = chunked(&mut dec, &ct[32..], &[7]);
            assert_eq!([first, writes.concat(), last].concat(), plain);
        }
    }
}
