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
//!   verifies with [`NodeVerifier`], which trusts what Node trusts.
//!
//! What the client negotiates is the same: suites in the same order,
//! key-exchange groups, protocol versions, roots, ALPN and SNI. The signature
//! algorithms are ring's and the ECDSA ones it lacks. The tests pin every copied part to
//! ring's provider, so a rustls upgrade that changes one fails them.

use std::sync::{Arc, Mutex};

use turnloop_tls::rustls::{
    self, Error, RootCertStore, SignatureScheme, SupportedCipherSuite, Tls13CipherSuite,
    client::danger::ServerCertVerifier,
    crypto::{
        CipherSuiteCommon, CryptoProvider, GetRandomFailed, KeyProvider, SecureRandom,
        WebPkiSupportedAlgorithms,
        ring::{DEFAULT_KX_GROUPS, cipher_suite},
    },
    pki_types::PrivateKeyDer,
    sign::SigningKey,
};
use webpki::ring as alg;

use crate::nist;
use crate::verify::{NodeVerifier, permissive::AcceptAnyChain};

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
/// (rustls keeps that value private to `rustls::crypto::ring`), and those of
/// [`nist`], which OpenSSL has beside them.
pub(crate) static SIGNATURE_ALGORITHMS: WebPkiSupportedAlgorithms = WebPkiSupportedAlgorithms {
    all: &[
        alg::ECDSA_P256_SHA256,
        alg::ECDSA_P256_SHA384,
        alg::ECDSA_P384_SHA256,
        alg::ECDSA_P384_SHA384,
        nist::P256_SHA512,
        nist::P384_SHA512,
        nist::P521_SHA256,
        nist::P521_SHA384,
        nist::P521_SHA512,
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
    // TLS 1.3 takes only the first algorithm of a scheme, whose curve it names.
    mapping: &[
        (
            SignatureScheme::ECDSA_NISTP384_SHA384,
            &[
                alg::ECDSA_P384_SHA384,
                alg::ECDSA_P256_SHA384,
                nist::P521_SHA384,
            ],
        ),
        (
            SignatureScheme::ECDSA_NISTP256_SHA256,
            &[
                alg::ECDSA_P256_SHA256,
                alg::ECDSA_P384_SHA256,
                nist::P521_SHA256,
            ],
        ),
        (
            SignatureScheme::ECDSA_NISTP521_SHA512,
            &[nist::P521_SHA512, nist::P384_SHA512, nist::P256_SHA512],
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

/// `turnloop_tls::ClientConfig::new(options, unix_seconds)`, built from
/// [`client_provider`] (unless `options.provider` names one) and
/// [`NodeVerifier`]. Same roots, protocol versions, ALPN and SNI.
pub fn client_config(
    mut options: turnloop_tls::ClientOptions,
    unix_seconds: u64,
) -> Result<turnloop_tls::ClientConfig, Error> {
    let mut roots = RootCertStore::empty();
    // A `ca` replaces the extra certificates too.
    let mut extra = Vec::new();
    match options.ca.take() {
        Some(ca) => {
            for cert in ca {
                roots.add(cert)?;
            }
        }
        None => {
            roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            extra.push(std::mem::take(&mut options.extra_ca_pem));
        }
    }
    config_with(
        NodeVerifier::new(roots.into(), &extra, false),
        options,
        unix_seconds,
    )
}

/// [`client_config`] that trusts the certificates of `pem` alone, an empty text
/// nothing: what `tls.setDefaultCACertificates` asks for.
pub fn client_config_trusting(
    pem: Vec<u8>,
    options: turnloop_tls::ClientOptions,
    unix_seconds: u64,
) -> Result<turnloop_tls::ClientConfig, Error> {
    let verifier = NodeVerifier::new(RootCertStore::empty().into(), &[pem], false);
    config_with(verifier, options, unix_seconds)
}

/// The one configuration of every connection of a client such as `fetch`. It is
/// built again each time `tls.setDefaultCACertificates` replaces the roots.
pub struct SharedConfig(Mutex<Option<(u64, Result<turnloop_tls::ClientConfig, String>)>>);

impl Default for SharedConfig {
    fn default() -> Self {
        Self::new()
    }
}

impl SharedConfig {
    pub const fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// `replaced` is `perry_ffi::replaced_default_ca`. `environment` gives the
    /// extra PEM texts to trust, and whether to refuse an unauthorized server.
    pub fn get<'a>(
        &self,
        alpn: &[&[u8]],
        replaced: impl FnOnce(Option<u64>) -> Option<(u64, Vec<u8>)>,
        environment: impl FnOnce() -> (&'a [Vec<u8>], bool),
    ) -> Result<turnloop_tls::ClientConfig, String> {
        let mut built = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let known = built.as_ref().map(|(version, _)| *version);
        let replaced = replaced(known);
        let version = replaced.as_ref().map_or(0, |(version, _)| *version);
        if let Some((_, config)) = built.as_ref().filter(|(it, _)| *it == version) {
            return config.clone();
        }
        let (extra, reject_unauthorized) = environment();
        let options = turnloop_tls::ClientOptions {
            alpn: alpn.iter().map(|name| name.to_vec()).collect(),
            ca: None,
            extra_ca_pem: extra.join(&b'\n'),
            reject_unauthorized,
            enable_sni: true,
            provider: None,
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |now| now.as_secs());
        let config = match replaced {
            Some((_, pem)) => client_config_trusting(pem, options, now),
            None => client_config(options, now),
        }
        .map_err(|e| e.to_string());
        built.insert((version, config)).1.clone()
    }
}

fn config_with(
    verifier: NodeVerifier,
    options: turnloop_tls::ClientOptions,
    unix_seconds: u64,
) -> Result<turnloop_tls::ClientConfig, Error> {
    let provider = match options.provider {
        Some(provider) => provider,
        None => Arc::new(client_provider()),
    };
    let time = turnloop_tls::HostTime::new(unix_seconds);
    let verifier: Arc<dyn ServerCertVerifier> = if options.reject_unauthorized {
        Arc::new(verifier)
    } else {
        Arc::new(AcceptAnyChain)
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
