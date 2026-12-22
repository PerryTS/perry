//! The outbound client's rustls configuration, built from the parts a TLS
//! client uses and nothing else.
//!
//! `turnloop_tls::ClientConfig::new` starts from ring's full default provider
//! and rustls's `WebPkiServerVerifier`. Linked into a program that only
//! fetches, that brings along three things no outbound client here can reach:
//!
//! * **Private-key loading and signing.** The provider's `key_provider` is
//!   ring's, whose `load_private_key` parses RSA, ECDSA and Ed25519 keys and
//!   signs with them. A client calls it only for client authentication, and
//!   no caller of this module offers a client certificate. The client provider's
//!   key loader refuses; a key loader comes from an API that accepts a key
//!   (`tls.connect`, `https.Agent` with `cert`/`key`, `tls.createServer`), which
//!   builds its own configuration from ring's full provider.
//! * **QUIC packet and header-protection keys.** ring's TLS 1.3 suites carry a
//!   QUIC key builder; TLS over TCP never asks for one. The client's TLS 1.3
//!   suites are ring's with the same common values, HKDF and AEAD, and no QUIC
//!   builder.
//! * **Certificate revocation lists.** `WebPkiServerVerifier` owns a CRL list,
//!   and its builder parses CRLs. No caller here accepts a CRL, so the client
//!   verifies with [`WebPkiVerifier`]: exactly the steps `WebPkiServerVerifier`
//!   takes when its CRL list is empty.
//!
//! What the client negotiates and checks does not change: the same suites in the
//! same order, key-exchange groups, protocol versions, roots, signature
//! algorithms, hostname check, ALPN and SNI. The tests pin every copied part to
//! ring's provider, so a rustls upgrade that changes one fails them.

use std::sync::Arc;

use turnloop_tls::rustls::{
    self,
    client::{
        danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
        verify_server_cert_signed_by_trust_anchor, verify_server_name,
    },
    crypto::{
        ring::{cipher_suite, DEFAULT_KX_GROUPS},
        CipherSuiteCommon, CryptoProvider, GetRandomFailed, KeyProvider, SecureRandom,
        WebPkiSupportedAlgorithms,
    },
    pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer, ServerName, UnixTime},
    server::ParsedCertificate,
    sign::SigningKey,
    DigitallySignedStruct, Error, RootCertStore, SignatureScheme, SupportedCipherSuite,
    Tls13CipherSuite,
};
use webpki::ring as alg;

/// ring's TLS 1.3 suite `suite`, for TLS over TCP: the same common values,
/// HKDF and AEAD, without the QUIC key builder.
const fn tls_over_tcp(suite: SupportedCipherSuite) -> Tls13CipherSuite {
    let SupportedCipherSuite::Tls13(suite) = suite else {
        panic!("not a TLS 1.3 suite");
    };
    Tls13CipherSuite {
        common: CipherSuiteCommon {
            suite: suite.common.suite,
            hash_provider: suite.common.hash_provider,
            confidentiality_limit: suite.common.confidentiality_limit,
        },
        hkdf_provider: suite.hkdf_provider,
        aead_alg: suite.aead_alg,
        quic: None,
    }
}

static TLS13_AES_256_GCM_SHA384: Tls13CipherSuite =
    tls_over_tcp(cipher_suite::TLS13_AES_256_GCM_SHA384);
static TLS13_AES_128_GCM_SHA256: Tls13CipherSuite =
    tls_over_tcp(cipher_suite::TLS13_AES_128_GCM_SHA256);
static TLS13_CHACHA20_POLY1305_SHA256: Tls13CipherSuite =
    tls_over_tcp(cipher_suite::TLS13_CHACHA20_POLY1305_SHA256);

/// ring's default suites, in ring's order (`rustls::crypto::ring::DEFAULT_CIPHER_SUITES`).
static CIPHER_SUITES: [SupportedCipherSuite; 9] = [
    SupportedCipherSuite::Tls13(&TLS13_AES_256_GCM_SHA384),
    SupportedCipherSuite::Tls13(&TLS13_AES_128_GCM_SHA256),
    SupportedCipherSuite::Tls13(&TLS13_CHACHA20_POLY1305_SHA256),
    cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
    cipher_suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
    cipher_suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
    cipher_suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
    cipher_suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
    cipher_suite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
];

/// ring's signature verification algorithms, as ring's provider names them
/// (rustls keeps that value private to `rustls::crypto::ring`).
static SIGNATURE_ALGORITHMS: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
    all: &[
        alg::ECDSA_P256_SHA256,
        alg::ECDSA_P256_SHA384,
        alg::ECDSA_P384_SHA256,
        alg::ECDSA_P384_SHA384,
        alg::ED25519,
        alg::RSA_PSS_2048_8192_SHA256_LEGACY_KEY,
        alg::RSA_PSS_2048_8192_SHA384_LEGACY_KEY,
        alg::RSA_PSS_2048_8192_SHA512_LEGACY_KEY,
        alg::RSA_PKCS1_2048_8192_SHA256,
        alg::RSA_PKCS1_2048_8192_SHA384,
        alg::RSA_PKCS1_2048_8192_SHA512,
        alg::RSA_PKCS1_2048_8192_SHA256_ABSENT_PARAMS,
        alg::RSA_PKCS1_2048_8192_SHA384_ABSENT_PARAMS,
        alg::RSA_PKCS1_2048_8192_SHA512_ABSENT_PARAMS,
    ],
    mapping: &[
        (
            SignatureScheme::ECDSA_NISTP384_SHA384,
            &[alg::ECDSA_P384_SHA384, alg::ECDSA_P256_SHA384],
        ),
        (
            SignatureScheme::ECDSA_NISTP256_SHA256,
            &[alg::ECDSA_P256_SHA256, alg::ECDSA_P384_SHA256],
        ),
        (SignatureScheme::ED25519, &[alg::ED25519]),
        (
            SignatureScheme::RSA_PSS_SHA512,
            &[alg::RSA_PSS_2048_8192_SHA512_LEGACY_KEY],
        ),
        (
            SignatureScheme::RSA_PSS_SHA384,
            &[alg::RSA_PSS_2048_8192_SHA384_LEGACY_KEY],
        ),
        (
            SignatureScheme::RSA_PSS_SHA256,
            &[alg::RSA_PSS_2048_8192_SHA256_LEGACY_KEY],
        ),
        (
            SignatureScheme::RSA_PKCS1_SHA512,
            &[alg::RSA_PKCS1_2048_8192_SHA512],
        ),
        (
            SignatureScheme::RSA_PKCS1_SHA384,
            &[alg::RSA_PKCS1_2048_8192_SHA384],
        ),
        (
            SignatureScheme::RSA_PKCS1_SHA256,
            &[alg::RSA_PKCS1_2048_8192_SHA256],
        ),
    ],
};

/// ring's system random source (what ring's provider uses).
#[derive(Debug)]
struct SystemRandom;

impl SecureRandom for SystemRandom {
    fn fill(&self, buf: &mut [u8]) -> Result<(), GetRandomFailed> {
        use ring::rand::SecureRandom as _;
        ring::rand::SystemRandom::new()
            .fill(buf)
            .map_err(|_| GetRandomFailed)
    }
}

/// A client without client authentication loads no private key.
#[derive(Debug)]
struct NoPrivateKeys;

impl KeyProvider for NoPrivateKeys {
    fn load_private_key(
        &self,
        _key_der: PrivateKeyDer<'static>,
    ) -> Result<Arc<dyn SigningKey>, Error> {
        Err(Error::General(
            "this TLS client configuration loads no private keys".into(),
        ))
    }
}

/// The client's crypto provider: ring's suites (TLS 1.3 without QUIC), key
/// exchange groups, signature verification and random source; no key loader.
pub fn client_provider() -> CryptoProvider {
    CryptoProvider {
        cipher_suites: CIPHER_SUITES.to_vec(),
        kx_groups: DEFAULT_KX_GROUPS.to_vec(),
        signature_verification_algorithms: SIGNATURE_ALGORITHMS,
        secure_random: &SystemRandom,
        key_provider: &NoPrivateKeys,
    }
}

/// Fill `out` from the client provider's random source.
pub fn secure_random(out: &mut [u8]) -> Result<(), GetRandomFailed> {
    SystemRandom.fill(out)
}

/// Server certificate verification against `roots`: the chain, its validity
/// at `now`, and the server name. What `WebPkiServerVerifier` does with no
/// CRLs, which is the only way any client here configures it.
#[derive(Debug)]
pub struct WebPkiVerifier {
    roots: Arc<RootCertStore>,
    algorithms: WebPkiSupportedAlgorithms,
}

impl WebPkiVerifier {
    pub fn new(roots: impl Into<Arc<RootCertStore>>, provider: &CryptoProvider) -> Self {
        Self {
            roots: roots.into(),
            algorithms: provider.signature_verification_algorithms,
        }
    }
}

impl ServerCertVerifier for WebPkiVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        let cert = ParsedCertificate::try_from(end_entity)?;
        verify_server_cert_signed_by_trust_anchor(
            &cert,
            &self.roots,
            intermediates,
            now,
            self.algorithms.all,
        )?;
        verify_server_name(&cert, server_name)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// `rejectUnauthorized: false`: no trust or name validation, but the peer
/// still proves possession of its key (turnloop-tls's behaviour, unchanged).
#[derive(Debug)]
struct Unverified {
    algorithms: WebPkiSupportedAlgorithms,
}

impl ServerCertVerifier for Unverified {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algorithms.supported_schemes()
    }
}

/// The Mozilla roots plus every certificate in `extra_ca_pem`.
pub fn default_roots(extra_ca_pem: &[u8]) -> Result<RootCertStore, Error> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    for cert in CertificateDer::pem_slice_iter(extra_ca_pem) {
        roots.add(cert.map_err(|e| Error::General(e.to_string()))?)?;
    }
    Ok(roots)
}

/// `turnloop_tls::ClientConfig::new(options, unix_seconds)`, built from
/// [`client_provider`] (unless `options.provider` names one) and
/// [`WebPkiVerifier`]. Same roots, protocol versions, ALPN, SNI and
/// `reject_unauthorized` handling.
pub fn client_config(
    options: turnloop_tls::ClientOptions,
    unix_seconds: u64,
) -> Result<turnloop_tls::ClientConfig, Error> {
    let provider = match options.provider {
        Some(provider) => provider,
        None => Arc::new(client_provider()),
    };
    let time = turnloop_tls::HostTime::new(unix_seconds);
    let roots = match options.ca {
        Some(ca) => {
            let mut roots = RootCertStore::empty();
            for cert in ca {
                roots.add(cert)?;
            }
            roots
        }
        None => default_roots(&options.extra_ca_pem)?,
    };
    let verifier: Arc<dyn ServerCertVerifier> = if options.reject_unauthorized {
        Arc::new(WebPkiVerifier::new(roots, &provider))
    } else {
        Arc::new(Unverified {
            algorithms: provider.signature_verification_algorithms,
        })
    };
    let mut config = rustls::ClientConfig::builder_with_details(provider, time.time_provider())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    config.alpn_protocols = options.alpn;
    config.enable_sni = options.enable_sni;
    Ok(turnloop_tls::ClientConfig::from_rustls(
        Arc::new(config),
        time,
    ))
}

#[cfg(test)]
mod tests;
