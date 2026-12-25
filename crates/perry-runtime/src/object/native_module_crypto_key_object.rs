use crate::JSValue;

fn invalid_key(value: f64) -> ! {
    let message = format!(
        "The \"key\" argument must be an instance of CryptoKey. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

/// A CryptoKey Perry recognises but cannot turn into a KeyObject must still
/// fail loudly. Returning `undefined` from a factory like this is what #6302
/// was filed about.
fn conversion_failed(detail: &str) -> ! {
    let message = format!("KeyObject.from() failed: {detail}");
    crate::fs::validate::throw_error_with_code(&message, "ERR_CRYPTO_OPERATION_FAILED")
}

/// `crypto.KeyObject.from(cryptoKey)` (#2565, #6302).
///
/// Node converts *any* CryptoKey — secret, public, or private — into the
/// matching KeyObject, and throws `ERR_INVALID_ARG_TYPE` for everything else.
/// The bytes of a secret key are copied here; a public or private one needs the
/// key encoders of perry-stdlib, so it goes through the WebCrypto dispatch hook,
/// the bridge `keyObject.toCryptoKey()` uses in the other direction.
pub(super) unsafe fn key_object_from(value: f64) -> f64 {
    // Only a secret key is copied: the other path can throw, which skips
    // destructors.
    let Some(meta) = crate::crypto_key::crypto_key_meta(value) else {
        invalid_key(value)
    };
    if meta.kind != 1 {
        return asymmetric_key_object(value);
    }
    match crate::crypto_key::crypto_key(value) {
        Some(key) => crate::key_object::new_secret_key(key.bytes),
        None => invalid_key(value),
    }
}

/// Public/private CryptoKey → asymmetric KeyObject, encoded by
/// perry-stdlib's WebCrypto bridge (it owns the RSA/EC/Ed/X key
/// writers).
unsafe fn asymmetric_key_object(value: f64) -> f64 {
    let ptr = crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH.load(std::sync::atomic::Ordering::SeqCst);
    if ptr.is_null() {
        conversion_failed("the WebCrypto runtime is not available");
    }
    let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
        std::mem::transmute(ptr);
    let args = [value];
    let method = "keyObjectFromCryptoKey";
    let result = dispatch(method.as_ptr(), method.len(), args.as_ptr(), args.len());
    // The bridge throws for key material it cannot model; a bare `undefined`
    // return would be the exact silent failure #6302 is about.
    if JSValue::from_bits(result.to_bits()).is_undefined() {
        conversion_failed("unsupported asymmetric key type");
    }
    result
}
