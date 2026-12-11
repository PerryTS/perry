use super::*;

fn hex32(text: &str) -> [u8; 32] {
    let bytes: Vec<u8> = (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect();
    bytes.try_into().unwrap()
}

// RFC 9180 A.1.1, DHKEM(X25519, HKDF-SHA256); node 26 `decapsulate` gives
// the same shared secret for skRm and enc.
const SK_R: &str = "4612c550263fc8ad58375df3f557aac531d26850903e55a9f23f21d8534e8ac8";
const PK_R: &str = "3948cfe0ad1ddb695d780e59077195da6c56506b027329794ab02bca80815c4d";
const SK_E: &str = "52c4a758a802cd8b936eceea314432798d5baf2d7e9235dc084ab1b9cfa2f736";
const ENC: &str = "37fda3567bdbd628e88668c3c8d7e97d1d1253b6d4ea6d44c150f741f1bf4431";
const SHARED: &str = "fe0e18c9f024ce43799ae393c7e8fe8fce9d218875e8227b0187c04e7d2ea1fc";

unsafe fn string_value(text: &str) -> f64 {
    nanbox_str(js_string_from_bytes(text.as_ptr(), text.len() as u32))
}

unsafe fn buffer_value(bytes: &[u8]) -> f64 {
    f64::from_bits(JSValue::pointer(alloc_buffer_from_slice(bytes) as *const u8).bits())
}

#[test]
fn dhkem_derivation_matches_rfc_9180_vector() {
    let secret = x25519_dalek::StaticSecret::from(hex32(SK_E));
    let dh = secret.diffie_hellman(&x25519_dalek::PublicKey::from(hex32(PK_R)));
    let shared = x25519_dhkem_shared_secret(dh.as_bytes(), &hex32(ENC), &hex32(PK_R));
    assert_eq!(shared, hex32(SHARED));
}

#[test]
fn decapsulate_returns_the_dhkem_shared_secret() {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let key = scope.root_nanbox_f64(string_value(&x25519_private_surrogate(&hex32(SK_R))));
        let ciphertext = scope.root_nanbox_f64(buffer_value(&hex32(ENC)));
        let shared = js_crypto_decapsulate(key.get_nanbox_f64(), ciphertext.get_nanbox_f64());
        assert_eq!(bytes_from_ptr(shared as i64), hex32(SHARED));
    }
}

#[test]
fn encapsulate_shared_key_matches_decapsulate() {
    unsafe {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let private = scope.root_nanbox_f64(string_value(&x25519_private_surrogate(&hex32(SK_R))));
        let public = scope.root_nanbox_f64(string_value(&x25519_public_surrogate(&hex32(PK_R))));
        let result = js_crypto_encapsulate(public.get_nanbox_f64());
        let result =
            scope.root_nanbox_f64(f64::from_bits(JSValue::pointer(result as *const u8).bits()));
        let field = |name: &[u8]| {
            let bits = object_field_bits(result.get_nanbox_f64().to_bits(), name).unwrap();
            bytes_from_ptr((bits & 0x0000_FFFF_FFFF_FFFF) as i64)
        };
        let (shared, enc) = (field(b"sharedKey"), field(b"ciphertext"));
        let enc: [u8; 32] = enc.try_into().unwrap();
        let ephemeral_dh = x25519_dalek::StaticSecret::from(hex32(SK_R))
            .diffie_hellman(&x25519_dalek::PublicKey::from(enc));
        assert_ne!(
            shared,
            ephemeral_dh.as_bytes(),
            "raw X25519 output, not DHKEM"
        );
        let ciphertext = scope.root_nanbox_f64(buffer_value(&enc));
        let decapsulated =
            js_crypto_decapsulate(private.get_nanbox_f64(), ciphertext.get_nanbox_f64());
        assert_eq!(bytes_from_ptr(decapsulated as i64), shared);
    }
}
