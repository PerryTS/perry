//! A request is dispatched once its head is decoded and the input holds no
//! more of its body; the rest goes to the connection's feed, and the next
//! message waits for that body's end.

use super::body_delivery::INPUT_HIGH_WATER;
use super::*;

fn conn() -> Conn {
    Conn {
        server: ServerOwner::Legacy(0),
        peer_address: String::new(),
        peer_port: 0,
        decoder: request_decoder(limits::MAX_HEADER_SIZE),
        max_header_size: limits::MAX_HEADER_SIZE,
        input: Vec::new(),
        input_stopped: false,
        building: None,
        feed: None,
        clock: Clock::Off,
        receipt_start: Instant::now(),
        next_check: Instant::now(),
        active: None,
        seq: 0,
        requests: 0,
        idle_close_ms: 0,
        idle_heard: false,
        idle_replaced: false,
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
fn expect_means_something_only_in_http_1_1() {
    let mut c = conn();
    let step = receive(
        &mut c,
        b"POST / HTTP/1.0\r\nExpect: 100-continue\r\nContent-Length: 3\r\n\r\n",
    );
    assert!(
        matches!(step, Step::Dispatch(_, _, false)),
        "HTTP/1.0 has no 100 Continue"
    );

    let of = |version, values: &[&str]| {
        let line = |value: &&str| ("Expect".to_string(), value.to_string());
        Expect::of(version, &values.iter().map(line).collect::<Vec<_>>())
    };
    assert_eq!(of(1, &[]), Expect::Nothing);
    for values in [
        &["100-Continue"][..],
        &["a, 100-continue;q=1"],
        &["x-100-continue"],
        &["\u{e9}100-continue"],
        &["100-continued 100-continue"],
        &["100-continue", "other"],
        &["other", "100-continue"],
    ] {
        assert_eq!(of(1, values), Expect::Continue, "{values:?}");
        assert_eq!(of(0, values), Expect::Nothing, "{values:?}");
    }
    for values in [
        &["other"][..],
        &[""],
        &["x100-continue"],
        &["100-continued"],
        &["100-continue_"],
        &["100-", "continue"],
    ] {
        assert_eq!(of(1, values), Expect::Other, "{values:?}");
        assert_eq!(of(0, values), Expect::Nothing, "{values:?}");
    }
}

#[test]
fn an_upgrade_or_connect_waits_for_its_end() {
    let building = |method: &str, upgrade: bool| Building {
        method: method.to_string(),
        url: "/".to_string(),
        raw_headers: Vec::new(),
        body: Vec::new(),
        trailers: Vec::new(),
        version: 1,
        expect: Expect::Nothing,
        continue_sent: false,
        connection: None,
        upgrade,
        websocket: false,
        body_limit: None,
        hostless: false,
    };
    assert!(streams(&building("POST", false)));
    assert!(!streams(&building("GET", true)));
    assert!(!streams(&building("CONNECT", false)));
}

/// `Bun.serve` hands its handler a finished `Request`: the head waits for the
/// whole body, which may not pass `maxRequestBodySize`.
#[test]
fn a_bun_server_dispatches_a_complete_body_within_its_limit() {
    let mut server = crate::server::http_server::HttpServer::with_handler(0);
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
    // Not even an upgrade that expects something is handed over at its head.
    let mut c = bun();
    let head = b"POST / HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: other\r\n\
        Expect: other\r\nContent-Length: 5\r\n\r\n";
    assert!(matches!(receive(&mut c, head), Step::Idle));
    assert_eq!(
        dispatched(receive(&mut c, b"abcde")),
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

fn lines(trailers: &[(String, String)]) -> Vec<(&str, &str)> {
    let lines = trailers.iter();
    lines.map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

/// The trailers leave with the body they follow, whole or fed, under the names
/// of the wire. The next request has none of them.
#[test]
fn trailers_follow_the_body_of_their_request() {
    let head = "POST / HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\n\r\n";
    let whole = format!("{head}2\r\nab\r\n0\r\nX-T: 1\r\nx-t: 2\r\n\r\n");
    let Step::Dispatch(_, message, _) = receive(&mut conn(), whole.as_bytes()) else {
        panic!("expected a dispatch");
    };
    assert_eq!(lines(&message.trailers), [("X-T", "1"), ("x-t", "2")]);

    let mut c = conn();
    let step = receive(&mut c, format!("{head}2\r\nab\r\n").as_bytes());
    let Step::Dispatch(_, message, _) = step else {
        panic!("expected a dispatch");
    };
    assert!(message.body_open && message.trailers.is_empty());
    assert!(matches!(receive(&mut c, b"0\r\nX-T: "), Step::Idle));
    assert!(matches!(receive(&mut c, b"1\r\n\r\n"), Step::BodyEnded));
    assert_eq!(lines(&c.feed.take().unwrap().trailers), [("X-T", "1")]);
}

/// Only a head that takes the connection over may lack a `Host`, and nobody
/// sees the one made up for the decoder.
#[test]
fn a_head_without_host_is_refused_unless_it_tunnels() {
    let connect = b"CONNECT a:1 HTTP/1.1\r\nX-A: b\r\n\r\nhi";
    let mut c = conn();
    let Step::Upgrade(building) = receive(&mut c, connect) else {
        panic!("expected a tunnel");
    };
    assert_eq!(lines(&building.raw_headers), [("X-A", "b")]);
    assert_eq!(c.input, b"hi");

    for refused in [
        "GET / HTTP/1.1\r\n\r\n",
        "GET / HTTP/1.1\r\nX: Host: a\r\n\r\n",
        "GET / HTTP/1.1\r\nConnection: upgrade\r\nUpgrade: x\r\n\r\n",
        "GET / HTTP/1.1\r\nHost: a\r\nhost: b\r\n\r\n",
        "GET / HTTP/1.1\r\nHost:\r\nhost: b\r\n\r\n",
        "GET / HTTP/1.1\r\nHost:\r\n\r\n",
        "GET / HTTP/1.1\r\nHost:  \r\nX-A: b\r\n\r\n",
        "CONNECT a:1 HTTP/1.1\r\nHost: \r\n\r\n",
        "CONNECT a:1 HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n",
    ] {
        let Step::Failed(error) = receive(&mut conn(), refused.as_bytes()) else {
            panic!("expected {refused:?} to be refused");
        };
        assert_eq!(error.message, client_error::ONE_HOST);
    }
}

/// A limit the program assigns to an `allowHTTP1` server reaches its HTTP/1
/// connections.
#[test]
fn an_http2_server_keeps_the_limits_of_its_http1_connections() {
    use crate::server::http2_server::{Http2SecureServer, set_http1_limit};
    let server = perry_ffi::register_handle(Http2SecureServer {
        tls_config: None,
        tls_callbacks: [f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()); 2],
        plaintext: false,
        base: crate::server::http_server::HttpServer::with_handler(0),
        settings: Default::default(),
        settings_error: f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
        allow_http1: true,
        budget: Default::default(),
        origins: Vec::new(),
    });
    assert!(set_http1_limit(server, "maxRequestsPerSocket", 2.0));
    assert!(set_http1_limit(server, "keepAliveTimeout", 7_000.0));
    assert!(!set_http1_limit(server, "other", 2.0));
    let limits = limits::registry_request_limits(server);
    assert_eq!(limits.request_limit, 2.0);
    assert_eq!(limits.keep_alive_timeout, 7_000.0);
    assert!(perry_ffi::drop_handle(server));
    assert!(!set_http1_limit(server, "maxRequestsPerSocket", 2.0));
}

/// The bytes behind a request that is being answered wait undecoded; past the
/// high-water mark the socket must stop, and it restarts once they are taken.
#[test]
fn input_behind_an_open_exchange_asks_the_socket_to_stop() {
    let get = b"GET / HTTP/1.1\r\nHost: x\r\n\r\n";
    let mut c = conn();
    assert_eq!(dispatched(receive(&mut c, get)), (false, Vec::new()));
    let head = format!(
        "POST /next HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n",
        4 * INPUT_HIGH_WATER
    );
    let turn = feed_step(&mut c, head.as_bytes()).expect("a turn");
    assert!(matches!(turn.step, Step::Idle) && !turn.input_due);
    let turn = feed_step(&mut c, &vec![b'x'; INPUT_HIGH_WATER]).expect("a turn");
    assert!(matches!(turn.step, Step::Idle) && turn.input_due);
    c.input_stopped = true;
    assert!(!turn_of(&c, Step::Idle).input_due, "already stopped");
    // The response is out: the next request takes the input into its feed.
    c.paused = false;
    c.decoder.reset().expect("a reusable decoder");
    let turn = decode_turn(&mut c);
    assert!(matches!(turn.step, Step::Dispatch(..)) && turn.input_due);
    assert!(c.input.is_empty() && c.input.capacity() <= INPUT_HIGH_WATER);
    assert_eq!(fed(&c).0.len(), INPUT_HIGH_WATER);
}

/// Many small pipelined requests keep the read stopped until they are down to
/// the mark, and are decoded one at a time in order.
#[test]
fn small_pipelined_requests_are_decoded_in_order_from_a_full_input() {
    let mut c = conn();
    let mut pipeline = Vec::new();
    let mut sent = 0;
    while pipeline.len() < 2 * INPUT_HIGH_WATER {
        pipeline.extend_from_slice(format!("GET /{sent} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes());
        sent += 1;
    }
    let mut step = receive(&mut c, &pipeline);
    for expected in 0..sent {
        match step {
            Step::Dispatch(_, message, _) => assert_eq!(message.url, format!("/{expected}")),
            _ => panic!("request {expected} was not dispatched"),
        }
        assert_eq!(c.input_full(), c.input.len() >= INPUT_HIGH_WATER);
        assert!(matches!(decode_step(&mut c), Step::Idle), "one at a time");
        c.active = None;
        c.paused = false;
        c.decoder.reset().expect("a reusable decoder");
        step = decode_step(&mut c);
    }
    assert!(matches!(step, Step::Idle) && c.input.is_empty() && !c.input_full());
}

/// The peer gets the end of a body with its last chunk, in one write.
#[test]
fn the_last_chunk_and_the_end_marker_are_one_buffer() {
    let mut c = conn();
    dispatched(receive(&mut c, b"GET / HTTP/1.1\r\nHost: x\r\n\r\n"));
    let mut end = |framing, last: &[u8], trailers: &[(String, String)]| {
        let active = c.active.as_mut().unwrap();
        active.encoder = wire::encode_head(200, None, &[], framing).unwrap().encoder;
        active.pending_head = b"HEAD".to_vec();
        end_of_body(active, last, trailers)
    };
    let trailer = [("X-T".to_string(), "1".to_string())];
    assert_eq!(
        end(Framing::Chunked, b"last", &trailer),
        b"HEAD4\r\nlast\r\n0\r\nX-T: 1\r\n\r\n"
    );
    assert_eq!(end(Framing::Chunked, b"", &[]), b"HEAD0\r\n\r\n");
    assert_eq!(end(Framing::NoBody, b"", &[]), b"HEAD");
}

/// `res.shouldKeepAlive` can give up the connection, and not win back one the
/// request gave up: the decoder takes no further request, so the head must not
/// promise it.
#[test]
fn should_keep_alive_only_gives_the_connection_up() {
    use crate::server::response::{FirstChunk, RemovedHeaders};
    for (request, asked, kept) in [
        ("GET / HTTP/1.1\r\nHost: a\r\n\r\n", Some(true), true),
        ("GET / HTTP/1.1\r\nHost: a\r\n\r\n", Some(false), false),
        (
            "GET / HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n",
            Some(true),
            false,
        ),
        ("GET / HTTP/1.0\r\n\r\n", Some(true), false),
        (
            "GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
            Some(true),
            true,
        ),
        (
            "GET / HTTP/1.0\r\nConnection: keep-alive\r\n\r\n",
            None,
            true,
        ),
    ] {
        let mut c = conn();
        dispatched(receive(&mut c, request.as_bytes()));
        let mut shape = ResponseShape {
            status: 200,
            status_message: None,
            headers: vec![("Content-Length".into(), "1".into())],
            trailers: Vec::new(),
            body: Vec::new(),
            auto_content_length: false,
            removed: RemovedHeaders::default(),
            should_keep_alive: asked,
            first: FirstChunk::Other,
        };
        prepare_headers(&mut c, &mut shape);
        let mut fields = shape.headers.iter();
        let connection = fields.find(|(name, _)| name == "Connection").unwrap();
        let expected = if kept { "keep-alive" } else { "close" };
        assert_eq!(connection.1, expected, "{request:?} {asked:?}");
        assert_eq!(c.active.unwrap().keep_alive, kept, "{request:?} {asked:?}");
    }
}
