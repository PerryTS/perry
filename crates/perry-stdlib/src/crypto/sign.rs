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
    let data = bytes_from_ptr(data_ptr);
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
pub unsafe extern "C" fn js_crypto_sign_rsa_sha256(
    algorithm: f64,
    data_ptr: i64,
    key_val: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    sign_one_shot(algorithm, data_ptr, key_val).unwrap_or_else(|refusal| refusal.throw())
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

/// The `algorithm` of a one-shot `sign` / `verify`: `None` for `null` and
/// `undefined`; any other value that is not a string throws, as in node.
unsafe fn one_shot_algorithm(algorithm: f64) -> Option<Vec<u8>> {
    let value = JSValue::from_bits(algorithm.to_bits());
    if value.is_undefined() || value.is_null() {
        return None;
    }
    perry_runtime::validators::validate_string(algorithm, "algorithm");
    js_string_bytes(algorithm.to_bits())
}

/// node's refusal of a digest named with an Ed25519 key, which signs the
/// message itself: a digest OpenSSL knows fails as `invalid digest`, any other
/// name as `ERR_CRYPTO_INVALID_DIGEST`.
struct DigestRefusal {
    type_error: bool,
    code: &'static str,
    message: String,
}

impl DigestRefusal {
    /// `None` when no algorithm was given. OpenSSL reads a name up to its
    /// first NUL.
    fn for_ed25519(algorithm: Option<&[u8]>) -> Option<Self> {
        let name = algorithm?;
        let end = name.iter().position(|&b| b == 0).unwrap_or(name.len());
        let lower = name[..end].to_ascii_lowercase();
        let known = OPENSSL_DIGEST_NAMES
            .split(' ')
            .any(|known| known.as_bytes() == lower);
        Some(if known {
            Self {
                type_error: false,
                code: "ERR_OSSL_INVALID_DIGEST",
                message: "error:1C80007A:Provider routines::invalid digest".to_string(),
            }
        } else {
            Self {
                type_error: true,
                code: "ERR_CRYPTO_INVALID_DIGEST",
                message: format!("Invalid digest: {}", String::from_utf8_lossy(name)),
            }
        })
    }

    fn throw(&self) -> ! {
        if self.type_error {
            perry_runtime::fs::validate::throw_type_error_with_code(&self.message, self.code)
        } else {
            perry_runtime::fs::validate::throw_error_with_code(&self.message, self.code)
        }
    }

    /// The callback form's error: an unknown name is an argument error, thrown
    /// before any job is queued; OpenSSL's refusal reaches the callback.
    unsafe fn callback_error(&self) -> f64 {
        if self.type_error {
            self.throw();
        }
        perry_runtime::error::js_error_value_with_code(
            self.message.as_ptr(),
            self.message.len(),
            self.code.as_ptr(),
            self.code.len(),
            0,
        )
    }
}

unsafe fn sign_one_shot(
    algorithm: f64,
    data_ptr: i64,
    key_val: f64,
) -> Result<*mut perry_runtime::buffer::BufferHeader, DigestRefusal> {
    let alg = one_shot_algorithm(algorithm);
    let data = bytes_from_ptr(data_ptr);
    let key_bits = key_val.to_bits();
    let pem = match crypto_key_input_to_private_pem(key_bits) {
        Some(pem) => pem,
        None => return Ok(alloc_buffer_from_slice(&[])),
    };
    if let Some(signing_key) = parse_ed25519_private_surrogate(&pem) {
        use ed25519_dalek::Signer as _;
        if let Some(refusal) = DigestRefusal::for_ed25519(alg.as_deref()) {
            return Err(refusal);
        }
        let signature = signing_key.sign(&data);
        return Ok(alloc_buffer_from_slice(&signature.to_bytes()));
    }
    if let Some((algorithm, private_der)) = pq_private_key_from_pem(&pem) {
        // ML-DSA signs the message itself; `{ key, context }` carries the
        // FIPS 204 context string. An ML-KEM key cannot sign.
        let context = ml_dsa_context(key_bits);
        let signature = if algorithm.is_signature() {
            pq_sign(algorithm, &private_der, &data, &context)
        } else {
            None
        };
        return Ok(alloc_buffer_from_slice(&signature.unwrap_or_default()));
    }
    let alg = match normalize_sign_algorithm(&alg.unwrap_or_default()) {
        Some(alg) => alg,
        None => return Ok(alloc_buffer_from_slice(&[])),
    };
    if let Some(signing_key) = parse_ec_signing_key_pem(&pem) {
        let signature = signing_key
            .sign(alg, &data, key_input_uses_ieee_p1363(key_bits))
            .unwrap_or_default();
        return Ok(alloc_buffer_from_slice(&signature));
    }
    let private_key = match parse_rsa_private_key_pem(&pem) {
        Some(key) => key,
        None => return Ok(alloc_buffer_from_slice(&[])),
    };

    let signature = if key_input_uses_rsa_pss(key_bits) {
        let salt_len = key_input_pss_salt_len(key_bits, alg);
        sign_rsa_pss_data(alg, private_key, &data, salt_len)
    } else {
        sign_rsa_data(alg, private_key, &data)
    };
    Ok(alloc_buffer_from_slice(&signature))
}

/// The FIPS 204 context string of `crypto.sign` / `crypto.verify`'s
/// `{ key, context }` key argument (empty when absent). node rejects one
/// longer than 255 bytes with a RangeError.
unsafe fn ml_dsa_context(key_bits: u64) -> Vec<u8> {
    let context = object_field_bytes(key_bits, b"context").unwrap_or_default();
    if context.len() > 255 {
        let message = "context string must be at most 255 bytes";
        let message = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        perry_runtime::exception::throw_core(perry_runtime::error::CoreError::range_error(message));
    }
    context
}

/// `crypto.sign(algorithm, data, key, callback)` callback form.
///
/// Perry signs synchronously but, like Node's `SIGNREQUEST` job, delivers
/// `(err, signature)` on a later turn and returns `undefined` — code after the
/// call runs before the callback.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_sign_async(
    algorithm: f64,
    data_ptr: i64,
    key_val: f64,
    callback_bits: f64,
) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let (err, value) = match sign_one_shot(algorithm, data_ptr, key_val) {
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
pub unsafe extern "C" fn js_crypto_verify_rsa_sha256(
    algorithm: f64,
    data_ptr: i64,
    key_val: f64,
    sig_ptr: i64,
) -> f64 {
    verify_one_shot(algorithm, data_ptr, key_val, sig_ptr).unwrap_or_else(|refusal| refusal.throw())
}

unsafe fn verify_one_shot(
    algorithm: f64,
    data_ptr: i64,
    key_val: f64,
    sig_ptr: i64,
) -> Result<f64, DigestRefusal> {
    let alg = one_shot_algorithm(algorithm);
    let data = bytes_from_ptr(data_ptr);
    let key_bits = key_val.to_bits();
    let sig_bytes = bytes_from_ptr(sig_ptr);
    let pem = match crypto_key_input_to_public_pem(key_bits) {
        Some(pem) => pem,
        None => return Ok(js_bool(false)),
    };
    if let Some(verifying_key) = parse_ed25519_public_surrogate(&pem) {
        use ed25519_dalek::Verifier as _;
        if let Some(refusal) = DigestRefusal::for_ed25519(alg.as_deref()) {
            return Err(refusal);
        }
        let signature = match ed25519_dalek::Signature::try_from(sig_bytes.as_slice()) {
            Ok(sig) => sig,
            Err(_) => return Ok(js_bool(false)),
        };
        return Ok(js_bool(verifying_key.verify(&data, &signature).is_ok()));
    }
    if let Some((algorithm, public_der)) = pq_public_key_from_pem(&pem) {
        let context = ml_dsa_context(key_bits);
        return Ok(js_bool(
            algorithm.is_signature()
                && pq_verify(algorithm, &public_der, &data, &context, &sig_bytes),
        ));
    }
    let alg = match normalize_sign_algorithm(&alg.unwrap_or_default()) {
        Some(alg) => alg,
        None => return Ok(js_bool(false)),
    };
    if let Some(public_key) = parse_ec_public_key_pem(&pem) {
        let p1363 = key_input_uses_ieee_p1363(key_bits);
        return Ok(js_bool(public_key.verify(alg, &data, &sig_bytes, p1363)));
    }
    let public_key = match parse_rsa_public_key_pem(&pem) {
        Some(key) => key,
        None => return Ok(js_bool(false)),
    };
    if key_input_uses_rsa_pss(key_bits) {
        let signature = match RsaPssSignature::from_bytes_with_max_len(
            sig_bytes.as_slice(),
            RSA_MAX_SIGNATURE_LEN,
        ) {
            Ok(sig) => sig,
            Err(_) => return Ok(js_bool(false)),
        };
        let salt_len = key_input_pss_salt_len(key_bits, alg);
        return Ok(js_bool(verify_rsa_pss_data(
            alg, public_key, &data, &signature, salt_len,
        )));
    }
    let signature = match RsaPkcs1v15Signature::from_bytes_with_max_len(
        sig_bytes.as_slice(),
        RSA_MAX_SIGNATURE_LEN,
    ) {
        Ok(sig) => sig,
        Err(_) => return Ok(js_bool(false)),
    };

    let ok = verify_rsa_data(alg, public_key, &data, &signature);
    Ok(js_bool(ok))
}

/// `crypto.verify(algorithm, data, key, signature, callback)` callback form,
/// delivered on a later turn like `crypto.sign`'s.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_verify_async(
    algorithm: f64,
    data_ptr: i64,
    key_val: f64,
    sig_ptr: i64,
    callback_bits: f64,
) -> f64 {
    let (err, ok) = match verify_one_shot(algorithm, data_ptr, key_val, sig_ptr) {
        Ok(ok) => (f64::from_bits(JSValue::null().bits()), ok),
        Err(refusal) => (
            refusal.callback_error(),
            f64::from_bits(JSValue::undefined().bits()),
        ),
    };
    schedule_node_style_callback2(callback_bits, err, ok, "VERIFYREQUEST");
    f64::from_bits(JSValue::undefined().bits())
}

/// crypto.publicEncrypt(publicOrPrivateKeyPem, data) -> Buffer.
///
/// Matches Node's default RSA_PKCS1_OAEP_PADDING with SHA-1 for PEM keys.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_public_encrypt(
    key_ptr: i64,
    data_ptr: i64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let key_bytes = bytes_from_ptr(key_ptr);
    let pem = match String::from_utf8(key_bytes) {
        Ok(pem) => pem,
        Err(_) => return alloc_buffer_from_slice(&[]),
    };
    let public_key = match parse_rsa_public_key_pem(&pem) {
        Some(key) => key,
        None => return alloc_buffer_from_slice(&[]),
    };
    let data = bytes_from_ptr(data_ptr);
    let mut rng = rand::rngs::SysRng;
    match public_key.encrypt(&mut rng, Oaep::<Sha1>::new(), &data) {
        Ok(ciphertext) => alloc_buffer_from_slice(&ciphertext),
        Err(_) => alloc_buffer_from_slice(&[]),
    }
}

/// crypto.privateDecrypt(privateKeyPem, ciphertext) -> Buffer.
///
/// Matches Node's default RSA_PKCS1_OAEP_PADDING with SHA-1 for PEM keys.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_private_decrypt(
    key_ptr: i64,
    data_ptr: i64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let key_bytes = bytes_from_ptr(key_ptr);
    let pem = match String::from_utf8(key_bytes) {
        Ok(pem) => pem,
        Err(_) => return alloc_buffer_from_slice(&[]),
    };
    let private_key = match parse_rsa_private_key_pem(&pem) {
        Some(key) => key,
        None => return alloc_buffer_from_slice(&[]),
    };
    let ciphertext = bytes_from_ptr(data_ptr);
    let mut rng = rand::rngs::SysRng;
    match private_key.decrypt_blinded(&mut rng, Oaep::<Sha1>::new(), &ciphertext) {
        Ok(plaintext) => alloc_buffer_from_slice(&plaintext),
        Err(_) => alloc_buffer_from_slice(&[]),
    }
}

/// crypto.privateEncrypt(privateKeyPem, data) -> Buffer.
///
/// Implements Node's default RSA_PKCS1_PADDING using the same PKCS#1 v1.5
/// type-1 block shape as unprefixed RSA signatures. Paired with
/// `publicDecrypt` below for the RSA public/private transform tests present
/// in Node and Bun.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_private_encrypt(
    key_ptr: i64,
    data_ptr: i64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let key_bytes = bytes_from_ptr(key_ptr);
    let pem = match String::from_utf8(key_bytes) {
        Ok(pem) => pem,
        Err(_) => return alloc_buffer_from_slice(&[]),
    };
    let private_key = match parse_rsa_private_key_pem(&pem) {
        Some(key) => key,
        None => return alloc_buffer_from_slice(&[]),
    };
    let data = bytes_from_ptr(data_ptr);
    match private_key.sign(Pkcs1v15Sign::new_unprefixed(), &data) {
        Ok(ciphertext) => alloc_buffer_from_slice(&ciphertext),
        Err(_) => alloc_buffer_from_slice(&[]),
    }
}

/// crypto.publicDecrypt(publicOrPrivateKeyPem, ciphertext) -> Buffer.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_public_decrypt(
    key_ptr: i64,
    data_ptr: i64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let key_bytes = bytes_from_ptr(key_ptr);
    let pem = match String::from_utf8(key_bytes) {
        Ok(pem) => pem,
        Err(_) => return alloc_buffer_from_slice(&[]),
    };
    let public_key = match parse_rsa_public_key_pem(&pem) {
        Some(key) => key,
        None => return alloc_buffer_from_slice(&[]),
    };
    let ciphertext = bytes_from_ptr(data_ptr);
    match rsa_public_unpad_pkcs1_type1(&public_key, &ciphertext) {
        Some(plaintext) => alloc_buffer_from_slice(&plaintext),
        None => alloc_buffer_from_slice(&[]),
    }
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
pub unsafe extern "C" fn js_crypto_create_private_key_value(key_bits: f64) -> *mut StringHeader {
    let pem = match crypto_key_input_to_private_pem(key_bits.to_bits()) {
        Some(pem) => pem,
        None => {
            perry_runtime::fs::validate::throw_type_error_with_code(
                "Invalid key object type, expected private key material",
                "ERR_INVALID_ARG_TYPE",
            );
        }
    };
    let pem = match curve25519_surrogate_from_pem(&pem) {
        Some((surrogate, true)) => Zeroizing::new(surrogate),
        _ => pem,
    };
    let asym_type = classify_private_key_surrogate(&pem);
    // Node validates key material: `createPrivateKey("not a pem")` THROWS, it
    // does NOT produce a key with `type === undefined`. jsonwebtoken's sign()
    // relies on this — it `try { createPrivateKey(secret) } catch { createSecretKey(...) }`,
    // so a string HMAC secret must make createPrivateKey throw to reach the
    // createSecretKey fallback. Accept only inputs we can classify as a real
    // private key, or that carry a PEM `-----BEGIN ... PRIVATE KEY-----` header
    // (covers encrypted / DER-in-PEM forms the surrogate parsers may not cover);
    // reject everything else.
    if asym_type.is_none() && !pem.contains("PRIVATE KEY") {
        perry_runtime::fs::validate::throw_type_error_with_code(
            "Invalid PEM formatted message.",
            "ERR_OSSL_PEM_NO_START_LINE",
        );
    }
    let ptr = js_string_from_bytes(pem.as_ptr(), pem.len() as u32);
    if let Some(asym_type) = asym_type {
        mark_keyobject_string(ptr, KeyKind::Private, asym_type);
    }
    ptr
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_create_public_key_value(key_bits: f64) -> *mut StringHeader {
    let pem = match crypto_key_input_to_public_pem(key_bits.to_bits()) {
        Some(pem) => pem,
        None => {
            perry_runtime::fs::validate::throw_type_error_with_code(
                "Invalid key object type, expected public key material",
                "ERR_INVALID_ARG_TYPE",
            );
        }
    };
    let asym_type = classify_public_key_surrogate(&pem);
    // Mirror `createPrivateKey`: Node throws on non-key material rather than
    // producing a `type === undefined` key. jsonwebtoken's verify() does
    // `try { createPublicKey(secret) } catch { createSecretKey(...) }`, so a
    // string HMAC secret must make createPublicKey throw to reach the
    // createSecretKey fallback (otherwise verify picks PUB_KEY_ALGS and rejects
    // an HS256 token with "invalid algorithm"). Accept only classifiable public
    // keys or PEM-headed input; reject everything else.
    if asym_type.is_none() && !pem.contains("PUBLIC KEY") && !pem.contains("PRIVATE KEY") {
        perry_runtime::fs::validate::throw_type_error_with_code(
            "Invalid PEM formatted message.",
            "ERR_OSSL_PEM_NO_START_LINE",
        );
    }
    let ptr = js_string_from_bytes(pem.as_ptr(), pem.len() as u32);
    if let Some(asym_type) = asym_type {
        mark_keyobject_string(ptr, KeyKind::Public, asym_type);
    }
    ptr
}

/// crypto.generateKeyPairSync("rsa", options) -> { publicKey, privateKey }.
///
/// This covers the high-value Node/Bun shape where `publicKeyEncoding` and
/// `privateKeyEncoding` request PEM output. Perry currently returns PEM
/// strings unconditionally, which are accepted by the rest of the native RSA
/// helpers as KeyObject surrogates.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_pair_sync_rsa(
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_rsa_key_pair(options_bits).unwrap_or_else(|error| error.throw())
}

unsafe fn generate_rsa_key_pair(options: f64) -> Result<*mut ObjectHeader, RsaKeygenError> {
    use rsa::pkcs8::EncodePrivateKey;

    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let (modulus_bits, public_exponent) = rsa_keygen_options(options.get_nanbox_f64());
    refuse_unencryptable_keygen(options.get_nanbox_f64());
    let private_key = generate_rsa_key(modulus_bits, public_exponent)?;
    let public_key = RsaPublicKey::from(&private_key);
    let public_pem = rsa_public_key_to_pem(&public_key).unwrap_or_default();
    let options_bits = || options.get_nanbox_f64().to_bits();
    let public_as_jwk = keygen_encoding_wants_jwk(options_bits(), b"publicKeyEncoding");
    let private_as_jwk = keygen_encoding_wants_jwk(options_bits(), b"privateKeyEncoding");
    let private_pem = if private_as_jwk {
        String::new()
    } else {
        private_key
            .to_pkcs8_pem(Default::default())
            .map(|pem| pem.to_string())
            .unwrap_or_default()
    };

    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 2));

    if public_as_jwk {
        if let Some(public_jwk) = rsa_public_jwk_object(&public_key) {
            set_object_value_field(
                obj.get_raw_mut_ptr(),
                b"publicKey",
                nanbox_pointer(public_jwk),
            );
        }
    } else {
        let val = keygen_key_string(&public_pem, options_bits(), KeyKind::Public, 1);
        set_object_value_field(obj.get_raw_mut_ptr(), b"publicKey", nanbox_str(val));
    }

    if private_as_jwk {
        if let Some(private_jwk) = rsa_private_jwk_object(&private_key) {
            set_object_value_field(
                obj.get_raw_mut_ptr(),
                b"privateKey",
                nanbox_pointer(private_jwk),
            );
        }
    } else {
        let val = keygen_key_string(&private_pem, options_bits(), KeyKind::Private, 1);
        set_object_value_field(obj.get_raw_mut_ptr(), b"privateKey", nanbox_str(val));
    }

    Ok(obj.get_raw_mut_ptr())
}

/// crypto.generateKeyPairSync("ec", { namedCurve: "prime256v1", ...pem }) ->
/// { publicKey, privateKey }.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_pair_sync_ec_p256(
    options_bits: f64,
) -> *mut ObjectHeader {
    use p256::pkcs8::{EncodePrivateKey, EncodePublicKey};

    // JWK encodings of `secp384r1` / `secp521r1` are still P-256-only.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options_handle = scope.root_nanbox_f64(options_bits);
    refuse_unencryptable_keygen(options_handle.get_nanbox_f64());
    let options = || options_handle.get_nanbox_f64().to_bits();
    let wants_jwk = keygen_encoding_wants_jwk(options(), b"publicKeyEncoding")
        || keygen_encoding_wants_jwk(options(), b"privateKeyEncoding");
    let curve = object_field_string(options(), b"namedCurve").and_then(|c| ec_curve_asym_type(&c));
    let wide_curve = match curve {
        Some(t @ (ASYM_EC_P384 | ASYM_EC_P521)) if !wants_jwk => Some(t),
        _ => None,
    };
    let (asym_type, p256_key, private_pem, public_pem) = if let Some(asym_type) = wide_curve {
        let Some((private_pem, public_pem)) = generate_ec_pem_pair(asym_type) else {
            return js_object_alloc(0, 0);
        };
        (asym_type, None, private_pem, public_pem)
    } else {
        let private_key = match generate_p256_secret_key() {
            Some(key) => key,
            None => return js_object_alloc(0, 0),
        };
        let private_pem = private_key
            .to_pkcs8_pem(Default::default())
            .map(|pem| pem.to_string())
            .unwrap_or_default();
        let public_pem = private_key
            .public_key()
            .to_public_key_pem(Default::default())
            .unwrap_or_default();
        (ASYM_EC_P256, Some(private_key), private_pem, public_pem)
    };
    let jwk_key = |field: &[u8]| {
        p256_key
            .as_ref()
            .filter(|_| keygen_encoding_wants_jwk(options(), field))
    };
    let public_as_jwk = jwk_key(b"publicKeyEncoding");
    let private_as_jwk = jwk_key(b"privateKeyEncoding");

    let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 2));

    if let Some(private_key) = public_as_jwk {
        if let Some(public_jwk) = ec_p256_public_jwk_object(&private_key.public_key()) {
            set_object_value_field(
                obj.get_raw_mut_ptr(),
                b"publicKey",
                nanbox_pointer(public_jwk),
            );
        }
    } else {
        let val = keygen_key_string(&public_pem, options(), KeyKind::Public, asym_type);
        set_object_value_field(obj.get_raw_mut_ptr(), b"publicKey", nanbox_str(val));
    }

    if let Some(private_key) = private_as_jwk {
        if let Some(private_jwk) = ec_p256_private_jwk_object(private_key) {
            set_object_value_field(
                obj.get_raw_mut_ptr(),
                b"privateKey",
                nanbox_pointer(private_jwk),
            );
        }
    } else {
        let val = keygen_key_string(&private_pem, options(), KeyKind::Private, asym_type);
        set_object_value_field(obj.get_raw_mut_ptr(), b"privateKey", nanbox_str(val));
    }

    obj.get_raw_mut_ptr()
}

/// crypto.generateKeyPairSync("ed25519") -> { publicKey, privateKey }.
///
/// Perry represents the keys as internal string surrogates that the native
/// one-shot sign/verify path understands. This covers the Node/Bun Ed25519
/// keygen + sign/verify compatibility shape without exposing real KeyObjects.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_pair_sync_ed25519(
    options_bits: f64,
) -> *mut ObjectHeader {
    let mut seed = [0u8; 32];
    rand::rng().fill_bytes(&mut seed);
    let private_key = ed25519_dalek::SigningKey::from_bytes(&seed);
    let public_key = private_key.verifying_key();
    let private_surrogate = ed25519_private_surrogate(&private_key);
    let public_surrogate = ed25519_public_surrogate(&public_key);

    keygen_pair_object(&public_surrogate, &private_surrogate, options_bits, 3)
}

/// crypto.generateKeyPairSync("x25519") -> { publicKey, privateKey }.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_pair_sync_x25519(
    options_bits: f64,
) -> *mut ObjectHeader {
    let mut seed = [0u8; 32];
    rand::rng().fill_bytes(&mut seed);
    let private_key = x25519_dalek::StaticSecret::from(seed);
    let public_key = x25519_dalek::PublicKey::from(&private_key);
    let private_surrogate = x25519_private_surrogate(&private_key.to_bytes());
    let public_surrogate = x25519_public_surrogate(&public_key.to_bytes());

    keygen_pair_object(&public_surrogate, &private_surrogate, options_bits, 4)
}

/// crypto.generateKeyPairSync(type, options) for a `type` only known at run
/// time: "ec", "ed25519", "x25519", the ML-KEM / ML-DSA parameter sets
/// ("ml-kem-512" | "ml-kem-768" | "ml-kem-1024" | "ml-dsa-44" | "ml-dsa-65" |
/// "ml-dsa-87"), else RSA.
///
/// An ML-KEM / ML-DSA key is PEM text (SPKI / seed-only PKCS#8), tagged as a
/// KeyObject.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_generate_key_pair_sync_named(
    alg_ptr: i64,
    options_bits: f64,
) -> *mut ObjectHeader {
    generate_named_key_pair(alg_ptr, options_bits).unwrap_or_else(|error| error.throw())
}

/// Invalid options throw. A failed RSA generation returns, for the callback
/// form to deliver.
pub(super) unsafe fn generate_named_key_pair(
    alg_ptr: i64,
    options_bits: f64,
) -> Result<*mut ObjectHeader, RsaKeygenError> {
    let name = String::from_utf8(bytes_from_ptr(alg_ptr)).unwrap_or_default();
    let algorithm = match name.as_str() {
        "ec" => return Ok(js_crypto_generate_key_pair_sync_ec_p256(options_bits)),
        "ed25519" => return Ok(js_crypto_generate_key_pair_sync_ed25519(options_bits)),
        "x25519" => return Ok(js_crypto_generate_key_pair_sync_x25519(options_bits)),
        _ => match PqAlgorithm::from_node_name(&name) {
            Some(algorithm) => algorithm,
            None => return generate_rsa_key_pair(options_bits),
        },
    };
    let Some((private_pem, public_pem)) = algorithm.generate_pem_pair() else {
        return Ok(std::ptr::null_mut());
    };
    Ok(keygen_pair_object(
        &public_pem,
        &private_pem,
        options_bits,
        algorithm.asym_type(),
    ))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_diffie_hellman(
    options_val: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let options_bits = options_val.to_bits();
    let private_bits = match object_field_bits(options_bits, b"privateKey") {
        Some(bits) => bits,
        None => return alloc_buffer_from_slice(&[]),
    };
    let public_bits = match object_field_bits(options_bits, b"publicKey") {
        Some(bits) => bits,
        None => return alloc_buffer_from_slice(&[]),
    };
    let private_value = match crypto_key_input_to_private_pem(private_bits) {
        Some(value) => value,
        None => return alloc_buffer_from_slice(&[]),
    };
    let public_value = match crypto_key_input_to_public_pem(public_bits) {
        Some(value) => value,
        None => return alloc_buffer_from_slice(&[]),
    };
    let private = match parse_x25519_private_surrogate(&private_value) {
        Some(private) => private,
        None => return alloc_buffer_from_slice(&[]),
    };
    let public = match parse_x25519_public_surrogate(&public_value) {
        Some(public) => public,
        None => return alloc_buffer_from_slice(&[]),
    };
    let private = x25519_dalek::StaticSecret::from(private);
    let public = x25519_dalek::PublicKey::from(public);
    let secret = private.diffie_hellman(&public);
    // OpenSSL refuses the all-zero secret a low-order peer point yields.
    if !secret.was_contributory() {
        perry_runtime::fs::validate::throw_error_with_code(
            "error:1C8000A4:Provider routines::failed during derivation",
            "ERR_OSSL_FAILED_DURING_DERIVATION",
        );
    }
    alloc_buffer_from_slice(secret.as_bytes())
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

/// The KEM operation `encapsulate` / `decapsulate` could not complete: node
/// reports it as `ERR_CRYPTO_OPERATION_FAILED`, thrown by the synchronous form
/// and passed to the callback by the asynchronous one.
struct KemFailed;

/// node's `ERR_CRYPTO_OPERATION_FAILED` for a key `encapsulate` /
/// `decapsulate` cannot use, or a ciphertext of the wrong length.
fn throw_kem_failed(operation: &str) -> ! {
    perry_runtime::fs::validate::throw_error_with_code(
        &format!("{operation} failed"),
        "ERR_CRYPTO_OPERATION_FAILED",
    )
}

/// Delivers a KEM job's `(err, value)` on a later turn, as node's
/// `DERIVEBITSREQUEST` job does: the caller returns first, and an operation
/// failure reaches the callback instead of the caller.
unsafe fn schedule_kem_callback(
    callback_bits: f64,
    outcome: Result<f64, KemFailed>,
    operation: &str,
) {
    const CODE: &str = "ERR_CRYPTO_OPERATION_FAILED";
    let null = f64::from_bits(JSValue::null().bits());
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let (err, value) = match outcome {
        Ok(value) => (null, value),
        Err(KemFailed) => {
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
pub unsafe extern "C" fn js_crypto_encapsulate(key_val: f64) -> *mut ObjectHeader {
    encapsulate(key_val).unwrap_or_else(|KemFailed| throw_kem_failed("Encapsulation"))
}

unsafe fn encapsulate(key_val: f64) -> Result<*mut ObjectHeader, KemFailed> {
    let public_value = match crypto_key_input_to_public_pem(key_val.to_bits()) {
        Some(value) => value,
        None => return Ok(js_object_alloc(0, 0)),
    };
    if let Some((algorithm, public_der)) = pq_public_key_from_pem(&public_value) {
        // ML-KEM.Encaps (FIPS 203). An ML-DSA key cannot encapsulate.
        let encapsulated = if algorithm.is_signature() {
            None
        } else {
            pq_encapsulate(algorithm, &public_der)
        };
        let (ciphertext, shared) = encapsulated.ok_or(KemFailed)?;
        let obj = js_object_alloc(0, 2);
        set_object_value_field(obj, b"sharedKey", nanbox_buffer_from_slice(&shared));
        set_object_value_field(obj, b"ciphertext", nanbox_buffer_from_slice(&ciphertext));
        return Ok(obj);
    }
    let public = parse_x25519_public_surrogate(&public_value).ok_or(KemFailed)?;
    let mut seed = [0u8; 32];
    rand::rng().fill_bytes(&mut seed);
    let private = x25519_dalek::StaticSecret::from(seed);
    let ephemeral_public = x25519_dalek::PublicKey::from(&private);
    let peer_public = x25519_dalek::PublicKey::from(public);
    let shared = private.diffie_hellman(&peer_public);
    if !shared.was_contributory() {
        return Err(KemFailed);
    }
    let shared =
        x25519_dhkem_shared_secret(shared.as_bytes(), ephemeral_public.as_bytes(), &public);

    let obj = js_object_alloc(0, 2);
    set_object_value_field(obj, b"sharedKey", nanbox_buffer_from_slice(&shared));
    set_object_value_field(
        obj,
        b"ciphertext",
        nanbox_buffer_from_slice(ephemeral_public.as_bytes()),
    );
    Ok(obj)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_encapsulate_async(key_val: f64, callback_bits: f64) -> f64 {
    let outcome =
        encapsulate(key_val).map(|obj| f64::from_bits(JSValue::pointer(obj as *const u8).bits()));
    schedule_kem_callback(callback_bits, outcome, "Encapsulation");
    f64::from_bits(JSValue::undefined().bits())
}

/// `crypto.decapsulate(privateKey, ciphertext)` for X25519 ciphertexts.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_decapsulate(
    key_val: f64,
    ciphertext_val: f64,
) -> *mut perry_runtime::buffer::BufferHeader {
    decapsulate(key_val, ciphertext_val)
        .unwrap_or_else(|KemFailed| throw_kem_failed("Decapsulation"))
}

unsafe fn decapsulate(
    key_val: f64,
    ciphertext_val: f64,
) -> Result<*mut perry_runtime::buffer::BufferHeader, KemFailed> {
    let private_value = match crypto_key_input_to_private_pem(key_val.to_bits()) {
        Some(value) => value,
        None => return Ok(alloc_buffer_from_slice(&[])),
    };
    if let Some((algorithm, private_der)) = pq_private_key_from_pem(&private_value) {
        let ciphertext = crypto_value_bytes(ciphertext_val);
        let shared = if algorithm.is_signature() {
            None
        } else {
            pq_decapsulate(algorithm, &private_der, &ciphertext)
        };
        return shared
            .map(|shared| alloc_buffer_from_slice(&shared))
            .ok_or(KemFailed);
    }
    let private = parse_x25519_private_surrogate(&private_value).ok_or(KemFailed)?;
    let ciphertext = crypto_value_bytes(ciphertext_val);
    let ciphertext: [u8; 32] = ciphertext.as_slice().try_into().map_err(|_| KemFailed)?;
    let private = x25519_dalek::StaticSecret::from(private);
    let recipient = x25519_dalek::PublicKey::from(&private);
    let secret = private.diffie_hellman(&x25519_dalek::PublicKey::from(ciphertext));
    if !secret.was_contributory() {
        return Err(KemFailed);
    }
    Ok(alloc_buffer_from_slice(&x25519_dhkem_shared_secret(
        secret.as_bytes(),
        &ciphertext,
        recipient.as_bytes(),
    )))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_decapsulate_async(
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
