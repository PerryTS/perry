use super::*;

/// The `modulusLength` and `publicExponent` of an `RsaHashedKeyGenParams`,
/// read in Web IDL's order. Throws when one is missing or does not convert.
unsafe fn rsa_key_gen_params(algorithm: &perry_runtime::gc::RuntimeHandle<'_>) -> (u32, Vec<u8>) {
    use perry_runtime::fs::validate::throw_type_error_with_code;

    let member = |name: &str| {
        let value = JSValue::from_bits(algorithm.get_nanbox_u64());
        // The string shorthand has no members.
        let field = if value.is_pointer() {
            let key = perry_runtime::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let object = JSValue::from_bits(algorithm.get_nanbox_u64()).as_pointer();
            perry_runtime::js_object_get_field_by_name(object, key)
        } else {
            JSValue::undefined()
        };
        if field.is_undefined() {
            let message = format!(
                "Failed to normalize algorithm: passed algorithm cannot be converted to \
                 'RsaHashedKeyGenParams' because '{name}' is required in 'RsaHashedKeyGenParams'."
            );
            throw_type_error_with_code(&message, "ERR_MISSING_OPTION");
        }
        field
    };
    let modulus_bits = enforce_range_u32(member("modulusLength"), "modulusLength");
    let exponent = member("publicExponent");
    let is_uint8_array =
        perry_runtime::object::js_util_types_is_uint8_array(f64::from_bits(exponent.bits()));
    if !JSValue::from_bits(is_uint8_array.to_bits()).as_bool() {
        throw_type_error_with_code(
            "Failed to normalize algorithm: publicExponent in passed algorithm is not an \
             Uint8Array object.",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    (modulus_bits, bytes_from_jsvalue(exponent.bits()))
}

/// Web IDL's `[EnforceRange] unsigned long`.
unsafe fn enforce_range_u32(value: JSValue, name: &str) -> u32 {
    use perry_runtime::fs::validate::throw_type_error_with_code;

    let fail = |problem: &str, code: &'static str| -> ! {
        let message =
            format!("Failed to normalize algorithm: {name} in passed algorithm {problem}.");
        throw_type_error_with_code(&message, code)
    };
    let number = f64::from_bits(value.bits());
    if value.is_bigint() {
        fail(
            "is a BigInt and cannot be converted to a number",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    if perry_runtime::symbol::js_is_symbol(number) != 0 {
        fail(
            "is a Symbol and cannot be converted to a number",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let number = perry_runtime::builtins::js_number_coerce(number);
    if !number.is_finite() {
        fail("is not a finite number", "ERR_INVALID_ARG_TYPE");
    }
    let number = number.trunc();
    if !(0.0..=f64::from(u32::MAX)).contains(&number) {
        fail(
            "is outside the expected range of 0 to 4294967295",
            "ERR_OUT_OF_RANGE",
        );
    }
    number as u32
}

/// Generates the key, or returns the message of the OperationError.
fn generate_web_rsa_key(
    modulus_bits: u32,
    public_exponent: &[u8],
) -> Result<RsaPrivateKey, &'static str> {
    if modulus_bits < 512 {
        return Err("algorithm.modulusLength must be at least 512");
    }
    // A big-endian BigInteger, with any number of leading zeros.
    let zeros = public_exponent
        .iter()
        .take_while(|byte| **byte == 0)
        .count();
    let digits = &public_exponent[zeros..];
    if digits.len() > 4 {
        return Err("algorithm.publicExponent must fit in an unsigned 32-bit integer");
    }
    let exponent = digits
        .iter()
        .fold(0, |value, byte| value << 8 | u32::from(*byte));
    if exponent < 3 {
        return Err("algorithm.publicExponent must be at least 3");
    }
    if exponent % 2 == 0 {
        return Err("algorithm.publicExponent must be odd");
    }
    crate::crypto::rsa_keygen::generate_rsa_key(modulus_bits, exponent)
        .map_err(|_| "The operation failed for an operation-specific reason")
}

/// `crypto.subtle.generateKey(algorithm, extractable, keyUsages)` →
/// Promise<CryptoKey>
///
/// Supported `algorithm` shapes:
/// - `{ name: "AES-GCM", length: 128 | 192 | 256 }` — generates a random
///   AES key.
/// - String shorthand `"AES-GCM"` defaults to 256-bit per the WebCrypto
///   convention (jose's `generateSecret('A256GCM')` reaches this).
/// - `{ name: "ECDSA", namedCurve: "P-256" | "P-384" | "P-521" }` — returns a
///   `{ publicKey, privateKey }` CryptoKeyPair that can be used by
///   `subtle.sign` / `subtle.verify`.
///
/// `extractable` and `keyUsages` are preserved on the returned
/// CryptoKey metadata and enforced by later WebCrypto operations.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_webcrypto_generate_key(
    algo_bits: f64,
    extractable_bits: f64,
    usages_bits: f64,
) -> *mut Promise {
    let extractable = bool_from_jsvalue(extractable_bits.to_bits());
    let algo_name = match extract_algo_name(algo_bits.to_bits()) {
        Some(s) => s,
        None => {
            return reject_with_dom_exception("NotSupportedError", "Unrecognized algorithm name")
        }
    };
    let algo_upper = algo_name.to_ascii_uppercase();
    let algo_is_string = string_from_jsvalue(algo_bits.to_bits()).is_some();
    if algo_upper == "RSA-OAEP" || algo_upper == "RSASSA-PKCS1-V1_5" || algo_upper == "RSA-PSS" {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let algo = scope.root_nanbox_f64(algo_bits);
        let usages = scope.root_nanbox_f64(usages_bits);
        let (modulus_bits, public_exponent) =
            match perry_runtime::exception::catch_js_throw(|| rsa_key_gen_params(&algo)) {
                Ok(params) => params,
                Err(error) => return perry_runtime::js_promise_rejected(error),
            };
        let hash = extract_algorithm_hash(algo.get_nanbox_f64().to_bits(), HashAlgo::Sha1);
        let key_algo = match algo_upper.as_str() {
            "RSA-OAEP" => KeyAlgo::RsaOaep,
            "RSASSA-PKCS1-V1_5" => KeyAlgo::RsassaPkcs1,
            "RSA-PSS" => KeyAlgo::RsaPss,
            _ => unreachable!(),
        };
        let (private_usages, public_usages) = match validate_key_pair_usages(
            key_algo,
            usages.get_nanbox_f64().to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for the requested algorithm",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let private_key = match generate_web_rsa_key(modulus_bits, &public_exponent) {
            Ok(k) => k,
            Err(message) => return reject_with_dom_exception("OperationError", message),
        };
        let public_key = RsaPublicKey::from(&private_key);
        let private_der = match private_key.to_pkcs8_der() {
            Ok(der) => der.as_bytes().to_vec(),
            Err(_) => return reject_with_dom_exception("OperationError", "The operation failed"),
        };
        let public_der = match public_key.to_public_key_der() {
            Ok(der) => der.as_bytes().to_vec(),
            Err(_) => return reject_with_dom_exception("OperationError", "The operation failed"),
        };

        let private_buf = alloc_crypto_key_from_slice(&private_der);
        if private_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                hash,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        let private_value = scope.root_nanbox_u64(JSValue::pointer(private_buf.cast()).bits());
        let public_buf = alloc_crypto_key_from_slice(&public_der);
        if public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(key_algo, hash, KeyKind::Public, true, public_usages),
        );
        let public_value = scope.root_nanbox_u64(JSValue::pointer(public_buf.cast()).bits());

        let pair = js_object_alloc(0, 2);
        if pair.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let pair = scope.root_raw_mut_ptr(pair);
        for (name, value) in [
            (&b"publicKey"[..], public_value),
            (b"privateKey", private_value),
        ] {
            let key = perry_runtime::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            js_object_set_field_by_name(pair.get_raw_mut_ptr(), key, value.get_nanbox_f64());
        }
        let pair = pair.get_raw_mut_ptr::<perry_runtime::ObjectHeader>();
        return resolve_with_bits(JSValue::pointer(pair.cast()).bits());
    }
    if algo_upper == "ED25519" {
        let (private_usages, public_usages) = match validate_key_pair_usages(
            KeyAlgo::Ed25519,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for the requested algorithm",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let mut seed = [0u8; 32];
        rand_core_06::OsRng.fill_bytes(&mut seed);
        let signing_key = ed25519_dalek::SigningKey::from_bytes(&seed);
        let public_bytes = signing_key.verifying_key().to_bytes();

        let private_buf = alloc_crypto_key_from_slice(&seed);
        let public_buf = alloc_crypto_key_from_slice(&public_bytes);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::Ed25519,
                HashAlgo::Sha256,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::Ed25519,
                HashAlgo::Sha256,
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }
    if algo_upper == "ED448" {
        let (private_usages, public_usages) = match validate_key_pair_usages(
            KeyAlgo::Ed448,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for an Ed448 key",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let mut seed = [0u8; 57];
        rand_core_06::OsRng.fill_bytes(&mut seed);
        let signing_key = match ed448_goldilocks::SigningKey::try_from(seed.as_slice()) {
            Ok(k) => k,
            Err(_) => return reject_with_dom_exception("OperationError", "The operation failed"),
        };
        let public_bytes = signing_key.verifying_key().to_bytes().to_vec();

        let private_buf = alloc_crypto_key_from_slice(&seed);
        let public_buf = alloc_crypto_key_from_slice(&public_bytes);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::Ed448,
                HashAlgo::Sha256,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::Ed448,
                HashAlgo::Sha256,
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }
    if algo_upper == "X25519" {
        let (private_usages, public_usages) = match validate_key_pair_usages(
            KeyAlgo::X25519,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for the requested algorithm",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let mut seed = [0u8; 32];
        rand_core_06::OsRng.fill_bytes(&mut seed);
        let private_key = x25519_dalek::StaticSecret::from(seed);
        let public_key = x25519_dalek::PublicKey::from(&private_key);
        let private_bytes = private_key.to_bytes();
        let public_bytes = public_key.to_bytes();

        let private_buf = alloc_crypto_key_from_slice(&private_bytes);
        let public_buf = alloc_crypto_key_from_slice(&public_bytes);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::X25519,
                HashAlgo::Sha256,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::X25519,
                HashAlgo::Sha256,
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }
    if let Some(key_algo) = akp_key_algo_from_name(&algo_upper) {
        let bad_message = match key_algo {
            KeyAlgo::MlKem512 => "Unsupported key usage for a ML-KEM-512 key",
            KeyAlgo::MlKem768 => "Unsupported key usage for a ML-KEM-768 key",
            KeyAlgo::MlKem1024 => "Unsupported key usage for a ML-KEM-1024 key",
            KeyAlgo::MlDsa44 => "Unsupported key usage for ML-DSA-44 key",
            KeyAlgo::MlDsa65 => "Unsupported key usage for ML-DSA-65 key",
            KeyAlgo::MlDsa87 => "Unsupported key usage for ML-DSA-87 key",
            _ => unreachable!(),
        };
        let (private_usages, public_usages) = match validate_key_pair_usages(
            key_algo,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            bad_message,
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        if private_usages == 0 {
            return reject_with_dom_exception(
                "SyntaxError",
                "Usages cannot be empty when creating a key.",
            );
        }

        let mut seed = [0u8; 64];
        rand_core_06::OsRng.fill_bytes(&mut seed);
        let seed = &seed[..akp_seed_len(key_algo)];
        let (private_der, public_der) = match akp_der_pair_from_seed(key_algo, seed) {
            Some(pair) => pair,
            None => return reject_with_dom_exception("OperationError", "The operation failed"),
        };

        let private_buf = alloc_crypto_key_from_slice(&private_der);
        let public_buf = alloc_crypto_key_from_slice(&public_der);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                HashAlgo::Sha256,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                HashAlgo::Sha256,
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }
    if algo_upper == "X448" {
        let (private_usages, public_usages) = match validate_key_pair_usages(
            KeyAlgo::X448,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for the requested algorithm",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let mut seed = [0u8; 56];
        rand_core_06::OsRng.fill_bytes(&mut seed);
        let private_key = x448::StaticSecret::from(seed);
        let public_key = x448::PublicKey::from(&private_key);
        let private_bytes = private_key.as_bytes().to_vec();
        let public_bytes = public_key.as_bytes().to_vec();

        let private_buf = alloc_crypto_key_from_slice(&private_bytes);
        let public_buf = alloc_crypto_key_from_slice(&public_bytes);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::X448,
                HashAlgo::Sha256,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::X448,
                HashAlgo::Sha256,
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }
    if algo_upper == "ECDH" {
        let curve = match object_field_string(algo_bits.to_bits(), b"namedCurve")
            .and_then(|c| parse_ec_named_curve(&c))
        {
            Some(curve) => curve,
            None => return reject_with_dom_exception("OperationError", "The operation failed"),
        };
        let key_algo = ecdh_key_algo_for_curve(curve);
        let (private_usages, public_usages) = match validate_key_pair_usages(
            key_algo,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for the requested algorithm",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let (private_bytes, public_bytes) = match generate_ecdh_key_pair_bytes(curve) {
            Some(pair) => pair,
            None => return reject_with_dom_exception("OperationError", "The operation failed"),
        };

        let private_buf = alloc_crypto_key_from_slice(&private_bytes);
        let public_buf = alloc_crypto_key_from_slice(&public_bytes);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                HashAlgo::Sha256,
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                HashAlgo::Sha256,
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }
    if algo_upper == "ECDSA" {
        let curve = match object_field_string(algo_bits.to_bits(), b"namedCurve")
            .and_then(|c| parse_ec_named_curve(&c))
        {
            Some(curve) => curve,
            None => return reject_with_dom_exception("OperationError", "The operation failed"),
        };
        let key_algo = ecdsa_key_algo_for_curve(curve);
        let (private_usages, public_usages) = match validate_key_pair_usages(
            key_algo,
            usages_bits.to_bits(),
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for the requested algorithm",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let (private_bytes, public_bytes) = match generate_ecdsa_key_pair_bytes(curve) {
            Some(pair) => pair,
            None => return reject_with_dom_exception("OperationError", "The operation failed"),
        };

        let private_buf = alloc_crypto_key_from_slice(&private_bytes);
        let public_buf = alloc_crypto_key_from_slice(&public_bytes);
        if private_buf.is_null() || public_buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            private_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                ec_curve_hash(curve),
                KeyKind::Private,
                extractable,
                private_usages,
            ),
        );
        register_crypto_key(
            public_buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                ec_curve_hash(curve),
                KeyKind::Public,
                true,
                public_usages,
            ),
        );

        let obj = js_object_alloc(0, 2);
        if obj.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let public_key_name = perry_runtime::js_string_from_bytes(b"publicKey".as_ptr(), 9);
        let private_key_name = perry_runtime::js_string_from_bytes(b"privateKey".as_ptr(), 10);
        js_object_set_field_by_name(
            obj,
            public_key_name,
            f64::from_bits(JSValue::pointer(public_buf as *const u8).bits()),
        );
        js_object_set_field_by_name(
            obj,
            private_key_name,
            f64::from_bits(JSValue::pointer(private_buf as *const u8).bits()),
        );
        return resolve_with_bits(JSValue::pointer(obj as *const u8).bits());
    }

    if algo_upper == "HMAC" {
        let hash = match extract_hmac_hash(algo_bits.to_bits()) {
            Some(h) => h,
            None => return reject_with_dom_exception("OperationError", "The operation failed"),
        };
        let usages = match validate_key_usages(
            KeyAlgo::Hmac,
            KeyKind::Secret,
            usages_bits.to_bits(),
            false,
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for an HMAC key",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let bit_len = object_field_number(algo_bits.to_bits(), b"length").unwrap_or(match hash {
            HashAlgo::Sha1 | HashAlgo::Sha256 => 512,
            HashAlgo::Sha384 | HashAlgo::Sha512 => 1024,
        });
        if bit_len == 0 {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        let byte_len = ((bit_len + 7) / 8) as usize;
        let mut key_bytes = vec![0u8; byte_len];
        use rand_core_06::RngCore;
        rand_core_06::OsRng.fill_bytes(&mut key_bytes);
        let buf = alloc_crypto_key_from_slice(&key_bytes);
        if buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            buf as usize,
            CryptoKeyMaterial::new(KeyAlgo::Hmac, hash, KeyKind::Secret, extractable, usages),
        );
        return resolve_with_bits(JSValue::pointer(buf as *const u8).bits());
    }

    if algo_upper == "CHACHA20-POLY1305" {
        let usages = match validate_key_usages(
            KeyAlgo::ChaCha20Poly1305,
            KeyKind::Secret,
            usages_bits.to_bits(),
            false,
            "Usages cannot be empty when creating a key.",
            "Unsupported key usage for a ChaCha20-Poly1305 key",
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        let mut key_bytes = vec![0u8; 32];
        use rand_core_06::RngCore;
        rand_core_06::OsRng.fill_bytes(&mut key_bytes);
        let buf = alloc_crypto_key_from_slice(&key_bytes);
        if buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key(
            buf as usize,
            CryptoKeyMaterial::new(
                KeyAlgo::ChaCha20Poly1305,
                HashAlgo::Sha256,
                KeyKind::Secret,
                extractable,
                usages,
            ),
        );
        return resolve_with_bits(JSValue::pointer(buf as *const u8).bits());
    }

    if algo_upper == "KMAC128" || algo_upper == "KMAC256" {
        let key_algo = if algo_upper == "KMAC128" {
            KeyAlgo::Kmac128
        } else {
            KeyAlgo::Kmac256
        };
        let bad_message = if key_algo == KeyAlgo::Kmac128 {
            "Unsupported key usage for KMAC128 key"
        } else {
            "Unsupported key usage for KMAC256 key"
        };
        let default_length = if key_algo == KeyAlgo::Kmac128 {
            128
        } else {
            256
        };
        // Normalize the supplied scalar before usage validation. The optional
        // numeric-field helper drops invalid negatives and string numerals as
        // missing; KmacKeyGenParams must distinguish them from an omitted field.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let algorithm = scope.root_nanbox_f64(algo_bits);
        let key_usages = scope.root_nanbox_f64(usages_bits);
        let bit_len = if algo_is_string {
            default_length
        } else {
            let length_name = perry_runtime::js_string_from_bytes(b"length".as_ptr(), 6);
            let object = strip_ptr(algorithm.get_nanbox_f64().to_bits())
                as *const perry_runtime::ObjectHeader;
            let length = perry_runtime::js_object_get_field_by_name(object, length_name);
            if length.is_undefined() {
                default_length
            } else {
                let numeric =
                    perry_runtime::builtins::js_number_coerce(f64::from_bits(length.bits()))
                        .trunc();
                if !numeric.is_finite() || numeric < 0.0 || numeric > u32::MAX as f64 {
                    let message = b"Failed to normalize algorithm: length in passed algorithm is outside the expected range of 0 to 4294967295.";
                    let message =
                        perry_runtime::js_string_from_bytes(message.as_ptr(), message.len() as u32);
                    let error = perry_runtime::error::js_typeerror_new(message);
                    return perry_runtime::js_promise_rejected(f64::from_bits(
                        JSValue::pointer(error as *const u8).bits(),
                    ));
                }
                numeric as u32
            }
        };
        let usages = match validate_key_usages(
            key_algo,
            KeyKind::Secret,
            key_usages.get_nanbox_f64().to_bits(),
            true,
            "Usages cannot be empty when creating a key.",
            bad_message,
        ) {
            Ok(u) => u,
            Err((name, message)) => return reject_with_dom_exception(name, message),
        };
        if bit_len < 32 || bit_len % 8 != 0 {
            return reject_with_dom_exception("NotSupportedError", "Invalid key length");
        }
        if usages == 0 {
            return reject_with_dom_exception(
                "SyntaxError",
                "Usages cannot be empty when creating a key.",
            );
        }
        let mut key_bytes = vec![0u8; bit_len.div_ceil(8) as usize];
        use rand_core_06::RngCore;
        rand_core_06::OsRng.fill_bytes(&mut key_bytes);
        if bit_len % 8 != 0 {
            if let Some(last) = key_bytes.last_mut() {
                *last &= 0xFF << (8 - bit_len % 8);
            }
        }
        let buf = alloc_crypto_key_from_slice(&key_bytes);
        if buf.is_null() {
            return reject_with_dom_exception("OperationError", "The operation failed");
        }
        register_crypto_key_with_bit_length(
            buf as usize,
            CryptoKeyMaterial::new(
                key_algo,
                HashAlgo::Sha256,
                KeyKind::Secret,
                extractable,
                usages,
            ),
            bit_len,
        );
        return resolve_with_bits(JSValue::pointer(buf as *const u8).bits());
    }

    if algo_upper != "AES-GCM"
        && algo_upper != "AES-KW"
        && algo_upper != "AES-CBC"
        && algo_upper != "AES-CTR"
        && algo_upper != "AES-OCB"
    {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    // Read `length` from the algorithm object; default to 256 for the
    // string-shorthand form.
    let key_algo = if algo_upper == "AES-CBC" {
        KeyAlgo::AesCbc
    } else if algo_upper == "AES-CTR" {
        KeyAlgo::AesCtr
    } else if algo_upper == "AES-KW" {
        KeyAlgo::AesKw
    } else if algo_upper == "AES-OCB" {
        KeyAlgo::AesOcb
    } else {
        KeyAlgo::AesGcm
    };
    if algo_upper == "AES-OCB" && algo_is_string {
        return reject_with_dom_exception(
            "TypeError",
            "Failed to normalize algorithm: length is required",
        );
    }
    let usages = match validate_key_usages(
        key_algo,
        KeyKind::Secret,
        usages_bits.to_bits(),
        false,
        "Usages cannot be empty when creating a key.",
        "Unsupported key usage for the requested algorithm",
    ) {
        Ok(u) => u,
        Err((name, message)) => return reject_with_dom_exception(name, message),
    };
    let length = match object_field_number(algo_bits.to_bits(), b"length") {
        Some(length) => length,
        None if algo_upper == "AES-OCB" => {
            return reject_with_dom_exception(
                "TypeError",
                "Failed to normalize algorithm: length is required",
            )
        }
        None => 256,
    };
    let byte_len = match (algo_upper.as_str(), length) {
        (_, 128) => 16,
        ("AES-GCM" | "AES-KW" | "AES-CBC" | "AES-CTR" | "AES-OCB", 192) => 24,
        (_, 256) => 32,
        _ => return reject_with_dom_exception("OperationError", "The operation failed"),
    };
    // Pull cryptographically strong random bytes for the key.
    let mut key_bytes = vec![0u8; byte_len];
    use rand_core_06::RngCore;
    rand_core_06::OsRng.fill_bytes(&mut key_bytes);

    // Allocate the CryptoKey-shaped buffer and register the requested
    // WebCrypto algorithm so later operations can validate it.
    let buf = alloc_crypto_key_from_slice(&key_bytes);
    if buf.is_null() {
        return reject_with_dom_exception("OperationError", "The operation failed");
    }
    register_crypto_key(
        buf as usize,
        CryptoKeyMaterial::new(
            key_algo,
            HashAlgo::Sha256,
            KeyKind::Secret,
            extractable,
            usages,
        ),
    );
    let val = JSValue::pointer(buf as *const u8).bits();
    resolve_with_bits(val)
}
