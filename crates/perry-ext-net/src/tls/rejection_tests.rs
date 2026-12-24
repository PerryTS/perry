use super::*;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified};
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

fn root_store(der: &[u8]) -> Arc<rustls::RootCertStore> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(der.to_vec())).unwrap();
    Arc::new(roots)
}

fn fixture(name: &str) -> Vec<u8> {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/"
    );
    std::fs::read(format!("{dir}{name}")).unwrap()
}

fn verify(
    verifier: &NodeVerifier,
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
            &NodeVerifier::new(root_store(ISSUER), &[], custom_identity),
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

// Like Node, which does not check the signature a root puts on itself.
#[test]
fn self_signed_is_told_by_the_names_alone() {
    let _serial = crate::test_serial();
    let mut altered = self_signed_leaf();
    *altered.last_mut().unwrap() ^= 1;
    for custom_identity in [false, true] {
        let untrusted = NodeVerifier::new(root_store(&self_signed_leaf()), &[], custom_identity);
        for (leaf, code) in [
            (ISSUED_LEAF, "UNABLE_TO_VERIFY_LEAF_SIGNATURE"),
            (altered.as_slice(), "DEPTH_ZERO_SELF_SIGNED_CERT"),
        ] {
            let error = verify(&untrusted, leaf, "localhost").unwrap_err();
            assert_eq!(crate::turnloop_tls::node_code(&error), code);
        }
        let trusted = NodeVerifier::new(root_store(ISSUER), &[], custom_identity);
        assert!(verify(&trusted, ISSUED_LEAF, "localhost").is_ok());
    }
}

#[test]
fn configured_ca_and_hostname_validation_remain_unchanged() {
    let _serial = crate::test_serial();
    let leaf = self_signed_leaf();
    for custom_identity in [false, true] {
        let trusted = trusting(&["localhost-cert.pem"], custom_identity);
        assert!(verify(&trusted, &leaf, "localhost").is_ok());
    }
    let trusted = trusting(&["localhost-cert.pem"], false);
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
    let mut server = crate::turnloop_tls::TlsSession::server_over(Arc::new(server)).unwrap();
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

fn trusting_issuer() -> Arc<rustls::ClientConfig> {
    let verifier = NodeVerifier::new(root_store(ISSUER), &[], false);
    client_config_with(Arc::new(verifier), None).unwrap()
}

#[test]
fn default_factory_session_rejects_with_self_signed_cause() {
    let _serial = crate::test_serial();
    let leaf = self_signed_leaf();
    let (completed, failure) = handshake(trusting_issuer(), &leaf, "localhost");
    assert!(!completed);
    assert!(failure.unwrap().starts_with("DEPTH_ZERO_SELF_SIGNED_CERT:"));
}

#[test]
fn factory_session_rejection_and_trust_controls() {
    let _serial = crate::test_serial();
    assert_eq!(
        handshake(trusting_issuer(), ISSUED_LEAF, "localhost"),
        (true, None)
    );
    let leaf = self_signed_leaf();
    let pem = Vec::from(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem"
        ))
        .as_slice(),
    );
    let trusted = TlsClientConfigData {
        context: ClientContext {
            ca: Some(vec![pem]),
            ..ClientContext::default()
        },
        ..TlsClientConfigData::default()
    };
    assert_eq!(
        handshake(
            build_client_config(true, Some(&trusted)).unwrap(),
            &leaf,
            "localhost"
        ),
        (true, None)
    );
    let (completed, failure) = handshake(
        build_client_config(true, Some(&trusted)).unwrap(),
        &leaf,
        "wrong.example",
    );
    assert!(!completed);
    assert!(failure
        .unwrap()
        .starts_with("ERR_TLS_CERT_ALTNAME_INVALID:"));
    let empty = TlsClientConfigData {
        context: ClientContext {
            ca: Some(Vec::new()),
            ..ClientContext::default()
        },
        ..TlsClientConfigData::default()
    };
    let (completed, failure) = handshake(
        build_client_config(true, Some(&empty)).unwrap(),
        &leaf,
        "localhost",
    );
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
    let (_, failure) = handshake(trusting_issuer(), &leaf, "localhost");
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
        context: ClientContext {
            ca: Some(vec![pem]),
            ..ClientContext::default()
        },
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
        let (_, failure) = handshake(
            build_client_config(true, Some(&trusted)).unwrap(),
            &leaf,
            host,
        );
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
    names
        .iter()
        .flat_map(|name| {
            let pem = fixture(name);
            rustls_pemfile::certs(&mut pem.as_slice())
                .map(|cert| cert.unwrap().as_ref().to_vec())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn trusting(names: &[&str], custom_identity: bool) -> NodeVerifier {
    let ca: Vec<_> = names.iter().map(|name| fixture(name)).collect();
    NodeVerifier::new(rustls::RootCertStore::empty().into(), &ca, custom_identity)
}

fn verdict(
    trusted: &[&str],
    chain: &[Vec<u8>],
    host: &str,
    custom_identity: bool,
) -> Result<(), &'static str> {
    let verifier = trusting(trusted, custom_identity);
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
}

// Built-in roots are kept without their certificate, and give the same causes
// as a `ca` list. The parity case handshake/certificate-trust-rules.ts compares
// the latter with Node.
#[test]
fn built_in_roots_follow_the_same_rules() {
    let _serial = crate::test_serial();
    let root = |name| root_store(&fixture_chain(&[name])[0]);
    let judge = |root: Arc<rustls::RootCertStore>, chain: &[&str]| {
        let verifier = NodeVerifier::new(root, &[], false);
        let name = ServerName::try_from("localhost").unwrap();
        permissive::verdict(
            Some(&verifier),
            &fixture_chain(chain),
            &name,
            UnixTime::now(),
        )
    };
    let leaf = "trust-leaf-by-intermediate.pem";
    for (chain, expected) in [
        (&["trust-leaf-ca.pem"][..], Ok(())),
        (&["trust-leaf-v1.pem"], Ok(())),
        (&["trust-leaf-cn-only.pem"], Ok(())),
        (&["trust-leaf-ca-only-signs.pem"], Err("INVALID_PURPOSE")),
        (&[leaf, "trust-intermediate.pem"], Ok(())),
        (
            &[leaf, "trust-intermediate-no-sign.pem"],
            Err("UNSPECIFIED"),
        ),
        (
            &[leaf, "trust-intermediate-expired.pem"],
            Err("CERT_HAS_EXPIRED"),
        ),
    ] {
        assert_eq!(judge(root("trust-ca.pem"), chain), expected, "{chain:?}");
    }
    let unrelated = judge(root("localhost-cert.pem"), &["trust-leaf-ca.pem"]);
    assert_eq!(unrelated, Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE"));

    // webpki never sees a CA leaf's chain, so a root whose name constraints
    // only webpki can apply must not vouch for one.
    let mut constrained = (*root("trust-ca.pem")).clone();
    constrained.roots[0].name_constraints = Some(vec![0xa0, 0].into());
    assert!(judge(constrained.into(), &["trust-leaf-ca.pem"]).is_err());
}

#[test]
fn a_forged_leaf_that_webpki_does_not_judge_is_refused() {
    let _serial = crate::test_serial();
    for name in ["trust-leaf-ca.pem", "trust-leaf-v1.pem"] {
        let mut chain = fixture_chain(&[name]);
        *chain[0].last_mut().unwrap() ^= 1;
        assert_eq!(
            verdict(&["trust-ca.pem"], &chain, "localhost", false),
            Err("CERT_SIGNATURE_FAILURE"),
            "{name}"
        );
        let chain = fixture_chain(&[name]);
        assert_eq!(
            verdict(&["trust-ca.pem"], &chain, "example.com", false),
            Err("ERR_TLS_CERT_ALTNAME_INVALID"),
            "{name}"
        );
    }
    let unreadable = ["trust-leaf-unreadable-usage.pem"];
    assert_eq!(
        verdict(&unreadable, &fixture_chain(&unreadable), "localhost", false),
        Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE")
    );
}

/// A copy of the self-signed leaf whose dates are GeneralizedTime, which RFC
/// 5280 leaves for 2050 on, signed again with its key.
fn leaf_with_generalized_dates() -> Vec<u8> {
    fn wrap(tag: u8, contents: &[u8]) -> Vec<u8> {
        let length = u16::try_from(contents.len()).unwrap().to_be_bytes();
        let header = match length {
            [0, short @ ..0x80] => vec![tag, short],
            [0, long] => vec![tag, 0x81, long],
            [high, low] => vec![tag, 0x82, high, low],
        };
        [&header[..], contents].concat()
    }
    /// The first element of `der`, whole, and what follows it.
    fn split(der: &[u8]) -> (&[u8], &[u8]) {
        let (header, length) = match der[1] {
            0x82 => (4, usize::from(der[2]) << 8 | usize::from(der[3])),
            0x81 => (3, usize::from(der[2])),
            short => (2, usize::from(short)),
        };
        der.split_at(header + length)
    }
    let leaf = self_signed_leaf();
    let (tbs, rest) = split(&leaf[4..]);
    let (algorithm, _) = split(rest);
    let mut fields = Vec::new();
    let mut left = &tbs[4..];
    while !left.is_empty() {
        let (field, after) = split(left);
        fields.push(field.to_vec());
        left = after;
    }
    // version, serial, algorithm, issuer, validity
    let (not_before, not_after) = split(&fields[4][2..]);
    let dates = [not_before, not_after].map(|date| {
        assert_eq!(date[0], 0x17, "the leaf has UTCTime dates");
        [&[0x18, 15][..], b"20", &date[2..]].concat()
    });
    fields[4] = wrap(0x30, &dates.concat());
    let tbs = wrap(0x30, &fields.concat());

    let key = fixture("localhost-key.pem");
    let key = rustls_pemfile::private_key(&mut key.as_slice())
        .unwrap()
        .unwrap();
    let signature = rustls::crypto::ring::sign::any_supported_type(&key)
        .unwrap()
        .choose_scheme(&[rustls::SignatureScheme::RSA_PKCS1_SHA256])
        .unwrap()
        .sign(&tbs)
        .unwrap();
    let signature = wrap(0x03, &[&[0][..], &signature].concat());
    wrap(0x30, &[&tbs[..], algorithm, &signature].concat())
}

// A signature covers the bytes of the certificate, not a tidied copy of them.
#[test]
fn signatures_are_checked_over_the_original_encoding() {
    let _serial = crate::test_serial();
    let verifier = NodeVerifier::new(root_store(&self_signed_leaf()), &[], false);
    let name = ServerName::try_from("localhost").unwrap();
    let judge = |leaf| permissive::verdict(Some(&verifier), &[leaf], &name, UnixTime::now());
    assert_eq!(judge(leaf_with_generalized_dates()), Ok(()));
    let mut forged = leaf_with_generalized_dates();
    *forged.last_mut().unwrap() ^= 1;
    assert!(judge(forged).is_err());
}

#[test]
fn serial_numbers_may_be_longer_than_rfc_5280_allows() {
    let _serial = crate::test_serial();
    let ca = ["trust-ca-long-serial.pem"];
    let leaf = ["trust-leaf-long-serial.pem"];
    let judge = |ca: &[&str], leaf| verdict(ca, &fixture_chain(leaf), "localhost", false);
    assert_eq!(judge(&ca, &leaf), Ok(()));
    assert_eq!(judge(&[], &leaf), Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE"));
}

// webpki passes over what it cannot read. The intermediate alone in `ca` is
// what it would accept here and OpenSSL would not.
#[test]
fn an_unreadable_certificate_does_not_leave_the_verdict_to_webpki() {
    let _serial = crate::test_serial();
    let (leaf, intermediate) = ("trust-leaf-by-intermediate.pem", "trust-intermediate.pem");
    let sent = fixture_chain(&[leaf, intermediate]);
    let judge = |chain: &[Vec<u8>], ca: &str| verdict(&[ca], chain, "localhost", false);
    assert_eq!(judge(&sent, "trust-ca.pem"), Ok(()));
    assert_eq!(judge(&sent, intermediate), Err("UNABLE_TO_GET_ISSUER_CERT"));
    let trailing_byte = [&sent[1][..], &[0]].concat();
    for extra in [b"text".to_vec(), vec![0x30, 3, 2, 1, 1], trailing_byte] {
        let mut chain = sent.clone();
        chain.push(extra);
        for ca in ["trust-ca.pem", intermediate] {
            assert!(judge(&chain, ca).is_err(), "{ca}");
        }
    }

    // In `ca`, a certificate whose dates webpki does not look at.
    let undated = "trust-ca-unreadable-dates.pem";
    assert_eq!(root_store(&fixture_chain(&[undated])[0]).len(), 1);
    assert!(judge(&sent, undated).is_err());
}

// Node builds its root store once per process, whatever the first connection
// asked for.
#[test]
fn permissive_and_strict_connections_share_the_system_roots() {
    let _serial = crate::test_serial();
    let _permissive = TlsClientConfigData::default().with_verifier();
    let strict = system_root_store();
    assert!(!strict.is_empty(), "this host has system roots");
    let permissive = system_root_store();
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
    let ed448 = include_bytes!("test_data/ed448-self-signed.der").to_vec();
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
    assert_eq!(judge(ed448), Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE"));
    assert_eq!(judge(p521), Ok(()));
    assert_eq!(judge(self_signed_leaf()), Ok(()));
}

fn der(name: &str) -> Vec<u8> {
    let pem = fixture(&format!("{name}.pem"));
    let certificate = rustls_pemfile::certs(&mut pem.as_slice()).next();
    certificate.unwrap().unwrap().as_ref().to_vec()
}

/// The certificates of `getPeerCertificate(true)`, from the server's own up.
fn reported(leaf: &str, sent: &[&str], ca: &[&str], authorized: bool) -> Vec<String> {
    use perry_runtime::tls::certificate::{certificate_chain_object, Trusted};
    super::lend_verifier();
    let list = |names: &[&str]| names.iter().flat_map(|name| der(name)).collect::<Vec<u8>>();
    let trusted = Trusted {
        certificates: &list(ca),
        default_roots: false,
        authorized,
    };
    let scope = perry_ffi::TransientRootScope::enter();
    let object = certificate_chain_object(&der(leaf), &list(sent), trusted);
    let mut at = scope.root_nanbox(object);
    let mut names = Vec::new();
    loop {
        let raw = unsafe { perry_ffi::runtime_get(at.get(), b"raw") };
        let raw = perry_ffi::bytes::no_gc(|scope| {
            perry_ffi::bytes::borrow(JsValue::from_bits(raw.to_bits()), scope).map(<[u8]>::to_vec)
        });
        let raw = raw.unwrap();
        let known = [
            "leaf-middle",
            "middle",
            "decoy",
            "by-entity",
            "entity",
            "pinned",
            "root",
            "leaf-renewed",
            "expired",
            "renewed",
        ];
        let name = known
            .iter()
            .find(|name| der(&format!("issuer-{name}")) == raw);
        names.push(name.unwrap().to_string());
        let issuer = unsafe { perry_ffi::runtime_get(at.get(), b"issuerCertificate") };
        let is_known = JsValue::from_bits(issuer.to_bits()).is_pointer();
        if !is_known || issuer.to_bits() == at.get().to_bits() {
            return names;
        }
        at = scope.root_nanbox(issuer);
    }
}

/// Node shows the first certificate with the issuer's name, so a server could
/// put a certificate the program pins into a chain it has no part in.
#[test]
fn an_issuer_is_reported_only_when_its_key_signed() {
    let _serial = crate::test_serial();
    let (decoy, middle) = ("issuer-decoy", "issuer-middle");
    let (pinned, root) = ("issuer-pinned", "issuer-root");
    let leaf = "issuer-leaf-middle";
    for authorized in [true, false] {
        let sent = |sent: &[&str], ca: &[&str]| reported(leaf, sent, ca, authorized).join(" ");
        let all = "leaf-middle middle root";
        assert_eq!(sent(&[decoy, pinned, middle], &[root]), all);
        assert_eq!(sent(&[decoy, pinned], &[middle, root]), all);
        assert_eq!(sent(&[decoy, pinned], &[]), "leaf-middle");
    }
    // The issuer's key signed, but the certificate it is in came from an end
    // entity of the pinned CA, which may issue nothing.
    let chain = ["issuer-by-entity", "issuer-entity", pinned];
    assert!(!reported(leaf, &chain, &[middle, root], true).contains(&"pinned".to_string()));
}

/// The verifier and the object choose among the roots of one name and key alike.
#[test]
fn an_expired_root_is_not_reported_when_its_renewal_is_trusted() {
    let _serial = crate::test_serial();
    let (leaf, expired, renewed) = ("issuer-leaf-renewed", "issuer-expired", "issuer-renewed");
    for roots in [[expired, renewed], [renewed, expired]] {
        assert_eq!(
            reported(leaf, &[], &roots, true),
            ["leaf-renewed", "renewed"]
        );
        let system = roots.map(|root| CertificateDer::from(der(root)));
        let found = openssl_chain::issuing_root(&der(leaf), &system, Some(true));
        assert_eq!(found, Some(der(renewed).as_slice()));
    }
    assert_eq!(
        reported(leaf, &[], &[expired], false),
        ["leaf-renewed", "expired"]
    );
}

/// The peer chooses how deep the elements of an extension are nested.
#[test]
fn a_deeply_nested_extension_makes_a_certificate_unusable() {
    fn header(tag: u8, length: usize) -> Vec<u8> {
        let bytes = length.to_be_bytes();
        let used = &bytes[bytes.iter().take_while(|byte| **byte == 0).count()..];
        match length {
            short @ ..0x80 => vec![tag, short as u8],
            _ => [&[tag, 0x80 | used.len() as u8], used].concat(),
        }
    }
    fn wrap(tag: u8, contents: &[u8]) -> Vec<u8> {
        [header(tag, contents.len()).as_slice(), contents].concat()
    }
    let certificate = |levels: usize| {
        let mut length = 0;
        let mut headers = Vec::new();
        for _ in 0..levels {
            headers.push(header(0x30, length));
            length += headers[headers.len() - 1].len();
        }
        headers.reverse();
        let nested = headers.concat();
        let other = [&[6, 1, 0x2a][..], &wrap(0xa0, &nested)].concat();
        let names = wrap(0x30, &wrap(0xa0, &other));
        let extension = [&[6, 3, 0x55, 0x1d, 0x11][..], &wrap(4, &names)].concat();
        let extensions = wrap(0xa3, &wrap(0x30, &wrap(0x30, &extension)));
        let algorithm = wrap(0x30, &[6, 1, 0x2a]);
        let time = wrap(0x17, b"260101000000Z");
        let fields = [
            wrap(0xa0, &[2, 1, 2]),
            vec![2, 1, 1],
            algorithm.clone(),
            wrap(0x30, &[]),
            wrap(0x30, &[time.clone(), time].concat()),
            wrap(0x30, &[]),
            wrap(0x30, &[algorithm.clone(), vec![3, 1, 0]].concat()),
            extensions,
        ];
        let signature = vec![3, 1, 0];
        wrap(
            0x30,
            &[wrap(0x30, &fields.concat()), algorithm, signature].concat(),
        )
    };
    let usable =
        |levels| !openssl_chain::sent_issuers(&[Vec::new(), certificate(levels)]).is_empty();
    assert!(usable(10));
    assert!(!usable(40));
    assert!(!usable(1_000_000));
}
