//! Web Crypto API: `crypto.subtle.digest` / `importKey` / `sign` / `verify`
//! / `encrypt` / `decrypt`.
//!
//! The implementation is split into real Rust submodules so each algorithm
//! family has its own namespace and compilation unit while preserving the
//! public `webcrypto` module ABI expected by generated runtime bindings.
//!
//! `util` declares shared imports, helpers, and private types that are
//! re-exported only inside this module for sibling shards.
mod aes;
mod digest;
mod encapsulation;
mod hmac;
mod jwk;
mod jwk_limits;
mod kdf;
mod key_der;
mod key_object;
mod keys;
pub(crate) mod pq;
mod public_key;
mod supports;
mod to_crypto_key;
mod util;
mod wrap;

#[cfg(test)]
mod reader_tests;
#[cfg(test)]
mod rooting_tests;

// Private imports keep sibling modules able to share `pub(super)` helpers.
use self::{aes::*, hmac::*, jwk::*, key_object::*, pq::*, util::*};
pub(crate) use self::{
    jwk::js_webcrypto_import_key,
    key_object::{crypto_key_object, key_object_jwk},
};

// Public re-exports preserve the parent module surface for FFI entry points.
pub use self::encapsulation::*;
pub(crate) use self::{digest::*, kdf::*, keys::*, public_key::*, supports::*, wrap::*};

/// Dispatcher for captured/dynamic `crypto.subtle.*` calls. Static
/// `crypto.subtle.method(...)` call sites still lower directly in codegen;
/// this keeps namespace property reads such as `const subtle = crypto.subtle`
/// coherent with Node.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_webcrypto_native_dispatch(
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    let undefined = f64::from_bits(perry_runtime::JSValue::undefined().bits());
    let method = if method_ptr.is_null() || method_len == 0 {
        ""
    } else {
        std::str::from_utf8(std::slice::from_raw_parts(method_ptr, method_len)).unwrap_or("")
    };
    let arg = |n: usize| -> f64 {
        if n < args_len && !args_ptr.is_null() {
            *args_ptr.add(n)
        } else {
            undefined
        }
    };
    let promise_to_value = |promise: *mut perry_runtime::Promise| -> f64 {
        f64::from_bits(perry_runtime::JSValue::pointer(promise as *const u8).bits())
    };
    match method {
        "digest" if args_len >= 2 => promise_to_value(js_webcrypto_digest(arg(0), arg(1))),
        "importKey" if args_len >= 5 => promise_to_value(js_webcrypto_import_key(
            arg(0),
            arg(1),
            arg(2),
            arg(3),
            arg(4),
        )),
        "exportKey" if args_len >= 2 => promise_to_value(js_webcrypto_export_key(arg(0), arg(1))),
        "sign" if args_len >= 3 => promise_to_value(js_webcrypto_sign(arg(0), arg(1), arg(2))),
        "verify" if args_len >= 4 => {
            promise_to_value(js_webcrypto_verify(arg(0), arg(1), arg(2), arg(3)))
        }
        "deriveBits" if args_len >= 3 => {
            promise_to_value(js_webcrypto_derive_bits(arg(0), arg(1), arg(2)))
        }
        "deriveKey" if args_len >= 5 => promise_to_value(js_webcrypto_derive_key(
            arg(0),
            arg(1),
            arg(2),
            arg(3),
            arg(4),
        )),
        "encrypt" if args_len >= 3 => {
            promise_to_value(js_webcrypto_encrypt(arg(0), arg(1), arg(2)))
        }
        "decrypt" if args_len >= 3 => {
            promise_to_value(js_webcrypto_decrypt(arg(0), arg(1), arg(2)))
        }
        "generateKey" if args_len >= 3 => {
            promise_to_value(js_webcrypto_generate_key(arg(0), arg(1), arg(2)))
        }
        "wrapKey" if args_len >= 4 => {
            promise_to_value(js_webcrypto_wrap_key(arg(0), arg(1), arg(2), arg(3)))
        }
        "unwrapKey" if args_len >= 7 => promise_to_value(js_webcrypto_unwrap_key(
            arg(0),
            arg(1),
            arg(2),
            arg(3),
            arg(4),
            arg(5),
            arg(6),
        )),
        "keyObjectToCryptoKey" if args_len >= 4 => {
            to_crypto_key::js_webcrypto_key_object_to_crypto_key(arg(0), arg(1), arg(2), arg(3))
        }
        // Internal bridge for `asymmetricKeyObject.export({ format: "jwk" })`.
        "keyObjectExportJwk" if args_len >= 2 => js_webcrypto_key_object_export_jwk(arg(0), arg(1)),
        "keyObjectExportPem" if args_len >= 2 => js_webcrypto_key_object_export_pem(arg(0), arg(1)),
        // Internal bridge for `asymmetricKeyType` of a key Perry cannot use.
        "keyObjectUnsupportedType" if args_len >= 1 => {
            js_webcrypto_key_object_unsupported_type(arg(0))
        }
        // Internal bridge for `crypto.KeyObject.from(<asymmetric CryptoKey>)`
        // (#6302) — the runtime owns the secret-key shape but the asymmetric
        // key encoders live here. Not a `crypto.subtle` method name.
        "keyObjectFromCryptoKey" if args_len >= 1 => {
            js_webcrypto_key_object_from_crypto_key(arg(0))
        }
        // Internal bridge for the runtime's `key.algorithm` read on an RSA CryptoKey.
        "setRsaKeyAlgorithmFields" if args_len >= 2 => {
            js_webcrypto_set_rsa_key_algorithm_fields(arg(0), arg(1))
        }
        // Internal bridge for `asymmetricKeyDetails` of an RSA key.
        "setRsaKeyDetails" if args_len >= 2 => js_webcrypto_set_rsa_key_details(arg(0), arg(1)),
        "supports" if args_len >= 2 => js_webcrypto_supports(arg(0), arg(1), arg(2)),
        "encapsulateBits" => promise_to_value(js_webcrypto_encapsulate_bits(args_ptr, args_len)),
        "decapsulateBits" => promise_to_value(js_webcrypto_decapsulate_bits(args_ptr, args_len)),
        "encapsulateKey" => promise_to_value(js_webcrypto_encapsulate_key(args_ptr, args_len)),
        "decapsulateKey" => promise_to_value(js_webcrypto_decapsulate_key(args_ptr, args_len)),
        "getPublicKey" => promise_to_value(js_webcrypto_get_public_key(args_ptr, args_len)),
        _ => undefined,
    }
}
