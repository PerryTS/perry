//! `crypto.diffieHellman(options[, callback])`.
use super::*;
use perry_runtime::fs::validate::{throw_error_with_code, throw_type_error_with_code};
use perry_runtime::validators::{
    throw_invalid_arg_type, throw_invalid_arg_value, validate_function, validate_object,
};

/// The message and code of a derivation OpenSSL refuses.
type Refused = (&'static str, &'static str);

enum KeyError {
    /// The kind of KeyObject passed as a private key.
    PrivateKind(&'static str),
    /// A secret KeyObject passed as a public key.
    SecretAsPublic,
    /// Not a key OpenSSL decodes.
    Unsupported,
    /// The two key types.
    Incompatible(&'static str, &'static str),
}

impl KeyError {
    fn throw(self) -> ! {
        const KIND: &str = "ERR_CRYPTO_INVALID_KEY_OBJECT_TYPE";
        match self {
            Self::PrivateKind(kind) => throw_type_error_with_code(
                &format!("Invalid key object type {kind}, expected private."),
                KIND,
            ),
            Self::SecretAsPublic => throw_type_error_with_code(
                "Invalid key object type secret, expected private or public.",
                KIND,
            ),
            Self::Unsupported => throw_error_with_code(
                "error:1E08010C:DECODER routines::unsupported",
                "ERR_OSSL_UNSUPPORTED",
            ),
            Self::Incompatible(private, public) => throw_error_with_code(
                &format!("Incompatible key types for Diffie-Hellman: {private} and {public}"),
                "ERR_CRYPTO_INCOMPATIBLE_KEY",
            ),
        }
    }
}

enum KeyPair {
    Ec(EcSigningKey, EcPublicKey),
    X25519(Zeroizing<[u8; 32]>, [u8; 32]),
}

/// The `asymmetricKeyType` of a key.
fn key_type_name(asym_type: u8) -> &'static str {
    match asym_type {
        1 => "rsa",
        3 => "ed25519",
        4 => "x25519",
        kind if is_ec_asym_type(kind) => "ec",
        7 => "ml-kem-512",
        8 => "ml-kem-768",
        9 => "ml-kem-1024",
        10 => "ml-dsa-44",
        11 => "ml-dsa-65",
        _ => "ml-dsa-87",
    }
}

unsafe fn is_secret(value: f64) -> bool {
    let value = JSValue::from_bits(value.to_bits());
    value.is_pointer() && perry_runtime::buffer::is_secret_key(value.as_pointer::<u8>() as usize)
}

/// Rejects a value that no key can be read from.
unsafe fn check_key_value(value: f64, name: &str, expected: &str) {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_any_string() && !js.is_pointer() {
        throw_invalid_arg_type(name, expected, value);
    }
}

unsafe fn key_pair(private: f64, public: f64) -> Result<KeyPair, KeyError> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let public = scope.root_nanbox_f64(public);
    if is_secret(private) {
        return Err(KeyError::PrivateKind("secret"));
    }
    if matches!(
        perry_runtime::string::asymmetric_key_meta(private),
        Some((1, _))
    ) {
        return Err(KeyError::PrivateKind("public"));
    }
    let private = crypto_key_input_to_private_pem(private.to_bits());
    let private_type = private
        .as_deref()
        .and_then(|pem| classify_private_key_surrogate(pem));
    let (Some(private), Some(private_type)) = (private, private_type) else {
        return Err(KeyError::Unsupported);
    };
    let public = public.get_nanbox_f64();
    if is_secret(public) {
        return Err(KeyError::SecretAsPublic);
    }
    let public = crypto_key_input_to_public_pem(public.to_bits());
    let public_type = public.as_deref().and_then(classify_public_key_surrogate);
    let (Some(public), Some(public_type)) = (public, public_type) else {
        return Err(KeyError::Unsupported);
    };
    if let (Some(private), Some(public)) = (
        parse_ec_signing_key_pem(&private),
        parse_ec_public_key_pem(&public),
    ) {
        return Ok(KeyPair::Ec(private, public));
    }
    if let (Some(private), Some(public)) = (
        parse_x25519_private_surrogate(&private),
        parse_x25519_public_surrogate(&public),
    ) {
        return Ok(KeyPair::X25519(Zeroizing::new(private), public));
    }
    Err(KeyError::Incompatible(
        key_type_name(private_type),
        key_type_name(public_type),
    ))
}

impl KeyPair {
    fn secret(&self) -> Result<Zeroizing<Vec<u8>>, Refused> {
        const FAILED: Refused = (
            "error:1C8000A4:Provider routines::failed during derivation",
            "ERR_OSSL_FAILED_DURING_DERIVATION",
        );
        match self {
            Self::Ec(private, public) => {
                if private.asym_type() != public.asym_type() {
                    return Err((
                        "error:1C8000CB:Provider routines::mismatching domain parameters",
                        "ERR_OSSL_MISMATCHING_DOMAIN_PARAMETERS",
                    ));
                }
                let (curve, point) = public.crv_and_point();
                EcdhCurve::from_jwk_name(curve)
                    .and_then(|curve| curve.shared_secret(&private.scalar(), &point))
                    .ok_or(FAILED)
            }
            Self::X25519(private, public) => {
                let secret = x25519_dalek::StaticSecret::from(**private)
                    .diffie_hellman(&x25519_dalek::PublicKey::from(*public));
                // The all-zero secret a low-order peer point yields.
                if !secret.was_contributory() {
                    return Err(FAILED);
                }
                Ok(Zeroizing::new(secret.as_bytes().to_vec()))
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_crypto_diffie_hellman(options: f64, callback: f64) -> f64 {
    validate_object(options, "options");
    let is_async = !JSValue::from_bits(callback.to_bits()).is_undefined();
    if is_async {
        validate_function(callback, "callback");
    }
    // Reading an option can run a getter, which can collect.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let callback = scope.root_nanbox_f64(callback);
    let read = |name: &[u8]| object_field_value(options.get_nanbox_f64().to_bits(), name);
    let private = scope.root_nanbox_f64(f64::from_bits(read(b"privateKey").bits()));
    let public = scope.root_nanbox_f64(f64::from_bits(read(b"publicKey").bits()));
    for (key, name) in [
        (&private, "options.privateKey"),
        (&public, "options.publicKey"),
    ] {
        let key = JSValue::from_bits(key.get_nanbox_f64().to_bits());
        if key.is_undefined() || key.is_null() {
            let received = if key.is_null() { "null" } else { "undefined" };
            throw_invalid_arg_value(name, "is invalid", received);
        }
    }
    check_key_value(
        private.get_nanbox_f64(),
        "options.privateKey",
        "of type string or an instance of ArrayBuffer, Buffer, TypedArray, DataView, KeyObject, \
         CryptoKey, or URL",
    );
    check_key_value(
        public.get_nanbox_f64(),
        "options.publicKey",
        "of type string or an instance of ArrayBuffer, Buffer, TypedArray, DataView, KeyObject, \
         or CryptoKey",
    );
    // The keys drop here: a throw runs no destructor.
    let secret = key_pair(private.get_nanbox_f64(), public.get_nanbox_f64())
        .map(|pair| pair.secret())
        .unwrap_or_else(|error| error.throw());
    if !is_async {
        return match secret {
            Ok(secret) => nanbox_ptr(alloc_buffer_from_slice(&secret)),
            Err((message, code)) => throw_error_with_code(message, code),
        };
    }
    let (error, value) = match secret {
        Ok(secret) => (
            f64::from_bits(JSValue::null().bits()),
            nanbox_ptr(alloc_buffer_from_slice(&secret)),
        ),
        Err((message, code)) => (
            perry_runtime::error::js_error_value_with_code(
                message.as_ptr(),
                message.len(),
                code.as_ptr(),
                code.len(),
                0,
            ),
            nanbox_undefined(),
        ),
    };
    schedule_node_style_callback2(callback.get_nanbox_f64(), error, value, "DERIVEBITSREQUEST");
    nanbox_undefined()
}
