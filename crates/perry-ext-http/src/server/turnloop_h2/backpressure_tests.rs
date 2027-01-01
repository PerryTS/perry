//! Exercise compat writes with a stream held above its flow-control watermark.
//! The fixture deliberately has no socket/core: all written bytes remain in
//! the real stream outbox, while the socket queue reports zero.
use super::*;
use crate::server::{http_server, response};
use perry_ffi::{get_handle, get_handle_mut, register_handle};

fn connection(id: i64) -> H2Conn {
    H2Conn {
        wire: Vec::new(),
        deadline: None,
        id,
        role: Role::Server,
        server_handle: 0,
        // Zero: every glue call this module makes returns early on it, so a
        // pre-scan test touches no handle registry.
        session_handle: 0,
        core: None,
        input: Vec::new(),
        streams: Vec::new(),
        secure: false,
        handshaking: false,
        connecting: false,
        client_tls: None,
        tls_session: None,
        alpn: None,
        peer_address: String::new(),
        peer_port: 0,
        first_address: None,
        failed_attempts: Vec::new(),
        single_family: None,
        timer: Timer::None,
        draining: false,
        closing: false,
        read_eof: false,
        destroyed: false,
        shutdown_due: false,
        last_pending: 0,
        last_peer: 0,
        last_own: 0,
        said_goodbye: false,
        said_farewell: false,
        leaving: Default::default(),
        idle: Default::default(),
        goaway_last: u32::MAX,
        allow_http1: false,
        settings: Http2SettingsState::default(),
        preface_done: true,
        core_settings_acked: false,
        owed_settings_acks: 0,
        opening: Vec::new(),
        goaway_opaque: Vec::new(),
        peer_settings: None,
        pending_controls: Vec::new(),
        traffic: [0; 2],
        budget: Default::default(),
        acks: Default::default(),
        window: Default::default(),
        broken: None,
        file_reads: Default::default(),
    }
}

struct Fixture {
    conn: i64,
    response: i64,
    session: i64,
}
impl Fixture {
    fn new() -> Self {
        let conn = perry_ffi::reserve_handle_id();
        let mut connection = connection(conn);
        connection
            .streams
            .push(super::super::stream::H2Stream::new(1));
        insert(connection);
        let mut response = response::ServerResponse::new();
        let session = crate::server::http2_server::register_turnloop_server_session(
            0,
            f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits()),
            0,
            false,
            "h2c",
            Http2SettingsState::default(),
        );
        get_handle_mut::<crate::server::http2_server::Http2SessionHandle>(session)
            .unwrap()
            .turnloop_conn = conn;
        response.turnloop = Some((
            crate::server::turnloop_route::ResponseConnection::H2Session(session),
            1,
        ));
        response.turnloop_streaming = true;
        Self {
            conn,
            session,
            response: register_handle(response),
        }
    }
    fn queued(&self) -> usize {
        peek(self.conn, |c| c.streams[0].outbox.len()).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        perry_ffi::drop_handle(self.session);
        forget(self.conn);
        perry_ffi::free_handle_id(self.conn);
        perry_ffi::drop_handle(self.response);
    }
}

#[test]
fn accepted_http2_backpressure_never_duplicates_the_body() {
    let f = Fixture::new();
    let data = vec![0x61; 64 * 1024];
    let chunk = perry_ffi::alloc_buffer(&data);
    let value = f64::from_bits(0x7ffd_0000_0000_0000 | chunk as u64);
    assert_eq!(response::js_node_http_res_write(f.response, value), 0);
    assert_eq!(f.queued(), data.len());
    let sr = get_handle::<response::ServerResponse>(f.response).unwrap();
    assert!(
        sr.buffered_body.is_empty(),
        "accepted bytes must not be buffered again"
    );
    assert!(sr.needs_drain);
}

#[test]
fn http2_drain_waits_for_stream_outbox_not_just_socket_queue() {
    let f = Fixture::new();
    with_owned(f.conn, |c| c.streams[0].outbox.push(&[0; 64 * 1024]));
    let sr = get_handle_mut::<response::ServerResponse>(f.response).unwrap();
    sr.needs_drain = true;
    // Listener ids are only collected here, never invoked.
    sr.once_listeners.insert("drain".into(), vec![123]);
    assert!(response::take_drain_listeners_if_ready(f.response).is_empty());
    assert!(
        get_handle::<response::ServerResponse>(f.response)
            .unwrap()
            .needs_drain
    );
    with_owned(f.conn, |c| c.streams[0].outbox = Default::default());
    assert_eq!(
        response::take_drain_listeners_if_ready(f.response),
        vec![123]
    );
    assert!(response::take_drain_listeners_if_ready(f.response).is_empty());
}

/// Another stream can fill the connection between the drain and its event. The
/// writer then waits for the next drain, or it never writes again.
#[test]
fn a_drain_that_comes_too_late_is_asked_for_again() {
    let f = Fixture::new();
    let stream = crate::server::http2_server::register_turnloop_stream_handle(f.session, f.conn, 1);
    crate::server::http2_server::server_stream::attach_exchange(stream, 0, f.response, false);
    get_handle_mut::<response::ServerResponse>(f.response)
        .unwrap()
        .needs_drain = true;
    with_owned(f.conn, |c| {
        c.streams[0].blocked = true;
        super::super::stream::announce_drains(c);
        assert!(!c.streams[0].blocked);
        c.streams[0].outbox.push(&[0; 64 * 1024]);
    });
    crate::server::http2_server::server_stream::drained(stream);
    assert_eq!(peek(f.conn, |c| c.streams[0].blocked), Some(true));
    perry_ffi::drop_handle(stream);
}

/// A write callback waits for the last byte of its own write, and is asked for
/// once.
#[test]
fn a_write_callback_waits_for_its_own_bytes() {
    use super::super::stream::{await_sent, has_unsent, mark_write, pump_outbox};
    let f = Fixture::new();
    let target = Target::Client(f.conn);
    mark_write(target, 1);
    assert_eq!(await_sent(target, 1), None, "nothing to wait for");
    with_owned(f.conn, |c| {
        c.streams[0].headers_sent = true;
        c.streams[0].outbox.push(&[0; 10]);
    });
    mark_write(target, 1);
    with_owned(f.conn, |c| c.streams[0].outbox.push(&[0; 20]));
    mark_write(target, 1);
    assert!(has_unsent(target, 1));
    assert_eq!(await_sent(target, 1), Some(2));
    with_owned(f.conn, |c| {
        pump_outbox(c);
        assert!(c.streams[0].owes_sent, "the peer took nothing");
        c.streams[0].outbox.consume(10);
        c.streams[0].sent = 10;
        pump_outbox(c);
        assert!(!c.streams[0].owes_sent, "the first write left");
    });
    assert_eq!(await_sent(target, 1), Some(1));
    with_owned(f.conn, |c| {
        c.streams[0].outbox = Default::default();
        c.streams[0].sent = 30;
        pump_outbox(c);
        assert!(!c.streams[0].owes_sent && c.streams[0].unsent_writes.is_empty());
    });
    assert_eq!(await_sent(target, 1), None);
}

/// A piece of the file is read once the last one is almost gone, also when the
/// program closed its own descriptor.
#[test]
fn a_file_is_read_a_piece_at_a_time() {
    use super::super::file_body::{read_files, send_file};
    const SIZE: usize = 200_000;
    let f = Fixture::new();
    let path = std::env::temp_dir().join(format!("perry-h2-file-{}", std::process::id()));
    std::fs::write(&path, vec![7; SIZE]).unwrap();
    let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    let name = crate::server::http2_server::string_value(path.to_str().unwrap());
    let fd = perry_runtime::fs::js_fs_open_sync(name, undefined, undefined);
    let source = perry_ffi::file::FileReader::new(fd);
    perry_runtime::fs::js_fs_close_sync(fd);
    assert!(perry_ffi::file::FileReader::new(fd).is_none());
    let target = Target::Client(f.conn);
    send_file(target, 1, source, Some(0), None);
    let mut sent = 0;
    assert_eq!(f.queued(), 64 * 1024, "one piece, and no more");
    while !peek(f.conn, |c| c.streams[0].outbox_end).unwrap() {
        let queued = f.queued();
        read_files(target);
        assert_eq!(f.queued(), queued, "there is no room yet");
        with_owned(f.conn, |c| c.streams[0].outbox.consume(queued));
        sent += queued;
        read_files(target);
        assert!(f.queued() <= 64 * 1024);
    }
    assert_eq!(sent + f.queued(), SIZE);
    assert!(peek(f.conn, |c| c.streams[0].file.is_none()).unwrap());
    std::fs::remove_file(path).unwrap();
}

/// The pool of these tests refuses every job, so the read is due on the thread
/// that runs the program. It would wait there for a writer that never comes.
#[cfg(unix)]
#[test]
fn a_pipe_is_not_read_on_the_thread_of_the_program() {
    use std::os::fd::IntoRawFd;
    let f = Fixture::new();
    let (reader, writer) = std::io::pipe().unwrap();
    let path = std::path::PathBuf::from(format!("/dev/fd/{}", reader.into_raw_fd()));
    let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    let name = crate::server::http2_server::string_value(path.to_str().unwrap());
    let fd = perry_runtime::fs::js_fs_open_sync(name, undefined, undefined);
    let source = perry_ffi::file::FileReader::new(fd).unwrap();
    assert!(source.may_wait());
    super::super::file_body::send_file(Target::Client(f.conn), 1, Some(source), None, None);
    assert!(peek(f.conn, |c| c.streams.iter().all(|it| it.file.is_none())).unwrap());
    perry_runtime::fs::js_fs_close_sync(fd);
    drop(writer);
}

/// One pass reads for four streams at most, and the next goes on after them. A
/// stream that its head ended reads nothing.
#[test]
fn the_files_of_a_connection_take_turns() {
    use super::super::file_body::{FileBody, next_pieces};
    use super::super::stream::H2Stream;
    let f = Fixture::new();
    let path = std::env::temp_dir().join(format!("perry-h2-turns-{}", std::process::id()));
    std::fs::write(&path, "text").unwrap();
    let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
    let name = crate::server::http2_server::string_value(path.to_str().unwrap());
    let fd = perry_runtime::fs::js_fs_open_sync(name, undefined, undefined);
    let source = || perry_ffi::file::FileReader::new(fd).unwrap();
    with_owned(f.conn, |c| c.streams[0].local_end = true);
    let target = Target::Client(f.conn);
    super::super::file_body::send_file(target, 1, Some(source()), Some(0), None);
    assert!(peek(f.conn, |c| c.streams[0].file.is_none()).unwrap());
    let turns = with_owned(f.conn, |c| {
        c.streams.clear();
        for id in [3, 5, 7, 9, 11, 13] {
            let mut stream = H2Stream::new(id);
            stream.file = Some(FileBody::new(source(), Some(0), None));
            c.streams.push(stream);
        }
        let mut turn = || next_pieces(c).iter().map(|it| it.h2_id).collect::<Vec<_>>();
        let turns = [turn(), turn()];
        // Two of them end during their reads, which still count.
        c.streams.drain(..2);
        c.file_reads.under_way -= 64 * 1024;
        [
            turns.concat(),
            next_pieces(c).iter().map(|it| it.h2_id).collect(),
        ]
    });
    assert_eq!(turns.unwrap(), [vec![3, 5, 7, 9], vec![11]]);
    perry_runtime::fs::js_fs_close_sync(fd);
    std::fs::remove_file(path).unwrap();
}

/// The program names the trailers when the last byte left, not when it ended the
/// body, and is asked once.
#[test]
fn a_stream_asks_for_its_trailers_once_its_body_left() {
    use super::super::stream::pump_outbox;
    let f = Fixture::new();
    with_owned(f.conn, |c| {
        c.streams[0].headers_sent = true;
        c.streams[0].awaits_trailers = true;
        pump_outbox(c);
        assert!(!c.streams[0].trailers_asked, "the body is open");
        c.streams[0].outbox.push(&[0; 10]);
        c.streams[0].outbox_end = true;
        pump_outbox(c);
        assert!(!c.streams[0].trailers_asked && c.streams[0].stalled);
        c.streams[0].outbox.consume(10);
        pump_outbox(c);
        assert!(c.streams[0].trailers_asked && !c.streams[0].local_end);
    });
}

/// Node's compat response has no `destroyed`, so no parity case can see it.
#[test]
fn a_response_destroyed_after_its_end_says_so() {
    let f = Fixture::new();
    let sr = get_handle_mut::<response::ServerResponse>(f.response).unwrap();
    sr.http2_compat = true;
    sr.writable_ended = true;
    let destroy = crate::server::http2_server::server_stream::destroy_response;
    assert!(destroy(f.response, &[]));
    assert!(response::response_destroyed(f.response));
}

#[test]
fn http2_compat_pump_keeps_unfinished_response_alive() {
    let f = Fixture::new();
    let request = register_handle(String::from("request fixture"));
    let server_handle = register_handle(http_server::HttpServer::with_handler(0));
    let pending = http_server::HttpPendingRequest {
        exchange_slot: None,
        server_handle,
        request: crate::server::request::handle_to_pointer_f64(request),
        response: crate::server::request::handle_to_pointer_f64(f.response),
        route: None,
        h2_stream_handle: 0,
        h2_stream_headers: Vec::new(),
        hostless: false,
        expect: crate::server::http_server::Expect::Nothing,
    };
    crate::server::http2_server::process_pending_h2(pending);
    assert!(
        get_handle::<response::ServerResponse>(f.response).is_some(),
        "a drain-driven producer must retain its response"
    );
    assert!(get_handle::<String>(request).is_some());
    assert!(http_server::has_in_flight_requests());
    get_handle_mut::<response::ServerResponse>(f.response)
        .unwrap()
        .writable_ended = true;
    http_server::reap_in_flight_requests();
    assert!(get_handle::<response::ServerResponse>(f.response).is_none());
    assert!(get_handle::<String>(request).is_none());
    perry_ffi::drop_handle(server_handle);
}

/// Answered with its body still in the outbox, the pair is retired while the
/// transport stream lives: a later reset must not abort whoever has the id now.
#[test]
fn a_retired_pair_is_named_by_neither_the_transport_nor_the_stream() {
    let f = Fixture::new();
    let request = register_handle(String::from("request fixture"));
    let stream = crate::server::http2_server::register_turnloop_stream_handle(f.session, f.conn, 1);
    with_owned(f.conn, |c| c.streams[0].request_handle = request);
    crate::server::http2_server::server_stream::attach_exchange(stream, request, f.response, false);
    get_handle_mut::<response::ServerResponse>(f.response)
        .unwrap()
        .writable_ended = true;
    crate::server::http2_server::server_stream::detach_exchange(f.response);
    let exchange = get_handle::<crate::server::http2_server::Http2StreamHandle>(stream)
        .and_then(|s| s.exchange)
        .unwrap();
    assert_eq!((exchange.request, exchange.response), (0, 0));
    crate::server::turnloop_serve::take_aborted();
    with_owned(f.conn, |c| super::super::stream::on_reset(c, 1, 8));
    assert!(crate::server::turnloop_serve::take_aborted().is_empty());
    perry_ffi::drop_handle(stream);
    perry_ffi::drop_handle(request);
}

/// A timer left behind would fire on whoever has the response's id next.
#[test]
fn a_retired_pair_has_no_timer() {
    use crate::server::http2_server::server_stream::{detach_exchange, restart_timer};
    let f = Fixture::new();
    let response = || get_handle_mut::<response::ServerResponse>(f.response).unwrap();
    restart_timer(f.response);
    assert_eq!(response().timer, 0, "no setTimeout() asked for one");
    response().timeout = 60_000.0;
    restart_timer(f.response);
    let first = response().timer;
    assert!(first != 0);
    restart_timer(f.response);
    assert!(response().timer != 0 && response().timer != first);
    detach_exchange(f.response);
    assert_eq!((response().timer, response().timeout), (0, 0.0));
}

#[test]
fn a_reset_stream_is_a_gone_peer_while_its_session_lives() {
    let f = Fixture::new();
    assert!(!response::stream_receiver_gone(f.response));
    with_owned(f.conn, |c| super::super::stream::on_reset(c, 1, 8));
    assert!(peek(f.conn, |_| ()).is_some());
    assert!(response::stream_receiver_gone(f.response));
}

/// A read asked for before the request is over never runs once it is retired
/// or destroyed, and `'end'` is not reported for a body no one took.
#[test]
fn a_retired_or_destroyed_request_reads_nothing() {
    use crate::server::request::{self, IncomingMessage};
    let message = || {
        let mut im = IncomingMessage::new(
            "POST".into(),
            "/".into(),
            Default::default(),
            Vec::new(),
            b"body".to_vec(),
            String::new(),
            0,
        );
        im.arrived = false;
        im.flowing = Some(true);
        request::alloc_incoming_message(im)
    };
    crate::test_runtime::initialize();
    let destroyed = message();
    request::message_mut(destroyed).unwrap().destroyed = true;
    request::arrive_body(destroyed);
    let im = request::message_mut(destroyed).unwrap();
    assert!(!im.data_emitted && !im.end_emitted);

    let retired = message();
    request::retire_incoming_message(retired);
    request::arrive_body(retired);
    let im = request::message_mut(retired).unwrap();
    assert!(!im.data_emitted && im.body_bytes.is_empty() && im.listeners.is_empty());
    perry_ffi::drop_handle(destroyed);
}

fn incoming() -> i64 {
    let mut im = crate::server::request::IncomingMessage::new(
        "POST".into(),
        "/".into(),
        Default::default(),
        Vec::new(),
        Vec::new(),
        String::new(),
        0,
    );
    im.body_open = true;
    crate::server::request::alloc_incoming_message(im)
}

/// The peer gets the window of a stream back from its reader alone, and one
/// that ignores the window loses the connection.
#[test]
fn a_body_nobody_reads_is_bounded_by_its_window() {
    use super::super::stream::on_data;
    let f = Fixture::new();
    let request = incoming();
    let window = with_owned(f.conn, |c| {
        c.streams[0].request_handle = request;
        c.settings.initial_window_size as usize
    });
    let window = window.unwrap();
    with_owned(f.conn, |c| on_data(c, 1, vec![1; window], false));
    let held = |request| {
        let im = crate::server::request::message(request).unwrap();
        im.body_bytes.len()
    };
    assert_eq!(held(request), window);
    assert_eq!(
        peek(f.conn, |c| c.streams[0].withheld as usize),
        Some(window)
    );
    with_owned(f.conn, |c| on_data(c, 1, vec![1], false));
    let broken = peek(f.conn, |c| c.broken).flatten();
    assert_eq!(broken, Some((3, "FLOW_CONTROL_ERROR", "")));
    assert_eq!(held(request), window);
    perry_ffi::drop_handle(request);
}

/// The peer hears of a limit of streams only when the program named one, and the
/// core takes no more than its table holds.
#[test]
fn only_a_named_limit_of_streams_is_sent() {
    for (named, sent, most) in [
        (None, &[][..], 10_000),
        (Some(0), &[0, 3, 0, 0, 0, 0][..], 100),
        (Some(7), &[0, 3, 0, 0, 0, 7][..], 100),
        (Some(50_000), &[0, 3, 0, 0, 0x27, 0x10][..], 10_000),
    ] {
        let mut conn = connection(0);
        conn.role = Role::Server;
        if let Some(limit) = named {
            conn.settings.max_concurrent_streams = limit;
            conn.settings.given = 1 << 3;
        }
        assert!(start_core(&mut conn));
        assert!(conn.wire.is_empty(), "nothing leaves before a flush");
        assert_eq!(&conn.opening[9..], sent);
        let core = conn.core.unwrap();
        assert!(core.output().is_empty() && core.limits().streams <= most);
        assert_eq!(
            core.limits().streams == most,
            named != Some(0) && named != Some(7)
        );
    }
}

/// A connection full of unread bodies keeps its own window too, until one is
/// read or its stream ends.
#[test]
fn unread_bodies_keep_the_window_of_the_connection() {
    use super::super::budget::SessionMemory;
    use super::super::stream::{grant_stream, on_data, on_reset};
    let f = Fixture::new();
    with_owned(f.conn, |c| {
        c.streams.push(H2Stream::new(3));
        c.settings.initial_window_size = 10;
        c.budget.memory = SessionMemory::new(0.0, 0);
        on_data(c, 1, vec![1; 1000], false);
        on_data(c, 3, vec![1; 7], false);
    });
    let kept = || {
        peek(f.conn, |c| {
            c.streams.iter().map(|s| s.kept).collect::<Vec<_>>()
        })
    };
    assert_eq!(kept(), Some(vec![0, 7]));
    grant_stream(Target::Client(f.conn), 1);
    assert_eq!(kept(), Some(vec![0, 0]));
    with_owned(f.conn, |c| {
        on_data(c, 1, vec![1; 1000], false);
        on_data(c, 3, vec![1; 7], false);
        on_reset(c, 1, 8);
    });
    assert_eq!(kept(), Some(vec![0]));
}

/// Once the program has the request, its data, its end and a reset are events
/// in the order they came, and pieces that follow each other are one.
#[test]
fn a_request_the_program_has_gets_its_body_as_events() {
    use super::super::stream::{hand_out, on_data, on_reset};
    use crate::server::http2_server::{H2_PENDING_EVENTS, Http2PendingEvent};
    let f = Fixture::new();
    let request = incoming();
    let stream = crate::server::http2_server::register_turnloop_stream_handle(f.session, f.conn, 1);
    with_owned(f.conn, |c| {
        c.streams[0].request_handle = request;
        c.streams[0].handle = stream;
        on_data(c, 1, b"a".to_vec(), false);
    });
    hand_out(Target::Client(f.conn), 1);
    with_owned(f.conn, |c| {
        on_data(c, 1, b"b".to_vec(), false);
        on_data(c, 1, b"c".to_vec(), true);
        on_reset(c, 1, 8);
    });
    let im = crate::server::request::message(request).unwrap();
    assert!(im.body_bytes == b"a" && im.body_open);
    let mut events = H2_PENDING_EVENTS.lock().unwrap();
    let seen: Vec<String> = events
        .drain(..)
        .map(|(_, event)| match event {
            Http2PendingEvent::StreamData { body, .. } => String::from_utf8(body).unwrap(),
            Http2PendingEvent::StreamEnd { .. } => "end".into(),
            Http2PendingEvent::ClientStreamOver { .. } => "reset".into(),
            Http2PendingEvent::ClientStreamClose { .. } => "close".into(),
            _ => "other".into(),
        })
        .collect();
    assert_eq!(seen, ["bc", "end", "reset", "close"]);
    drop(events);
    perry_ffi::drop_handle(stream);
    perry_ffi::drop_handle(request);
}

/// A request whose stream was reset before the program had it keeps how, so its
/// body does not read as complete.
#[test]
fn a_body_cut_before_the_program_has_it_is_not_an_end() {
    use super::super::stream::{on_data, on_reset};
    use crate::server::http2_server::stream_state::Transport;
    let f = Fixture::new();
    let request = incoming();
    crate::server::turnloop_serve::take_aborted();
    with_owned(f.conn, |c| {
        c.streams[0].request_handle = request;
        on_data(c, 1, b"a".to_vec(), false);
        on_reset(c, 1, 8);
    });
    let im = crate::server::request::message(request).unwrap();
    assert!(im.body_open && !im.aborted);
    assert_eq!(im.cut, Some(Transport::Reset(8)));
    assert!(crate::server::turnloop_serve::take_aborted().is_empty());
    perry_ffi::drop_handle(request);
}

/// A large body leaves a window at a time: moving the rest each time would cost
/// its size squared.
#[test]
fn an_outbox_moves_no_more_than_it_sent() {
    let mut outbox = super::super::stream::Outbox::from((0..100).collect::<Vec<u8>>());
    let start = outbox.as_ptr();
    outbox.consume(40);
    assert_eq!(outbox.as_ptr(), start.wrapping_add(40), "nothing moved");
    outbox.consume(10);
    assert_eq!(outbox.as_ptr(), start);
    outbox.push(&[100]);
    assert_eq!(&outbox[..], &(50..=100).collect::<Vec<u8>>()[..]);
    outbox.consume(51);
    assert!(outbox.is_empty());
}

/// The stream and the increment of each WINDOW_UPDATE on its way.
fn updates(conn: &mut H2Conn) -> Vec<(u32, u32)> {
    let frames = std::mem::take(&mut conn.wire).concat();
    let (frames, rest) = frames.as_chunks::<13>();
    assert!(rest.is_empty());
    let number = |bytes: &[u8]| u32::from_be_bytes(bytes.try_into().unwrap());
    frames
        .iter()
        .map(|frame| (number(&frame[5..9]), number(&frame[9..])))
        .collect()
}

#[test]
fn one_update_gives_back_half_a_window() {
    use super::super::window::{give_back, tell};
    let mut conn = connection(0);
    conn.streams.push(H2Stream::new(1));
    for id in [0, 1] {
        for _ in 0..32_766 {
            give_back(&mut conn, id, 1);
        }
        assert!(updates(&mut conn).is_empty());
        give_back(&mut conn, id, 1);
        assert_eq!(updates(&mut conn), [(id, 32_767)]);
    }
    // The window that the last SETTINGS named, and not the largest so far.
    give_back(&mut conn, 1, 5);
    tell(&mut conn, 11);
    assert_eq!(
        updates(&mut conn),
        [(1, 5)],
        "due before the smaller window"
    );
    give_back(&mut conn, 1, 4);
    give_back(&mut conn, 3, 5);
    tell(&mut conn, 10);
    assert!(updates(&mut conn).is_empty());
    tell(&mut conn, 1);
    assert_eq!(updates(&mut conn), [(1, 4)]);
}

/// A larger window of the connection is told at once, and a smaller one is what
/// the peer does not get back.
#[test]
fn the_window_of_a_connection_follows_its_program() {
    use super::super::window::{give_back, resize, state};
    let mut conn = connection(0);
    let told = |conn: &H2Conn| {
        let state = state(conn);
        (state.size, state.received, state.left)
    };
    resize(&mut conn, 100_000);
    assert_eq!(updates(&mut conn), [(0, 34_465)]);
    give_back(&mut conn, 0, 40_000);
    resize(&mut conn, 70_000);
    assert_eq!(told(&conn), (70_000, 10_000, 60_000), "due pays for it");
    resize(&mut conn, 10_000);
    assert_eq!(told(&conn), (10_000, 0, 60_000));
    give_back(&mut conn, 0, 50_001);
    assert_eq!(told(&conn), (10_000, 1, 9_999));
    resize(&mut conn, 1);
    give_back(&mut conn, 0, 9_998);
    assert!(updates(&mut conn).is_empty());
    resize(&mut conn, 21);
    assert_eq!(updates(&mut conn), [(0, 20)]);
}

/// Bodies that nobody reads keep most of the window: half of the rest is
/// enough, or the stream that is read would wait for them.
#[test]
fn a_full_connection_gives_back_what_is_left_of_its_window() {
    use super::super::budget::SessionMemory;
    use super::super::window::give_back;
    let mut conn = connection(0);
    conn.settings.initial_window_size = 10;
    conn.budget.memory = SessionMemory::new(0.0, 0);
    conn.budget.memory.hold(1001);
    conn.streams.push(H2Stream::new(1));
    conn.streams[0].kept = 65_435;
    give_back(&mut conn, 0, 49);
    assert!(updates(&mut conn).is_empty());
    give_back(&mut conn, 0, 1);
    assert_eq!(updates(&mut conn), [(0, 50)]);
    // What is due already becomes half when another body takes the rest.
    give_back(&mut conn, 0, 40);
    assert!(updates(&mut conn).is_empty());
    super::super::stream::on_data(&mut conn, 1, vec![0; 20], false);
    assert_eq!(updates(&mut conn), [(0, 40)]);
}

#[test]
fn the_updates_of_the_core_join_the_others() {
    use super::super::window::{give_back, take_updates};
    let frame = |kind, id, payload: &[u8]| {
        let mut out = Vec::new();
        http2::encode_frame(kind, 0, id, payload, &mut out).unwrap();
        out
    };
    let mut conn = connection(0);
    conn.streams.push(H2Stream::new(1));
    let update = |id| frame(8, id, &32_766u32.to_be_bytes());
    let ping = frame(6, 0, &[1; 8]);
    let reset = frame(3, 5, &[0, 0, 0, 8]);
    let queued = [update(0), ping.clone(), update(1), update(3), reset.clone()].concat();
    assert_eq!(take_updates(&mut conn, queued), [ping, reset].concat());
    assert!(updates(&mut conn).is_empty());
    give_back(&mut conn, 0, 1);
    give_back(&mut conn, 1, 1);
    assert_eq!(updates(&mut conn), [(0, 32_767), (1, 32_767)]);
}
