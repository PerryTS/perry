//! ECDSA for `createSign`, `createVerify`, `crypto.sign` and `crypto.verify`
//! over P-256 (`prime256v1`), P-384 (`secp384r1`), P-521 (`secp521r1`) and
//! `secp256k1`.
//!
//! Both PKCS#8 and SEC1 (`-----BEGIN EC PRIVATE KEY-----`, what
//! `openssl ecparam -genkey -noout` writes) keys are accepted.
//!
//! Node hashes with the algorithm named at `createSign(alg)` time — the curve
//! does not pick the digest — so signing works on a prehash of that digest.

use super::*;
use p256::ecdsa::signature::hazmat::{PrehashSigner, PrehashVerifier, RandomizedPrehashSigner};
use p256::pkcs8::{DecodePrivateKey, DecodePublicKey, EncodePublicKey};

/// `asymmetric_key_meta` type ids for EC keys: 2 keeps its historical P-256
/// meaning; the runtime's `asymmetricKeyType`/`asymmetricKeyDetails` getters
/// map 5, 6 and 13 to `"ec"` with the matching `namedCurve`.
pub(crate) const ASYM_EC_P256: u8 = 2;
pub(crate) const ASYM_EC_P384: u8 = 5;
pub(crate) const ASYM_EC_P521: u8 = 6;
pub(crate) const ASYM_EC_K256: u8 = 13;

pub(crate) fn is_ec_asym_type(asym_type: u8) -> bool {
    matches!(
        asym_type,
        ASYM_EC_P256 | ASYM_EC_P384 | ASYM_EC_P521 | ASYM_EC_K256
    )
}

pub(crate) enum EcSigningKey {
    P256(p256::SecretKey),
    P384(p384::SecretKey),
    P521(p521::SecretKey),
    K256(k256::SecretKey),
}

pub(crate) enum EcPublicKey {
    P256(p256::PublicKey),
    P384(p384::PublicKey),
    P521(p521::PublicKey),
    K256(k256::PublicKey),
}

/// Whether `pem` is a SEC1 key that names no curve: every curve of its width
/// would accept the scalar.
fn is_sec1_without_curve(pem: &str) -> bool {
    use p256::pkcs8::der::{Decode, Reader, SliceReader, asn1::OctetStringRef, pem::decode_vec};
    let Ok(("EC PRIVATE KEY", der)) = decode_vec(pem.as_bytes()) else {
        return false;
    };
    let der = Zeroizing::new(der);
    // ECPrivateKey ::= SEQUENCE { version, privateKey, [0] parameters, [1] publicKey }
    let next_tag = SliceReader::new(&der).and_then(|mut reader| {
        reader.sequence(|fields| {
            u8::decode(fields)?;
            <&OctetStringRef>::decode(fields)?;
            fields.read_slice(fields.remaining_len()).map(<[u8]>::first)
        })
    });
    next_tag.is_ok_and(|tag| tag != Some(&0xa0))
}

/// A private EC key in PKCS#8 or SEC1 PEM form.
pub(crate) fn parse_ec_signing_key_pem(pem: &str) -> Option<EcSigningKey> {
    if is_sec1_without_curve(pem) {
        return None;
    }
    if let Ok(k) =
        p256::SecretKey::from_pkcs8_pem(pem).or_else(|_| p256::SecretKey::from_sec1_pem(pem))
    {
        return Some(EcSigningKey::P256(k));
    }
    if let Ok(k) =
        p384::SecretKey::from_pkcs8_pem(pem).or_else(|_| p384::SecretKey::from_sec1_pem(pem))
    {
        return Some(EcSigningKey::P384(k));
    }
    if let Ok(k) =
        p521::SecretKey::from_pkcs8_pem(pem).or_else(|_| p521::SecretKey::from_sec1_pem(pem))
    {
        return Some(EcSigningKey::P521(k));
    }
    if let Ok(k) =
        k256::SecretKey::from_pkcs8_pem(pem).or_else(|_| k256::SecretKey::from_sec1_pem(pem))
    {
        return Some(EcSigningKey::K256(k));
    }
    None
}

/// A public EC key from SPKI PEM, or the public half of a private EC key PEM
/// (Node's `createVerify().verify(privateKey, …)` accepts either).
pub(crate) fn parse_ec_public_key_pem(pem: &str) -> Option<EcPublicKey> {
    if let Ok(k) = p256::PublicKey::from_public_key_pem(pem) {
        return Some(EcPublicKey::P256(k));
    }
    if let Ok(k) = p384::PublicKey::from_public_key_pem(pem) {
        return Some(EcPublicKey::P384(k));
    }
    if let Ok(k) = p521::PublicKey::from_public_key_pem(pem) {
        return Some(EcPublicKey::P521(k));
    }
    if let Ok(k) = k256::PublicKey::from_public_key_pem(pem) {
        return Some(EcPublicKey::K256(k));
    }
    parse_ec_signing_key_pem(pem).map(|k| k.public_key())
}

impl EcSigningKey {
    pub(crate) fn generate(curve: EcdhCurve) -> Self {
        Self::from_scalar(curve, &curve.generate_scalar()).expect("a generated scalar is valid")
    }

    pub(crate) fn from_scalar(curve: EcdhCurve, scalar: &[u8]) -> Option<Self> {
        Some(match curve {
            EcdhCurve::P256 => EcSigningKey::P256(p256::SecretKey::from_slice(scalar).ok()?),
            EcdhCurve::P384 => EcSigningKey::P384(p384::SecretKey::from_slice(scalar).ok()?),
            EcdhCurve::P521 => EcSigningKey::P521(p521::SecretKey::from_slice(scalar).ok()?),
            EcdhCurve::K256 => EcSigningKey::K256(k256::SecretKey::from_slice(scalar).ok()?),
        })
    }

    pub(crate) fn scalar(&self) -> Zeroizing<Vec<u8>> {
        Zeroizing::new(match self {
            EcSigningKey::P256(k) => k.to_bytes().to_vec(),
            EcSigningKey::P384(k) => k.to_bytes().to_vec(),
            EcSigningKey::P521(k) => k.to_bytes().to_vec(),
            EcSigningKey::K256(k) => k.to_bytes().to_vec(),
        })
    }

    pub(crate) fn to_private_key_pem(&self) -> Option<String> {
        use p256::pkcs8::EncodePrivateKey;
        let pem = match self {
            EcSigningKey::P256(k) => k.to_pkcs8_pem(pkcs8::LineEnding::LF),
            EcSigningKey::P384(k) => k.to_pkcs8_pem(pkcs8::LineEnding::LF),
            EcSigningKey::P521(k) => k.to_pkcs8_pem(pkcs8::LineEnding::LF),
            EcSigningKey::K256(k) => k.to_pkcs8_pem(pkcs8::LineEnding::LF),
        };
        Some(pem.ok()?.to_string())
    }

    pub(crate) fn to_sec1_pem(&self) -> Option<String> {
        let pem = match self {
            EcSigningKey::P256(k) => k.to_sec1_pem(pkcs8::LineEnding::LF),
            EcSigningKey::P384(k) => k.to_sec1_pem(pkcs8::LineEnding::LF),
            EcSigningKey::P521(k) => k.to_sec1_pem(pkcs8::LineEnding::LF),
            EcSigningKey::K256(k) => k.to_sec1_pem(pkcs8::LineEnding::LF),
        };
        Some(pem.ok()?.to_string())
    }

    pub(crate) fn asym_type(&self) -> u8 {
        match self {
            EcSigningKey::P256(_) => ASYM_EC_P256,
            EcSigningKey::P384(_) => ASYM_EC_P384,
            EcSigningKey::P521(_) => ASYM_EC_P521,
            EcSigningKey::K256(_) => ASYM_EC_K256,
        }
    }

    fn field_len(&self) -> usize {
        match self {
            EcSigningKey::P256(_) => 32,
            EcSigningKey::P384(_) => 48,
            EcSigningKey::P521(_) => 66,
            EcSigningKey::K256(_) => 32,
        }
    }

    pub(crate) fn public_key(&self) -> EcPublicKey {
        match self {
            EcSigningKey::P256(k) => EcPublicKey::P256(k.public_key()),
            EcSigningKey::P384(k) => EcPublicKey::P384(k.public_key()),
            EcSigningKey::P521(k) => EcPublicKey::P521(k.public_key()),
            EcSigningKey::K256(k) => EcPublicKey::K256(k.public_key()),
        }
    }

    /// Sign `data` hashed with `alg`. DER by default, raw `r || s` for
    /// `dsaEncoding: 'ieee-p1363'`.
    pub(crate) fn sign(&self, alg: RsaDigestKind, data: &[u8], p1363: bool) -> Option<Vec<u8>> {
        let prehash = ecdsa_prehash(alg, data, self.field_len());
        Some(match self {
            EcSigningKey::P256(k) => {
                let sig: p256::ecdsa::Signature = p256::ecdsa::SigningKey::from(k)
                    .sign_prehash(&prehash)
                    .ok()?;
                encode_signature(sig.to_bytes().as_slice(), sig.to_der().as_bytes(), p1363)
            }
            EcSigningKey::P384(k) => {
                let sig: p384::ecdsa::Signature = p384::ecdsa::SigningKey::from(k)
                    .sign_prehash(&prehash)
                    .ok()?;
                encode_signature(sig.to_bytes().as_slice(), sig.to_der().as_bytes(), p1363)
            }
            EcSigningKey::P521(k) => {
                let signer = p521::ecdsa::SigningKey::from_bytes(&k.to_bytes()).ok()?;
                let sig: p521::ecdsa::Signature = signer
                    .sign_prehash_with_rng(&mut rand::rng(), &prehash)
                    .ok()?;
                encode_signature(sig.to_bytes().as_slice(), sig.to_der().as_bytes(), p1363)
            }
            EcSigningKey::K256(k) => {
                let sig: k256::ecdsa::Signature = k256::ecdsa::SigningKey::from(k)
                    .sign_prehash(&prehash)
                    .ok()?;
                encode_signature(sig.to_bytes().as_slice(), sig.to_der().as_bytes(), p1363)
            }
        })
    }
}

/// `alg`'s digest of `data`, left-padded with zeros to half the curve's field
/// size. The `ecdsa` crate rejects a prehash shorter than that, while OpenSSL
/// (and so Node) signs SHA-256 with P-521 or SHA-1 with P-384. ECDSA reads a
/// digest shorter than the field as a plain integer, so leading zeros do not
/// change the value that is signed.
fn ecdsa_prehash(alg: RsaDigestKind, data: &[u8], field_len: usize) -> Vec<u8> {
    let digest = alg.digest(data);
    let min = field_len / 2;
    if digest.len() >= min {
        return digest;
    }
    let mut padded = vec![0u8; min - digest.len()];
    padded.extend_from_slice(&digest);
    padded
}

fn encode_signature(raw: &[u8], der: &[u8], p1363: bool) -> Vec<u8> {
    if p1363 { raw.to_vec() } else { der.to_vec() }
}

impl EcPublicKey {
    /// From a SEC1 point.
    pub(crate) fn from_point(curve: EcdhCurve, point: &[u8]) -> Option<Self> {
        Some(match curve {
            EcdhCurve::P256 => EcPublicKey::P256(p256::PublicKey::from_sec1_bytes(point).ok()?),
            EcdhCurve::P384 => EcPublicKey::P384(p384::PublicKey::from_sec1_bytes(point).ok()?),
            EcdhCurve::P521 => EcPublicKey::P521(p521::PublicKey::from_sec1_bytes(point).ok()?),
            EcdhCurve::K256 => EcPublicKey::K256(k256::PublicKey::from_sec1_bytes(point).ok()?),
        })
    }

    /// The JWK `crv` and the uncompressed SEC1 point.
    pub(crate) fn crv_and_point(&self) -> (&'static str, Vec<u8>) {
        match self {
            EcPublicKey::P256(k) => ("P-256", k.to_sec1_point(false).as_bytes().to_vec()),
            EcPublicKey::P384(k) => ("P-384", k.to_sec1_point(false).as_bytes().to_vec()),
            EcPublicKey::P521(k) => ("P-521", k.to_sec1_point(false).as_bytes().to_vec()),
            EcPublicKey::K256(k) => ("secp256k1", k.to_sec1_point(false).as_bytes().to_vec()),
        }
    }

    pub(crate) fn to_public_key_pem(&self) -> Option<String> {
        let pem = match self {
            EcPublicKey::P256(k) => k.to_public_key_pem(pkcs8::LineEnding::LF),
            EcPublicKey::P384(k) => k.to_public_key_pem(pkcs8::LineEnding::LF),
            EcPublicKey::P521(k) => k.to_public_key_pem(pkcs8::LineEnding::LF),
            EcPublicKey::K256(k) => k.to_public_key_pem(pkcs8::LineEnding::LF),
        };
        pem.ok()
    }

    fn field_len(&self) -> usize {
        match self {
            EcPublicKey::P256(_) => 32,
            EcPublicKey::P384(_) => 48,
            EcPublicKey::P521(_) => 66,
            EcPublicKey::K256(_) => 32,
        }
    }

    pub(crate) fn asym_type(&self) -> u8 {
        match self {
            EcPublicKey::P256(_) => ASYM_EC_P256,
            EcPublicKey::P384(_) => ASYM_EC_P384,
            EcPublicKey::P521(_) => ASYM_EC_P521,
            EcPublicKey::K256(_) => ASYM_EC_K256,
        }
    }

    pub(crate) fn verify(&self, alg: RsaDigestKind, data: &[u8], sig: &[u8], p1363: bool) -> bool {
        let prehash = ecdsa_prehash(alg, data, self.field_len());
        match self {
            EcPublicKey::P256(k) => {
                let sig = if p1363 {
                    p256::ecdsa::Signature::from_slice(sig)
                } else {
                    p256::ecdsa::Signature::from_der(sig)
                };
                sig.is_ok_and(|sig| {
                    p256::ecdsa::VerifyingKey::from(k)
                        .verify_prehash(&prehash, &sig)
                        .is_ok()
                })
            }
            EcPublicKey::P384(k) => {
                let sig = if p1363 {
                    p384::ecdsa::Signature::from_slice(sig)
                } else {
                    p384::ecdsa::Signature::from_der(sig)
                };
                sig.is_ok_and(|sig| {
                    p384::ecdsa::VerifyingKey::from(k)
                        .verify_prehash(&prehash, &sig)
                        .is_ok()
                })
            }
            EcPublicKey::P521(k) => {
                use p521::elliptic_curve::sec1::ToSec1Point as _;
                let sig = if p1363 {
                    p521::ecdsa::Signature::from_slice(sig)
                } else {
                    p521::ecdsa::Signature::from_der(sig)
                };
                let Ok(verifier) =
                    p521::ecdsa::VerifyingKey::from_sec1_point(&k.to_sec1_point(false))
                else {
                    return false;
                };
                sig.is_ok_and(|sig| verifier.verify_prehash(&prehash, &sig).is_ok())
            }
            EcPublicKey::K256(k) => {
                let sig = if p1363 {
                    k256::ecdsa::Signature::from_slice(sig)
                } else {
                    k256::ecdsa::Signature::from_der(sig)
                };
                // The crate refuses the larger of the two valid `s` values,
                // which OpenSSL produces and accepts.
                sig.is_ok_and(|sig| {
                    k256::ecdsa::VerifyingKey::from(k)
                        .verify_prehash(&prehash, &sig.normalize_s())
                        .is_ok()
                })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::elliptic_curve::Generate;

    const DATA: &[u8] = b"header.payload";

    fn round_trip(key: EcSigningKey, expected_type: u8) {
        assert_eq!(key.asym_type(), expected_type);
        let public = key.public_key();
        assert_eq!(public.asym_type(), expected_type);
        let pem = public.to_public_key_pem().expect("public PEM");
        let reparsed = parse_ec_public_key_pem(&pem).expect("reparse SPKI");
        for alg in [
            RsaDigestKind::Sha1,
            RsaDigestKind::Sha224,
            RsaDigestKind::Sha256,
            RsaDigestKind::Sha384,
            RsaDigestKind::Sha512,
        ] {
            for p1363 in [false, true] {
                let sig = key
                    .sign(alg, DATA, p1363)
                    .expect("every digest signs on every curve");
                assert!(reparsed.verify(alg, DATA, &sig, p1363));
                assert!(!reparsed.verify(alg, b"tampered", &sig, p1363));
            }
        }
    }

    #[test]
    fn every_curve_signs_and_verifies_with_every_digest() {
        use p256::pkcs8::EncodePrivateKey as _;
        let mut rng = rand::rng();
        let k256 = p256::SecretKey::generate_from_rng(&mut rng);
        let k384 = p384::SecretKey::generate_from_rng(&mut rng);
        let k521 = p521::SecretKey::generate_from_rng(&mut rng);
        let pem256 = k256.to_pkcs8_pem(Default::default()).unwrap();
        let pem384 = k384.to_sec1_pem(Default::default()).unwrap();
        let pem521 = k521.to_pkcs8_pem(Default::default()).unwrap();
        round_trip(parse_ec_signing_key_pem(&pem256).unwrap(), ASYM_EC_P256);
        round_trip(parse_ec_signing_key_pem(&pem384).unwrap(), ASYM_EC_P384);
        round_trip(parse_ec_signing_key_pem(&pem521).unwrap(), ASYM_EC_P521);
        for (curve, t) in [
            (EcdhCurve::P256, ASYM_EC_P256),
            (EcdhCurve::P384, ASYM_EC_P384),
            (EcdhCurve::P521, ASYM_EC_P521),
            (EcdhCurve::K256, ASYM_EC_K256),
        ] {
            let key = EcSigningKey::generate(curve);
            let sec1 = key.to_sec1_pem().unwrap();
            round_trip(parse_ec_signing_key_pem(&sec1).unwrap(), t);
            let (private, public) = (
                key.to_private_key_pem(),
                key.public_key().to_public_key_pem(),
            );
            assert_eq!(
                parse_ec_signing_key_pem(&private.unwrap())
                    .unwrap()
                    .asym_type(),
                t
            );
            assert_eq!(
                parse_ec_public_key_pem(&public.unwrap())
                    .unwrap()
                    .asym_type(),
                t
            );
        }
    }

    #[test]
    fn secp256k1_accepts_both_valid_s_values() {
        let key = EcSigningKey::generate(EcdhCurve::K256);
        let low = key.sign(RsaDigestKind::Sha256, DATA, true).unwrap();
        let signature = k256::ecdsa::Signature::from_slice(&low).unwrap();
        let (r, s) = signature.split_scalars();
        let high = k256::ecdsa::Signature::from_scalars(r, -*s).unwrap();
        assert_ne!(high, signature);
        for signature in [signature, high] {
            let public = key.public_key();
            assert!(public.verify(RsaDigestKind::Sha256, DATA, &signature.to_bytes(), true));
            let der = signature.to_der();
            assert!(public.verify(RsaDigestKind::Sha256, DATA, der.as_bytes(), false));
            assert!(!public.verify(RsaDigestKind::Sha256, b"other", der.as_bytes(), false));
        }
    }

    #[test]
    fn a_curve_mismatch_does_not_verify() {
        let mut rng = rand::rng();
        let signer = EcSigningKey::P384(p384::SecretKey::generate_from_rng(&mut rng));
        let other = EcSigningKey::P384(p384::SecretKey::generate_from_rng(&mut rng)).public_key();
        let sig = signer.sign(RsaDigestKind::Sha384, DATA, false).unwrap();
        assert!(!other.verify(RsaDigestKind::Sha384, DATA, &sig, false));
    }
}
