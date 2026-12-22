//! The certificate check of a client that rejects bad servers, for
//! `tls.connect`, HTTPS and `http2.connect`.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::server::ParsedCertificate;
use rustls::{CertificateError, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use x509_cert::der::Decode;
use x509_cert::ext::pkix::name::{DirectoryString, GeneralName};
use x509_cert::ext::pkix::SubjectAltName;

use super::openssl_chain::{self as chain, Cause, Certificate, RawCertificate, Trusted};
use super::{permissive, signature_algorithms};

/// Accepts the chain when webpki and OpenSSL's rules both do. OpenSSL's alone
/// are enough for two shapes that webpki refuses unseen: a leaf that is also
/// a CA, and a version 1 leaf.
#[derive(Debug)]
pub struct NodeVerifier {
    /// Everything trusted, for webpki.
    roots: Arc<RootCertStore>,
    trusted: Trusted,
    skip_hostname: bool,
}

impl NodeVerifier {
    /// Trusts `built_in` and the certificates in the PEM texts of `ca`; as in
    /// Node, what does not parse there trusts nothing. `skip_hostname` leaves
    /// the name to a `checkServerIdentity` callback.
    pub fn new(built_in: Arc<RootCertStore>, ca: &[Vec<u8>], skip_hostname: bool) -> Self {
        let mut roots = built_in.clone();
        let mut anchors = built_in;
        let mut certificates = Vec::new();
        for pem in ca {
            for der in rustls_pemfile::certs(&mut pem.as_slice()).flatten() {
                match Certificate::from_der(&der) {
                    Some(certificate) => certificates.push(certificate),
                    None => drop(Arc::make_mut(&mut anchors).add(der.clone())),
                }
                let _ = Arc::make_mut(&mut roots).add(der);
            }
        }
        Self {
            roots,
            trusted: Trusted {
                certificates,
                anchors,
            },
            skip_hostname,
        }
    }

    fn verify_chain(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<(), Error> {
        let webpki = ParsedCertificate::try_from(leaf).and_then(|parsed| {
            rustls::client::verify_server_cert_signed_by_trust_anchor(
                &parsed,
                &self.roots,
                intermediates,
                now,
                signature_algorithms().all,
            )
        });
        let presented = std::iter::once(leaf)
            .chain(intermediates)
            .map(|der| der.as_ref());
        let Some(verdict) = chain::judge(presented, &self.trusted, now) else {
            return webpki;
        };
        match (webpki, verdict.failure) {
            (Ok(()), None) => Ok(()),
            (Err(error), None) if verdict.complete && refused_unseen(&error) => Ok(()),
            (Err(error), None) => Err(webpki_cause(&error).map_or(error, rejection)),
            (_, Some(cause)) => Err(rejection(cause)),
        }
    }

    fn verify_name(&self, leaf: &CertificateDer<'_>, name: &ServerName<'_>) -> Result<(), Error> {
        let verified = ParsedCertificate::try_from(leaf)
            .and_then(|parsed| rustls::client::verify_server_name(&parsed, name));
        match verified {
            Err(_) if matches_common_name(leaf, name) => Ok(()),
            // A version 1 certificate has no names webpki can read.
            Err(error) if refused_unseen(&error) => {
                Err(Error::InvalidCertificate(CertificateError::NotValidForName))
            }
            result => result,
        }
    }
}

impl ServerCertVerifier for NodeVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        self.verify_chain(end_entity, intermediates, now)?;
        if !self.skip_hostname {
            self.verify_name(end_entity, server_name)?;
        }
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &signature_algorithms())
            .or_else(|error| version_1_possession(error, message, cert, dss))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &signature_algorithms())
            .or_else(|error| version_1_possession(error, message, cert, dss))
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        signature_algorithms().supported_schemes()
    }
}

/// webpki reads no key from a version 1 certificate.
fn version_1_possession(
    error: Error,
    message: &[u8],
    leaf: &CertificateDer<'_>,
    signed: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, Error> {
    if webpki_text(&error).as_deref() == Some("UnsupportedCertVersion")
        && permissive::proves_possession(message, leaf, signed) == Some(true)
    {
        return Ok(HandshakeSignatureValid::assertion());
    }
    Err(error)
}

/// webpki's own error, where rustls has no variant for it.
fn webpki_text(error: &Error) -> Option<String> {
    match error {
        Error::InvalidCertificate(CertificateError::Other(other)) => Some(other.0.to_string()),
        _ => None,
    }
}

/// The leaf's shape made webpki refuse it before it looked at the chain.
fn refused_unseen(error: &Error) -> bool {
    matches!(
        webpki_text(error).as_deref(),
        Some("CaUsedAsEndEntity" | "UnsupportedCertVersion")
    )
}

/// Node's code for a chain only webpki refuses. `None` keeps an error that
/// already has one.
fn webpki_cause(error: &Error) -> Option<Cause> {
    match error {
        Error::InvalidCertificate(CertificateError::Expired)
        | Error::InvalidCertificate(CertificateError::ExpiredContext { .. })
        | Error::InvalidCertificate(CertificateError::NotValidYet)
        | Error::InvalidCertificate(CertificateError::NotValidYetContext { .. })
        | Error::InvalidCertificate(CertificateError::Revoked) => None,
        Error::InvalidCertificate(CertificateError::UnknownIssuer) => Some(chain::UNVERIFIED_LEAF),
        _ if refused_unseen(error) => Some(chain::UNVERIFIED_LEAF),
        // Such as a name constraint, which Node has no code for.
        _ => Some(("UNSPECIFIED", "certificate verification failed")),
    }
}

/// An error whose code and text are Node's.
#[derive(Debug)]
struct Rejection(Cause);

impl std::fmt::Display for Rejection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0 .1)
    }
}

impl std::error::Error for Rejection {}

fn rejection(cause: Cause) -> Error {
    Error::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(
        Rejection(cause),
    ))))
}

/// Node's code and text for an error of this verifier's own.
pub(crate) fn node_cause(error: &Error) -> Option<Cause> {
    match error {
        Error::InvalidCertificate(CertificateError::Other(other)) => {
            other.0.downcast_ref::<Rejection>().map(|own| own.0)
        }
        _ => None,
    }
}

/// Node compares a DNS name with the subject's Common Name when the
/// certificate lists no DNS name, and never does so for an IP address.
fn matches_common_name(leaf: &[u8], name: &ServerName<'_>) -> bool {
    let ServerName::DnsName(host) = name else {
        return false;
    };
    let Ok(certificate) = RawCertificate::from_der(leaf) else {
        return false;
    };
    let lists_dns_names = match certificate
        .tbs_certificate()
        .get_extension::<SubjectAltName>()
    {
        Ok(None) => false,
        Ok(Some((_, names))) => names
            .0
            .iter()
            .any(|name| matches!(name, GeneralName::DnsName(_))),
        Err(_) => true,
    };
    !lists_dns_names
        && common_name(&certificate)
            .is_some_and(|common_name| dns_name_matches(&common_name, host.as_ref()))
}

fn common_name(certificate: &RawCertificate) -> Option<String> {
    let subject = certificate.tbs_certificate().subject();
    subject
        .iter_rdn()
        .flat_map(|names| names.iter())
        .filter(|attribute| attribute.oid.to_string() == "2.5.4.3")
        .find_map(|attribute| DirectoryString::try_from(&attribute.value).ok())
        .map(|value| value.value().into_owned())
}

/// The subject's Common Name in a DER certificate.
pub fn certificate_common_name(certificate: &[u8]) -> Option<String> {
    common_name(&RawCertificate::from_der(certificate).ok()?)
}

fn dns_name_matches(pattern: &str, host: &str) -> bool {
    let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if pattern == host {
        return true;
    }
    let Some(suffix) = pattern.strip_prefix("*.") else {
        return false;
    };
    host.strip_suffix(suffix)
        .and_then(|prefix| prefix.strip_suffix('.'))
        .is_some_and(|label| !label.is_empty() && !label.contains('.'))
}

#[cfg(test)]
mod tests {
    use super::dns_name_matches;

    #[test]
    fn dns_name_matching_limits_wildcards_to_one_label() {
        assert!(dns_name_matches("*.example.com", "api.example.com"));
        assert!(!dns_name_matches("*.example.com", "a.b.example.com"));
        assert!(!dns_name_matches("*.example.com", "example.com"));
        assert!(!dns_name_matches("*.example.com", ".example.com"));
    }
}
