//! `rejectUnauthorized: false`: the handshake accepts any chain, and the
//! verifier a rejecting client would run decides `socket.authorized` after it.

use super::{openssl_chain::RawCertificate, signature_algorithms};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureAlgorithm, SignatureScheme};
use turnloop_tls::rustls;
use x509_cert::der::{asn1::AnyRef, Decode, Encode};

/// Accepts any chain it can read and any name. The peer must still prove it holds the
/// leaf's key, or `authorized` would vouch for a replayed certificate.
#[derive(Debug)]
pub struct AcceptAnyChain;

/// Key types this build cannot check but Node connects to. They are offered so
/// such a server stays reachable; [`verdict`] never calls its peer authorized.
const UNCHECKED_SCHEMES: [SignatureScheme; 2] = [
    SignatureScheme::ECDSA_NISTP521_SHA512,
    SignatureScheme::ED448,
];

/// The leaf's key algorithm identifier and key bits, when an algorithm of this
/// build checks signatures made with it. Read without webpki, which refuses
/// pre-v3 certificates.
fn checkable_key(leaf: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let certificate = RawCertificate::from_der(leaf).ok()?;
    let info = certificate.tbs_certificate().subject_public_key_info();
    // rustls algorithm identifiers contain the SEQUENCE contents, not its TLV.
    let algorithm = info.algorithm.to_der().ok()?;
    let algorithm = AnyRef::from_der(&algorithm).ok()?.value().to_vec();
    let key = info.subject_public_key.as_bytes()?.to_vec();
    signature_algorithms()
        .all
        .iter()
        .any(|known| known.public_key_alg_id().as_ref() == algorithm)
        .then_some((algorithm, key))
}

/// The type of the leaf's key; `Unknown` for one that OpenSSL alone supports.
pub fn key_algorithm(leaf: &[u8]) -> Option<SignatureAlgorithm> {
    let certificate = RawCertificate::from_der(leaf).ok()?;
    let info = certificate.tbs_certificate().subject_public_key_info();
    Some(match info.algorithm.oid.to_string().as_str() {
        "1.2.840.113549.1.1.1" => SignatureAlgorithm::RSA,
        "1.2.840.10045.2.1" => SignatureAlgorithm::ECDSA,
        "1.3.101.112" => SignatureAlgorithm::ED25519,
        _ => SignatureAlgorithm::Unknown(0),
    })
}

/// Whether the peer signed the handshake with the leaf's key; `None` when this
/// build cannot check signatures made with it.
pub(super) fn proves_possession(
    message: &[u8],
    leaf: &CertificateDer<'_>,
    signed: &DigitallySignedStruct,
) -> Option<bool> {
    let (algorithm, key) = checkable_key(leaf)?;
    let proven = signature_algorithms()
        .mapping
        .iter()
        .filter(|(scheme, _)| *scheme == signed.scheme)
        .flat_map(|(_, candidates)| candidates.iter())
        .any(|candidate| {
            candidate.public_key_alg_id().as_ref() == algorithm
                && candidate
                    .verify_signature(&key, message, signed.signature())
                    .is_ok()
        });
    Some(proven)
}

pub fn verify_possession(
    message: &[u8],
    leaf: &CertificateDer<'_>,
    signed: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    if proves_possession(message, leaf, signed) == Some(false) {
        return Err(rustls::Error::InvalidCertificate(
            rustls::CertificateError::BadSignature,
        ));
    }
    Ok(HandshakeSignatureValid::assertion())
}

/// Why the outer structure of a certificate cannot be followed to its end.
enum Stop {
    /// OpenSSL does not follow it either.
    Damaged,
    /// A form that DER forbids and OpenSSL reads in some places.
    Unsure,
}

/// The contents of the element with `tag` that `input` starts with, and what
/// follows the element.
fn take(input: &[u8], tag: u8) -> Result<(&[u8], &[u8]), Stop> {
    // OpenSSL reads some types with the "constructed" bit wrong.
    const CONSTRUCTED: u8 = 0x20;
    let (&[found, length], mut rest) = input.split_first_chunk().ok_or(Stop::Damaged)?;
    if (found ^ tag) & !CONSTRUCTED != 0 {
        return Err(Stop::Damaged);
    }
    let length = match length {
        0..=0x7f => usize::from(length),
        0x81..=0x84 => {
            let (bytes, after) = rest
                .split_at_checked(usize::from(length & 0x7f))
                .ok_or(Stop::Damaged)?;
            rest = after;
            bytes
                .iter()
                .fold(0, |length, &byte| length << 8 | usize::from(byte))
        }
        _ => return Err(Stop::Unsure),
    };
    rest.split_at_checked(length).ok_or(Stop::Damaged)
}

/// Whether OpenSSL is certain not to read `der` as a certificate. The parser of
/// this build cannot say so: it refuses dates, booleans and versions that
/// OpenSSL reads. Only the frame is followed, down to the bits of the key.
fn is_damaged(der: &[u8]) -> bool {
    const INTEGER: u8 = 0x02;
    const BIT_STRING: u8 = 0x03;
    const SEQUENCE: u8 = 0x30;
    const VERSION: u8 = 0xa0;
    const ISSUER_ID: u8 = 0x81;
    const SUBJECT_ID: u8 = 0x82;
    const EXTENSIONS: u8 = 0xa3;

    fn skip(input: &[u8], tag: u8) -> Result<&[u8], Stop> {
        take(input, tag).map(|(_, rest)| rest)
    }
    fn skip_optional(input: &[u8], tag: u8) -> Result<&[u8], Stop> {
        match input.first() {
            Some(first) if *first == tag => skip(input, tag),
            _ => Ok(input),
        }
    }
    fn end(input: &[u8]) -> Result<(), Stop> {
        input.is_empty().then_some(()).ok_or(Stop::Damaged)
    }
    let walk = || {
        let (certificate, after) = take(der, SEQUENCE)?;
        end(after)?;
        let (mut tbs, rest) = take(certificate, SEQUENCE)?;
        end(skip(skip(rest, SEQUENCE)?, BIT_STRING)?)?;
        tbs = skip(skip_optional(tbs, VERSION)?, INTEGER)?;
        // The signature algorithm, the issuer, the validity and the subject.
        for _ in 0..4 {
            tbs = skip(tbs, SEQUENCE)?;
        }
        let (key, mut tbs) = take(tbs, SEQUENCE)?;
        end(skip(skip(key, SEQUENCE)?, BIT_STRING)?)?;
        for tag in [ISSUER_ID, SUBJECT_ID, EXTENSIONS] {
            tbs = skip_optional(tbs, tag)?;
        }
        end(tbs)
    };
    matches!(walk(), Err(Stop::Damaged))
}

impl ServerCertVerifier for AcceptAnyChain {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        // OpenSSL ends the handshake at one it cannot read.
        let damaged = |der: &CertificateDer<'_>| is_damaged(der);
        if damaged(end_entity) || intermediates.iter().any(damaged) {
            return Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::BadEncoding,
            ));
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_possession(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_possession(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        offered_schemes()
    }
}

pub fn offered_schemes() -> Vec<SignatureScheme> {
    let mut schemes = signature_algorithms().supported_schemes();
    schemes.extend(UNCHECKED_SCHEMES);
    schemes
}

/// What a rejecting client's `verifier` says of the accepted `chain`; `Err` is
/// Node's `authorizationError`.
pub fn verdict(
    verifier: Option<&dyn ServerCertVerifier>,
    chain: &[Vec<u8>],
    server_name: &ServerName<'_>,
    now: UnixTime,
) -> Result<(), &'static str> {
    let Some(verifier) = verifier else {
        return UNVERIFIED;
    };
    judged(chain, |leaf, intermediates| {
        let verified = verifier.verify_server_cert(leaf, intermediates, server_name, &[], now);
        verified.map(drop)
    })
}

/// What a server that trusts `verifier` says of a client's `chain`; `Err` is
/// Node's `authorizationError`.
pub fn client_verdict<T: AsRef<[u8]>>(
    verifier: &super::NodeVerifier,
    chain: &[T],
    now: UnixTime,
) -> Result<(), &'static str> {
    judged(chain, |leaf, intermediates| {
        verifier.verify_chain(leaf, intermediates, now)
    })
}

const UNVERIFIED: Result<(), &str> = Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE");

fn judged<T: AsRef<[u8]>>(
    chain: &[T],
    verify: impl FnOnce(&CertificateDer<'_>, &[CertificateDer<'_>]) -> Result<(), rustls::Error>,
) -> Result<(), &'static str> {
    let chain: Vec<_> = chain
        .iter()
        .map(|der| CertificateDer::from(der.as_ref()))
        .collect();
    let Some((leaf, intermediates)) = chain.split_first() else {
        return UNVERIFIED;
    };
    match verify(leaf, intermediates) {
        Ok(()) if checkable_key(leaf).is_some() => Ok(()),
        Ok(()) => UNVERIFIED,
        Err(error) => Err(super::node_code(&error)),
    }
}

#[cfg(test)]
mod tests;
