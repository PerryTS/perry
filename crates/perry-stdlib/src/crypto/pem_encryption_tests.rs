use super::*;

const PLAIN: &str = "-----BEGIN EC PRIVATE KEY-----
MHcCAQEEIAcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHoAoGCCqGSM49
AwEHoUQDQgAEHhhTL9R1TALzBB2cdc6zO4P/2BrHzk/ogsyxyYvFiW6kbDEcTi/0
DdlqNlPm5FRF0y3+SG7O11x6kMahiIHAow==
-----END EC PRIVATE KEY-----
";

// `PLAIN` as Node writes it with the passphrase "secret".
const AES_128: &str = "-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: AES-128-CBC,B15E678DF459146F21DEF2DA4C2910D6

IL/lSn7RnzuRRpK/DE0LSXg0ai4dOku3e3D/0r++fizF2K+DM8STDCGQPhSCNVQh
+QLeaaNPuVB5HFG/7Fx3ivx5dAKFNfpz4haRHV58URIJCBVQRKKiKBoYUMLNXShM
FIB7gtmOVnTljRL1LI1jbn5L6gZF+khXDwwkPySXZs0=
-----END EC PRIVATE KEY-----
";
const DES_EDE3: &str = "-----BEGIN EC PRIVATE KEY-----
Proc-Type: 4,ENCRYPTED
DEK-Info: DES-EDE3-CBC,833AE535D386DC42

Y6Xwt2znQmEnzGxYrRelyGWj/dRrXXTqsoMC6cMh+5fXG+zbSBKPMU7g/KYQx67M
tIFF/wIVH/pzwMJbZTbnz7ul0o/CARY9JBug19USUbLaBvf4gPNPHgjtE+ad5wCo
ZxdGj+dmJH6ULtdPPElWrVY3SeVWs5Le76NRsDHERT4=
-----END EC PRIVATE KEY-----
";

fn der(pem: &str) -> Vec<u8> {
    pem::decode_vec(pem.as_bytes()).unwrap().1
}

fn open(text: &str, passphrase: &[u8]) -> Result<Vec<u8>, KeyRefusal> {
    let (head, body) = text.split_once("\n\n").unwrap();
    let info = dek_info(head.lines().skip(1))?.unwrap();
    let body: String = body
        .lines()
        .take_while(|line| !line.starts_with('-'))
        .collect();
    let data = Zeroizing::new(perry_runtime::buffer::decode_base64(body.as_bytes()));
    let der = info.decrypt(data, passphrase).ok_or(BAD_DECRYPT)?;
    Ok(der.to_vec())
}

#[test]
fn keys_that_node_encrypted_open() {
    for text in [AES_128, DES_EDE3] {
        assert_eq!(open(text, b"secret"), Ok(der(PLAIN)));
        assert_ne!(open(text, b"other"), Ok(der(PLAIN)));
    }
}

#[test]
fn a_traditional_pem_opens_again_with_every_cipher() {
    for (cipher, name) in [
        ("aes-128-cbc", "AES-128-CBC"),
        ("AES192", "AES-192-CBC"),
        ("aes-256-cbc", "AES-256-CBC"),
        ("des3", "DES-EDE3-CBC"),
    ] {
        let secret = Zeroizing::new(b"secret".to_vec());
        let encryption = KeyEncryption::new(cipher, secret).unwrap();
        let text = encryption.encrypt_traditional(PLAIN).unwrap();
        let start =
            format!("-----BEGIN EC PRIVATE KEY-----\nProc-Type: 4,ENCRYPTED\nDEK-Info: {name},");
        assert!(text.starts_with(&start), "{text}");
        assert_eq!(open(&text, b"secret"), Ok(der(PLAIN)));
    }
}

#[test]
fn only_cbc_ciphers_encrypt_a_key() {
    for name in [
        "aes-256-gcm",
        "aes-128-ctr",
        "aes-128-ecb",
        "chacha20-poly1305",
        "nope",
        "",
    ] {
        assert!(
            KeyEncryption::new(name, Zeroizing::new(Vec::new())).is_none(),
            "{name}"
        );
    }
}

#[test]
fn headers_are_refused_as_openssl_refuses_them() {
    let refusal = |lines: &[&'static str]| dek_info(lines.iter().copied()).err();
    let kind = "Proc-Type: 4,ENCRYPTED";
    assert!(dek_info(["Comment: a"].into_iter()).unwrap().is_none());
    assert_eq!(refusal(&["Proc-Type: 3,ENCRYPTED"]), Some(UNSUPPORTED_KEY));
    assert_eq!(refusal(&["Proc-Type: 4,MIC-ONLY"]), Some(NOT_ENCRYPTED));
    assert_eq!(refusal(&[kind]), Some(NOT_DEK_INFO));
    for (info, expected) in [
        ("DEK-Info: NOPE,00", UNSUPPORTED_ENCRYPTION),
        ("DEK-Info: AES-128-CBC", UNSUPPORTED_ENCRYPTION),
        ("DEK-Info: AES-128-CBC,", BAD_IV),
        ("DEK-Info: AES-128-CBC,0011", BAD_IV),
        (
            "DEK-Info: AES-128-CBC,zz112233445566778899AABBCCDDEEFF",
            BAD_IV,
        ),
        (
            "DEK-Info: AES-128-CBC, 00112233445566778899AABBCCDDEEFF",
            BAD_IV,
        ),
    ] {
        assert_eq!(refusal(&[kind, info]), Some(expected), "{info}");
    }
    for info in [
        "DEK-Info:  aes-128-cbc,00112233445566778899aabbccddeeff",
        "DEK-Info: AES-128-CBC,00112233445566778899AABBCCDDEEFF00",
    ] {
        assert_eq!(refusal(&[kind, info]), None, "{info}");
    }
}
