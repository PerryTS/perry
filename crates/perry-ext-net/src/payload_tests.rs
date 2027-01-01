//! Real JS emitter and driver witnesses for the new binding implementation.
//! These exercise the same public Socket and Server payloads used by compiled programs.

use super::{payload_events as events, payload_io as io, payload_server as server};
use super::{payload_socket as socket, payload_transport as p};
use perry_ffi::{JsThis, RawClosureHeader, TransientRootScope};
use std::cell::Cell;

thread_local! {
    static CLOSES: Cell<usize> = const { Cell::new(0) };
    static ECHO_BYTES: Cell<usize> = const { Cell::new(0) };
}

static CODEC_DROPS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
struct CodecProbe(Vec<u8>);
impl Drop for CodecProbe {
    fn drop(&mut self) {
        CODEC_DROPS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    }
}
/// Bytes.
impl perry_ffi::native_stream::Payload for CodecProbe {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Leaf;
}
static CODEC_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<CodecProbe>(None);
static CODEC: perry_ffi::native_payload::PayloadFamily =
    perry_ffi::native_payload::PayloadFamily::new::<CodecProbe>(
        perry_ffi::native_class_ids::HTTP_PARSER,
        "HTTPParser",
        false,
        &CODEC_VTABLE,
    )
    .with_constructor_length(0);

unsafe fn close_codec(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(socket::state(owner.get()));
    let codec = scope.root_nanbox(p::own_get(state.get(), "parser"));
    perry_ffi::native_payload::close(codec.get(), &CODEC);
}

#[test]
fn explicit_socket_close_releases_its_separate_codec_immediately_and_once() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        CODEC_DROPS.store(0, std::sync::atomic::Ordering::SeqCst);
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let parser = scope.root_nanbox(unsafe {
            perry_ffi::native_payload::alloc_in(
                &CODEC,
                "",
                CodecProbe(vec![1; 16 * 1024]),
                16 * 1024 + std::mem::size_of::<CodecProbe>(),
                &[],
            )
        });
        unsafe {
            assert_eq!(
                perry_ffi::native_payload::payload_mut::<CodecProbe>(parser.get(), &CODEC)
                    .unwrap()
                    .0
                    .len(),
                16 * 1024
            );
            crate::native_transport::set_codec(owner.get(), "parser", parser.get(), close_codec);
        }
        assert_eq!(CODEC_DROPS.load(std::sync::atomic::Ordering::SeqCst), 0);
        socket::destroy(owner.get(), p::undefined());
        assert_eq!(CODEC_DROPS.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(
            perry_ffi::native_payload::lifecycle(parser.get(), &CODEC),
            Ok(perry_ffi::native_payload::Lifecycle::Closed)
        );
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(CODEC_DROPS.load(std::sync::atomic::Ordering::SeqCst), 1);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

unsafe extern "C" fn saw_close(closure: *const RawClosureHeader, this: JsThis, _: f64) -> f64 {
    unsafe {
        assert_eq!(
            this.as_f64().to_bits(),
            perry_ffi::closure_capture_f64(closure, 0).to_bits(),
            "close receives its original owner"
        );
        CLOSES.with(|closes| closes.set(closes.get() + 1));
        p::undefined()
    }
}

fn close_listener(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(saw_close, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    ) as i64);
    unsafe {
        perry_ffi::set_closure_capture_f64(callback.get() as *mut RawClosureHeader, 0, owner.get());
    }
    socket::once(owner.get(), "close", p::boxed_addr(callback.get()));
}

#[test]
fn idle_destroy_keeps_ordinary_identity_and_delivers_a_late_close_listener() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        CLOSES.with(|closes| closes.set(0));
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let link = socket::link(owner.get());
        p::own_set(owner.get(), "extra", 17.0);
        assert_eq!(
            socket::destroy(owner.get(), p::undefined()).to_bits(),
            owner.get().to_bits()
        );
        assert!(
            unsafe { p::socket_ptr(link) }.is_err(),
            "explicit destroy disposes native fields now"
        );
        assert_eq!(
            socket::link(owner.get()),
            link,
            "the released cell still belongs to this object"
        );
        assert_eq!(p::own_get(owner.get(), "extra"), 17.0);
        close_listener(owner.get());
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(
            CLOSES.with(Cell::get),
            1,
            "listener installed after destroy receives close"
        );
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(CLOSES.with(Cell::get), 1);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(unix)]
#[test]
fn close_removes_only_the_socket_file_the_server_created() {
    use crate::listen_args::SocketFile;
    let dir = std::env::temp_dir().join(format!("perry-socket-file-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
    std::env::set_current_dir(&dir).unwrap();
    let bind = || std::os::unix::net::UnixListener::bind(dir.join("s")).unwrap();

    let _listener = bind();
    let file = SocketFile::new("s").expect("a relative path");
    std::env::set_current_dir("elsewhere").unwrap();
    std::fs::write("s", "another file").unwrap();
    file.remove();
    assert!(!dir.join("s").exists(), "its own file is gone");
    assert!(std::fs::exists("s").unwrap(), "the one here is not");

    let _listener = bind();
    let file = SocketFile::new(dir.join("s").to_str().unwrap()).unwrap();
    std::fs::rename(dir.join("s"), dir.join("moved")).unwrap();
    std::fs::write(dir.join("s"), "another file").unwrap();
    file.remove();
    assert!(dir.join("s").exists(), "a file that replaced it stays");

    assert!(SocketFile::new("missing").is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[cfg(unix)]
#[test]
fn a_listener_that_cannot_accept_leaves_no_socket_file() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        unsafe { crate::native_dispatch::js_ext_net_nm_install() };
        assert!(io::enabled());
        let path = std::env::temp_dir().join(format!("perry-no-accept-{}", std::process::id()));
        let path = path.to_str().unwrap();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(server::new_server(
            io::ROUTE,
            p::undefined(),
            p::undefined(),
        ));
        let link = server::link(owner.get());
        // SAFETY: the rooted server keeps its link; a closed listener refuses to accept.
        unsafe {
            let core = p::server_core(link).unwrap();
            perry_ffi::turnloop_net::link_pipe_listen(&mut *core, link, path, 1).unwrap();
            perry_ffi::turnloop_net::link_close(&mut *core, link).unwrap();
        }
        assert!(std::fs::exists(path).unwrap(), "the bind created the file");
        assert!(server::start_accepting(link, Some(path)).is_err());
        assert!(!std::fs::exists(path).unwrap());
        crate::native_transport::listen_pipe(owner.get(), path, 1, None).unwrap();
        server::close(owner.get(), p::undefined());
        assert!(!std::fs::exists(path).unwrap());
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

/// `listen({ fd })` takes a bound socket of the program, of an address or a
/// path, once, and leaves a descriptor that is no stream socket alone.
#[cfg(unix)]
#[test]
fn a_server_listens_on_a_descriptor_of_the_program() {
    use std::os::fd::{AsRawFd, IntoRawFd};
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        unsafe { crate::native_dispatch::js_ext_net_nm_install() };
        assert!(io::enabled());
        let scope = TransientRootScope::enter();
        let server_on = |fd: i32| {
            let owner = scope.root_nanbox(server::new_server(
                io::ROUTE,
                p::undefined(),
                p::undefined(),
            ));
            let options = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
            p::own_set(options.get(), "fd", f64::from(fd));
            server::listen(owner.get(), &[options.get()]);
            owner
        };
        let listening = |owner: f64| unsafe {
            p::server_ptr(server::link(owner)).is_ok_and(|payload| (*payload).ext.listening)
        };

        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = tcp.local_addr().unwrap();
        let fd = tcp.into_raw_fd();
        let owner = server_on(fd);
        assert!(listening(owner.get()));
        assert!(
            !listening(server_on(fd).get()),
            "one owner for a descriptor"
        );
        std::net::TcpStream::connect(address).unwrap();
        let bound = unsafe {
            let core = p::server_core(server::link(owner.get())).unwrap();
            perry_ffi::turnloop_net::link_local_address(&mut *core, server::link(owner.get()))
        };
        assert_eq!(bound.unwrap().port, address.port());
        server::close(owner.get(), p::undefined());

        let path = std::env::temp_dir().join(format!("perry-listen-fd-{}", std::process::id()));
        let unix = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let owner = server_on(unix.into_raw_fd());
        assert!(listening(owner.get()));
        std::os::unix::net::UnixStream::connect(&path).unwrap();
        server::close(owner.get(), p::undefined());
        std::fs::remove_file(&path).unwrap();

        let file = std::fs::File::open("/dev/null").unwrap();
        assert!(!listening(server_on(file.as_raw_fd()).get()));
        file.metadata().expect("the refused descriptor stays open");
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn an_http2_server_gets_the_host_that_node_ignores() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        let scope = TransientRootScope::enter();
        let object = |fields: &[(&str, f64)]| {
            let object = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
            for (name, value) in fields {
                p::own_set(object.get(), name, *value);
            }
            object
        };
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        let number = scope.root_nanbox(events::string("511"));
        let options = object(&[("port", 0.0), ("hostname", host.get())]);
        let port = object(&[("port", 0.0)]);
        let ignored = |args: &[f64]| crate::listen_args::ignored_host(args);
        let wanted = Some("127.0.0.1".to_string());
        assert_eq!(ignored(&[options.get()]), wanted);
        assert_eq!(ignored(&[port.get(), host.get()]), wanted);
        assert_eq!(ignored(&[0.0, p::undefined(), host.get()]), wanted);
        assert_eq!(ignored(&[0.0, 5.0, host.get(), p::undefined()]), wanted);
        assert_eq!(ignored(&[port.get(), number.get()]), None, "a backlog");
        assert_eq!(ignored(&[0.0]), None);
        assert_eq!(ignored(&[]), None);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn listener_reopens_the_same_cell_before_its_previous_closed_is_dispatched() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        // The compiled node:net entry installs the constructor and its
        // EventEmitter prototype before a Server can register listeners.
        unsafe { crate::native_dispatch::js_ext_net_nm_install() };
        assert!(io::enabled());
        CLOSES.with(|closes| closes.set(0));
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(server::new_server(
            io::ROUTE,
            p::undefined(),
            p::undefined(),
        ));
        let link = server::link(owner.get());
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        server::listen(owner.get(), &[0.0, host.get()]);
        let old = unsafe {
            perry_ffi::turnloop_net::link_snapshot_handle(&mut *p::server_core(link).unwrap(), link)
                .unwrap()
        };
        server::close(owner.get(), p::undefined());
        close_listener(owner.get());
        server::listen(owner.get(), &[0.0, host.get()]);
        assert_eq!(server::link(owner.get()), link);
        assert!(!unsafe {
            perry_ffi::turnloop_net::link_handle_matches(
                &mut *p::server_core(link).unwrap(),
                link,
                &old,
            )
        });
        let replacement = unsafe {
            perry_ffi::turnloop_net::link_snapshot_handle(&mut *p::server_core(link).unwrap(), link)
                .unwrap()
        };
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while CLOSES.with(Cell::get) == 0 {
            assert!(
                std::time::Instant::now() < limit,
                "old Closed was never dispatched"
            );
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        assert_eq!(CLOSES.with(Cell::get), 1);
        assert!(
            unsafe {
                perry_ffi::turnloop_net::link_handle_matches(
                    &mut *p::server_core(link).unwrap(),
                    link,
                    &replacement,
                )
            },
            "old Closed must retain the replacement driver's handle"
        );
        assert_eq!(
            server::get(owner.get(), "listening").to_bits(),
            perry_ffi::JsValue::TRUE.bits()
        );
        server::close(owner.get(), p::undefined());
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

unsafe extern "C" fn received_echo(_: *const RawClosureHeader, this: JsThis, chunk: f64) -> f64 {
    unsafe {
        let owner = this.as_f64();
        assert_eq!(
            p::own_get(owner, "marker"),
            23.0,
            "the listener receives the original object"
        );
        let bytes = crate::jsvalue_to_socket_bytes(chunk).expect("data Buffer");
        assert_eq!(bytes, b"phase-A");
        ECHO_BYTES.with(|count| count.set(count.get() + bytes.len()));
        socket::destroy(owner, p::undefined());
        close_listener(owner); // Installed after explicit release, on a live TCP socket.
        p::undefined()
    }
}

#[cfg(target_os = "linux")]
unsafe extern "C" fn churn_readable(_: *const RawClosureHeader, this: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(this.as_f64());
    assert_eq!(p::own_get(owner.get(), "churnOwner"), 11919.0);
    let value = socket::read(owner.get(), p::undefined());
    // SAFETY: value is the live JS result of reading from the rooted socket.
    if let Some(bytes) = unsafe { crate::jsvalue_to_socket_bytes(value) } {
        assert!(
            bytes.iter().all(|byte| *byte == b'x'),
            "N3 echo bytes corrupted"
        );
        ECHO_BYTES.with(|count| count.set(count.get() + bytes.len()));
    }
    p::undefined()
}

#[cfg(target_os = "linux")]
fn rss_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    status
        .lines()
        .find_map(|line| {
            line.strip_prefix("VmRSS:")
                .map(|rss| rss.split_whitespace().next().unwrap().parse().unwrap())
        })
        .unwrap()
}

/// Actual ordinary Socket owners and real loopback connections. Roots are
/// bounded by the concurrency, and all owners are released after each batch.
#[cfg(target_os = "linux")]
// 124k socket round trips: minutes at opt-level 0, so a debug `cargo test` skips it.
// Run it with `cargo test --release -p perry-ext-net -- --include-ignored`.
#[cfg_attr(debug_assertions, ignore = "needs an optimized build")]
#[test]
fn n3_fifty_thousand_sequential_and_fifty_thousand_concurrent_sockets_release_everything() {
    let _serial = crate::test_serial();
    use perry_runtime::native_payload::test_census;
    let whole_before = test_census::snapshot();
    let measured = std::thread::spawn(|| {
        use std::io::{Read, Write};
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            for _ in 0..124_576 {
                let (mut conn, _) = listener.accept().unwrap();
                conn.set_read_timeout(Some(std::time::Duration::from_secs(30))).unwrap();
                let mut bytes = [0; 8192];
                conn.read_exact(&mut bytes).unwrap();
                assert!(bytes.iter().all(|byte| *byte == b'x'));
                conn.write_all(&bytes).unwrap();
                conn.shutdown(std::net::Shutdown::Write).unwrap();
                let mut tail = [0];
                assert_eq!(conn.read(&mut tail).unwrap(), 0);
            }
        });
        let scope = TransientRootScope::enter();
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        let message = scope.root_nanbox(f64::from_bits(perry_ffi::JsValue::from_object_ptr(
            perry_ffi::alloc_buffer(&vec![b'x'; 8192])).bits()));
        let readable = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(churn_readable, 0; with_flags(perry_ffi::FN_BUILTIN)), 0) as i64);
        let mut checkpoint = 0;
        let mut floor = 0;
        let mut peak = 0;
        let mut warm_peak = 0;
        let mut before = [0; 4];
        // Warm both allocation shapes and return to the sequential shape.
        // Each phase spans more than the collector's retained-block age
        // window, so a concurrency transition is not mistaken for a leak.
        for (total, concurrency, warmup) in [(8192, 1, true), (8192, 64, true), (8192, 1, true),
                                            (50_000, 1, false), (50_000, 64, false)] {
            if !warmup && floor == 0 {
                // The last warm-up checkpoint has already collected. A
                // second back-to-back full would cool the retained arena
                // blocks and measure rewarming instead of steady churn.
                // In steady churn the blocks the collector keeps cycle by
                // a few 2 MiB blocks from one checkpoint to the next, so
                // one sample is an arbitrary phase of that cycle: the
                // floor is the highest checkpoint of the last warm-up
                // phase, the same sequential shape the measurement starts
                // with. Growth above that envelope is what a leak shows.
                assert_eq!(checkpoint, 0);
                floor = warm_peak.max(rss_kib()); peak = floor;
                before = test_census::snapshot();
                eprintln!("N3 warm rss_kib={floor} counts={before:?}");
            }
            if warmup {
                warm_peak = 0;
            }
            let mut done = 0;
            while done < total {
                let n = concurrency.min(total - done);
                {
                    let batch = TransientRootScope::enter();
                    let closes = CLOSES.with(Cell::get);
                    let echoes = ECHO_BYTES.with(Cell::get);
                    let mut owners = Vec::with_capacity(n);
                    for _ in 0..n {
                        // This is the production exported factory, not a test identity.
                        let raw = unsafe { crate::js_net_socket_alloc() };
                        let owner = batch.root_nanbox(p::boxed_addr(raw));
                        p::own_set(owner.get(), "churnOwner", 11919.0);
                        let event = batch.root_nanbox(events::string("readable"));
                        unsafe { crate::payload_abi::js_net_socket_on(p::raw_owner(owner.get()), perry_ffi::JsValue::from_bits(event.get().to_bits()).as_string_ptr() as i64, readable.get()); }
                        assert_eq!(events::listener_count(owner.get(), "readable"), 1);
                        close_listener(owner.get());
                        socket::connect(owner.get(), port as f64, host.get(), p::undefined());
                        socket::end(owner.get(), message.get(), p::undefined(), p::undefined());
                        owners.push(owner);
                    }
                    let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    while CLOSES.with(Cell::get) < closes + n {
                        if std::time::Instant::now() >= limit {
                            for owner in &owners {
                                if let Ok(payload) = unsafe { p::socket_ptr(socket::link(owner.get())) } {
                                    let fields = unsafe { &(*payload).ext };
                                    eprintln!("N3 stalled done={done} total={total} connecting={} opened={} read_started={} read_ended={} read_end_emitted={} write_ended={} shutdown_done={} buffered={} bytes_read={} bytes_written={}", fields.connecting, fields.opened, fields.read_started, fields.read_ended, fields.read_end_emitted, fields.write_ended, fields.shutdown_done, fields.read_buffer.len(), fields.bytes_read, fields.bytes_written);
                                }
                            }
                            panic!("N3 connection or close stalled");
                        }
                        perry_runtime::event_pump::js_loop_turn_bounded(2);
                        perry_runtime::promise::js_promise_run_microtasks();
                    }
                    assert_eq!(ECHO_BYTES.with(Cell::get), echoes + n * 8192);
                    for owner in &owners {
                        let cell = socket::link(owner.get()).raw() as *const perry_runtime::native_handle::NativeHandleHeader;
                        unsafe {
                            assert!((*cell).resource_ptr.is_null(), "N3 explicit close retained T");
                            assert_eq!((*cell).external_bytes, 0);
                            assert_eq!((*cell).refs, 0, "N3 terminal completion retained a ref");
                        }
                    }
                    assert_eq!(perry_runtime::turnloop_net::live_handles(), 0, "N3 driver census retained a handle");
                }
                done += n; checkpoint += n;
                if checkpoint >= 1024 {
                    checkpoint = 0;
                    perry_runtime::gc::native_payload_test_collect_full();
                    if warmup {
                        warm_peak = warm_peak.max(rss_kib());
                    } else {
                        peak = peak.max(rss_kib());
                        assert!(peak.saturating_sub(floor) < 4096,
                            "N3 RSS grew by {} KiB after warm-up (total={total}, done={done}, counts={:?})", peak.saturating_sub(floor), test_census::snapshot());
                    }
                }
            }
        }
        peer.join().unwrap();
        perry_runtime::gc::native_payload_test_collect_full();
        let after = test_census::snapshot();
        assert_eq!(after[0] - before[0], 100_000);
        assert_eq!(after[2] - before[2], 100_000, "N3 not every T was dropped");
        assert_eq!(after[3], 0, "N3 total cell refs must be zero");
        eprintln!("N3 sequential=50000 concurrent=50000 width=64 rss_warm_kib={floor} rss_peak_kib={peak} delta_kib={} created=100000 drops=100000 live=0 refs=0", peak.saturating_sub(floor));
        perry_runtime::agent::retire_agent(agent);
        (before, after)
    }).join().unwrap();
    let final_counts = test_census::snapshot();
    // Thread heap teardown also collects the last conservative stack survivor.
    let created = final_counts[0] - whole_before[0];
    let finalized = final_counts[1] - whole_before[1];
    let drops = final_counts[2] - whole_before[2];
    assert_eq!(created, 124_576);
    assert_eq!(created, finalized, "N3 created cells must all be finalized");
    assert_eq!(created, drops, "N3 created cells must all drop their T");
    assert_eq!(final_counts[3], 0);
    assert_eq!(measured.1[0] - measured.0[0], 100_000);
    eprintln!(
        "N3 after worker including warm-up: created={created} finalized={finalized} drops={drops} refs={}",
        final_counts[3]
    );
}

#[test]
fn connected_socket_echo_reopens_with_its_same_owner_and_cell() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        use std::io::{Read, Write};
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        CLOSES.with(|count| count.set(0));
        ECHO_BYTES.with(|count| count.set(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut conn, _) = listener.accept().unwrap();
                conn.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                    .unwrap();
                let mut bytes = [0; 7];
                conn.read_exact(&mut bytes).unwrap();
                assert_eq!(&bytes, b"phase-A");
                conn.write_all(&bytes).unwrap();
                let mut tail = [0];
                assert_eq!(
                    conn.read(&mut tail).unwrap(),
                    0,
                    "destroy closed the real peer descriptor"
                );
            }
        });
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let cell = socket::link(owner.get());
        p::own_set(owner.get(), "marker", 23.0);
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(received_echo, 1; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        let message = scope.root_nanbox(events::string("phase-A"));
        for round in 1..=2 {
            socket::once(owner.get(), "data", p::boxed_addr(callback.get()));
            socket::connect(owner.get(), port as f64, host.get(), p::undefined());
            socket::write(owner.get(), message.get(), p::undefined(), p::undefined());
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while CLOSES.with(Cell::get) < round {
                assert!(
                    std::time::Instant::now() < limit,
                    "echo/terminal close stalled"
                );
                perry_runtime::event_pump::js_loop_turn_bounded(2);
                perry_runtime::promise::js_promise_run_microtasks();
            }
            assert_eq!(socket::link(owner.get()), cell);
            assert!(unsafe { p::socket_ptr(cell) }.is_err());
            assert_eq!(ECHO_BYTES.with(Cell::get), 7 * round);
        }
        peer.join().unwrap();
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn n9_localhost_retry_and_pending_resolve_reopen_keep_identity_and_preconnect_writes() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        use perry_runtime::turnloop_net::transport as core_test;
        use std::io::{Read, Write};
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        CLOSES.with(|count| count.set(0));
        ECHO_BYTES.with(|count| count.set(0));
        let old_listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        old_listener.set_nonblocking(true).unwrap();
        let old_address = old_listener.local_addr().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = std::thread::spawn(move || {
            let (mut conn, _) = listener.accept().unwrap();
            conn.set_read_timeout(Some(std::time::Duration::from_secs(10)))
                .unwrap();
            let mut bytes = [0; 7];
            conn.read_exact(&mut bytes).unwrap();
            assert_eq!(
                &bytes, b"phase-A",
                "N9 only the reopened plan's write may arrive"
            );
            conn.write_all(&bytes).unwrap();
            let mut tail = [0];
            assert_eq!(conn.read(&mut tail).unwrap(), 0);
        });
        let scope = TransientRootScope::enter();
        let raw = unsafe { crate::js_net_socket_alloc() };
        let owner = scope.root_nanbox(p::boxed_addr(raw));
        let cell = socket::link(owner.get());
        let runtime_link = cell.raw();
        let host = scope.root_nanbox(events::string("localhost"));
        let old_message = scope.root_nanbox(events::string("oldplan"));
        let message = scope.root_nanbox(events::string("phase-A"));
        p::own_set(owner.get(), "marker", 23.0);
        socket::connect(
            owner.get(),
            old_address.port() as f64,
            host.get(),
            p::undefined(),
        );
        socket::write(
            owner.get(),
            old_message.get(),
            p::undefined(),
            p::undefined(),
        );
        let old_op = unsafe { core_test::pending_resolve_for_test(runtime_link) }
            .expect("N9 old resolve really pending");
        socket::destroy(owner.get(), p::undefined());
        close_listener(owner.get());
        socket::connect(owner.get(), port as f64, host.get(), p::undefined());
        assert_eq!(
            socket::link(owner.get()),
            cell,
            "N9 reopen retains its cell and object"
        );
        let new_op = unsafe { core_test::pending_resolve_for_test(runtime_link) }
            .expect("N9 replacement resolve really pending");
        assert_ne!(old_op, new_op, "N9 resolve incarnations differ");
        // Reproduce a delayed answer from the old operation deterministically,
        // before draining either real resolver result. No synthetic ref is owed.
        unsafe {
            core_test::replay_resolve_for_test(runtime_link, old_op, vec![old_address]);
        }
        assert_eq!(
            unsafe { core_test::pending_resolve_for_test(runtime_link) },
            Some(new_op),
            "N9 stale resolver result must not replace the new plan"
        );
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(received_echo, 1; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        socket::once(owner.get(), "data", p::boxed_addr(callback.get()));
        socket::end(owner.get(), message.get(), p::undefined(), p::undefined());
        let header = cell.raw() as *const perry_runtime::native_handle::NativeHandleHeader;
        // The answer of the old resolve can arrive after both closes.
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while CLOSES.with(Cell::get) < 2 || unsafe { (*header).refs } != 0 {
            assert!(
                std::time::Instant::now() < limit,
                "N9 DNS retry or close stalled"
            );
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        peer.join().unwrap();
        assert_eq!(ECHO_BYTES.with(Cell::get), 7);
        assert_eq!(
            old_listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "N9 the stale address must never get a connection"
        );
        assert_eq!(socket::link(owner.get()), cell);
        assert_eq!(
            unsafe { (*header).refs },
            0,
            "N9 both resolver completions and close release refs"
        );
        assert_eq!(perry_runtime::turnloop_net::live_handles(), 0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn n4_a_destroyed_socket_cell_cannot_be_reused_before_its_owed_closed() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        use perry_runtime::native_payload::test_census;
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        CLOSES.with(|count| count.set(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let before = test_census::snapshot();
        let old_cell;
        {
            let scope = TransientRootScope::enter();
            let raw = unsafe { crate::js_net_socket_alloc() };
            let owner = scope.root_nanbox(p::boxed_addr(raw));
            let host = scope.root_nanbox(events::string("127.0.0.1"));
            socket::connect(owner.get(), port as f64, host.get(), p::undefined());
            old_cell = socket::link(owner.get()).raw();
            socket::destroy(owner.get(), p::undefined());
            close_listener(owner.get());
        }
        // No ordinary root remains. Only the completion's cell ref can keep
        // this owner graph alive across this collection and allocator churn.
        perry_runtime::gc::native_payload_test_collect_full();
        assert_eq!(
            test_census::snapshot()[1],
            before[1],
            "N4 an owed Closed must prevent cell finalization"
        );
        let cell = old_cell as *const perry_runtime::native_handle::NativeHandleHeader;
        assert_eq!(
            unsafe { (*cell).refs },
            2,
            "N4 the owed Closed and its close-phase entry"
        );
        assert!(unsafe { (*cell).resource_ptr.is_null() });
        for _ in 0..512 {
            let scope = TransientRootScope::enter();
            let raw = unsafe { crate::js_net_socket_alloc() };
            let replacement = scope.root_nanbox(p::boxed_addr(raw));
            assert_ne!(
                socket::link(replacement.get()).raw(),
                old_cell,
                "N4 a new object must not reuse an owed completion's cell"
            );
            socket::destroy(replacement.get(), p::undefined());
        }
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while CLOSES.with(Cell::get) == 0 {
            assert!(
                std::time::Instant::now() < limit,
                "N4 old owner's close stalled"
            );
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        assert_eq!(
            CLOSES.with(Cell::get),
            1,
            "N4 the completion must reach its original object exactly once"
        );
        perry_runtime::gc::native_payload_test_collect_full();
        assert_eq!(perry_runtime::turnloop_net::live_handles(), 0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn retained_cork_capacity_is_reported_and_explicit_close_releases_it() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let link = socket::link(owner.get());
        let cell = link.raw() as *const perry_runtime::native_handle::NativeHandleHeader;
        let initial = unsafe { (*cell).external_bytes };
        assert!(initial >= std::mem::size_of::<p::SocketPayload>() as u64);
        socket::cork(owner.get(), false);
        let bytes = vec![b'x'; 16 * 1024];
        let chunk = scope.root_nanbox(f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(perry_ffi::alloc_buffer(&bytes)).bits(),
        ));
        socket::write(owner.get(), chunk.get(), p::undefined(), p::undefined());
        assert!(
            unsafe { (*cell).external_bytes } >= initial + bytes.len() as u64,
            "the retained native cork buffer must contribute to GC pressure"
        );
        socket::destroy(owner.get(), p::undefined());
        assert_eq!(
            unsafe { (*cell).external_bytes },
            0,
            "explicit close releases both the buffer and its GC pressure now"
        );
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

fn assert_current_resource(resource: f64) {
    let scope = TransientRootScope::enter();
    let expected = scope.root_nanbox(resource);
    assert_eq!(
        perry_runtime::async_hooks::js_async_hooks_execution_async_resource().to_bits(),
        expected.get().to_bits()
    );
    // The provider token names its GC state; JavaScript exposes a separate serial.
    let expected_id =
        perry_runtime::async_hooks::js_async_resource_async_id(p::raw_owner(expected.get()));
    assert_eq!(
        perry_runtime::async_hooks::js_async_hooks_execution_async_id(),
        expected_id
    );
}

unsafe extern "C" fn saw_close_in_resource(
    closure: *const RawClosureHeader,
    _: JsThis,
    _: f64,
) -> f64 {
    assert_current_resource(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    CLOSES.with(|closes| closes.set(closes.get() + 1));
    p::undefined()
}

#[cfg(unix)]
#[test]
fn async_write_completion_uses_the_socket_resource_once_and_restores_the_caller() {
    use perry_runtime::async_hooks::js_async_hooks_execution_async_id;
    use std::os::fd::IntoRawFd;

    unsafe extern "C" fn completed(closure: *const RawClosureHeader, _: JsThis, error: f64) -> f64 {
        assert!(perry_ffi::JsValue::from_bits(error.to_bits()).is_null());
        unsafe {
            let calls = perry_ffi::closure_capture_f64(closure, 1);
            perry_ffi::set_closure_capture_f64(closure.cast_mut(), 1, calls + 1.0);
            assert_current_resource(perry_ffi::closure_capture_f64(closure, 0));
        }
        p::undefined()
    }

    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        perry_runtime::feature_hooks::js_runtime_install_async_hooks();
        let agent = perry_runtime::agent::enter_worker_agent();
        let scope = TransientRootScope::enter();
        let (stream, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
        let owner = scope.root_nanbox(socket::adopt_pipe(
            p::undefined(),
            stream.into_raw_fd() as f64,
        ));
        let resource = scope.root_nanbox(super::payload_provider::resource(owner.get()));
        assert!(super::payload_provider::id(resource.get()) > 0);
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(completed, 1; with_flags(perry_ffi::FN_BUILTIN)),
            2,
        ) as i64);
        let cb = || callback.get() as *mut RawClosureHeader;
        unsafe {
            perry_ffi::set_closure_capture_f64(cb(), 0, resource.get());
            perry_ffi::set_closure_capture_f64(cb(), 1, 0.0);
        }
        let caller = js_async_hooks_execution_async_id();
        let user = socket::write_callback(owner.get(), p::boxed_addr(callback.get()));
        assert_ne!(user, 0);
        // Inject a deferred acknowledgement instead of relying on kernel buffer pressure.
        io::wrote(owner.get(), user, 1, 0, false);
        assert_eq!(js_async_hooks_execution_async_id(), caller);
        assert_eq!(unsafe { perry_ffi::closure_capture_f64(cb(), 1) }, 1.0);
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(unsafe { perry_ffi::closure_capture_f64(cb(), 1) }, 1.0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(unix)]
#[test]
fn pending_writes_share_the_resource_of_the_first_until_the_last_completes() {
    use super::payload_provider as provider;
    use std::os::fd::IntoRawFd;

    unsafe extern "C" fn completed(closure: *const RawClosureHeader, _: JsThis, _: f64) -> f64 {
        unsafe {
            assert_current_resource(perry_ffi::closure_capture_f64(closure, 0));
            let calls = perry_ffi::closure_capture_f64(closure, 1);
            perry_ffi::set_closure_capture_f64(closure.cast_mut(), 1, calls + 1.0);
        }
        p::undefined()
    }

    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        perry_runtime::feature_hooks::js_runtime_install_async_hooks();
        let agent = perry_runtime::agent::enter_worker_agent();
        let scope = TransientRootScope::enter();
        let (stream, _peer) = std::os::unix::net::UnixStream::pair().unwrap();
        let owner = scope.root_nanbox(socket::adopt_pipe(
            p::undefined(),
            stream.into_raw_fd() as f64,
        ));
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(completed, 1; with_flags(perry_ffi::FN_BUILTIN)),
            2,
        ) as i64);
        let cb = || callback.get() as *mut RawClosureHeader;
        unsafe { perry_ffi::set_closure_capture_f64(cb(), 1, 0.0) };
        for _ in 0..2 {
            let write = || {
                let user = socket::write_callback(owner.get(), p::boxed_addr(callback.get()));
                provider::wrote_in_part(owner.get());
                user
            };
            let (first, second) = (write(), write());
            let resource = scope.root_nanbox(provider::write_resource(owner.get()));
            let id = provider::id(resource.get());
            assert_ne!(id, provider::id(provider::resource(owner.get())));
            unsafe { perry_ffi::set_closure_capture_f64(cb(), 0, resource.get()) };
            io::wrote(owner.get(), first, 1, 1, false);
            assert!(perry_runtime::async_hooks::resource_tracked_for_test(id));
            io::wrote(owner.get(), second, 1, 0, false);
            assert!(!perry_runtime::async_hooks::resource_tracked_for_test(id));
        }
        assert_eq!(unsafe { perry_ffi::closure_capture_f64(cb(), 1) }, 4.0);
        socket::destroy(owner.get(), p::undefined());
        perry_runtime::promise::js_promise_run_microtasks();
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn idle_close_keeps_its_owned_async_resource_until_the_late_listener_runs() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        // A provider has an id only where async hooks are installed.
        perry_runtime::feature_hooks::js_runtime_install_async_hooks();
        let agent = perry_runtime::agent::enter_worker_agent();
        // An async_hooks import installs the provider dispatch in a compiled program.
        perry_runtime::feature_hooks::js_runtime_install_async_hooks();
        CLOSES.with(|count| count.set(0));
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let resource = scope.root_nanbox(super::payload_provider::resource(owner.get()));
        let id = super::payload_provider::id(resource.get());
        assert!(id > 0);
        assert!(perry_runtime::async_hooks::resource_tracked_for_test(id));
        socket::destroy(owner.get(), p::undefined());
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(saw_close_in_resource, 1; with_flags(perry_ffi::FN_BUILTIN)), 1) as i64);
        unsafe { perry_ffi::set_closure_capture_f64(callback.get() as *mut RawClosureHeader, 0, resource.get()); }
        socket::once(owner.get(), "close", p::boxed_addr(callback.get()));
        perry_runtime::promise::js_promise_run_microtasks();
        assert_eq!(CLOSES.with(Cell::get), 1);
        assert!(!perry_runtime::async_hooks::resource_tracked_for_test(id), "terminal delivery retires the existing provider metadata");
        assert_eq!(perry_runtime::async_hooks::js_async_hooks_execution_async_id(), 0.0);
        perry_runtime::agent::retire_agent(agent);
    }).join().unwrap();
}

#[test]
fn socket_and_server_initialize_the_actual_subclass_receiver() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        let scope = TransientRootScope::enter();
        for is_server in [false, true] {
            let raw = perry_runtime::object::js_object_alloc(12345, 0);
            let owner = scope.root_nanbox(perry_runtime::value::js_nanbox_pointer(raw as i64));
            let prototype = scope.root_nanbox(perry_runtime::object::js_object_get_prototype_of(
                owner.get(),
            ));
            p::own_set(owner.get(), "extra", 17.0);
            let result = if is_server {
                server::initialize_server(
                    io::ROUTE,
                    p::undefined(),
                    p::undefined(),
                    Some(owner.get()),
                )
            } else {
                socket::initialize_socket(io::ROUTE, p::undefined(), u64::MAX, Some(owner.get()))
            };
            assert_eq!(result.to_bits(), owner.get().to_bits());
            assert_eq!(
                perry_runtime::object::js_object_get_class_id(
                    p::raw_owner(owner.get()) as *const perry_runtime::ObjectHeader
                ),
                12345
            );
            assert_eq!(
                perry_runtime::object::js_object_get_prototype_of(owner.get()).to_bits(),
                prototype.get().to_bits()
            );
            assert_eq!(p::own_get(owner.get(), "extra"), 17.0);
            if is_server {
                server::close(owner.get(), p::undefined());
            } else {
                socket::destroy(owner.get(), p::undefined());
            }
            perry_runtime::promise::js_promise_run_microtasks();
            assert_eq!(p::own_get(owner.get(), "extra"), 17.0);
        }
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

thread_local! { static PIPE_BYTES: Cell<usize> = const { Cell::new(0) }; }
unsafe extern "C" fn pipe_write(closure: *const RawClosureHeader, this: JsThis, chunk: f64) -> f64 {
    unsafe {
        assert_eq!(
            this.as_f64().to_bits(),
            perry_ffi::closure_capture_f64(closure, 0).to_bits()
        );
        let bytes = crate::jsvalue_to_socket_bytes(chunk).unwrap();
        PIPE_BYTES.with(|count| count.set(count.get() + bytes.len()));
        f64::from_bits(perry_ffi::JsValue::TRUE.bits())
    }
}
#[test]
fn socket_pipe_forwards_data_to_an_ordinary_destination_and_unpipe_removes_it() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        PIPE_BYTES.with(|count| count.set(0));
        let scope = TransientRootScope::enter();
        let source = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let dest = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        let write = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(pipe_write, 1; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        ) as i64);
        unsafe {
            perry_ffi::set_closure_capture_f64(write.get() as *mut RawClosureHeader, 0, dest.get());
        }
        p::own_set(dest.get(), "write", p::boxed_addr(write.get()));
        assert_eq!(
            super::payload_pipe::pipe(source.get(), dest.get(), p::undefined()).to_bits(),
            dest.get().to_bits()
        );
        socket::data(source.get(), b"phase-A");
        assert_eq!(PIPE_BYTES.with(Cell::get), 7);
        super::payload_pipe::unpipe(source.get(), dest.get());
        socket::data(source.get(), b"not forwarded");
        assert_eq!(PIPE_BYTES.with(Cell::get), 7);
        socket::destroy(source.get(), p::undefined());
        perry_runtime::promise::js_promise_run_microtasks();
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn relisten_keeps_children_of_both_listener_incarnations_in_the_ownership_graph() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(server::new_server(
            io::ROUTE,
            p::undefined(),
            p::undefined(),
        ));
        let cell = server::link(owner.get());
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        let mut peers = Vec::new();
        for count in 1..=2 {
            server::listen(owner.get(), &[0.0, host.get()]);
            assert_eq!(server::link(owner.get()), cell);
            let port = unsafe {
                perry_ffi::turnloop_net::link_local_address(
                    &mut *p::server_core(cell).unwrap(),
                    cell,
                )
                .unwrap()
                .port
            };
            peers.push(std::net::TcpStream::connect(("127.0.0.1", port)).unwrap());
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                let mut observed = 0;
                crate::native_transport::for_each_server_child(owner.get(), |_| observed += 1);
                if observed == count {
                    break;
                }
                assert!(
                    std::time::Instant::now() < limit,
                    "ownership graph must include children from the closed listener incarnation"
                );
                perry_runtime::event_pump::js_loop_turn_bounded(2);
                perry_runtime::promise::js_promise_run_microtasks();
            }
            if count == 1 {
                server::close(owner.get(), p::undefined());
            }
        }
        let mut destroyed = 0;
        crate::native_transport::for_each_server_child(owner.get(), |child| {
            socket::destroy(child.value(), p::undefined());
            destroyed += 1;
        });
        assert_eq!(destroyed, 2);
        assert_eq!(server::get(owner.get(), "_connections"), 0.0);
        crate::native_transport::for_each_server_child(owner.get(), |_| {
            panic!("destroyed child still in the listener group before native close")
        });
        server::close(owner.get(), p::undefined());
        drop(peers);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn a_closing_child_leaves_the_listener_group_array_in_place_and_in_order() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(server::new_server(
            io::ROUTE,
            p::undefined(),
            p::undefined(),
        ));
        let cell = server::link(owner.get());
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        server::listen(owner.get(), &[0.0, host.get()]);
        let port = unsafe {
            perry_ffi::turnloop_net::link_local_address(&mut *p::server_core(cell).unwrap(), cell)
                .unwrap()
                .port
        };
        let live = || {
            let mut children = Vec::new();
            crate::native_transport::for_each_server_child(owner.get(), |child| {
                children.push(child.value())
            });
            // Rooted here: a root made inside the visitor dies with its scope.
            children
                .into_iter()
                .map(|child| scope.root_nanbox(child))
                .collect::<Vec<_>>()
        };
        let _peers: Vec<_> = (0..5)
            .map(|_| std::net::TcpStream::connect(("127.0.0.1", port)).unwrap())
            .collect();
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while live().len() < 5 {
            assert!(std::time::Instant::now() < limit, "accept stalled");
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        let children = live();
        let array = || {
            let state = server::state(owner.get());
            p::own_get(p::own_get(state, "activeGroup"), "children").to_bits()
        };
        let before = array();
        let mut expected = vec![0usize, 1, 2, 3, 4];
        // Middle, first, last, then one that already left.
        for closing in [2usize, 0, 4, 2] {
            socket::destroy(children[closing].get(), p::undefined());
            expected.retain(|&index| index != closing);
            assert_eq!(array(), before, "a close must not replace the array");
            let left: Vec<_> = live().iter().map(|child| child.get().to_bits()).collect();
            let want: Vec<_> = expected
                .iter()
                .map(|&index| children[index].get().to_bits())
                .collect();
            assert_eq!(left, want);
            assert_eq!(
                server::get(owner.get(), "_connections"),
                expected.len() as f64
            );
        }
        for index in expected {
            socket::destroy(children[index].get(), p::undefined());
        }
        assert!(live().is_empty());
        server::close(owner.get(), p::undefined());
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn n6_socket_worker_teardown_with_closed_queued_releases_fds_without_js() {
    let _serial = crate::test_serial();
    fn fds() -> usize {
        std::fs::read_dir("/proc/self/fd").unwrap().count()
    }
    let baseline = fds();
    std::thread::spawn(move || {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        CLOSES.with(|count| count.set(0));
        let scope = TransientRootScope::enter();
        let raw = unsafe { crate::js_net_create_server(0, 0) };
        let owner = scope.root_nanbox(p::boxed_addr(raw));
        close_listener(owner.get());
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        server::listen(owner.get(), &[0.0, host.get()]);
        let cell = server::link(owner.get());
        let port = unsafe {
            perry_ffi::turnloop_net::link_local_address(&mut *p::server_core(cell).unwrap(), cell)
                .unwrap()
                .port
        };
        let mut clients = Vec::new();
        for _ in 0..64 {
            let raw = unsafe { crate::js_net_socket_alloc() };
            let client = scope.root_nanbox(p::boxed_addr(raw));
            close_listener(client.get());
            socket::connect(client.get(), port as f64, host.get(), p::undefined());
            clients.push(client);
        }
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let mut accepted = 0;
            crate::native_transport::for_each_server_child(owner.get(), |_| accepted += 1);
            if accepted == 64 {
                break;
            }
            assert!(std::time::Instant::now() < limit, "N6 accept stalled");
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        let live = fds();
        assert!(
            live >= baseline + 129,
            "N6 must actually own 129 socket descriptors"
        );
        for client in &clients {
            socket::destroy(client.get(), p::undefined());
        }
        crate::native_transport::for_each_server_child(owner.get(), |child| {
            close_listener(child.value());
            socket::destroy(child.value(), p::undefined());
        });
        server::close(owner.get(), p::undefined());
        assert_eq!(CLOSES.with(Cell::get), 0, "N6 Closed really remains queued");
        perry_runtime::agent::retire_agent(agent);
        assert_eq!(CLOSES.with(Cell::get), 0, "N6 teardown may not dispatch JS");
        assert_eq!(
            fds(),
            baseline,
            "N6 worker teardown must release socket and driver descriptors before returning"
        );
        eprintln!(
            "N6 Socket owners: fd baseline={baseline} live={live} retired={} JS close callbacks=0",
            fds()
        );
    })
    .join()
    .unwrap();
    assert_eq!(
        fds(),
        baseline,
        "N6 the main thread continues without leaked descriptors"
    );
}

#[test]
fn tls_wrapper_keeps_the_parent_cell_handle_and_pending_read_and_disposes_both_payloads() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        use perry_ffi::native_payload as np;
        let agent = perry_runtime::agent::enter_worker_agent();
        CLOSES.with(|count| count.set(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let scope = TransientRootScope::enter();
        let parent = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let parent_link = p::socket_link(parent.get()).unwrap();
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        socket::connect(
            parent.get(),
            listener.local_addr().unwrap().port() as f64,
            host.get(),
            p::undefined(),
        );
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !unsafe { (*p::socket_ptr(parent_link).unwrap()).ext.opened } {
            assert!(
                std::time::Instant::now() < limit,
                "TLS parent connect stalled"
            );
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        let (peer, _) = listener.accept().unwrap();
        socket::set_paused(parent.get(), false);
        let before = unsafe {
            let core = &*(p::socket_core(parent_link).unwrap()
                as *const perry_runtime::turnloop_net::transport::TransportCore);
            (
                format!("{:?}", core.handle()),
                format!("{:?}", core.read_op()),
            )
        };
        assert_ne!(before.1, "None", "TLS wrapper must inherit an armed read");
        let wrapper = scope.root_nanbox(socket::new_tls_wrapper(parent.get()));
        let wrapper_link = p::socket_link(wrapper.get()).unwrap();
        assert_ne!(wrapper.get().to_bits(), parent.get().to_bits());
        assert_ne!(
            wrapper_link, parent_link,
            "the wrapper has its own ordinary payload owner"
        );
        assert_eq!(socket::link(wrapper.get()), parent_link);
        assert_eq!(
            unsafe { np::link_event_owner(parent_link) }
                .unwrap()
                .to_bits(),
            parent.get().to_bits()
        );
        let after = unsafe {
            let core = &*(p::socket_core(parent_link).unwrap()
                as *const perry_runtime::turnloop_net::transport::TransportCore);
            assert_eq!(core.route(), io::TLS_SUBSYSTEM);
            (
                format!("{:?}", core.handle()),
                format!("{:?}", core.read_op()),
            )
        };
        assert_eq!(
            before, after,
            "TLS wrapping changes only the parent core route"
        );
        socket::destroy(parent.get(), p::undefined());
        assert_eq!(
            np::lifecycle(parent.get(), &p::SOCKET),
            Ok(np::Lifecycle::Closed)
        );
        assert_eq!(
            np::lifecycle(wrapper.get(), &p::SOCKET),
            Ok(np::Lifecycle::Closed)
        );
        close_listener(parent.get());
        close_listener(wrapper.get());
        while CLOSES.with(Cell::get) != 2 {
            assert!(
                std::time::Instant::now() < limit,
                "TLS wrapper/parent late close stalled"
            );
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        assert_eq!(
            unsafe {
                (*(parent_link.raw() as *const perry_runtime::native_handle::NativeHandleHeader))
                    .refs
            },
            0
        );
        assert_eq!(
            unsafe {
                (*(wrapper_link.raw() as *const perry_runtime::native_handle::NativeHandleHeader))
                    .refs
            },
            0
        );
        drop(peer);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

unsafe extern "C" fn reopen_parent_on_wrapper_close(
    closure: *const RawClosureHeader,
    _: JsThis,
    _: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let parent = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let port = perry_ffi::closure_capture_f64(closure, 1);
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        socket::connect(parent.get(), port, host.get(), p::undefined());
        CLOSES.with(|closes| closes.set(closes.get() + 1));
        p::undefined()
    }
}

#[test]
fn tls_wrapper_close_listener_can_reopen_its_parent_before_the_parent_close_listener() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        CLOSES.with(|count| count.set(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let scope = TransientRootScope::enter();
        let parent = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let host = scope.root_nanbox(events::string("127.0.0.1"));
        let port = listener.local_addr().unwrap().port() as f64;
        socket::connect(parent.get(), port, host.get(), p::undefined());
        let parent_link = socket::link(parent.get());
        let wrapper = scope.root_nanbox(socket::new_tls_wrapper(parent.get()));
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(reopen_parent_on_wrapper_close, 1; with_flags(perry_ffi::FN_BUILTIN)), 2) as i64);
        unsafe {
            perry_ffi::set_closure_capture_f64(callback.get() as *mut RawClosureHeader, 0, parent.get());
            perry_ffi::set_closure_capture_f64(callback.get() as *mut RawClosureHeader, 1, port);
        }
        socket::once(wrapper.get(), "close", p::boxed_addr(callback.get()));
        socket::destroy(wrapper.get(), p::undefined());
        close_listener(parent.get());
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while CLOSES.with(Cell::get) != 2 {
            assert!(std::time::Instant::now() < limit, "TLS wrapper reentrant reopen stalled");
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        assert_eq!(socket::link(parent.get()), parent_link);
        assert_eq!(perry_ffi::native_payload::lifecycle(parent.get(), &p::SOCKET), Ok(perry_ffi::native_payload::Lifecycle::Open));
        assert!(unsafe { perry_ffi::turnloop_net::link_handle_parts(&mut *p::socket_core(parent_link).unwrap(), parent_link) }.is_some(), "the old wrapper/parent close may not retire the replacement handle");
        let old_write = scope.root_nanbox(events::string("old wrapper"));
        assert_eq!(socket::write(wrapper.get(), old_write.get(), p::undefined(), p::undefined()).to_bits(), perry_ffi::JsValue::FALSE.bits(), "a disposed wrapper may not write to its reopened parent's new handle");
        assert_ne!(socket::link(wrapper.get()), parent_link);
        socket::destroy(parent.get(), p::undefined());
        perry_runtime::agent::retire_agent(agent);
    }).join().unwrap();
}

unsafe extern "C" fn refused_then_live_lookup(
    _: *const RawClosureHeader,
    _: JsThis,
    _host: f64,
    _options: f64,
    callback: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let callback = scope.root_nanbox(callback);
        let mut addresses = scope.root_addr(perry_ffi::js_array_alloc(0) as i64);
        for (address, family) in [("::1", 6.0), ("127.0.0.1", 4.0)] {
            let entry = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
            p::own_set(entry.get(), "address", events::string(address));
            p::own_set(entry.get(), "family", family);
            let grown = perry_ffi::js_array_push(
                addresses.get() as *mut perry_ffi::ArrayHeader,
                perry_ffi::JsValue::from_bits(entry.get().to_bits()),
            );
            addresses = scope.root_addr(grown as i64);
        }
        let null = f64::from_bits(perry_ffi::JsValue::NULL.bits());
        events::call(
            callback.get(),
            JsThis::UNDEFINED,
            &[null, p::boxed_addr(addresses.get())],
        );
        p::undefined()
    }
}

unsafe extern "C" fn destroy_on_connect(_: *const RawClosureHeader, this: JsThis) -> f64 {
    ECHO_BYTES.with(|count| count.set(count.get() + 1));
    socket::destroy(this.as_f64(), p::undefined());
    p::undefined()
}

#[test]
fn caller_lookup_plan_skips_the_resolver_and_releases_every_attempt_ref() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        use perry_runtime::turnloop_net::transport as core_test;
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        CLOSES.with(|count| count.set(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let peer = std::thread::spawn(move || {
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                match listener.accept() {
                    Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                        if std::time::Instant::now() > limit {
                            return Err(err);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    accepted => return accepted.map(|_| ()),
                }
            }
        });
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let cell = socket::link(owner.get());
        ECHO_BYTES.with(|count| count.set(0));
        let options = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        p::own_set(options.get(), "host", events::string("custom.test"));
        p::own_set(options.get(), "port", f64::from(port));
        let lookup = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(refused_then_live_lookup, 3; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        p::own_set(options.get(), "lookup", p::boxed_addr(lookup.get()));
        let connected = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(destroy_on_connect, 0; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        close_listener(owner.get());
        socket::connect(owner.get(), options.get(), p::boxed_addr(connected.get()), p::undefined());
        assert_eq!(
            unsafe { core_test::pending_resolve_for_test(cell.raw()) },
            None,
            "the caller's answer replaces the resolver"
        );
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while CLOSES.with(Cell::get) < 1 {
            assert!(std::time::Instant::now() < limit, "lookup fallback stalled");
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        peer.join().unwrap().expect("the live address was accepted");
        assert_eq!(
            ECHO_BYTES.with(Cell::get),
            1,
            "the refused address fell back to the live one"
        );
        let header = cell.raw() as *const perry_runtime::native_handle::NativeHandleHeader;
        assert_eq!(unsafe { (*header).refs }, 0, "every attempt released its ref");
        assert_eq!(perry_runtime::turnloop_net::live_handles(), 0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

unsafe extern "C" fn park_lookup(
    closure: *const RawClosureHeader,
    _: JsThis,
    _host: f64,
    _options: f64,
    callback: f64,
) -> f64 {
    unsafe {
        p::own_set(
            perry_ffi::closure_capture_f64(closure, 0),
            "parked",
            callback,
        );
        p::undefined()
    }
}

unsafe extern "C" fn fail_lookup(
    _: *const RawClosureHeader,
    _: JsThis,
    _host: f64,
    _options: f64,
    callback: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(callback);
    let err = scope.root_nanbox(socket::error("ENOTFOUND", "stale failure"));
    events::call(callback.get(), JsThis::UNDEFINED, &[err.get()]);
    p::undefined()
}

/// Connect a socket through `lookup`, then destroy it and connect it again to
/// `127.0.0.1`, returning how many connections the listener accepted once the
/// second connect is done.
fn reconnect_past_a_lookup(lookup: f64, holder: f64, answer_late: bool) -> usize {
    let scope = TransientRootScope::enter();
    let lookup = scope.root_nanbox(lookup);
    let holder = scope.root_nanbox(holder);
    CLOSES.with(|count| count.set(0));
    ECHO_BYTES.with(|count| count.set(0));
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
    let options = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    p::own_set(options.get(), "host", events::string("stale.test"));
    p::own_set(options.get(), "port", f64::from(port));
    p::own_set(options.get(), "lookup", lookup.get());
    socket::connect(owner.get(), options.get(), p::undefined(), p::undefined());
    socket::destroy(owner.get(), p::undefined());
    let connected = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(destroy_on_connect, 0; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    ) as i64);
    let host = scope.root_nanbox(events::string("127.0.0.1"));
    socket::connect(
        owner.get(),
        f64::from(port),
        host.get(),
        p::boxed_addr(connected.get()),
    );
    close_listener(owner.get());
    if answer_late {
        let parked = scope.root_nanbox(p::own_get(holder.get(), "parked"));
        let entry = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        p::own_set(entry.get(), "address", events::string("127.0.0.1"));
        p::own_set(entry.get(), "family", 4.0);
        let answer = scope.root_addr(unsafe { perry_ffi::js_array_alloc(0) } as i64);
        let answer = scope.root_addr(unsafe {
            perry_ffi::js_array_push(
                answer.get() as *mut perry_ffi::ArrayHeader,
                perry_ffi::JsValue::from_bits(entry.get().to_bits()),
            )
        } as i64);
        let null = f64::from_bits(perry_ffi::JsValue::NULL.bits());
        events::call(
            parked.get(),
            JsThis::UNDEFINED,
            &[null, p::boxed_addr(answer.get())],
        );
    }
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
    // The first connect's close may arrive before the second connects.
    while ECHO_BYTES.with(Cell::get) < 1 || perry_runtime::turnloop_net::live_handles() > 0 {
        assert!(
            std::time::Instant::now() < limit,
            "the new connect did not connect"
        );
        perry_runtime::event_pump::js_loop_turn_bounded(2);
        perry_runtime::promise::js_promise_run_microtasks();
    }
    assert_eq!(
        ECHO_BYTES.with(Cell::get),
        1,
        "the new connect connected once"
    );
    let mut accepted = 0;
    while listener.accept().is_ok() {
        accepted += 1;
    }
    accepted
}

#[test]
fn a_late_lookup_answer_or_error_leaves_a_later_connect_alone() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        let scope = TransientRootScope::enter();
        let holder = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        let park = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(park_lookup, 3; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        ) as i64);
        unsafe {
            perry_ffi::set_closure_capture_f64(
                park.get() as *mut RawClosureHeader,
                0,
                holder.get(),
            );
        }
        let accepted = reconnect_past_a_lookup(p::boxed_addr(park.get()), holder.get(), true);
        assert_eq!(accepted, 1, "the stale answer opened no second connection");
        let fail = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(fail_lookup, 3; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        let accepted = reconnect_past_a_lookup(p::boxed_addr(fail.get()), holder.get(), false);
        assert_eq!(
            accepted, 1,
            "the stale error did not destroy the new connect"
        );
        assert_eq!(perry_runtime::turnloop_net::live_handles(), 0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}

unsafe extern "C" fn destroy_on_lookup(_: *const RawClosureHeader, this: JsThis) -> f64 {
    socket::destroy(this.as_f64(), p::undefined());
    p::undefined()
}

#[test]
fn a_lookup_listener_that_destroys_stops_the_resolved_plan_and_releases_its_refs() {
    let _serial = crate::test_serial();
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        assert!(io::enabled());
        CLOSES.with(|count| count.set(0));
        ECHO_BYTES.with(|count| count.set(0));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(socket::new_socket(io::ROUTE, p::undefined()));
        let cell = socket::link(owner.get());
        let on_lookup = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(destroy_on_lookup, 0; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        socket::once(owner.get(), "lookup", p::boxed_addr(on_lookup.get()));
        let connected = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(destroy_on_connect, 0; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        ) as i64);
        close_listener(owner.get());
        let host = scope.root_nanbox(events::string("localhost"));
        socket::connect(
            owner.get(),
            f64::from(port),
            host.get(),
            p::boxed_addr(connected.get()),
        );
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while CLOSES.with(Cell::get) < 1 {
            assert!(std::time::Instant::now() < limit, "lookup destroy stalled");
            perry_runtime::event_pump::js_loop_turn_bounded(2);
            perry_runtime::promise::js_promise_run_microtasks();
        }
        for _ in 0..4 {
            perry_runtime::event_pump::js_loop_turn_bounded(2);
        }
        assert_eq!(ECHO_BYTES.with(Cell::get), 0, "no attempt connected");
        assert_eq!(
            listener.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock,
            "no attempt reached the listener"
        );
        let header = cell.raw() as *const perry_runtime::native_handle::NativeHandleHeader;
        assert_eq!(unsafe { (*header).refs }, 0, "the resolve released its ref");
        assert_eq!(perry_runtime::turnloop_net::live_handles(), 0);
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
