use super::*;

/// Create HMAC-SHA256
/// crypto.createHmac('sha256', key).update(data).digest('hex') -> string
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_hmac_sha256(
    key_ptr: *const StringHeader,
    data_ptr: *const StringHeader,
) -> *mut StringHeader {
    use hmac::{Hmac, KeyInit, Mac};
    use sha2::Sha256;

    type HmacSha256 = Hmac<Sha256>;

    let key = match string_from_header(key_ptr) {
        Some(k) => Zeroizing::new(k),
        None => return std::ptr::null_mut(),
    };

    let data = match string_from_header(data_ptr) {
        Some(d) => d,
        None => return std::ptr::null_mut(),
    };

    let mut mac = match HmacSha256::new_from_slice(&key) {
        Ok(m) => m,
        Err(_) => return std::ptr::null_mut(),
    };

    mac.update(&data);
    let result = mac.finalize();
    let hex_str = perry_hex::encode(result.into_bytes());

    js_string_from_bytes(hex_str.as_ptr(), hex_str.len() as u32)
}

/// HMAC-SHA-256 over arbitrary bytes, returning a Buffer. Used by
/// `.digest()` (no arg) for SCRAM-SHA-256 key derivation.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_hmac_sha256_bytes(
    key_ptr: i64,
    data_ptr: i64,
) -> *mut perry_runtime::buffer::BufferHeader {
    use hmac::{Hmac, KeyInit, Mac};
    type HmacSha256 = Hmac<Sha256>;

    let key = secret_bytes_from_ptr(key_ptr);
    let data = utf8_bytes_from_ptr(data_ptr);
    let mut mac = match HmacSha256::new_from_slice(&key) {
        Ok(m) => m,
        Err(_) => return alloc_buffer_from_slice(&[]),
    };
    mac.update(&data);
    let digest = mac.finalize().into_bytes();
    alloc_buffer_from_slice(&digest)
}

/// crypto.sign("RSA-SHA256", data, privateKeyPem) -> Buffer.
///
/// Covers Node's one-shot RSASSA-PKCS1-v1_5 SHA-256 signing path for PEM RSA
/// private keys, a large asymmetric-crypto area exercised by Node/Bun parity
/// suites and many real packages.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_sign_rsa_sha256(
    algorithm: f64,
    data: f64,
    key_val: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    sign_one_shot(algorithm, data, key_val).unwrap_or_else(|refusal| refusal.throw())
}

/// The digest names OpenSSL resolves, in lower case: node's `getHashes()`, the
/// legacy ones it does not list and their OIDs. Perry implements only some.
const OPENSSL_DIGEST_NAMES: &str = "\
    rsa-md5 rsa-ripemd160 rsa-sha1 rsa-sha1-2 rsa-sha224 rsa-sha256 rsa-sha3-224 rsa-sha3-256 \
    rsa-sha3-384 rsa-sha3-512 rsa-sha384 rsa-sha512 rsa-sha512/224 rsa-sha512/256 rsa-sm3 \
    blake2b-512 blake2b512 blake2s-256 blake2s256 id-rsassa-pkcs1-v1_5-with-sha3-224 \
    id-rsassa-pkcs1-v1_5-with-sha3-256 id-rsassa-pkcs1-v1_5-with-sha3-384 \
    id-rsassa-pkcs1-v1_5-with-sha3-512 keccak-224 keccak-256 keccak-384 keccak-512 \
    keccak-kmac-128 keccak-kmac-256 keccak-kmac128 keccak-kmac256 md5 md5-sha1 \
    md5withrsaencryption ripemd ripemd-160 ripemd160 ripemd160withrsa rmd160 sha-1 sha-224 \
    sha-256 sha-256/192 sha-384 sha-512 sha-512/224 sha-512/256 sha1 sha1withrsaencryption \
    sha2-224 sha2-256 sha2-256/192 sha2-384 sha2-512 sha2-512/224 sha2-512/256 sha224 \
    sha224withrsaencryption sha256 sha256-192 sha256withrsaencryption sha3-224 sha3-256 \
    sha3-384 sha3-512 sha384 sha384withrsaencryption sha512 sha512-224 \
    sha512-224withrsaencryption sha512-256 sha512-256withrsaencryption sha512withrsaencryption \
    shake-128 shake-256 shake128 shake256 sm3 sm3withrsaencryption ssl3-md5 ssl3-sha1 md4 mdc2 \
    whirlpool dss1 \
    2.16.840.1.101.3.4.2.1 2.16.840.1.101.3.4.2.2 2.16.840.1.101.3.4.2.3 2.16.840.1.101.3.4.2.4 \
    2.16.840.1.101.3.4.2.5 2.16.840.1.101.3.4.2.6 2.16.840.1.101.3.4.2.7 2.16.840.1.101.3.4.2.8 \
    2.16.840.1.101.3.4.2.9 2.16.840.1.101.3.4.2.10 2.16.840.1.101.3.4.2.11 \
    2.16.840.1.101.3.4.2.12 2.16.840.1.101.3.4.3.13 2.16.840.1.101.3.4.3.14 \
    2.16.840.1.101.3.4.3.15 2.16.840.1.101.3.4.3.16 1.2.840.113549.1.1.5 1.2.840.113549.1.1.11 \
    1.2.840.113549.1.1.12 1.2.840.113549.1.1.13 1.2.840.113549.1.1.14 1.2.840.113549.1.1.15 \
    1.2.840.113549.1.1.16 1.2.840.113549.2.4 1.2.840.113549.2.5 1.3.14.3.2.26 1.3.36.3.2.1 \
    1.3.36.3.3.1.2 1.2.156.10197.1.401 1.2.156.10197.1.504 1.3.6.1.4.1.1722.12.2.1.16 \
    1.3.6.1.4.1.1722.12.2.2.8 1.0.10118.3.0.55 2.5.8.3.101";

/// Rejects the `algorithm` of a one-shot `sign` / `verify` that is not a
/// string, `null` or `undefined`, as node does.
unsafe fn check_algorithm(algorithm: f64) {
    let value = JSValue::from_bits(algorithm.to_bits());
    if !value.is_undefined() && !value.is_null() {
        perry_runtime::validators::validate_string(algorithm, "algorithm");
    }
}

/// Why a one-shot call failed once it owned bytes. A throw skips destructors,
/// so the exported function throws it, after they have dropped.
enum OneShotError {
    InvalidDigest(String),
    Refused(KeyRefusal),
    ContextTooLong,
}

impl OneShotError {
    unsafe fn throw(&self) -> ! {
        match self {
            Self::InvalidDigest(name) => perry_runtime::fs::validate::throw_type_error_with_code(
                &format!("Invalid digest: {name}"),
                "ERR_CRYPTO_INVALID_DIGEST",
            ),
            Self::Refused(refusal) => throw_key_refusal(*refusal),
            Self::ContextTooLong => {
                let message = "context string must be at most 255 bytes";
                let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
                perry_runtime::exception::throw_core(perry_runtime::error::CoreError::range_error(
                    message,
                ))
            }
        }
    }

    /// The callback form's error. What OpenSSL refuses reaches the callback; an
    /// argument error is thrown before any job is queued.
    unsafe fn callback_error(&self) -> f64 {
        let Self::Refused((message, code)) = self else {
            self.throw()
        };
        perry_runtime::error::js_error_value_with_code(
            message.as_ptr(),
            message.len(),
            code.as_ptr(),
            code.len(),
            0,
        )
    }
}

/// The digest a one-shot call names. An RSA or EC key signs a digest, SHA-256
/// by default; any other signs the message itself and takes none.
struct NamedDigest(Option<Vec<u8>>);

impl NamedDigest {
    /// Refuses a name that OpenSSL, which reads it up to its first NUL, does
    /// not resolve.
    fn new(name: Option<Vec<u8>>) -> Result<Self, OneShotError> {
        let digest = Self(name);
        let known = digest.0.as_ref().is_none_or(|name| {
            let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
            let lower = name[..end].to_ascii_lowercase();
            OPENSSL_DIGEST_NAMES
                .split(' ')
                .any(|known| known.as_bytes() == lower)
        });
        if known {
            Ok(digest)
        } else {
            Err(digest.invalid())
        }
    }

    fn invalid(&self) -> OneShotError {
        let name = self.0.as_deref().unwrap_or_default();
        OneShotError::InvalidDigest(String::from_utf8_lossy(name).into_owned())
    }

    /// For an RSA or EC key. A digest Perry does not implement is refused.
    fn prehash(&self) -> Result<RsaDigestKind, OneShotError> {
        match &self.0 {
            None => Ok(RsaDigestKind::Sha256),
            Some(name) => normalize_sign_algorithm(name).ok_or_else(|| self.invalid()),
        }
    }

    /// For a key that signs the message itself.
    fn none(&self) -> Result<(), OneShotError> {
        match self.0 {
            None => Ok(()),
            Some(_) => Err(OneShotError::Refused((
                "error:1C80007A:Provider routines::invalid digest",
                "ERR_OSSL_INVALID_DIGEST",
            ))),
        }
    }
}

/// The checked bytes of [`ml_dsa_context`].
unsafe fn context_bytes(context: f64) -> Result<Vec<u8>, OneShotError> {
    let context = argument_bytes(context);
    if context.len() > 255 {
        return Err(OneShotError::ContextTooLong);
    }
    Ok(context)
}

unsafe fn sign_one_shot(
    algorithm: f64,
    data: f64,
    key_val: f64,
) -> Result<*mut perry_runtime::buffer::BufferHeader, OneShotError> {
    check_algorithm(algorithm);
    check_bytes_argument(data, "data");
    check_sign_key(key_val);
    // Reading a key option can run a getter, which can collect or throw, so
    // nothing is copied before the key is read.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let [algorithm, data, key] = [algorithm, data, key_val].map(|v| scope.root_nanbox_f64(v));
    let options = KeyOptions::read(&key);
    let context = scope.root_nanbox_f64(ml_dsa_context(&key));
    let key = PrivateKeyMaterial::from_argument(key.get_nanbox_f64(), KeyArg::PRIVATE);
    let digest = NamedDigest::new(js_string_bytes(algorithm.get_nanbox_f64().to_bits()))?;
    if !key.signs() {
        return Err(OneShotError::Refused(NOT_FOR_THIS_KEY));
    }
    let data = argument_bytes(data.get_nanbox_f64());
    let signature = match key {
        PrivateKeyMaterial::Ed25519(key) => {
            use ed25519_dalek::Signer as _;
            digest.none()?;
            key.sign(&data).to_bytes().to_vec()
        }
        PrivateKeyMaterial::Pq(algorithm, der) => {
            digest.none()?;
            let context = context_bytes(context.get_nanbox_f64())?;
            pq_sign(algorithm, &der, &data, &context)
                .ok_or(OneShotError::Refused(UNSUPPORTED_OPERATION))?
        }
        key => key
            .sign_digest(digest.prehash()?, &data, &options)
            .map_err(OneShotError::Refused)?,
    };
    Ok(alloc_buffer_from_slice(&signature))
}

/// The `context` of a one-shot call's `{ key, context }` key argument: bytes,
/// or `undefined`. Only an ML-DSA key uses it, as its FIPS 204 context string.
unsafe fn ml_dsa_context(key: &perry_runtime::gc::RuntimeHandle) -> f64 {
    let context = object_field_value(key.get_nanbox_f64().to_bits(), b"context");
    let value = f64::from_bits(context.bits());
    if !context.is_undefined() && (context.is_any_string() || !is_byte_source(value)) {
        perry_runtime::validators::throw_invalid_arg_type(
            "options.context",
            "an instance of Buffer, TypedArray, or DataView",
            value,
        );
    }
    value
}

/// `crypto.sign(algorithm, data, key, callback)` callback form.
///
/// Perry signs synchronously but, like Node's `SIGNREQUEST` job, delivers
/// `(err, signature)` on a later turn and returns `undefined` — code after the
/// call runs before the callback.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_sign_async(
    algorithm: f64,
    data: f64,
    key_val: f64,
    callback_bits: f64,
) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let (err, value) = match sign_one_shot(algorithm, data, key_val) {
        Ok(buf) if buf.is_null() => (f64::from_bits(JSValue::null().bits()), undefined),
        Ok(buf) => (
            f64::from_bits(JSValue::null().bits()),
            f64::from_bits(JSValue::pointer(buf as *const u8).bits()),
        ),
        Err(refusal) => (refusal.callback_error(), undefined),
    };
    schedule_node_style_callback2(callback_bits, err, value, "SIGNREQUEST");
    f64::from_bits(JSValue::undefined().bits())
}

/// crypto.verify("RSA-SHA256", data, publicOrPrivateKeyPem, signature) -> boolean.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_verify_rsa_sha256(
    algorithm: f64,
    data: f64,
    key_val: f64,
    signature: f64,
) -> f64 {
    verify_one_shot(algorithm, data, key_val, signature).unwrap_or_else(|refusal| refusal.throw())
}

unsafe fn verify_one_shot(
    algorithm: f64,
    data: f64,
    key_val: f64,
    signature: f64,
) -> Result<f64, OneShotError> {
    check_algorithm(algorithm);
    check_bytes_argument(data, "data");
    // As in `sign_one_shot`: nothing is copied before the key is read.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let [algorithm, data, key, signature] =
        [algorithm, data, key_val, signature].map(|v| scope.root_nanbox_f64(v));
    let options = KeyOptions::read(&key);
    let context = scope.root_nanbox_f64(ml_dsa_context(&key));
    check_bytes_argument(signature.get_nanbox_f64(), "signature");
    let key = PublicKeyMaterial::from_argument(key.get_nanbox_f64(), KeyArg::PUBLIC);
    let digest = NamedDigest::new(js_string_bytes(algorithm.get_nanbox_f64().to_bits()))?;
    if !key.verifies() {
        return Err(OneShotError::Refused(NOT_FOR_THIS_KEY));
    }
    let data = argument_bytes(data.get_nanbox_f64());
    let signature = argument_bytes(signature.get_nanbox_f64());
    let valid = match key {
        PublicKeyMaterial::Ed25519(key) => {
            use ed25519_dalek::Verifier as _;
            digest.none()?;
            ed25519_dalek::Signature::try_from(signature.as_slice())
                .is_ok_and(|signature| key.verify(&data, &signature).is_ok())
        }
        PublicKeyMaterial::Pq(algorithm, der) => {
            digest.none()?;
            let context = context_bytes(context.get_nanbox_f64())?;
            pq_verify(algorithm, &der, &data, &context, &signature)
        }
        key => key
            .verify_digest(digest.prehash()?, &data, &signature, &options)
            .map_err(OneShotError::Refused)?,
    };
    Ok(js_bool(valid))
}

/// `crypto.verify(algorithm, data, key, signature, callback)` callback form,
/// delivered on a later turn like `crypto.sign`'s.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_verify_async(
    algorithm: f64,
    data: f64,
    key_val: f64,
    signature: f64,
    callback_bits: f64,
) -> f64 {
    let (err, ok) = match verify_one_shot(algorithm, data, key_val, signature) {
        Ok(ok) => (f64::from_bits(JSValue::null().bits()), ok),
        Err(refusal) => (
            refusal.callback_error(),
            f64::from_bits(JSValue::undefined().bits()),
        ),
    };
    schedule_node_style_callback2(callback_bits, err, ok, "VERIFYREQUEST");
    f64::from_bits(JSValue::undefined().bits())
}

/// The key text of an RSA transform and the bytes of its `buffer`. As in Node,
/// both types are checked before the key is parsed.
unsafe fn rsa_arguments(
    key: f64,
    buffer: f64,
    arg: KeyArg,
    private: bool,
) -> (Zeroizing<String>, Zeroizing<Vec<u8>>) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let buffer = scope.root_nanbox_f64(buffer);
    let pem = key_input_pem_after(key, arg, private, || {
        check_bytes_argument(buffer.get_nanbox_f64(), "buffer");
    });
    (pem, Zeroizing::new(argument_bytes(buffer.get_nanbox_f64())))
}

unsafe fn rsa_public_arguments(
    key: f64,
    buffer: f64,
) -> Result<(RsaPublicKey, Zeroizing<Vec<u8>>), KeyRefusal> {
    let (pem, buffer) = rsa_arguments(key, buffer, KeyArg::PUBLIC, false);
    match public_pem_from_text(&pem).and_then(|pem| PublicKeyMaterial::parse(&pem)) {
        Some(PublicKeyMaterial::Rsa(key)) => Ok((key, buffer)),
        Some(_) => Err(NOT_FOR_THIS_KEY),
        None => Err(key_refusal(&pem)),
    }
}

unsafe fn rsa_private_arguments(
    key: f64,
    buffer: f64,
) -> Result<(RsaPrivateKey, Zeroizing<Vec<u8>>), KeyRefusal> {
    let arg = KeyArg::PRIVATE.named("privateKey");
    let (pem, buffer) = rsa_arguments(key, buffer, arg, true);
    let pem = private_pem_or_surrogate(pem);
    match PrivateKeyMaterial::parse(&pem) {
        Some(PrivateKeyMaterial::Rsa(key)) => Ok((key, buffer)),
        Some(_) => Err(NOT_FOR_THIS_KEY),
        None => Err(key_refusal(&pem)),
    }
}

/// The result of an RSA transform. The key has dropped before this throws.
unsafe fn transform_result(
    result: Result<Vec<u8>, KeyRefusal>,
) -> *mut perry_runtime::buffer::BufferHeader {
    match result {
        Ok(bytes) => alloc_buffer_from_slice(&Zeroizing::new(bytes)),
        Err(refusal) => throw_key_refusal(refusal),
    }
}

/// `crypto.publicEncrypt(key, buffer)`, with node's default padding:
/// RSA_PKCS1_OAEP_PADDING with SHA-1.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_public_encrypt(
    key: f64,
    buffer: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    transform_result(rsa_public_arguments(key, buffer).and_then(|(key, buffer)| {
        key.encrypt(&mut rand::rngs::SysRng, Oaep::<Sha1>::new(), &buffer)
            .map_err(|_| TOO_LARGE_FOR_KEY)
    }))
}

/// `crypto.privateDecrypt(key, buffer)`, with `publicEncrypt`'s padding.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_private_decrypt(
    key: f64,
    buffer: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    transform_result(
        rsa_private_arguments(key, buffer).and_then(|(key, buffer)| {
            key.decrypt_blinded(&mut rand::rngs::SysRng, Oaep::<Sha1>::new(), &buffer)
                .map_err(|_| {
                    (
                        "error:02000079:rsa routines::oaep decoding error",
                        "ERR_OSSL_RSA_OAEP_DECODING_ERROR",
                    )
                })
        }),
    )
}

/// `crypto.privateEncrypt(key, buffer)`: node's default RSA_PKCS1_PADDING is the
/// type-1 block of an unprefixed RSA signature.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_private_encrypt(
    key: f64,
    buffer: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    transform_result(
        rsa_private_arguments(key, buffer).and_then(|(key, buffer)| {
            key.sign(Pkcs1v15Sign::new_unprefixed(), &buffer)
                .map_err(|_| TOO_LARGE_FOR_KEY)
        }),
    )
}

/// `crypto.publicDecrypt(key, buffer)`, the inverse of `privateEncrypt`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_public_decrypt(
    key: f64,
    buffer: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    transform_result(rsa_public_arguments(key, buffer).and_then(|(key, buffer)| {
        rsa_public_unpad_pkcs1_type1(&key, &buffer).ok_or((
            "error:0200006A:rsa routines::block type is not 01",
            "ERR_OSSL_RSA_BLOCK_TYPE_IS_NOT_01",
        ))
    }))
}

/// crypto.createPublicKey(key) minimal PEM-KeyObject surrogate.
///
/// Perry's native crypto paths accept PEM strings directly. This helper
/// converts a public or private RSA PEM into the matching public PEM, so
/// `createPublicKey(createPrivateKey(pem))` can be used as input to
/// sign/verify/encrypt parity tests.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_public_key(
    key_ptr: i64,
) -> *mut perry_runtime::StringHeader {
    let key_bytes = bytes_from_ptr(key_ptr);
    let pem = match String::from_utf8(key_bytes) {
        Ok(pem) => pem,
        Err(_) => return std::ptr::null_mut(),
    };
    if let Some(public_key) = parse_ec_public_key_pem(&pem) {
        if let Some(public_pem) = public_key.to_public_key_pem() {
            return js_string_from_bytes(public_pem.as_ptr(), public_pem.len() as u32);
        }
    }
    let public_key = match parse_rsa_public_key_pem(&pem) {
        Some(key) => key,
        None => return std::ptr::null_mut(),
    };
    let public_pem = match rsa_public_key_to_pem(&public_key) {
        Some(pem) => pem,
        None => return std::ptr::null_mut(),
    };
    js_string_from_bytes(public_pem.as_ptr(), public_pem.len() as u32)
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_create_private_key_value(
    key_bits: f64,
) -> *mut StringHeader {
    let pem = crypto_key_input_to_private_pem(key_bits, KeyArg::CREATE_PRIVATE);
    let pem = match curve25519_surrogate_from_pem(&pem) {
        Some((surrogate, true)) => Zeroizing::new(surrogate),
        _ => pem,
    };
    let asym_type = classify_private_key_surrogate(&pem);
    // One text per key, whatever encoding it came in: `equals` compares it.
    let pem = asym_type
        .filter(|&asym_type| asym_type == 1 || is_ec_asym_type(asym_type))
        .and_then(|asym_type| key_pem(&pem, KeyKind::Private, asym_type, "pkcs8"))
        .map_or(pem, Zeroizing::new);
    // Node validates key material: `createPrivateKey("not a pem")` THROWS, it
    // does NOT produce a key with `type === undefined`. jsonwebtoken's sign()
    // relies on this — it `try { createPrivateKey(secret) } catch { createSecretKey(...) }`,
    // so a string HMAC secret must make createPrivateKey throw to reach the
    // createSecretKey fallback. So must a PEM header around no key. A key of a
    // type Perry cannot use is still a private key.
    let (pem, asym_type) = match asym_type {
        Some(asym_type) => (pem, asym_type),
        None => match unsupported_private_key(&pem) {
            Some(key) => (key, ASYM_UNSUPPORTED),
            None => {
                // The text may be a secret of another kind.
                drop(pem);
                throw_key_refusal(UNSUPPORTED_KEY)
            }
        },
    };
    let ptr = js_string_from_bytes(pem.as_ptr(), pem.len() as u32);
    mark_keyobject_string(ptr, KeyKind::Private, asym_type);
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_create_public_key_value(
    key_bits: f64,
) -> *mut StringHeader {
    let pem = crypto_key_input_to_public_pem(key_bits, KeyArg::PUBLIC);
    let asym_type = classify_public_key_surrogate(&pem);
    // Mirror `createPrivateKey`: Node throws on non-key material rather than
    // producing a `type === undefined` key. jsonwebtoken's verify() does
    // `try { createPublicKey(secret) } catch { createSecretKey(...) }`, so a
    // string HMAC secret must make createPublicKey throw to reach the
    // createSecretKey fallback (otherwise verify picks PUB_KEY_ALGS and rejects
    // an HS256 token with "invalid algorithm"). Accept only classifiable public
    // keys or PEM-headed input; reject everything else.
    if asym_type.is_none() && !pem.contains("PUBLIC KEY") && !pem.contains("PRIVATE KEY") {
        throw_key_refusal(UNSUPPORTED_KEY);
    }
    let ptr = js_string_from_bytes(pem.as_ptr(), pem.len() as u32);
    if let Some(asym_type) = asym_type {
        mark_keyobject_string(ptr, KeyKind::Public, asym_type);
    }
    ptr
}

/// `crypto.generateKeyPairSync("rsa", options)`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_key_pair_sync_rsa(
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_key_pair("rsa", options_bits).unwrap_or_else(|error| error.throw())
}

/// `crypto.generateKeyPairSync("ec", options)`, for any curve.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_key_pair_sync_ec_p256(
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_key_pair("ec", options_bits).unwrap_or_else(|error| error.throw())
}

/// `crypto.generateKeyPairSync("ed25519", options)`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_key_pair_sync_ed25519(
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_key_pair("ed25519", options_bits).unwrap_or_else(|error| error.throw())
}

/// `crypto.generateKeyPairSync("x25519", options)`.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_key_pair_sync_x25519(
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_key_pair("x25519", options_bits).unwrap_or_else(|error| error.throw())
}

/// `crypto.generateKeyPairSync(type, options)` for any other `type`, and for
/// one only known at run time.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_generate_key_pair_sync_named(
    alg_ptr: i64,
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_named_key_pair(alg_ptr, options_bits).unwrap_or_else(|error| error.throw())
}

pub(super) unsafe fn generate_named_key_pair(
    alg_ptr: i64,
    options_bits: f64,
) -> Result<*mut ObjectHeader, RsaKeygenError> {
    let name = String::from_utf8(name_argument(alg_ptr, "type")).unwrap_or_default();
    generate_key_pair(&name, options_bits)
}

/// `{ publicKey, privateKey }`, each a KeyObject or the encoding `options` asks
/// for. Invalid options throw, before any key exists. A failed RSA generation
/// returns, for the callback form to deliver.
unsafe fn generate_key_pair(
    key_type: &str,
    options: f64,
) -> Result<*mut ObjectHeader, RsaKeygenError> {
    let pq = PqAlgorithm::from_node_name(key_type);
    if pq.is_none() && !matches!(key_type, "rsa" | "rsa-pss" | "ec" | "ed25519" | "x25519") {
        let received = super::mac::inspected(string_value(key_type.as_bytes()));
        perry_runtime::validators::throw_invalid_arg_value(
            "type",
            "must be a supported key type",
            &received,
        );
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    if !JSValue::from_bits(options.get_nanbox_f64().to_bits()).is_undefined() {
        perry_runtime::validators::validate_object(options.get_nanbox_f64(), "options");
    }
    let public_encoding = keygen_encoding(options.get_nanbox_f64(), KeyKind::Public, key_type);
    let private_encoding = keygen_encoding(options.get_nanbox_f64(), KeyKind::Private, key_type);
    let (public, private, asym_type) = match key_type {
        "ec" => {
            let key = EcSigningKey::generate(keygen_named_curve(options.get_nanbox_f64()));
            (
                key.public_key().to_public_key_pem(),
                key.to_private_key_pem(),
                key.asym_type(),
            )
        }
        "ed25519" => {
            let mut seed = Zeroizing::new([0u8; 32]);
            rand::rng().fill_bytes(&mut *seed);
            let key = ed25519_dalek::SigningKey::from_bytes(&seed);
            let public = ed25519_public_surrogate(&key.verifying_key());
            (Some(public), Some(ed25519_private_surrogate(&key)), 3)
        }
        "x25519" => {
            let mut seed = Zeroizing::new([0u8; 32]);
            rand::rng().fill_bytes(&mut *seed);
            let key = x25519_dalek::StaticSecret::from(*seed);
            let public = x25519_dalek::PublicKey::from(&key);
            (
                Some(x25519_public_surrogate(&public.to_bytes())),
                Some(x25519_private_surrogate(&key.to_bytes())),
                4,
            )
        }
        _ => match pq {
            Some(algorithm) => {
                let (private, public) = algorithm.generate_pem_pair().unzip();
                (
                    public,
                    private.map(|pem| pem.to_string()),
                    algorithm.asym_type(),
                )
            }
            None => {
                let (bits, exponent) = rsa_keygen_options(options.get_nanbox_f64());
                let key = generate_rsa_key(bits, exponent)?;
                let public = rsa_public_key_to_pem(&RsaPublicKey::from(&key));
                let private = rsa::pkcs8::EncodePrivateKey::to_pkcs8_pem(&key, Default::default());
                (public, private.ok().map(|pem| pem.to_string()), 1)
            }
        },
    };
    let (Some(public), Some(private)) = (public, private.map(Zeroizing::new)) else {
        return Ok(std::ptr::null_mut());
    };
    let pair = scope.root_raw_mut_ptr(js_object_alloc(0, 2));
    for (name, text, kind, encoding) in [
        (&b"publicKey"[..], &public, KeyKind::Public, public_encoding),
        (b"privateKey", &*private, KeyKind::Private, private_encoding),
    ] {
        let key = match encoding {
            Some(encoding) => encoding.encode(text, kind, asym_type),
            None => {
                let key = js_string_from_bytes(text.as_ptr(), text.len() as u32);
                mark_keyobject_string(key, kind, asym_type);
                nanbox_str(key)
            }
        };
        set_object_value_field(pair.get_raw_mut_ptr(), name, key);
    }
    Ok(pair.get_raw_mut_ptr())
}

unsafe fn nanbox_buffer_from_slice(bytes: &[u8]) -> f64 {
    let buf = alloc_buffer_from_slice(bytes);
    if buf.is_null() {
        f64::from_bits(JSValue::undefined().bits())
    } else {
        f64::from_bits(JSValue::pointer(buf as *const u8).bits())
    }
}

/// RFC 9180 §4.1 `ExtractAndExpand` for DHKEM(X25519, HKDF-SHA256): the
/// shared secret node's `encapsulate` / `decapsulate` return, derived from the
/// raw X25519 output `dh`, the ephemeral public key `enc` and the recipient's
/// public key.
fn x25519_dhkem_shared_secret(dh: &[u8; 32], enc: &[u8; 32], recipient: &[u8; 32]) -> [u8; 32] {
    const SUITE_ID: &[u8] = b"KEM\x00\x20";
    let labeled_ikm = [b"HPKE-v1".as_slice(), SUITE_ID, b"eae_prk", dh].concat();
    let labeled_info = [
        32u16.to_be_bytes().as_slice(),
        b"HPKE-v1",
        SUITE_ID,
        b"shared_secret",
        enc,
        recipient,
    ]
    .concat();
    let mut shared = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&[]), &labeled_ikm)
        .expand(&labeled_info, &mut shared)
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    shared
}

/// Why a KEM call failed.
enum KemError {
    /// The argument holds no key that Perry can use: thrown by both forms.
    NoKey(KeyRefusal),
    /// node's `ERR_CRYPTO_OPERATION_FAILED`: thrown by the synchronous form and
    /// passed to the callback by the asynchronous one.
    Failed,
}

fn throw_kem_error(error: KemError, operation: &str) -> ! {
    match error {
        KemError::NoKey(refusal) => throw_key_refusal(refusal),
        KemError::Failed => perry_runtime::fs::validate::throw_error_with_code(
            &format!("{operation} failed"),
            "ERR_CRYPTO_OPERATION_FAILED",
        ),
    }
}

/// Delivers a KEM job's `(err, value)` on a later turn, as node's
/// `DERIVEBITSREQUEST` job does: the caller returns first, and an operation
/// failure reaches the callback instead of the caller.
unsafe fn schedule_kem_callback(
    callback_bits: f64,
    outcome: Result<f64, KemError>,
    operation: &str,
) {
    const CODE: &str = "ERR_CRYPTO_OPERATION_FAILED";
    let null = f64::from_bits(JSValue::null().bits());
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let (err, value) = match outcome {
        Ok(value) => (null, value),
        Err(error @ KemError::NoKey(_)) => throw_kem_error(error, operation),
        Err(KemError::Failed) => {
            let message = format!("{operation} failed");
            let error = perry_runtime::error::js_error_value_with_code(
                message.as_ptr(),
                message.len(),
                CODE.as_ptr(),
                CODE.len(),
                0,
            );
            (error, undefined)
        }
    };
    schedule_node_style_callback2(callback_bits, err, value, "DERIVEBITSREQUEST");
}

/// `crypto.encapsulate(publicKey)` for Perry's X25519 KeyObject surrogate.
///
/// Node returns `{ sharedKey, ciphertext }` where the ciphertext is the
/// ephemeral public key and `sharedKey` is the RFC 9180 DHKEM shared secret.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_encapsulate(key_val: f64) -> *mut ObjectHeader {
    encapsulate(key_val).unwrap_or_else(|error| throw_kem_error(error, "Encapsulation"))
}

unsafe fn encapsulate(key_val: f64) -> Result<*mut ObjectHeader, KemError> {
    let public_value = crypto_key_input_to_public_pem(key_val, KeyArg::PUBLIC);
    if let Some((algorithm, public_der)) = pq_public_key_from_pem(&public_value) {
        // ML-KEM.Encaps (FIPS 203). An ML-DSA key cannot encapsulate.
        let encapsulated = if algorithm.is_signature() {
            None
        } else {
            pq_encapsulate(algorithm, &public_der)
        };
        let (ciphertext, shared) = encapsulated.ok_or(KemError::Failed)?;
        return Ok(encapsulation_object(&shared, &ciphertext));
    }
    let public = parse_x25519_public_surrogate(&public_value).ok_or(KemError::Failed)?;
    let mut seed = [0u8; 32];
    rand::rng().fill_bytes(&mut seed);
    let private = x25519_dalek::StaticSecret::from(seed);
    let ephemeral_public = x25519_dalek::PublicKey::from(&private);
    let peer_public = x25519_dalek::PublicKey::from(public);
    let shared = private.diffie_hellman(&peer_public);
    if !shared.was_contributory() {
        return Err(KemError::Failed);
    }
    let shared =
        x25519_dhkem_shared_secret(shared.as_bytes(), ephemeral_public.as_bytes(), &public);

    Ok(encapsulation_object(&shared, ephemeral_public.as_bytes()))
}

unsafe fn encapsulation_object(shared: &[u8], ciphertext: &[u8]) -> *mut ObjectHeader {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 2));
    for (name, bytes) in [(&b"sharedKey"[..], shared), (b"ciphertext", ciphertext)] {
        // Allocates, so it runs before the object's address is read.
        let value = nanbox_buffer_from_slice(bytes);
        set_object_value_field(obj.get_raw_mut_ptr(), name, value);
    }
    obj.get_raw_mut_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_encapsulate_async(
    key_val: f64,
    callback_bits: f64,
) -> f64 {
    let outcome =
        encapsulate(key_val).map(|obj| f64::from_bits(JSValue::pointer(obj as *const u8).bits()));
    schedule_kem_callback(callback_bits, outcome, "Encapsulation");
    f64::from_bits(JSValue::undefined().bits())
}

/// `crypto.decapsulate(privateKey, ciphertext)` for X25519 ciphertexts.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_decapsulate(
    key_val: f64,
    ciphertext_val: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    decapsulate(key_val, ciphertext_val)
        .unwrap_or_else(|error| throw_kem_error(error, "Decapsulation"))
}

unsafe fn decapsulate(
    key_val: f64,
    ciphertext_val: f64,
) -> Result<*mut perry_runtime::buffer::BufferHeader, KemError> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let ciphertext = scope.root_nanbox_f64(ciphertext_val);
    let private_value = crypto_key_input_to_private_pem(key_val, KeyArg::PRIVATE);
    let ciphertext = ciphertext.get_nanbox_f64();
    if !is_byte_source(ciphertext) {
        drop(private_value);
        throw_not_bytes(ciphertext, "ciphertext");
    }
    let ciphertext = argument_bytes(ciphertext);
    let private = match PrivateKeyMaterial::parse(&private_value) {
        Some(PrivateKeyMaterial::X25519(private)) => private,
        Some(PrivateKeyMaterial::Pq(algorithm, der)) if !algorithm.is_signature() => {
            return pq_decapsulate(algorithm, &der, &ciphertext)
                .map(|shared| alloc_buffer_from_slice(&shared))
                .ok_or(KemError::Failed);
        }
        Some(_) => return Err(KemError::Failed),
        None => return Err(KemError::NoKey(key_refusal(&private_value))),
    };
    let ciphertext: [u8; 32] = ciphertext
        .as_slice()
        .try_into()
        .map_err(|_| KemError::Failed)?;
    let private = x25519_dalek::StaticSecret::from(*private);
    let recipient = x25519_dalek::PublicKey::from(&private);
    let secret = private.diffie_hellman(&x25519_dalek::PublicKey::from(ciphertext));
    if !secret.was_contributory() {
        return Err(KemError::Failed);
    }
    Ok(alloc_buffer_from_slice(&x25519_dhkem_shared_secret(
        secret.as_bytes(),
        &ciphertext,
        recipient.as_bytes(),
    )))
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_decapsulate_async(
    key_val: f64,
    ciphertext_val: f64,
    callback_bits: f64,
) -> f64 {
    let outcome = decapsulate(key_val, ciphertext_val)
        .map(|buf| f64::from_bits(JSValue::pointer(buf as *const u8).bits()));
    schedule_kem_callback(callback_bits, outcome, "Decapsulation");
    f64::from_bits(JSValue::undefined().bits())
}

#[cfg(test)]
#[path = "kem_tests.rs"]
mod kem_tests;

#[cfg(test)]
#[path = "keygen_encoding_tests.rs"]
mod keygen_encoding_tests;
