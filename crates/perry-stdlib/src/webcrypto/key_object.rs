use super::*;

use crate::crypto::unsupported_key::{unsupported_key_type, ASYM_UNSUPPORTED};
use crate::crypto::util::{
    ed25519_private_surrogate, ed25519_public_surrogate, parse_ed25519_private_surrogate,
    parse_ed25519_public_surrogate, parse_p256_signing_key_pem, parse_p256_verifying_key_pem,
    parse_rsa_private_key_pem, parse_rsa_public_key_pem, parse_x25519_private_surrogate,
    parse_x25519_public_surrogate, x25519_private_surrogate, x25519_public_surrogate,
    KeyKind as KeyObjectKind, Zeroizing,
};

unsafe fn throw_type_error(message: &str) -> ! {
    let msg = perry_runtime::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

unsafe fn throw_dom_exception(name: &str, message: &str) -> ! {
    match new_dom_exception(name, message) {
        Some(error) => perry_runtime::exception::throw_open(error),
        None => throw_type_error(message),
    }
}

unsafe fn require_hash(algo_bits: u64) -> HashAlgo {
    let hash_bits = object_field_bits(algo_bits, b"hash").unwrap_or_else(|| {
        throw_type_error("KeyObject.toCryptoKey algorithm.hash is required");
    });
    extract_hash_algo(hash_bits).unwrap_or_else(|| {
        throw_dom_exception(
            "NotSupportedError",
            "Unrecognized hash name for KeyObject.toCryptoKey",
        );
    })
}

unsafe fn require_p256_curve(algo_bits: u64) {
    let curve = object_field_string(algo_bits, b"namedCurve").unwrap_or_else(|| {
        throw_type_error("KeyObject.toCryptoKey algorithm.namedCurve is required");
    });
    match curve.to_ascii_lowercase().as_str() {
        "p-256" | "prime256v1" | "secp256r1" => {}
        _ => throw_dom_exception("DataError", "Named curve does not match the key"),
    }
}

unsafe fn require_extractable(bits: u64) -> bool {
    match bits {
        TAG_TRUE => true,
        TAG_FALSE => false,
        _ => throw_type_error("KeyObject.toCryptoKey extractable must be a boolean"),
    }
}

unsafe fn require_usage_sequence(bits: u64) {
    let is_array =
        JSValue::from_bits(perry_runtime::js_array_is_array(f64::from_bits(bits)).to_bits());
    if !is_array.is_bool() || !is_array.as_bool() {
        throw_type_error("KeyObject.toCryptoKey keyUsages must be an array");
    }
}

/// The native copy of the CryptoKey material clears on drop.
unsafe fn key_material(value: &str, kind: KeyKind, asym_type: u8) -> Zeroizing<Vec<u8>> {
    match (asym_type, kind) {
        (1, KeyKind::Private) => parse_rsa_private_key_pem(value)
            .and_then(|key| key.to_pkcs8_der().ok().map(|der| der.as_bytes().to_vec())),
        (1, KeyKind::Public) => parse_rsa_public_key_pem(value).and_then(|key| {
            key.to_public_key_der()
                .ok()
                .map(|der| der.as_bytes().to_vec())
        }),
        (2, KeyKind::Private) => {
            parse_p256_signing_key_pem(value).map(|key| key.to_bytes().as_slice().to_vec())
        }
        (2, KeyKind::Public) => parse_p256_verifying_key_pem(value)
            .map(|key| key.to_sec1_point(false).as_bytes().to_vec()),
        (3, KeyKind::Private) => {
            parse_ed25519_private_surrogate(value).map(|key| key.to_bytes().to_vec())
        }
        (3, KeyKind::Public) => {
            parse_ed25519_public_surrogate(value).map(|key| key.to_bytes().to_vec())
        }
        (4, KeyKind::Private) => parse_x25519_private_surrogate(value).map(|key| key.to_vec()),
        (4, KeyKind::Public) => parse_x25519_public_surrogate(value).map(|key| key.to_vec()),
        // ML-KEM / ML-DSA: the PEM's DER is the CryptoKey material.
        (7..=12, KeyKind::Private) => pq_private_key_from_pem(value)
            .filter(|(algorithm, _)| algorithm.asym_type() == asym_type)
            .map(|(_, mut der)| std::mem::take(&mut *der)),
        (7..=12, KeyKind::Public) => pq_public_key_from_pem(value)
            .filter(|(algorithm, _)| algorithm.asym_type() == asym_type)
            .map(|(_, der)| der),
        _ => None,
    }
    .map(Zeroizing::new)
    .unwrap_or_else(|| throw_dom_exception("DataError", "The key data is invalid"))
}

unsafe fn select_key_algorithm(
    algorithm: &perry_runtime::gc::RuntimeHandle<'_>,
    asym_type: u8,
) -> (KeyAlgo, HashAlgo) {
    let name = extract_algo_name(algorithm.get_nanbox_u64()).unwrap_or_else(|| {
        throw_dom_exception(
            "NotSupportedError",
            "Unrecognized algorithm name for KeyObject.toCryptoKey",
        );
    });
    let upper = name.to_ascii_uppercase();
    match (asym_type, upper.as_str()) {
        (1, "RSASSA-PKCS1-V1_5") => (
            KeyAlgo::RsassaPkcs1,
            require_hash(algorithm.get_nanbox_u64()),
        ),
        (1, "RSA-OAEP") => (KeyAlgo::RsaOaep, require_hash(algorithm.get_nanbox_u64())),
        (1, "RSA-PSS") => (KeyAlgo::RsaPss, require_hash(algorithm.get_nanbox_u64())),
        (2, "ECDSA") => {
            require_p256_curve(algorithm.get_nanbox_u64());
            (KeyAlgo::EcdsaP256, HashAlgo::Sha256)
        }
        (2, "ECDH") => {
            require_p256_curve(algorithm.get_nanbox_u64());
            (KeyAlgo::EcdhP256, HashAlgo::Sha256)
        }
        (3, "ED25519") => (KeyAlgo::Ed25519, HashAlgo::Sha256),
        (4, "X25519") => (KeyAlgo::X25519, HashAlgo::Sha256),
        (7..=12, name) if akp_key_algo_for_key_object(name, asym_type).is_some() => (
            akp_key_algo_for_key_object(name, asym_type).unwrap_or(KeyAlgo::MlKem512),
            HashAlgo::Sha256,
        ),
        _ => throw_dom_exception(
            "NotSupportedError",
            "The requested algorithm is not supported for this key",
        ),
    }
}

pub(super) unsafe fn js_webcrypto_key_object_to_crypto_key(
    key_bits: f64,
    algorithm_bits: f64,
    extractable_bits: f64,
    usages_bits: f64,
) -> f64 {
    let (runtime_kind, asym_type) = perry_runtime::string::asymmetric_key_meta(key_bits)
        .unwrap_or_else(|| throw_type_error("KeyObject.toCryptoKey receiver is not a KeyObject"));
    let kind = match runtime_kind {
        1 => KeyKind::Public,
        2 => KeyKind::Private,
        _ => throw_type_error("KeyObject.toCryptoKey receiver is not an asymmetric KeyObject"),
    };
    let key_string = string_from_jsvalue(key_bits.to_bits())
        .unwrap_or_else(|| throw_type_error("KeyObject.toCryptoKey receiver is not a KeyObject"));
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let algorithm = scope.root_nanbox_f64(algorithm_bits);
    let key_usages = scope.root_nanbox_f64(usages_bits);
    let extractable = require_extractable(extractable_bits.to_bits());
    require_usage_sequence(usages_bits.to_bits());
    let (key_algo, hash) = select_key_algorithm(&algorithm, asym_type);
    let usages = match validate_key_usages(
        key_algo,
        kind,
        key_usages.get_nanbox_u64(),
        matches!(kind, KeyKind::Public),
        "Usages cannot be empty when creating a key.",
        "Unsupported key usage for the requested key",
    ) {
        Ok(usages) => usages,
        Err((name, message)) => throw_dom_exception(name, message),
    };
    let bytes = key_material(&key_string, kind, asym_type);
    new_crypto_key(
        &scope,
        &bytes,
        CryptoKeyMaterial::new(key_algo, hash, kind, extractable, usages),
    )
    .get_nanbox_f64()
}

/// `asymmetricKeyObject.export({ format: "jwk" })`. A private key throws when
/// `options` has a `passphrase`, because a JWK cannot be encrypted.
pub(super) unsafe fn js_webcrypto_key_object_export_jwk(key_bits: f64, options: f64) -> f64 {
    let (text, kind, asym_type) = key_object_text(key_bits);
    if matches!(kind, KeyObjectKind::Private) {
        crate::crypto::util::refuse_jwk_export_encryption(options.to_bits());
    }
    key_object_jwk(&text, kind, asym_type)
}

/// The text, kind and type id of an asymmetric KeyObject.
unsafe fn key_object_text(key: f64) -> (Zeroizing<String>, KeyObjectKind, u8) {
    let (Some((kind, asym_type)), Some(text)) = (
        perry_runtime::string::asymmetric_key_meta(key),
        string_from_jsvalue(key.to_bits()),
    ) else {
        throw_type_error("KeyObject.export receiver is not a KeyObject");
    };
    let kind = if kind == 2 {
        KeyObjectKind::Private
    } else {
        KeyObjectKind::Public
    };
    (Zeroizing::new(text), kind, asym_type)
}

/// The JWK of the key a KeyObject holds as `text`.
pub(crate) unsafe fn key_object_jwk(text: &str, kind: KeyObjectKind, asym_type: u8) -> f64 {
    use crate::crypto::ec_sign::{
        is_ec_asym_type, parse_ec_public_key_pem, parse_ec_signing_key_pem,
    };
    use crate::crypto::util::{
        ec_private_jwk_object, ec_public_jwk_object, rsa_private_jwk_object, rsa_public_jwk_object,
    };
    let object = match (asym_type, kind) {
        (1, KeyObjectKind::Private) => {
            parse_rsa_private_key_pem(text).and_then(|key| rsa_private_jwk_object(&key))
        }
        (1, KeyObjectKind::Public) => {
            parse_rsa_public_key_pem(text).and_then(|key| rsa_public_jwk_object(&key))
        }
        (ec, KeyObjectKind::Private) if is_ec_asym_type(ec) => {
            parse_ec_signing_key_pem(text).and_then(|key| ec_private_jwk_object(&key))
        }
        (ec, KeyObjectKind::Public) if is_ec_asym_type(ec) => {
            parse_ec_public_key_pem(text).and_then(|key| ec_public_jwk_object(&key))
        }
        (3, _) => parse_ed25519_public_surrogate(text).and_then(|public| {
            let secret = parse_ed25519_private_surrogate(text).map(|key| key.to_bytes());
            okp_jwk_object("Ed25519", &public.to_bytes(), secret.as_ref())
        }),
        (4, _) => parse_x25519_public_surrogate(text).and_then(|public| {
            let secret = parse_x25519_private_surrogate(text);
            okp_jwk_object("X25519", &public, secret.as_ref())
        }),
        _ => throw_type_error(
            "KeyObject.export({ format: \"jwk\" }) is not supported for this key type",
        ),
    };
    match object {
        Some(obj) => f64::from_bits(JSValue::pointer(obj as *const u8).bits()),
        None => throw_dom_exception("DataError", "The key data is invalid"),
    }
}

/// node's OKP JWK member order: `kty`, `crv`, `x`, then `d` for a private key.
unsafe fn okp_jwk_object(
    crv: &str,
    public: &[u8; 32],
    secret: Option<&[u8; 32]>,
) -> Option<*mut perry_runtime::ObjectHeader> {
    use perry_base64::Engine;
    let b64u = |bytes: &[u8]| perry_base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let x = b64u(public);
    let d = secret.map(|secret| b64u(secret));
    let mut fields: Vec<(&[u8], &str)> = vec![(b"kty", "OKP"), (b"crv", crv), (b"x", &x)];
    if let Some(d) = &d {
        fields.push((b"d", d));
    }
    string_fields_object(&fields)
}

/// The `asymmetricKeyType` of a private key that Perry cannot use.
pub(super) unsafe fn js_webcrypto_key_object_unsupported_type(key: f64) -> f64 {
    let (text, ..) = key_object_text(key);
    match unsupported_key_type(&text) {
        Some(name) => {
            let name = perry_runtime::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            f64::from_bits(JSValue::string_ptr(name).bits())
        }
        None => f64::from_bits(JSValue::undefined().bits()),
    }
}

/// `asymmetricKeyObject.export(options)` for every format but `jwk`.
pub(super) unsafe fn js_webcrypto_key_object_export_pem(key: f64, options: f64) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    perry_runtime::validators::validate_object(options, "options");
    let (text, kind, asym_type) = key_object_text(key.get_nanbox_f64());
    let key_type = match asym_type {
        1 => "rsa",
        ASYM_UNSUPPORTED => unsupported_key_type(&text).unwrap_or_default(),
        ec if crate::crypto::ec_sign::is_ec_asym_type(ec) => "ec",
        _ => "",
    };
    // A refused option throws, which runs no destructor.
    drop(text);
    let encoding =
        crate::crypto::key_encoding::parse_key_encoding(options, "options", kind, key_type);
    encoding.encode(&key_object_text(key.get_nanbox_f64()).0, kind, asym_type)
}

/// Read a registered CryptoKey's raw material straight out of its BufferHeader.
///
/// SAFETY: callers must have resolved `addr` through `lookup_crypto_key` first,
/// which only succeeds for an address the WebCrypto key factories registered —
/// i.e. a live `BufferHeader` holding the key material.
///
/// `bytes_from_jsvalue` cannot be used here: it gates on `is_registered_buffer`,
/// which is exactly the thread-local check #6302 is about — a CryptoKey whose
/// metadata resolves through the process-global registry still has readable
/// bytes at `addr`.
unsafe fn crypto_key_bytes(addr: usize) -> Vec<u8> {
    buffer_payload_copy(addr)
}

/// Re-encode an asymmetric CryptoKey's WebCrypto key material (SPKI/PKCS#8 DER
/// for RSA, a SEC1 point / raw scalar for EC, raw 32-byte keys for Ed/X25519)
/// into the PEM / internal-surrogate string form Perry's KeyObject surrogates
/// use, plus the `asymmetric_key_meta` type id (1 rsa, 2/5/6 ec, 3 ed25519,
/// 4 x25519, 7-9 ML-KEM, 10-12 ML-DSA). Returns `None` for key types Perry has
/// no KeyObject surrogate for (Ed448 / X448) — the caller turns that into a throw, never a silent
/// `undefined`.
fn asymmetric_key_surrogate(mat: CryptoKeyMaterial, bytes: &[u8]) -> Option<(String, u8)> {
    use crate::crypto::ec_sign::{ASYM_EC_P384, ASYM_EC_P521};
    let ed_key: Option<[u8; 32]> = bytes.try_into().ok();
    match (mat.algo, mat.kind) {
        (KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss | KeyAlgo::RsaOaep, KeyKind::Public) => {
            let key = rsa_public_key_from_spki_der(bytes)?;
            Some((key.to_public_key_pem(Default::default()).ok()?, 1))
        }
        (KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss | KeyAlgo::RsaOaep, KeyKind::Private) => {
            let key = RsaPrivateKey::from_pkcs8_der(bytes).ok()?;
            Some((key.to_pkcs8_pem(Default::default()).ok()?.to_string(), 1))
        }
        (KeyAlgo::EcdsaP256 | KeyAlgo::EcdhP256, KeyKind::Public) => {
            let key = P256PublicKey::from_sec1_bytes(bytes).ok()?;
            Some((key.to_public_key_pem(Default::default()).ok()?, 2))
        }
        (KeyAlgo::EcdsaP256 | KeyAlgo::EcdhP256, KeyKind::Private) => {
            let key = P256SecretKey::from_slice(bytes).ok()?;
            Some((key.to_pkcs8_pem(Default::default()).ok()?.to_string(), 2))
        }
        (KeyAlgo::EcdsaP384 | KeyAlgo::EcdhP384, KeyKind::Public) => {
            let key = P384PublicKey::from_sec1_bytes(bytes).ok()?;
            Some((
                key.to_public_key_pem(Default::default()).ok()?,
                ASYM_EC_P384,
            ))
        }
        (KeyAlgo::EcdsaP384 | KeyAlgo::EcdhP384, KeyKind::Private) => {
            let key = P384SecretKey::from_slice(bytes).ok()?;
            Some((
                key.to_pkcs8_pem(Default::default()).ok()?.to_string(),
                ASYM_EC_P384,
            ))
        }
        (KeyAlgo::EcdsaP521 | KeyAlgo::EcdhP521, KeyKind::Public) => {
            let key = P521PublicKey::from_sec1_bytes(bytes).ok()?;
            Some((
                key.to_public_key_pem(Default::default()).ok()?,
                ASYM_EC_P521,
            ))
        }
        (KeyAlgo::EcdsaP521 | KeyAlgo::EcdhP521, KeyKind::Private) => {
            let key = P521SecretKey::from_slice(bytes).ok()?;
            Some((
                key.to_pkcs8_pem(Default::default()).ok()?.to_string(),
                ASYM_EC_P521,
            ))
        }
        (KeyAlgo::Ed25519, KeyKind::Public) => {
            let key = ed25519_dalek::VerifyingKey::from_bytes(&ed_key?).ok()?;
            Some((ed25519_public_surrogate(&key), 3))
        }
        (KeyAlgo::Ed25519, KeyKind::Private) => {
            let key = ed25519_dalek::SigningKey::from_bytes(&ed_key?);
            Some((ed25519_private_surrogate(&key), 3))
        }
        (KeyAlgo::X25519, KeyKind::Public) => Some((x25519_public_surrogate(&ed_key?), 4)),
        (KeyAlgo::X25519, KeyKind::Private) => Some((x25519_private_surrogate(&ed_key?), 4)),
        (algo, kind) if is_akp_key_algo(algo) => Some(akp_key_object_pem(algo, kind, bytes)),
        _ => None,
    }
}

/// `crypto.KeyObject.from(cryptoKey)` for **asymmetric** CryptoKeys (#6302).
///
/// The runtime handles the secret-key shape itself (a Buffer flagged as a
/// secret key); public/private keys need the encoders above, so
/// `native_module_crypto_key_object::key_object_from` routes them here through
/// the WebCrypto dispatch hook. The result is a PEM/surrogate string flagged
/// with `mark_as_asymmetric_key`, i.e. exactly what `createPublicKey()` /
/// `createPrivateKey()` / `generateKeyPairSync()` hand back — so `type`,
/// `asymmetricKeyType`, `export()`, `equals()`, `toCryptoKey()`, and the
/// sign/verify paths all work on it.
pub(super) unsafe fn js_webcrypto_key_object_from_crypto_key(key_bits: f64) -> f64 {
    let addr = strip_ptr(key_bits.to_bits());
    let mat = lookup_crypto_key(addr)
        .unwrap_or_else(|| throw_type_error("KeyObject.from() argument is not a CryptoKey"));
    let kind_id = match mat.kind {
        KeyKind::Public => 1u8,
        KeyKind::Private => 2u8,
        // Secret keys never reach the bridge — the runtime converts them.
        KeyKind::Secret => {
            throw_type_error("KeyObject.from() received a secret key on the asymmetric path")
        }
    };
    let bytes = crypto_key_bytes(addr);
    let (surrogate, asym_type) = asymmetric_key_surrogate(mat, &bytes).unwrap_or_else(|| {
        let message = format!(
            "KeyObject.from() does not support {:?} {} keys",
            mat.algo,
            if kind_id == 1 { "public" } else { "private" }
        );
        perry_runtime::fs::validate::throw_error_with_code(
            &message,
            "ERR_CRYPTO_UNSUPPORTED_OPERATION",
        )
    });
    let ptr = perry_runtime::js_string_from_bytes(surrogate.as_ptr(), surrogate.len() as u32);
    if ptr.is_null() {
        throw_dom_exception("OperationError", "The operation failed");
    }
    crate::crypto::install_at_birth();
    perry_runtime::string::mark_as_asymmetric_key(ptr, kind_id, asym_type);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

/// Modulus bit length and big-endian public exponent of an RSA CryptoKey's
/// SPKI (public) or PKCS#8 (private) material.
fn rsa_modulus_bits_and_exponent(kind: KeyKind, der: &[u8]) -> Option<(usize, Vec<u8>)> {
    use rsa::pkcs1::UintRef;
    let parts = |n: UintRef<'_>, e: UintRef<'_>| {
        let bits = RsaBigUint::from_bytes_be(n.as_bytes()).bits() as usize;
        (bits, e.as_bytes().to_vec())
    };
    if kind == KeyKind::Public {
        let spki = rsa::pkcs8::SubjectPublicKeyInfoRef::try_from(der).ok()?;
        let key =
            rsa::pkcs1::RsaPublicKeyRef::try_from(spki.subject_public_key.as_bytes()?).ok()?;
        Some(parts(key.modulus, key.public_exponent))
    } else {
        let info = rsa::pkcs8::PrivateKeyInfoRef::try_from(der).ok()?;
        let key = rsa::pkcs1::RsaPrivateKeyRef::try_from(info.private_key).ok()?;
        Some(parts(key.modulus, key.public_exponent))
    }
}

/// Adds `modulusLength` and `publicExponent` to the `algorithm` object the
/// runtime is building for an RSA CryptoKey.
pub(super) unsafe fn js_webcrypto_set_rsa_key_algorithm_fields(
    key_bits: f64,
    algorithm_bits: f64,
) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let algorithm = scope.root_nanbox_f64(algorithm_bits);
    let addr = strip_ptr(key_bits.to_bits());
    let Some((bits, exponent)) = lookup_crypto_key(addr)
        .and_then(|mat| rsa_modulus_bits_and_exponent(mat.kind, &crypto_key_bytes(addr)))
    else {
        return undefined;
    };
    let set = |name: &[u8], value: JSValue| {
        let value = scope.root_nanbox_f64(f64::from_bits(value.bits()));
        let name = new_string(name);
        let object = strip_ptr(algorithm.get_nanbox_f64().to_bits());
        js_object_set_field_by_name(object as *mut _, name, value.get_nanbox_f64());
    };
    set(b"modulusLength", JSValue::number(bits as f64));
    let exponent = alloc_uint8array_from_slice(&exponent);
    set(b"publicExponent", JSValue::pointer(exponent as *const u8));
    undefined
}

#[cfg(test)]
mod zeroize_tests {
    use super::*;

    /// #15740: the CryptoKey material copied out of a KeyObject clears on drop.
    #[test]
    fn key_material_is_cleared_on_drop() {
        let _: unsafe fn(&str, KeyKind, u8) -> Zeroizing<Vec<u8>> = key_material;
    }
}

#[cfg(test)]
mod rooting_tests {
    use super::*;
    use crate::crypto::util::jwk_rooting_tests::members_survive_moving_collections;

    #[test]
    fn okp_jwk_members_survive_a_moving_collection() {
        use perry_base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
        let expected = vec![
            (&b"kty"[..], "OKP".to_string()),
            (b"crv", "X25519".into()),
            (b"x", URL_SAFE_NO_PAD.encode([1u8; 32])),
            (b"d", URL_SAFE_NO_PAD.encode([2u8; 32])),
        ];
        members_survive_moving_collections(
            || unsafe { okp_jwk_object("X25519", &[1; 32], Some(&[2; 32])) },
            expected,
        );
    }
}
