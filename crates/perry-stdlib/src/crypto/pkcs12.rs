//! `crypto.parsePKCS12(bundle[, options])`: OpenSSL's `PKCS12_parse`, its
//! key handed to the `KeyObject` representation `createPrivateKey` makes and
//! its certificates to `X509Certificate`.

use super::mac::buffer_source_bytes;
use super::*;

const BUNDLE: &str = "an instance of ArrayBuffer, TypedArray, DataView, or Buffer";
const PASSPHRASE: &str =
    "of type string or an instance of ArrayBuffer, Buffer, TypedArray, or DataView";

/// node's argument validation: the bundle bytes and the passphrase (`''`
/// when omitted).
unsafe fn validated_arguments(bundle: f64, options: f64) -> (Vec<u8>, Vec<u8>) {
    let Some(der) = buffer_source_bytes(bundle) else {
        perry_runtime::validators::throw_invalid_arg_type("bundle", BUNDLE, bundle);
    };
    if JSValue::from_bits(options.to_bits()).is_undefined() {
        return (der, Vec::new());
    }
    perry_runtime::validators::validate_object(options, "options");
    let passphrase = match object_field_bits(options.to_bits(), b"passphrase") {
        None => Vec::new(),
        Some(bits) if JSValue::from_bits(bits).is_undefined() => Vec::new(),
        Some(bits) => match string_from_jsvalue(bits) {
            Some(text) => text.into_bytes(),
            None => buffer_source_bytes(f64::from_bits(bits)).unwrap_or_else(|| {
                perry_runtime::validators::throw_invalid_arg_type(
                    "options.passphrase",
                    PASSPHRASE,
                    f64::from_bits(bits),
                )
            }),
        },
    };
    (der, passphrase)
}

#[cfg(not(target_os = "wasi"))]
mod openssl_backend {
    use openssl_sys as ffi;
    use std::ffi::{c_char, c_long, c_void};

    /// The parts of a bundle as encodings Perry's key and certificate values
    /// are built from.
    pub(super) struct Parts {
        pub(super) private_key_pem: Option<String>,
        pub(super) certificate_der: Option<Vec<u8>>,
        pub(super) additional_der: Vec<Vec<u8>>,
    }

    unsafe fn certificate_der(cert: *mut ffi::X509) -> Vec<u8> {
        let len = ffi::i2d_X509(cert, std::ptr::null_mut());
        let mut der = vec![0u8; len.max(0) as usize];
        let mut out = der.as_mut_ptr();
        ffi::i2d_X509(cert, &mut out);
        der
    }

    unsafe fn private_key_pem(key: *mut ffi::EVP_PKEY) -> Option<String> {
        let bio = ffi::BIO_new(ffi::BIO_s_mem());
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
            String::from_utf8_lossy(std::slice::from_raw_parts(data.cast::<u8>(), len as usize))
                .into_owned()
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
        let mut pass = passphrase.to_vec();
        pass.push(0);
        let mut key: *mut ffi::EVP_PKEY = std::ptr::null_mut();
        let mut cert: *mut ffi::X509 = std::ptr::null_mut();
        let mut ca: *mut ffi::stack_st_X509 = std::ptr::null_mut();
        let parsed = ffi::PKCS12_parse(p12, pass.as_ptr().cast(), &mut key, &mut cert, &mut ca);
        ffi::PKCS12_free(p12);
        if parsed != 1 {
            super::super::mac::throw_openssl_error((
                "ERR_CRYPTO_OPERATION_FAILED",
                "Failed to parse PKCS#12 structure",
            ));
        }
        let mut parts = Parts {
            private_key_pem: (!key.is_null()).then(|| private_key_pem(key)).flatten(),
            certificate_der: (!cert.is_null()).then(|| certificate_der(cert)),
            additional_der: Vec::new(),
        };
        if !ca.is_null() {
            let stack = ca.cast::<ffi::OPENSSL_STACK>();
            for i in 0..ffi::OPENSSL_sk_num(stack) {
                parts
                    .additional_der
                    .push(certificate_der(ffi::OPENSSL_sk_value(stack, i).cast()));
            }
            ffi::OPENSSL_sk_pop_free(stack, Some(free_certificate));
        }
        if !key.is_null() {
            ffi::EVP_PKEY_free(key);
        }
        if !cert.is_null() {
            ffi::X509_free(cert);
        }
        parts
    }

    unsafe extern "C" fn free_certificate(cert: *mut c_void) {
        ffi::X509_free(cert.cast());
    }
}

/// A `KeyObject` of type `private` for `pem`, as `createPrivateKey` makes it.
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
    js_crypto_x509_new(buffer as i64)
}

/// `crypto.parsePKCS12(bundle[, options])` ->
/// `{ privateKey, certificate, additionalCertificates }`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_parse_pkcs12(bundle: f64, options: f64) -> f64 {
    let (der, passphrase) = validated_arguments(bundle, options);
    #[cfg(not(target_os = "wasi"))]
    let parts = openssl_backend::parse(&der, &passphrase);
    #[cfg(target_os = "wasi")]
    {
        let _ = (der, passphrase);
        perry_runtime::fs::validate::throw_error_with_code(
            "PKCS#12 parsing is not available on this platform",
            "ERR_CRYPTO_OPERATION_FAILED",
        );
    }
    let null = f64::from_bits(JSValue::null().bits());
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let result = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 3));
    let private_key = scope.root_nanbox_f64(match &parts.private_key_pem {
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
