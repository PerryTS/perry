use super::*;

/// The codes of Node 26.12.1 for DER that ends early or has no usable length.
#[test]
fn der_that_ends_early_has_the_code_of_openssl() {
    const MISSING: &str = "ERR_OSSL_ASN1_NOT_ENOUGH_DATA";
    const LONG: &str = "ERR_OSSL_ASN1_TOO_LONG";
    const HEADER: &str = "ERR_OSSL_ASN1_HEADER_TOO_LONG";
    const OTHER: &str = "ERR_OSSL_UNSUPPORTED";
    for (der, private, public) in [
        (&[][..], "", "ERR_OSSL_ASN1_TOO_SMALL"),
        (&[0x30], MISSING, HEADER),
        (&[0x30, 5], MISSING, LONG),
        (&[0x30, 5, 1], MISSING, LONG),
        (&[0x30, 0x81], MISSING, HEADER),
        (&[0x30, 0x82, 1], MISSING, HEADER),
        (&[0x30, 0x82, 1, 0], MISSING, LONG),
        (&[0x30, 0x84, 0x7f, 0xff, 0xff, 0xff], MISSING, LONG),
        (&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff], LONG, LONG),
        (&[0x30, 0x85, 0, 0, 0, 0], MISSING, HEADER),
        (&[0x30, 0x85, 0, 0, 0, 0, 5], MISSING, LONG),
        (&[0x30, 0x88, 0, 0, 0, 0, 0, 0, 0, 1], MISSING, LONG),
        (&[0x30, 0x89], LONG, HEADER),
        (&[0x1f, 0x81, 1], MISSING, HEADER),
        (&[0x3f, 1, 5], MISSING, LONG),
        (b"no key", MISSING, LONG),
    ] {
        assert_eq!(der_refusal(der, PRIVATE_KEY_LABEL).1, private, "{der:x?}");
        assert_eq!(der_refusal(der, "PUBLIC KEY").1, public, "{der:x?}");
        assert_eq!(der_refusal(der, "RSA PUBLIC KEY").1, OTHER, "{der:x?}");
    }
    // PKCS#1 holds both kinds: the version tells a private key.
    for version in [0, 1] {
        let start = [0x30, 0x82, 4, 0xa3, 2, 1, version];
        assert_eq!(der_refusal(&start, "RSA PUBLIC KEY").1, MISSING);
    }
    assert_eq!(der_refusal(&[0x30, 0], "EC PRIVATE KEY").1, OTHER);
    assert_eq!(der_refusal(&[0x30, 0xff], "RSA PUBLIC KEY").1, OTHER);
}
