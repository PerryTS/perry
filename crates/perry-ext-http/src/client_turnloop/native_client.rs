//! The HTTP client above an ordinary Socket. A separate parser owns only
//! framing bytes; Socket owns the core, TLS session and all driver refs.
//! There is no connection, request-to-connection, timer or pool identity map.
//! Request/Agent ownership stays in their existing traced app records.

use std::collections::VecDeque;
use std::sync::atomic::Ordering;

use perry_ext_net::native_transport::{self as net, RootedSocket};
use perry_ffi::native_payload::{self as np, PayloadFamily};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{Handle, JsValue, TransientRootScope};

use super::protocol::{self, Conn, Effect};
use super::{Outbound, PoolKey, SUBSYSTEM};
use crate::{ClientRequestHandle, PendingHttpEvent, push_event};

/// A pooled client connection and its exchange.
impl perry_ffi::native_stream::Payload for Conn {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Foreign;
}
static PARSER_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<Conn>(None);
static PARSER: PayloadFamily = PayloadFamily::new::<Conn>(
    perry_ffi::native_class_ids::HTTP_CLIENT_PARSER,
    "HTTPClientParser",
    false,
    &PARSER_VTABLE,
)
.with_constructor_length(0);
const PARSER_EDGE: &str = "httpClientParser";

pub(super) fn available() -> bool {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        assert!(
            tl::register_link_sink(SUBSYSTEM, sink),
            "HTTP client link sink registration refused"
        );
    });
    net::enabled() && tl::available(SUBSYSTEM)
}

/// `f` returns owned Rust data. End every projection before performing an
/// effect, allocating JS, closing a parser or touching the driver.
fn with_conn<R>(socket: &RootedSocket, f: impl FnOnce(&mut Conn) -> R) -> Option<R> {
    unsafe {
        socket
            .with_current(|_, state| {
                let parser = net::record_get(state, PARSER_EDGE);
                np::payload_mut::<Conn>(parser, &PARSER).ok().map(f)
            })
            .flatten()
    }
}

pub(super) fn reusable(owner: f64, key: &PoolKey) -> bool {
    with_conn(&RootedSocket::new(owner), |conn| {
        conn.reusable() && conn.key() == key
    })
    .unwrap_or(false)
}

/// On the state record of a socket the transport dials.
const DIALS: &str = "httpClientDials";
/// On the same record of any Agent's socket: the request it was opened for.
const OPENED_FOR: &str = "httpClientOpenedFor";

/// The socket of a request nothing of the program connects. It dials when the
/// request's exchange starts.
pub(crate) fn new_socket() -> f64 {
    let _ = available();
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(net::new_socket(
        SUBSYSTEM,
        f64::from_bits(JsValue::UNDEFINED.bits()),
    ));
    let yes = f64::from_bits(JsValue::TRUE.bits());
    net::own_set(net::state(owner.get()), DIALS, yes);
    owner.get()
}

pub(super) fn dials(owner: f64) -> bool {
    net::record_get(net::state(owner), DIALS).to_bits() == JsValue::TRUE.bits()
}

pub(super) fn opened_for(owner: f64, request: f64) {
    let scope = TransientRootScope::enter();
    let request = scope.root_nanbox(request);
    net::own_set(net::state(owner), OPENED_FOR, request.get());
}

pub(super) fn idle(owner: f64) -> bool {
    with_conn(&RootedSocket::new(owner), |conn| conn.reusable()).unwrap_or(false)
}

/// `getName` is the program's to override, so it cannot tell whose peer a
/// socket has: the key does, and the host and port of the options the Agent
/// opened it with. A new socket has the key of the request it was opened for.
pub(super) fn usable(request: Handle, owner: f64, options: f64) -> bool {
    let socket = RootedSocket::new(owner);
    let same_peer = crate::agent::pool::same_peer(socket.value(), options);
    if same_peer == Some(false) || net::socket_link(socket.value()).is_err() || destroyed(&socket) {
        return false;
    }
    let proxy = crate::agent::env_proxy::dialed(socket.value()).map(|(proxy, _)| proxy);
    let key = |request| {
        let req = perry_ffi::get_handle::<ClientRequestHandle>(request)?;
        let url = url::Url::parse(&req.url).ok()?;
        super::pool_key(&url, req.agent_handle, &req.tls, proxy.as_ref()).ok()
    };
    let opened = with_conn(&socket, |conn| conn.reusable().then(|| conn.key().clone()));
    let opened = match opened {
        Some(key) => key,
        None => {
            let opener = net::record_get(net::state(socket.value()), OPENED_FOR);
            let opener = crate::agent::connect::request_of(opener);
            if opener == request {
                return true;
            }
            key(opener)
        }
    };
    let Some(opened) = opened.filter(|_| !has_own_identity_check(request)) else {
        return false;
    };
    if same_peer.is_none() {
        return key(request) == Some(opened);
    }
    perry_ffi::get_handle::<ClientRequestHandle>(request).is_some_and(|req| {
        let https = req.url.starts_with("https:");
        opened.agent == req.agent_handle
            && opened.https == https
            && opened.proxy == proxy.map(|proxy| proxy.to_string())
            && (!https || opened.tls == super::tls::identity(&req.tls))
    })
}

/// Whether the exchange of `request` on `owner` lets another one follow. One
/// that never started is free at once.
pub(super) fn kept(request: Handle, owner: f64) -> bool {
    with_conn(&RootedSocket::new(owner), |conn| !conn.closing()).unwrap_or_else(|| {
        perry_ffi::get_handle::<ClientRequestHandle>(request).is_some_and(|req| {
            let connection = req.headers.text("connection");
            !connection.is_some_and(|value| value.eq_ignore_ascii_case("close"))
        })
    })
}

fn destroyed(socket: &RootedSocket) -> bool {
    JsValue::from_bits(net::get(socket.value(), "destroyed").to_bits()).to_bool()
}

/// The listener of [`attach_http_errors`] leaves the record when it runs.
pub(super) fn close_pending(owner: f64) -> bool {
    net::record_get(net::state(owner), "httpCloseListener").to_bits() != JsValue::UNDEFINED.bits()
}

pub(super) fn adopt(owner: f64, request: Handle) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let listener = net::record_get(net::state(owner.get()), "httpErrorListener");
    if listener.to_bits() == JsValue::UNDEFINED.bits() {
        attach_http_errors(&RootedSocket::new(owner.get()));
    }
    let request = f64::from_bits(crate::client_payloads::handle_word(request));
    set_waiting(owner.get(), request);
}

/// The request a socket has, until its exchange starts.
const WAITING: &str = "httpWaiting";

fn set_waiting(owner: f64, request: f64) {
    let scope = TransientRootScope::enter();
    let request = scope.root_nanbox(request);
    net::record_set(net::state(owner), WAITING, request.get());
}

fn waiting(socket: &RootedSocket) -> Option<Handle> {
    let word = net::record_get(net::state(socket.value()), WAITING);
    let request = crate::agent::connect::request_of(word);
    perry_ffi::get_handle::<ClientRequestHandle>(request)
        .filter(|req| {
            !req.completed
                && req.connection != crate::agent::Connection::Started
                && req.socket_handle
                    == JsValue::from_bits(socket.value().to_bits()).as_pointer::<u8>() as Handle
        })
        .map(|_| request)
}

/// Whether a request or a pool has this socket.
pub(super) fn in_use(owner: f64) -> bool {
    let socket = RootedSocket::new(owner);
    with_conn(&socket, |_| ()).is_some() || waiting(&socket).is_some()
}

/// The error a socket closed with, `None` when it closed without one.
fn close_error(socket: &RootedSocket) -> Option<f64> {
    let error = net::record_get(net::state(socket.value()), "closeError");
    let value = JsValue::from_bits(error.to_bits());
    (!value.is_undefined() && !value.is_null()).then_some(error)
}

/// The request brought its own `checkServerIdentity`, which has to judge the
/// peer of a connection opened for it, as in Node.
pub(super) fn has_own_identity_check(request: Handle) -> bool {
    perry_ffi::get_handle::<ClientRequestHandle>(request).is_some_and(|req| {
        req.tls.check_server_identity_callback != 0 && !req.tls.check_server_identity_from_agent
    })
}

/// Hand the request's `checkServerIdentity` to the socket, whose handshake
/// runs it.
fn arm_identity_check(socket: &RootedSocket, plan: &super::tls::TlsPlan) {
    let request = with_conn(socket, |conn| conn.request()).flatten();
    let Some(req) = request.and_then(perry_ffi::get_handle::<ClientRequestHandle>) else {
        return;
    };
    let callback = req.tls.check_server_identity_callback;
    if callback == 0 {
        return;
    }
    // A program's `getName` can put several peers under one session key.
    let accepted = req.connection == crate::agent::Connection::Native
        && req.tls.check_server_identity_from_agent
        && crate::agent::tls_session_authorized(req.agent_handle, &req.agent_key);
    net::set_identity_check(
        socket.value(),
        f64::from_bits(JsValue::from_object_ptr(callback as *mut u8).bits()),
        &plan.verified_host(),
        accepted,
    );
}

fn mark_request(request: Handle) {
    crate::CLIENT_REQUESTS_INFLIGHT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert((perry_ffi::agent_post::current_agent(), request));
}
fn retire_request(request: Handle) {
    crate::CLIENT_REQUESTS_INFLIGHT
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&(perry_ffi::agent_post::current_agent(), request));
    perry_ffi::notify_main_thread();
}

/// Memory-only explicit parser release. It must not run JS or the driver:
/// Socket destroy is already retiring the actual transport capability.
unsafe fn close_parser(owner: f64) {
    let socket = RootedSocket::new(owner);
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket.value()));
    let error = scope.root_nanbox(net::record_get(state.get(), "closeError"));
    let text =
        |key: &str| JsValue::from_bits(net::own_get(error.get(), key).to_bits()).to_owned_string();
    let code = text("code").unwrap_or_else(|| "ECONNRESET".into());
    let message = text("message").unwrap_or_else(|| "socket hang up".into());
    // The request's 'error' listeners get the very value a
    // `checkServerIdentity` or the program's own socket failed with.
    let exact = net::record_get(state.get(), "identityRefused").to_bits() == JsValue::TRUE.bits()
        || (close_error(&socket).is_some()
            && with_conn(&socket, |conn| conn.program()).unwrap_or(false))
        || text("syscall").as_deref() == Some("connect")
        || JsValue::from_bits(net::own_get(error.get(), "errors").to_bits()).is_pointer();
    let effects =
        with_conn(&socket, |conn| protocol::on_destroy(conn, &code, &message)).unwrap_or_default();
    let parser = scope.root_nanbox(net::record_get(state.get(), PARSER_EDGE));
    np::close(parser.get(), &PARSER);
    // The listeners of an Agent's socket fail its request.
    let listens = crate::agent::pool::request_on(socket.value()) != 0;
    for effect in effects {
        match effect {
            Effect::RetireRequest(request) => retire_request(request),
            Effect::Push(_) if listens => {}
            Effect::Push(PendingHttpEvent::CodedError { request_handle, .. }) if exact => {
                if let Some(req) = perry_ffi::get_handle_mut::<ClientRequestHandle>(request_handle)
                {
                    req.program_error_bits = error.get().to_bits();
                }
                push_event(PendingHttpEvent::ProgramError { request_handle });
            }
            Effect::Push(event) => push_event(event),
            _ => {} // The caller already closes/cancels all transport operations.
        }
    }
}

fn dispose_parser(socket: &RootedSocket) {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket.value()));
    let parser = scope.root_nanbox(net::record_get(state.get(), PARSER_EDGE));
    np::close(parser.get(), &PARSER);
}

/// Begin on the actual Socket assigned by request/Agent ownership. A socket
/// of the program keeps its existing read and TLS state, and is the only one
/// its request runs on. A fresh Socket dials once.
pub(super) fn start_on_socket(owner: f64, outbound: Outbound) -> Result<(), String> {
    let socket = RootedSocket::new(owner);
    if net::socket_link(socket.value()).is_err() {
        return Err("createConnection must return a net.Socket".into());
    }
    if !available() {
        return Err("connect ENOTSUP".into());
    }
    let program = outbound.program;
    let request = outbound.request_handle;
    set_waiting(socket.value(), f64::from_bits(JsValue::UNDEFINED.bits()));
    let dialed = net::record_get(net::state(socket.value()), PARSER_EDGE).to_bits()
        != JsValue::UNDEFINED.bits();
    if program || !dialed {
        if program && let Some(req) = perry_ffi::get_handle_mut::<ClientRequestHandle>(request) {
            req.connection = crate::agent::Connection::Started;
        }
        if destroyed(&socket) {
            match close_error(&socket) {
                Some(error) => crate::agent::connect::fail(request, error),
                None => push_event(PendingHttpEvent::CodedError {
                    request_handle: request,
                    message: "socket hang up".into(),
                    code: "ECONNRESET".into(),
                }),
            }
            return Ok(());
        }
        if with_conn(&socket, |conn| conn.request().is_some()).unwrap_or(false) {
            return Err("createConnection returned a socket that is in use".into());
        }
    }
    mark_request(request);
    let resumes = if program {
        with_conn(&socket, |conn| conn.reusable()).unwrap_or(false)
    } else {
        !has_own_identity_check(request) && reusable(socket.value(), &outbound.key)
    };
    if resumes {
        net::deadline_cancel(socket.value());
        net::set_ref(socket.value(), true);
        super::REUSED.fetch_add(1, Ordering::Relaxed);
        remember_capability(request, &socket);
        let effects = with_conn(&socket, |conn| conn.restart(outbound)).unwrap_or_default();
        run(&socket, effects);
        return Ok(());
    }
    if !program && net::snapshot(socket.value()).is_some() {
        // An idle Socket with another TLS/pool identity cannot be redialed.
        // Replace the actual request/Agent edge, then close the old owner.
        return replace_socket(&socket, outbound);
    }
    let timeout = outbound.timeout_ms;
    let conn = Conn::new(outbound, net::tls_installed(socket.value()));
    let (host, port) = conn.peer();
    let (host, port) = (host.to_owned(), port);
    let scope = TransientRootScope::enter();
    let parser = scope
        .root_nanbox(unsafe { np::alloc_in(&PARSER, "", conn, std::mem::size_of::<Conn>(), &[]) });
    if np::lifecycle(parser.get(), &PARSER) != Ok(np::Lifecycle::Open) {
        retire_request(request);
        return Err("HTTP client parser allocation refused".into());
    }
    let state = scope.root_nanbox(net::state(socket.value()));
    net::own_set(
        state.get(),
        "httpClientSupplied",
        f64::from_bits(JsValue::from_bool(program).bits()),
    );
    unsafe { net::set_codec(socket.value(), PARSER_EDGE, parser.get(), close_parser) };
    attach_http_errors(&socket);
    net::set_route(socket.value(), SUBSYSTEM).map_err(|e| e.message())?;
    if program {
        remember_capability(request, &socket);
        let connecting =
            JsValue::from_bits(net::get(socket.value(), "connecting").to_bits()).to_bool();
        if !connecting {
            let effects = with_conn(&socket, protocol::on_connect).unwrap_or_default();
            run(&socket, effects);
            if socket.is_current() {
                net::flow(socket.value());
            }
        }
    } else if let Some(options) = connect_options(request) {
        let options = scope.root_nanbox(options);
        net::connect_with_options(socket.value(), options.get(), port, &host);
    } else {
        let host = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(perry_ffi::alloc_string(&host).as_raw()).bits(),
        ));
        net::connect(
            socket.value(),
            port as f64,
            host.get(),
            f64::from_bits(JsValue::UNDEFINED.bits()),
        );
    }
    if !program {
        remember_capability(request, &socket);
    }
    if let Some(ms) = timeout
        && with_conn(&socket, |conn| conn.request() == Some(request)).unwrap_or(false)
    {
        net::deadline_arm(socket.value(), ms);
    }
    Ok(())
}

/// The request's options object, for the resolution options a dial passes on.
fn connect_options(request: Handle) -> Option<f64> {
    perry_ffi::get_handle::<ClientRequestHandle>(request)
        .map(|req| req.connect_options_bits)
        .filter(|&bits| bits != 0)
        .map(f64::from_bits)
}

fn remember_capability(request: Handle, socket: &RootedSocket) {
    let capability = net::snapshot(socket.value());
    if let Some(req) = perry_ffi::get_handle_mut::<ClientRequestHandle>(request) {
        req.socket_snapshot = capability;
    }
}

pub(super) fn waits_for(socket: &RootedSocket, request: Handle) -> bool {
    with_conn(socket, |conn| conn.waits_for(request)).unwrap_or(false)
}

pub(super) fn send_head(
    socket: &RootedSocket,
    request: Handle,
    head: impl FnOnce() -> (Vec<u8>, bool, bool),
) -> Option<Vec<u8>> {
    with_conn(socket, |conn| {
        conn.takes(request).then(|| match head() {
            (head, ..) if head.is_empty() => head,
            (head, upgrade, closes) => protocol::send_head(conn, head, upgrade, closes),
        })
    })?
}

pub(super) fn write(socket: &RootedSocket, bytes: &[u8], sent: f64) {
    let token = net::write_callback(socket.value(), sent);
    if let Err(error) = net::write(socket.value(), bytes, token) {
        let effects = with_conn(socket, |conn| {
            protocol::on_error(conn, &error.code, &error.syscall, error.errno as i64)
        });
        run(socket, effects.unwrap_or_default());
    }
}

pub(super) fn write_unwatched(
    socket: &RootedSocket,
    request: Handle,
    bytes: &[u8],
) -> Option<Option<u64>> {
    let mut effects = Vec::new();
    // SAFETY: a socket without TLS writes without JS, and nothing is retained.
    let wrote = unsafe {
        socket.with_native_io(|io| {
            io.can_write_without_js().then(|| {
                let took = matches!(io.write(bytes, 0), Ok(0));
                took.then(|| {
                    let parser = net::record_get(io.state(), PARSER_EDGE);
                    if let Ok(conn) = np::payload_mut::<Conn>(parser, &PARSER) {
                        effects = protocol::request_sent(conn, request);
                    }
                    io.bytes_written()
                })
            })
        })
    };
    run(socket, effects);
    wrote.flatten()
}

pub(super) fn bytes_written(socket: &RootedSocket) -> Option<u64> {
    // SAFETY: a plain read of the payload.
    unsafe { socket.with_native_io(|io| io.bytes_written()) }
}

pub(super) fn request_sent(socket: &RootedSocket, request: Handle) {
    let effects = with_conn(socket, |conn| protocol::request_sent(conn, request));
    run(socket, effects.unwrap_or_default());
}

pub(super) fn cancel(_owner: f64, request: Handle) {
    let Some(socket) = crate::current_request_socket(request) else {
        return;
    };
    let effects = with_conn(&socket, |conn| protocol::cancel(conn, request)).unwrap_or_default();
    run(&socket, effects);
}

/// Whether the request on an Agent's socket has its whole response and the
/// program has not seen the end of it, which closes the socket.
fn answered(socket: &RootedSocket) -> bool {
    let request = crate::agent::pool::request_on(socket.value());
    perry_ffi::get_handle::<ClientRequestHandle>(request).is_some_and(|req| req.answered)
}

fn run(socket: &RootedSocket, effects: Vec<Effect>) {
    if effects.is_empty() {
        return;
    }
    let supplied = JsValue::from_bits(
        net::record_get(net::state(socket.value()), "httpClientSupplied").to_bits(),
    )
    .to_bool();
    let mut effects = VecDeque::from(effects);
    while let Some(effect) = effects.pop_front() {
        // App outcomes still settle the original request if a Socket listener
        // closed/reopened it; the generational check forbids I/O on its new use.
        match effect {
            Effect::RetireRequest(request) => retire_request(request),
            Effect::Push(event) => {
                if let PendingHttpEvent::ResponseEnd { request_handle, .. } = &event {
                    if let Some(req) =
                        perry_ffi::get_handle_mut::<ClientRequestHandle>(*request_handle)
                    {
                        req.answered = true;
                    }
                    #[cfg(not(test))]
                    super::COMPLETED.fetch_add(1, Ordering::Relaxed);
                    #[cfg(test)]
                    super::COMPLETED.with(|counter| counter.fetch_add(1, Ordering::Relaxed));
                    if supplied {
                        super::RAW_COMPLETED.fetch_add(1, Ordering::Relaxed);
                    }
                }
                push_event(event);
            }
            other if !socket.is_current() => {
                drop(other);
            }
            Effect::Write(bytes) => {
                if let Err(error) = net::write(socket.value(), &bytes, 0) {
                    effects.extend(
                        with_conn(socket, |conn| {
                            protocol::on_error(
                                conn,
                                &error.code,
                                &error.syscall,
                                error.errno as i64,
                            )
                        })
                        .unwrap_or_default(),
                    );
                }
            }
            Effect::Ready(request) => crate::client_stream::in_context(request, || {
                crate::client_stream::flush(request);
            }),
            Effect::InstallTls(plan) => {
                arm_identity_check(socket, &plan);
                let scope = TransientRootScope::enter();
                let callback = scope.root_addr(perry_ffi::alloc_closure(
                    perry_ffi::js_function_info!(handshaken, 0; with_flags(perry_ffi::FN_BUILTIN)),
                    1,
                ) as i64);
                unsafe {
                    perry_ffi::set_closure_capture_f64(
                        callback.get() as *mut perry_ffi::RawClosureHeader,
                        0,
                        socket.value(),
                    );
                }
                net::once(
                    socket.value(),
                    "secureConnect",
                    f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits()),
                );
                if let Err(error) = net::install_client_tls(
                    socket.value(),
                    plan.config,
                    plan.server_name,
                    plan.metadata,
                ) {
                    effects.extend(
                        with_conn(socket, |conn| {
                            protocol::on_destroy(conn, "ERR_TLS_HANDSHAKE_FAILED", &error)
                        })
                        .unwrap_or_default(),
                    );
                }
            }
            Effect::Ciphertext(bytes) => net::receive_tls(socket.value(), &bytes),
            // The program sees the end of the response first.
            Effect::Close if answered(socket) => {}
            Effect::Close => net::destroy(socket.value()),
            Effect::Deadline(Some(ms)) => net::deadline_arm(socket.value(), ms),
            Effect::Deadline(None) => net::deadline_cancel(socket.value()),
            // `keepSocketAlive` is what lets the process end meanwhile.
            Effect::Park => {
                net::deadline_cancel(socket.value());
                net::deadline_refresh(socket.value());
                #[cfg(test)]
                if std::env::var("PERRY_NET_A_CLIENT_SABOTAGE").as_deref() == Ok("idlepark") {
                    net::deadline_park(socket.value());
                }
            }
            Effect::Upgrade {
                request,
                status,
                reason,
                headers,
                head,
                version,
            } => {
                if supplied {
                    super::RAW_COMPLETED.fetch_add(1, Ordering::Relaxed);
                }
                #[cfg(test)]
                let store_route =
                    std::env::var("PERRY_NET_A_CLIENT_SABOTAGE").as_deref() != Ok("route");
                #[cfg(not(test))]
                let store_route = true;
                if let Err(error) = if store_route {
                    net::set_route(socket.value(), net::ROUTE)
                } else {
                    Ok(())
                } {
                    push_event(PendingHttpEvent::CodedError {
                        request_handle: request,
                        message: error.message(),
                        code: error.code,
                    });
                    net::destroy(socket.value());
                    continue;
                }
                dispose_parser(socket);
                detach_http_errors(socket);
                crate::socket_handover::hold(socket.value());
                #[cfg(test)]
                let head = if std::env::var("PERRY_NET_A_CLIENT_SABOTAGE").as_deref() == Ok("head")
                {
                    Vec::new()
                } else {
                    head
                };
                push_event(PendingHttpEvent::Upgrade {
                    request_handle: request,
                    status,
                    status_message: reason,
                    headers,
                    socket_handle: JsValue::from_bits(socket.value().to_bits()).as_pointer::<u8>()
                        as i64,
                    head,
                    http_version: (1, version),
                });
            }
        }
    }
}

// HTTP owns Socket errors until upgrade, just as Node's `socketErrorListener`
// does. The ordinary Socket listener leaves with HTTP, so an upgraded Socket
// follows the user's own error listeners.
unsafe extern "C" fn http_socket_error(
    _: *const perry_ffi::RawClosureHeader,
    this: perry_ffi::JsThis,
    error: f64,
) -> f64 {
    unsafe { fail_request_on(this.as_f64(), Some(error)) };
    f64::from_bits(JsValue::UNDEFINED.bits())
}

/// End the request an Agent's socket has, which got no answer: with `error`, or
/// a hang up. What the peer sent before comes first.
unsafe fn fail_request_on(owner: f64, error: Option<f64>) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let error = error.map(|error| scope.root_nanbox(error));
    if crate::agent::pool::request_on(owner.get()) != 0 {
        crate::js_http_process_pending();
    }
    let request = crate::agent::pool::request_on(owner.get());
    if request == 0 {
        return;
    }
    if let Some(error) = error {
        if let Some(req) = perry_ffi::get_handle_mut::<ClientRequestHandle>(request) {
            req.program_error_bits = error.get().to_bits();
        }
    } else {
        crate::client_request_surface::hang_up(request);
    }
    crate::client_stream::in_context(request, || unsafe {
        crate::client_events::handle_program_error_event(request);
    });
    crate::client_payloads::park_client_exchange(request);
}

fn detach_http_errors(socket: &RootedSocket) {
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket.value()));
    let error = scope.root_nanbox(net::record_get(state.get(), "httpErrorListener"));
    let close = scope.root_nanbox(net::record_get(state.get(), "httpCloseListener"));
    net::own_set(
        state.get(),
        "httpErrorListener",
        f64::from_bits(JsValue::UNDEFINED.bits()),
    );
    net::own_set(
        state.get(),
        "httpCloseListener",
        f64::from_bits(JsValue::UNDEFINED.bits()),
    );
    net::remove_listener(socket.value(), "error", error.get());
    net::remove_listener(socket.value(), "close", close.get());
}

unsafe extern "C" fn http_socket_closed(
    closure: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
    _: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let error = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let state = scope.root_nanbox(net::state(owner.get()));
        net::remove_listener(owner.get(), "error", error.get());
        // A previous listener may already have reopened the Socket and installed
        // another handler. Remove only the handler this closure actually owns.
        if net::record_get(state.get(), "httpErrorListener").to_bits() == error.get().to_bits() {
            net::own_set(
                state.get(),
                "httpErrorListener",
                f64::from_bits(JsValue::UNDEFINED.bits()),
            );
            net::own_set(
                state.get(),
                "httpCloseListener",
                f64::from_bits(JsValue::UNDEFINED.bits()),
            );
        }
        let socket = RootedSocket::new(owner.get());
        let agents = crate::agent::pool::request_on(owner.get()) != 0;
        if let Some(request) = waiting(&socket).filter(|_| !agents) {
            let error = close_error(&socket).unwrap_or_else(|| {
                let error = perry_ffi::error_value_with_code(
                    "socket hang up",
                    "ECONNRESET",
                    perry_ffi::ErrorKind::Error,
                );
                f64::from_bits(error.bits())
            });
            crate::agent::connect::fail(request, error);
        }
        fail_request_on(owner.get(), None);
        let request = crate::agent::connect::request_of(crate::agent::pool::message(owner.get()));
        // The program did not read the response before the socket closed.
        let unread = perry_ffi::get_handle::<ClientRequestHandle>(request)
            .is_some_and(|req| req.agent_active && req.completed && req.incoming_handle != 0);
        if unread {
            crate::finish_exchange(request);
            crate::client_payloads::park_client_exchange(request);
        }
        if let Some(async_id) = perry_ffi::get_handle::<ClientRequestHandle>(request)
            .filter(|req| req.close_due)
            .map(|req| req.async_id)
        {
            crate::client_stream::in_context(request, || crate::close_request(request));
            crate::destroy_request_provider(request, async_id);
            crate::client_payloads::park_client_exchange(request);
        }
        f64::from_bits(JsValue::UNDEFINED.bits())
    }
}

fn attach_http_errors(socket: &RootedSocket) {
    detach_http_errors(socket);
    let scope = TransientRootScope::enter();
    let error = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(http_socket_error, 1; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    ) as i64);
    let close = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(http_socket_closed, 1; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    ) as i64);
    let error_value = || f64::from_bits(JsValue::from_object_ptr(error.get() as *mut u8).bits());
    unsafe {
        perry_ffi::set_closure_capture_f64(
            close.get() as *mut perry_ffi::RawClosureHeader,
            0,
            socket.value(),
        );
        perry_ffi::set_closure_capture_f64(
            close.get() as *mut perry_ffi::RawClosureHeader,
            1,
            error_value(),
        );
    }
    let state = scope.root_nanbox(net::state(socket.value()));
    net::own_set(state.get(), "httpErrorListener", error_value());
    net::own_set(
        state.get(),
        "httpCloseListener",
        f64::from_bits(JsValue::from_object_ptr(close.get() as *mut u8).bits()),
    );
    net::once(socket.value(), "error", error_value());
    net::once(
        socket.value(),
        "close",
        f64::from_bits(JsValue::from_object_ptr(close.get() as *mut u8).bits()),
    );
}

unsafe extern "C" fn handshaken(
    closure: *const perry_ffi::RawClosureHeader,
    _: perry_ffi::JsThis,
) -> f64 {
    super::HANDSHAKES.fetch_add(1, Ordering::Relaxed);
    let socket = RootedSocket::new(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    let authorized =
        net::record_get(net::state(socket.value()), "authorized").to_bits() == JsValue::TRUE.bits();
    let request = with_conn(&socket, |conn| conn.request()).flatten();
    if let Some(req) = request.and_then(perry_ffi::get_handle::<ClientRequestHandle>) {
        crate::agent::set_tls_session_authorized(req.agent_handle, &req.agent_key, authorized);
    }
    f64::from_bits(JsValue::UNDEFINED.bits())
}

fn replace_socket(previous: &RootedSocket, outbound: Outbound) -> Result<(), String> {
    let request = outbound.request_handle;
    if perry_ffi::get_handle::<ClientRequestHandle>(request).is_none_or(|req| req.completed) {
        return Err("request already completed".into());
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(new_socket());
    let list = net::own_get(previous.value(), "blockList");
    if !JsValue::from_bits(list.to_bits()).is_undefined() {
        net::own_set(owner.get(), "blockList", list);
    }
    let raw = JsValue::from_bits(owner.get().to_bits()).as_pointer::<u8>() as i64;
    if let Some(req) = perry_ffi::get_handle_mut::<ClientRequestHandle>(request) {
        req.socket_handle = raw;
        req.socket_snapshot = None;
        req.reused_socket = false;
    }
    crate::agent::pool::replace(previous.value(), owner.get());
    if previous.is_current() {
        net::destroy(previous.value());
    }
    push_event(PendingHttpEvent::Socket {
        request_handle: request,
    });
    start_on_socket(owner.get(), outbound)
}

/// A request with a timeout counts it from here.
pub(super) fn note_activity(request: Option<Handle>) {
    let request = request.and_then(perry_ffi::get_handle_mut::<ClientRequestHandle>);
    if let Some(req) = request.filter(|req| req.timeout_ms.is_some()) {
        req.active_at = Some(std::time::Instant::now());
    }
}

extern "C" fn sink(completion: *const tl::NetCompletion) {
    if completion.is_null() {
        return;
    }
    let event = unsafe { &*completion };
    let Some(link) = event.link() else { return };
    let Some(owner) = net::receiver(link) else {
        return;
    };
    if event.kind == tl::NET_DATA {
        let bytes = unsafe { event.bytes() };
        let received = unsafe {
            RootedSocket::receive(
                owner,
                event.flags & tl::NET_FLAG_PLAINTEXT != 0,
                bytes.len(),
                |_, state| {
                    let parser = net::record_get(state, PARSER_EDGE);
                    np::payload_mut::<Conn>(parser, &PARSER)
                        .ok()
                        .map(|conn| {
                            note_activity(conn.request());
                            protocol::on_data(conn, bytes)
                        })
                        .unwrap_or_default()
                },
            )
        };
        match received {
            Some((socket, Some(effects))) => run(&socket, effects),
            Some((socket, None)) => net::receive_tls(socket.value(), bytes),
            None => {}
        }
        return;
    }
    let socket = RootedSocket::new(owner);
    match event.kind {
        tl::NET_CONNECT => {
            unsafe {
                net::dispatch_common(event);
            }
            // A hostname dial opens a new transport for each address it
            // tries, so the request's capability is the connected one's.
            if let Some(request) = with_conn(&socket, |conn| conn.request()).flatten() {
                remember_capability(request, &socket);
            }
            let effects = with_conn(&socket, protocol::on_connect).unwrap_or_default();
            run(&socket, effects);
        }
        tl::NET_EOF => {
            let early = net::tls_installed(socket.value())
                && net::handshake_failed(net::state(socket.value()));
            let effects = with_conn(&socket, |conn| {
                if early {
                    protocol::on_destroy(conn, "ECONNRESET", net::ENDED_BEFORE_SECURE)
                } else {
                    protocol::on_eof(conn)
                }
            })
            .unwrap_or_default();
            net::eof(socket.value());
            run(&socket, effects);
        }
        tl::NET_TIMER => {
            if with_conn(&socket, |_| ()).is_some() {
                net::emit(socket.value(), "timeout", &[]);
            }
        }
        // The program's socket reports its own failure, and every socket that
        // of its connect: `close_parser` hands the same error to the request.
        tl::NET_ERROR
            if unsafe { event.syscall() } == Some("connect")
                || with_conn(&socket, |conn| conn.program()).unwrap_or(false) =>
        unsafe {
            net::fail_common(event);
        },
        tl::NET_ERROR => {
            let code = unsafe { event.code() }.unwrap_or("EIO");
            let syscall = unsafe { event.syscall() }.unwrap_or("read");
            let effects = with_conn(&socket, |conn| {
                protocol::on_error(conn, code, syscall, event.errno as i64)
            })
            .unwrap_or_default();
            let message = format!("{syscall} {code}");
            if syscall == "getaddrinfo" {
                net::destroy_lookup_error(socket.value(), code, &message);
            } else {
                net::destroy_error(socket.value(), code, &message);
            }
            run(&socket, effects);
        }
        tl::NET_CLOSED => {
            if event.flags & tl::NET_FLAG_STALE == 0 {
                let effects = with_conn(&socket, protocol::on_closed).unwrap_or_default();
                dispose_parser(&socket);
                run(&socket, effects);
            }
            unsafe {
                net::dispatch_common(event);
            }
        }
        _ => unsafe {
            net::dispatch_common(event);
        },
    }
}

#[cfg(test)]
#[path = "native_client_tests.rs"]
mod tests;
