//! `rejectUnauthorized: false`: the handshake accepts any chain, and the
//! verifier a rejecting client would run decides `socket.authorized` after it.

use super::certificate_cause::{chain_cause_code, unknown_issuer_code};
use super::signature_algorithms;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use x509_cert::der::{asn1::AnyRef, Decode, Encode};

/// Accepts any chain and any name. The peer must still prove it holds the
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
    let certificate = x509_cert::Certificate::from_der(leaf).ok()?;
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

fn verify_possession(
    message: &[u8],
    leaf: &CertificateDer<'_>,
    signed: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    let Some((algorithm, key)) = checkable_key(leaf) else {
        return Ok(HandshakeSignatureValid::assertion());
    };
    signature_algorithms()
        .mapping
        .iter()
        .filter(|(scheme, _)| *scheme == signed.scheme)
        .flat_map(|(_, candidates)| candidates.iter())
        .any(|candidate| {
            candidate.public_key_alg_id().as_ref() == algorithm
                && candidate
                    .verify_signature(&key, message, signed.signature())
                    .is_ok()
        })
        .then(HandshakeSignatureValid::assertion)
        .ok_or(rustls::Error::InvalidCertificate(
            rustls::CertificateError::BadSignature,
        ))
}

impl ServerCertVerifier for AcceptAnyChain {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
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
        let mut schemes = signature_algorithms().supported_schemes();
        schemes.extend(UNCHECKED_SCHEMES);
        schemes
    }
}

/// What a rejecting client's `verifier` says of the accepted `chain`; `Err` is
/// Node's `authorizationError`. No verifier means the options leave no usable
/// root to trust.
pub(super) fn verdict(
    verifier: Option<&dyn ServerCertVerifier>,
    chain: &[Vec<u8>],
    server_name: &ServerName<'_>,
    now: UnixTime,
) -> Result<(), &'static str> {
    let (Some(verifier), Some((leaf, rest))) = (verifier, chain.split_first()) else {
        return Err(unknown_issuer_code(chain));
    };
    let intermediates: Vec<_> = rest
        .iter()
        .map(|der| CertificateDer::from(der.as_slice()))
        .collect();
    let leaf = CertificateDer::from(leaf.as_slice());
    match verifier.verify_server_cert(&leaf, &intermediates, server_name, &[], now) {
        Ok(_) if checkable_key(&leaf).is_some() => Ok(()),
        Ok(_) => Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE"),
        Err(error) => Err(match crate::turnloop_tls::node_code(&error) {
            code @ ("CERT_HAS_EXPIRED"
            | "CERT_NOT_YET_VALID"
            | "CERT_REVOKED"
            | "ERR_TLS_CERT_ALTNAME_INVALID") => code,
            _ => chain_cause_code(&error).unwrap_or_else(|| unknown_issuer_code(chain)),
        }),
    }
}
