//! A request is dispatched once its head is decoded and the input holds no
//! more of its body; the rest goes to the connection's feed, and the next
//! message waits for that body's end.

use super::*;

fn conn() -> Conn {
    Conn {
        server: ServerOwner::Legacy(0),
        peer_address: String::new(),
        peer_port: 0,
        decoder: http1::Decoder::new(http1::Mode::Request, Default::default()),
        input: Vec::new(),
        building: None,
        feed: None,
        clock: Clock::Off,
        receipt_start: Instant::now(),
        next_check: Instant::now(),
        active: None,
        seq: 0,
        requests: 0,
        idle_close_ms: 0,
        keep_alive_timeout_ms: 5_000.0,
        max_requests: 0.0,
        at_limit: false,
        callback_threw: None,
        paused: false,
        read_eof: false,
        eof_deferred: false,
        closing: false,
        write_shut: false,
        destroyed: false,
        secure: false,
        handshaking: false,
        websocket: false,
    }
}

fn receive(c: &mut Conn, bytes: &[u8]) -> Step {
    c.input.extend_from_slice(bytes);
    decode_step(c)
}

/// The dispatched request's `(body_open, body)`.
fn dispatched(step: Step) -> (bool, Vec<u8>) {
    match step {
        Step::Dispatch(_, message, _) => (message.body_open, message.body),
        _ => panic!("expected a dispatch"),
    }
}

fn fed(c: &Conn) -> (Vec<u8>, bool) {
    let feed = c.feed.as_ref().expect("a feed");
    (feed.bytes.clone(), feed.ended)
}

#[test]
fn a_head_whose_body_is_still_arriving_dispatches_at_once() {
    let mut c = conn();
    let step = receive(
        &mut c,
        b"POST /up HTTP/1.1\r\nHost: x\r\nContent-Length: 100000\r\n\r\nab",
    );
    assert_eq!(dispatched(step), (true, Vec::new()));
    assert_eq!(fed(&c), (b"ab".to_vec(), false));
    assert!(c.paused, "the next message waits for this exchange");
    assert!(matches!(receive(&mut c, b"cde"), Step::Idle));
    assert_eq!(fed(&c), (b"abcde".to_vec(), false));
}

#[test]
fn a_body_that_arrived_with_its_head_dispatches_whole() {
    let mut c = conn();
    let step = receive(
        &mut c,
        b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello",
    );
    assert_eq!(dispatched(step), (false, b"hello".to_vec()));
    assert!(c.feed.is_none());
    let step = receive(&mut conn(), b"GET / HTTP/1.1\r\nHost: x\r\n\r\n");
    assert_eq!(dispatched(step), (false, Vec::new()));
}

#[test]
fn a_streamed_body_ends_before_the_next_pipelined_request_is_decoded() {
    let mut c = conn();
    let step = receive(
        &mut c,
        b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 4\r\n\r\nab",
    );
    assert_eq!(dispatched(step), (true, Vec::new()));
    let next = b"GET /next HTTP/1.1\r\nHost: x\r\n\r\n";
    let mut rest = b"cd".to_vec();
    rest.extend_from_slice(next);
    assert!(matches!(receive(&mut c, &rest), Step::BodyEnded));
    assert_eq!(fed(&c), (b"abcd".to_vec(), true));
    assert!(matches!(decode_step(&mut c), Step::Idle));
    assert_eq!(c.input, next, "the pipelined request is still undecoded");
}

#[test]
fn a_chunked_body_streams_chunk_by_chunk() {
    let mut c = conn();
    let step = receive(
        &mut c,
        b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3\r\none\r\n",
    );
    assert_eq!(dispatched(step), (true, Vec::new()));
    assert_eq!(fed(&c), (b"one".to_vec(), false));
    assert!(matches!(
        receive(&mut c, b"3\r\ntwo\r\n0\r\n\r\n"),
        Step::BodyEnded
    ));
    assert_eq!(fed(&c), (b"onetwo".to_vec(), true));
}

#[test]
fn a_client_awaiting_100_continue_is_answered_then_dispatched_without_a_body() {
    let mut c = conn();
    let step = receive(
        &mut c,
        b"POST / HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 3\r\n\r\n",
    );
    assert!(matches!(step, Step::Continue));
    assert_eq!(dispatched(decode_step(&mut c)), (true, Vec::new()));
    assert!(matches!(receive(&mut c, b"abc"), Step::BodyEnded));
    assert_eq!(fed(&c), (b"abc".to_vec(), true));
}

#[test]
fn an_upgrade_or_connect_waits_for_its_end() {
    let building = |method: &str, upgrade: bool| Building {
        method: method.to_string(),
        url: "/".to_string(),
        raw_headers: Vec::new(),
        body: Vec::new(),
        version: 1,
        expects_continue: false,
        continue_sent: false,
        connection: None,
        upgrade,
        websocket: false,
        body_limit: None,
    };
    assert!(streams(&building("POST", false)));
    assert!(!streams(&building("GET", true)));
    assert!(!streams(&building("CONNECT", false)));
}

/// `Bun.serve` hands its handler a finished `Request`: the head waits for the
/// whole body, which may not pass `maxRequestBodySize`.
#[test]
fn a_bun_server_dispatches_a_complete_body_within_its_limit() {
    let mut server = crate::server::server::HttpServer::with_handler(0);
    server.bun_body_limit = Some(5);
    let server = perry_ffi::register_handle(server);
    let bun = || Conn {
        server: ServerOwner::Legacy(server),
        ..conn()
    };
    let mut c = bun();
    let head = b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nab";
    assert!(matches!(receive(&mut c, head), Step::Idle));
    assert_eq!(
        dispatched(receive(&mut c, b"cde")),
        (false, b"abcde".to_vec())
    );

    let get = b"GET / HTTP/1.1\r\nHost: x\r\n\r\n";
    assert_eq!(dispatched(receive(&mut bun(), get)), (false, Vec::new()));

    let head = b"POST / HTTP/1.1\r\nHost: x\r\nContent-Length: 6\r\n\r\n";
    assert!(matches!(receive(&mut bun(), head), Step::TooLarge));
    let mut c = bun();
    let head = b"POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n";
    assert!(matches!(receive(&mut c, head), Step::Idle));
    assert!(matches!(receive(&mut c, b"3\r\ndef\r\n"), Step::TooLarge));
    perry_ffi::drop_handle(server);
}
