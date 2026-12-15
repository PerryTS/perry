use super::*;

fn buffer(bytes: &[u8]) -> i64 {
    unsafe { alloc_buffer_from_slice(bytes) as i64 }
}

fn decipher(alg: &str, key: &[u8], iv: &[u8]) -> Result<f64, f64> {
    let alg = js_string_from_bytes(alg.as_ptr(), alg.len() as u32);
    let alg = f64::from_bits(JSValue::string_ptr(alg).bits());
    let boxed = |b: &[u8]| perry_runtime::value::js_nanbox_pointer(buffer(b));
    let (key, iv) = (boxed(key), boxed(iv));
    perry_runtime::exception::catch_js_throw(|| unsafe {
        js_crypto_create_decipheriv(alg, key, iv, nanbox_undefined())
    })
}

fn step(handle: f64, method: &str, args: &[f64]) -> Result<f64, f64> {
    perry_runtime::exception::catch_js_throw(|| unsafe { dispatch_cipher(handle, method, args) })
}

fn field(error: f64, name: &[u8]) -> Option<String> {
    unsafe { object_field_string(error.to_bits(), name) }
}

fn feed(alg: &str, key: &[u8], iv: &[u8], input: &[u8], auto_padding: bool) -> f64 {
    let handle = decipher(alg, key, iv).expect("a valid decipher");
    if !auto_padding {
        step(
            handle,
            "setAutoPadding",
            &[f64::from_bits(JSValue::bool(false).bits())],
        )
        .unwrap();
    }
    let data = perry_runtime::value::js_nanbox_pointer(buffer(input));
    step(handle, "update", &[data]).unwrap();
    handle
}

#[test]
fn final_rejects_bad_padding_as_openssl_bad_decrypt() {
    for (alg, key, iv) in [
        ("aes-128-cbc", &[1u8; 16][..], &[2u8; 16][..]),
        ("aes-256-ecb", &[1u8; 32][..], &[][..]),
    ] {
        let handle = feed(alg, key, iv, &[3; 16], true);
        let error = step(handle, "final", &[]).expect_err(alg);
        assert_eq!(
            field(error, b"code").as_deref(),
            Some("ERR_OSSL_BAD_DECRYPT")
        );
        assert_eq!(field(error, b"reason").as_deref(), Some("bad decrypt"));
        assert_eq!(
            field(error, b"library").as_deref(),
            Some("Provider routines")
        );
        assert_eq!(
            field(error, b"message").as_deref(),
            Some("error:1C800064:Provider routines::bad decrypt")
        );
        let again = step(handle, "final", &[]).expect_err("final twice");
        assert_eq!(field(again, b"message").as_deref(), Some("Invalid state"));
    }
}

#[test]
fn final_rejects_a_partial_block_as_wrong_final_block_length() {
    for (input, auto_padding) in [
        (&[3u8; 15][..], true),
        (&[][..], true),
        (&[3u8; 15][..], false),
    ] {
        let handle = feed("aes-128-cbc", &[1; 16], &[2; 16], input, auto_padding);
        let error = step(handle, "final", &[]).expect_err("partial block");
        assert_eq!(
            field(error, b"code").as_deref(),
            Some("ERR_OSSL_WRONG_FINAL_BLOCK_LENGTH")
        );
    }
    let handle = feed("aes-128-cbc", &[1; 16], &[2; 16], &[], false);
    assert!(step(handle, "final", &[]).is_ok());
}

#[test]
fn create_rejects_bad_algorithm_iv_and_key() {
    assert!(decipher("aes-999-cbc", &[1; 16], &[2; 16]).is_err());
    assert!(decipher("aes-128-cbc", &[1; 16], &[2; 15]).is_err());
    assert!(decipher("aes-128-cbc", &[1; 15], &[2; 16]).is_err());
    assert!(decipher("aes-128-ecb", &[1; 16], &[2; 16]).is_err());
    assert!(decipher("aes-128-cbc", &[1; 16], &[2; 16]).is_ok());
}

#[test]
fn key_unwrap_rejects_at_update_and_final_needs_a_good_update() {
    let iv = [0xa6u8; 8];
    let bad = feed_err("id-aes128-wrap", &[1; 16], &iv, &[3; 24]);
    assert_eq!(
        field(bad.1, b"message").as_deref(),
        Some("Trying to add data in unsupported state")
    );
    assert_eq!(field(bad.1, b"code"), None);
    let error = step(bad.0, "final", &[]).expect_err("final without a good update");
    assert_eq!(
        field(error, b"message").as_deref(),
        Some("Unsupported state")
    );

    // RFC 3394 4.1: 128-bit key data wrapped with a 128-bit KEK.
    let kek: Vec<u8> = (0u8..16).collect();
    let wrapped = hex("1fa68b0a8112b447aef34bd8fb5a7b829d3e862371d2cfe5");
    let handle = decipher("id-aes128-wrap", &kek, &iv).expect("a valid decipher");
    let data = perry_runtime::value::js_nanbox_pointer(buffer(&wrapped));
    let plain = step(handle, "update", &[data]).expect("unwrap at update");
    assert_eq!(
        unsafe { bytes_from_ptr(arg_ptr(plain)) },
        hex("00112233445566778899aabbccddeeff")
    );
    assert!(step(handle, "update", &[data]).is_err());
    assert!(step(handle, "final", &[]).is_ok());
}

fn feed_err(alg: &str, key: &[u8], iv: &[u8], input: &[u8]) -> (f64, f64) {
    let handle = decipher(alg, key, iv).expect("a valid decipher");
    let data = perry_runtime::value::js_nanbox_pointer(buffer(input));
    (
        handle,
        step(handle, "update", &[data]).expect_err("rejected update"),
    )
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}
