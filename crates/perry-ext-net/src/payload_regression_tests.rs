//! Lost pre-payload coverage, using ordinary rooted Socket owners and real I/O.
use super::{native_transport as net, payload_events as events, payload_io as io};
use super::{payload_socket as socket, payload_transport as p};
use perry_ffi::{JsThis, RawClosureHeader, TransientRootScope};
use std::cell::RefCell;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

thread_local! { static SEEN: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) }; }
fn until(mut done: impl FnMut() -> bool) {
    let limit = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(
            Instant::now() < limit,
            "Socket completion did not reach its owning loop"
        );
        perry_runtime::event_pump::js_loop_turn_bounded(2);
        perry_runtime::promise::js_promise_run_microtasks();
    }
}
unsafe extern "C" fn observe(closure: *const RawClosureHeader, _: JsThis, error: f64) -> f64 {
    unsafe {
        let label = perry_ffi::closure_capture_f64(closure, 0);
        let scope = TransientRootScope::enter();
        let error = scope.root_nanbox(error);
        let text = if label == 3.0 {
            "close".into()
        } else if label == 4.0 {
            "drain".into()
        } else if label == 5.0 || label == 6.0 || label == 9.0 {
            let name = if label == 5.0 {
                "end-one"
            } else if label == 6.0 {
                "end-two"
            } else {
                "write"
            };
            let value = perry_ffi::JsValue::from_bits(error.get().to_bits());
            if value.is_null() || value.is_undefined() {
                name.into()
            } else {
                let code = crate::jsvalue_to_owned_string(p::own_get(error.get(), "code"));
                format!("{name}:error:{code:?}")
            }
        } else if label == 7.0 {
            "prefinish".into()
        } else if label == 8.0 {
            "finish".into()
        } else {
            let code = crate::jsvalue_to_owned_string(p::own_get(error.get(), "code")).unwrap();
            let message =
                crate::jsvalue_to_owned_string(p::own_get(error.get(), "message")).unwrap();
            format!("{label}:{code}:{message}")
        };
        SEEN.with(|seen| seen.borrow_mut().push(text));
        p::undefined()
    }
}
fn observer(scope: &TransientRootScope, label: f64) -> f64 {
    let callback = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(observe, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    ) as i64);
    unsafe {
        perry_ffi::set_closure_capture_f64(callback.get() as *mut RawClosureHeader, 0, label);
    }
    p::boxed_addr(callback.get())
}

#[test]
fn retired_write_entry_releases_its_callback_and_reuses_space_before_fifo_overlap() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        let state = scope.root_nanbox(socket::state(owner.get()));
        let element = |array: f64, index| {
            let ptr = perry_ffi::JsValue::from_bits(array.to_bits())
                .as_pointer::<perry_ffi::ArrayHeader>();
            // SAFETY: The rooted socket state holds the queue and its dense entries.
            f64::from_bits(unsafe { perry_ffi::js_array_get(ptr, index) }.bits())
        };
        let head = || element(p::record_get(state.get(), "callbacks"), 0);
        let first = scope.root_nanbox(observer(&scope, 5.0));
        let second = scope.root_nanbox(observer(&scope, 6.0));
        let a = net::write_callback(owner.get(), first.get());
        let entry = scope.root_nanbox(head());
        let take = |user| socket::take_callback(owner.get(), user).to_bits();
        assert_eq!(take(a), first.get().to_bits());
        assert_eq!(element(entry.get(), 1).to_bits(), p::undefined().to_bits());
        socket::cancel_callbacks(owner.get(), state.get(), p::undefined());
        let b = net::write_callback(owner.get(), second.get());
        assert_eq!(head().to_bits(), entry.get().to_bits());
        let c = net::write_callback(owner.get(), first.get());
        assert!(a < b && b < c);
        assert_eq!(take(a), p::undefined().to_bits());
        assert_eq!(take(c), p::undefined().to_bits());
        assert_eq!(take(b), second.get().to_bits());
        assert_eq!(take(c), first.get().to_bits());
        net::destroy(owner.get());
        perry_runtime::promise::js_promise_run_microtasks();
        SEEN.with(|seen| assert!(seen.borrow().is_empty()));
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(unix)]
#[test]
fn a_single_write_can_end_its_socket_from_the_success_callback() {
    use std::os::fd::IntoRawFd;

    unsafe extern "C" fn end_on_write(
        closure: *const RawClosureHeader,
        _: JsThis,
        error: f64,
    ) -> f64 {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
        let success = perry_ffi::JsValue::from_bits(error.to_bits()).is_null();
        SEEN.with(|seen| seen.borrow_mut().push(format!("write:{success}")));
        let callback = scope.root_nanbox(observer(&scope, 5.0));
        socket::end(owner.get(), p::undefined(), p::undefined(), callback.get());
        p::undefined()
    }

    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        let (stream, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::adopt_pipe(
            p::undefined(),
            stream.into_raw_fd() as f64,
        ));
        let finish = scope.root_nanbox(observer(&scope, 8.0));
        socket::once(owner.get(), "finish", finish.get());
        let chunk = scope.root_nanbox(events::string("payload"));
        let callback = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(end_on_write, 1; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        );
        unsafe { perry_ffi::set_closure_capture_f64(callback, 0, owner.get()) };
        socket::write(
            owner.get(),
            chunk.get(),
            p::undefined(),
            p::boxed_addr(callback as i64),
        );
        assert!(SEEN.with(|seen| seen.borrow().is_empty()));
        until(|| SEEN.with(|seen| seen.borrow().iter().any(|s| s == "finish")));
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut bytes = Vec::new();
        peer.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"payload");
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::promise::js_promise_run_microtasks();
        SEEN.with(|seen| assert_eq!(*seen.borrow(), ["write:true", "end-one", "finish"]));
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(unix)]
#[test]
fn destroy_error_publishes_after_pending_callback_before_native_close() {
    use std::os::fd::IntoRawFd;
    let _serial = crate::test_serial();
    for drain_before_ack in [true, false] {
        std::thread::spawn(move || {
            let agent = perry_runtime::agent::enter_worker_agent();
            SEEN.with(|seen| seen.borrow_mut().clear());
            let (stream, peer) = std::os::unix::net::UnixStream::pair().unwrap();
            let scope = TransientRootScope::enter();
            let owner = scope.root_nanbox(socket::adopt_pipe(
                p::undefined(),
                stream.into_raw_fd() as f64,
            ));
            unsafe extern "C" {
                fn js_node_stream_method_on(owner: i64, event: f64, callback: f64) -> f64;
            }
            for (event, label) in [("error", 2.0), ("close", 3.0)] {
                let event = scope.root_nanbox(events::string(event));
                let callback = scope.root_nanbox(observer(&scope, label));
                unsafe {
                    js_node_stream_method_on(
                        p::raw_owner(owner.get()),
                        event.get(),
                        callback.get(),
                    );
                }
            }
            let chunk = scope.root_nanbox(events::string("pending"));
            socket::write(
                owner.get(),
                chunk.get(),
                p::undefined(),
                observer(&scope, 9.0),
            );
            let error = scope.root_nanbox(socket::error("EINVAL", "actual write failure"));
            socket::destroy(owner.get(), error.get());
            socket::destroy(owner.get(), error.get());
            // Drain logical jobs without polling the native close acknowledgement.
            if drain_before_ack {
                perry_runtime::promise::microtasks::js_promise_run_microtasks_checkpoint();
                SEEN.with(|seen| {
                    assert_eq!(
                        *seen.borrow(),
                        [
                            "write:error:Some(\"EINVAL\")",
                            "2:EINVAL:actual write failure",
                        ]
                    )
                });
            }
            until(|| SEEN.with(|seen| seen.borrow().last().is_some_and(|s| s == "close")));
            perry_runtime::promise::microtasks::js_promise_run_microtasks_checkpoint();
            SEEN.with(|seen| {
                assert_eq!(
                    *seen.borrow(),
                    [
                        "write:error:Some(\"EINVAL\")",
                        "2:EINVAL:actual write failure",
                        "close",
                    ]
                )
            });
            drop(peer);
            perry_runtime::agent::retire_agent(agent);
        })
        .join()
        .unwrap();
    }
}

#[cfg(unix)]
fn adopted_stream_end_callbacks(peer_closed: bool) {
    use std::os::fd::IntoRawFd;
    let _serial = crate::test_serial();
    std::thread::spawn(move || {
        let agent = perry_runtime::agent::enter_worker_agent();
        SEEN.with(|seen| seen.borrow_mut().clear());
        let (stream, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::adopt_pipe(
            p::undefined(),
            stream.into_raw_fd() as f64,
        ));
        let peer = if peer_closed {
            drop(peer);
            None
        } else {
            Some(peer)
        };
        socket::once(owner.get(), "error", observer(&scope, 2.0));
        socket::once(owner.get(), "prefinish", observer(&scope, 7.0));
        socket::once(owner.get(), "finish", observer(&scope, 8.0));
        if !peer_closed {
            let chunk = scope.root_nanbox(events::string("payload"));
            socket::write(
                owner.get(),
                chunk.get(),
                p::undefined(),
                observer(&scope, 9.0),
            );
        }
        for label in [5.0, 6.0] {
            socket::end(
                owner.get(),
                p::undefined(),
                p::undefined(),
                observer(&scope, label),
            );
        }
        assert!(SEEN.with(|seen| seen.borrow().is_empty()));
        until(|| {
            SEEN.with(|seen| {
                let seen = seen.borrow();
                seen.iter().any(|s| s == "finish" || s.starts_with("2:"))
            })
        });
        perry_runtime::event_pump::js_loop_turn_bounded(2);
        SEEN.with(|seen| {
            let expected = if peer_closed {
                vec!["prefinish", "end-one", "end-two", "finish"]
            } else {
                vec!["write", "prefinish", "end-one", "end-two", "finish"]
            };
            assert_eq!(*seen.borrow(), expected);
        });
        if let Some(peer) = peer.as_ref() {
            let mut peer = peer;
            peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let mut bytes = Vec::new();
            peer.read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, b"payload");
        }
        socket::destroy(owner.get(), p::undefined());
        drop(peer);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(unix)]
#[test]
fn adopted_stream_closed_peer_finishes_repeated_end_callbacks_without_error() {
    adopted_stream_end_callbacks(true);
}

#[cfg(unix)]
#[test]
fn adopted_stream_connected_peer_preserves_end_callback_order() {
    adopted_stream_end_callbacks(false);
}

#[cfg(unix)]
#[test]
fn shutdown_completion_preserves_other_errors_and_stale_events() {
    use perry_ffi::turnloop_net as tl;
    use std::os::fd::IntoRawFd;
    let _serial = crate::test_serial();
    for (code, syscall, flags, pending, queued, terminal) in [
        ("ENOTCONN", "write", 0, false, 0, 1),
        ("EINVAL", "shutdown", 0, true, 0, 1),
        ("ENOTCONN", "shutdown", tl::NET_FLAG_STALE, true, 0, 1),
        ("ENOTCONN", "shutdown", 0, true, 1, 1),
        ("ENOTCONN", "shutdown", 0, true, 0, 0),
    ] {
        std::thread::spawn(move || {
            let agent = perry_runtime::agent::enter_worker_agent();
            SEEN.with(|seen| seen.borrow_mut().clear());
            let (stream, peer) = std::os::unix::net::UnixStream::pair().unwrap();
            let scope = TransientRootScope::enter();
            let owner = scope.root_nanbox(socket::adopt_pipe(
                p::undefined(),
                stream.into_raw_fd() as f64,
            ));
            socket::once(owner.get(), "error", observer(&scope, 2.0));
            socket::once(owner.get(), "finish", observer(&scope, 8.0));
            if pending {
                socket::end(
                    owner.get(),
                    p::undefined(),
                    p::undefined(),
                    observer(&scope, 5.0),
                );
            }
            let completion = tl::NetCompletion {
                kind: tl::NET_ERROR,
                errno: 0,
                terminal,
                flags: tl::NET_FLAG_LINK | flags,
                id: socket::link(owner.get()).raw() as i64,
                conn: 0,
                user: 0,
                len: 0,
                queued,
                data: std::ptr::null(),
                code: code.as_ptr(),
                code_len: code.len(),
                syscall: syscall.as_ptr(),
                syscall_len: syscall.len(),
            };
            io::deliver_for_test(&completion);
            until(|| SEEN.with(|seen| seen.borrow().iter().any(|s| s.starts_with("2:"))));
            SEEN.with(|seen| {
                let seen = seen.borrow();
                assert!(seen.iter().any(|s| s.starts_with(&format!("2:{code}:"))));
                assert!(!seen.iter().any(|s| s == "finish" || s == "end-one"));
            });
            drop(peer);
            perry_runtime::agent::retire_agent(agent);
        })
        .join()
        .unwrap();
    }
}
#[test]
fn unopened_socket_refuses_native_bytes_and_queued_callbacks_error_once_before_close() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        SEEN.with(|seen| seen.borrow_mut().clear());
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        assert!(
            net::RootedSocket::new(owner.get())
                .write(b"refused", 0)
                .unwrap()
                .is_err()
        );
        socket::once(owner.get(), "error", observer(&scope, 2.0));
        socket::once(owner.get(), "close", observer(&scope, 3.0));
        let chunk = scope.root_nanbox(events::string("refused"));
        for label in [0.0, 1.0] {
            assert_eq!(
                socket::write(
                    owner.get(),
                    chunk.get(),
                    p::undefined(),
                    observer(&scope, label)
                )
                .to_bits(),
                perry_ffi::JsValue::FALSE.bits()
            );
        }
        until(|| SEEN.with(|seen| seen.borrow().len() == 4));
        perry_runtime::promise::js_promise_run_microtasks();
        SEEN.with(|seen| {
            assert_eq!(
                *seen.borrow(),
                [
                    "0:ERR_SOCKET_CLOSED:Socket is closed",
                    "1:ERR_SOCKET_CLOSED:Socket is closed",
                    "2:ERR_SOCKET_CLOSED:Socket is closed",
                    "close"
                ]
            )
        });
        assert_eq!(socket::get(owner.get(), "bytesWritten"), 0.0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
#[test]
fn destroyed_socket_write_preserves_node_code_and_message() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        SEEN.with(|seen| seen.borrow_mut().clear());
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        socket::destroy(owner.get(), p::undefined());
        let chunk = scope.root_nanbox(events::string("refused"));
        assert_eq!(
            socket::write(
                owner.get(),
                chunk.get(),
                p::undefined(),
                observer(&scope, 0.0)
            )
            .to_bits(),
            perry_ffi::JsValue::FALSE.bits()
        );
        until(|| SEEN.with(|seen| !seen.borrow().is_empty()));
        SEEN.with(|seen| {
            assert_eq!(
                *seen.borrow(),
                ["0:ERR_STREAM_DESTROYED:Cannot call write after a stream was destroyed"]
            )
        });
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
#[test]
fn deferred_connect_and_native_submission_reach_each_registered_socket_route() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        for route in [io::ROUTE, io::TLS_SUBSYSTEM] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let scope = TransientRootScope::enter();
            let owner = scope.root_nanbox(net::new_socket(route, p::undefined()));
            let host = scope.root_nanbox(events::string("localhost"));
            // localhost takes the deferred resolver route, unlike numeric IPs.
            socket::connect(
                owner.get(),
                listener.local_addr().unwrap().port() as f64,
                host.get(),
                p::undefined(),
            );
            until(|| unsafe {
                p::socket_ptr(socket::link(owner.get())).is_ok_and(|payload| (*payload).ext.opened)
            });
            let (mut peer, _) = listener.accept().unwrap();
            peer.set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let rooted = net::RootedSocket::new(owner.get());
            assert!(rooted.write(b"route", 0).unwrap().is_ok());
            until(|| net::queued_bytes(owner.get()) == 0);
            let mut bytes = [0; 5];
            peer.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"route");
            socket::destroy(owner.get(), p::undefined());
        }
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
#[test]
fn adopted_upgraded_stream_writes_on_the_callers_loop_and_refuses_a_foreign_cell() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut peer, _) = listener.accept().unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        let link = net::socket_link(owner.get()).unwrap();
        unsafe {
            perry_ffi::turnloop_net::link_adopt_stream(
                &mut *net::core(owner.get()).unwrap(),
                link,
                stream.into(),
            )
            .unwrap();
        }
        net::adopted(owner.get());
        assert!(
            net::RootedSocket::new(owner.get())
                .write(b"upgrade", 0)
                .unwrap()
                .is_ok()
        );
        until(|| net::queued_bytes(owner.get()) == 0);
        let mut bytes = [0; 7];
        peer.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"upgrade");
        // A cell from this agent cannot be projected on another agent's loop.
        let address = link.raw();
        let refused = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut refused_peer, _) = listener.accept().unwrap();
        std::thread::spawn(move || {
            let foreign = perry_runtime::agent::enter_worker_agent();
            unsafe {
                assert!(
                    p::socket_core(perry_ffi::native_payload::OwnerLink::from_raw(address))
                        .is_err()
                );
            }
            let scope = TransientRootScope::enter();
            let local = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
            unsafe {
                let foreign_link = perry_ffi::native_payload::OwnerLink::from_raw(address);
                assert!(
                    perry_ffi::turnloop_net::link_adopt_stream(
                        &mut *net::core(local.get()).unwrap(),
                        foreign_link,
                        refused.into()
                    )
                    .is_err(),
                    "adoption must refuse a cell from another loop and consume its stream"
                );
            }
            socket::destroy(local.get(), p::undefined());
            perry_runtime::agent::retire_agent(foreign);
        })
        .join()
        .unwrap();
        refused_peer
            .set_read_timeout(Some(Duration::from_secs(10)))
            .unwrap();
        assert_eq!(
            refused_peer.read(&mut [0; 1]).unwrap(),
            0,
            "refused adoption closes its stream"
        );
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
#[test]
fn preconnect_backpressure_returns_false_then_one_drain_after_bytes_arrive() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        SEEN.with(|seen| seen.borrow_mut().clear());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut bytes = vec![0; socket::HIGH_WATER_MARK];
            stream.read_exact(&mut bytes).unwrap();
            assert!(bytes.iter().all(|&byte| byte == b'x'));
        });
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        socket::once(owner.get(), "drain", observer(&scope, 4.0));
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        socket::connect(owner.get(), port as f64, host.get(), p::undefined());
        let chunk = scope.root_nanbox(events::string(&"x".repeat(socket::HIGH_WATER_MARK)));
        assert_eq!(
            socket::write(owner.get(), chunk.get(), p::undefined(), p::undefined()).to_bits(),
            perry_ffi::JsValue::FALSE.bits()
        );
        until(|| SEEN.with(|seen| !seen.borrow().is_empty()));
        until(|| net::queued_bytes(owner.get()) == 0);
        SEEN.with(|seen| assert_eq!(*seen.borrow(), ["drain"]));
        peer.join().unwrap();
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
#[test]
fn a_paused_socket_reads_to_the_high_water_mark_and_releases_the_loop_until_resumed() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let mark = socket::HIGH_WATER_MARK;
        let (more, wanted) = std::sync::mpsc::channel::<()>();
        let peer = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream.write_all(&vec![b'x'; mark + mark / 2]).unwrap();
            wanted.recv().unwrap();
            stream.write_all(&vec![b'y'; mark / 2]).unwrap();
            stream
        });
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        socket::connect(owner.get(), port as f64, host.get(), p::undefined());
        let state = || unsafe {
            let payload = p::socket_ptr(socket::link(owner.get())).unwrap();
            let fields = &(*payload).ext;
            (
                fields.read_started,
                fields.read_stopped,
                fields.read_buffer.len(),
                fields.bytes_read,
            )
        };
        until(|| state().0);
        socket::set_paused(owner.get(), true);
        until(|| state().1);
        until(|| !perry_runtime::turnloop_net::loop_alive());
        let (_, _, buffered, _) = state();
        assert!(
            buffered >= mark,
            "the read stops once the buffer reaches the mark: {buffered}"
        );
        more.send(()).unwrap();
        let settle = Instant::now() + Duration::from_millis(50);
        until(|| Instant::now() >= settle);
        assert_eq!(
            state().2,
            buffered,
            "a stopped read takes none of the peer's later bytes"
        );
        socket::set_paused(owner.get(), false);
        assert!(!state().1, "resume restarts the read");
        assert!(perry_runtime::turnloop_net::loop_alive());
        until(|| state().3 == (2 * mark) as u64);
        drop(peer.join().unwrap());
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
unsafe extern "C" fn tls_data(_: *const RawClosureHeader, _: JsThis, chunk: f64) -> f64 {
    unsafe {
        let bytes = crate::jsvalue_to_socket_bytes(chunk).unwrap();
        SEEN.with(|seen| seen.borrow_mut().push(String::from_utf8(bytes).unwrap()));
        p::undefined()
    }
}
#[test]
fn tls_roundtrip_through_a_rooted_wrapper_and_its_native_parent() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        SEEN.with(|seen| seen.borrow_mut().clear());
        const CERT: &[u8] =
            include_bytes!("../../../tests/parity/node-suite/tls/fixtures/localhost-cert.pem");
        const KEY: &[u8] =
            include_bytes!("../../../tests/parity/node-suite/tls/fixtures/localhost-key.pem");
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
        let certs = CertificateDer::pem_slice_iter(CERT)
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        let key = PrivateKeyDer::from_pem_slice(KEY).unwrap();
        let config = std::sync::Arc::new(
            rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(certs, key)
            .unwrap(),
        );
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(10)))
                .unwrap();
            let mut tls =
                rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), stream);
            let mut bytes = [0; 9];
            tls.read_exact(&mut bytes).unwrap();
            assert_eq!(&bytes, b"encrypted");
            tls.write_all(&bytes).unwrap();
            tls.flush().unwrap();
            let mut public = [0; 9];
            tls.read_exact(&mut public).unwrap();
            assert_eq!(&public, b"publictls");
            tls.write_all(&public).unwrap();
            tls.flush().unwrap();
            // Keep the peer alive until the binding has observed the plaintext.
            let mut rest = Vec::new();
            let _ = tls.read_to_end(&mut rest);
        });
        let scope = TransientRootScope::enter();
        let parent = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        let host = scope.root_nanbox(events::string("localhost"));
        socket::connect(parent.get(), port as f64, host.get(), p::undefined());
        let wrapper = scope.root_nanbox(socket::new_tls_wrapper(parent.get()));
        super::payload_tls::install_client(
            wrapper.get(),
            "localhost".into(),
            false,
            crate::TlsClientConfigData::default(),
        )
        .unwrap();
        assert!(
            net::snapshot(wrapper.get()).is_some(),
            "DNS owns a resolve generation"
        );
        // SAFETY: The parent is rooted on this worker; this test-only read is
        // callback-free and proves the resolver subject has not been pumped.
        assert!(unsafe {
            perry_runtime::turnloop_net::transport::pending_resolve_for_test(
                net::socket_link(parent.get()).unwrap().raw(),
            )
            .is_some()
        });
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(tls_data, 1; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        socket::once(wrapper.get(), "data", p::boxed_addr(callback.get()));
        assert!(
            net::RootedSocket::new(wrapper.get())
                .write(b"encrypted", 0)
                .unwrap()
                .is_ok()
        );
        let empty = scope.root_nanbox(events::string(""));
        assert_eq!(
            socket::write(wrapper.get(), empty.get(), p::undefined(), p::undefined()).to_bits(),
            perry_ffi::JsValue::TRUE.bits(),
            "a TLS write below the high water mark stays true while DNS is pending"
        );
        until(|| SEEN.with(|seen| !seen.borrow().is_empty()));
        SEEN.with(|seen| assert_eq!(*seen.borrow(), ["encrypted"]));
        socket::once(wrapper.get(), "data", p::boxed_addr(callback.get()));
        let chunk = scope.root_nanbox(events::string("publictls"));
        assert_eq!(
            socket::write(wrapper.get(), chunk.get(), p::undefined(), p::undefined()).to_bits(),
            perry_ffi::JsValue::TRUE.bits(),
            "public write must select the same TLS parent"
        );
        until(|| SEEN.with(|seen| seen.borrow().len() == 2));
        SEEN.with(|seen| assert_eq!(*seen.borrow(), ["encrypted", "publictls"]));
        socket::destroy(wrapper.get(), p::undefined());
        peer.join().unwrap();
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn worker_retirement_releases_live_sockets_without_dispatching_their_js() {
    let _serial = crate::test_serial();
    fn fds() -> usize {
        std::fs::read_dir("/proc/self/fd").unwrap().count()
    }
    let baseline = fds();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let worker = std::thread::spawn(move || {
        let agent = perry_runtime::agent::enter_worker_agent();
        SEEN.with(|seen| seen.borrow_mut().clear());
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(net::new_socket(io::ROUTE, p::undefined()));
        socket::once(owner.get(), "close", observer(&scope, 3.0));
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        socket::connect(owner.get(), port as f64, host.get(), p::undefined());
        until(|| {
            !perry_ffi::JsValue::from_bits(socket::get(owner.get(), "connecting").to_bits())
                .to_bool()
        });
        assert!(
            net::snapshot(owner.get()).is_some(),
            "the Worker must retire with a live driver"
        );
        assert!(
            fds() >= baseline + 2,
            "the Worker must own real descriptors"
        );
        perry_runtime::agent::retire_agent(agent);
        assert_eq!(
            fds(),
            baseline + 1,
            "retirement must release its live socket and loop before the Worker returns; only the listener remains"
        );
        SEEN.with(|seen| assert!(seen.borrow().is_empty(), "retirement cannot call JS"));
    });
    worker.join().unwrap();
    let (mut peer, _) = listener.accept().unwrap();
    peer.set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    assert_eq!(
        peer.read(&mut [0; 1]).unwrap(),
        0,
        "retirement closes the live peer"
    );
    drop(peer);
    drop(listener);
    assert_eq!(
        fds(),
        baseline,
        "live Worker sockets and loop descriptors cannot leak"
    );
}
