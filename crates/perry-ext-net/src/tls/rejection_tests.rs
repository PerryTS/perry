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
    let roots = Arc::new(roots);
    let inner = rustls::client::WebPkiServerVerifier::builder_with_provider(
        roots.clone(),
        Arc::new(rustls::crypto::ring::default_provider()),
    )
    .build()
    .unwrap();
    NodeConfiguredCaVerifier {
        inner,
        roots,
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
    finish_verified_client_config(roots, data).unwrap()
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

// Node 26.12.1's `authorizationError` for the same chains (the parity case
// handshake/authorization-error-causes.ts compares the socket end to end).
#[test]
fn unverified_chain_verdict_names_openssl_cause() {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(CertificateDer::from(
            fixture_chain(&["cause-ca.pem"]).remove(0),
        ))
        .unwrap();
    let untrusted = rustls::RootCertStore::empty();
    let now = UnixTime::now();
    let leaf = "cause-leaf.pem";
    let by_intermediate = ["cause-leaf-by-intermediate.pem", "cause-intermediate.pem"];
    for (store, names, expected) in [
        (
            &untrusted,
            &["localhost-cert.pem"][..],
            Err("DEPTH_ZERO_SELF_SIGNED_CERT"),
        ),
        (
            &untrusted,
            &["cause-self-signed-leaf.pem"],
            Err("DEPTH_ZERO_SELF_SIGNED_CERT"),
        ),
        (&untrusted, &[leaf], Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE")),
        (
            &untrusted,
            &[leaf, "cause-ca.pem"],
            Err("SELF_SIGNED_CERT_IN_CHAIN"),
        ),
        (
            &untrusted,
            &by_intermediate,
            Err("UNABLE_TO_GET_ISSUER_CERT_LOCALLY"),
        ),
        (&roots, &["cause-leaf-expired.pem"], Err("CERT_HAS_EXPIRED")),
        (&roots, &[leaf], Ok(())),
        (&roots, &by_intermediate, Ok(())),
    ] {
        let chain = fixture_chain(names);
        assert_eq!(
            certificate_cause::unverified_chain_verdict(store, &chain, None, now),
            expected,
            "{names:?}"
        );
    }
    assert_eq!(
        certificate_cause::unverified_chain_verdict(&roots, &[], None, now),
        Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE")
    );
    let chain = fixture_chain(&[leaf]);
    for (host, expected) in [
        ("localhost", Ok(())),
        ("127.0.0.1", Ok(())),
        ("example.com", Err("ERR_TLS_CERT_ALTNAME_INVALID")),
    ] {
        let name = ServerName::try_from(host).unwrap();
        assert_eq!(
            certificate_cause::unverified_chain_verdict(&roots, &chain, Some(&name), now),
            expected,
            "{host}"
        );
    }
    let name = ServerName::try_from("example.com").unwrap();
    assert_eq!(
        certificate_cause::unverified_chain_verdict(&untrusted, &chain, Some(&name), now),
        Err("UNABLE_TO_VERIFY_LEAF_SIGNATURE"),
        "a chain failure wins over a name failure"
    );
}
