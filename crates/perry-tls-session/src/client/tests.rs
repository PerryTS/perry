//! The client provider and verifier against ring's provider and
//! `turnloop_tls::ClientConfig::new`: the copied parts are pinned to ring's,
//! and real in-memory handshakes end the same way under both configurations.

use super::*;
use crate::session::TlsSession;
use std::time::{SystemTime, UNIX_EPOCH};
use turnloop_tls::rustls::crypto::ring::default_provider;
use turnloop_tls::rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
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
fn signature_algorithms_are_rings_and_the_ecdsa_it_lacks() {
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
    let added = [
        nist::P256_SHA512,
        nist::P384_SHA512,
        nist::P521_SHA256,
        nist::P521_SHA384,
        nist::P521_SHA512,
    ];
    let added = ids(&added);
    let without_added = |all: &[&dyn rustls::pki_types::SignatureVerificationAlgorithm]| {
        let mut all = ids(all);
        all.retain(|it| !added.contains(it));
        all
    };
    assert_eq!(without_added(ours.all), ids(ring.all));
    assert_eq!(ours.all.len(), ring.all.len() + added.len());
    let of_ring = ours
        .mapping
        .iter()
        .filter(|(scheme, _)| *scheme != SignatureScheme::ECDSA_NISTP521_SHA512);
    assert_eq!(ours.mapping.len(), ring.mapping.len() + 1);
    for ((ours_scheme, ours), (ring_scheme, ring)) in of_ring.zip(ring.mapping) {
        assert_eq!(ours_scheme, ring_scheme);
        assert_eq!(without_added(ours), ids(ring));
        // TLS 1.3 takes the first one alone.
        assert_eq!(id(&ours[0]), id(&ring[0]));
    }
}

#[test]
fn the_client_provider_loads_no_private_key() {
    let key = PrivateKeyDer::from_pem_slice(TEST_KEY.as_bytes()).unwrap();
    assert!(
        client_provider()
            .key_provider
            .load_private_key(key)
            .is_err()
    );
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

#[test]
fn the_default_roots_a_program_sets_are_the_only_ones() {
    let options = || options(false, true, true);
    let trusts = |pem: &str| {
        let config = client_config_trusting(pem.into(), options(), now()).unwrap();
        handshake(&config, "localhost", server(&[&TLS13], None))
            .0
            .is_none()
    };
    assert!(trusts(TEST_CA));
    assert!(!trusts(""));
    assert!(!trusts(TEST_CERT));
}

#[test]
fn a_shared_configuration_follows_the_default_roots() {
    let shared = SharedConfig::new();
    let mut built = 0;
    let mut connects = |version: u64, pem: &str| {
        let config = shared.get(
            &[],
            |known| {
                let text = if known == Some(version) { "" } else { pem };
                (version != 0).then(|| (version, text.into()))
            },
            || {
                built += 1;
                (&[], true)
            },
        );
        handshake(&config.unwrap(), "localhost", server(&[&TLS13], None))
            .0
            .is_none()
    };
    assert!(!connects(0, ""));
    assert!(connects(1, TEST_CA));
    assert!(connects(1, TEST_CA), "the text comes only once");
    assert!(!connects(2, ""));
    assert_eq!(built, 3);
}

/// Self-signed for `localhost`, with a P-521 key and with an Ed448 one.
const P521_CERT: &str = "MIIB/DCCAV2gAwIBAgIUZ8ExCxVLLWnwJS7iociMoKyZcZEwCgYIKoZIzj0EAwIwFDESMBAGA1UE\
    AwwJbG9jYWxob3N0MCAXDTI2MTIyNDExNTMzM1oYDzIxMjYxMTMwMTE1MzMzWjAUMRIwEAYDVQQD\
    DAlsb2NhbGhvc3QwgZswEAYHKoZIzj0CAQYFK4EEACMDgYYABABKGdOo43DRJvCHatPgB1iVgJjI\
    DWaJOGX8YOzu9SWhrAnEBOtNS/tjBPt5d3bunAnPsOvVAsuuvZd/bNyWTZoOMQCTsukCtHkHIDev\
    mbA/lX9UnTHGUuVFNt/UZFGJm9Dl9V84kQY/wGHOSs246a5LRjv/beYVqxPo6zRJlWr5l5IzvaNI\
    MEYwHQYDVR0OBBYEFPgZV/Qn0B8e40T+ds/60Se9fAWmMA8GA1UdEwEB/wQFMAMBAf8wFAYDVR0R\
    BA0wC4IJbG9jYWxob3N0MAoGCCqGSM49BAMCA4GMADCBiAJCAK8+0ZMo4YyboBZLnakAveXA9p0n\
    1mUT1RQsgnNiN9Td56b2oH977k4ZxbV4/aKZhfAlyX9hWcQk3C6pclRXwwxAAkIBnVrHfqNImU6U\
    lGH03HtLKuUkv2GaxEfFNRLBeWMxnPF2iH0oDR1m068HzQqi6k2s4F5JIiHr2lpBKtVLnw8CyJA=";
const ED448_CERT: &str = "MIIBfjCB/6ADAgECAhQCuXKmhTC++LCJuIYhzfdtgfBZNTAFBgMrZXEwFDESMBAGA1UEAwwJbG9j\
    YWxob3N0MCAXDTI2MTIyNDExNTMzM1oYDzIxMjYxMTMwMTE1MzMzWjAUMRIwEAYDVQQDDAlsb2Nh\
    bGhvc3QwQzAFBgMrZXEDOgAg/SRfXNafirljzTeb3lJfGQAwDmx6dUxiKrUjza/ma8WYdw9sDqj/\
    A+UXqKiRVLxAMrTEWm/tn4CjSDBGMB0GA1UdDgQWBBTI7D1bRbYkkNOxXwWLQzia9CAk/zAPBgNV\
    HRMBAf8EBTADAQH/MBQGA1UdEQQNMAuCCWxvY2FsaG9zdDAFBgMrZXEDcwCNzM5FhWxCberioXya\
    PTdfFbQRtQJojVsMixddDGmcC1jkDyXzJJfB9+0JEc8VEDVOCRHC/4B304Bn+j2xBb0xbQvLE/+J\
    6s6ZMpOt5S1OqOnxz47uitqiPo73ne4omlfGk2NXsKss9wj7QZ2xnesDHQA=";
/// The private key of [`P521_CERT`].
const P521_KEY: &str = "012c47d2764a3b7b784be4b957d1ba61e3b52778cd7a3554ded4ce5930a92388af0a1f271958\
    4eb3b0f71113a106bf5e5a604d91d7ff3e0e83d00edef766bbf43308";

/// A server's key that signs with `scheme` whatever its certificate says.
#[derive(Debug)]
struct Signs {
    scheme: SignatureScheme,
    key: Vec<u8>,
}

impl SigningKey for Signs {
    fn choose_scheme(&self, offered: &[SignatureScheme]) -> Option<Box<dyn rustls::sign::Signer>> {
        offered.contains(&self.scheme).then(|| {
            Box::new(Signs {
                scheme: self.scheme,
                key: self.key.clone(),
            }) as _
        })
    }

    fn algorithm(&self) -> rustls::SignatureAlgorithm {
        rustls::SignatureAlgorithm::ECDSA
    }
}

impl rustls::sign::Signer for Signs {
    fn sign(&self, message: &[u8]) -> Result<Vec<u8>, Error> {
        use p521::ecdsa::{Signature, SigningKey, signature::Signer};
        let key = SigningKey::from_slice(&self.key).unwrap();
        let signature: Signature = key.sign(message);
        Ok(signature.to_der().as_bytes().to_vec())
    }

    fn scheme(&self) -> SignatureScheme {
        self.scheme
    }
}

#[derive(Debug)]
struct Serves(Arc<rustls::sign::CertifiedKey>);

impl rustls::server::ResolvesServerCert for Serves {
    fn resolve(&self, _: rustls::server::ClientHello) -> Option<Arc<rustls::sign::CertifiedKey>> {
        Some(self.0.clone())
    }
}

#[test]
fn a_peer_must_hold_the_p521_or_ed448_key_of_its_certificate() {
    let der = |text: &str| -> CertificateDer<'static> {
        let pem = format!("-----BEGIN CERTIFICATE-----\n{text}\n-----END CERTIFICATE-----\n");
        CertificateDer::from_pem_slice(pem.as_bytes()).unwrap()
    };
    let hex = |at: usize| u8::from_str_radix(&P521_KEY[at..at + 2], 16).unwrap();
    let own: Vec<u8> = (0..P521_KEY.len()).step_by(2).map(hex).collect();
    let mut stolen = own.clone();
    stolen[65] ^= 1;
    let p521 = SignatureScheme::ECDSA_NISTP521_SHA512;
    for (cert, scheme, key, accepted) in [
        (P521_CERT, p521, &own, true),
        (P521_CERT, p521, &stolen, false),
        (ED448_CERT, p521, &own, false),
        (ED448_CERT, SignatureScheme::ED25519, &own, false),
        (ED448_CERT, SignatureScheme::ED448, &own, false),
    ] {
        for (reject_unauthorized, versions) in [
            (true, &[&TLS13][..]),
            (true, &[&TLS12]),
            (false, &[&TLS13]),
            (false, &[&TLS12]),
        ] {
            let key = Arc::new(Signs {
                scheme,
                key: key.clone(),
            });
            let served = rustls::sign::CertifiedKey::new(vec![der(cert)], key);
            let mut config = rustls::ServerConfig::builder_with_provider(default_provider().into())
                .with_protocol_versions(versions)
                .unwrap()
                .with_no_client_auth()
                .with_cert_resolver(Arc::new(Serves(served.into())));
            config.alpn_protocols = vec![b"http/1.1".to_vec()];
            let options = turnloop_tls::ClientOptions {
                ca: Some(vec![der(cert)]),
                ..options(false, false, reject_unauthorized)
            };
            let config_of_client = client_config(options, now()).unwrap();
            let server = TlsSession::server(Arc::new(config)).unwrap();
            let (failure, alpn) = handshake(&config_of_client, "localhost", server);
            assert_eq!(
                failure.is_none() && alpn.is_some(),
                accepted,
                "{scheme:?} {versions:?}, rejects {reject_unauthorized}: {failure:?}"
            );
        }
    }
}
