use super::*;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

// Public test certificates only: the CA leaf was signed by a distinct issuer.
const ISSUER: &[u8] = include_bytes!("test_data/issuer.der");
const ISSUED_LEAF: &[u8] = include_bytes!("test_data/ca-issued-leaf.der");

fn self_signed_leaf() -> Vec<u8> {
    let mut pem = std::io::Cursor::new(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem"
    )));
    let cert = rustls_pemfile::certs(&mut pem).next().unwrap().unwrap();
    cert.as_ref().to_vec()
}

fn verifier(
    root: &[u8],
    configured: Vec<Vec<u8>>,
    custom_identity: bool,
) -> NodeConfiguredCaVerifier {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(root.to_vec())).unwrap();
    NodeConfiguredCaVerifier {
        roots: Arc::new(roots),
        configured,
        custom_identity,
    }
}

fn verify(
    verifier: &NodeConfiguredCaVerifier,
    leaf: &[u8],
    host: &str,
) -> Result<ServerCertVerified, rustls::Error> {
    verifier.verify_server_cert(
        &CertificateDer::from(leaf),
        &[],
        &ServerName::try_from(host.to_string()).unwrap(),
        &[],
        UnixTime::now(),
    )
}

#[test]
fn untrusted_self_signed_leaf_keeps_rejection_and_cause() {
    let _serial = crate::test_serial();
    let leaf = self_signed_leaf();
    for custom_identity in [false, true] {
        let error = verify(
            &verifier(ISSUER, Vec::new(), custom_identity),
            &leaf,
            "localhost",
        )
        .unwrap_err();
        assert_eq!(
            crate::turnloop_tls::node_code(&error),
            "DEPTH_ZERO_SELF_SIGNED_CERT"
        );
        assert!(
            crate::turnloop_tls::node_message(&error).starts_with("DEPTH_ZERO_SELF_SIGNED_CERT:")
        );
    }
}

#[test]
fn issued_ca_and_invalid_self_signature_are_not_self_signed() {
    let _serial = crate::test_serial();
    let mut altered = self_signed_leaf();
    *altered.last_mut().unwrap() ^= 1;
    for leaf in [ISSUED_LEAF, altered.as_slice()] {
        for custom_identity in [false, true] {
            let error = verify(
                &verifier(ISSUER, Vec::new(), custom_identity),
                leaf,
                "localhost",
            )
            .unwrap_err();
            assert_ne!(
                crate::turnloop_tls::node_code(&error),
                "DEPTH_ZERO_SELF_SIGNED_CERT"
            );
        }
    }
}

#[test]
fn configured_ca_and_hostname_validation_remain_unchanged() {
    let _serial = crate::test_serial();
    let leaf = self_signed_leaf();
    for custom_identity in [false, true] {
        let trusted = verifier(&leaf, vec![leaf.clone()], custom_identity);
        assert!(verify(&trusted, &leaf, "localhost").is_ok());
    }
    let trusted = verifier(&leaf, vec![leaf.clone()], false);
    let error = verify(&trusted, &leaf, "wrong.example").unwrap_err();
    assert_eq!(
        crate::turnloop_tls::node_code(&error),
        "ERR_TLS_CERT_ALTNAME_INVALID"
    );
}

fn handshake(config: Arc<rustls::ClientConfig>, leaf: &[u8], host: &str) -> (bool, Option<String>) {
    let mut key = std::io::Cursor::new(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/localhost-key.pem"
    )));
    let server = rustls::ServerConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(leaf.to_vec())],
        rustls_pemfile::private_key(&mut key).unwrap().unwrap(),
    )
    .unwrap();
    run_handshake(config, server, host)
}

fn run_handshake(
    config: Arc<rustls::ClientConfig>,
    server: rustls::ServerConfig,
    host: &str,
) -> (bool, Option<String>) {
    let mut server = crate::turnloop_tls::TlsSession::server(Arc::new(server)).unwrap();
    let mut client = crate::turnloop_tls::TlsSession::client(
        config,
        ServerName::try_from(host.to_string()).unwrap(),
    )
    .unwrap();
    let mut completed = false;
    for _ in 0..64 {
        completed |= client.pump().handshake_done;
        server.receive(&client.take_output());
        server.pump();
        client.receive(&server.take_output());
        completed |= client.pump().handshake_done;
        if let Some(error) = client.failure() {
            return (completed, Some(error.to_string()));
        }
        if !client.is_handshaking() && !server.is_handshaking() {
            return (completed, None);
        }
    }
    panic!("the session handshake did not settle");
}

fn factory(root: &[u8], data: Option<&TlsClientConfigData>) -> Arc<rustls::ClientConfig> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut roots = rustls::RootCertStore::empty();
    if !root.is_empty() {
        roots.add(CertificateDer::from(root.to_vec())).unwrap();
    }
    finish_verified_client_config(Arc::new(roots), data).unwrap()
}

#[test]
fn default_factory_session_rejects_with_self_signed_cause() {
    let _serial = crate::test_serial();
    let leaf = self_signed_leaf();
    let (completed, failure) = handshake(factory(ISSUER, None), &leaf, "localhost");
    assert!(!completed);
    assert!(failure.unwrap().starts_with("DEPTH_ZERO_SELF_SIGNED_CERT:"));
}

#[test]
fn factory_session_rejection_and_trust_controls() {
    let _serial = crate::test_serial();
    let mut altered = self_signed_leaf();
    *altered.last_mut().unwrap() ^= 1;
    for leaf in [ISSUED_LEAF, altered.as_slice()] {
        let (completed, failure) = handshake(factory(ISSUER, None), leaf, "localhost");
        assert!(!completed);
        assert!(!failure.unwrap().starts_with("DEPTH_ZERO_SELF_SIGNED_CERT:"));
    }
    let leaf = self_signed_leaf();
    let pem = Vec::from(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem"
        ))
        .as_slice(),
    );
    let trusted = TlsClientConfigData {
        ca: Some(vec![pem]),
        version_mask: 0b11,
        ..TlsClientConfigData::default()
    };
    assert_eq!(
        handshake(factory(&leaf, Some(&trusted)), &leaf, "localhost"),
        (true, None)
    );
    let (completed, failure) = handshake(factory(&leaf, Some(&trusted)), &leaf, "wrong.example");
    assert!(!completed);
    assert!(failure
        .unwrap()
        .starts_with("ERR_TLS_CERT_ALTNAME_INVALID:"));
    let empty = TlsClientConfigData {
        ca: Some(Vec::new()),
        version_mask: 0b11,
        ..TlsClientConfigData::default()
    };
    let (completed, failure) = handshake(factory(&[], Some(&empty)), &leaf, "localhost");
    assert!(!completed && failure.is_some());
    assert_eq!(
        handshake(
            build_client_config(false, None).unwrap(),
            &leaf,
            "localhost"
        ),
        (true, None)
    );
}

// Node 26.12.1's `err.code` and `err.message` for the same failures.
#[test]
fn certificate_failures_carry_node_text() {
    let _serial = crate::test_serial();
    let leaf = self_signed_leaf();
    let node = |failure: Option<String>| {
        let failure = failure.unwrap();
        let (code, text) = crate::turnloop_tls::node_failure(&failure);
        (code.to_string(), text)
    };
    let (_, failure) = handshake(factory(ISSUER, None), &leaf, "localhost");
    assert_eq!(
        node(failure),
        (
            "DEPTH_ZERO_SELF_SIGNED_CERT".to_string(),
            "self-signed certificate".to_string()
        )
    );
    let pem = Vec::from(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem"
        ))
        .as_slice(),
    );
    let trusted = TlsClientConfigData {
        ca: Some(vec![pem]),
        version_mask: 0b11,
        ..TlsClientConfigData::default()
    };
    for (host, reason) in [
        (
            "example.com",
            "Host: example.com. is not in the cert's altnames: DNS:localhost, IP Address:127.0.0.1",
        ),
        (
            "10.0.0.9",
            "IP: 10.0.0.9 is not in the cert's list: 127.0.0.1",
        ),
    ] {
        let (_, failure) = handshake(factory(&leaf, Some(&trusted)), &leaf, host);
        assert_eq!(
            node(failure),
            (
                "ERR_TLS_CERT_ALTNAME_INVALID".to_string(),
                format!("Hostname/IP does not match certificate's altnames: {reason}")
            )
        );
    }
}

fn fixture_chain(names: &[&str]) -> Vec<Vec<u8>> {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/"
    );
    names
        .iter()
        .flat_map(|name| {
            let pem = std::fs::read(format!("{dir}{name}")).unwrap();
            rustls_pemfile::certs(&mut pem.as_slice())
                .map(|cert| cert.unwrap().as_ref().to_vec())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn roots_of(names: &[&str]) -> rustls::RootCertStore {
    let mut roots = rustls::RootCertStore::empty();
    for der in fixture_chain(names) {
        roots.add(CertificateDer::from(der)).unwrap();
    }
    roots
}

fn verdict(
    trusted: &[&str],
    chain: &[Vec<u8>],
    host: &str,
    custom_identity: bool,
) -> Result<(), &'static str> {
    let verifier = NodeConfiguredCaVerifier {
        roots: Arc::new(roots_of(trusted)),
        configured: fixture_chain(trusted),
        custom_identity,
    };
    permissive::verdict(
        Some(&verifier),
        chain,
        &ServerName::try_from(host.to_string()).unwrap(),
        UnixTime::now(),
    )
}

// Node 26.12.1's `authorizationError` for the same chains (the parity case
// handshake/authorization-error-causes.ts compares the socket end to end).
#[test]
fn permissive_verdict_names_openssl_cause() {
    let _serial = crate::test_serial();
    let ca = "cause-ca.pem";
    let leaf = "cause-leaf.pem";
    let self_signed = "cause-self-signed-leaf.pem";
    let by_intermediate = "cause-leaf-by-intermediate.pem";
    let intermediate = "cause-intermediate.pem";
    let unrelated = "localhost-cert.pem";
    let depth_zero = Err("DEPTH_ZERO_SELF_SIGNED_CERT");
    let leaf_only = Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE");
    let in_chain = Err("SELF_SIGNED_CERT_IN_CHAIN");
    let no_root = Err("UNABLE_TO_GET_ISSUER_CERT_LOCALLY");
    for (trusted, chain, expected) in [
        (&[][..], &[unrelated][..], depth_zero),
        (&[], &[self_signed], depth_zero),
        (&[], &[self_signed, ca], depth_zero),
        (&[], &[leaf], leaf_only),
        (&[], &[leaf, unrelated], leaf_only),
        (&[], &[leaf, ca], in_chain),
        (&[], &[leaf, ca, unrelated], in_chain),
        (&[], &[by_intermediate, intermediate], no_root),
        (&[], &[by_intermediate, intermediate, ca], in_chain),
        (&[], &[by_intermediate, ca, intermediate], in_chain),
        (&[ca], &["cause-leaf-expired.pem"], Err("CERT_HAS_EXPIRED")),
        (&[ca], &[leaf], Ok(())),
        (&[ca], &[by_intermediate, intermediate], Ok(())),
        // The leaf itself is listed in `ca`.
        (&[unrelated], &[unrelated], Ok(())),
        (&[self_signed], &[self_signed], Ok(())),
        (&[leaf], &[leaf], leaf_only),
        (
            &["cause-leaf-expired.pem"],
            &["cause-leaf-expired.pem"],
            Err("CERT_HAS_EXPIRED"),
        ),
        (&[], &[], leaf_only),
    ] {
        assert_eq!(
            verdict(trusted, &fixture_chain(chain), "localhost", false),
            expected,
            "{chain:?} trusting {trusted:?}"
        );
    }
    for (trusted, chain, custom_identity, expected) in [
        (ca, leaf, false, Err("ERR_TLS_CERT_ALTNAME_INVALID")),
        (
            unrelated,
            unrelated,
            false,
            Err("ERR_TLS_CERT_ALTNAME_INVALID"),
        ),
        // A `checkServerIdentity` callback owns the name, never the chain.
        (ca, leaf, true, Ok(())),
        (unrelated, leaf, true, leaf_only),
        // A chain failure wins over a name failure.
        (unrelated, leaf, false, leaf_only),
    ] {
        assert_eq!(
            verdict(
                &[trusted],
                &fixture_chain(&[chain]),
                "example.com",
                custom_identity
            ),
            expected,
            "{chain} trusting {trusted}, callback {custom_identity}"
        );
    }
    assert_eq!(
        permissive::verdict(
            None,
            &fixture_chain(&[leaf]),
            &ServerName::try_from("localhost").unwrap(),
            UnixTime::now(),
        ),
        leaf_only,
        "no usable root"
    );
}

// The certificates of `cause-certs.sh` that share an issuer name: only the
// leaf's authority key identifier says that twin B issued it. Node 26.12.1
// gives the same causes.
#[test]
fn the_issuer_is_chosen_by_key_identifier_not_by_name_alone() {
    let _serial = crate::test_serial();
    let (ca, leaf) = ("cause-ca.pem", "cause-leaf-by-twin-b.pem");
    let (a, b) = ("cause-twin-a.pem", "cause-twin-b.pem");
    for (chain, expected) in [
        (&[leaf, a, b, ca][..], "SELF_SIGNED_CERT_IN_CHAIN"),
        (&[leaf, b, a, ca], "SELF_SIGNED_CERT_IN_CHAIN"),
        (&[leaf, a, b], "UNABLE_TO_GET_ISSUER_CERT_LOCALLY"),
        (&[leaf, b, a], "UNABLE_TO_GET_ISSUER_CERT_LOCALLY"),
        (&[leaf, a, ca], "UNABLE_TO_VERIFY_LEAF_SIGNATURE"),
    ] {
        assert_eq!(
            verdict(&[], &fixture_chain(chain), "localhost", false),
            Err(expected),
            "{chain:?}"
        );
    }
    for chain in [[leaf, a, b], [leaf, b, a]] {
        assert_eq!(
            verdict(&[ca], &fixture_chain(&chain), "localhost", false),
            Ok(()),
            "{chain:?}"
        );
    }
}

#[test]
fn a_cause_other_than_the_issuer_is_named_as_such() {
    let _serial = crate::test_serial();
    let (ca, leaf) = ("cause-ca.pem", "cause-leaf.pem");
    let judge = |trusted: &[&str], chain: &[Vec<u8>], host| verdict(trusted, chain, host, false);
    let client_only = fixture_chain(&["cause-leaf-client-only.pem"]);
    assert_eq!(
        judge(&[ca], &client_only, "localhost"),
        Err("INVALID_PURPOSE")
    );
    // The chain is judged before the name.
    assert_eq!(
        judge(&[ca], &client_only, "example.com"),
        Err("INVALID_PURPOSE")
    );

    let mut forged = fixture_chain(&[leaf]);
    *forged[0].last_mut().unwrap() ^= 1;
    assert_eq!(
        judge(&[ca], &forged, "localhost"),
        Err("CERT_SIGNATURE_FAILURE")
    );
    // Nor does an untrusted issuer hide it, once the peer presents one.
    forged.extend(fixture_chain(&[ca]));
    assert_eq!(
        judge(&[], &forged, "localhost"),
        Err("CERT_SIGNATURE_FAILURE")
    );

    use rustls::CertificateError as Cause;
    let other = |text: &'static str| {
        #[derive(Debug)]
        struct Text(&'static str);
        impl std::fmt::Display for Text {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.0)
            }
        }
        impl std::error::Error for Text {}
        Cause::Other(rustls::OtherError(Arc::new(Text(text))))
    };
    for (cause, expected) in [
        (Cause::UnknownIssuer, None),
        (other("CaUsedAsEndEntity"), None),
        (other("EndEntityUsedAsCa"), Some("INVALID_PURPOSE")),
        (
            other("PathLenConstraintViolated"),
            Some("PATH_LENGTH_EXCEEDED"),
        ),
        (other("NameConstraintViolation"), Some("UNSPECIFIED")),
        (other("UnsupportedCriticalExtension"), Some("UNSPECIFIED")),
    ] {
        let error = rustls::Error::InvalidCertificate(cause);
        assert_eq!(
            certificate_cause::chain_cause_code(&error),
            expected,
            "{error:?}"
        );
    }
}

// Node builds its root store once per process, whatever the first connection
// asked for.
#[test]
fn permissive_and_strict_connections_share_the_system_roots() {
    let _serial = crate::test_serial();
    let _permissive = TlsClientConfigData::default().with_audit();
    let strict = client_root_store(None);
    assert!(!strict.is_empty(), "this host has system roots");
    let permissive = client_root_store(Some(&TlsClientConfigData::default()));
    assert!(Arc::ptr_eq(&strict, &permissive));
}

/// Presents `leaf` but signs the handshake with an unrelated key.
#[derive(Debug)]
struct ReplayedCertificate(Arc<rustls::sign::CertifiedKey>);

impl rustls::server::ResolvesServerCert for ReplayedCertificate {
    fn resolve(
        &self,
        _hello: rustls::server::ClientHello<'_>,
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        Some(self.0.clone())
    }
}

// Node also ends this handshake with `rejectUnauthorized: false`: OpenSSL
// checks the signature whatever the verify mode.
#[test]
fn a_permissive_client_refuses_a_peer_without_the_leaf_key() {
    let _serial = crate::test_serial();
    let provider = rustls::crypto::ring::default_provider();
    let own = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/localhost-key.pem"
    ));
    let own = rustls_pemfile::private_key(&mut own.as_slice())
        .unwrap()
        .unwrap();
    let other = rustls::pki_types::PrivateKeyDer::Pkcs8(
        include_bytes!("test_data/unrelated-rsa-key.der")
            .as_slice()
            .into(),
    );
    for (key, version, proven) in [
        (own.clone_key(), &rustls::version::TLS12, true),
        (own, &rustls::version::TLS13, true),
        (other.clone_key(), &rustls::version::TLS12, false),
        (other, &rustls::version::TLS13, false),
    ] {
        let signing = provider.key_provider.load_private_key(key).unwrap();
        let chain = fixture_chain(&["cause-leaf.pem"])
            .into_iter()
            .map(CertificateDer::from)
            .collect();
        let server = rustls::ServerConfig::builder_with_provider(provider.clone().into())
            .with_protocol_versions(&[version])
            .unwrap()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(ReplayedCertificate(Arc::new(
                rustls::sign::CertifiedKey::new(chain, signing),
            ))));
        let (completed, failure) = run_handshake(
            build_client_config(false, None).unwrap(),
            server,
            "localhost",
        );
        assert_eq!(
            (completed, failure.is_none()),
            (proven, proven),
            "{failure:?}"
        );
    }
}

#[test]
fn a_leaf_key_this_build_cannot_check_is_never_authorized() {
    let _serial = crate::test_serial();
    let p521 = include_bytes!("test_data/p521-self-signed.der").to_vec();
    #[derive(Debug)]
    struct Trusting;
    impl ServerCertVerifier for Trusting {
        fn verify_server_cert(
            &self,
            _: &CertificateDer<'_>,
            _: &[CertificateDer<'_>],
            _: &ServerName<'_>,
            _: &[u8],
            _: UnixTime,
        ) -> Result<ServerCertVerified, rustls::Error> {
            Ok(ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &rustls::DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            unreachable!()
        }
        fn verify_tls13_signature(
            &self,
            _: &[u8],
            _: &CertificateDer<'_>,
            _: &rustls::DigitallySignedStruct,
        ) -> Result<HandshakeSignatureValid, rustls::Error> {
            unreachable!()
        }
        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            Vec::new()
        }
    }
    let name = ServerName::try_from("localhost").unwrap();
    let judge =
        |leaf: Vec<u8>| permissive::verdict(Some(&Trusting), &[leaf], &name, UnixTime::now());
    assert_eq!(judge(p521), Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE"));
    assert_eq!(judge(self_signed_leaf()), Ok(()));
}
