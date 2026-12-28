//! The `node:tls` server on turnloop, end to end over real sockets: a blocking
//! rustls client on a plain thread against the listener this thread's loop
//! owns. Each test asserts its subject ran — the handshake completed, the
//! bytes arrived, the sink was installed — rather than only that nothing
//! failed.

use super::*;
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

const TEST_CERT: &str = include_str!("../../../perry-tls-session/tests/test-cert.pem");
const TEST_CA: &str = include_str!("../../../perry-tls-session/tests/test-ca.pem");
const TEST_KEY: &str = include_str!("../../../perry-tls-session/tests/test-key.pem");
const CLIENT_CERT: &str =
    include_str!("../../../../tests/parity/node-suite/tls/fixtures/cause-leaf.pem");
const CLIENT_CA: &str =
    include_str!("../../../../tests/parity/node-suite/tls/fixtures/cause-ca.pem");
const CLIENT_KEY: &str =
    include_str!("../../../../tests/parity/node-suite/tls/fixtures/localhost-key.pem");

fn server_tls() -> Arc<ServerTls> {
    server_tls_with(ServerOptions::default())
}

fn server_tls_with(options: ServerOptions) -> Arc<ServerTls> {
    ServerTls::new(ServerOptions {
        key: vec![TEST_KEY.into()],
        cert: vec![TEST_CERT.into()],
        ..options
    })
    .unwrap()
}

fn client_builder() -> rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
}

fn client_config(trust_test_ca: bool) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    if trust_test_ca {
        for cert in CertificateDer::pem_slice_iter(TEST_CA.as_bytes()) {
            roots.add(cert.unwrap()).unwrap();
        }
    }
    Arc::new(
        client_builder()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    )
}

/// Own a loop (as this test's own agent) AND the process-global TLS event
/// queue. Any concurrent stdlib pump — `common::async_bridge`'s tests drive
/// `js_stdlib_process_pending` — drains that queue too, and an event it takes
/// is one this test never sees (#11472). The lease is taken first, the queue
/// lock second, everywhere.
pub(super) fn own_the_loop_and_the_tls_event_queue() -> (
    crate::turnloop_client::OwnerLease,
    std::sync::MutexGuard<'static, ()>,
) {
    let lease = crate::turnloop_client::become_the_owner_for_test();
    (
        lease,
        crate::common::async_bridge::pending_queue_test_lock(),
    )
}

/// A short, comparable description of each queued event, taken before
/// `js_tls_process_pending` consumes them.
fn snapshot_events() -> Vec<String> {
    pending_events()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, event)| {
            matches!(event, PendingTlsEvent::SocketFlow(_, flow::Tick::End))
                || !matches!(
                    event,
                    PendingTlsEvent::SocketFlow(..)
                        | PendingTlsEvent::SocketEnd(_)
                        | PendingTlsEvent::SocketWrote(..)
                        | PendingTlsEvent::SocketFinish(_)
                        | PendingTlsEvent::SocketLateWrite(_)
                        | PendingTlsEvent::HandleEnded(_)
                )
        })
        .map(|(_, event)| match event {
            PendingTlsEvent::ServerListening(_) => "listening".to_string(),
            PendingTlsEvent::ServerSecureConnection(_, socket) => format!("secure:{socket}"),
            PendingTlsEvent::ServerClose(_) => "server-close".to_string(),
            PendingTlsEvent::ServerError(_, message) => format!("server-error:{message}"),
            PendingTlsEvent::ServerTlsClientError(_, _, message, None) => {
                format!("tls-client-error:{message}")
            }
            PendingTlsEvent::ServerTlsClientError(_, _, message, Some(code)) => {
                format!("tls-client-error:{code}:{message}")
            }
            PendingTlsEvent::SocketData(_, bytes) => {
                format!("data:{}", String::from_utf8_lossy(bytes))
            }
            // The turn that `'end'` is heard in.
            PendingTlsEvent::SocketFlow(..) => "end".to_string(),
            PendingTlsEvent::SocketClose(_) => "close".to_string(),
            PendingTlsEvent::SocketGone(_) => "gone".to_string(),
            PendingTlsEvent::SocketError(_, SocketFailure::Net(syscall, code)) => {
                format!("error:{syscall} {code}")
            }
            PendingTlsEvent::SocketError(_, SocketFailure::Tls(message, _)) => {
                format!("error:{message}")
            }
            _ => unreachable!(),
        })
        .collect()
}

/// Turn the loop and deliver events until `done` says so, recording every
/// event seen. `react` may submit work (a write) in response to one. Every
/// socket reads from the start.
fn drive_until(
    seen: &mut Vec<String>,
    react: impl FnMut(&str),
    done: impl FnMut(&[String]) -> bool,
) {
    drive(seen, true, react, done);
}

fn drive(
    seen: &mut Vec<String>,
    reads: bool,
    mut react: impl FnMut(&str),
    mut done: impl FnMut(&[String]) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done(seen) {
        assert!(
            Instant::now() < deadline,
            "timed out; events so far: {seen:?}"
        );
        // A non-blocking turn: a bounded park returns at once after any TLS
        // event (it notifies the main thread, and only `js_wait_for_event`
        // consumes that), so it would spin without turning.
        perry_runtime::event_pump::js_loop_turn_bounded(0);
        perry_runtime::timer::js_event_loop_check_phase();
        std::thread::sleep(Duration::from_millis(1));
        let batch = snapshot_events();
        for id in batch
            .iter()
            .filter_map(|event| event.strip_prefix("secure:"))
        {
            if reads {
                flow::resume(id.parse().unwrap());
            }
        }
        // SAFETY: this test thread is the pump; no user closures are installed.
        unsafe {
            js_tls_process_pending();
        }
        for event in &batch {
            react(event);
        }
        seen.extend(batch);
    }
}

fn listening_server() -> (i64, u16) {
    listening_server_with(server_tls())
}

fn listening_server_with(tls: Arc<ServerTls>) -> (i64, u16) {
    listening_server_half_open(tls, false)
}

fn listening_server_half_open(tls: Arc<ServerTls>, allow_half_open: bool) -> (i64, u16) {
    let undefined = TAG_UNDEFINED_BITS as i64;
    // SAFETY: undefined options/callbacks are valid API arguments.
    let server = unsafe { js_tls_create_server(undefined, undefined) };
    {
        let mut servers = servers().lock().unwrap();
        let state = servers.get_mut(&server).unwrap();
        state.tls = tls;
        state.allow_half_open = allow_half_open;
    }
    // SAFETY: as above; `server` came from `js_tls_create_server`.
    unsafe { listen_server(server, &[0.0]) };
    let port = servers().lock().unwrap().get(&server).unwrap().bound_port;
    assert_ne!(
        port, 0,
        "the listener must be bound before listen() returns"
    );
    assert!(
        perry_runtime::turnloop_net::sink_installed(turnloop_server::SUBSYSTEM),
        "the TLS server's completion sink was never installed"
    );
    assert!(
        perry_runtime::turnloop_net::is_live(turnloop_server::tl_id(server)),
        "the listener is not a turnloop handle"
    );
    (server, port)
}

fn close_server(server: i64) {
    let undefined = TAG_UNDEFINED_BITS as i64;
    // SAFETY: `server` came from `js_tls_create_server`.
    unsafe { js_tls_server_close(server, undefined) };
    let mut seen = Vec::new();
    drive_until(
        &mut seen,
        |_| {},
        |_| !servers().lock().unwrap().contains_key(&server),
    );
}

#[test]
fn handshake_data_both_ways_and_close_notify_end_then_close() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();

    let client = std::thread::spawn(move || {
        let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let conn = rustls::ClientConnection::new(
            client_config(true),
            ServerName::try_from("localhost").unwrap(),
        )
        .unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        tls.write_all(b"hello").unwrap();
        tls.flush().unwrap();
        let mut reply = [0u8; 5];
        tls.read_exact(&mut reply).unwrap();
        let protocol = tls.conn.protocol_version();
        tls.conn.send_close_notify();
        tls.flush().unwrap();
        // The server answers our close_notify with its own: a clean EOF.
        let mut rest = Vec::new();
        let tail = tls.read_to_end(&mut rest);
        (reply, protocol, tail.map(|_| rest))
    });

    let mut seen = Vec::new();
    let mut socket_id = None;
    drive_until(
        &mut seen,
        |event| {
            if let Some(id) = event.strip_prefix("secure:") {
                socket_id = Some(id.parse::<i64>().unwrap());
            }
            if event == "data:hello" {
                turnloop_server::write(
                    socket_id.expect("data before secure"),
                    b"world".to_vec(),
                    1,
                );
            }
        },
        |seen| seen.iter().any(|e| e == "close"),
    );
    let (reply, protocol, tail) = client.join().unwrap();
    assert_eq!(&reply, b"world");
    assert!(protocol.is_some(), "the client never negotiated a protocol");
    assert_eq!(tail.unwrap(), Vec::<u8>::new(), "expected a clean TLS EOF");
    assert_eq!(
        seen,
        vec![
            "listening".to_string(),
            format!("secure:{}", socket_id.unwrap()),
            "data:hello".to_string(),
            "end".to_string(),
            "close".to_string(),
        ]
    );
    close_server(server);
}

/// The client ends first and keeps its TCP connection open to the last.
#[test]
fn the_write_side_outlives_the_clients_end() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    for allow_half_open in [false, true] {
        let (server, port) = listening_server_half_open(server_tls(), allow_half_open);
        let (closed, wait) = std::sync::mpsc::channel::<()>();
        let client = std::thread::spawn(move || {
            let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let name = ServerName::try_from("localhost").unwrap();
            let conn = rustls::ClientConnection::new(client_config(true), name).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, tcp);
            tls.write_all(b"hello").unwrap();
            tls.conn.send_close_notify();
            tls.flush().unwrap();
            let mut answer = Vec::new();
            tls.read_to_end(&mut answer).unwrap();
            let _ = wait.recv_timeout(Duration::from_secs(20));
            answer
        });
        let mut seen = Vec::new();
        let mut socket_id = 0;
        drive_until(
            &mut seen,
            |event| {
                if let Some(id) = event.strip_prefix("secure:") {
                    socket_id = id.parse().unwrap();
                }
                // `react` runs after the listeners of `'end'` would have.
                if event == "end" {
                    turnloop_server::end(socket_id, Some(vec![b'y'; 1_000_000]));
                }
            },
            |seen| seen.iter().any(|event| event == "close"),
        );
        closed.send(()).unwrap();
        let expected = if allow_half_open { 1_000_000 } else { 0 };
        assert_eq!(client.join().unwrap().len(), expected);
        assert_eq!(seen[2..], ["data:hello", "end", "close"]);
        close_server(server);
    }
}

/// What a socket nobody reads from keeps is bounded, and all of it arrives once
/// the program reads.
#[test]
fn an_unread_socket_leaves_the_rest_to_the_kernel() {
    const SENT: usize = 16 * 1024 * 1024;
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let sent = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let all_sent = sent.clone();
    let client = std::thread::spawn(move || {
        let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let conn = rustls::ClientConnection::new(client_config(true), name).unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        tls.write_all(&vec![b'x'; SENT]).unwrap();
        tls.conn.send_close_notify();
        tls.flush().unwrap();
        all_sent.store(true, std::sync::atomic::Ordering::Release);
        let _ = tls.read_to_end(&mut Vec::new());
    });
    let mut seen = Vec::new();
    let settled = Instant::now() + Duration::from_millis(500);
    drive(&mut seen, false, |_| {}, |_| Instant::now() > settled);
    let id = seen.iter().find_map(|event| event.strip_prefix("secure:"));
    let id: i64 = id.expect("no connection").parse().unwrap();
    let held = flow::property(id, "readableLength").unwrap() as usize;
    assert!((64 * 1024..1024 * 1024).contains(&held), "held {held}");
    assert!(!sent.load(std::sync::atomic::Ordering::Acquire));
    let received = |seen: &[String]| -> usize {
        let data = seen.iter().filter_map(|event| event.strip_prefix("data:"));
        data.map(str::len).sum()
    };
    flow::resume(id);
    drive(
        &mut seen,
        false,
        |_| {},
        |seen| seen.iter().any(|e| e == "close"),
    );
    assert_eq!(received(&seen), SENT);
    client.join().unwrap();
    close_server(server);
}

/// A program tests `writableEnded` before it writes; what it writes anyway
/// destroys the socket.
#[test]
fn an_accepted_socket_tells_that_its_write_side_ended() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let client = std::thread::spawn(move || {
        let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let conn = rustls::ClientConnection::new(client_config(true), name).unwrap();
        let _ = rustls::StreamOwned::new(conn, tcp).read_to_end(&mut Vec::new());
    });
    let mut seen = Vec::new();
    drive(
        &mut seen,
        false,
        |_| {},
        |seen| seen.iter().any(|e| e.starts_with("secure:")),
    );
    let id = seen.iter().find_map(|event| event.strip_prefix("secure:"));
    let id: i64 = id.unwrap().parse().unwrap();
    let is = |name: &str| JSValue::from_bits(flow::property(id, name).unwrap().to_bits()).as_bool();
    assert!(is("writable") && !is("writableEnded") && !is("destroyed"));
    unsafe { flow::dispatch(id, "end", &[]) };
    assert!(!is("writable") && is("writableEnded") && !is("destroyed"));
    unsafe { flow::dispatch(id, "write", &[boxed_text("late")]) };
    assert!(is("destroyed") && is("readableAborted"));
    drive(
        &mut seen,
        false,
        |_| {},
        |seen| seen.iter().any(|e| e == "close"),
    );
    client.join().unwrap();
    close_server(server);
}

fn boxed_text(text: &str) -> f64 {
    let text = perry_runtime::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    perry_runtime::value::js_nanbox_string(text as i64)
}

#[test]
fn a_rejected_certificate_is_a_tls_client_error_not_a_connection() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let client = std::thread::spawn(move || {
        let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let conn = rustls::ClientConnection::new(
            client_config(false),
            ServerName::try_from("localhost").unwrap(),
        )
        .unwrap();
        let mut tls = rustls::StreamOwned::new(conn, tcp);
        // Fails: the client does not trust the test CA and sends an alert.
        tls.write_all(b"x").and_then(|_| tls.flush()).is_err()
    });
    let mut seen = Vec::new();
    drive_until(
        &mut seen,
        |_| {},
        |seen| seen.iter().any(|e| e.starts_with("tls-client-error:")),
    );
    assert!(client.join().unwrap(), "the untrusting client connected");
    let error = seen
        .iter()
        .find(|e| e.starts_with("tls-client-error:"))
        .unwrap();
    assert!(
        error.starts_with("tls-client-error:") && error.contains(":tls handshake: "),
        "unexpected handshake error text: {error}"
    );
    assert!(!seen.iter().any(|e| e.starts_with("secure:")), "{seen:?}");
    close_server(server);
}

/// The test certificate, sent as a client's, is trusted only by a server whose
/// `ca` is its issuer.
#[test]
fn a_client_certificate_decides_between_a_connection_and_an_error() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let sent = |chain: &'static str| {
        let certs = CertificateDer::pem_slice_iter(chain.as_bytes())
            .map(Result::unwrap)
            .collect();
        let key = rustls::pki_types::PrivateKeyDer::from_pem_slice(CLIENT_KEY.as_bytes()).unwrap();
        let mut config = (*client_config(true)).clone();
        config.client_auth_cert_resolver = Arc::new(rustls::sign::SingleCertAndKey::from(
            rustls::sign::CertifiedKey::from_der(
                certs,
                key,
                &rustls::crypto::ring::default_provider(),
            )
            .unwrap(),
        ));
        Arc::new(config)
    };
    let no_peer_certificate =
        "tls-client-error:ERR_SSL_PEER_DID_NOT_RETURN_A_CERTIFICATE:tls handshake: ";
    for (ca, config, expected) in [
        (CLIENT_CA, sent(CLIENT_CERT), "secure:"),
        (
            TEST_CA,
            sent(CLIENT_CERT),
            "tls-client-error:ECONNRESET:socket hang up",
        ),
        (CLIENT_CA, client_config(true), no_peer_certificate),
    ] {
        let (server, port) = listening_server_with(
            ServerTls::new(ServerOptions {
                key: vec![TEST_KEY.into()],
                cert: vec![TEST_CERT.into()],
                ca: Some(vec![ca.into()]),
                request_cert: true,
                ..ServerOptions::default()
            })
            .unwrap(),
        );
        let client = std::thread::spawn(move || {
            let tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let name = ServerName::try_from("localhost").unwrap();
            let conn = rustls::ClientConnection::new(config, name).unwrap();
            let mut tls = rustls::StreamOwned::new(conn, tcp);
            let _ = tls.write_all(b"x").and_then(|_| tls.flush());
            let _ = tls.read(&mut [0; 1]);
            // A bare EOF behind data waits for a check phase, which this loop has not.
            tls.conn.send_close_notify();
            let _ = tls.flush();
        });
        let is_outcome =
            |event: &String| event.starts_with("secure:") || event.starts_with("tls-client-error:");
        let mut seen = Vec::new();
        drive_until(
            &mut seen,
            |event| {
                if let Some(id) = event.strip_prefix("secure:") {
                    turnloop_server::end(id.parse().unwrap(), None);
                }
            },
            |seen| seen.iter().any(is_outcome) && client.is_finished(),
        );
        client.join().unwrap();
        let outcomes: Vec<_> = seen.iter().filter(|event| is_outcome(event)).collect();
        assert!(
            outcomes.len() == 1 && outcomes[0].starts_with(expected),
            "{expected}: {seen:?}"
        );
        close_server(server);
    }
}

#[test]
fn plaintext_rejection_reports_error_and_closes_peer() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let client = std::thread::spawn(move || {
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        tcp.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
        tcp.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        tcp.read_to_end(&mut reply)
    });
    let mut seen = Vec::new();
    drive_until(&mut seen, |_| {}, |_| client.is_finished());
    let received = client
        .join()
        .unwrap()
        .expect("the rejected peer did not reach EOF");
    assert_eq!(
        received, 0,
        "plaintext peers must close without unread TLS alert bytes"
    );
    assert_eq!(
        seen.iter()
            .filter(|event| event.starts_with("tls-client-error:"))
            .count(),
        1,
        "a failed handshake must report exactly one TLS error: {seen:?}"
    );
    assert!(
        !seen.iter().any(|event| event.starts_with("secure:")),
        "{seen:?}"
    );
    close_server(server);
}

#[test]
fn malformed_record_after_client_hello_preserves_tls_alert() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let client = std::thread::spawn(move || {
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        tcp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let mut tls = rustls::ClientConnection::new(
            client_config(true),
            ServerName::try_from("localhost").unwrap(),
        )
        .unwrap();
        tls.write_tls(&mut tcp).unwrap();
        while tls.is_handshaking() {
            assert_ne!(tls.read_tls(&mut tcp).unwrap(), 0);
            tls.process_new_packets().unwrap();
        }
        // Do not send the client's Finished: the server is still handshaking,
        // but has selected a TLS protocol and must retain its fatal alert.
        tcp.write_all(b"GET / HTTP/1.0\r\n\r\n").unwrap();
        tcp.shutdown(std::net::Shutdown::Write).unwrap();
        let mut reply = Vec::new();
        tcp.read_to_end(&mut reply).unwrap();
        assert!(!reply.is_empty(), "a TLS peer must receive the fatal alert");
        tls.read_tls(&mut std::io::Cursor::new(reply)).unwrap();
        matches!(
            tls.process_new_packets(),
            Err(rustls::Error::AlertReceived(_))
        )
    });
    let mut seen = Vec::new();
    drive_until(&mut seen, |_| {}, |_| client.is_finished());
    assert!(
        client.join().unwrap(),
        "the TLS peer did not receive a fatal alert"
    );
    assert_eq!(
        seen.iter()
            .filter(|event| event.starts_with("tls-client-error:"))
            .count(),
        1,
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|event| event.starts_with("secure:")),
        "{seen:?}"
    );
    close_server(server);
}

#[test]
fn a_client_that_ends_mid_handshake_hung_up() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    drop(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap());
    let mut seen = Vec::new();
    drive_until(
        &mut seen,
        |_| {},
        |seen| seen.iter().any(|e| e.starts_with("tls-client-error:")),
    );
    assert!(
        seen.iter()
            .any(|e| e == "tls-client-error:ECONNRESET:socket hang up"),
        "{seen:?}"
    );
    close_server(server);
    assert_nothing_is_kept();
}

/// Bytes the loop refuses fail the connection: a later write must not report
/// them as sent.
#[test]
fn a_write_the_loop_refuses_fails_the_connection() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let client = std::thread::spawn(move || {
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let mut tls = rustls::ClientConnection::new(client_config(true), name).unwrap();
        while tls.is_handshaking() {
            tls.complete_io(&mut tcp).unwrap();
        }
        let _ = tcp.read_to_end(&mut Vec::new());
    });
    let mut seen = Vec::new();
    let mut sent = false;
    drive_until(
        &mut seen,
        |event| {
            if let Some(id) = event.strip_prefix("secure:") {
                let id = id.parse().unwrap();
                // A closing handle takes no write.
                perry_runtime::turnloop_net::close(turnloop_server::tl_id(id)).unwrap();
                turnloop_server::write(id, b"lost".to_vec(), 1);
                let pending = pending_events().lock().unwrap();
                sent = pending
                    .iter()
                    .any(|(_, event)| matches!(event, PendingTlsEvent::SocketWrote(..)));
            }
        },
        |seen| seen.iter().any(|e| e == "close"),
    );
    assert!(!sent, "the write was reported as sent");
    let errors = seen.iter().filter(|e| e.starts_with("error:")).count();
    assert_eq!(errors, 1, "{seen:?}");
    client.join().unwrap();
    close_server(server);
    assert_nothing_is_kept();
}

/// Neither the connection nor the socket a listener was given stays behind.
fn assert_nothing_is_kept() {
    drive_until(
        &mut Vec::new(),
        |_| {},
        |_| sockets().lock().unwrap().is_empty() && turnloop_server::connections() == 0,
    );
}

#[test]
fn a_client_that_resets_mid_handshake_is_reported() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server();
    let client = std::thread::spawn(move || {
        let mut tcp = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let name = ServerName::try_from("localhost").unwrap();
        let mut tls = rustls::ClientConnection::new(client_config(true), name).unwrap();
        tls.write_tls(&mut tcp).unwrap();
        // Closing with the server's answer unread sends a reset.
        tcp.peek(&mut [0]).unwrap();
    });
    let mut seen = Vec::new();
    drive_until(&mut seen, |_| {}, |seen| seen.iter().any(|e| e == "close"));
    assert!(
        seen.iter()
            .any(|e| e == "tls-client-error:ECONNRESET:read ECONNRESET"),
        "{seen:?}"
    );
    client.join().unwrap();
    close_server(server);
    assert_nothing_is_kept();
}

#[test]
fn a_silent_client_is_dropped_when_its_time_is_over() {
    let _owner = own_the_loop_and_the_tls_event_queue();
    let (server, port) = listening_server_with(server_tls_with(ServerOptions {
        handshake_timeout: Some(100.0),
        ..ServerOptions::default()
    }));
    let mut client = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(20)))
        .unwrap();
    let client = std::thread::spawn(move || {
        // A byte now and then does not buy more time.
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            if client.write_all(&[22]).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(30));
        }
        started.elapsed()
    });
    let mut seen = Vec::new();
    drive_until(
        &mut seen,
        |_| {},
        |seen| seen.iter().any(|e| e == "close") && client.is_finished(),
    );
    assert_eq!(
        seen[1..],
        [
            "tls-client-error:ERR_TLS_HANDSHAKE_TIMEOUT:TLS handshake timeout",
            "close"
        ]
    );
    assert!(client.join().unwrap() < Duration::from_secs(5));
    close_server(server);
    assert_nothing_is_kept();
}

/// The record of a server that `listen()` bound: kept while it listens, and
/// after `close()` released through the event queue once nothing names it.
#[test]
fn a_listening_servers_record_is_kept_until_it_is_closed_and_unnamed() {
    use perry_runtime::gc::{RuntimeHandleScope, js_gc_collect};
    use perry_runtime::object::handle_expando::{handle_expando_get, handle_expando_set};

    /// Two full collections: the first one ages an id that was just parked.
    fn collect() {
        js_gc_collect();
        js_gc_collect();
    }

    let _owner = own_the_loop_and_the_tls_event_queue();
    // Ids are retired here, so this thread is a mutator, as a program's is.
    perry_runtime::gc::gc_init();
    // SAFETY: installs the process-wide hooks; idempotent.
    unsafe { crate::common::dispatch::js_stdlib_init_dispatch() };
    let (server, _) = listening_server();
    handle_expando_set(server, "payload", 73.0);
    // Only the listening server's own state names it.
    collect();
    assert_eq!(handle_expando_get(server, "payload"), Some(73.0));

    let roots = RuntimeHandleScope::new();
    let named = roots.root_nanbox_f64(nanbox_handle(server));
    close_server(server);
    // The listener's own end is a later event.
    drive_until(
        &mut Vec::new(),
        |_| {},
        |_| !turnloop_server::is_open(server) && pending_events().lock().unwrap().is_empty(),
    );
    collect();
    assert_eq!(handle_expando_get(server, "payload"), Some(73.0));

    // Another server listens, and has nothing of the first one.
    let (second, _) = listening_server();
    assert_ne!(second, server);
    assert_eq!(handle_expando_get(second, "payload"), None);
    close_server(second);

    named.set_nanbox_f64(undefined());
    collect();
    assert!(
        !crate::common::handle::handle_exists(server),
        "closed={} open={} queued={}",
        is_closed_tls_handle(server),
        turnloop_server::is_open(server),
        pending_events().lock().unwrap().len()
    );
}
