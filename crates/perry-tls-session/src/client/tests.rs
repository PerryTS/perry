//! The client provider and verifier against ring's provider and
//! `turnloop_tls::ClientConfig::new`: the copied parts are pinned to ring's,
//! and real in-memory handshakes end the same way under both configurations.

use super::*;
use crate::session::TlsSession;
use std::time::{SystemTime, UNIX_EPOCH};
use turnloop_tls::rustls::crypto::ring::default_provider;
use turnloop_tls::rustls::pki_types::{pem::PemObject, CertificateDer, ServerName};
use turnloop_tls::rustls::version::{TLS12, TLS13};

const TEST_CERT: &str = include_str!("../../tests/test-cert.pem");
const TEST_CA: &str = include_str!("../../tests/test-ca.pem");
const TEST_KEY: &str = include_str!("../../tests/test-key.pem");

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[test]
fn cipher_suites_are_rings_in_rings_order_without_quic() {
    let ring = default_provider().cipher_suites;
    let ours = client_provider().cipher_suites;
    assert_eq!(ours.len(), ring.len());
    for (ours, ring) in ours.iter().zip(&ring) {
        assert_eq!(ours.suite(), ring.suite());
        assert_eq!(ours.version(), ring.version());
        match (ours, ring) {
            (SupportedCipherSuite::Tls13(ours), SupportedCipherSuite::Tls13(ring)) => {
                assert!(ours.quic.is_none());
                assert_eq!(
                    ours.common.hash_provider.algorithm(),
                    ring.common.hash_provider.algorithm()
                );
                assert_eq!(
                    ours.common.confidentiality_limit,
                    ring.common.confidentiality_limit
                );
                assert_eq!(ours.aead_alg.key_len(), ring.aead_alg.key_len());
                assert_eq!(ours.aead_alg.fips(), ring.aead_alg.fips());
            }
            (SupportedCipherSuite::Tls12(ours), SupportedCipherSuite::Tls12(ring)) => {
                assert_eq!(ours.kx, ring.kx);
                assert_eq!(ours.sign, ring.sign);
                assert_eq!(
                    ours.common.hash_provider.algorithm(),
                    ring.common.hash_provider.algorithm()
                );
                assert_eq!(
                    ours.common.confidentiality_limit,
                    ring.common.confidentiality_limit
                );
                assert_eq!(ours.aead_alg.fips(), ring.aead_alg.fips());
            }
            _ => panic!("protocol version differs for {:?}", ours.suite()),
        }
    }
}

#[test]
fn key_exchange_groups_are_rings() {
    let ring: Vec<_> = default_provider()
        .kx_groups
        .iter()
        .map(|g| g.name())
        .collect();
    let ours: Vec<_> = client_provider()
        .kx_groups
        .iter()
        .map(|g| g.name())
        .collect();
    assert_eq!(ours, ring);
}

#[test]
fn signature_algorithms_are_rings_entry_by_entry() {
    let ring = default_provider().signature_verification_algorithms;
    let ours = client_provider().signature_verification_algorithms;
    let id = |a: &&dyn rustls::pki_types::SignatureVerificationAlgorithm| {
        (
            a.public_key_alg_id().as_ref().to_vec(),
            a.signature_alg_id().as_ref().to_vec(),
            a.fips(),
        )
    };
    let ids = |all: &[&dyn rustls::pki_types::SignatureVerificationAlgorithm]| {
        all.iter().map(id).collect::<Vec<_>>()
    };
    assert_eq!(ids(ours.all), ids(ring.all));
    assert_eq!(ours.mapping.len(), ring.mapping.len());
    for ((ours_scheme, ours), (ring_scheme, ring)) in ours.mapping.iter().zip(ring.mapping) {
        assert_eq!(ours_scheme, ring_scheme);
        assert_eq!(ids(ours), ids(ring));
    }
    assert_eq!(ours.supported_schemes(), ring.supported_schemes());
}

#[test]
fn the_client_provider_loads_no_private_key() {
    let key = PrivateKeyDer::from_pem_slice(TEST_KEY.as_bytes()).unwrap();
    assert!(client_provider()
        .key_provider
        .load_private_key(key)
        .is_err());
    let mut bytes = [0u8; 32];
    secure_random(&mut bytes).unwrap();
    assert_ne!(bytes, [0u8; 32]);
}

fn server(
    versions: &[&'static rustls::SupportedProtocolVersion],
    suite: Option<SupportedCipherSuite>,
) -> TlsSession {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_slice_iter(TEST_CERT.as_bytes())
        .collect::<Result<_, _>>()
        .unwrap();
    let key = PrivateKeyDer::from_pem_slice(TEST_KEY.as_bytes()).unwrap();
    let mut provider = default_provider();
    if let Some(suite) = suite {
        provider.cipher_suites = vec![suite];
    }
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(versions)
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .unwrap();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    TlsSession::server(Arc::new(config)).unwrap()
}

fn options(ca: bool, extra_ca: bool, reject_unauthorized: bool) -> turnloop_tls::ClientOptions {
    let pem = TEST_CA.as_bytes();
    turnloop_tls::ClientOptions {
        ca: ca.then(|| {
            CertificateDer::pem_slice_iter(pem)
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        }),
        extra_ca_pem: if extra_ca { pem.to_vec() } else { Vec::new() },
        reject_unauthorized,
        ..Default::default()
    }
}

/// Handshake `config` against `server`; the client's failure, if any, and the ALPN.
fn handshake(
    config: &turnloop_tls::ClientConfig,
    host: &str,
    mut server: TlsSession,
) -> (Option<crate::session::Failure>, Option<Vec<u8>>) {
    let name = ServerName::try_from(host.to_string()).unwrap();
    let mut client = TlsSession::client(config.rustls_config().clone(), name).unwrap();
    client.write(b"ping");
    for _ in 0..64 {
        client.pump();
        let to_server = client.take_output();
        server.receive(&to_server);
        server.pump();
        let to_client = server.take_output();
        client.receive(&to_client);
        client.pump();
        if to_server.is_empty() && to_client.is_empty() && !client.has_output() {
            break;
        }
    }
    (
        client.failure().cloned(),
        client.alpn_protocol().map(<[u8]>::to_vec),
    )
}

/// Ours and turnloop's `ClientConfig::new` end every handshake the same way;
/// the text of a failure is Node's in ours alone.
fn same_outcome(
    options: impl Fn() -> turnloop_tls::ClientOptions,
    host: &str,
    versions: &[&'static rustls::SupportedProtocolVersion],
    suite: Option<SupportedCipherSuite>,
) -> Option<crate::session::Failure> {
    let ours = client_config(options(), now()).unwrap();
    let theirs = turnloop_tls::ClientConfig::new(options(), now()).unwrap();
    let a = handshake(&ours, host, server(versions, suite));
    let b = handshake(&theirs, host, server(versions, suite));
    let outcome = |(failure, alpn): &(Option<crate::session::Failure>, _)| {
        (failure.as_ref().map(|it| it.code), Clone::clone(alpn))
    };
    assert_eq!(outcome(&a), outcome(&b), "host {host}");
    a.0
}

#[test]
fn trusted_server_is_accepted_over_tls13_and_tls12() {
    for versions in [&[&TLS13][..], &[&TLS12][..]] {
        for (ca, extra) in [(true, false), (false, true)] {
            let failure = same_outcome(|| options(ca, extra, true), "localhost", versions, None);
            assert_eq!(failure, None);
        }
    }
}

#[test]
fn every_tls13_suite_and_every_rsa_tls12_suite_negotiates() {
    for suite in client_provider().cipher_suites {
        let (versions, usable): (&[&'static rustls::SupportedProtocolVersion], bool) = match suite {
            SupportedCipherSuite::Tls13(_) => (&[&TLS13], true),
            // The test key is RSA; ECDSA suites cannot be served with it.
            SupportedCipherSuite::Tls12(s) => (
                &[&TLS12],
                s.sign.contains(&rustls::SignatureScheme::RSA_PSS_SHA256),
            ),
        };
        if !usable {
            continue;
        }
        let ring_suite = default_provider()
            .cipher_suites
            .into_iter()
            .find(|s| s.suite() == suite.suite())
            .unwrap();
        let failure = same_outcome(
            || options(true, false, true),
            "localhost",
            versions,
            Some(ring_suite),
        );
        assert_eq!(failure, None, "{:?}", suite.suite());
    }
}

#[test]
fn untrusted_server_is_rejected_with_the_same_code() {
    let failure = same_outcome(|| options(false, false, true), "localhost", &[&TLS13], None);
    assert_eq!(
        failure.unwrap().message,
        "unable to verify the first certificate"
    );
}

#[test]
fn hostname_mismatch_is_rejected_with_the_same_code() {
    for host in ["example.com", "127.0.0.1"] {
        let failure = same_outcome(|| options(true, false, true), host, &[&TLS13], None);
        assert!(failure.is_some(), "{host}");
    }
}

#[test]
fn reject_unauthorized_false_skips_trust_and_name_only() {
    for host in ["localhost", "example.com"] {
        let failure = same_outcome(|| options(false, false, false), host, &[&TLS13], None);
        assert_eq!(failure, None, "{host}");
    }
}

// Node warns about it and connects with the roots it has.
#[test]
fn a_malformed_extra_ca_trusts_nothing_more() {
    let bad = turnloop_tls::ClientOptions {
        extra_ca_pem: b"-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n".to_vec(),
        ..Default::default()
    };
    let config = client_config(bad, now()).unwrap();
    let (failure, _) = handshake(&config, "localhost", server(&[&TLS13], None));
    assert!(failure.is_some());
}

#[test]
fn a_ca_replaces_the_extra_ones() {
    let none = turnloop_tls::ClientOptions {
        ca: Some(Vec::new()),
        ..options(false, true, true)
    };
    let config = client_config(none, now()).unwrap();
    let (failure, _) = handshake(&config, "localhost", server(&[&TLS13], None));
    assert!(failure.is_some());
}
