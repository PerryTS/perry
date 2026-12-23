//! `crypto.parsePKCS12(bundle[, options])`: OpenSSL's `PKCS12_parse`, its
//! key handed to the `KeyObject` representation `createPrivateKey` makes and
//! its certificates to `X509Certificate`.

use super::mac::{buffer_source_bytes, inspected};
use super::*;

const BUNDLE: &str = "an instance of ArrayBuffer, TypedArray, DataView, or Buffer";
const PASSPHRASE: &str =
    "of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView";

/// node's argument validation: the bundle bytes and the passphrase (`''`
/// when omitted).
unsafe fn validated_arguments(bundle: f64, options: f64) -> (Vec<u8>, Zeroizing<Vec<u8>>) {
    let Some(der) = buffer_source_bytes(bundle) else {
        perry_runtime::validators::throw_invalid_arg_type("bundle", BUNDLE, bundle);
    };
    if JSValue::from_bits(options.to_bits()).is_undefined() {
        return (der, Zeroizing::default());
    }
    perry_runtime::validators::validate_object(options, "options");
    let passphrase = match object_field_bits(options.to_bits(), b"passphrase") {
        None => Zeroizing::default(),
        Some(bits) if JSValue::from_bits(bits).is_undefined() => Zeroizing::default(),
        Some(bits) => {
            let value = f64::from_bits(bits);
            let bytes = Zeroizing::new(match string_from_jsvalue(bits) {
                Some(text) => text.into_bytes(),
                None => buffer_source_bytes(value).unwrap_or_else(|| {
                    perry_runtime::validators::throw_invalid_arg_type(
                        "options.passphrase",
                        PASSPHRASE,
                        value,
                    )
                }),
            });
            // OpenSSL reads the passphrase as a C string.
            if bytes.contains(&0) {
                perry_runtime::validators::throw_invalid_arg_value(
                    "options.passphrase",
                    "must not contain null bytes",
                    &inspected(value),
                );
            }
            bytes
        }
    };
    (der, passphrase)
}

/// The parts of a bundle as the encodings Perry's key and certificate values
/// are built from: the private key as the string `createPrivateKey` returns
/// for it, the certificates as DER.
struct Parts {
    private_key: Option<Zeroizing<String>>,
    certificate_der: Option<Vec<u8>>,
    additional_der: Vec<Vec<u8>>,
}

#[cfg(target_os = "wasi")]
unsafe fn parse(_der: &[u8], _passphrase: &[u8]) -> Parts {
    perry_runtime::fs::validate::throw_error_with_code(
        "PKCS#12 parsing is not available on this platform",
        "ERR_CRYPTO_OPERATION_FAILED",
    )
}

#[cfg(not(target_os = "wasi"))]
use openssl_backend::parse;

#[cfg(not(target_os = "wasi"))]
mod openssl_backend {
    use super::Parts;
    use crate::crypto::util::Zeroizing;

    unsafe extern "C" {
        fn ERR_peek_error() -> std::ffi::c_ulong;
    }
    use openssl_sys as ffi;
    use std::ffi::{c_char, c_long, c_void};

    unsafe fn certificate_der(cert: *mut ffi::X509) -> Option<Vec<u8>> {
        let len = ffi::i2d_X509(cert, std::ptr::null_mut());
        if len <= 0 {
            return None;
        }
        let mut der = vec![0u8; len as usize];
        let mut out = der.as_mut_ptr();
        (ffi::i2d_X509(cert, &mut out) == len).then_some(der)
    }

    /// Ed25519 and X25519 keys use Perry's surrogate encodings; every other
    /// key its PKCS#8 PEM.
    unsafe fn private_key_text(key: *mut ffi::EVP_PKEY) -> Option<Zeroizing<String>> {
        let id = ffi::EVP_PKEY_get_id(key);
        if id == ffi::EVP_PKEY_ED25519 || id == ffi::EVP_PKEY_X25519 {
            let mut raw = Zeroizing::new([0u8; 32]);
            let mut len = raw.len();
            if ffi::EVP_PKEY_get_raw_private_key(key, raw.as_mut_ptr(), &mut len) != 1 || len != 32
            {
                return None;
            }
            return Some(Zeroizing::new(if id == ffi::EVP_PKEY_ED25519 {
                crate::crypto::util::ed25519_private_surrogate(
                    &ed25519_dalek::SigningKey::from_bytes(&raw),
                )
            } else {
                crate::crypto::util::x25519_private_surrogate(&raw)
            }));
        }
        private_key_pem(key)
    }

    /// The PEM text is copied out of a memory BIO, whose `BUF_MEM_free`
    /// already clears the OpenSSL-side buffer.
    unsafe fn private_key_pem(key: *mut ffi::EVP_PKEY) -> Option<Zeroizing<String>> {
        let bio = ffi::BIO_new(ffi::BIO_s_mem());
        if bio.is_null() {
            return None;
        }
        let written = ffi::PEM_write_bio_PKCS8PrivateKey(
            bio,
            key,
            std::ptr::null(),
            std::ptr::null_mut(),
            0,
            None,
            std::ptr::null_mut(),
        );
        let mut data: *mut c_char = std::ptr::null_mut();
        // BIO_get_mem_data: BIO_ctrl(bio, BIO_CTRL_INFO, 0, &data).
        let len = ffi::BIO_ctrl(bio, 3, 0, (&mut data as *mut *mut c_char).cast::<c_void>());
        let pem = (written == 1 && !data.is_null()).then(|| {
            Zeroizing::new(
                String::from_utf8_lossy(std::slice::from_raw_parts(
                    data.cast::<u8>(),
                    len as usize,
                ))
                .into_owned(),
            )
        });
        ffi::BIO_free_all(bio);
        pem
    }

    pub(super) unsafe fn parse(der: &[u8], passphrase: &[u8]) -> Parts {
        let mut input = der.as_ptr();
        let p12 = ffi::d2i_PKCS12(std::ptr::null_mut(), &mut input, der.len() as c_long);
        if p12.is_null() {
            ffi::ERR_clear_error();
            perry_runtime::fs::validate::throw_error_with_code(
                "Input is not a valid PKCS#12 structure",
                "ERR_CRYPTO_OPERATION_FAILED",
            );
        }
        // Sized for the terminator up front: a growing push would leave the
        // first allocation behind uncleared.
        let mut pass = Zeroizing::new(Vec::with_capacity(passphrase.len() + 1));
        pass.extend_from_slice(passphrase);
        pass.push(0);
        let mut key: *mut ffi::EVP_PKEY = std::ptr::null_mut();
        let mut cert: *mut ffi::X509 = std::ptr::null_mut();
        let mut ca: *mut ffi::stack_st_X509 = std::ptr::null_mut();
        let parsed = ffi::PKCS12_parse(p12, pass.as_ptr().cast(), &mut key, &mut cert, &mut ca);
        ffi::PKCS12_free(p12);
        if parsed != 1 {
            let reason = ffi::ERR_reason_error_string(ERR_peek_error());
            if !reason.is_null() && std::ffi::CStr::from_ptr(reason).to_bytes() == b"unsupported" {
                ffi::ERR_clear_error();
                perry_runtime::fs::validate::throw_error_with_code(
                    "PKCS#12 bundle uses an unsupported algorithm; it may require the OpenSSL legacy provider",
                    "ERR_CRYPTO_UNSUPPORTED_OPERATION",
                );
            }
            super::super::mac::throw_openssl_error((
                "ERR_CRYPTO_OPERATION_FAILED",
                "Failed to parse PKCS#12 structure",
            ));
        }
        // Every part present in the bundle must convert: a key or certificate
        // that cannot be exported fails the call instead of reading as absent.
        let private_key = (!key.is_null()).then(|| private_key_text(key));
        let certificate = (!cert.is_null()).then(|| certificate_der(cert));
        let mut additional_der = Vec::new();
        if !ca.is_null() {
            let stack = ca.cast::<ffi::OPENSSL_STACK>();
            for i in 0..ffi::OPENSSL_sk_num(stack) {
                additional_der.push(certificate_der(ffi::OPENSSL_sk_value(stack, i).cast()));
            }
            ffi::OPENSSL_sk_pop_free(stack, Some(free_certificate));
        }
        if !key.is_null() {
            ffi::EVP_PKEY_free(key);
        }
        if !cert.is_null() {
            ffi::X509_free(cert);
        }
        let complete = private_key.as_ref().is_none_or(Option::is_some)
            && certificate.as_ref().is_none_or(Option::is_some)
            && additional_der.iter().all(Option::is_some);
        if !complete {
            ffi::ERR_clear_error();
            perry_runtime::fs::validate::throw_error_with_code(
                "Failed to export the contents of the PKCS#12 structure",
                "ERR_CRYPTO_OPERATION_FAILED",
            );
        }
        Parts {
            private_key: private_key.flatten(),
            certificate_der: certificate.flatten(),
            additional_der: additional_der.into_iter().flatten().collect(),
        }
    }

    unsafe extern "C" fn free_certificate(cert: *mut c_void) {
        ffi::X509_free(cert.cast());
    }
}

/// A `KeyObject` of type `private` for `pem` (or a surrogate), as
/// `createPrivateKey` makes it.
unsafe fn private_key_value(pem: &str) -> f64 {
    let ptr = js_string_from_bytes(pem.as_ptr(), pem.len() as u32);
    if let Some(asym_type) = classify_private_key_surrogate(pem) {
        mark_keyobject_string(ptr, KeyKind::Private, asym_type);
    }
    nanbox_str(ptr)
}

/// An `X509Certificate` for `der`.
unsafe fn certificate_value(der: &[u8]) -> f64 {
    let buffer = alloc_buffer_from_slice(der);
    js_crypto_x509_new(perry_runtime::js_nanbox_pointer(buffer as i64))
}

/// `crypto.parsePKCS12(bundle[, options])` ->
/// `{ privateKey, certificate, additionalCertificates }`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_parse_pkcs12(bundle: f64, options: f64) -> f64 {
    let (der, passphrase) = validated_arguments(bundle, options);
    let parts = parse(&der, &passphrase);
    let null = f64::from_bits(JSValue::null().bits());
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let result = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 3));
    let private_key = scope.root_nanbox_f64(match &parts.private_key {
        Some(pem) => private_key_value(pem),
        None => null,
    });
    set_object_value_field(
        result.get_raw_mut_ptr(),
        b"privateKey",
        private_key.get_nanbox_f64(),
    );
    let certificate = scope.root_nanbox_f64(match &parts.certificate_der {
        Some(der) => certificate_value(der),
        None => null,
    });
    set_object_value_field(
        result.get_raw_mut_ptr(),
        b"certificate",
        certificate.get_nanbox_f64(),
    );
    let additional = scope.root_raw_mut_ptr(perry_runtime::array::js_array_alloc(
        parts.additional_der.len() as u32,
    ));
    for der in &parts.additional_der {
        let cert = scope.root_nanbox_f64(certificate_value(der));
        let grown = perry_runtime::array::js_array_push_f64(
            additional.get_raw_mut_ptr(),
            cert.get_nanbox_f64(),
        );
        additional.set_raw_mut_ptr(grown);
    }
    set_object_value_field(
        result.get_raw_mut_ptr(),
        b"additionalCertificates",
        perry_runtime::value::js_nanbox_pointer(additional.get_raw_mut_ptr::<u8>() as i64),
    );
    nanbox_pointer(result.get_raw_mut_ptr())
}

#[cfg(test)]
mod zeroize_tests {
    use super::*;

    /// #15740: the passphrase and the exported private key text clear on drop.
    #[test]
    fn passphrase_and_private_key_text_are_cleared_on_drop() {
        let _: unsafe fn(f64, f64) -> (Vec<u8>, Zeroizing<Vec<u8>>) = validated_arguments;
        let _: fn(&Parts) -> Option<&Zeroizing<String>> = |parts| parts.private_key.as_ref();
    }
}
