use super::*;

fn object(fields: &[(&[u8], f64)]) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let values: perry_runtime::gc::RootedSlice<'_> = fields
        .iter()
        .map(|(_, value)| scope.root_nanbox_f64(*value))
        .collect();
    unsafe {
        let obj = scope.root_raw_mut_ptr(js_object_alloc(0, 4));
        for ((name, _), value) in fields.iter().zip(&values) {
            set_object_value_field(obj.get_raw_mut_ptr(), name, value.get_nanbox_f64());
        }
        nanbox_pointer(obj.get_raw_mut_ptr())
    }
}

/// `generateKeyPairSync(type, …)` with an encrypting `privateKeyEncoding` of
/// `format`, as the `code` of what it throws.
fn refusal(key_type: &str, format: &str) -> Option<String> {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let text = |s: &str| {
        let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
        scope.root_nanbox_f64(nanbox_str(ptr))
    };
    let (format, cipher, passphrase) = (text(format), text("aes-256-cbc"), text("secret phrase"));
    let curve = text("prime256v1");
    let encoding_type = text("pkcs8");
    let encoding = object(&[
        (b"format", format.get_nanbox_f64()),
        (b"type", encoding_type.get_nanbox_f64()),
        (b"cipher", cipher.get_nanbox_f64()),
        (b"passphrase", passphrase.get_nanbox_f64()),
    ]);
    let options = scope.root_nanbox_f64(object(&[
        (b"modulusLength", 1024.0),
        (b"namedCurve", curve.get_nanbox_f64()),
        (b"privateKeyEncoding", encoding),
    ]));
    let name = scope.root_raw_mut_ptr(js_string_from_bytes(
        key_type.as_ptr(),
        key_type.len() as u32,
    ));
    let error = perry_runtime::exception::catch_js_throw(|| unsafe {
        js_crypto_generate_key_pair_sync_named(
            f64::from_bits(JSValue::string_ptr(name.get_raw_mut_ptr::<StringHeader>()).bits()),
            options.get_nanbox_f64(),
        );
        0.0
    })
    .err()?;
    unsafe { object_field_string(error.to_bits(), b"code") }
}

/// Node returns the JWK in the clear here, so no parity case can hold this.
#[test]
fn keygen_never_drops_an_encryption_request() {
    for key_type in ["rsa", "ec", "ed25519", "x25519", "ml-dsa-44", "ml-kem-512"] {
        assert_eq!(
            refusal(key_type, "jwk").as_deref(),
            Some("ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS"),
            "{key_type}"
        );
        for format in ["pem", "der"] {
            assert_eq!(refusal(key_type, format), None, "{key_type} {format}");
        }
    }
}
