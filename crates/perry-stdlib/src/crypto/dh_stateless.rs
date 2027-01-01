//! `crypto.diffieHellman(options[, callback])`.
use super::*;
use perry_runtime::fs::validate::throw_error_with_code;
use perry_runtime::validators::{throw_invalid_arg_value, validate_function, validate_object};

/// The message and code of a derivation OpenSSL refuses.
type Refused = (&'static str, &'static str);

enum KeyError {
    /// What reading the public key threw.
    Thrown(perry_runtime::exception::Caught),
    /// The two key types.
    Incompatible(&'static str, &'static str),
}

impl KeyError {
    fn throw(self) -> ! {
        match self {
            Self::Thrown(error) => perry_runtime::exception::rethrow_caught(error),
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
        super::rsa_pss::ASYM_RSA_PSS => "rsa-pss",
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

const PRIVATE_KEY: KeyArg = KeyArg::PRIVATE.named("options.privateKey");
const PUBLIC_KEY: KeyArg = KeyArg::PUBLIC.named("options.publicKey");

/// Rejects a value that no key can be read from.
unsafe fn check_key_value(value: f64, arg: KeyArg) {
    let js = JSValue::from_bits(value.to_bits());
    if !js.is_any_string() && !js.is_pointer() {
        arg.refuse("", value);
    }
}

unsafe fn key_pair(private: f64, public: f64) -> Result<KeyPair, KeyError> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let public = scope.root_nanbox_f64(public);
    let private = PrivateKeyMaterial::from_argument(private, PRIVATE_KEY);
    let public = public.get_nanbox_f64();
    // Trapped, so that the private key drops before the error is thrown.
    let public = perry_runtime::exception::catch_thrown(|| {
        PublicKeyMaterial::from_argument(public, PUBLIC_KEY)
    })
    .map_err(KeyError::Thrown)?;
    match (private, public) {
        (PrivateKeyMaterial::Ec(private), PublicKeyMaterial::Ec(public)) => {
            Ok(KeyPair::Ec(private, public))
        }
        (PrivateKeyMaterial::X25519(private), PublicKeyMaterial::X25519(public)) => {
            Ok(KeyPair::X25519(private, public))
        }
        (private, public) => Err(KeyError::Incompatible(
            key_type_name(private.asym_type()),
            key_type_name(public.asym_type()),
        )),
    }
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
pub(crate) unsafe extern "C-unwind" fn js_crypto_diffie_hellman(
    options: f64,
    callback: f64,
) -> f64 {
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
    for (key, name) in [(&private, PRIVATE_KEY.name), (&public, PUBLIC_KEY.name)] {
        let key = JSValue::from_bits(key.get_nanbox_f64().to_bits());
        if key.is_undefined() || key.is_null() {
            let received = if key.is_null() { "null" } else { "undefined" };
            throw_invalid_arg_value(name, "is invalid", received);
        }
    }
    check_key_value(private.get_nanbox_f64(), PRIVATE_KEY);
    check_key_value(public.get_nanbox_f64(), PUBLIC_KEY);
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
