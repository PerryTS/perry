//! The texts of public keys that `createPublicKey` must not refuse.
use super::*;

const CERTIFICATE_OF_P256: &str = "\
-----BEGIN CERTIFICATE-----
MIIBTTCB9KADAgECAhQFlZtYMlmI2KFeEJYROhYiuywXUTAKBggqhkjOPQQDAjAM
MQowCAYDVQQDDAF0MCAXDTI2MTIyOTAwMTYxNloYDzIxMjYxMjA1MDAxNjE2WjAM
MQowCAYDVQQDDAF0MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEBPDRlhEdIuuK
1RZUets7+gZYLzvez8eNWhxdV6LhrH+wdBggtqqIlpBcPRRxRqVIY7jI+UAbqp3J
bPVT68U6OKMyMDAwHQYDVR0OBBYEFM06v+YA+kUuBg724+0g/Rc2l4NBMA8GA1Ud
EwEB/wQFMAMBAf8wCgYIKoZIzj0EAwIDSAAwRQIhAPo+TuiRXWZ9inITeNRkuequ
Z1l3R12uJoEzuPFf3G7EAiB65cr75uW6iaJDjXlDU2l2Q8cJ9fWV22aEiev4zi71
kA==
-----END CERTIFICATE-----
";
const P256: &str = "\
-----BEGIN PUBLIC KEY-----
MFkwEwYHKoZIzj0CAQYIKoZIzj0DAQcDQgAEBPDRlhEdIuuK1RZUets7+gZYLzve
z8eNWhxdV6LhrH+wdBggtqqIlpBcPRRxRqVIY7jI+UAbqp3JbPVT68U6OA==
-----END PUBLIC KEY-----
";
const ED448: &str = "\
-----BEGIN PUBLIC KEY-----
MEMwBQYDK2VxAzoAthbH4IXh62rCHc0vILLyq2oPzNrBhgWZv+ddCezsZ6x306WB
dcsZKeUji/Rm6tpHT4xA1FsbwZ4A
-----END PUBLIC KEY-----
";
const RSA_PSS: &str = "\
-----BEGIN PUBLIC KEY-----
MIGdMAsGCSqGSIb3DQEBCgOBjQAwgYkCgYEAwLE/JGmmXBPbBjhhViRQbHOjN8FK
9BswZYBESWo8GEM2G9VsD7BnB2+5uB9ASUAvLg+XP3QTCJEeejoTc2DPlmwr+/s/
48LKNdnC8FHy8pb5K9QtyyrCOISpj8d2N0NwTfT1BAm56dtUVjd2Kftaybf+3Xio
eS8waD9CTKD0LLcCAwEAAQ==
-----END PUBLIC KEY-----
";
const P224: &str = "\
-----BEGIN PUBLIC KEY-----
ME4wEAYHKoZIzj0CAQYFK4EEACEDOgAE00u+aq3czrXLMfNUMJ2hNe89POjoXnQF
Q79MaRkpmqW2KSke1yKTTkGHGHPhP3OG9TQBCLfDDEY=
-----END PUBLIC KEY-----
";

#[test]
fn a_certificate_gives_its_public_key() {
    assert_eq!(public_key_block(CERTIFICATE_OF_P256).as_deref(), Some(P256));
    let text = format!("Subject: CN=t\r\n{CERTIFICATE_OF_P256}more text");
    assert_eq!(public_pem_from_text(&text).as_deref(), Some(P256));
    // A key goes before a certificate, wherever it is.
    let text = format!("{CERTIFICATE_OF_P256}{ED448}");
    assert_eq!(public_key_block(&text).as_deref(), Some(ED448));
}

#[test]
fn a_key_of_a_type_that_perry_cannot_use_is_still_a_public_key() {
    for (text, name) in [(ED448, "ed448"), (P224, "ec")] {
        assert_eq!(public_pem_from_text(text), None);
        assert_eq!(unsupported_public_key(text).as_deref(), Some(text));
        assert_eq!(unsupported_key_type(text), Some(name));
        assert_eq!(key_refusal(text), UNSUPPORTED_KEY_TYPE);
    }
}

#[test]
fn an_rsa_pss_key_stays_one() {
    assert_eq!(public_pem_from_text(RSA_PSS).as_deref(), Some(RSA_PSS));
}

#[test]
fn a_damaged_public_key_is_refused_with_its_reason() {
    let unread = |text: &str| {
        assert_eq!(public_pem_from_text(text), None, "{text}");
        assert_eq!(unsupported_public_key(text), None, "{text}");
        public_key_refusal(text).1
    };
    for text in [
        P256.replace("MFkw", "MF*w"),
        P256.replace('\n', "\\n"),
        CERTIFICATE_OF_P256.replace("-----END", "END"),
        P256.replace("PUBLIC", "RSA PUBLIC"),
        "secret".to_string(),
    ] {
        assert_eq!(unread(&text), "ERR_OSSL_UNSUPPORTED", "{text}");
    }
    let wrong_tag = CERTIFICATE_OF_P256.replace("MII", "NII");
    assert_eq!(unread(&wrong_tag), "ERR_OSSL_ASN1_WRONG_TAG");
    // The first public key decides, whatever comes after it.
    let block =
        |body: &str| format!("-----BEGIN PUBLIC KEY-----\n{body}\n-----END PUBLIC KEY-----\n");
    for (body, code) in [
        ("AAAA", "ERR_OSSL_ASN1_WRONG_TAG"),
        ("MAMCAQE=", "ERR_OSSL_ASN1_WRONG_TAG"),
        ("MAA=", "ERR_OSSL_ASN1_FIELD_MISSING"),
        ("MAIwAA==", "ERR_OSSL_ASN1_FIELD_MISSING"),
        ("MA==", "ERR_OSSL_ASN1_HEADER_TOO_LONG"),
        ("MIIB", "ERR_OSSL_ASN1_HEADER_TOO_LONG"),
        ("MFkw", "ERR_OSSL_ASN1_TOO_LONG"),
    ] {
        assert_eq!(unread(&format!("{}{P256}", block(body))), code, "{body}");
    }
}

/// Every cut of a certificate is read without a panic.
#[test]
fn a_cut_certificate_is_no_key() {
    let (_, der) = pem::decode_vec(CERTIFICATE_OF_P256.as_bytes()).unwrap();
    let key = certificate_spki(&der).unwrap();
    assert!(spki_type(key).is_some());
    for length in 0..der.len() {
        assert_eq!(certificate_spki(&der[..length]), None);
    }
    for length in 0..key.len() {
        assert_eq!(spki_type(&key[..length]), None);
    }
}
