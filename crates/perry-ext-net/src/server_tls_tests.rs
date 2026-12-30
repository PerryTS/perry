use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject};
use rustls::server::ProducesTickets;
use rustls::{ClientConfig, ClientConnection, HandshakeKind, ServerConnection};

use super::*;

const ECDSA_PAIR: &[u8] =
    include_bytes!("../../../tests/parity/node-suite/tls/fixtures/ecdsa-pair.js");
const UNKNOWN: &str = "UNABLE_TO_VERIFY_LEAF_SIGNATURE";

fn fixture(name: &str) -> Vec<u8> {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/"
    );
    std::fs::read(format!("{dir}{name}.pem")).unwrap()
}

fn chain(names: &[&str]) -> Vec<CertificateDer<'static>> {
    let pem = names.iter().flat_map(|name| fixture(name));
    let pem: Vec<u8> = pem.collect();
    CertificateDer::pem_slice_iter(&pem)
        .map(Result::unwrap)
        .collect()
}

/// A server that asks for a certificate signed by one of `ca`.
fn options(ca: &[&str]) -> ServerOptions {
    ServerOptions {
        key: vec![fixture("localhost-key")],
        cert: vec![fixture("localhost-cert")],
        ca: Some(ca.iter().map(|name| fixture(name)).collect()),
        request_cert: true,
        ..ServerOptions::default()
    }
}

const VERSIONS: [&rustls::SupportedProtocolVersion; 2] =
    [&rustls::version::TLS12, &rustls::version::TLS13];

/// A client that sends `names` and keeps its sessions.
fn client(names: &[&str], version: &'static rustls::SupportedProtocolVersion) -> Arc<ClientConfig> {
    let mut provider = rustls::crypto::ring::default_provider();
    // As OpenSSL does; rustls alone lists the ciphers of both versions.
    provider
        .cipher_suites
        .retain(|suite| suite.version() == version);
    let builder = ClientConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[version])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(permissive::AcceptAnyChain));
    Arc::new(if names.is_empty() {
        builder.with_no_client_auth()
    } else {
        let key = PrivateKeyDer::from_pem_slice(&fixture("localhost-key")).unwrap();
        builder.with_client_auth_cert(chain(names), key).unwrap()
    })
}

/// Handshakes, and answers as the server drivers ask: whether the session was
/// resumed, and the verdict.
fn connect(
    tls: &Arc<ServerTls>,
    client: &Arc<ClientConfig>,
    name: &str,
) -> Result<(bool, Client), rustls::Error> {
    handshake(tls.accept(), client, name)
}

fn handshake(
    (config, accepted): (Arc<ServerConfig>, Arc<Accepted>),
    client: &Arc<ClientConfig>,
    name: &str,
) -> Result<(bool, Client), rustls::Error> {
    let mut server = ServerConnection::new(config).unwrap();
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let mut client = ClientConnection::new(client.clone(), name).unwrap();
    for _ in 0..8 {
        let mut wire = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut wire).unwrap();
        }
        let mut wire = wire.as_slice();
        while !wire.is_empty() {
            server.read_tls(&mut wire).unwrap();
            server.process_new_packets()?;
        }
        let mut wire = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut wire).unwrap();
        }
        let mut wire = wire.as_slice();
        while !wire.is_empty() {
            client.read_tls(&mut wire).unwrap();
            client.process_new_packets()?;
        }
    }
    assert!(!server.is_handshaking());
    let resumed = server.handshake_kind() == Some(HandshakeKind::Resumed);
    Ok((
        resumed,
        accepted.client(server.peer_certificates().unwrap_or_default()),
    ))
}

fn verdict(tls: &Arc<ServerTls>, names: &[&str]) -> Client {
    let [old, new] = VERSIONS.map(|version| {
        connect(tls, &client(names, version), "localhost")
            .unwrap()
            .1
    });
    assert_eq!(old, new, "{names:?}");
    new
}

const TRUSTED: Client = Client {
    authorized: true,
    error: None,
    refused: false,
};

fn untrusted(error: &'static str, refused: bool) -> Client {
    Client {
        authorized: false,
        error: Some(error),
        refused,
    }
}

#[test]
fn a_client_is_judged_by_its_certificate() {
    let _serial = crate::test_serial();
    for accept_unauthorized in [false, true] {
        let tls = ServerTls::new(ServerOptions {
            accept_unauthorized,
            ..options(&["cause-ca"])
        })
        .unwrap();
        for good in [
            &["cause-leaf"][..],
            &["cause-leaf-client-only"],
            &["cause-leaf-by-intermediate", "cause-intermediate"],
        ] {
            assert_eq!(verdict(&tls, good), TRUSTED, "{good:?}");
        }
        for (bad, error) in [
            ("trust-leaf-ca", UNKNOWN),
            ("cause-leaf-by-intermediate", UNKNOWN),
            ("cause-leaf-expired", "CERT_HAS_EXPIRED"),
            ("localhost-cert", "DEPTH_ZERO_SELF_SIGNED_CERT"),
        ] {
            let expected = untrusted(error, !accept_unauthorized);
            assert_eq!(verdict(&tls, &[bad]), expected, "{bad}");
        }
    }
}

#[test]
fn a_client_without_a_certificate_needs_reject_unauthorized_false() {
    let _serial = crate::test_serial();
    let strict = ServerTls::new(options(&["cause-ca"])).unwrap();
    for version in VERSIONS {
        assert_eq!(
            connect(&strict, &client(&[], version), "localhost"),
            Err(rustls::Error::NoCertificatesPresented)
        );
    }
    let lax = ServerTls::new(ServerOptions {
        accept_unauthorized: true,
        ..options(&["cause-ca"])
    });
    let expected = untrusted("UNABLE_TO_GET_ISSUER_CERT", false);
    assert_eq!(verdict(&lax.unwrap(), &[]), expected);
}

#[test]
fn without_request_cert_nobody_is_authorized() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(ServerOptions {
        request_cert: false,
        ..options(&["cause-ca"])
    })
    .unwrap();
    let expected = Client {
        authorized: false,
        error: None,
        refused: false,
    };
    assert_eq!(verdict(&tls, &["cause-leaf"]), expected);
    assert_eq!(verdict(&tls, &[]), expected);
}

#[test]
fn every_ca_counts_and_none_means_the_default_roots() {
    let _serial = crate::test_serial();
    let both = ServerTls::new(options(&["trust-ca", "cause-ca"])).unwrap();
    assert_eq!(verdict(&both, &["cause-leaf"]), TRUSTED);
    assert_eq!(verdict(&both, &["trust-leaf-ca"]), TRUSTED);
    let default = ServerTls::new(ServerOptions {
        ca: None,
        ..options(&[])
    });
    assert!(verdict(&default.unwrap(), &["cause-leaf"]).refused);
}

#[test]
fn the_context_that_the_name_selects_judges() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(options(&["cause-ca"])).unwrap();
    tls.add_context("*.b.test".into(), options(&["trust-ca"]))
        .unwrap();
    for version in VERSIONS {
        let cause = client(&["cause-leaf"], version);
        let trust = client(&["trust-leaf-ca"], version);
        for (client, name, expected) in [
            (&cause, "localhost", TRUSTED),
            (&trust, "A.b.test", TRUSTED),
            (&cause, "a.b.test", untrusted(UNKNOWN, true)),
            (&trust, "localhost", untrusted(UNKNOWN, true)),
            (&trust, "a.a.b.test", untrusted(UNKNOWN, true)),
        ] {
            assert_eq!(connect(&tls, client, name).unwrap().1, expected, "{name}");
        }
    }
    // The context of a program has no say in whom the server asks.
    tls.set_context(ServerOptions {
        request_cert: false,
        accept_unauthorized: true,
        ..options(&["trust-ca"])
    })
    .unwrap();
    assert_eq!(verdict(&tls, &["trust-leaf-ca"]), TRUSTED);
    assert_eq!(verdict(&tls, &["cause-leaf"]), untrusted(UNKNOWN, true));
}

#[test]
fn a_resumed_session_is_judged_again() {
    let _serial = crate::test_serial();
    for version in VERSIONS {
        // With keys of its own, a new context would resume nothing.
        let tls = ServerTls::new(ServerOptions {
            ticket_keys: Some([4; 48]),
            ..options(&["cause-ca"])
        });
        let tls = tls.unwrap();
        let client = client(&["cause-leaf"], version);
        let connect = || connect(&tls, &client, "localhost").unwrap();
        assert_eq!(connect(), (false, TRUSTED));
        assert_eq!(connect(), (true, TRUSTED));
        tls.set_context(options(&["trust-ca"])).unwrap();
        assert_eq!(connect(), (true, untrusted(UNKNOWN, true)));
    }
}

#[test]
fn only_the_versions_of_the_mask_connect() {
    let _serial = crate::test_serial();
    for (version_mask, allowed) in [(1, [true, false]), (2, [false, true]), (3, [true; 2])] {
        let tls = ServerTls::new(ServerOptions {
            version_mask,
            ..options(&["cause-ca"])
        })
        .unwrap();
        let connects = VERSIONS
            .map(|version| connect(&tls, &client(&["cause-leaf"], version), "localhost").is_ok());
        assert_eq!(connects, allowed);
    }
}

#[test]
fn an_unsupported_restriction_fails_only_where_clients_are_judged() {
    let _serial = crate::test_serial();
    for request_cert in [false, true] {
        let given = ServerOptions {
            unsupported: Some("crl"),
            request_cert,
            ..options(&["cause-ca"])
        };
        let error = ServerTls::new(given).err().map(|(code, _)| code);
        let expected = request_cert.then_some("ERR_FEATURE_UNAVAILABLE_ON_PLATFORM");
        assert_eq!(error, expected);
    }
}

#[test]
fn a_key_of_another_certificate_replaces_nothing() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(options(&["cause-ca"])).unwrap();
    let other = ServerOptions {
        key: vec![ECDSA_PAIR.to_vec()],
        cert: vec![fixture("cause-ca")],
        ..options(&["cause-ca"])
    };
    let code = tls.set_context(other).unwrap_err().0;
    assert_eq!(code, "ERR_OSSL_X509_KEY_VALUES_MISMATCH");
    assert_eq!(verdict(&tls, &["cause-leaf"]), TRUSTED);
    for alone in [
        ServerOptions {
            key: Vec::new(),
            ..options(&[])
        },
        ServerOptions {
            cert: Vec::new(),
            ..options(&[])
        },
    ] {
        assert!(ServerTls::new(alone).is_ok());
    }
}

#[test]
fn a_star_stands_for_any_characters_but_a_dot() {
    for (pattern, name, expected) in [
        ("*", "localhost", true),
        ("*", "a.test", false),
        ("api*.test", "api.test", true),
        ("api*.test", "api1.test", true),
        ("api*.test", "api.x.test", false),
        ("*.b.test", "a.b.test", true),
        ("*.b.test", "a.a.b.test", false),
        ("*.b.test", "b.test", false),
        ("a**b*", "axxb", true),
        ("A.Test", "a.test", true),
        ("a.test.", "a.test", false),
        ("a.test", "axtest", false),
    ] {
        let matches = name_matches(pattern.as_bytes(), name.as_bytes());
        assert_eq!(matches, expected, "{pattern} {name}");
    }
}

#[test]
fn the_last_name_that_matches_selects() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(options(&["cause-ca"])).unwrap();
    for (name, ca) in [
        ("a.test", "cause-ca"),
        ("a.test", "trust-ca"),
        ("b.test", "cause-ca"),
        ("*.test", "trust-ca"),
        ("c.*", "cause-ca"),
    ] {
        tls.add_context(name.into(), options(&[ca])).unwrap();
    }
    let trust = client(&["trust-leaf-ca"], VERSIONS[1]);
    for (name, trusted) in [("a.test", true), ("b.test", true), ("c.test", false)] {
        let verdict = connect(&tls, &trust, name).unwrap().1;
        assert_eq!(verdict.authorized, trusted, "{name}");
    }
    let code = tls.add_context("a|b".into(), options(&["trust-ca"]));
    assert_eq!(code.unwrap_err().0, "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM");
}

#[test]
fn a_named_context_counts_only_with_a_certificate_for_its_last_key() {
    let _serial = crate::test_serial();
    let (rsa, ecdsa) = (fixture("localhost-key"), ECDSA_PAIR.to_vec());
    let rsa_cert = fixture("localhost-cert");
    // Who gets in, by the CA that signed the client: the server's, the context's.
    for (key, cert, expected) in [
        (vec![], vec![], Some([true, false])),
        (vec![&ecdsa], vec![], Some([true, false])),
        (vec![&ecdsa, &rsa], vec![&ecdsa], Some([true, false])),
        (vec![], vec![&ecdsa], None),
        (vec![&ecdsa], vec![&ecdsa], Some([false, true])),
        (vec![&ecdsa], vec![&ecdsa, &rsa_cert], Some([false, true])),
    ] {
        let tls = ServerTls::new(options(&["cause-ca"])).unwrap();
        let context = ServerOptions {
            key: key.into_iter().cloned().collect(),
            cert: cert.into_iter().cloned().collect(),
            ..options(&["trust-ca"])
        };
        tls.add_context("b.test".into(), context).unwrap();
        for version in VERSIONS {
            let [server, context] = ["cause-leaf", "trust-leaf-ca"].map(|name| {
                let connected = connect(&tls, &client(&[name], version), "b.test");
                connected.ok().map(|(_, client)| !client.refused)
            });
            let expected = expected.map_or([None; 2], |it| it.map(Some));
            assert_eq!([server, context], expected);
        }
    }
}

/// Node looks for the issuer in the default context; a program that pins it
/// needs the one that judged.
#[test]
fn the_context_that_judged_names_the_issuers() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(options(&["trust-ca"])).unwrap();
    tls.add_context("a.test".into(), options(&["cause-ca"]))
        .unwrap();
    let sent = [chain(&["cause-leaf"])[0].to_vec()];
    let ca = chain(&["cause-ca"])[0].to_vec();
    for (name, expected) in [("a.test", ca), ("b.test", Vec::new())] {
        let (config, accepted) = tls.accept();
        let mut server = ServerConnection::new(config).unwrap();
        let name = ServerName::try_from(name).unwrap();
        let mut client = ClientConnection::new(client(&[], VERSIONS[1]), name).unwrap();
        let mut wire = Vec::new();
        client.write_tls(&mut wire).unwrap();
        server.read_tls(&mut wire.as_slice()).unwrap();
        server.process_new_packets().unwrap();
        let issuers = accepted.trust().unwrap().trusted_issuers(&sent);
        assert_eq!(issuers, expected);
    }
}

#[test]
fn options_that_allow_no_version_do_not_make_a_server() {
    let error = ServerTls::new(ServerOptions {
        version_mask: perry_ffi::TLS_VERSIONS_NONE,
        ..options(&["cause-ca"])
    });
    assert_eq!(error.unwrap_err().0, "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM");
}

/// The common name of the certificate that `tls` serves to `version`.
fn served(tls: &Arc<ServerTls>, version: &'static rustls::SupportedProtocolVersion) -> String {
    let (config, accepted) = tls.accept();
    let mut server = ServerConnection::new(config).unwrap();
    let name = ServerName::try_from("localhost").unwrap();
    let mut client = ClientConnection::new(client(&[], version), name).unwrap();
    let mut wire = Vec::new();
    client.write_tls(&mut wire).unwrap();
    server.read_tls(&mut wire.as_slice()).unwrap();
    server.process_new_packets().unwrap();
    crate::certificate_common_name(&accepted.certificate()).unwrap()
}

#[test]
fn a_server_keeps_a_certificate_of_each_type() {
    let _serial = crate::test_serial();
    let (ecdsa, rsa) = (ECDSA_PAIR.to_vec(), options(&[]));
    let (rsa_key, rsa_cert) = (rsa.key[0].clone(), rsa.cert[0].clone());
    let server = |key: &[&Vec<u8>], cert: &[&Vec<u8>]| {
        ServerTls::new(ServerOptions {
            key: key.iter().copied().cloned().collect(),
            cert: cert.iter().copied().cloned().collect(),
            request_cert: false,
            ..options(&[])
        })
    };
    for (key, cert, expected) in [
        (
            vec![&rsa_key, &ecdsa],
            vec![&rsa_cert, &ecdsa],
            ["localhost", "ecdsa"],
        ),
        (
            vec![&ecdsa, &rsa_key],
            vec![&rsa_cert, &ecdsa],
            ["localhost", "ecdsa"],
        ),
        (
            vec![&ecdsa, &rsa_key],
            vec![&rsa_cert],
            ["localhost", "localhost"],
        ),
        (vec![&ecdsa], vec![&ecdsa], ["ecdsa", "ecdsa"]),
    ] {
        let tls = server(&key, &cert).unwrap();
        assert_eq!(VERSIONS.map(|version| served(&tls, version)), expected);
    }
    // The last certificate of a type counts, and a key must fit it.
    let other = fixture("cause-ca");
    let code = server(&[&ecdsa], &[&ecdsa, &other]).unwrap_err().0;
    assert_eq!(code, "ERR_OSSL_X509_KEY_VALUES_MISMATCH");
    assert!(server(&[&ecdsa], &[&other, &ecdsa]).is_ok());
}

#[test]
fn a_client_of_another_version_gets_its_own_code() {
    let _serial = crate::test_serial();
    for (version_mask, version) in [(1, VERSIONS[1]), (2, VERSIONS[0])] {
        let tls = ServerTls::new(ServerOptions {
            version_mask,
            ..options(&["cause-ca"])
        })
        .unwrap();
        let error = connect(&tls, &client(&[], version), "localhost").unwrap_err();
        let code = crate::turnloop_tls::node_code(&error);
        assert_eq!(code, "ERR_SSL_UNSUPPORTED_PROTOCOL");
    }
}

/// The certificate that the client on `port` is served.
fn served_on(tls: &Arc<ServerTls>, port: u16) -> Result<Vec<u8>, rustls::Error> {
    let mapped = |port| SocketAddr::from((std::net::Ipv4Addr::LOCALHOST.to_ipv6_mapped(), port));
    let connection = tls.accept_between(Some(mapped(443)), Some(mapped(port)));
    let accepted = connection.1.clone();
    handshake(connection, &client(&[], VERSIONS[1]), "a.test")?;
    Ok(accepted.certificate())
}

fn der(name: &str) -> Vec<u8> {
    chain(&[name])[0].to_vec()
}

#[test]
fn a_choice_serves_one_connection() {
    let _serial = crate::test_serial();
    let server = || {
        ServerTls::new(ServerOptions {
            request_cert: false,
            ..options(&[])
        })
        .unwrap()
    };
    let (tls, other) = (server(), server());
    let address = |port| SocketAddr::from(([127, 0, 0, 1], port));
    let choose = |port| {
        let choice = Choice::new(tls.clone(), "a.test".into());
        choice.connected(address(port), address(443));
        choice
    };
    let api = || ServerOptions {
        cert: vec![fixture("api-local-cert")],
        ..options(&[])
    };
    let first = choose(1);
    first.set_context(api()).unwrap();
    let gone = choose(2);
    gone.set_context(api()).unwrap();
    drop(gone);
    let failed = choose(3);
    failed.fail("selection failed".into());
    let unanswered = choose(4);

    for (tls, port, expected) in [
        (&other, 1, "localhost-cert"),
        (&tls, 2, "localhost-cert"),
        (&tls, 1, "api-local-cert"),
        (&tls, 1, "localhost-cert"),
        (&tls, 4, "localhost-cert"),
    ] {
        assert_eq!(served_on(tls, port).unwrap(), der(expected), "{port}");
    }
    assert!(served_on(&tls, 3).is_err());
    for taken in [first, unanswered] {
        assert!(Choice::find(taken.id()).is_none());
    }
}

/// The first flight of a client that asks for `name` and offers `protocols`.
fn hello(name: &str, protocols: Vec<Vec<u8>>) -> Vec<u8> {
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let mut config = (*client(&[], VERSIONS[1])).clone();
    config.alpn_protocols = protocols;
    let mut client = ClientConnection::new(config.into(), name).unwrap();
    let mut wire = Vec::new();
    client.write_tls(&mut wire).unwrap();
    wire
}

fn asking_server() -> Arc<ServerTls> {
    let options = ServerOptions {
        asks_name: true,
        ..options(&[])
    };
    ServerTls::new(options).unwrap()
}

fn asking() -> Box<Asking> {
    Asking::of(&asking_server()).unwrap()
}

#[test]
fn a_handshake_waits_for_the_name_and_its_answer() {
    let _serial = crate::test_serial();
    assert!(Asking::of(&ServerTls::new(options(&[])).unwrap()).is_none());

    let mut client = asking();
    let hello = hello("a.test", Vec::new());
    let (last, rest) = hello.split_last().unwrap();
    for byte in rest {
        assert_eq!(client.receive(&[*byte]), Asked::Wait);
    }
    assert_eq!(client.receive(&[*last]), Asked::Name("a.test".into()));
    assert_eq!(client.receive(b"early"), Asked::Wait);
    assert_eq!(client.sent(), [&hello[..], b"early"].concat());

    // One without a name, and one that speaks no TLS.
    for sent in [
        self::hello("127.0.0.1", Vec::new()),
        b"GET / HTTP/1.1\r\n".to_vec(),
    ] {
        assert_eq!(asking().receive(&sent), Asked::Start(sent.clone()));
    }
}

#[test]
fn a_long_hello_is_read_whatever_its_records() {
    let _serial = crate::test_serial();
    let long = hello("a.test", vec![vec![b'x'; 250]; 60]);
    let mut message = Vec::new();
    let mut rest = &long[..];
    while let [_, _, _, high, low, after @ ..] = rest {
        let (part, after) = after.split_at(usize::from(u16::from_be_bytes([*high, *low])));
        message.extend_from_slice(part);
        rest = after;
    }
    for size in [1, 100, 1 << 14] {
        let mut sent: Vec<u8> = Vec::new();
        for part in message.chunks(size) {
            sent.extend([22, 3, 1]);
            sent.extend((part.len() as u16).to_be_bytes());
            sent.extend_from_slice(part);
        }
        for step in [7, sent.len()] {
            let mut client = asking();
            let asked: Vec<_> = sent.chunks(step).map(|part| client.receive(part)).collect();
            let (last, waited) = asked.split_last().unwrap();
            assert!(waited.iter().all(|it| *it == Asked::Wait));
            assert_eq!(*last, Asked::Name("a.test".into()), "{size} {step}");
            assert_eq!(client.sent(), long);
        }
    }
}

#[test]
fn a_name_that_nobody_was_asked_about_fails_the_handshake() {
    let _serial = crate::test_serial();
    let tls = asking_server();
    let anyone = client(&["cause-leaf"], VERSIONS[1]);
    let connect = |answered: bool, name| {
        let connection = tls.accept();
        if answered {
            connection.1.answer(None);
        }
        handshake(connection, &anyone, name).is_ok()
    };
    assert!(!connect(false, "a.test"));
    assert!(connect(true, "a.test"));
    assert!(connect(false, "127.0.0.1"));
}

#[test]
fn a_chosen_context_is_built_once() {
    let _serial = crate::test_serial();
    let tls = asking_server();
    let built = std::cell::Cell::new(0);
    let choose = |id| {
        tls.selected(id, || {
            built.set(built.get() + 1);
            options(&["trust-ca"])
        })
        .unwrap()
    };
    for (id, expected) in [(1, 1), (1, 1), (2, 2), (1, 2)] {
        choose(id);
        assert_eq!(built.get(), expected);
    }
    // A program that makes one for each client does not fill the memory.
    for id in 0..1000 {
        choose(id);
        assert!(tls.selected.lock().unwrap().len() <= 256);
    }
}

unsafe extern "C" fn throwing(_: *const perry_ffi::RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    perry_ffi::throw_program_value(7.0)
}

#[test]
fn an_answer_that_throws_holds_no_server() {
    let _serial = crate::test_serial();
    let tls = asking_server();
    let scope = perry_ffi::TransientRootScope::enter();
    let answer = perry_runtime::object::js_object_alloc(0, 0);
    let answer = scope.root_nanbox(perry_runtime::value::js_nanbox_pointer(answer as i64));
    let getter = perry_ffi::js_function_info!(throwing, 0; with_flags(perry_ffi::FN_BUILTIN));
    let getter = perry_ffi::alloc_closure(getter, 0);
    let getter = scope.root_nanbox(perry_runtime::value::js_nanbox_pointer(getter as i64));
    let name = scope.root_nanbox(crate::payload_events::string("context"));
    perry_runtime::object::js_object_define_getter(answer.get(), name.get(), getter.get());
    let server = tls.clone();
    // SAFETY: the answer is rooted.
    let thrown = perry_ffi::catch_throw(|| unsafe { server.read_answer(answer.get()).is_ok() });
    assert_eq!(thrown, Err(7.0));
    assert_eq!(Arc::strong_count(&tls), 1);
}

#[test]
fn a_client_that_does_not_wait_for_its_answer_is_bounded() {
    let _serial = crate::test_serial();
    let mut client = asking();
    client.receive(&hello("a.test", Vec::new()));
    let megabyte = vec![0; 1024 * 1024];
    for _ in 0..2 {
        assert_eq!(client.receive(&megabyte), Asked::Wait);
    }
    assert_eq!(client.sent().len(), megabyte.len());
}

#[test]
fn the_answered_context_serves_and_judges() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(options(&["trust-ca"])).unwrap();
    // `addContext` does not count beside an answer.
    tls.add_context("*".into(), options(&["cause-ca"])).unwrap();
    let context = ServerOptions {
        cert: vec![fixture("api-local-cert")],
        ..options(&["cause-ca"])
    };
    let refused = untrusted(UNKNOWN, true);
    let chosen = |id, context| Some(tls.selected(id, || context).unwrap());
    for (answer, served, expected) in [
        (chosen(1, context), "api-local-cert", TRUSTED),
        (
            chosen(2, ServerOptions::default()),
            "localhost-cert",
            refused,
        ),
        (None, "localhost-cert", refused),
    ] {
        for version in VERSIONS {
            let connection = tls.accept();
            let accepted = connection.1.clone();
            accepted.answer(answer.clone());
            let client = client(&["cause-leaf"], version);
            let verdict = handshake(connection, &client, "localhost").unwrap().1;
            assert_eq!(verdict, expected);
            assert_eq!(accepted.certificate(), der(served));
        }
    }
}

#[test]
fn a_session_resumes_only_where_the_same_ca_judges() {
    let _serial = crate::test_serial();
    let tls = ServerTls::new(ServerOptions {
        asks_name: true,
        accept_unauthorized: true,
        ..options(&["cause-ca"])
    });
    let tls = tls.unwrap();
    let context = |id, ca| Some(tls.selected(id, || options(&[ca])).unwrap());
    for version in VERSIONS {
        let client = client(&["trust-leaf-ca"], version);
        let connect = |answer| {
            let connection = tls.accept();
            connection.1.answer(answer);
            handshake(connection, &client, "localhost").unwrap()
        };
        let unknown = untrusted(UNKNOWN, false);
        assert_eq!(connect(context(1, "cause-ca")), (false, unknown));
        // Another context with the same `ca`, and the server's own.
        assert_eq!(connect(context(2, "cause-ca")), (true, unknown));
        assert_eq!(connect(None), (true, unknown));
        assert_eq!(connect(context(3, "trust-ca")), (false, TRUSTED));
        assert_eq!(connect(context(3, "trust-ca")), (true, TRUSTED));
        assert_eq!(connect(context(1, "cause-ca")), (false, unknown));
    }
}

#[test]
fn set_key_cert_needs_a_pair() {
    let _serial = crate::test_serial();
    let given = |key: &[&str], cert: &[&str]| ServerOptions {
        key: key.iter().map(|name| fixture(name)).collect(),
        cert: cert.iter().map(|name| fixture(name)).collect(),
        ..ServerOptions::default()
    };
    let pair = given(&["localhost-key"], &["api-local-cert"]);
    assert_eq!(pair.key_cert(true).unwrap(), Some(der("api-local-cert")));
    for (options, code) in [
        (given(&[], &[]), ""),
        (given(&["localhost-key"], &[]), ""),
        (
            given(&[], &["api-local-cert"]),
            "ERR_SSL_PASSED_A_NULL_PARAMETER",
        ),
    ] {
        assert_eq!(options.key_cert(true).unwrap_err().0, code);
        assert_eq!(options.key_cert(false).unwrap(), None);
    }
}

#[test]
fn a_star_stops_at_a_dot() {
    for (pattern, name, expected) in [
        ("*", "", true),
        ("*", "a.test", false),
        ("*.TEST", "a.test", true),
        ("*.test", "a.b.test", false),
        ("a*c.test", "abcbc.test", true),
        ("a*b*.t*t", "aXbYb.test", true),
        ("a*b.test", "ac.b.test", false),
        ("a.test**", "a.test", true),
        ("a.test", "a.tes", false),
    ] {
        let matches = name_matches(pattern.as_bytes(), name.as_bytes());
        assert_eq!(matches, expected, "{pattern} {name}");
    }
    // Trying every split between the stars would not end.
    let pattern = format!("{}b.test", "*a".repeat(40));
    let name = format!("{}.test", "a".repeat(200));
    assert!(!name_matches(pattern.as_bytes(), name.as_bytes()));
}

#[test]
fn the_handshake_timeout_is_read_as_node_does() {
    let timeout = |given| {
        let options = ServerOptions {
            handshake_timeout: given,
            ..ServerOptions::default()
        };
        let timeout = ServerTls::new(options).unwrap().handshake_timeout();
        timeout.map(|timeout| timeout.as_millis())
    };
    assert_eq!(timeout(None), Some(120_000));
    assert_eq!(timeout(Some(0.5)), Some(1));
    assert_eq!(timeout(Some(300.0)), Some(300));
    assert_eq!(timeout(Some(f64::INFINITY)), Some(i32::MAX as u128));
    assert_eq!(timeout(Some(-1.0)), None);
}

#[test]
fn the_algorithms_of_a_server_refuse_clients() {
    let _serial = crate::test_serial();
    let limited = [
        Algorithms {
            ciphers: Some(vec![0xC030]),
            ..Algorithms::default()
        },
        Algorithms {
            schemes: Some(vec![0x0806]),
            ..Algorithms::default()
        },
        Algorithms {
            groups: Some(vec![24]),
            ..Algorithms::default()
        },
    ];
    for algorithms in limited {
        let make = |algorithms| {
            ServerTls::new(ServerOptions {
                algorithms,
                request_cert: false,
                version_mask: 1,
                ..options(&[])
            })
            .unwrap()
        };
        let tls = make(algorithms.clone());
        let full = client(&[], &rustls::version::TLS12);
        assert!(connect(&tls, &full, "localhost").is_ok(), "{algorithms:?}");

        let mut poor = rustls::crypto::ring::default_provider();
        poor.cipher_suites
            .retain(|it| it.suite() == CipherSuite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256);
        poor.kx_groups.truncate(1);
        let verifier = Algorithms {
            schemes: Some(vec![0x0804]),
            ..Algorithms::default()
        }
        .limit_verifier(Arc::new(permissive::AcceptAnyChain));
        let poor = ClientConfig::builder_with_provider(Arc::new(poor))
            .with_protocol_versions(&[&rustls::version::TLS12])
            .unwrap()
            .dangerous()
            .with_custom_certificate_verifier(verifier)
            .with_no_client_auth();
        let poor = Arc::new(poor);
        assert!(connect(&make(Algorithms::default()), &poor, "localhost").is_ok());
        assert!(connect(&tls, &poor, "localhost").is_err(), "{algorithms:?}");

        // Those of an added context do not count.
        let plain = make(Algorithms::default());
        let named = ServerOptions {
            algorithms,
            ..options(&[])
        };
        plain.add_context("localhost".into(), named).unwrap();
        assert!(connect(&plain, &poor, "localhost").is_ok());
    }
}

#[test]
fn servers_with_the_same_ticket_keys_share_sessions() {
    let _serial = crate::test_serial();
    let make = |no_tickets| {
        ServerTls::new(ServerOptions {
            ticket_keys: Some([5; 48]),
            no_tickets,
            ..options(&["cause-ca"])
        })
        .unwrap()
    };
    for version in VERSIONS {
        let client = client(&["cause-leaf"], version);
        let resumed = |tls: &Arc<ServerTls>| connect(tls, &client, "localhost").unwrap();
        let (first, second) = (make(false), make(false));
        assert_eq!(resumed(&first), (false, TRUSTED));
        // The client of the session is judged again.
        assert_eq!(resumed(&second), (true, TRUSTED));
        second.tickets().set_keys([6; 48]);
        assert!(!resumed(&second).0);

        let without = make(true);
        assert!(!resumed(&without).0);
        assert!(!resumed(&without).0);
    }
}

#[test]
fn a_new_context_takes_over_the_ticket_options_given() {
    let _serial = crate::test_serial();
    let given = |ticket_keys, session_timeout| ServerOptions {
        ticket_keys,
        session_timeout,
        ..options(&["cause-ca"])
    };
    let state = |tls: &ServerTls| (tls.tickets().keys(), tls.tickets().lifetime());
    for version in VERSIONS {
        let tls = ServerTls::new(given(None, None)).unwrap();
        let client = client(&["cause-leaf"], version);
        let resumed = || connect(&tls, &client, "localhost").unwrap().0;
        assert_eq!((resumed(), resumed()), (false, true));
        tls.set_context(given(None, None)).unwrap();
        assert_eq!((resumed(), resumed()), (false, true));

        tls.set_context(given(Some([1; 48]), Some(60))).unwrap();
        assert_eq!(state(&tls), ([1; 48], 60));
        assert_eq!((resumed(), resumed()), (false, true));
        tls.tickets().set_keys([2; 48]);
        assert_eq!((resumed(), resumed()), (false, true));
        tls.set_context(given(None, None)).unwrap();
        assert_eq!(state(&tls), ([1; 48], 60));
        assert!(!resumed());
    }
}
