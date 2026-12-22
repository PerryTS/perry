//! Preserve rejection while attaching a precise Node certificate cause.

use std::sync::Arc;
use x509_cert::certificate::TbsCertificate;
use x509_cert::der::{asn1::AnyRef, oid::AssociatedOid, Decode, Encode};
use x509_cert::ext::pkix::{AuthorityKeyIdentifier, SubjectKeyIdentifier};

struct SelfSignedCa {
    original: rustls::OtherError,
}

// Keep the original diagnostic text; only the exposed cause code changes.
impl std::fmt::Debug for SelfSignedCa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.original.0.as_ref(), f)
    }
}

impl std::fmt::Display for SelfSignedCa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(self.original.0.as_ref(), f)
    }
}

impl std::error::Error for SelfSignedCa {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(self.original.0.as_ref())
    }
}

pub(super) fn classify(error: rustls::Error, certificate: &[u8]) -> rustls::Error {
    if !super::is_ca_used_as_end_entity(&error)
        || !verified_self_signature(certificate).unwrap_or(false)
    {
        return error;
    }
    match error {
        rustls::Error::InvalidCertificate(rustls::CertificateError::Other(original)) => {
            rustls::Error::InvalidCertificate(rustls::CertificateError::Other(rustls::OtherError(
                Arc::new(SelfSignedCa { original }),
            )))
        }
        other => other,
    }
}

pub(crate) fn node_cause_code(error: &rustls::Error) -> Option<&'static str> {
    match error {
        rustls::Error::InvalidCertificate(rustls::CertificateError::Other(other))
            if other.0.downcast_ref::<SelfSignedCa>().is_some() =>
        {
            Some("DEPTH_ZERO_SELF_SIGNED_CERT")
        }
        _ => None,
    }
}

/// OpenSSL's cause for a chain that reaches no trusted root, which webpki
/// reports as one `UnknownIssuer`. Like OpenSSL, it links each certificate to
/// the first one presented that can be its issuer, and a link whose signature
/// does not verify is the cause that remains.
pub(super) fn unknown_issuer_code(chain: &[Vec<u8>]) -> &'static str {
    let mut presented: Vec<_> = chain
        .iter()
        .filter_map(|der| x509_cert::Certificate::from_der(der).ok())
        .collect();
    if presented.is_empty() {
        return "UNABLE_TO_VERIFY_LEAF_SIGNATURE";
    }
    let mut certificate = presented.remove(0);
    let mut depth = 0;
    let mut forged = false;
    while !names_as_issuer(&certificate, &certificate) {
        let Some(issuer) = presented
            .iter()
            .position(|candidate| names_as_issuer(&certificate, candidate))
        else {
            return match (forged, depth) {
                (true, _) => "CERT_SIGNATURE_FAILURE",
                (_, 0) => "UNABLE_TO_VERIFY_LEAF_SIGNATURE",
                _ => "UNABLE_TO_GET_ISSUER_CERT_LOCALLY",
            };
        };
        // Each certificate links once, so two that name each other end the walk.
        let issuer = presented.remove(issuer);
        forged |= signed_by(&certificate, &issuer) == Some(false);
        certificate = issuer;
        depth += 1;
    }
    match (forged, depth) {
        (true, _) => "CERT_SIGNATURE_FAILURE",
        (_, 0) => "DEPTH_ZERO_SELF_SIGNED_CERT",
        _ => "SELF_SIGNED_CERT_IN_CHAIN",
    }
}

/// OpenSSL's `X509_check_issued`: the issuer's name, then the authority key
/// identifier, which tells apart two issuers with one name. An identifier
/// either certificate lacks does not count against the pair.
fn names_as_issuer(certificate: &x509_cert::Certificate, issuer: &x509_cert::Certificate) -> bool {
    let (tbs, issuer) = (certificate.tbs_certificate(), issuer.tbs_certificate());
    if tbs.issuer() != issuer.subject() {
        return false;
    }
    let Some(authority) = extension::<AuthorityKeyIdentifier>(tbs) else {
        return true;
    };
    let same_key = match (
        authority.key_identifier,
        extension::<SubjectKeyIdentifier>(issuer),
    ) {
        (Some(authority), Some(subject)) => authority == subject.0,
        _ => true,
    };
    same_key
        && authority
            .authority_cert_serial_number
            .is_none_or(|serial| serial == *issuer.serial_number())
}

fn extension<T: AssociatedOid + for<'a> Decode<'a>>(tbs: &TbsCertificate) -> Option<T> {
    let extension = tbs
        .extensions()?
        .iter()
        .find(|extension| extension.extn_id == T::OID)?;
    T::from_der(extension.extn_value.as_bytes()).ok()
}

/// OpenSSL's cause for a chain refused for something other than its issuer.
/// `UNSPECIFIED` is Node's code for a cause it does not name, such as a name
/// constraint or a critical extension. `None` when the issuer is the cause.
pub(super) fn chain_cause_code(error: &rustls::Error) -> Option<&'static str> {
    use rustls::CertificateError as Cause;
    let rustls::Error::InvalidCertificate(cause) = error else {
        return None;
    };
    Some(match cause {
        Cause::UnknownIssuer => return None,
        Cause::BadSignature => "CERT_SIGNATURE_FAILURE",
        Cause::InvalidPurpose | Cause::InvalidPurposeContext { .. } => "INVALID_PURPOSE",
        Cause::Other(other) => match other.0.to_string().as_str() {
            // webpki refuses a CA as the leaf before it looks for the issuer.
            "CaUsedAsEndEntity" => return None,
            "EndEntityUsedAsCa" => "INVALID_PURPOSE",
            "PathLenConstraintViolated" => "PATH_LENGTH_EXCEEDED",
            _ => "UNSPECIFIED",
        },
        _ => "UNSPECIFIED",
    })
}

fn verified_self_signature(der: &[u8]) -> Option<bool> {
    let certificate = x509_cert::Certificate::from_der(der).ok()?;
    let tbs = certificate.tbs_certificate();
    if tbs.issuer() != tbs.subject() || tbs.signature() != certificate.signature_algorithm() {
        return Some(false);
    }
    signed_by(&certificate, &certificate)
}

/// `None` when this build has no algorithm for the signature.
fn signed_by(
    certificate: &x509_cert::Certificate,
    issuer: &x509_cert::Certificate,
) -> Option<bool> {
    let signed = certificate.tbs_certificate().to_der().ok()?;
    let issuer_key = issuer.tbs_certificate().subject_public_key_info();
    let public_key = issuer_key.subject_public_key.as_bytes()?;
    let signature = certificate.signature().as_bytes()?;
    let key_algorithm = issuer_key.algorithm.to_der().ok()?;
    let signature_algorithm = certificate.signature_algorithm().to_der().ok()?;
    // rustls algorithm identifiers contain the SEQUENCE contents, not its TLV.
    let key_algorithm = AnyRef::from_der(&key_algorithm).ok()?;
    let signature_algorithm = AnyRef::from_der(&signature_algorithm).ok()?;
    let mut known = super::signature_algorithms()
        .all
        .iter()
        .filter(|algorithm| {
            algorithm.public_key_alg_id().as_ref() == key_algorithm.value()
                && algorithm.signature_alg_id().as_ref() == signature_algorithm.value()
        })
        .peekable();
    known.peek()?;
    Some(known.any(|algorithm| {
        algorithm
            .verify_signature(public_key, &signed, signature)
            .is_ok()
    }))
}
