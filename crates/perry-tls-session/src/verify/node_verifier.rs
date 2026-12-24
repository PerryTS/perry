//! The certificate check of a client that rejects bad servers, for
//! `tls.connect`, HTTPS and `http2.connect`, and of a server that asks its
//! clients for a certificate.

use std::sync::Arc;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{pem::PemObject, CertificateDer, ServerName, UnixTime};
use rustls::server::{danger::ClientCertVerifier, ParsedCertificate, WebPkiClientVerifier};
use rustls::{CertificateError, DigitallySignedStruct, Error, RootCertStore, SignatureScheme};
use turnloop_tls::rustls;
use x509_cert::der::Decode;
use x509_cert::ext::pkix::name::DirectoryString;

use super::openssl_chain::{self as chain, Cause, Certificate, Purpose, RawCertificate, Trusted};
use super::{permissive, signature_algorithms};

/// Accepts the chain when webpki and OpenSSL's rules both do. OpenSSL's alone
/// are enough for two shapes that webpki refuses unseen, a leaf that is also a
/// CA and a version 1 leaf, for a leaf trusted without its issuer, and for an
/// issuer whose name is encoded in another way than in the certificate it
/// issued.
#[derive(Debug)]
pub struct NodeVerifier {
    /// Everything trusted, for webpki.
    roots: Arc<RootCertStore>,
    trusted: Trusted,
    trusts_built_in: bool,
    skip_hostname: bool,
    /// webpki's check of a client's chain, where this judges clients. `Err`
    /// trusts no root.
    clients: Option<Result<Arc<dyn ClientCertVerifier>, CertificateError>>,
}

impl NodeVerifier {
    /// Judges the clients of a server that trusts what [`Self::new`] does.
    pub fn of_clients(built_in: Arc<RootCertStore>, ca: &[Vec<u8>]) -> Self {
        let mut verifier = Self::new(built_in, ca, true);
        let webpki = WebPkiClientVerifier::builder_with_provider(
            verifier.roots.clone(),
            Arc::new(rustls::crypto::ring::default_provider()),
        );
        let webpki = webpki.build().map_err(|_| CertificateError::UnknownIssuer);
        verifier.trusted.purpose = Purpose::Client;
        verifier.clients = Some(webpki);
        verifier
    }

    /// Trusts `built_in` and the certificates in the PEM texts of `ca`; what
    /// does not parse there trusts nothing. `skip_hostname` leaves
    /// the name to a `checkServerIdentity` callback.
    pub fn new(built_in: Arc<RootCertStore>, ca: &[Vec<u8>], skip_hostname: bool) -> Self {
        let trusts_built_in = !built_in.is_empty();
        let mut roots = built_in.clone();
        let mut certificates = Vec::new();
        for pem in ca {
            // Node reads an entry up to its first broken certificate.
            for der in CertificateDer::pem_slice_iter(pem).map_while(Result::ok) {
                let Some(certificate) = Certificate::from_der(&der) else {
                    break;
                };
                certificates.push(certificate);
                let _ = Arc::make_mut(&mut roots).add(der);
            }
        }
        Self {
            roots,
            trusted: Trusted {
                certificates,
                anchors: built_in,
                purpose: Purpose::Server,
                partial_chain: false,
            },
            trusts_built_in,
            skip_hostname,
            clients: None,
        }
    }

    /// The certificates of `ca` that issued the chain a peer `sent`, as DER
    /// one after another.
    pub fn trusted_issuers(&self, sent: &[Vec<u8>]) -> Vec<u8> {
        chain::trusted_issuers(sent, &self.trusted)
    }

    /// Whether the roots given apart from `ca` are trusted, of which only the
    /// name and key are kept.
    pub fn trusts_built_in(&self) -> bool {
        self.trusts_built_in
    }

    /// Node's `allowPartialTrustChain`: a certificate of `ca` that another one
    /// issued also ends a chain.
    pub fn allow_partial_chain(mut self, allow: bool) -> Self {
        self.trusted.partial_chain = allow;
        self
    }

    pub(super) fn verify_chain(
        &self,
        leaf: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        now: UnixTime,
    ) -> Result<(), Error> {
        let webpki = match &self.clients {
            Some(Ok(clients)) => clients
                .verify_client_cert(leaf, intermediates, now)
                .map(drop),
            Some(Err(cause)) => Err(Error::InvalidCertificate(cause.clone())),
            None => ParsedCertificate::try_from(leaf).and_then(|parsed| {
                rustls::client::verify_server_cert_signed_by_trust_anchor(
                    &parsed,
                    &self.roots,
                    intermediates,
                    now,
                    signature_algorithms().all,
                )
            }),
        };
        let presented = std::iter::once(leaf)
            .chain(intermediates)
            .map(|der| der.as_ref());
        let Some(verdict) = chain::judge(presented, &self.trusted, now) else {
            return Err(Error::InvalidCertificate(CertificateError::BadEncoding));
        };
        match (webpki, verdict.failure) {
            (Ok(()), None) => Ok(()),
            (Err(error), None)
                if verdict.complete && (verdict.trusted_leaf || refused_unseen(&error)) =>
            {
                Ok(())
            }
            (Err(Error::InvalidCertificate(CertificateError::UnknownIssuer)), None)
                if verdict.complete && verdict.renamed =>
            {
                Ok(())
            }
            (Err(error), None) => Err(webpki_cause(&error).map_or(error, rejection)),
            (_, Some(cause)) => Err(rejection(cause)),
        }
    }

    fn verify_name(&self, leaf: &CertificateDer<'_>, name: &ServerName<'_>) -> Result<(), Error> {
        let host = match name {
            ServerName::DnsName(host) => Some(host.as_ref()),
            _ => None,
        };
        if host.is_some_and(|host| certificate_names(leaf, host)) {
            return Ok(());
        }
        // webpki judges an IP address, and says which names the leaf has.
        match ParsedCertificate::try_from(leaf)
            .and_then(|parsed| rustls::client::verify_server_name(&parsed, name))
        {
            Ok(()) if host.is_none() => Ok(()),
            // A version 1 certificate has no names webpki can read.
            Err(error) if !refused_unseen(&error) => Err(mismatch(error, leaf)),
            _ => Err(mismatch(
                Error::InvalidCertificate(CertificateError::NotValidForName),
                leaf,
            )),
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

/// A trusted certificate for another host, kept for the `cert` of Node's error.
#[derive(Debug)]
pub struct NameMismatch {
    pub error: Error,
    pub leaf: Vec<u8>,
}

impl std::fmt::Display for NameMismatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.error.fmt(f)
    }
}

impl std::error::Error for NameMismatch {}

fn mismatch(error: Error, leaf: &[u8]) -> Error {
    Error::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(
        NameMismatch {
            error,
            leaf: leaf.to_vec(),
        },
    ))))
}

pub fn name_mismatch(error: &Error) -> Option<&NameMismatch> {
    match error {
        Error::InvalidCertificate(CertificateError::Other(other)) => other.0.downcast_ref(),
        _ => None,
    }
}

fn rejection(cause: Cause) -> Error {
    Error::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(
        Rejection(cause),
    ))))
}

/// Node's code and text for an error of this verifier's own.
pub(super) fn node_cause(error: &Error) -> Option<Cause> {
    match error {
        Error::InvalidCertificate(CertificateError::Other(other)) => {
            other.0.downcast_ref::<Rejection>().map(|own| own.0)
        }
        _ => None,
    }
}

/// Node's `checkServerIdentity` for a DNS name: the certificate's DNS names,
/// or the subject's Common Names when it lists none.
fn certificate_names(leaf: &[u8], host: &str) -> bool {
    let Ok(certificate) = RawCertificate::from_der(leaf) else {
        return false;
    };
    let mut names = chain::dns_names(&certificate);
    if names.is_empty() {
        names = common_names(&certificate).collect();
    }
    names.iter().any(|name| dns_name_matches(name, host))
}

fn common_names(certificate: &RawCertificate) -> impl Iterator<Item = String> + '_ {
    let subject = certificate.tbs_certificate().subject();
    subject
        .iter_rdn()
        .flat_map(|names| names.iter())
        .filter(|attribute| attribute.oid.to_string() == "2.5.4.3")
        .filter_map(|attribute| DirectoryString::try_from(&attribute.value).ok())
        .map(|value| value.value().into_owned())
}

/// The subject's Common Name in a DER certificate.
pub fn certificate_common_name(certificate: &[u8]) -> Option<String> {
    common_names(&RawCertificate::from_der(certificate).ok()?).next()
}

/// Node's `check`: one `*` may stand for part of the first label, when at least
/// two labels follow it.
fn dns_name_matches(pattern: &str, host: &str) -> bool {
    let labels = |name: &str| -> Vec<String> {
        let name = name.strip_suffix('.').unwrap_or(name);
        name.to_ascii_lowercase()
            .split('.')
            .map(str::to_owned)
            .collect()
    };
    let (host, pattern) = (labels(host), labels(pattern));
    if host.len() != pattern.len()
        || host[1..] != pattern[1..]
        || pattern
            .iter()
            .any(|label| label.is_empty() || !label.bytes().all(|byte| byte.is_ascii_graphic()))
    {
        return false;
    }
    let (first, host) = (&pattern[0], &host[0]);
    match first.split_once('*') {
        Some((start, end)) if !first.contains("xn--") => {
            pattern.len() > 2
                && !end.contains('*')
                && !host.is_empty()
                && host.len() >= start.len() + end.len()
                && host.starts_with(start)
                && host.ends_with(end)
        }
        _ => first == host,
    }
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

    #[test]
    fn dns_name_matching_drops_one_final_dot() {
        assert!(dns_name_matches("a.example.com.", "a.example.com"));
        assert!(!dns_name_matches("a.example.com..", "a.example.com"));
        assert!(!dns_name_matches("*.example.com..", "a.example.com"));
    }
}
