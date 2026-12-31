use super::*;
use crate::string_decoder::{DecodingMode, StringDecoderHandle, canonical_encoding_name};

/// Per-handle cipher state. `buffer` holds the input `update()` has not
/// emitted yet: a CBC/ECB partial (or held-back) block.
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
    /// AEAD: the authenticator, built at the first `update()`
    /// (AAD is fixed from then on) and consumed by `final()`.
    aead_mac: Option<AeadMac>,
    /// Key wrap and CCM: an `update()` took its input, which is the whole
    /// message, so later ones are rejected.
    message_done: bool,
    /// CCM: `final()` has to fail.
    ccm_failed: bool,
    /// CCM: the length `setAAD()` announced.
    plaintext_len: Option<usize>,
    /// CTR, CFB and OFB: the bytes of the message so far.
    offset: u64,
    /// Set by the first `update()` or `final()` that asks for a string: it
    /// carries the characters a chunk leaves incomplete into the next one.
    decoder: Option<StringDecoderHandle>,
}
/// Key material and buffers of its own.
impl perry_runtime::native_payload::Payload for CipherState {
    const RELEASE: perry_runtime::native_payload::ReleaseKind =
        perry_runtime::native_payload::ReleaseKind::Leaf;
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
    let kind = cipher_by_name(std::str::from_utf8(&alg_bytes).unwrap_or(""));
    let Some(kind) = kind else {
        drop((key, alg_bytes));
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
    // node validates the IV, then the tag length, then the key.
    let iv_ok = kind.accepts_iv_len(iv.len());
    let tag_missing = kind.mode == Mode::Ccm && auth_tag_len.is_none();
    let tag_required =
        kind.is_aead() && (kind.mode != Mode::ChaCha20Poly1305 || auth_tag_len.is_some());
    let auth_tag_len = match auth_tag_len {
        _ if !kind.is_aead() => 0,
        Some(len) => len,
        None => 16,
    };
    let tag_ok = kind.accepts_tag_len(auth_tag_len);
    if !iv_ok || tag_missing || !tag_ok || key.len() != kind.key_len {
        drop((key, iv));
        if !iv_ok {
            drop(alg_bytes);
            perry_runtime::fs::validate::throw_type_error_with_code(
                "Invalid initialization vector",
                "ERR_CRYPTO_INVALID_IV",
            );
        }
        if tag_missing {
            // The caller's spelling of a name that is known, so ASCII.
            let message = format!(
                "authTagLength required for {}",
                String::from_utf8_lossy(&alg_bytes)
            );
            let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
            drop((message, alg_bytes));
            perry_runtime::node_submodules::register_error_code_pub(
                msg,
                "ERR_CRYPTO_INVALID_AUTH_TAG",
            );
            perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg));
        }
        drop(alg_bytes);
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
        message_done: false,
        ccm_failed: false,
        plaintext_len: None,
        offset: 0,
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
    unsafe { dispatch_decoded(this.as_f64(), "setAuthTag", tag, enc, None) }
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
        let plaintext_len = uint_option(options.get_nanbox_f64(), "plaintextLength");
        let encoding = encoding.get_nanbox_f64();
        dispatch_decoded(
            this.get_nanbox_f64(),
            "setAAD",
            aad.get_nanbox_f64(),
            encoding,
            plaintext_len,
        )
    }
}

/// Calls `method` with a string `data` replaced by the Buffer of its bytes in
/// `encoding`, and the `plaintextLength` of `setAAD`. node checks all of them
/// before it looks at the cipher's state.
unsafe fn dispatch_decoded(
    this: f64,
    method: &str,
    data: f64,
    encoding: f64,
    plaintext_len: Option<usize>,
) -> f64 {
    let plaintext_len = plaintext_len.map_or(nanbox_undefined(), |len| len as f64);
    let name = if method == "setAAD" {
        "aadbuf"
    } else {
        "buffer"
    };
    check_bytes_argument(data, name);
    let Some(tag) = string_encoding(data, encoding) else {
        return dispatch_cipher(this, method, &[data, plaintext_len]);
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    // The copy is gone before the call, which can throw.
    let data = nanbox_pointer_f64(
        alloc_buffer_from_slice(&encoded_argument_bytes(data, Some(tag))) as usize,
    );
    dispatch_cipher(this.get_nanbox_f64(), method, &[data, plaintext_len])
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
    /// An AEAD's authentication failed.
    Auth,
    /// The cipher takes no more input, or not this one.
    Rejected,
    /// A CCM message too long for its nonce.
    MessageLength,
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
    const MESSAGE_LENGTH_CODE: u32 = 7;

    fn code(self) -> u32 {
        match self {
            CipherFailure::Auth => Self::AUTH_CODE,
            CipherFailure::Rejected => Self::UPDATE_REJECTED_CODE,
            CipherFailure::MessageLength => Self::MESSAGE_LENGTH_CODE,
            CipherFailure::Failed => Self::FAILED_CODE,
            CipherFailure::WrongLength => Self::WRONG_LENGTH_CODE,
            CipherFailure::Unsupported => Self::UNSUPPORTED_CODE,
        }
    }
}

/// The output of `update(bytes)`, as OpenSSL emits it: GCM, ChaCha20-Poly1305
/// and the stream modes emit every byte, and `final()` of an AEAD only makes or
/// checks the tag. CBC/ECB emit every whole block (decryption with padding holds
/// the last one back for `final()` to unpad). Key wrap and CCM treat their input
/// as one message.
fn update_output(state: &mut CipherState, bytes: &[u8]) -> Result<Vec<u8>, CipherFailure> {
    use CipherFailure::Rejected;
    let kind = state.kind;
    match kind.mode {
        Mode::Ccm => ccm_update(state, bytes),
        Mode::Gcm | Mode::ChaCha20Poly1305 => aead_update(state, bytes).ok_or(Rejected),
        Mode::Wrap => {
            if state.message_done {
                return Err(Rejected);
            }
            let output = if bytes.is_empty() {
                Vec::new()
            } else {
                key_wrap(kind, state.encrypt, &state.key, &state.iv, bytes).ok_or(Rejected)?
            };
            state.message_done = true;
            Ok(output)
        }
        Mode::Ctr | Mode::Cfb | Mode::Cfb1 | Mode::Cfb8 | Mode::Ofb => {
            let mut output = bytes.to_vec();
            let (key, iv, at) = (&state.key, &mut state.iv, state.offset);
            let done = if kind.mode == Mode::Ctr {
                ctr_crypt(key, iv, at, &mut output)
            } else {
                feedback_crypt(kind, key, iv, at, state.encrypt, &mut output)
            };
            done.ok_or(Rejected)?;
            state.offset += bytes.len() as u64;
            Ok(output)
        }
        Mode::Cbc | Mode::Ecb => {
            state.buffer.extend_from_slice(bytes);
            let len = state.buffer.len();
            let block = kind.block_len();
            let ready = if !state.encrypt && state.auto_padding {
                len.saturating_sub(1) / block * block
            } else {
                len / block * block
            };
            let mut output: Vec<u8> = state.buffer.drain(..ready).collect();
            block_crypt(kind, &state.key, &mut state.iv, state.encrypt, &mut output)
                .ok_or(Rejected)?;
            Ok(output)
        }
    }
}

/// GCM and ChaCha20-Poly1305.
fn aead_update(state: &mut CipherState, bytes: &[u8]) -> Option<Vec<u8>> {
    if state.aead_mac.is_none() {
        state.aead_mac = Some(AeadMac::new(state.kind, &state.key, &state.iv, &state.aad)?);
    }
    let mac = state.aead_mac.as_mut()?;
    let mut output = bytes.to_vec();
    let at = mac.ct_len;
    // The authenticator reads the ciphertext, on either side.
    if !state.encrypt {
        mac.absorb(bytes);
    }
    aead_keystream(state.kind, &state.key, &state.iv, at, &mut output)?;
    if state.encrypt {
        mac.absorb(&output);
    }
    Some(output)
}

/// A CCM message comes in one `update()`. Its failure to authenticate shows in
/// `final()`, as in node; the text is withheld at once.
fn ccm_update(state: &mut CipherState, bytes: &[u8]) -> Result<Vec<u8>, CipherFailure> {
    if bytes.len() > ccm_max_message(state.iv.len()) {
        return Err(CipherFailure::MessageLength);
    }
    if state.encrypt && state.message_done && !state.ccm_failed && bytes.is_empty() {
        // The tag stays that of the message. OpenSSL computes another one here,
        // which does not open it.
        return Ok(Vec::new());
    }
    let length_ok = state.plaintext_len.is_none_or(|len| len == bytes.len());
    if state.message_done || (state.encrypt && !length_ok) {
        // node still verifies a decrypted message after a second update().
        state.ccm_failed |= state.encrypt;
        state.message_done = true;
        return Err(CipherFailure::Rejected);
    }
    state.message_done = true;
    let mut output = bytes.to_vec();
    let tag = ccm_crypt(
        state.kind,
        &state.key,
        &state.iv,
        &state.aad,
        state.auth_tag_len,
        state.encrypt,
        &mut output,
    )
    .ok_or(CipherFailure::Rejected)?;
    if state.encrypt {
        state.auth_tag = Some(tag[..state.auth_tag_len].to_vec());
        return Ok(output);
    }
    let verified = length_ok
        && state
            .auth_tag
            .as_ref()
            .is_some_and(|given| given.len() == state.auth_tag_len && tag_prefix_eq(given, &tag));
    if !verified {
        state.ccm_failed = true;
        output.fill(0);
        output.clear();
    }
    Ok(output)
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
                update_output(state, input).map_err(CipherFailure::code)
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

/// node's error for a failed step, streamed or direct: an AEAD's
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
        CipherFailure::MESSAGE_LENGTH_CODE => {
            let message = "Invalid message length";
            let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
            perry_runtime::node_submodules::register_error_code_pub(
                msg,
                "ERR_CRYPTO_INVALID_MESSAGELEN",
            );
            return perry_runtime::error::CoreError::range_error(msg);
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
    let kind = state.kind;
    match kind.mode {
        Mode::Cbc | Mode::Ecb => final_block(state),
        Mode::Ctr | Mode::Cfb | Mode::Cfb1 | Mode::Cfb8 | Mode::Ofb => Ok(Vec::new()),
        // Key wrap ran at `update()`; final only fails when none succeeded.
        Mode::Wrap if state.message_done => Ok(Vec::new()),
        Mode::Wrap => Err(CipherFailure::Unsupported),
        Mode::Ccm => {
            // An encryption without update() is one of the empty message; node
            // wants an update() for every decryption.
            if !state.message_done {
                state.ccm_failed = !state.encrypt || ccm_update(state, &[]).is_err();
            }
            if state.ccm_failed {
                state.auth_tag = None;
                return Err(CipherFailure::Auth);
            }
            Ok(Vec::new())
        }
        // `update()` emitted every byte, so final only finishes the running
        // authenticator, into the tag for getAuthTag() or against the given one.
        Mode::Gcm | Mode::ChaCha20Poly1305 => {
            let mac = match state.aead_mac.take() {
                Some(mac) => mac,
                None => AeadMac::new(kind, &state.key, &state.iv, &state.aad)
                    .ok_or(CipherFailure::Failed)?,
            };
            let tag = mac.finish();
            if state.encrypt {
                state.auth_tag = Some(tag[..state.auth_tag_len].to_vec());
            } else if let Some(given) = &state.auth_tag {
                if given.len() != state.auth_tag_len || !tag_prefix_eq(given, &tag) {
                    return Err(CipherFailure::Auth);
                }
            } else if state.tag_required {
                return Err(CipherFailure::Auth);
            }
            Ok(Vec::new())
        }
    }
}

/// The last block of CBC/ECB, with its padding added or taken off.
fn final_block(state: &mut CipherState) -> Result<Vec<u8>, CipherFailure> {
    let mut data = std::mem::take(&mut state.buffer);
    let block = state.kind.block_len();
    let partial = data.len() % block;
    if state.encrypt && state.auto_padding {
        let pad = block - partial;
        data.resize(data.len() + pad, pad as u8);
    } else if partial != 0 || (state.auto_padding && data.is_empty()) {
        // Padded decryption also needs one whole block to take the padding from.
        return Err(CipherFailure::WrongLength);
    }
    block_crypt(
        state.kind,
        &state.key,
        &mut state.iv,
        state.encrypt,
        &mut data,
    )
    .ok_or(CipherFailure::Failed)?;
    if !state.encrypt && state.auto_padding {
        let len = unpadded_len(&data, block).ok_or(CipherFailure::Failed)?;
        data.truncate(len);
    }
    Ok(data)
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
            "getAuthTag" if !g.finished || !g.encrypt || g.auth_tag.is_none() => {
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
            let output = output.unwrap_or_else(|failure| {
                restate_external_bytes(state, this_root);
                perry_runtime::exception::throw_core(cipher_failure_error(failure.code()))
            });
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
        // to the data of the calls before it; in CCM it replaces them, as in
        // OpenSSL, and needs the length of the message.
        "setAAD" => {
            // After-update / after-final rejection handled in the pre-lock
            // guard above.
            let aad = args.first().copied().unwrap_or_else(nanbox_undefined);
            check_bytes_argument(aad, "aadbuf");
            if state.kind.mode == Mode::Ccm {
                let Some(&length) = args.get(1) else {
                    perry_runtime::fs::validate::throw_type_error_with_code(
                        "options.plaintextLength required for CCM mode with AAD",
                        "ERR_MISSING_ARGS",
                    )
                };
                if length as usize > ccm_max_message(state.iv.len()) {
                    perry_runtime::exception::throw_core(cipher_failure_error(
                        CipherFailure::MESSAGE_LENGTH_CODE,
                    ));
                }
                state.plaintext_len = Some(length as usize);
                state.aad.clear();
            }
            state.aad.extend_from_slice(&argument_bytes(aad));
            this_root.get_nanbox_f64()
        }
        // `.setAutoPadding([autoPadding])` — PKCS#7 padding for CBC/ECB is on
        // until this call; without an argument it goes off, as in Node.
        "setAutoPadding" => {
            // After-final rejection handled in the pre-lock guard above.
            state.auto_padding = args.first().copied().is_some_and(js_truthy);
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
#[path = "cipher_error_tests.rs"]
mod cipher_error_tests;

#[cfg(test)]
mod stream_step_tests {
    use super::*;
    use perry_runtime::native_payload::{StepIn, StepOut, StepStatus, StreamOp};

    fn named(name: &str) -> CipherKind {
        cipher_by_name(name).unwrap()
    }

    fn gcm_state(encrypt: bool) -> CipherState {
        CipherState {
            kind: named("aes-256-gcm"),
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
            message_done: false,
            ccm_failed: false,
            plaintext_len: None,
            offset: 0,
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
        let (_, _, plain) = step(&mut good, StreamOp::WRITE, &ct);
        assert_eq!(plain, b"hello");
        let (status, _, plain) = step(&mut good, StreamOp::FINAL, &[]);
        assert_eq!((status, plain.as_slice()), (StepStatus::ENDED, &[][..]));
    }

    #[test]
    fn cbc_decrypt_of_a_partial_block_is_a_length_error_not_bad_decrypt() {
        let cbc = |encrypt| CipherState {
            kind: named("aes-128-cbc"),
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

    #[test]
    fn an_empty_update_after_a_ccm_message_keeps_a_tag_that_opens_it() {
        let ccm = |encrypt| CipherState {
            kind: named("aes-128-ccm"),
            key: vec![1; 16].into(),
            ..gcm_state(encrypt)
        };
        let mut enc = ccm(true);
        let text = update_output(&mut enc, b"hello").unwrap();
        assert!(update_output(&mut enc, &[]).unwrap().is_empty());
        final_output(&mut enc).unwrap();

        let mut dec = ccm(false);
        dec.auth_tag = enc.auth_tag;
        assert_eq!(update_output(&mut dec, &text).unwrap(), b"hello");
        assert!(final_output(&mut dec).is_ok());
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
            (named("aes-128-gcm"), 16, vec![7; 12]),
            (named("aes-256-gcm"), 32, vec![7; 12]),
            (named("aes-192-gcm"), 24, vec![7; 20]),
            (named("chacha20-poly1305"), 32, vec![7; 12]),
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
        for kind in [named("aes-128-cbc"), named("aes-256-ecb")] {
            let block_state = |encrypt| CipherState {
                kind,
                key: vec![5; kind.key_len].into(),
                iv: vec![9; kind.iv_len],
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
