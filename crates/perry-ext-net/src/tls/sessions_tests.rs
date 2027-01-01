use super::*;
use crate::server_tls::{ServerOptions, ServerTls};

fn fixture(name: &str) -> Vec<u8> {
    let dir = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/parity/node-suite/tls/fixtures/"
    );
    std::fs::read(format!("{dir}{name}.pem")).unwrap()
}

fn server() -> Arc<ServerTls> {
    ServerTls::new(ServerOptions {
        key: vec![fixture("localhost-key")],
        cert: vec![fixture("localhost-cert")],
        ..ServerOptions::default()
    })
    .unwrap()
}

fn data(session: &[u8]) -> TlsClientConfigData {
    TlsClientConfigData {
        context: crate::ClientContext {
            ca: Some(vec![fixture("localhost-cert")]),
            version_mask: 0b01,
            ..Default::default()
        },
        session: session.to_vec(),
        ..Default::default()
    }
    .with_verifier()
}

fn terms(data: &TlsClientConfigData) -> Terms<'_> {
    Terms {
        servername: "localhost",
        verify: true,
        data,
    }
}

/// Whether the connection resumed, and its own session.
fn connect(tls: &Arc<ServerTls>, terms: Terms) -> (bool, Option<Text>) {
    let name = ServerName::try_from("localhost").unwrap();
    let mut client = open(terms, name).unwrap();
    let mut server = TlsSession::server(tls).unwrap();
    for _ in 0..8 {
        client.pump();
        server.receive(&client.take_output());
        server.pump();
        client.receive(&server.take_output());
    }
    client.pump();
    assert_eq!(client.failure(), None);
    assert!(!client.is_handshaking());
    (client.resumed(), keep(&mut client, terms))
}

/// The store belongs to the process: one test at a time, each from an empty one.
fn alone() -> MutexGuard<'static, ()> {
    static ALONE: Mutex<()> = Mutex::new(());
    let alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    kept().clear();
    alone
}

#[test]
fn a_session_is_resumed_again_and_again() {
    let _alone = alone();
    let tls = server();
    let (resumed, text) = connect(&tls, terms(&data(&[])));
    assert!(!resumed);
    let again = data(&text.unwrap());
    assert!(connect(&tls, terms(&again)).0);
    assert!(connect(&tls, terms(&again)).0);
}

#[test]
fn a_session_is_only_for_its_own_terms() {
    let _alone = alone();
    let tls = server();
    let text = connect(&tls, terms(&data(&[]))).1.unwrap();
    let resumes = |change: fn(&mut TlsClientConfigData)| {
        let mut data = data(&text);
        change(&mut data);
        connect(&tls, terms(&data.with_verifier())).0
    };
    assert!(resumes(|_| {}));
    assert!(!resumes(|it| it.host = "other".into()));
    assert!(!resumes(|it| it.alpn_protocols = vec![b"h2".to_vec()]));
    assert!(!resumes(|it| it.custom_identity = true));
    assert!(!resumes(|it| it.context.version_mask = 0b11));
    assert!(!resumes(|it| {
        it.context.ca.as_mut().unwrap().push(fixture("trust-ca"));
    }));
    assert!(!resumes(|it| {
        it.context.identity.cert = vec![fixture("localhost-cert")];
        it.context.identity.key = vec![fixture("localhost-key")];
    }));
    let same = data(&text);
    let other = |change: fn(&mut Terms)| {
        let mut terms = terms(&same);
        change(&mut terms);
        connect(&tls, terms).0
    };
    assert!(!other(|it| it.servername = "LOCALHOST"));
    assert!(!other(|it| it.verify = false));
    assert!(other(|_| {}));
}

#[test]
fn a_certificate_that_no_longer_verifies_is_asked_for_again() {
    let _alone = alone();
    let tls = server();
    let text = connect(&tls, terms(&data(&[]))).1.unwrap();
    kept()[0].peer = vec![CertificateDer::from(b"expired".to_vec())];
    assert!(!connect(&tls, terms(&data(&text))).0);
}

#[test]
fn a_server_that_refuses_the_session_gets_a_full_handshake() {
    let _alone = alone();
    let text = connect(&server(), terms(&data(&[]))).1.unwrap();
    let (resumed, own) = connect(&server(), terms(&data(&text)));
    assert!(!resumed);
    assert_ne!(own.unwrap(), text);
}

#[test]
fn the_store_forgets_the_session_used_longest_ago() {
    let _alone = alone();
    let tls = server();
    let first = connect(&tls, terms(&data(&[]))).1.unwrap();
    let second = connect(&tls, terms(&data(&[]))).1.unwrap();
    for _ in 2..LIMIT {
        connect(&tls, terms(&data(&[])));
    }
    assert_eq!(kept().len(), LIMIT);
    assert!(used(&mut kept(), &first).is_some());
    connect(&tls, terms(&data(&[])));
    let mut kept = kept();
    assert_eq!(kept.len(), LIMIT);
    assert!(used(&mut kept, &first).is_some());
    assert!(used(&mut kept, &second).is_none());
    if let Some(long_ago) = Instant::now().checked_sub(IDLE) {
        kept[0].used = long_ago;
        assert!(used(&mut kept, &first).is_some());
        assert_eq!(kept.len(), LIMIT - 1);
    }
}

#[test]
fn a_session_checked_by_the_program_is_not_kept() {
    let _alone = alone();
    let mut asks = data(&[]);
    asks.custom_identity = true;
    let text = connect(&server(), terms(&asks.with_verifier())).1;
    assert!(text.is_some());
    assert!(kept().is_empty());
}
