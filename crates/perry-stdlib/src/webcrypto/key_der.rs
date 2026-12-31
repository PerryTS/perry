//! The SPKI and PKCS#8 forms of EC, Ed25519, Ed448, X25519 and X448 keys. Such
//! a CryptoKey stores the bare point, scalar or key, without an encoding.
use super::*;

use crate::crypto::unsupported_key::{
    BIT_STRING, EcKey, INTEGER, OCTET_STRING, OID, SEQUENCE, Value, ec_key, ec_type, encode, next,
    only, pkcs8, pkcs8_type, take,
};
use zeroize::Zeroizing;

const EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];

/// `[0]` and `[1]`, the attributes and the public key after a PKCS#8 private key.
const ATTRIBUTES: u8 = 0xa0;
const PUBLIC: u8 = 0x81;
const SET: u8 = 0x31;
/// `[1]` around a value, the public key in an `ECPrivateKey`.
const EC_PUBLIC: u8 = 0xa1;

const INVALID: &str = "Invalid keyData";
const OTHER_TYPE: &str = "Invalid key type";
const OTHER_CURVE: &str = "Named curve mismatch";

/// The algorithm identifier and the key length of an algorithm that RFC 8410
/// gives an encoding.
fn rfc8410(algo: KeyAlgo) -> Option<([u8; 3], usize)> {
    Some(match algo {
        KeyAlgo::X25519 => ([0x2b, 0x65, 0x6e], 32),
        KeyAlgo::X448 => ([0x2b, 0x65, 0x6f], 56),
        KeyAlgo::Ed25519 => ([0x2b, 0x65, 0x70], 32),
        KeyAlgo::Ed448 => ([0x2b, 0x65, 0x71], 57),
        _ => return None,
    })
}

fn curve_oid(curve: EcNamedCurve) -> &'static [u8] {
    match curve {
        EcNamedCurve::P256 => &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07],
        EcNamedCurve::P384 => &[0x2b, 0x81, 0x04, 0x00, 0x22],
        EcNamedCurve::P521 => &[0x2b, 0x81, 0x04, 0x00, 0x23],
    }
}

/// Whether [`to_der`] and [`from_der`] know the keys of `algo`.
pub(super) fn has_bare_material(algo: KeyAlgo) -> bool {
    rfc8410(algo).is_some() || is_ec_key_algo(algo)
}

/// The key `material` as SPKI when it is a public one, else as PKCS#8.
pub(super) fn to_der(algo: KeyAlgo, kind: KeyKind, material: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let public = kind == KeyKind::Public;
    if let Some((id, _)) = rfc8410(algo) {
        let oid = encode(OID, &[&id]);
        return Some(if public {
            let algorithm = encode(SEQUENCE, &[&oid]);
            let key = encode(BIT_STRING, &[&[0], material]);
            encode(SEQUENCE, &[&algorithm, &key])
        } else {
            pkcs8(&oid, &[], &encode(OCTET_STRING, &[material]))
        });
    }
    macro_rules! ec {
        ($public:ty, $secret:ty) => {
            if public {
                let key = <$public>::from_sec1_bytes(material).ok()?;
                key.to_public_key_der().ok()?.as_bytes().to_vec()
            } else {
                let key = <$secret>::from_slice(material).ok()?;
                key.to_pkcs8_der().ok()?.as_bytes().to_vec()
            }
        };
    }
    Some(Zeroizing::new(match ec_curve_for_key_algo(algo)? {
        EcNamedCurve::P256 => ec!(P256PublicKey, P256SecretKey),
        EcNamedCurve::P384 => ec!(P384PublicKey, P384SecretKey),
        EcNamedCurve::P521 => ec!(P521PublicKey, P521SecretKey),
    }))
}

/// Whether `rest` is what can follow the private key in PKCS#8: attributes, and
/// in version 1 a public key, which Node does not compare with the private one.
fn is_pkcs8_end(mut rest: &[u8], version: &[u8]) -> bool {
    if rest.first() == Some(&ATTRIBUTES) {
        let Some(mut attributes) = take(&mut rest, ATTRIBUTES) else {
            return false;
        };
        while !attributes.is_empty() {
            let values = take(&mut attributes, SEQUENCE).and_then(|mut attribute| {
                take(&mut attribute, OID)?;
                only(attribute, SET)
            });
            let Some(mut values) = values else {
                return false;
            };
            while !values.is_empty() {
                if next(&mut values).is_none() {
                    return false;
                }
            }
        }
    }
    // Some encoders put a whole BIT STRING into `[1]`, which OpenSSL reads too.
    let public = || {
        only(rest, PUBLIC)
            .or_else(|| only(only(rest, EC_PUBLIC)?, BIT_STRING))
            .is_some_and(|bits| matches!(bits, [0..=7, ..]))
    };
    rest.is_empty() || (version == [1] && public())
}

/// The algorithm, its encoded parameters and the content of the key in the
/// fields of an SPKI or PKCS#8.
fn parts(mut info: &[u8], public: bool) -> Option<(&[u8], &[u8], &[u8])> {
    let mut version: &[u8] = &[];
    if !public {
        // Version 1 is the form that can carry the public key too.
        version = take(&mut info, INTEGER).filter(|version| matches!(version, [0 | 1]))?;
    }
    let mut algorithm = take(&mut info, SEQUENCE)?;
    let id = take(&mut algorithm, OID)?;
    let key = if public {
        only(info, BIT_STRING)?
    } else {
        take(&mut info, OCTET_STRING).filter(|_| is_pkcs8_end(info, version))?
    };
    Some((id, algorithm, key))
}

/// The bytes of a BIT STRING. Its unused bits are read as 0, as in OpenSSL.
fn bits(content: &[u8]) -> Option<Vec<u8>> {
    let (&unused, bytes) = content.split_first().filter(|(unused, _)| **unused < 8)?;
    let mut bytes = bytes.to_vec();
    if let Some(last) = bytes.last_mut() {
        *last &= 0xff << unused;
    }
    Some(bytes)
}

/// The uncompressed form of `point`, when it is on `curve`. OpenSSL has the
/// hybrid form (6 or 7, by the parity of y) and not the compact one (5).
pub(super) fn uncompressed(curve: EcNamedCurve, point: &[u8]) -> Option<Vec<u8>> {
    let mut point = point.to_vec();
    match point[..] {
        [2..=4, ..] => {}
        [form @ (6 | 7), .., last] if form & 1 == last & 1 => point[0] = 4,
        _ => return None,
    }
    macro_rules! read {
        ($public:ty) => {
            <$public>::from_sec1_bytes(&point)
                .ok()?
                .to_sec1_point(false)
                .as_bytes()
                .to_vec()
        };
    }
    Some(match curve {
        EcNamedCurve::P256 => read!(P256PublicKey),
        EcNamedCurve::P384 => read!(P384PublicKey),
        EcNamedCurve::P521 => read!(P521PublicKey),
    })
}

/// The scalar of `key` in the length of `curve`, whatever zeros it starts with.
/// `None` when it is out of range, or has a public key that is not its own.
fn scalar(curve: EcNamedCurve, key: &EcKey) -> Option<Zeroizing<Vec<u8>>> {
    let digits = only(key.secret, OCTET_STRING)?;
    let zeros = digits.iter().take_while(|&&digit| digit == 0).count();
    let digits = &digits[zeros..];
    let mut scalar = Zeroizing::new(vec![0; ec_curve_private_len(curve)]);
    let start = scalar.len().checked_sub(digits.len())?;
    scalar[start..].copy_from_slice(digits);
    let public = ec_public_point(curve, &scalar)?;
    if !key.public.is_empty() {
        let given = bits(only(only(key.public, EC_PUBLIC)?, BIT_STRING)?)?;
        if uncompressed(curve, &given)? != public {
            return None;
        }
    }
    Some(scalar)
}

/// The curve and the material of an EC key. A key on a named curve that Perry
/// does not have is not checked.
fn ec_material(
    mut params: &[u8],
    public: bool,
    mut key: &[u8],
) -> Result<(EcNamedCurve, Zeroizing<Vec<u8>>), &'static str> {
    let is_curve = |value: &Value| value.tag == OID && ec_type(value).is_some();
    let mut named = next(&mut params)
        .filter(|value| params.is_empty() && is_curve(value))
        .ok_or(INVALID)?;
    let mut private = None;
    if !public {
        let mut key = take(&mut key, SEQUENCE).and_then(ec_key).ok_or(INVALID)?;
        // The curve that the key names itself counts, as in OpenSSL.
        if let Some(own) = key.params.take() {
            named = Some(own).filter(is_curve).ok_or(INVALID)?;
        }
        private = Some(key);
    }
    let curve = [EcNamedCurve::P256, EcNamedCurve::P384, EcNamedCurve::P521]
        .into_iter()
        .find(|curve| curve_oid(*curve) == named.content)
        .ok_or(OTHER_CURVE)?;
    let material = match private {
        Some(key) => scalar(curve, &key),
        None => uncompressed(curve, key).map(Zeroizing::new),
    };
    Ok((curve, material.ok_or(INVALID)?))
}

/// Whether `der`, with an algorithm that has no bare material, is a key of a
/// type that Node reads.
fn is_other_key(der: &[u8], id: &[u8], params: &[u8], public: bool, mut key: &[u8]) -> bool {
    if akp_der_is_some_key(der, public) {
        return true;
    }
    if !public {
        return pkcs8_type(der).is_some();
    }
    match id {
        // RSA and RSA-PSS.
        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01 | 0x0a] => take(&mut key, SEQUENCE)
            .is_some_and(|mut key| {
                take(&mut key, INTEGER).is_some() && only(key, INTEGER).is_some()
            }),
        // DSA, DH and X9.42 DH.
        [0x2a, 0x86, 0x48, 0xce, 0x38, 0x04, 0x01]
        | [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x03, 0x01]
        | [0x2a, 0x86, 0x48, 0xce, 0x3e, 0x02, 0x01] => {
            only(params, SEQUENCE).is_some() && take(&mut key, INTEGER).is_some()
        }
        // SLH-DSA.
        [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 20..=31] => {
            params.is_empty() && matches!(key.len(), 32 | 48 | 64)
        }
        _ => false,
    }
}

/// The material of the key of `algo` in `der`, an SPKI for a public key, else a
/// PKCS#8. Bytes after the document are ignored, as in Node. An error is the
/// message of Node's DataError.
pub(super) fn from_der(
    algo: KeyAlgo,
    kind: KeyKind,
    mut der: &[u8],
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let public = kind == KeyKind::Public;
    let document = next(&mut der).filter(|value| value.tag == SEQUENCE);
    let document = document.ok_or(INVALID)?;
    let (id, params, mut key) = parts(document.content, public).ok_or(INVALID)?;
    let point;
    if public {
        point = bits(key).ok_or(INVALID)?;
        key = &point;
    }

    if id == EC_PUBLIC_KEY {
        let Some(curve) = ec_curve_for_key_algo(algo) else {
            // Node looks at the type before the scalar.
            let is_key = if public {
                ec_material(params, public, key) != Err(INVALID)
            } else {
                pkcs8_type(document.encoded).is_some()
            };
            return Err(if is_key { OTHER_TYPE } else { INVALID });
        };
        let (own, material) = ec_material(params, public, key)?;
        return if own == curve {
            Ok(material)
        } else {
            Err(OTHER_CURVE)
        };
    }

    let given = [
        KeyAlgo::X25519,
        KeyAlgo::X448,
        KeyAlgo::Ed25519,
        KeyAlgo::Ed448,
    ]
    .into_iter()
    .find_map(|given| rfc8410(given).filter(|(given_id, _)| id == given_id));
    let Some((_, length)) = given else {
        let is_key = is_other_key(document.encoded, id, params, public, key);
        return Err(if is_key { OTHER_TYPE } else { INVALID });
    };
    if !public {
        // Bytes after the inner OCTET STRING are ignored, as in Node.
        key = take(&mut key, OCTET_STRING).ok_or(INVALID)?;
    }
    if key.len() != length || !params.is_empty() {
        return Err(INVALID);
    }
    if rfc8410(algo) != given {
        return Err(OTHER_TYPE);
    }
    Ok(Zeroizing::new(key.to_vec()))
}

#[cfg(test)]
mod tests {
    use super::super::public_key::public_key_material;
    use super::*;

    const ALGORITHMS: &[(KeyAlgo, usize)] = &[
        (KeyAlgo::Ed25519, 32),
        (KeyAlgo::Ed448, 57),
        (KeyAlgo::X25519, 32),
        (KeyAlgo::X448, 56),
        (KeyAlgo::EcdsaP256, 32),
        (KeyAlgo::EcdhP384, 48),
        (KeyAlgo::EcdsaP521, 66),
    ];

    fn keys(algo: KeyAlgo, length: usize) -> [(KeyKind, Vec<u8>); 2] {
        let mut private = vec![7; length];
        // Below the order of P-521.
        private[0] = 0;
        let public = public_key_material(algo, &private).unwrap();
        [(KeyKind::Private, private), (KeyKind::Public, public)]
    }

    #[test]
    fn every_key_comes_back_from_its_encoding() {
        for &(algo, length) in ALGORITHMS {
            for (kind, material) in keys(algo, length) {
                let der = to_der(algo, kind, &material).unwrap();
                assert_eq!(*from_der(algo, kind, &der).unwrap(), material, "{algo:?}");
                for end in 0..der.len() {
                    assert_eq!(from_der(algo, kind, &der[..end]), Err(INVALID), "{algo:?}");
                }
                let longer = [&der[..], &[0]].concat();
                assert_eq!(*from_der(algo, kind, &longer).unwrap(), material);
                for &(other, _) in ALGORITHMS.iter().filter(|(other, _)| *other != algo) {
                    let both_ec = is_ec_key_algo(algo) && is_ec_key_algo(other);
                    let expected = if both_ec { OTHER_CURVE } else { OTHER_TYPE };
                    assert_eq!(from_der(other, kind, &der), Err(expected), "{other:?}");
                }
            }
        }
    }

    /// The PKCS#8 of a P-256 key, with `fields` after the scalar `digits`.
    fn p256_pkcs8(digits: &[u8], fields: &[u8]) -> Zeroizing<Vec<u8>> {
        let digits = encode(OCTET_STRING, &[digits]);
        let key = encode(SEQUENCE, &[&[INTEGER, 1, 1], &digits, fields]);
        let id = encode(OID, &[EC_PUBLIC_KEY]);
        let curve = encode(OID, &[curve_oid(EcNamedCurve::P256)]);
        pkcs8(&id, &curve, &key)
    }

    fn read_p256(der: &[u8]) -> Result<Vec<u8>, &'static str> {
        from_der(KeyAlgo::EcdsaP256, KeyKind::Private, der).map(|key| key.to_vec())
    }

    /// Attributes, and in version 1 a public key, can follow the private key.
    #[test]
    fn only_known_fields_follow_a_private_key() {
        for &(algo, length) in ALGORITHMS {
            let [(kind, private), _] = keys(algo, length);
            let der = to_der(algo, kind, &private).unwrap();
            let fields = only(&der, SEQUENCE).unwrap();
            let read = |version: u8, rest: &[u8]| {
                let der = encode(SEQUENCE, &[&[INTEGER, 1, version], &fields[3..], rest]);
                from_der(algo, kind, &der).is_ok()
            };
            let attribute = b"\xa0\x09\x30\x07\x06\x01\x2a\x31\x02\x05\x00";
            for rest in [&b""[..], b"\xa0\x00", attribute] {
                assert!(read(0, rest) && read(1, rest) && !read(2, rest));
            }
            // Node does not compare this public key.
            for public in [
                &b"\x81\x02\x00\x07"[..],
                b"\x81\x02\x07\x07",
                b"\xa1\x04\x03\x02\x00\x07",
            ] {
                assert!(read(1, public) && !read(0, public));
            }
            for rest in [
                &b"\x04\x01\x01"[..],
                b"\x05\x00",
                b"\xff",
                b"\xa0\x09",
                b"\xa0\x02\x05\x00",
                b"\xa0\x00\x05\x00",
                b"\xa0\x07\x30\x05\x06\x01\x2a\x30\x00",
                b"\xa0\x09\x30\x07\x06\x01\x2a\x31\x02\x05\xff",
                b"\xa2\x00",
                b"\x81\x00",
                b"\x81\x02\x08\x07",
            ] {
                assert!(!read(0, rest) && !read(1, rest), "{rest:?}");
            }
        }
    }

    #[test]
    fn the_unused_bits_of_a_public_key_are_zero() {
        for &(algo, length) in ALGORITHMS {
            let [_, (kind, key)] = keys(algo, length);
            let spki = |unused: u8, rest: &[u8]| {
                let der = to_der(algo, kind, &key).unwrap();
                let mut info = only(&der, SEQUENCE).unwrap();
                let algorithm = next(&mut info).unwrap().encoded;
                let bits = encode(BIT_STRING, &[&[unused], &key]);
                let der = encode(SEQUENCE, &[algorithm, &bits, rest]);
                from_der(algo, kind, &der).map(|key| key.to_vec())
            };
            assert_eq!(spki(0, &[]), Ok(key.clone()));
            assert_eq!(spki(0, &[0x05, 0]), Err(INVALID));
            assert_eq!(spki(8, &[]), Err(INVALID));
            assert_eq!(spki(255, &[]), Err(INVALID));
            let mut cut = key.clone();
            *cut.last_mut().unwrap() &= 0x80;
            // Such a point is not on its curve.
            let expected = if is_ec_key_algo(algo) && cut != key {
                Err(INVALID)
            } else {
                Ok(cut)
            };
            assert_eq!(spki(7, &[]), expected, "{algo:?}");
        }
    }

    #[test]
    fn a_scalar_has_any_length_and_its_own_public_key() {
        let mut five = vec![0; 32];
        five[31] = 5;
        let public = ec_public_point(EcNamedCurve::P256, &five).unwrap();
        let other = ec_public_point(EcNamedCurve::P256, &[7; 32]).unwrap();
        let field = |point: &[u8]| encode(EC_PUBLIC, &[&encode(BIT_STRING, &[&[0], point])]);
        let own = field(&public);
        for digits in [&[5][..], &five, &[&[0; 40][..], &[5]].concat()] {
            assert_eq!(read_p256(&p256_pkcs8(digits, &own)), Ok(five.clone()));
            assert_eq!(read_p256(&p256_pkcs8(digits, &[])), Ok(five.clone()));
        }
        assert_eq!(read_p256(&p256_pkcs8(&five, &field(&other))), Err(INVALID));
        for digits in [&[][..], &[0; 32], &[0xff; 32], &[1; 33]] {
            assert_eq!(read_p256(&p256_pkcs8(digits, &[])), Err(INVALID));
        }

        let parity = public[64] & 1;
        let form = |form: u8, length: usize| [&[form][..], &public[1..length]].concat();
        for (point, valid) in [
            (form(2 | parity, 33), true),
            (form(3 - parity, 33), false),
            (form(6 | parity, 65), true),
            (form(7 - parity, 65), false),
            (form(5, 33), false),
            (vec![0], false),
        ] {
            let read = read_p256(&p256_pkcs8(&five, &field(&point)));
            assert_eq!(read.is_ok(), valid, "{point:?}");
            // The other root is a point too, but of another key.
            let is_point = valid || point[0] == 3 - parity;
            let read = uncompressed(EcNamedCurve::P256, &point);
            assert_eq!(read.is_some(), is_point, "{point:?}");
        }
    }

    /// The curve in the key goes before the one of the algorithm.
    #[test]
    fn a_key_can_name_its_curve() {
        let field = |oid: &[u8]| encode(ATTRIBUTES, &[&encode(OID, &[oid])]);
        let read = |oid: &[u8]| read_p256(&p256_pkcs8(&[7; 32], &field(oid)));
        assert_eq!(read(curve_oid(EcNamedCurve::P256)), Ok(vec![7; 32]));
        assert_eq!(read(curve_oid(EcNamedCurve::P384)), Err(OTHER_CURVE));
        assert_eq!(read(&[0x2a, 3]), Err(INVALID));
        let der = p256_pkcs8(&[7; 32], &field(curve_oid(EcNamedCurve::P384)));
        let key = from_der(KeyAlgo::EcdhP384, KeyKind::Private, &der).unwrap();
        assert_eq!(key[..], [[0; 16].as_slice(), &[7; 32]].concat());
    }

    #[test]
    fn a_malformed_key_of_another_algorithm_has_no_type() {
        let read = |id: &[u8], params: &[u8], key: &[u8]| {
            let der = pkcs8(&encode(OID, &[id]), params, key);
            from_der(KeyAlgo::Ed25519, KeyKind::Private, &der)
        };
        let key = encode(OCTET_STRING, &[&[7; 32]]);
        assert_eq!(read(&[0x2b, 0x65, 0x6e], &[], &key), Err(OTHER_TYPE));
        assert_eq!(read(&[0x2b, 0x65, 0x6e], &[], &key[..9]), Err(INVALID));
        assert_eq!(read(&[0x2b, 0x65, 0x6e], &[0x05, 0], &key), Err(INVALID));
        assert_eq!(read(&[0x2b, 0x65, 0x6f], &[], &key), Err(INVALID));
        assert_eq!(read(EC_PUBLIC_KEY, &[], &key), Err(INVALID));
        assert_eq!(read(&[0x2a, 3], &[], &key), Err(INVALID));
    }
}
