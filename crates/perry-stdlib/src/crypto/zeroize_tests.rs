//! Native temporaries that hold key material are typed to clear themselves on
//! drop (#15740). Reading freed memory is unsound, so these pin the types the
//! helpers hand out: a plain `Vec<u8>` or `String` in their place fails to compile.

use super::*;
use zeroize::ZeroizeOnDrop;

fn cleared_on_drop<T: ZeroizeOnDrop>(_: &T) {}

#[test]
fn secret_argument_bytes_are_cleared_on_drop() {
    let source = unsafe { alloc_buffer_from_slice(b"hmac key") };
    let key = unsafe { secret_bytes_from_ptr(source as i64) };
    cleared_on_drop(&key);
    assert_eq!(key.as_slice(), b"hmac key");
}

#[test]
fn derived_pbkdf2_key_is_cleared_on_drop() {
    let key = pbkdf2_derive(b"password", b"salt", 1, 20, "sha1");
    cleared_on_drop(&key);
    // RFC 6070, c = 1.
    assert_eq!(
        perry_codec::hex::encode(&*key),
        "0c60c80f961f0e71f3a9b524af6012062fe037a6"
    );
}

#[test]
fn private_key_text_is_cleared_on_drop() {
    let _: unsafe fn(f64, KeyArg) -> Zeroizing<String> = crypto_key_input_to_private_pem;
    let text = secret_text(b"-----BEGIN PRIVATE KEY-----".to_vec());
    cleared_on_drop(&text);
    // Bytes that are no UTF-8 are replaced in place.
    let bytes = b"\xef\xbb\xbfcaf\xe9\n".to_vec();
    let address = bytes.as_ptr();
    let text = secret_text(bytes);
    assert_eq!(text.as_str(), "\u{FEFF}caf?\n");
    assert_eq!(text.as_ptr(), address);
}

#[test]
fn post_quantum_private_der_and_shared_keys_are_cleared_on_drop() {
    type Secret = Zeroizing<Vec<u8>>;
    type Encapsulated = (Vec<u8>, Secret);
    let _: fn(&str) -> Option<(PqAlgorithm, Secret)> = pq_private_key_from_pem;
    let _: fn(PqAlgorithm, &[u8]) -> Option<Encapsulated> = pq_encapsulate;
    let _: fn(PqAlgorithm, &[u8], &[u8]) -> Option<Secret> = pq_decapsulate;
}

/// A throw skips destructors, so [`with_key`] drops the key itself.
#[test]
fn a_copied_key_drops_when_the_work_throws() {
    struct Key<'a>(&'a std::cell::Cell<u32>);
    impl Drop for Key<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }
    let drops = std::cell::Cell::new(0);
    assert_eq!(with_key(Key(&drops), |key| key.0.get()), 0);
    assert_eq!(drops.get(), 1);
    let thrown = perry_runtime::exception::catch_js_throw(|| {
        with_key(Key(&drops), |_| throw_key_refusal(UNSUPPORTED_KEY))
    });
    assert!(thrown.is_err());
    assert_eq!(drops.get(), 2);
}
