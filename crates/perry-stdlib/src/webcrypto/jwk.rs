use super::key_der::{from_der, has_bare_material, to_der};
use super::*;

use crate::crypto::util::{set_object_string_field, set_object_value_field};

/// `crypto.subtle.importKey("raw", keyBytes, algorithm, extractable, keyUsages)`
/// → Promise<CryptoKey>
///
/// `format == "raw"` only. Supported algorithms:
/// - `{ name: "HMAC", hash: "SHA-256" }` (and SHA-1/384/512)
/// - `"AES-GCM"` or `{ name: "AES-GCM" }` — keyed by 128/192/256-bit
///   bytes; the IV / additionalData come in at encrypt/decrypt time.
///
/// `extractable` and `keyUsages` are stored on the returned key and
/// enforced by later WebCrypto operations.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_webcrypto_import_key(
    format_bits: f64,
    key_bits: f64,
    algo_bits: f64,
    extractable_bits: f64,
    usages_bits: f64,
) -> *mut Promise {
    rejecting(|| {
        import_key(
            format_bits,
            key_bits,
            algo_bits,
            extractable_bits,
            usages_bits,
        )
    })
}

unsafe fn import_key(
    format_bits: f64,
    key_bits: f64,
    algo_bits: f64,
    extractable_bits: f64,
    usages_bits: f64,
) -> *mut Promise {
    let arguments = perry_runtime::gc::RuntimeHandleScope::new();
    let key_bits = arguments.root_nanbox_f64(key_bits);
    let algo_bits = arguments.root_nanbox_f64(algo_bits);
    let usages_bits = arguments.root_nanbox_f64(usages_bits);
    let extractable = bool_from_jsvalue(extractable_bits.to_bits());
    let format = match string_from_jsvalue(format_bits.to_bits()) {
        Some(s) => s,
        None => {
            return reject_with_dom_exception(
                "TypeError",
                "Failed to execute 'importKey' on 'SubtleCrypto': format must be a string",
            );
        }
    };
    let format_lower = format.to_ascii_lowercase();
    if format_lower != "raw"
        && format_lower != "raw-secret"
        && format_lower != "spki"
        && format_lower != "pkcs8"
        && format_lower != "jwk"
        && format_lower != "raw-public"
        && format_lower != "raw-seed"
    {
        return reject_with_dom_exception("NotSupportedError", "Unsupported key format");
    }
    let usages = match key_usages_argument(&usages_bits, "importKey", "5th") {
        Ok(usages) => usages,
        Err(rejection) => return rejection,
    };
    // Algorithm name — accepts string shorthand ("AES-GCM") or
    // `{ name: "..." }` object form.
    let algo_name = match extract_algo_name(algo_bits.get_nanbox_u64()) {
        Some(s) => s,
        None => {
            return reject_with_dom_exception("NotSupportedError", "Unrecognized algorithm name");
        }
    };
    let algo_upper = algo_name.to_ascii_uppercase();
    if (algo_upper == "KMAC128" || algo_upper == "KMAC256") && format_lower == "raw" {
        let message = if algo_upper == "KMAC128" {
            "Unable to import KMAC128 using raw format"
        } else {
            "Unable to import KMAC256 using raw format"
        };
        return reject_with_dom_exception("NotSupportedError", message);
    }
    let bare_material_format = matches!(
        format_lower.as_str(),
        "raw" | "raw-public" | "spki" | "pkcs8" | "jwk"
    );
    let bare_material_kind = || {
        let private = format_lower == "pkcs8"
            || format_lower == "jwk"
                && object_field_string(key_bits.get_nanbox_u64(), b"d").is_some();
        if private {
            KeyKind::Private
        } else {
            KeyKind::Public
        }
    };
    let (key_algo, hash, kind) =
        if algo_upper == "HMAC" && (format_lower == "raw" || format_lower == "jwk") {
            let hash = match extract_hmac_hash(algo_bits.get_nanbox_u64()) {
                Some(h) => h,
                None => return reject_with_dom_exception("OperationError", "The operation failed"),
            };
            (KeyAlgo::Hmac, hash, KeyKind::Secret)
        } else if algo_upper == "HKDF" && format_lower == "raw" {
            let hash = extract_algorithm_hash(algo_bits.get_nanbox_u64(), HashAlgo::Sha256);
            (KeyAlgo::Hkdf, hash, KeyKind::Secret)
        } else if algo_upper == "PBKDF2" && format_lower == "raw" {
            let hash = extract_algorithm_hash(algo_bits.get_nanbox_u64(), HashAlgo::Sha256);
            (KeyAlgo::Pbkdf2, hash, KeyKind::Secret)
        } else if let Some(argon_algo) = argon2_key_algo(&algo_name) {
            if format_lower != "raw-secret" {
                return reject_with_dom_exception(
                    "NotSupportedError",
                    "Unsupported algorithm for the given key format",
                );
            }
            if extractable {
                let message = match argon_algo {
                    KeyAlgo::Argon2d => "Argon2d keys are not extractable",
                    KeyAlgo::Argon2i => "Argon2i keys are not extractable",
                    KeyAlgo::Argon2id => "Argon2id keys are not extractable",
                    _ => unreachable!(),
                };
                return reject_with_dom_exception("SyntaxError", message);
            }
            (argon_algo, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "KMAC128" && format_lower == "jwk" {
            (KeyAlgo::Kmac128, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "KMAC256" && format_lower == "jwk" {
            (KeyAlgo::Kmac256, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "AES-GCM" && (format_lower == "raw" || format_lower == "jwk") {
            // AES-GCM: 128, 192, or 256-bit keys. We accept any length
            // here and let encrypt/decrypt fail loudly on mismatch.
            (KeyAlgo::AesGcm, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "AES-KW" && (format_lower == "raw" || format_lower == "jwk") {
            // AES-KW: RFC 3394 key wrapping key. The wrap/unwrap path only
            // needs the raw bytes plus a registered CryptoKey marker; key
            // length is validated by the AES-KW helper itself.
            (KeyAlgo::AesKw, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "AES-CBC" && (format_lower == "raw" || format_lower == "jwk") {
            (KeyAlgo::AesCbc, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "AES-CTR" && (format_lower == "raw" || format_lower == "jwk") {
            (KeyAlgo::AesCtr, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "CHACHA20-POLY1305" && format_lower == "jwk" {
            (KeyAlgo::ChaCha20Poly1305, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "AES-OCB" && format_lower == "raw" {
            return reject_with_dom_exception(
                "NotSupportedError",
                "Unable to import AES-OCB using raw format",
            );
        } else if algo_upper == "AES-OCB" && format_lower == "jwk" {
            (KeyAlgo::AesOcb, HashAlgo::Sha256, KeyKind::Secret)
        } else if algo_upper == "ECDSA" && bare_material_format {
            let curve = match object_field_string(algo_bits.get_nanbox_u64(), b"namedCurve")
                .and_then(|c| parse_ec_named_curve(&c))
            {
                Some(curve) => curve,
                None => return reject_with_dom_exception("OperationError", "The operation failed"),
            };
            let kind = bare_material_kind();
            (ecdsa_key_algo_for_curve(curve), ec_curve_hash(curve), kind)
        } else if algo_upper == "ECDH" && bare_material_format {
            let curve = match object_field_string(algo_bits.get_nanbox_u64(), b"namedCurve")
                .and_then(|c| parse_ec_named_curve(&c))
            {
                Some(curve) => curve,
                None => return reject_with_dom_exception("OperationError", "The operation failed"),
            };
            let kind = bare_material_kind();
            (ecdh_key_algo_for_curve(curve), HashAlgo::Sha256, kind)
        } else if (algo_upper == "ED25519" || algo_upper == "ED448") && bare_material_format {
            let kind = bare_material_kind();
            let key_algo = if algo_upper == "ED448" {
                KeyAlgo::Ed448
            } else {
                KeyAlgo::Ed25519
            };
            (key_algo, HashAlgo::Sha256, kind)
        } else if (algo_upper == "X25519" || algo_upper == "X448") && bare_material_format {
            let kind = bare_material_kind();
            let key_algo = if algo_upper == "X448" {
                KeyAlgo::X448
            } else {
                KeyAlgo::X25519
            };
            (key_algo, HashAlgo::Sha256, kind)
        } else if let Some(key_algo) = akp_key_algo_from_name(&algo_upper) {
            if format_lower == "spki" || format_lower == "raw-public" {
                (key_algo, HashAlgo::Sha256, KeyKind::Public)
            } else if format_lower == "pkcs8" || format_lower == "raw-seed" {
                (key_algo, HashAlgo::Sha256, KeyKind::Private)
            } else if format_lower == "raw" || format_lower == "raw-secret" {
                let name = akp_algorithm_name(key_algo).unwrap_or("");
                let message = format!("Unable to import {name} using {format_lower} format");
                return reject_with_dom_exception("NotSupportedError", &message);
            } else if format_lower == "jwk" {
                let kind = if object_field_string(key_bits.get_nanbox_u64(), b"priv").is_some() {
                    KeyKind::Private
                } else {
                    KeyKind::Public
                };
                (key_algo, HashAlgo::Sha256, kind)
            } else {
                return reject_with_dom_exception(
                    "NotSupportedError",
                    "Unsupported algorithm for the given key format",
                );
            }
        } else if (algo_upper == "RSA-OAEP"
            || algo_upper == "RSASSA-PKCS1-V1_5"
            || algo_upper == "RSA-PSS")
            && (format_lower == "spki" || format_lower == "pkcs8" || format_lower == "jwk")
        {
            let hash = extract_algorithm_hash(algo_bits.get_nanbox_u64(), HashAlgo::Sha1);
            let kind = if format_lower == "pkcs8"
                || (format_lower != "spki"
                    && object_field_string(key_bits.get_nanbox_u64(), b"d").is_some())
            {
                KeyKind::Private
            } else {
                KeyKind::Public
            };
            let key_algo = match algo_upper.as_str() {
                "RSA-OAEP" => KeyAlgo::RsaOaep,
                "RSASSA-PKCS1-V1_5" => KeyAlgo::RsassaPkcs1,
                "RSA-PSS" => KeyAlgo::RsaPss,
                _ => unreachable!(),
            };
            (key_algo, hash, kind)
        } else {
            return reject_with_dom_exception(
                "NotSupportedError",
                "Unsupported algorithm for the given key format",
            );
        };

    // Of these private keys, the key data is checked before empty usages.
    let empty_allowed = kind == KeyKind::Public || has_bare_material(key_algo);
    let empty_message = if kind == KeyKind::Secret {
        "Usages cannot be empty when importing a secret key."
    } else {
        "Usages cannot be empty when importing a private key."
    };
    let bad_message = match key_algo {
        KeyAlgo::Hmac => "Unsupported key usage for HMAC key",
        KeyAlgo::Argon2d => "Unsupported key usage for a Argon2d key",
        KeyAlgo::Argon2i => "Unsupported key usage for a Argon2i key",
        KeyAlgo::Argon2id => "Unsupported key usage for a Argon2id key",
        KeyAlgo::Kmac128 => "Unsupported key usage for KMAC128 key",
        KeyAlgo::Kmac256 => "Unsupported key usage for KMAC256 key",
        KeyAlgo::MlKem512 => "Unsupported key usage for ML-KEM-512 key",
        KeyAlgo::MlKem768 => "Unsupported key usage for ML-KEM-768 key",
        KeyAlgo::MlKem1024 => "Unsupported key usage for ML-KEM-1024 key",
        KeyAlgo::MlDsa44 => "Unsupported key usage for ML-DSA-44 key",
        KeyAlgo::MlDsa65 => "Unsupported key usage for ML-DSA-65 key",
        KeyAlgo::MlDsa87 => "Unsupported key usage for ML-DSA-87 key",
        KeyAlgo::EcdsaP256 | KeyAlgo::EcdsaP384 | KeyAlgo::EcdsaP521 => {
            "Unsupported key usage for ECDSA key"
        }
        KeyAlgo::EcdhP256 | KeyAlgo::EcdhP384 | KeyAlgo::EcdhP521 => {
            "Unsupported key usage for ECDH key"
        }
        KeyAlgo::Ed25519 => "Unsupported key usage for Ed25519 key",
        KeyAlgo::Ed448 => "Unsupported key usage for Ed448 key",
        KeyAlgo::X25519 => "Unsupported key usage for X25519 key",
        KeyAlgo::X448 => "Unsupported key usage for X448 key",
        _ => "Unsupported key usage for the requested algorithm",
    };
    let usages = match validate_key_usages(
        key_algo,
        kind,
        usages,
        empty_allowed,
        empty_message,
        bad_message,
    ) {
        Ok(u) => u,
        Err((name, message)) => return reject_with_dom_exception(name, message),
    };
    if format_lower == "jwk" && is_akp_key_algo(key_algo) {
        if !jwk_key_ops_match(key_bits.get_nanbox_u64(), key_algo, kind, usages) {
            return reject_with_dom_exception("DataError", "Key operations and usage mismatch");
        }
        let alg = object_field_string(key_bits.get_nanbox_u64(), b"alg");
        if alg.is_some() && alg.as_deref() != akp_algorithm_name(key_algo) {
            return reject_with_dom_exception(
                "DataError",
                "JWK \"alg\" Parameter and algorithm name mismatch",
            );
        }
    }

    if format_lower != "jwk" && !is_buffer_source(key_bits.get_nanbox_f64()) {
        let value = JSValue::from_bits(key_bits.get_nanbox_u64());
        // Web IDL turns the argument into a dictionary first, which a
        // primitive value does not allow.
        let message = if value.is_pointer() || value.is_null() || value.is_undefined() {
            "The \"keyData\" argument must be an instance of BufferSource. Received \
             [Object: null prototype] {}"
        } else {
            "Failed to execute 'importKey' on 'SubtleCrypto': 2nd argument cannot be converted to \
             a dictionary"
        };
        return super::encapsulation::reject_type_error_with_code(message, "ERR_INVALID_ARG_TYPE");
    }

    let mut key_bytes = if format_lower == "jwk" {
        match jwk_import_key_bytes(key_bits.get_nanbox_u64(), key_algo, kind) {
            Some(bytes) => bytes,
            None if matches!(key_algo, KeyAlgo::Kmac128 | KeyAlgo::Kmac256) => {
                return reject_with_dom_exception("DataError", "Invalid keyData");
            }
            None => Vec::new(),
        }
    } else if is_akp_key_algo(key_algo) && format_lower == "raw-public" {
        // The encoded public key; stored as SPKI like every ML-KEM / ML-DSA key.
        akp_public_der_from_bytes(key_algo, &bytes_from_jsvalue(key_bits.get_nanbox_u64()))
            .unwrap_or_default()
    } else if is_akp_key_algo(key_algo) && format_lower == "raw-seed" {
        akp_der_pair_from_seed(key_algo, &bytes_from_jsvalue(key_bits.get_nanbox_u64()))
            .map(|(private_der, _)| private_der)
            .unwrap_or_default()
    } else if has_bare_material(key_algo) && matches!(format_lower.as_str(), "spki" | "pkcs8") {
        let der = zeroize::Zeroizing::new(bytes_from_jsvalue(key_bits.get_nanbox_u64()));
        match from_der(key_algo, kind, &der) {
            Ok(mut material) => std::mem::take(&mut *material),
            Err(message) => return reject_with_dom_exception("DataError", message),
        }
    } else {
        bytes_from_jsvalue(key_bits.get_nanbox_u64())
    };
    if is_akp_key_algo(key_algo) && key_bytes.is_empty() {
        return reject_with_dom_exception("DataError", "Invalid keyData");
    }
    if key_algo == KeyAlgo::ChaCha20Poly1305 && key_bytes.len() != 32 {
        return reject_with_dom_exception("DataError", "Invalid key length");
    }
    if matches!(key_algo, KeyAlgo::Kmac128 | KeyAlgo::Kmac256) && key_bytes.len() < 4 {
        return reject_with_dom_exception("NotSupportedError", "Invalid key length");
    }
    if key_bytes.is_empty()
        && !has_bare_material(key_algo)
        && !matches!(
            key_algo,
            KeyAlgo::Hkdf
                | KeyAlgo::Pbkdf2
                | KeyAlgo::Argon2d
                | KeyAlgo::Argon2i
                | KeyAlgo::Argon2id
                | KeyAlgo::Kmac128
                | KeyAlgo::Kmac256
        )
    {
        return reject_with_dom_exception("DataError", "Key data is empty or could not be read");
    }
    if key_algo == KeyAlgo::AesOcb && !matches!(key_bytes.len(), 16 | 24 | 32) {
        return reject_with_dom_exception("DataError", "Invalid key length");
    }
    if is_ec_key_algo(key_algo) {
        let ok = match (ec_curve_for_key_algo(key_algo), kind) {
            (Some(EcNamedCurve::P256), KeyKind::Public) => {
                P256PublicKey::from_sec1_bytes(&key_bytes).is_ok()
            }
            (Some(EcNamedCurve::P256), _) => P256SecretKey::from_slice(&key_bytes).is_ok(),
            (Some(EcNamedCurve::P384), KeyKind::Public) => {
                P384PublicKey::from_sec1_bytes(&key_bytes).is_ok()
            }
            (Some(EcNamedCurve::P384), _) => P384SecretKey::from_slice(&key_bytes).is_ok(),
            (Some(EcNamedCurve::P521), KeyKind::Public) => {
                P521PublicKey::from_sec1_bytes(&key_bytes).is_ok()
            }
            (Some(EcNamedCurve::P521), _) => P521SecretKey::from_slice(&key_bytes).is_ok(),
            _ => false,
        };
        if !ok {
            return reject_with_dom_exception("DataError", "Invalid keyData");
        }
    }
    if matches!(
        key_algo,
        KeyAlgo::Ed25519 | KeyAlgo::Ed448 | KeyAlgo::X25519 | KeyAlgo::X448
    ) {
        let expected_len = match key_algo {
            KeyAlgo::X448 => 56,
            KeyAlgo::Ed448 => 57,
            _ => 32,
        };
        if key_bytes.len() != expected_len {
            return reject_with_dom_exception("DataError", "Invalid keyData");
        }
        if key_algo == KeyAlgo::Ed25519 {
            let ok = if kind == KeyKind::Private {
                let secret: Option<[u8; 32]> = key_bytes.as_slice().try_into().ok();
                secret
                    .map(|s| ed25519_dalek::SigningKey::from_bytes(&s))
                    .is_some()
            } else {
                let public: Option<[u8; 32]> = key_bytes.as_slice().try_into().ok();
                public
                    .and_then(|p| ed25519_dalek::VerifyingKey::from_bytes(&p).ok())
                    .is_some()
            };
            if !ok {
                return reject_with_dom_exception("DataError", "Invalid keyData");
            }
        } else if key_algo == KeyAlgo::Ed448 {
            let ok = if kind == KeyKind::Private {
                ed448_goldilocks::SigningKey::try_from(key_bytes.as_slice()).is_ok()
            } else {
                let public: Option<[u8; 57]> = key_bytes.as_slice().try_into().ok();
                public
                    .and_then(|p| ed448_goldilocks::VerifyingKey::from_bytes(&p).ok())
                    .is_some()
            };
            if !ok {
                return reject_with_dom_exception("DataError", "Invalid keyData");
            }
        }
    }
    if matches!(
        key_algo,
        KeyAlgo::RsaOaep | KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss
    ) {
        let ok = if kind == KeyKind::Public {
            rsa_public_key_from_spki_der(&key_bytes).is_some()
        } else {
            RsaPrivateKey::from_pkcs8_der(&key_bytes).is_ok()
        };
        if !ok {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
    }
    if is_akp_key_algo(key_algo) {
        let ok = if kind == KeyKind::Public {
            akp_public_bytes_from_der(key_algo, &key_bytes).is_some()
        } else if let Some(mut seed_only) = akp_seed_only_der(key_algo, &key_bytes) {
            // The longer form goes, and is cleared, in place of this one.
            std::mem::swap(&mut key_bytes, &mut *seed_only);
            true
        } else {
            false
        };
        if !ok {
            // A well-formed key of another ML-KEM / ML-DSA parameter set.
            let message = if akp_der_is_some_key(&key_bytes, kind == KeyKind::Public) {
                "Invalid key type"
            } else {
                "Invalid keyData"
            };
            return reject_with_dom_exception("DataError", message);
        }
    }
    if kind == KeyKind::Private && usages == 0 && has_bare_material(key_algo) {
        zeroize::Zeroize::zeroize(&mut key_bytes);
        return reject_with_dom_exception("SyntaxError", empty_message);
    }
    let key = make_crypto_key(
        key_bytes,
        CryptoKeyMaterial::new(key_algo, hash, kind, extractable, usages),
    );
    resolve_with_bits(key)
}

/// `crypto.subtle.exportKey("raw" | "spki" | "pkcs8", key)` → Promise<Uint8Array>.
///
/// An RSA, ML-KEM or ML-DSA key is stored as the SPKI or PKCS#8 it exports; an
/// EC, Ed25519, Ed448, X25519 or X448 key is encoded here.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_webcrypto_export_key(
    format_bits: f64,
    key_bits: f64,
) -> *mut Promise {
    rejecting(|| export_key(format_bits, key_bits))
}

unsafe fn export_key(format_bits: f64, key_bits: f64) -> *mut Promise {
    let format = match string_from_jsvalue(format_bits.to_bits()) {
        Some(s) => s,
        None => {
            return reject_with_dom_exception(
                "TypeError",
                "Failed to execute 'exportKey' on 'SubtleCrypto': format must be a string",
            );
        }
    };
    let format_lower = format.to_ascii_lowercase();
    let key_addr = strip_ptr(key_bits.to_bits());
    let mat = match lookup_crypto_key(key_addr) {
        Some(m) => m,
        None => {
            return reject_with_dom_exception("InvalidAccessError", "Key is not a valid CryptoKey");
        }
    };
    if !mat.extractable {
        return reject_with_dom_exception("InvalidAccessError", "key is not extractable");
    }
    if format_lower == "raw" && mat.algo == KeyAlgo::ChaCha20Poly1305 {
        return reject_with_dom_exception(
            "NotSupportedError",
            "Unable to export ChaCha20-Poly1305 secret key using raw format",
        );
    }
    if format_lower == "raw" && mat.algo == KeyAlgo::AesOcb {
        return reject_with_dom_exception(
            "NotSupportedError",
            "Unable to export AES-OCB secret key using raw format",
        );
    }
    if is_akp_key_algo(mat.algo) {
        if !matches!(
            format_lower.as_str(),
            "raw" | "raw-secret" | "raw-public" | "raw-seed" | "spki" | "pkcs8" | "jwk"
        ) {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let valid_format = match format_lower.as_str() {
            "jwk" => true,
            "spki" | "raw-public" => mat.kind == KeyKind::Public,
            "pkcs8" | "raw-seed" => mat.kind == KeyKind::Private,
            _ => false,
        };
        if !valid_format {
            let name = akp_algorithm_name(mat.algo).unwrap_or("");
            let kind = if mat.kind == KeyKind::Public {
                "public"
            } else {
                "private"
            };
            // A key of the other kind in a format that names one: node reports
            // the kind it wanted. `raw` / `raw-secret` fit neither kind.
            match format_lower.as_str() {
                "spki" | "raw-public" => {
                    return reject_with_dom_exception(
                        "InvalidAccessError",
                        "Key must be a public key",
                    );
                }
                "pkcs8" | "raw-seed" => {
                    return reject_with_dom_exception(
                        "InvalidAccessError",
                        "Key must be a private key",
                    );
                }
                _ => {}
            }
            let message = format!("Unable to export {name} {kind} key using {format_lower} format");
            return reject_with_dom_exception("NotSupportedError", &message);
        }
        let key_bytes = crypto_key_bytes(key_bits.to_bits());
        let exported = match format_lower.as_str() {
            "jwk" => {
                let obj = match akp_jwk_export_object(&key_bytes, mat) {
                    Some(o) => o,
                    None => {
                        return reject_with_dom_exception("OperationError", "The operation failed");
                    }
                };
                return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
            }
            "raw-public" => {
                akp_public_bytes_from_der(mat.algo, &key_bytes).map(zeroize::Zeroizing::new)
            }
            "raw-seed" => akp_private_seed_and_public_from_der(mat.algo, &key_bytes)
                .map(|(seed, _)| zeroize::Zeroizing::new(seed)),
            _ => Some(key_bytes),
        };
        return match exported {
            Some(bytes) => resolve_with_bytes(&bytes),
            None => reject_with_dom_exception("OperationError", "The operation failed"),
        };
    }
    if has_bare_material(mat.algo) {
        let needs = match format_lower.as_str() {
            "raw" | "raw-public" | "spki" => Some((KeyKind::Public, "Key must be a public key")),
            "pkcs8" => Some((KeyKind::Private, "Key must be a private key")),
            _ => None,
        };
        if let Some((kind, message)) = needs {
            if mat.kind != kind {
                return reject_with_dom_exception("InvalidAccessError", message);
            }
            let material = crypto_key_bytes(key_bits.to_bits());
            if format_lower.starts_with("raw") {
                return resolve_with_bytes(&material);
            }
            return match to_der(mat.algo, kind, &material) {
                Some(der) => resolve_with_bytes(&der),
                None => reject_with_dom_exception("OperationError", "The operation failed"),
            };
        }
    }
    if format_lower == "raw" && mat.kind == KeyKind::Private {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    if format_lower == "raw" && matches!(mat.algo, KeyAlgo::Kmac128 | KeyAlgo::Kmac256) {
        let name = if mat.algo == KeyAlgo::Kmac128 {
            "KMAC128"
        } else {
            "KMAC256"
        };
        let message = format!("Unable to export {name} secret key using raw format");
        return reject_with_dom_exception("NotSupportedError", &message);
    }
    if format_lower == "jwk"
        && mat.kind != KeyKind::Secret
        && !matches!(
            mat.algo,
            KeyAlgo::RsaOaep
                | KeyAlgo::RsassaPkcs1
                | KeyAlgo::RsaPss
                | KeyAlgo::EcdsaP256
                | KeyAlgo::EcdhP256
                | KeyAlgo::EcdsaP384
                | KeyAlgo::EcdhP384
                | KeyAlgo::EcdsaP521
                | KeyAlgo::EcdhP521
                | KeyAlgo::Ed25519
                | KeyAlgo::Ed448
                | KeyAlgo::X25519
                | KeyAlgo::X448
        )
    {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    if format_lower == "spki" && mat.kind != KeyKind::Public {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    if format_lower == "pkcs8" && mat.kind != KeyKind::Private {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    if format_lower != "raw"
        && format_lower != "spki"
        && format_lower != "pkcs8"
        && format_lower != "jwk"
    {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    let key_bytes = crypto_key_bytes(key_bits.to_bits());
    if format_lower == "jwk" {
        if mat.kind == KeyKind::Secret {
            let encoded = b64u(&key_bytes);
            let mut fields: Vec<(&[u8], &str)> = vec![(b"kty", "oct")];
            if mat.algo == KeyAlgo::ChaCha20Poly1305 {
                fields.push((b"alg", "C20P"));
            }
            if mat.algo == KeyAlgo::AesOcb {
                let alg = match aes_ocb_jwk_alg(key_bytes.len()) {
                    Some(alg) => alg,
                    None => {
                        return reject_with_dom_exception("OperationError", "The operation failed");
                    }
                };
                fields.push((b"alg", alg));
            }
            fields.push((b"k", &encoded));
            if mat.algo == KeyAlgo::Kmac128 {
                fields.push((b"alg", "K128"));
            } else if mat.algo == KeyAlgo::Kmac256 {
                fields.push((b"alg", "K256"));
            }
            let Some(obj) = string_fields_object(&fields) else {
                return reject_with_dom_exception("OperationError", "The operation failed");
            };
            return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
        }
        if matches!(
            mat.algo,
            KeyAlgo::RsaOaep | KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss
        ) {
            let obj = match rsa_jwk_export_object(&key_bytes, mat) {
                Some(o) => o,
                None => return reject_with_dom_exception("OperationError", "The operation failed"),
            };
            return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
        }
        if is_ec_key_algo(mat.algo) {
            let obj = match ec_jwk_export_object(&key_bytes, mat) {
                Some(o) => o,
                None => return reject_with_dom_exception("OperationError", "The operation failed"),
            };
            return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
        }
        if matches!(
            mat.algo,
            KeyAlgo::Ed25519 | KeyAlgo::Ed448 | KeyAlgo::X25519 | KeyAlgo::X448
        ) {
            let obj = match okp_jwk_export_object(&key_bytes, mat) {
                Some(o) => o,
                None => return reject_with_dom_exception("OperationError", "The operation failed"),
            };
            return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
        }
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    resolve_with_bytes(&key_bytes)
}

pub(super) unsafe fn jwk_uint_field(obj_bits: u64, name: &[u8]) -> Option<RsaBigUint> {
    let value = object_field_string(obj_bits, name)?;
    b64u_decode_uint(&value)
}

pub(super) fn rsa_jwk_alg(algo: KeyAlgo, hash: HashAlgo) -> &'static str {
    match (algo, hash) {
        (KeyAlgo::RsaOaep, HashAlgo::Sha1) => "RSA-OAEP",
        (KeyAlgo::RsaOaep, HashAlgo::Sha256) => "RSA-OAEP-256",
        (KeyAlgo::RsaOaep, HashAlgo::Sha384) => "RSA-OAEP-384",
        (KeyAlgo::RsaOaep, HashAlgo::Sha512) => "RSA-OAEP-512",
        (KeyAlgo::RsassaPkcs1, HashAlgo::Sha1) => "RS1",
        (KeyAlgo::RsassaPkcs1, HashAlgo::Sha256) => "RS256",
        (KeyAlgo::RsassaPkcs1, HashAlgo::Sha384) => "RS384",
        (KeyAlgo::RsassaPkcs1, HashAlgo::Sha512) => "RS512",
        (KeyAlgo::RsaPss, HashAlgo::Sha1) => "PS1",
        (KeyAlgo::RsaPss, HashAlgo::Sha256) => "PS256",
        (KeyAlgo::RsaPss, HashAlgo::Sha384) => "PS384",
        (KeyAlgo::RsaPss, HashAlgo::Sha512) => "PS512",
        _ => "",
    }
}

pub(super) fn aes_ocb_jwk_alg(key_len: usize) -> Option<&'static str> {
    match key_len {
        16 => Some("A128OCB"),
        24 => Some("A192OCB"),
        32 => Some("A256OCB"),
        _ => None,
    }
}

pub(super) unsafe fn jwk_ec_bytes(
    obj_bits: u64,
    key_algo: KeyAlgo,
    kind: KeyKind,
) -> Option<Vec<u8>> {
    let arguments = perry_runtime::gc::RuntimeHandleScope::new();
    let obj_bits = arguments.root_nanbox_u64(obj_bits);
    let curve = ec_curve_for_key_algo(key_algo)?;
    let kty = object_field_string(obj_bits.get_nanbox_u64(), b"kty")?;
    let crv = object_field_string(obj_bits.get_nanbox_u64(), b"crv")?;
    if kty != "EC" || crv != ec_curve_name(curve) {
        return None;
    }
    let coord_len = ec_curve_private_len(curve);
    if kind == KeyKind::Private {
        let d = object_field_string(obj_bits.get_nanbox_u64(), b"d")?;
        let bytes = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(d.as_bytes())
            .ok()?;
        return if bytes.len() == coord_len {
            Some(bytes)
        } else {
            None
        };
    }
    let x = object_field_string(obj_bits.get_nanbox_u64(), b"x")?;
    let y = object_field_string(obj_bits.get_nanbox_u64(), b"y")?;
    let x_bytes = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(x.as_bytes())
        .ok()?;
    let y_bytes = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(y.as_bytes())
        .ok()?;
    if x_bytes.len() != coord_len || y_bytes.len() != coord_len {
        return None;
    }
    let mut sec1 = Vec::with_capacity(ec_curve_public_len(curve));
    sec1.push(0x04);
    sec1.extend_from_slice(&x_bytes);
    sec1.extend_from_slice(&y_bytes);
    Some(sec1)
}

pub(super) unsafe fn jwk_okp_bytes(
    obj_bits: u64,
    key_algo: KeyAlgo,
    kind: KeyKind,
) -> Option<Vec<u8>> {
    let arguments = perry_runtime::gc::RuntimeHandleScope::new();
    let obj_bits = arguments.root_nanbox_u64(obj_bits);
    let kty = object_field_string(obj_bits.get_nanbox_u64(), b"kty")?;
    let crv = object_field_string(obj_bits.get_nanbox_u64(), b"crv")?;
    let expected_crv = match key_algo {
        KeyAlgo::Ed25519 => "Ed25519",
        KeyAlgo::Ed448 => "Ed448",
        KeyAlgo::X25519 => "X25519",
        KeyAlgo::X448 => "X448",
        _ => return None,
    };
    if kty != "OKP" || crv != expected_crv {
        return None;
    }
    let field = if kind == KeyKind::Private { b"d" } else { b"x" };
    let value = object_field_string(obj_bits.get_nanbox_u64(), field)?;
    let bytes = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(value.as_bytes())
        .ok()?;
    let expected_len = match key_algo {
        KeyAlgo::X448 => 56,
        KeyAlgo::Ed448 => 57,
        _ => 32,
    };
    if bytes.len() == expected_len {
        Some(bytes)
    } else {
        None
    }
}

unsafe fn key_ops_array(usages: u32) -> JSValue {
    let entries = [
        (USAGE_SIGN, "sign"),
        (USAGE_VERIFY, "verify"),
        (USAGE_ENCAPSULATE_KEY, "encapsulateKey"),
        (USAGE_ENCAPSULATE_BITS, "encapsulateBits"),
        (USAGE_DECAPSULATE_KEY, "decapsulateKey"),
        (USAGE_DECAPSULATE_BITS, "decapsulateBits"),
    ];
    let names: Vec<&str> = entries
        .iter()
        .filter(|(bit, _)| usages & bit != 0)
        .map(|&(_, name)| name)
        .collect();
    JSValue::array_ptr(crate::crypto::util::string_array(&names))
}

pub(super) unsafe fn jwk_key_ops_match(
    obj_bits: u64,
    key_algo: KeyAlgo,
    kind: KeyKind,
    requested_usages: u32,
) -> bool {
    // `key_ops` is optional; only a present one constrains the usages.
    let Some(bits) = object_field_bits(obj_bits, b"key_ops") else {
        return true;
    };
    let Some(key_ops) = key_usages_from_jsvalue(bits) else {
        return false;
    };
    key_ops & !supported_usages(key_algo, kind) == 0 && requested_usages & !key_ops == 0
}

pub(super) unsafe fn jwk_akp_bytes(
    obj_bits: u64,
    key_algo: KeyAlgo,
    kind: KeyKind,
) -> Option<Vec<u8>> {
    let arguments = perry_runtime::gc::RuntimeHandleScope::new();
    let obj_bits = arguments.root_nanbox_u64(obj_bits);
    let kty = object_field_string(obj_bits.get_nanbox_u64(), b"kty")?;
    if kty != "AKP" {
        return None;
    }
    let alg = object_field_string(obj_bits.get_nanbox_u64(), b"alg")?;
    if alg != akp_algorithm_name(key_algo)? {
        return None;
    }
    let public_value = object_field_string(obj_bits.get_nanbox_u64(), b"pub")?;
    let public_bytes = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(public_value.as_bytes())
        .ok()?;
    if kind == KeyKind::Public {
        return akp_public_der_from_bytes(key_algo, &public_bytes);
    }

    let private_value = object_field_string(obj_bits.get_nanbox_u64(), b"priv")?;
    let seed_bytes = perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(private_value.as_bytes())
        .ok()?;
    let (private_der, public_der) = akp_der_pair_from_seed(key_algo, &seed_bytes)?;
    let derived_public = akp_public_bytes_from_der(key_algo, &public_der)?;
    if derived_public == public_bytes {
        Some(private_der)
    } else {
        None
    }
}

pub(super) unsafe fn jwk_import_key_bytes(
    obj_bits: u64,
    key_algo: KeyAlgo,
    kind: KeyKind,
) -> Option<Vec<u8>> {
    let arguments = perry_runtime::gc::RuntimeHandleScope::new();
    let obj_bits = arguments.root_nanbox_u64(obj_bits);
    let kty = object_field_string(obj_bits.get_nanbox_u64(), b"kty")?;
    if is_ec_key_algo(key_algo) {
        return jwk_ec_bytes(obj_bits.get_nanbox_u64(), key_algo, kind);
    }
    if matches!(
        key_algo,
        KeyAlgo::Ed25519 | KeyAlgo::Ed448 | KeyAlgo::X25519 | KeyAlgo::X448
    ) {
        return jwk_okp_bytes(obj_bits.get_nanbox_u64(), key_algo, kind);
    }
    if is_akp_key_algo(key_algo) {
        return jwk_akp_bytes(obj_bits.get_nanbox_u64(), key_algo, kind);
    }
    if matches!(
        key_algo,
        KeyAlgo::Hmac
            | KeyAlgo::Kmac128
            | KeyAlgo::Kmac256
            | KeyAlgo::AesGcm
            | KeyAlgo::AesKw
            | KeyAlgo::AesCbc
            | KeyAlgo::AesCtr
            | KeyAlgo::ChaCha20Poly1305
            | KeyAlgo::AesOcb
    ) {
        if kty != "oct" {
            return None;
        }
        if let Some(alg) = object_field_string(obj_bits.get_nanbox_u64(), b"alg") {
            let expected_alg = match key_algo {
                KeyAlgo::Kmac128 => Some("K128"),
                KeyAlgo::Kmac256 => Some("K256"),
                _ => None,
            };
            if let Some(expected) = expected_alg
                && alg != expected
            {
                return None;
            }
        }
        let k = object_field_string(obj_bits.get_nanbox_u64(), b"k")?;
        let decoded =
            perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(k.as_bytes());
        let bytes = if matches!(key_algo, KeyAlgo::Kmac128 | KeyAlgo::Kmac256) {
            decoded.unwrap_or_default()
        } else {
            decoded.ok()?
        };
        if key_algo == KeyAlgo::AesOcb
            && let Some(alg) = object_field_string(obj_bits.get_nanbox_u64(), b"alg")
            && let Some(expected) = aes_ocb_jwk_alg(bytes.len())
            && alg != expected
        {
            return None;
        }
        return Some(bytes);
    }
    if !matches!(
        key_algo,
        KeyAlgo::RsaOaep | KeyAlgo::RsassaPkcs1 | KeyAlgo::RsaPss
    ) || kty != "RSA"
    {
        return None;
    }
    let n = jwk_uint_field(obj_bits.get_nanbox_u64(), b"n")?;
    let e = jwk_uint_field(obj_bits.get_nanbox_u64(), b"e")?;
    if kind == KeyKind::Private {
        let d = jwk_uint_field(obj_bits.get_nanbox_u64(), b"d")?;
        let p = jwk_uint_field(obj_bits.get_nanbox_u64(), b"p")?;
        let q = jwk_uint_field(obj_bits.get_nanbox_u64(), b"q")?;
        let private_key = rsa_private_key_from_components(&n, &e, &d, &[&p, &q])?;
        let der = private_key.to_pkcs8_der().ok()?;
        Some(der.as_bytes().to_vec())
    } else {
        let public_key = rsa_public_key(n, e)?;
        let der = public_key.to_public_key_der().ok()?;
        Some(der.as_bytes().to_vec())
    }
}

fn b64u(bytes: &[u8]) -> String {
    perry_codec::base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

pub(super) unsafe fn rsa_jwk_export_object(
    key_bytes: &[u8],
    mat: CryptoKeyMaterial,
) -> Option<*mut perry_runtime::ObjectHeader> {
    let alg = rsa_jwk_alg(mat.algo, mat.hash);
    if mat.kind == KeyKind::Public {
        let public_key = rsa_public_key_from_spki_der(key_bytes)?;
        let n = b64u_uint(&rsa_n(&public_key));
        let e = b64u_uint(&rsa_e(&public_key));
        return string_fields_object(&[(b"kty", "RSA"), (b"alg", alg), (b"n", &n), (b"e", &e)]);
    }

    let private_key = RsaPrivateKey::from_pkcs8_der(key_bytes).ok()?;
    let parts = crate::crypto::util::rsa_private_jwk_parts(&private_key)?;
    string_fields_object(&[
        (b"kty", "RSA"),
        (b"alg", alg),
        (b"n", &b64u_uint(&rsa_n(&private_key))),
        (b"e", &b64u_uint(&rsa_e(&private_key))),
        (b"d", &b64u_uint(&parts.d)),
        (b"p", &b64u_uint(&parts.p)),
        (b"q", &b64u_uint(&parts.q)),
        (b"dp", &b64u_uint(&parts.dp)),
        (b"dq", &b64u_uint(&parts.dq)),
        (b"qi", &b64u_uint(&parts.qi)),
    ])
}

pub(super) unsafe fn okp_jwk_export_object(
    key_bytes: &[u8],
    mat: CryptoKeyMaterial,
) -> Option<*mut perry_runtime::ObjectHeader> {
    let expected_len = match mat.algo {
        KeyAlgo::X448 => 56,
        KeyAlgo::Ed448 => 57,
        _ => 32,
    };
    if key_bytes.len() != expected_len {
        return None;
    }
    let crv = match mat.algo {
        KeyAlgo::Ed25519 => "Ed25519",
        KeyAlgo::Ed448 => "Ed448",
        KeyAlgo::X25519 => "X25519",
        KeyAlgo::X448 => "X448",
        _ => return None,
    };
    let public_bytes = if mat.kind == KeyKind::Private {
        super::public_key::okp_public_bytes(mat.algo, key_bytes)?
    } else {
        key_bytes.to_vec()
    };
    let x = b64u(&public_bytes);
    let d = (mat.kind == KeyKind::Private).then(|| b64u(key_bytes));
    let mut fields: Vec<(&[u8], &str)> = vec![(b"kty", "OKP"), (b"crv", crv), (b"x", &x)];
    if let Some(d) = &d {
        fields.push((b"d", d));
    }
    string_fields_object(&fields)
}

pub(super) unsafe fn akp_jwk_export_object(
    key_bytes: &[u8],
    mat: CryptoKeyMaterial,
) -> Option<*mut perry_runtime::ObjectHeader> {
    let alg = akp_algorithm_name(mat.algo)?;
    let (public_bytes, private_seed) = if mat.kind == KeyKind::Private {
        let (seed, public) = akp_private_seed_and_public_from_der(mat.algo, key_bytes)?;
        (public, Some(seed))
    } else {
        (akp_public_bytes_from_der(mat.algo, key_bytes)?, None)
    };

    let obj = js_object_alloc(0, if private_seed.is_some() { 6 } else { 5 });
    if obj.is_null() {
        return None;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    // Allocates, so it runs before the object's address is read.
    let key_ops = f64::from_bits(key_ops_array(mat.usages).bits());
    set_object_value_field(obj.get_raw_mut_ptr(), b"key_ops", key_ops);
    let ext = f64::from_bits(JSValue::bool(mat.extractable).bits());
    set_object_value_field(obj.get_raw_mut_ptr(), b"ext", ext);
    set_object_string_field(obj.get_raw_mut_ptr(), b"kty", "AKP");
    set_object_string_field(obj.get_raw_mut_ptr(), b"alg", alg);
    set_object_string_field(obj.get_raw_mut_ptr(), b"pub", &b64u(&public_bytes));
    if let Some(seed) = private_seed {
        set_object_string_field(obj.get_raw_mut_ptr(), b"priv", &b64u(&seed));
    }
    Some(obj.get_raw_mut_ptr())
}

pub(super) unsafe fn ec_jwk_export_object(
    key_bytes: &[u8],
    mat: CryptoKeyMaterial,
) -> Option<*mut perry_runtime::ObjectHeader> {
    let curve = ec_curve_for_key_algo(mat.algo)?;
    let (public_bytes, private_d) = match (curve, mat.kind) {
        (_, KeyKind::Private) => (
            super::public_key::ec_public_point(curve, key_bytes)?,
            Some(key_bytes.to_vec()),
        ),
        (EcNamedCurve::P256, _) => {
            let public = P256PublicKey::from_sec1_bytes(key_bytes).ok()?;
            (public.to_sec1_point(false).as_bytes().to_vec(), None)
        }
        (EcNamedCurve::P384, _) => {
            let public = P384PublicKey::from_sec1_bytes(key_bytes).ok()?;
            (public.to_sec1_point(false).as_bytes().to_vec(), None)
        }
        (EcNamedCurve::P521, _) => {
            let public = P521PublicKey::from_sec1_bytes(key_bytes).ok()?;
            (public.to_sec1_point(false).as_bytes().to_vec(), None)
        }
    };
    let coord_len = ec_curve_private_len(curve);
    if public_bytes.len() != ec_curve_public_len(curve) || public_bytes[0] != 0x04 {
        return None;
    }
    let x = b64u(&public_bytes[1..1 + coord_len]);
    let y = b64u(&public_bytes[1 + coord_len..1 + 2 * coord_len]);
    let d = private_d.map(|d| b64u(&d));
    let mut fields: Vec<(&[u8], &str)> = vec![
        (b"kty", "EC"),
        (b"crv", ec_curve_name(curve)),
        (b"x", &x),
        (b"y", &y),
    ];
    if let Some(d) = &d {
        fields.push((b"d", d));
    }
    string_fields_object(&fields)
}

/// Extract the algorithm name from a `string | { name }` argument.
/// Used by importKey / encrypt / decrypt where jose passes the shorthand
/// `"AES-GCM"` to importKey but a full `{ name: "AES-GCM", iv: ... }`
/// at encrypt time.
pub(super) unsafe fn extract_algo_name(bits: u64) -> Option<String> {
    if let Some(s) = string_from_jsvalue(bits) {
        return Some(s);
    }
    let name_val = object_field_value(bits, b"name");
    string_from_jsvalue(name_val.bits())
}

#[cfg(test)]
mod rooting_tests {
    use super::*;
    use crate::crypto::util::jwk_rooting_tests::members_survive_moving_collections;

    type Members = Vec<(&'static [u8], String)>;
    type Builder = unsafe fn(&[u8], CryptoKeyMaterial) -> Option<*mut perry_runtime::ObjectHeader>;

    fn exports(build: Builder, algo: KeyAlgo, kind: KeyKind, key: Vec<u8>, expected: Members) {
        let mat = CryptoKeyMaterial::new(algo, HashAlgo::Sha256, kind, true, USAGE_SIGN);
        members_survive_moving_collections(move || unsafe { build(&key, mat) }, expected);
    }

    #[test]
    fn rsa_export_survives_a_moving_collection() {
        let key = crate::crypto::rsa_keygen::generate_rsa_key(1024, 65537).expect("RSA keygen");
        let parts = crate::crypto::util::rsa_private_jwk_parts(&key).expect("two primes");
        let mut expected: Members = vec![
            (b"kty", "RSA".into()),
            (b"alg", "RS256".into()),
            (b"n", b64u_uint(&rsa_n(&key))),
            (b"e", b64u_uint(&rsa_e(&key))),
        ];
        let spki = key.to_public_key().to_public_key_der().unwrap();
        let (build, algo) = (rsa_jwk_export_object as Builder, KeyAlgo::RsassaPkcs1);
        let public = spki.as_bytes().to_vec();
        exports(build, algo, KeyKind::Public, public, expected.clone());
        expected.extend([
            (&b"d"[..], b64u_uint(&parts.d)),
            (b"p", b64u_uint(&parts.p)),
            (b"q", b64u_uint(&parts.q)),
            (b"dp", b64u_uint(&parts.dp)),
            (b"dq", b64u_uint(&parts.dq)),
            (b"qi", b64u_uint(&parts.qi)),
        ]);
        let pkcs8 = key.to_pkcs8_der().unwrap().as_bytes().to_vec();
        exports(build, algo, KeyKind::Private, pkcs8, expected);
    }

    #[test]
    fn ec_export_survives_a_moving_collection() {
        let key = P256SecretKey::from_slice(&[7u8; 32]).unwrap();
        let point = key.public_key().to_sec1_point(false);
        let expected: Members = vec![
            (b"kty", "EC".into()),
            (b"crv", "P-256".into()),
            (b"x", b64u(&point.as_bytes()[1..33])),
            (b"y", b64u(&point.as_bytes()[33..65])),
            (b"d", b64u(&[7u8; 32])),
        ];
        let algo = KeyAlgo::EcdsaP256;
        exports(
            ec_jwk_export_object,
            algo,
            KeyKind::Private,
            vec![7u8; 32],
            expected,
        );
    }

    #[test]
    fn okp_export_survives_a_moving_collection() {
        let public = ed25519_dalek::SigningKey::from_bytes(&[7u8; 32]).verifying_key();
        let expected: Members = vec![
            (b"kty", "OKP".into()),
            (b"crv", "Ed25519".into()),
            (b"x", b64u(public.as_bytes())),
            (b"d", b64u(&[7u8; 32])),
        ];
        let algo = KeyAlgo::Ed25519;
        exports(
            okp_jwk_export_object,
            algo,
            KeyKind::Private,
            vec![7u8; 32],
            expected,
        );
    }

    #[test]
    fn akp_export_survives_a_moving_collection() {
        let algo = KeyAlgo::MlDsa44;
        let (private, public) = akp_der_pair_from_seed(algo, &[7u8; 32]).unwrap();
        let expected: Members = vec![
            (b"kty", "AKP".into()),
            (b"alg", "ML-DSA-44".into()),
            (
                b"pub",
                b64u(&akp_public_bytes_from_der(algo, &public).unwrap()),
            ),
            (b"priv", b64u(&[7u8; 32])),
        ];
        exports(
            akp_jwk_export_object,
            algo,
            KeyKind::Private,
            private,
            expected,
        );
    }
}
