//! Keys that Node reads and Perry cannot use: DSA, DH, Ed448, X448, other
//! curves and the like. `createPrivateKey` and `createPublicKey` return a
//! KeyObject for them, and every use of it but the `pkcs8` or `spki` export
//! throws [`UNSUPPORTED_KEY_TYPE`].
use super::*;
use pkcs8::der::pem;

/// The `asymmetric_key_meta` type id of a key that Perry cannot use.
pub(crate) const ASYM_UNSUPPORTED: u8 = 0;

pub(super) const UNSUPPORTED_KEY_TYPE: KeyRefusal = (
    "The key type is not supported",
    "ERR_CRYPTO_UNSUPPORTED_OPERATION",
);

pub(crate) const INTEGER: u8 = 0x02;
pub(crate) const BIT_STRING: u8 = 0x03;
pub(crate) const OCTET_STRING: u8 = 0x04;
pub(crate) const OID: u8 = 0x06;
pub(crate) const SEQUENCE: u8 = 0x30;

pub(crate) struct Value<'a> {
    pub(crate) tag: u8,
    pub(crate) content: &'a [u8],
    pub(crate) encoded: &'a [u8],
}

/// Takes the first DER value off `input`.
pub(crate) fn next<'a>(input: &mut &'a [u8]) -> Option<Value<'a>> {
    let all: &'a [u8] = input;
    let (&tag, rest) = all.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (length, rest) = if first < 0x80 {
        (usize::from(first), rest)
    } else {
        let (length, rest) = rest.split_at_checked(usize::from(first & 0x7f))?;
        if !(1..=4).contains(&length.len()) {
            return None;
        }
        let length = length
            .iter()
            .fold(0usize, |sum, &byte| (sum << 8) | usize::from(byte));
        (length, rest)
    };
    let (content, rest) = rest.split_at_checked(length)?;
    *input = rest;
    Some(Value {
        tag,
        content,
        encoded: &all[..all.len() - rest.len()],
    })
}

/// The content of the first value of `input`, taken off, when it has `tag`.
pub(crate) fn take<'a>(input: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    next(input)
        .filter(|value| value.tag == tag)
        .map(|value| value.content)
}

/// The content of the only value of `input`, when it has `tag`.
pub(crate) fn only(mut input: &[u8], tag: u8) -> Option<&[u8]> {
    take(&mut input, tag).filter(|_| input.is_empty())
}

/// Whether `content` starts with values of these `tags`.
fn starts_with(mut content: &[u8], tags: &[u8]) -> bool {
    tags.iter().all(|&tag| take(&mut content, tag).is_some())
}

pub(crate) fn encode(tag: u8, parts: &[&[u8]]) -> Zeroizing<Vec<u8>> {
    let length: usize = parts.iter().map(|part| part.len()).sum();
    let mut out = Zeroizing::new(Vec::with_capacity(length + 10));
    out.push(tag);
    if length < 0x80 {
        out.push(length as u8);
    } else {
        let bytes = length.to_be_bytes();
        let used = &bytes[length.leading_zeros() as usize / 8..];
        out.push(0x80 | used.len() as u8);
        out.extend_from_slice(used);
    }
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

/// PKCS#8 with the encoded algorithm `oid`, its encoded parameters and the
/// content of its private key.
pub(crate) fn pkcs8(oid: &[u8], params: &[u8], key: &[u8]) -> Zeroizing<Vec<u8>> {
    let algorithm = encode(SEQUENCE, &[oid, params]);
    let key = encode(OCTET_STRING, &[key]);
    encode(SEQUENCE, &[&[INTEGER, 1, 0], &algorithm, &key])
}

/// `ECPrivateKey ::= SEQUENCE { 1, privateKey, [0] parameters, [1] publicKey }`.
/// The version can be any number of up to four bytes without padding, as in
/// OpenSSL.
pub(crate) struct EcKey<'a> {
    version: &'a [u8],
    pub(crate) secret: &'a [u8],
    pub(crate) params: Option<Value<'a>>,
    pub(crate) public: &'a [u8],
}

pub(crate) fn ec_key(mut fields: &[u8]) -> Option<EcKey<'_>> {
    let is_version = |value: &Value| {
        let padded = matches!(value.content, [0, 0..=0x7f, ..] | [0xff, 0x80..=0xff, ..]);
        value.tag == INTEGER && value.content.len() <= 4 && !padded
    };
    let version = next(&mut fields).filter(is_version)?;
    let secret = next(&mut fields).filter(|value| value.tag == OCTET_STRING)?;
    let mut key = EcKey {
        version: version.encoded,
        secret: secret.encoded,
        params: None,
        public: &[],
    };
    if fields.first() == Some(&0xa0) {
        let mut params = take(&mut fields, 0xa0)?;
        key.params = Some(next(&mut params).filter(|_| params.is_empty())?);
    }
    if !fields.is_empty() {
        key.public = fields;
        only(fields, 0xa1)?;
    }
    Some(key)
}

/// The `asymmetricKeyType` of a key on a curve that OpenSSL knows, or whose
/// parameters are given in full.
pub(crate) fn ec_type(params: &Value) -> Option<&'static str> {
    // The coefficient b of SM2.
    const SM2_B: &[u8] = &[
        0x28, 0xe9, 0xfa, 0x9e, 0x9d, 0x9f, 0x5e, 0x34, 0x4d, 0x5a, 0x9e, 0x4b, 0xcf, 0x65, 0x09,
        0xa7, 0xf3, 0x97, 0x89, 0xf5, 0x15, 0xab, 0x8f, 0x92, 0xdd, 0xbc, 0xbd, 0x41, 0x4d, 0x94,
        0x0e, 0x93,
    ];
    match (params.tag, params.content) {
        // SM2, which Node gives no name.
        (OID, [0x2a, 0x81, 0x1c, 0xcf, 0x55, 0x01, 0x82, 0x2d]) => Some(""),
        // X9.62, SECG, Brainpool and WAP.
        (OID, [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, ..])
        | (OID, [0x2b, 0x81, 0x04, 0x00, ..])
        | (OID, [0x2b, 0x24, 0x03, 0x03, 0x02, 0x08, 0x01, 0x01, ..])
        | (OID, [0x67, 0x2b, 0x01, 0x04, ..]) => Some("ec"),
        (SEQUENCE, params) => {
            let tags = [INTEGER, SEQUENCE, SEQUENCE, OCTET_STRING, INTEGER];
            let is_sm2 = params.windows(SM2_B.len()).any(|bytes| bytes == SM2_B);
            starts_with(params, &tags).then_some(if is_sm2 { "" } else { "ec" })
        }
        _ => None,
    }
}

fn is_rsa_key(key: &[u8]) -> bool {
    let Some(mut fields) = only(key, SEQUENCE) else {
        return false;
    };
    let version = take(&mut fields, INTEGER);
    let numbers = (0..8).all(|_| take(&mut fields, INTEGER).is_some());
    // Version 1 must have the primes after the second; OpenSSL does not check any
    // other version.
    numbers
        && match fields {
            [] => version.is_some_and(|version| version != [1]),
            _ => only(fields, SEQUENCE).is_some(),
        }
}

/// Whether `length` is that of an ML-DSA or ML-KEM key: the seed, the expanded
/// key, or the expanded key with the public one, bare or as DER. Perry reads the
/// form with seed and expanded key, so one that comes here does not match.
fn is_ml_key(length: usize, seed: usize, expanded: usize, public: usize) -> bool {
    [
        seed,
        seed + 2,
        expanded,
        expanded + 4,
        expanded + public + 4,
    ]
    .contains(&length)
}

/// The `asymmetricKeyType` of the PKCS#8 key `der`, empty when Node gives it no
/// name. `None` when it is no key of a type that Node reads.
pub(crate) fn pkcs8_type(mut der: &[u8]) -> Option<&'static str> {
    let mut info = take(&mut der, SEQUENCE)?;
    take(&mut info, INTEGER).filter(|version| matches!(version, [0 | 1]))?;
    let mut algorithm = take(&mut info, SEQUENCE)?;
    let key = take(&mut info, OCTET_STRING)?;
    let oid = take(&mut algorithm, OID)?;
    let bare = algorithm.is_empty();
    let has_length = |length| bare && only(key, OCTET_STRING).is_some_and(|k| k.len() == length);
    // The numbers of DSA and DH parameters, and the one of the key.
    let numbers = |count| {
        starts_with(key, &[INTEGER])
            && only(algorithm, SEQUENCE).is_some_and(|p| starts_with(p, &[INTEGER; 3][..count]))
    };
    let (valid, name) = match oid {
        [0x2b, 0x65, 0x6e] => (has_length(32), "x25519"),
        [0x2b, 0x65, 0x6f] => (has_length(56), "x448"),
        [0x2b, 0x65, 0x70] => (has_length(32), "ed25519"),
        [0x2b, 0x65, 0x71] => (has_length(57), "ed448"),
        [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01] => {
            let name = ec_type(&next(&mut algorithm)?)?;
            (only(key, SEQUENCE).and_then(ec_key).is_some(), name)
        }
        [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01] => (numbers(3), "dsa"),
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x03, 0x01] => (numbers(2), "dh"),
        // X9.42 DH.
        [0x2a, 0x86, 0x48, 0xce, 0x3e, 0x02, 0x01] => (numbers(3), ""),
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01] => (is_rsa_key(key), "rsa"),
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a] => (is_rsa_key(key), "rsa-pss"),
        [
            0x60,
            0x86,
            0x48,
            0x01,
            0x65,
            0x03,
            0x04,
            family @ (3 | 4),
            id,
        ] if bare => {
            let length = key.len();
            match (*family, *id) {
                (3, 17) => (is_ml_key(length, 32, 2560, 1312), "ml-dsa-44"),
                (3, 18) => (is_ml_key(length, 32, 4032, 1952), "ml-dsa-65"),
                (3, 19) => (is_ml_key(length, 32, 4896, 2592), "ml-dsa-87"),
                (4, 1) => (is_ml_key(length, 64, 1632, 800), "ml-kem-512"),
                (4, 2) => (is_ml_key(length, 64, 2400, 1184), "ml-kem-768"),
                (4, 3) => (is_ml_key(length, 64, 3168, 1568), "ml-kem-1024"),
                (3, 20) => (length == 64, "slh-dsa-sha2-128s"),
                (3, 21) => (length == 64, "slh-dsa-sha2-128f"),
                (3, 22) => (length == 96, "slh-dsa-sha2-192s"),
                (3, 23) => (length == 96, "slh-dsa-sha2-192f"),
                (3, 24) => (length == 128, "slh-dsa-sha2-256s"),
                (3, 25) => (length == 128, "slh-dsa-sha2-256f"),
                (3, 26) => (length == 64, "slh-dsa-shake-128s"),
                (3, 27) => (length == 64, "slh-dsa-shake-128f"),
                (3, 28) => (length == 96, "slh-dsa-shake-192s"),
                (3, 29) => (length == 96, "slh-dsa-shake-192f"),
                (3, 30) => (length == 128, "slh-dsa-shake-256s"),
                (3, 31) => (length == 128, "slh-dsa-shake-256f"),
                _ => return None,
            }
        }
        _ => return None,
    };
    valid.then_some(name)
}

/// The key in `pem` as PKCS#8 PEM, when it is a well-formed private key of a
/// type that Node reads. For a key that Perry's own parsers refuse.
pub(super) fn unsupported_private_key(pem: &str) -> Option<Zeroizing<String>> {
    let (label, der) = pem::decode_vec(pem.as_bytes()).ok()?;
    let der = Zeroizing::new(der);
    let key = next(&mut der.as_slice()).filter(|value| value.tag == SEQUENCE)?;
    let der = match label {
        PRIVATE_KEY_LABEL => Zeroizing::new(key.encoded.to_vec()),
        "RSA PRIVATE KEY" => pkcs8(RSA_ENCRYPTION, &[0x05, 0], key.encoded),
        "EC PRIVATE KEY" => {
            const EC: &[u8] = b"\x06\x07\x2a\x86\x48\xce\x3d\x02\x01";
            let key = ec_key(key.content)?;
            // The curve goes from the key to the algorithm.
            let bare = encode(SEQUENCE, &[key.version, key.secret, key.public]);
            pkcs8(EC, key.params?.encoded, &bare)
        }
        "DSA PRIVATE KEY" => {
            const DSA: &[u8] = b"\x06\x07\x2a\x86\x48\xce\x38\x04\x01";
            // Version, p, q, g, public key, private key.
            let mut fields = key.content;
            let mut number = || next(&mut fields).filter(|value| value.tag == INTEGER);
            number()?;
            let params = [number()?, number()?, number()?].map(|value| value.encoded);
            number()?;
            let secret = number()?.encoded;
            // The numbers of another kind of key are more.
            if !fields.is_empty() {
                return None;
            }
            pkcs8(DSA, &encode(SEQUENCE, &params), secret)
        }
        _ => return None,
    };
    pkcs8_type(&der)?;
    let pem = pem::encode_string(PRIVATE_KEY_LABEL, pem::LineEnding::LF, &der);
    pem.ok().map(Zeroizing::new)
}

const RSA_ENCRYPTION: &[u8] = b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01";
const TRUSTED_CERTIFICATE: &str = "TRUSTED CERTIFICATE";
const PUBLIC_LABELS: [&str; 5] = [
    "PUBLIC KEY",
    "RSA PUBLIC KEY",
    "CERTIFICATE",
    "X509 CERTIFICATE",
    TRUSTED_CERTIFICATE,
];

/// The first public key of `text`, or else the key of its first certificate, as
/// SPKI PEM. OpenSSL reads a block between other blocks and text; the parsers
/// want one clean block.
pub(super) fn public_key_block(text: &str) -> Option<String> {
    if damaged_block(text, "PUBLIC KEY").is_some() {
        return None;
    }
    let der = PUBLIC_LABELS.iter().find_map(|label| {
        let der = pem_block(text, label)?;
        let content = only(&der, SEQUENCE);
        match *label {
            "PUBLIC KEY" => content.map(|_| der.to_vec()),
            "RSA PUBLIC KEY" => {
                // A PKCS#1 private key given as DER has this label too, and
                // more than a modulus and an exponent.
                let mut fields = content?;
                take(&mut fields, INTEGER)?;
                take(&mut fields, INTEGER)?;
                let algorithm = encode(SEQUENCE, &[RSA_ENCRYPTION, &[0x05, 0]]);
                let key = encode(BIT_STRING, &[&[0], &der]);
                let spki = encode(SEQUENCE, &[&algorithm, &key]).to_vec();
                fields.is_empty().then_some(spki)
            }
            // A trusted certificate has more data after it.
            _ => certificate_spki(&der).map(<[u8]>::to_vec),
        }
    })?;
    pem::encode_string("PUBLIC KEY", pem::LineEnding::LF, &der).ok()
}

/// The encoded SubjectPublicKeyInfo of the X.509 certificate `der`.
fn certificate_spki(mut der: &[u8]) -> Option<&[u8]> {
    let mut certificate = take(&mut der, SEQUENCE)?;
    let mut fields = take(&mut certificate, SEQUENCE)?;
    if fields.first() == Some(&0xa0) {
        take(&mut fields, 0xa0)?;
    }
    take(&mut fields, INTEGER)?;
    // Signature algorithm, issuer, validity and subject.
    for _ in 0..4 {
        take(&mut fields, SEQUENCE)?;
    }
    next(&mut fields)
        .filter(|value| value.tag == SEQUENCE)
        .map(|value| value.encoded)
}

/// What OpenSSL says of the first block of `text` with this `label`, when its
/// bytes are no structure of an SPKI or a certificate. Both start with a
/// SEQUENCE in a SEQUENCE.
fn damaged_block(text: &str, label: &str) -> Option<KeyRefusal> {
    const WRONG_TAG: KeyRefusal = (
        "error:068000A8:asn1 encoding routines::wrong tag",
        "ERR_OSSL_ASN1_WRONG_TAG",
    );
    const FIELD_MISSING: KeyRefusal = (
        "error:06800079:asn1 encoding routines::field missing",
        "ERR_OSSL_ASN1_FIELD_MISSING",
    );
    const TOO_LONG: KeyRefusal = (
        "error:0680009B:asn1 encoding routines::too long",
        "ERR_OSSL_ASN1_TOO_LONG",
    );
    const HEADER_TOO_LONG: KeyRefusal = (
        "error:0680007B:asn1 encoding routines::header too long",
        "ERR_OSSL_ASN1_HEADER_TOO_LONG",
    );
    let der = pem_block(text, label)?;
    let header = match der.get(1) {
        Some(&length) if length > 0x80 => 2 + usize::from(length & 0x7f),
        _ => 2,
    };
    if der.len() < header {
        return Some(HEADER_TOO_LONG);
    }
    if der[0] != SEQUENCE {
        return Some(WRONG_TAG);
    }
    let Some(Value { mut content, .. }) = next(&mut der.as_slice()) else {
        return Some(TOO_LONG);
    };
    match next(&mut content) {
        None if content.is_empty() => Some(FIELD_MISSING),
        Some(first) if first.tag == SEQUENCE && first.content.is_empty() => Some(FIELD_MISSING),
        Some(first) if first.tag != SEQUENCE => Some(WRONG_TAG),
        _ => None,
    }
}

/// Whether `text` has the first line of a public key or a certificate,
/// readable or not. OpenSSL passes over a trusted certificate that it cannot
/// read.
pub(super) fn names_public_key(text: &str) -> bool {
    text.match_indices("-----BEGIN ").any(|(at, begin)| {
        let label = &text[at + begin.len()..];
        PUBLIC_LABELS.iter().any(|name| {
            *name != TRUSTED_CERTIFICATE
                && label
                    .strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with("-----"))
        })
    })
}

/// The `asymmetricKeyType` of the SPKI `der`, empty when Node gives it no name
/// or its algorithm is unknown. `None` when it is no SPKI.
fn spki_type(der: &[u8]) -> Option<&'static str> {
    let mut info = only(der, SEQUENCE)?;
    let mut algorithm = take(&mut info, SEQUENCE)?;
    only(info, BIT_STRING)?;
    Some(match take(&mut algorithm, OID)? {
        [0x2b, 0x65, 0x6f] => "x448",
        [0x2b, 0x65, 0x71] => "ed448",
        [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01] => next(&mut algorithm)
            .as_ref()
            .and_then(ec_type)
            .unwrap_or_default(),
        [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01] => "dsa",
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x03, 0x01] => "dh",
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01] => "rsa",
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a] => "rsa-pss",
        _ => "",
    })
}

/// The key in `pem` as SPKI PEM, when it is a well-formed public key. For a
/// key that Perry's own parsers refuse.
pub(super) fn unsupported_public_key(pem: &str) -> Option<String> {
    let block = public_key_block(pem)?;
    spki_type(&pem::decode_vec(block.as_bytes()).ok()?.1)?;
    Some(block)
}

/// The `asymmetricKeyType` of the text of a KeyObject with [`ASYM_UNSUPPORTED`].
pub(crate) fn unsupported_key_type(pem: &str) -> Option<&'static str> {
    let (label, der) = pem::decode_vec(pem.as_bytes()).ok()?;
    let der = Zeroizing::new(der);
    let name = match label {
        "PUBLIC KEY" => spki_type(&der),
        _ => pkcs8_type(&der),
    };
    name.filter(|name| !name.is_empty())
}

/// Why no public key could be read from `pem`.
pub(super) fn public_key_refusal(pem: &str) -> KeyRefusal {
    ["PUBLIC KEY", "CERTIFICATE", "X509 CERTIFICATE"]
        .iter()
        .find_map(|label| damaged_block(pem, label))
        .unwrap_or_else(|| key_refusal(pem))
}

/// Why no key could be read from `pem`.
pub(super) fn key_refusal(pem: &str) -> KeyRefusal {
    if unsupported_private_key(pem).is_some() || unsupported_public_key(pem).is_some() {
        UNSUPPORTED_KEY_TYPE
    } else {
        UNSUPPORTED_KEY
    }
}

#[cfg(test)]
#[path = "public_key_tests.rs"]
mod public_key_tests;
