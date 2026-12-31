//! N8 exercises the actual HTTP decoder and public upgrade delivery against
//! a TCP peer. Test bookkeeping contains no JS values or native transport maps.

use super::*;
use perry_ffi::{JsThis, RawClosureHeader};
use std::cell::{Cell, RefCell};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

thread_local! {
    static CELL: Cell<usize> = const { Cell::new(0) };
    static READ: RefCell<String> = const { RefCell::new(String::new()) };
    static HANDLE: RefCell<String> = const { RefCell::new(String::new()) };
    static CLOSED: Cell<bool> = const { Cell::new(false) };
    static UPGRADED: Cell<bool> = const { Cell::new(false) };
    static TAIL: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}
fn boxed(raw: i64) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(raw as *mut u8).bits())
}

fn diagnostics(socket: f64) -> (String, String, u8) {
    // The ABI validates the opaque core's layout before returning its pointer.
    // This diagnostic borrow is read-only and ends before any callback or GC.
    let core = unsafe {
        &*(net::core(socket).unwrap()
            as *const perry_runtime::turnloop_net::transport::TransportCore)
    };
    (
        format!("{:?}", core.read_op()),
        format!("{:?}", core.handle()),
        core.route(),
    )
}

unsafe extern "C" fn connection(closure: *const RawClosureHeader, _: JsThis, owner: f64) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let socket = scope.root_nanbox(owner);
        let holder = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        net::own_set(holder.get(), "socket", socket.get());
        undefined()
    }
}

unsafe extern "C" fn closed(_: *const RawClosureHeader, _: JsThis, _: f64) -> f64 {
    CLOSED.with(|seen| seen.set(true));
    undefined()
}

unsafe extern "C" fn data(closure: *const RawClosureHeader, this: JsThis, bytes: f64) -> f64 {
    let socket = RootedSocket::new(this.as_f64());
    let bytes = crate::server::types::jsvalue_to_body_bytes(bytes).unwrap();
    TAIL.with(|tail| tail.borrow_mut().extend_from_slice(&bytes));
    let done = TAIL.with(|tail| tail.borrow().len() >= 6);
    if done {
        TAIL.with(|tail| assert_eq!(&*tail.borrow(), b"TAIL\0\xff"));
        net::destroy(socket.value());
        let scope = TransientRootScope::enter();
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(closed, 1; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        net::once(socket.value(), "close", boxed(callback.get()));
    } else {
        net::once(socket.value(), "data", boxed(closure as i64));
        net::flow(socket.value());
    }
    undefined()
}

unsafe extern "C" fn upgraded(
    closure: *const RawClosureHeader,
    _: JsThis,
    request: f64,
    owner: f64,
    head: f64,
) -> f64 {
    unsafe {
        let socket = RootedSocket::new(owner);
        let scope = TransientRootScope::enter();
        let holder = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        assert_eq!(
            net::own_get(holder.get(), "socket").to_bits(),
            socket.value().to_bits()
        );
        assert_eq!(
            net::socket_link(socket.value()).unwrap().raw(),
            CELL.with(Cell::get)
        );
        let (read, handle, route) = diagnostics(socket.value());
        assert_eq!(route, net::ROUTE, "upgrade must change the current route");
        READ.with(|before| {
            assert_eq!(
                &read,
                &*before.borrow(),
                "the pending read must not be resubmitted"
            )
        });
        HANDLE.with(|before| {
            assert_eq!(
                &handle,
                &*before.borrow(),
                "the driver handle must not be replaced"
            )
        });
        let request = (request.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64;
        assert_eq!(
            perry_ffi::get_handle::<IncomingMessage>(request)
                .unwrap()
                .socket_value
                .to_bits(),
            socket.value().to_bits()
        );
        assert_eq!(
            crate::server::types::jsvalue_to_body_bytes(head).unwrap(),
            b"\0HEAD\xff",
            "binary upgrade head must be preserved"
        );
        let state = scope.root_nanbox(net::state(socket.value()));
        let parser = scope.root_nanbox(net::own_get(state.get(), "parser"));
        assert_eq!(
            np::lifecycle(parser.get(), &PARSER),
            Ok(np::Lifecycle::Closed)
        );
        // The kernel takes a small loopback write at once (libuv's
        // `uv_try_write`): nothing stays queued, as Node's `writableLength`.
        assert_eq!(net::write(socket.value(), b"READY", 0).unwrap(), 0);
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(data, 1; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        net::once(socket.value(), "data", boxed(callback.get()));
        net::flow(socket.value());
        UPGRADED.with(|seen| seen.set(true));
        undefined()
    }
}

fn turn_until(mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < until, "the exchange stalled");
        perry_runtime::event_pump::js_loop_turn_bounded(2);
        crate::server::http_server::js_node_http_server_process_pending();
        perry_runtime::promise::js_promise_run_microtasks();
    }
}

#[test]
fn n8_http_upgrade_preserves_socket_cell_read_and_binary_head_and_tail() {
    std::thread::spawn(|| {
        crate::test_runtime::install();
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(super::super::enabled());
        crate::server::ensure_gc_scanner_registered();
        let scope = TransientRootScope::enter();
        let holder = scope.root_addr(perry_runtime::object::js_object_alloc(0, 0) as i64);
        let mut server = crate::server::http_server::HttpServer::with_handler(0);
        for (event, callback) in [
            ("connection", perry_ffi::js_function_info!(connection, 1; with_flags(perry_ffi::FN_BUILTIN))),
            ("upgrade", perry_ffi::js_function_info!(upgraded, 3; with_flags(perry_ffi::FN_BUILTIN))),
        ] {
            let callback = scope.root_addr(perry_ffi::alloc_closure(callback, 1) as i64);
            unsafe { perry_ffi::set_closure_capture_f64(callback.get() as *mut RawClosureHeader, 0, boxed(holder.get())); }
            server.add_listener(event, callback.get(), false, false);
        }
        let server = perry_ffi::register_handle(server);
        let (listener, port, _) = super::super::listen(server, "127.0.0.1", 0, super::super::ListenOptions { backlog: 128, tls: None, bind: false.into(), no_delay: true, idle_close_ms: 6000 }).unwrap();
        let listener = scope.root_nanbox(listener);
        let (go, ready) = std::sync::mpsc::channel();
        let peer = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            ready.recv_timeout(Duration::from_secs(10)).unwrap();
            stream.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: Upgrade\r\nUpgrade: raw\r\n\r\n\0HEAD\xff").unwrap();
            let mut ack = [0; 5];
            stream.read_exact(&mut ack).unwrap();
            assert_eq!(&ack, b"READY");
            stream.write_all(b"TAIL\0\xff").unwrap();
            let mut eof = [0];
            assert_eq!(stream.read(&mut eof).unwrap(), 0, "Socket.destroy must close the peer descriptor");
        });
        turn_until(|| net::socket_link(net::own_get(boxed(holder.get()), "socket")).is_ok());
        let socket = RootedSocket::new(net::own_get(boxed(holder.get()), "socket"));
        let (read, handle, _) = diagnostics(socket.value());
        assert_ne!(read, "None", "the accepted Socket has already armed its real read");
        READ.with(|before| *before.borrow_mut() = read);
        HANDLE.with(|before| *before.borrow_mut() = handle);
        CELL.with(|before| before.set(net::socket_link(socket.value()).unwrap().raw()));
        go.send(()).unwrap();
        turn_until(|| UPGRADED.with(Cell::get) && CLOSED.with(Cell::get) && TAIL.with(|tail| tail.borrow().len() == 6));
        peer.join().unwrap();
        net::close_server(listener.get());
        perry_runtime::agent::retire_agent(agent);
        perry_ffi::drop_handle(server);
    }).join().unwrap();
}

thread_local! {
    static ANSWERS: Cell<u32> = const { Cell::new(0) };
}

/// Answers with a declared length: text, a long text, bytes and long bytes.
unsafe extern "C" fn answer(
    closure: *const RawClosureHeader,
    _: JsThis,
    _request: f64,
    response: f64,
) -> f64 {
    use crate::server::{response_lean, response_methods};
    unsafe {
        let scope = TransientRootScope::enter();
        let holder = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let response = scope.root_nanbox(response);
        let handle = || (response.get().to_bits() & crate::server::types::PTR_MASK) as i64;
        let turn = ANSWERS.with(Cell::get);
        let bytes = vec![b'a' + turn as u8; if turn % 2 == 0 { 3 } else { 100_000 }];
        let body = scope.root_nanbox(if turn < 2 {
            let text = perry_ffi::alloc_string(std::str::from_utf8(&bytes).unwrap());
            f64::from_bits(JsValue::from_string_ptr(text.as_raw()).bits())
        } else {
            boxed(perry_ffi::alloc_buffer(&bytes) as i64)
        });
        // An ordinary object, as the literal of a program is.
        let headers =
            scope.root_nanbox(boxed(perry_runtime::object::js_object_alloc_plain(1) as i64));
        net::own_set(headers.get(), "Content-Length", bytes.len() as f64);
        assert!(response_lean::is_lean(handle()));
        response_methods::write_head(handle(), &[200.0, headers.get()]);
        assert!(response_lean::is_lean(handle()), "writeHead, answer {turn}");
        response_methods::end(handle(), &[body.get()]);
        assert!(response_lean::is_lean(handle()), "end, answer {turn}");
        net::own_set(holder.get(), "response", response.get());
        ANSWERS.with(|n| n.set(turn + 1));
        undefined()
    }
}

/// A plain answer never needs native state: neither its calls nor the end of
/// the exchange attach one, and its bytes arrive whole.
#[test]
fn a_plain_answer_stays_on_its_object() {
    std::thread::spawn(|| {
        crate::test_runtime::install();
        let agent = perry_runtime::agent::enter_worker_agent();
        crate::server::ensure_gc_scanner_registered();
        let scope = TransientRootScope::enter();
        let holder = scope.root_addr(perry_runtime::object::js_object_alloc(0, 0) as i64);
        let info = perry_ffi::js_function_info!(answer, 2; with_flags(perry_ffi::FN_BUILTIN));
        let callback = scope.root_addr(perry_ffi::alloc_closure(info, 1) as i64);
        unsafe {
            let closure = callback.get() as *mut RawClosureHeader;
            perry_ffi::set_closure_capture_f64(closure, 0, boxed(holder.get()));
        }
        // What `http.createServer(answer).listen(0, "127.0.0.1")` does.
        let server = scope.root_addr(crate::server::http_server::js_node_http_create_server(
            callback.get(),
        ));
        let call = |name: &'static [u8], args: &[f64]| unsafe {
            perry_ffi::runtime_call(boxed(server.get()), name, args)
        };
        let host = perry_ffi::alloc_string("127.0.0.1").as_raw();
        call(
            b"listen",
            &[0.0, f64::from_bits(JsValue::from_string_ptr(host).bits())],
        );
        turn_until(|| net::server_link(boxed(server.get())).is_ok_and(net::is_listening));
        let port = net::own_get(call(b"address", &[]), "port");
        let port = JsValue::from_bits(port.to_bits()).to_number() as u16;
        let (done, answered) = std::sync::mpsc::channel();
        let peer = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            for turn in 0..4u8 {
                stream
                    .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
                    .unwrap();
                let mut head = Vec::new();
                while !head.ends_with(b"\r\n\r\n") {
                    let mut byte = [0];
                    stream.read_exact(&mut byte).unwrap();
                    head.push(byte[0]);
                }
                let len = if turn % 2 == 0 { 3 } else { 100_000 };
                let head = String::from_utf8(head).unwrap();
                assert!(
                    head.contains(&format!("Content-Length: {len}\r\n")),
                    "{head}"
                );
                let mut body = vec![0; len];
                stream.read_exact(&mut body).unwrap();
                assert!(body.iter().all(|b| *b == b'a' + turn), "answer {turn}");
                done.send(()).unwrap();
            }
            stream
        });
        for turn in 0..4 {
            turn_until(|| answered.try_recv().is_ok());
            // The turns that finish the exchange: callbacks, 'close', the reaper.
            for _ in 0..5 {
                perry_runtime::event_pump::js_loop_turn_bounded(2);
                crate::server::http_server::js_node_http_server_process_pending();
                perry_runtime::promise::js_promise_run_microtasks();
            }
            let response = net::own_get(boxed(holder.get()), "response").to_bits();
            let handle = (response & crate::server::types::PTR_MASK) as i64;
            assert!(!crate::server::http_server::has_in_flight_requests());
            assert!(
                crate::server::response_lean::is_lean(handle),
                "after the exchange, answer {turn}"
            );
        }
        drop(peer.join().unwrap());
        call(b"close", &[]);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

thread_local! {
    static DUMPED_IN_END: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Sends its whole answer with `write`, which leaves `end` nothing to send.
unsafe extern "C" fn answer_early(
    _: *const RawClosureHeader,
    _: JsThis,
    request: f64,
    response: f64,
) -> f64 {
    use crate::server::response_methods;
    unsafe {
        let scope = TransientRootScope::enter();
        let request = scope.root_nanbox(request);
        let response = scope.root_nanbox(response);
        let handle = || (response.get().to_bits() & crate::server::types::PTR_MASK) as i64;
        let headers =
            scope.root_nanbox(boxed(perry_runtime::object::js_object_alloc_plain(1) as i64));
        net::own_set(headers.get(), "Content-Length", 2.0);
        response_methods::write_head(handle(), &[200.0, headers.get()]);
        let text = perry_ffi::alloc_string("ok");
        let text = f64::from_bits(JsValue::from_string_ptr(text.as_raw()).bits());
        response_methods::write(handle(), &[text]);
        response_methods::end(handle(), &[undefined()]);
        let dumped = perry_ffi::runtime_get(request.get(), b"_dumped").to_bits();
        DUMPED_IN_END.with(|seen| seen.set(Some(dumped)));
        undefined()
    }
}

/// `'finish'` dumps a request nobody reads, so it never comes inside `end()`:
/// the handler may attach its reader behind that call.
#[test]
fn an_end_with_nothing_to_send_finishes_after_the_handler() {
    std::thread::spawn(|| {
        crate::test_runtime::install();
        let agent = perry_runtime::agent::enter_worker_agent();
        crate::server::ensure_gc_scanner_registered();
        let scope = TransientRootScope::enter();
        let info = perry_ffi::js_function_info!(answer_early, 2; with_flags(perry_ffi::FN_BUILTIN));
        let callback = scope.root_addr(perry_ffi::alloc_closure(info, 0) as i64);
        let server = scope.root_addr(crate::server::http_server::js_node_http_create_server(
            callback.get(),
        ));
        let call = |name: &'static [u8], args: &[f64]| unsafe {
            perry_ffi::runtime_call(boxed(server.get()), name, args)
        };
        let host = perry_ffi::alloc_string("127.0.0.1").as_raw();
        call(
            b"listen",
            &[0.0, f64::from_bits(JsValue::from_string_ptr(host).bits())],
        );
        turn_until(|| net::server_link(boxed(server.get())).is_ok_and(net::is_listening));
        let port = net::own_get(call(b"address", &[]), "port");
        let port = JsValue::from_bits(port.to_bits()).to_number() as u16;
        let peer = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            stream
                .write_all(b"POST / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Length: 3\r\n\r\nabc")
                .unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        });
        turn_until(|| peer.is_finished());
        let answer = peer.join().unwrap();
        assert!(answer.ends_with("\r\n\r\nok"), "{answer}");
        assert_eq!(
            DUMPED_IN_END.with(Cell::get),
            Some(JsValue::from_bool(false).bits())
        );
        call(b"close", &[]);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

/// Answers at once and keeps the connection's socket for the test.
unsafe extern "C" fn answer_and_show(
    closure: *const RawClosureHeader,
    _: JsThis,
    _request: f64,
    response: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let holder = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let response = scope.root_nanbox(response);
        let socket = scope.root_nanbox(perry_ffi::runtime_get(response.get(), b"socket"));
        net::own_set(holder.get(), "socket", socket.get());
        let handle = (response.get().to_bits() & crate::server::types::PTR_MASK) as i64;
        crate::server::response_methods::end(handle, &[undefined()]);
        undefined()
    }
}

/// A request leaves the timer where the first answer set it, and every other
/// move of the timer makes the next request set it again.
#[test]
fn a_request_does_not_move_the_timer_of_its_connection() {
    std::thread::spawn(|| {
        crate::test_runtime::install();
        let agent = perry_runtime::agent::enter_worker_agent();
        crate::server::ensure_gc_scanner_registered();
        let scope = TransientRootScope::enter();
        let holder = scope.root_addr(perry_runtime::object::js_object_alloc(0, 0) as i64);
        let info =
            perry_ffi::js_function_info!(answer_and_show, 2; with_flags(perry_ffi::FN_BUILTIN));
        let callback = scope.root_addr(perry_ffi::alloc_closure(info, 1) as i64);
        unsafe {
            let closure = callback.get() as *mut RawClosureHeader;
            perry_ffi::set_closure_capture_f64(closure, 0, boxed(holder.get()));
        }
        let server = scope.root_addr(crate::server::http_server::js_node_http_create_server(
            callback.get(),
        ));
        let call = |name: &'static [u8], args: &[f64]| unsafe {
            perry_ffi::runtime_call(boxed(server.get()), name, args)
        };
        let host = perry_ffi::alloc_string("127.0.0.1").as_raw();
        call(
            b"listen",
            &[0.0, f64::from_bits(JsValue::from_string_ptr(host).bits())],
        );
        turn_until(|| net::server_link(boxed(server.get())).is_ok_and(net::is_listening));
        let port = net::own_get(call(b"address", &[]), "port");
        let port = JsValue::from_bits(port.to_bits()).to_number() as u16;
        let mut peer = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let mut ask = || {
            peer.set_nonblocking(false).unwrap();
            peer.write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\n\r\n")
                .unwrap();
            peer.set_nonblocking(true).unwrap();
            let mut got = Vec::new();
            turn_until(|| {
                let mut part = [0; 4096];
                if let Ok(read) = peer.read(&mut part) {
                    assert_ne!(read, 0, "the server closed the connection");
                    got.extend_from_slice(&part[..read]);
                }
                got.ends_with(b"\r\n\r\n")
            });
        };
        let socket = || net::own_get(boxed(holder.get()), "socket");
        let known_by = |at| net::deadline_known_by(socket(), at);

        ask();
        // The keep-alive limit of the first answer: five seconds and one more.
        let first = Instant::now() + Duration::from_millis(6_010);
        assert!(known_by(first));
        assert!(!known_by(Instant::now() + Duration::from_secs(4)));
        for _ in 0..3 {
            std::thread::sleep(Duration::from_millis(40));
            ask();
            assert!(known_by(first), "a request moved the timer, or stopped it");
        }
        let far = Instant::now() + Duration::from_secs(3_600);
        // `setTimeout` wakes the server soon, and each more of them no later.
        net::set_timeout(socket(), 60_000);
        let soon = Instant::now() + Duration::from_secs(1);
        assert!(known_by(soon));
        std::thread::sleep(Duration::from_millis(40));
        net::set_timeout(socket(), 60_000);
        assert!(known_by(soon), "a second `setTimeout` put off the timer");
        let others: [fn(f64); 3] = [
            |socket| net::deadline_arm(socket, 60_000),
            net::deadline_park,
            net::deadline_cancel,
        ];
        for (at, other) in others.iter().enumerate() {
            other(socket());
            assert!(!known_by(far), "move {at} is not noted");
            ask();
            assert!(known_by(far), "nothing sets the timer after move {at}");
        }
        // The parts of one request share a limit: the first sets the timer.
        let limit = Instant::now() + Duration::from_micros(700_300);
        net::deadline_arm_at(socket(), limit, 701);
        assert!(known_by(limit), "the same limit would set the timer again");
        assert!(!known_by(limit - Duration::from_micros(1)));
        drop(peer);
        call(b"close", &[]);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

/// Leaves a held chunk behind with the cork count at zero, then ends with another.
unsafe extern "C" fn answer_uncorked(
    _: *const RawClosureHeader,
    _: JsThis,
    _request: f64,
    response: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let response = scope.root_nanbox(response);
        let text = |text: &str| {
            f64::from_bits(JsValue::from_string_ptr(perry_ffi::alloc_string(text).as_raw()).bits())
        };
        let call =
            |name: &'static [u8], args: &[f64]| perry_ffi::runtime_call(response.get(), name, args);
        call(b"uncork", &[]);
        call(b"uncork", &[]);
        call(b"write", &[text("a")]);
        call(b"cork", &[]);
        call(b"end", &[text("b")]);
        undefined()
    }
}

#[test]
fn a_surplus_uncork_loses_no_chunk() {
    std::thread::spawn(|| {
        crate::test_runtime::install();
        let agent = perry_runtime::agent::enter_worker_agent();
        crate::server::ensure_gc_scanner_registered();
        let scope = TransientRootScope::enter();
        let info =
            perry_ffi::js_function_info!(answer_uncorked, 2; with_flags(perry_ffi::FN_BUILTIN));
        let callback = scope.root_addr(perry_ffi::alloc_closure(info, 0) as i64);
        let server = scope.root_addr(crate::server::http_server::js_node_http_create_server(
            callback.get(),
        ));
        let call = |name: &'static [u8], args: &[f64]| unsafe {
            perry_ffi::runtime_call(boxed(server.get()), name, args)
        };
        let host = perry_ffi::alloc_string("127.0.0.1").as_raw();
        call(
            b"listen",
            &[0.0, f64::from_bits(JsValue::from_string_ptr(host).bits())],
        );
        turn_until(|| net::server_link(boxed(server.get())).is_ok_and(net::is_listening));
        let port = net::own_get(call(b"address", &[]), "port");
        let port = JsValue::from_bits(port.to_bits()).to_number() as u16;
        let peer = std::thread::spawn(move || {
            let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            stream
                .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
                .unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        });
        turn_until(|| peer.is_finished());
        let answer = peer.join().unwrap();
        assert!(
            answer.ends_with("\r\n\r\n1\r\na\r\n1\r\nb\r\n0\r\n\r\n"),
            "{answer}"
        );
        call(b"close", &[]);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

thread_local! {
    static REFUSED: Cell<u32> = const { Cell::new(0) };
}

/// The ways of a whole answer that need no native state.
const SHORT_WAYS: u32 = 5;

/// Refuses a request before its body was asked for, each time in the next of
/// [`SHORT_WAYS`].
unsafe extern "C" fn refuse(
    _: *const RawClosureHeader,
    _: JsThis,
    _request: f64,
    response: f64,
) -> f64 {
    use crate::server::response_methods;
    unsafe {
        let scope = TransientRootScope::enter();
        let response = scope.root_nanbox(response);
        let handle = || (response.get().to_bits() & crate::server::types::PTR_MASK) as i64;
        let string = |text: &str| {
            let text = perry_ffi::alloc_string(text).as_raw();
            f64::from_bits(JsValue::from_string_ptr(text).bits())
        };
        let way = REFUSED.with(|n| n.replace(n.get() + 1));
        if way == 0 {
            let headers =
                scope.root_nanbox(boxed(perry_runtime::object::js_object_alloc_plain(1) as i64));
            net::own_set(headers.get(), "Content-Length", 2.0);
            response_methods::write_head(handle(), &[401.0, headers.get()]);
        } else {
            crate::server::response::js_node_http_res_set_status(handle(), 401.0);
        }
        if way == 2 || way == 4 {
            let name = scope.root_nanbox(string("x-refused"));
            response_methods::set_header(handle(), &[name.get(), 1.0]);
        }
        if way == 3 || way == 4 {
            let name = scope.root_nanbox(string("Content-Length"));
            response_methods::set_header(handle(), &[name.get(), 2.0]);
        }
        let body = string("no");
        response_methods::end(handle(), &[body]);
        undefined()
    }
}

/// As in node, such an answer ends the connection.
#[test]
fn an_answer_instead_of_100_continue_closes_the_connection() {
    std::thread::spawn(|| {
        crate::test_runtime::install();
        let agent = perry_runtime::agent::enter_worker_agent();
        crate::server::ensure_gc_scanner_registered();
        let scope = TransientRootScope::enter();
        let info = perry_ffi::js_function_info!(refuse, 2; with_flags(perry_ffi::FN_BUILTIN));
        let callback = scope.root_addr(perry_ffi::alloc_closure(info, 0) as i64);
        let server = scope.root_addr(crate::server::http_server::js_node_http_create_server(0));
        let call = |name: &'static [u8], args: &[f64]| unsafe {
            perry_ffi::runtime_call(boxed(server.get()), name, args)
        };
        let string = |text: &str| {
            let text = perry_ffi::alloc_string(text).as_raw();
            f64::from_bits(JsValue::from_string_ptr(text).bits())
        };
        let event = string("checkContinue");
        call(b"on", &[event, boxed(callback.get())]);
        let host = string("127.0.0.1");
        call(b"listen", &[0.0, host]);
        turn_until(|| net::server_link(boxed(server.get())).is_ok_and(net::is_listening));
        let port = net::own_get(call(b"address", &[]), "port");
        let port = JsValue::from_bits(port.to_bits()).to_number() as u16;
        for way in 0..SHORT_WAYS {
            let peer = std::thread::spawn(move || {
                let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(10)))
                    .unwrap();
                stream
                    .write_all(b"POST / HTTP/1.1\r\nHost: localhost\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\n")
                    .unwrap();
                let mut answer = String::new();
                stream.read_to_string(&mut answer).unwrap();
                answer
            });
            turn_until(|| peer.is_finished());
            let answer = peer.join().unwrap();
            assert!(answer.starts_with("HTTP/1.1 401 "), "way {way}: {answer}");
            assert!(answer.contains("\r\nConnection: close\r\n"), "way {way}: {answer}");
            assert!(answer.contains("\r\nContent-Length: 2\r\n"), "way {way}: {answer}");
            assert!(answer.ends_with("\r\n\r\nno"), "way {way}: {answer}");
        }
        call(b"close", &[]);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
