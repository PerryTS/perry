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
fn an_aead_decipher_returns_the_bytes_of_every_update() {
    for (alg, key) in [
        ("aes-128-gcm", &[1u8; 16][..]),
        ("chacha20-poly1305", &[1u8; 32][..]),
    ] {
        let handle = feed(alg, key, &[2; 12], &[3; 5], true);
        for length in [1usize, 16, 23] {
            let data = perry_runtime::value::js_nanbox_pointer(buffer(&vec![3; length]));
            let piece = step(handle, "update", &[data]).unwrap();
            let piece = JSValue::from_bits(piece.to_bits())
                .as_pointer::<perry_runtime::buffer::BufferHeader>();
            assert_eq!(
                perry_runtime::buffer::js_buffer_length(piece) as usize,
                length,
                "{alg}"
            );
        }
        // Without a tag the text is not authentic. Like Node, chacha20-poly1305
        // checks one only when `authTagLength` was given.
        let end = step(handle, "final", &[]);
        assert_eq!(end.is_err(), alg == "aes-128-gcm", "{alg}");
    }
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
        unsafe { bytes_from_value_bits(plain.to_bits()) },
        Some(hex("00112233445566778899aabbccddeeff"))
    );
    assert!(step(handle, "update", &[data]).is_err());
    assert!(step(handle, "final", &[]).is_ok());
}

#[test]
fn key_wrap_uses_the_callers_iv() {
    // Ciphertexts from node 26.12.1: key bytes 7, IV bytes 3, data bytes 0x41.
    for (kind, expected) in [
        (
            named("aes-128-wrap"),
            "a619b1ac915f09138e456b5f01b21905b365b7d8556267b1",
        ),
        (
            named("aes-192-wrap"),
            "80e72a309f91c5d4baf43dffa8ca5457fdf33e9567f310e8",
        ),
        (
            named("aes-256-wrap"),
            "c209b20dd5fdbe679a7a70a9e24e6c550e9f5b54b25616f2",
        ),
    ] {
        let key = vec![7; kind.key_len];
        let wrapped = hex(expected);
        let wrap = |data: &[u8]| key_wrap(kind, true, &key, &[3; 8], data);
        let unwrap = |iv: &[u8], data: &[u8]| key_wrap(kind, false, &key, iv, data);
        assert_eq!(wrap(&[0x41; 16]).as_deref(), Some(&wrapped[..]));
        assert_eq!(unwrap(&[3; 8], &wrapped), Some(vec![0x41; 16]));
        assert_eq!(unwrap(&[0xa6; 8], &wrapped), None);
        for len in [8, 20] {
            assert_eq!(wrap(&vec![0x41; len]), None);
        }
        for len in [4, 8, 16, 20] {
            assert_eq!(unwrap(&[3; 8], &wrapped[..len]), None);
        }
    }
}

#[test]
fn cipher_names_and_nids_are_unambiguous() {
    let names = cipher_names();
    assert!(names.is_sorted_by(|a, b| a < b), "a name is listed twice");
    for name in names {
        let kind = named(name);
        assert_eq!(cipher_by_nid(kind.nid).unwrap().name, kind.name);
        assert!(kind.accepts_iv_len(kind.iv_len), "{name}");
    }
}

fn named(name: &str) -> CipherKind {
    cipher_by_name(name).unwrap()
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
