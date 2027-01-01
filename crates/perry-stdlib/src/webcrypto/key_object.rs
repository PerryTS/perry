use super::*;

use crate::crypto::rsa_pss::{self, ASYM_RSA_PSS};
use crate::crypto::unsupported_key::{ASYM_UNSUPPORTED, unsupported_key_type};
use crate::crypto::util::{
    KeyKind as KeyObjectKind, KeyObject, Zeroizing, ed25519_private_surrogate,
    ed25519_public_surrogate, key_object, new_key_object, parse_ed25519_private_surrogate,
    parse_ed25519_public_surrogate, parse_rsa_private_key_pem, parse_rsa_public_key_pem,
    parse_x25519_private_surrogate, parse_x25519_public_surrogate, throw_key_refusal, with_key,
    x25519_private_surrogate, x25519_public_surrogate,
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

/// `asymmetricKeyObject.export({ format: "jwk" })`. A private key throws when
/// `options` has a `passphrase`, because a JWK cannot be encrypted.
pub(super) unsafe fn js_webcrypto_key_object_export_jwk(key_bits: f64, options: f64) -> f64 {
    with_key(key_object_receiver(key_bits, "KeyObject.export"), |key| {
        if matches!(key.kind, KeyObjectKind::Private) {
            crate::crypto::util::refuse_jwk_export_encryption(options.to_bits());
        }
        key_object_jwk(&key.text, key.kind, key.asym_type)
    })
}

/// The asymmetric KeyObject a method of the name `method` is called on.
unsafe fn key_object_receiver(key: f64, method: &str) -> KeyObject {
    key_object(key)
        .unwrap_or_else(|| throw_type_error(&format!("{method} receiver is not a KeyObject")))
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
        // The text of a public key can hold a private one too: its seed stays out.
        (7..=12, _) => pq_raw_from_pem(text).and_then(|(alg, public, seed)| {
            let seed = seed.filter(|_| matches!(kind, KeyObjectKind::Private));
            akp_jwk_object(alg, &public, seed.as_ref())
        }),
        (ASYM_RSA_PSS, _) => perry_runtime::fs::validate::throw_error_with_code(
            "Unsupported JWK Key Type.",
            "ERR_CRYPTO_JWK_UNSUPPORTED_KEY_TYPE",
        ),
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
    use perry_codec::base64::Engine;
    let b64u =
        |bytes: &[u8]| perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
    let x = b64u(public);
    let d = secret.map(|secret| b64u(secret));
    let mut fields: Vec<(&[u8], &str)> = vec![(b"kty", "OKP"), (b"crv", crv), (b"x", &x)];
    if let Some(d) = &d {
        fields.push((b"d", d));
    }
    string_fields_object(&fields)
}

/// node's AKP JWK member order: `kty`, `alg`, `pub`, then `priv` for a private
/// key.
unsafe fn akp_jwk_object(
    alg: &str,
    public: &[u8],
    seed: Option<&Zeroizing<Vec<u8>>>,
) -> Option<*mut perry_runtime::ObjectHeader> {
    let public = b64u(public);
    let seed = seed.map(|seed| Zeroizing::new(b64u(seed)));
    let mut fields: Vec<(&[u8], &str)> = vec![(b"kty", "AKP"), (b"alg", alg), (b"pub", &public)];
    if let Some(seed) = &seed {
        fields.push((b"priv", seed));
    }
    string_fields_object(&fields)
}

/// The `asymmetricKeyType` of a private key that Perry cannot use.
pub(super) unsafe fn js_webcrypto_key_object_unsupported_type(key: f64) -> f64 {
    match key_object(key).and_then(|key| unsupported_key_type(&key.text)) {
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
    let KeyObject {
        text,
        kind,
        asym_type,
    } = key_object_receiver(key.get_nanbox_f64(), "KeyObject.export");
    let key_type = match asym_type {
        1 => "rsa",
        ASYM_RSA_PSS => "rsa-pss",
        ASYM_UNSUPPORTED => unsupported_key_type(&text).unwrap_or_default(),
        ec if crate::crypto::ec_sign::is_ec_asym_type(ec) => "ec",
        _ => "",
    };
    // A refused option throws, which runs no destructor.
    drop(text);
    let encoding =
        crate::crypto::key_encoding::parse_key_encoding(options, "options", kind, key_type);
    // Reading the options can move the key.
    let text = key_object_receiver(key.get_nanbox_f64(), "KeyObject.export").text;
    with_key((text, encoding), |(text, encoding)| {
        encoding.encode(text, kind, asym_type)
    })
    .unwrap_or_else(|refusal| throw_key_refusal(refusal))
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
            Some((key.to_public_key_pem(pkcs8::LineEnding::LF).ok()?, 1))
        }
        (KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss | KeyAlgo::RsaOaep, KeyKind::Private) => {
            let key = RsaPrivateKey::from_pkcs8_der(bytes).ok()?;
            Some((key.to_pkcs8_pem(pkcs8::LineEnding::LF).ok()?.to_string(), 1))
        }
        (KeyAlgo::EcdsaP256 | KeyAlgo::EcdhP256, KeyKind::Public) => {
            let key = P256PublicKey::from_sec1_bytes(bytes).ok()?;
            Some((key.to_public_key_pem(pkcs8::LineEnding::LF).ok()?, 2))
        }
        (KeyAlgo::EcdsaP256 | KeyAlgo::EcdhP256, KeyKind::Private) => {
            let key = P256SecretKey::from_slice(bytes).ok()?;
            Some((key.to_pkcs8_pem(pkcs8::LineEnding::LF).ok()?.to_string(), 2))
        }
        (KeyAlgo::EcdsaP384 | KeyAlgo::EcdhP384, KeyKind::Public) => {
            let key = P384PublicKey::from_sec1_bytes(bytes).ok()?;
            Some((
                key.to_public_key_pem(pkcs8::LineEnding::LF).ok()?,
                ASYM_EC_P384,
            ))
        }
        (KeyAlgo::EcdsaP384 | KeyAlgo::EcdhP384, KeyKind::Private) => {
            let key = P384SecretKey::from_slice(bytes).ok()?;
            Some((
                key.to_pkcs8_pem(pkcs8::LineEnding::LF).ok()?.to_string(),
                ASYM_EC_P384,
            ))
        }
        (KeyAlgo::EcdsaP521 | KeyAlgo::EcdhP521, KeyKind::Public) => {
            let key = P521PublicKey::from_sec1_bytes(bytes).ok()?;
            Some((
                key.to_public_key_pem(pkcs8::LineEnding::LF).ok()?,
                ASYM_EC_P521,
            ))
        }
        (KeyAlgo::EcdsaP521 | KeyAlgo::EcdhP521, KeyKind::Private) => {
            let key = P521SecretKey::from_slice(bytes).ok()?;
            Some((
                key.to_pkcs8_pem(pkcs8::LineEnding::LF).ok()?.to_string(),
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

/// What the KeyObject of an asymmetric CryptoKey holds; `None` for every other
/// value and for an Ed448 or X448 key.
pub(crate) fn crypto_key_object(value: f64) -> Option<KeyObject> {
    let bits = value.to_bits();
    let mat = lookup_crypto_key(strip_ptr(bits))?;
    let kind = match mat.kind {
        KeyKind::Public => KeyObjectKind::Public,
        KeyKind::Private => KeyObjectKind::Private,
        KeyKind::Secret => return None,
    };
    let (text, asym_type) = asymmetric_key_surrogate(mat, &crypto_key_bytes(bits))?;
    Some(KeyObject {
        text: Zeroizing::new(text),
        kind,
        asym_type,
    })
}

/// `crypto.KeyObject.from(cryptoKey)` for **asymmetric** CryptoKeys (#6302).
///
/// The runtime converts a secret key itself; public/private keys need the encoders above, so
/// `native_module_crypto_key_object::key_object_from` routes them here through
/// the WebCrypto dispatch hook. The result is what `createPublicKey()` and
/// `createPrivateKey()` hand back.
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
    // The bytes are gone before the throw, which skips destructors.
    let surrogate = asymmetric_key_surrogate(mat, &crypto_key_bytes(key_bits.to_bits()));
    let (surrogate, asym_type) = surrogate.unwrap_or_else(|| {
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
    let kind = if kind_id == 2 {
        KeyObjectKind::Private
    } else {
        KeyObjectKind::Public
    };
    new_key_object(&Zeroizing::new(surrogate), kind, asym_type)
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
    let Some((bits, exponent)) = lookup_crypto_key(addr).and_then(|mat| {
        rsa_modulus_bits_and_exponent(mat.kind, &crypto_key_bytes(key_bits.to_bits()))
    }) else {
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

/// Adds node's details of an RSA or `rsa-pss` KeyObject to `details`.
pub(super) unsafe fn js_webcrypto_set_rsa_key_details(key: f64, details: f64) -> f64 {
    let undefined = f64::from_bits(JSValue::undefined().bits());
    let Some(held) = key_object(key) else {
        return undefined;
    };
    let (key, params) = if held.asym_type == ASYM_RSA_PSS {
        match rsa_pss::parse_public(&held.text) {
            Some(key) => (key.key, key.params),
            None => return undefined,
        }
    } else {
        match parse_rsa_public_key_pem(&held.text) {
            Some(key) => (key, None),
            None => return undefined,
        }
    };
    drop(held.text);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let details = scope.root_nanbox_f64(details);
    let set = |name: &[u8], value: JSValue| {
        let value = scope.root_nanbox_f64(f64::from_bits(value.bits()));
        let name = new_string(name);
        let object = strip_ptr(details.get_nanbox_f64().to_bits());
        js_object_set_field_by_name(object as *mut _, name, value.get_nanbox_f64());
    };
    let bits = crate::crypto::util::rsa_n(&key).bits();
    set(b"modulusLength", JSValue::number(bits as f64));
    let exponent = crate::crypto::util::rsa_e(&key).to_bytes_be();
    let exponent = exponent
        .iter()
        .fold(0u64, |sum, &byte| (sum << 8) | u64::from(byte));
    let exponent = perry_runtime::bigint::js_bigint_from_u64(exponent);
    set(b"publicExponent", JSValue::bigint_ptr(exponent));
    if let Some(params) = params {
        let text = |text: &str| JSValue::string_ptr(new_string(text.as_bytes()));
        set(b"hashAlgorithm", text(params.digest.name()));
        set(b"mgf1HashAlgorithm", text(params.mask.name()));
        set(b"saltLength", JSValue::number(params.salt as f64));
    }
    undefined
}

#[cfg(test)]
mod rooting_tests {
    use super::*;
    use crate::crypto::util::jwk_rooting_tests::members_survive_moving_collections;

    #[test]
    fn okp_jwk_members_survive_a_moving_collection() {
        use perry_codec::base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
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
