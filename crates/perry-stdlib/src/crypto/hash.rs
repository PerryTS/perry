use super::*;

/// Create SHA256 hash of data
/// crypto.createHash('sha256').update(data).digest('hex') -> string
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_sha256(
    data_ptr: *const StringHeader,
) -> *mut StringHeader {
    let data = match string_from_header(data_ptr) {
        Some(d) => d,
        None => return std::ptr::null_mut(),
    };

    let mut hasher = Sha256::new();
    hasher.update(&data);
    let result = hasher.finalize();
    let hex_str = perry_codec::hex::encode(result);

    js_string_from_bytes(hex_str.as_ptr(), hex_str.len() as u32)
}

/// SHA256 over arbitrary bytes. Input can be a Buffer or a string (both
/// share the same `[u32 len][u32 cap_or_utf16_len][bytes...]` header
/// layout up to the data pointer offset). Output is a Buffer holding the
/// 32-byte digest. Used by `.digest()` (no arg) — the SCRAM path in
/// `@perry/postgres` relies on this.
///
/// Pointer is passed as `i64` so the codegen can feed either a NaN-unboxed
/// Buffer handle or a StringHeader pointer through the same FFI slot.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_sha256_bytes(
    data_ptr: i64,
) -> *mut perry_runtime::buffer::BufferHeader {
    let bytes = utf8_bytes_from_ptr(data_ptr);
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    let digest = hasher.finalize();
    alloc_buffer_from_slice(&digest)
}

/// Verify an Ed25519 signature.
///
/// `msg_ptr`, `sig_ptr`, `pk_ptr` are i64 NaN-unboxed pointers that may point at
/// either a Buffer or a StringHeader (we read raw bytes from either layout).
/// Used by the auto-updater to verify the signature on the SHA-256 digest of a
/// downloaded binary against the developer's public key.
///
/// Signature must be exactly 64 bytes; public key must be exactly 32 bytes.
/// Returns 1 on valid signature, 0 on any error (size mismatch, malformed key,
/// signature mismatch).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_ed25519_verify(
    msg_ptr: i64,
    sig_ptr: i64,
    pk_ptr: i64,
) -> i32 {
    use ed25519_dalek::{Signature, VerifyingKey};

    let msg = utf8_bytes_from_ptr(msg_ptr);
    let sig_bytes = bytes_from_ptr(sig_ptr);
    let pk_bytes = bytes_from_ptr(pk_ptr);

    if sig_bytes.len() != 64 || pk_bytes.len() != 32 {
        return 0;
    }

    let mut sig_arr = [0u8; 64];
    sig_arr.copy_from_slice(&sig_bytes);
    let signature = Signature::from_bytes(&sig_arr);

    let mut pk_arr = [0u8; 32];
    pk_arr.copy_from_slice(&pk_bytes);
    let verifying_key = match VerifyingKey::from_bytes(&pk_arr) {
        Ok(k) => k,
        Err(_) => return 0,
    };

    match verifying_key.verify_strict(&msg, &signature) {
        Ok(_) => 1,
        Err(_) => 0,
    }
}

/// Create MD5 hash of data
/// crypto.createHash('md5').update(data).digest('hex') -> string
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_crypto_md5(data_ptr: *const StringHeader) -> *mut StringHeader {
    let data = match string_from_header(data_ptr) {
        Some(d) => d,
        None => return std::ptr::null_mut(),
    };

    let mut hasher = Md5::new();
    hasher.update(&data);
    let result = hasher.finalize();
    let hex_str = perry_codec::hex::encode(result);

    js_string_from_bytes(hex_str.as_ptr(), hex_str.len() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ed25519_verify_refuses_a_key_of_low_order() {
        use ed25519_dalek::Signer as _;
        crate::test_runtime::initialize();
        let verify = |signature: &[u8], key: &[u8]| unsafe {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let [message, signature, key] = [b"message", signature, key]
                .map(|bytes| scope.root_raw_mut_ptr(alloc_buffer_from_slice(bytes)));
            js_crypto_ed25519_verify(
                message.get_raw_mut_ptr::<u8>() as i64,
                signature.get_raw_mut_ptr::<u8>() as i64,
                key.get_raw_mut_ptr::<u8>() as i64,
            )
        };
        let key = ed25519_dalek::SigningKey::from_bytes(&[7; 32]);
        let signature = key.sign(b"message").to_bytes();
        assert_eq!(verify(&signature, key.verifying_key().as_bytes()), 1);
        let mut neutral = [0; 64];
        neutral[0] = 1;
        assert_eq!(verify(&neutral, &neutral[..32]), 0);
    }
}
