//! Server HTTP/2 codecs live on the ordinary Socket they parse. ALPN changes
//! that Socket's route and codec; its cell and pending read never change.

use super::conn::{self, H2Conn, Timer};
use super::file_body::read_files;
use super::target::Target;
use crate::server::http2_server::turnloop_listen::H2Target;
use perry_ext_net::native_transport::{self as net, RootedSocket};
use perry_ffi::native_payload::{self as np, PayloadFamily};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};
use turnloop_http::http2::Role;

const LINK_SUBSYSTEM: u8 = 15;
/// Session state tied to a transport and a server handle.
impl perry_ffi::native_stream::Payload for H2Conn {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Foreign;
}
static FAMILY_VTABLE: perry_ffi::native_stream::PayloadVTable =
    perry_ffi::native_stream::payload_vtable::<H2Conn>(None);
static FAMILY: PayloadFamily = PayloadFamily::new::<H2Conn>(
    perry_ffi::native_class_ids::HTTP2_CODEC,
    "HTTP2Codec",
    false,
    &FAMILY_VTABLE,
)
.with_constructor_length(0);

fn with_codec<R>(socket: &RootedSocket, f: impl FnOnce(&mut H2Conn) -> R) -> Option<R> {
    if !socket.is_current() {
        return None;
    }
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket.value()));
    let codec = scope.root_nanbox(net::record_get(state.get(), "h2"));
    unsafe { np::payload_mut::<H2Conn>(codec.get(), &FAMILY).ok().map(f) }
}

pub(super) fn peek_session<R>(session: i64, f: impl FnOnce(&H2Conn) -> R) -> Option<R> {
    let socket = Target::Session(session).socket()?;
    with_codec(&socket, |codec| f(codec))
}

pub(super) fn with_session<R>(session: i64, f: impl FnOnce(&mut H2Conn) -> R) -> Option<R> {
    let socket = Target::Session(session).socket()?;
    let idles = net::inactivity_used();
    let (result, wire, deadline, settings, idle) = with_codec(&socket, |codec| {
        let result = f(codec);
        let wire = std::mem::take(&mut codec.wire);
        if !wire.is_empty() {
            codec.idle.touch();
        }
        let idle = codec.idle.due();
        let asks = idles || idle.is_some();
        (
            result,
            wire,
            codec.deadline.take(),
            asks.then(|| conn::settings_due(codec)).flatten(),
            idle,
        )
    })?;
    // The borrow ends before writes, TLS processing, GC or event callbacks.
    if !wire.is_empty()
        && socket.is_current()
        && net::write(socket.value(), &conn::joined(wire), 0).is_err()
    {
        net::destroy(socket.value());
        return Some(result);
    }
    if socket.is_current() {
        match deadline {
            Some(Some(ms)) => net::deadline_arm(socket.value(), ms),
            Some(None) => net::deadline_cancel(socket.value()),
            None => (),
        }
        // The timer also has to go off for the timeouts of the session and of
        // the socket. One that goes off sooner stays, and asks again then.
        let of_socket = net::inactivity_due(socket.value());
        if let Some(at) = idle.into_iter().chain(of_socket).min() {
            let at = settings.map_or(at, |settings| settings.min(at));
            if !net::deadline_known_by(socket.value(), at) {
                let left = at.saturating_duration_since(std::time::Instant::now());
                net::deadline_arm_at(socket.value(), at, left.as_millis() as u64 + 1);
            }
        }
    }
    Some(result)
}

/// The timeout of a session, which its socket does not hear of.
pub(crate) fn set_idle_timeout(session: i64, ms: u64) {
    with_session(session, |codec| {
        if !codec.closing {
            codec.idle = net::Inactivity::new(ms);
        }
    });
}

/// A session starts: its codec has the socket's timer, and it has the timeout
/// of its server.
fn start_idle_timeout(server: i64, id: i64, socket: &RootedSocket) {
    net::share_deadline(socket.value(), true);
    net::keep_timeout(socket.value());
    let ms = crate::server::http_server::with_base_server(server, |server| server.idle_timeout);
    let ms = ms.filter(|ms| *ms >= 1.0).unwrap_or(0.0) as u64;
    if ms == 0 {
        return;
    }
    use crate::server::http2_server::Http2SessionHandle;
    if let Some(session) = perry_ffi::get_handle_mut::<Http2SessionHandle>(id) {
        session.server_timeout = true;
    }
    set_idle_timeout(id, ms);
}

/// The timer went off, and not for the SETTINGS of the peer.
pub(super) fn idle(session: i64) {
    let Some(socket) = Target::Session(session).socket() else {
        return;
    };
    let queued = net::queued_bytes(socket.value());
    let is_over = with_codec(&socket, |codec| codec.idle.take(queued)) == Some(true);
    if net::take_inactivity(socket.value()) {
        net::emit(socket.value(), "timeout", &[]);
    }
    if is_over {
        crate::server::http2_server::timeout::ended(session);
    }
    // For the time that is left.
    with_session(session, |_| ());
}

unsafe fn release(owner: f64) {
    let socket = RootedSocket::new(owner);
    let terminal = with_codec(&socket, |codec| {
        codec.destroyed = true;
        let streams: Vec<_> = codec.streams.iter().map(|stream| stream.h2_id).collect();
        for stream in streams {
            super::stream::terminate(codec, stream, true);
        }
        codec.session_handle
    });
    if let Some(session) = terminal {
        crate::server::http2_server::mark_turnloop_session_closed(session);
    }
    let scope = TransientRootScope::enter();
    let state = scope.root_nanbox(net::state(socket.value()));
    let codec = scope.root_nanbox(net::record_get(state.get(), "h2"));
    np::close(codec.get(), &FAMILY);
}

unsafe extern "C" fn accepted(closure: *const RawClosureHeader, _: JsThis, owner: f64) -> f64 {
    let socket = RootedSocket::new(owner);
    // SAFETY: the closure captures the server; the listener's socket is live.
    let opened = unsafe {
        let server_handle = perry_ffi::closure_capture_f64(closure, 0) as i64;
        open_session(server_handle, &socket).map(|opened| (server_handle, opened))
    };
    let Some((server_handle, (session, secure))) = opened else {
        return undefined();
    };
    crate::server::http_server::emit_to_listeners(server_handle, "connection", &[socket.value()]);
    if !secure {
        send_preface(session);
    }
    undefined()
}

/// Node sends the session's first SETTINGS from a scheduled write, after
/// every 'connection' listener has run: a listener that destroys the
/// socket leaves nothing on the wire. A socket write goes to the kernel
/// at once, so the preface waits for the listeners here.
fn send_preface(session: i64) {
    with_session(session, |codec| {
        if !codec.destroyed {
            conn::flush(codec);
        }
    });
}

/// A socket that `server.emit('connection', socket)` handed over. The
/// program's listeners run before [`Handed::serve`].
pub(crate) struct Handed {
    socket: RootedSocket,
    session: i64,
    /// What the program read and put back (`unshift`), and whether the peer
    /// ended after it.
    bytes: Vec<u8>,
    ended: bool,
}

/// Whether [`hand_over`] serves this kind of socket on this server, open or
/// not: a `net.Socket` without TLS, on a server without TLS.
fn serves(server_handle: i64, socket: f64) -> bool {
    let plaintext =
        perry_ffi::get_handle::<crate::server::http2_server::Http2SecureServer>(server_handle)
            .is_some_and(|server| server.plaintext);
    plaintext
        && match net::socket_link(socket) {
            Ok(_) => !net::tls_installed(socket),
            Err(miss) => miss == np::PayloadMiss::Closed,
        }
}

/// Give a socket that the program accepted or opened itself to a server, as
/// Node's own `'connection'` listener does. Only an open one that the
/// server [`serves`]. Throws for one that has a session.
pub(crate) fn hand_over(server_handle: i64, socket: f64) -> Option<Handed> {
    if !serves(server_handle, socket) || net::socket_link(socket).is_err() || !super::enabled() {
        return None;
    }
    let socket = RootedSocket::new(socket);
    if with_codec(&socket, |_| ()).is_some() {
        drop(socket);
        perry_ffi::throw_with_code(
            "The socket is already bound to an Http2Session",
            "ERR_HTTP2_SOCKET_BOUND",
            perry_ffi::ErrorKind::Error,
        );
    }
    let (bytes, ended) = net::take_over(socket.value())?;
    register();
    // SAFETY: the socket is rooted and was open just now.
    let (session, _) = unsafe { open_session(server_handle, &socket) }?;
    Some(Handed {
        socket,
        session,
        bytes,
        ended,
    })
}

impl Handed {
    pub(crate) fn serve(&self) {
        // A listener can have destroyed it.
        if with_codec(&self.socket, |_| ()).is_none() {
            return;
        }
        send_preface(self.session);
        if !self.bytes.is_empty() {
            conn::feed(Target::Session(self.session), &self.bytes);
        }
        if self.ended {
            conn::on_eof(Target::Session(self.session));
        }
    }
}

/// Make `socket` a connection of the server: its session, and whether it is
/// encrypted. The `'connection'` listeners have not run.
unsafe fn open_session(server_handle: i64, socket: &RootedSocket) -> Option<(i64, bool)> {
    unsafe {
        let Some((settings, settings_error, allow_http1, budget, secure, tls_callbacks)) =
            perry_ffi::get_handle::<crate::server::http2_server::Http2SecureServer>(server_handle)
                .map(|server| {
                    (
                        server.settings.clone(),
                        server.settings_error,
                        server.allow_http1,
                        server.budget,
                        !server.plaintext,
                        server.tls_callbacks,
                    )
                })
        else {
            net::destroy(socket.value());
            return None;
        };
        if settings_error.to_bits() != undefined().to_bits() {
            net::uncaught(settings_error);
            net::destroy(socket.value());
            return None;
        }
        let asks = secure && tls_callbacks.map(f64::to_bits) != [undefined().to_bits(); 2];
        if asks {
            net::set_server_callbacks(socket.value(), tls_callbacks);
        }
        let peer = net::endpoint(socket.value(), true);
        let session = crate::server::http2_server::register_turnloop_server_session(
            server_handle,
            socket.value(),
            peer.as_ref().map(|peer| peer.port).unwrap_or(0),
            secure,
            if secure { "h2" } else { "h2c" },
            settings.clone(),
        );
        let scope = TransientRootScope::enter();
        let codec = scope.root_nanbox(np::alloc_in(
            &FAMILY,
            "",
            H2Conn {
                id: 0,
                wire: Vec::new(),
                deadline: None,
                role: Role::Server,
                server_handle,
                session_handle: session,
                core: None,
                input: Vec::with_capacity(16 * 1024),
                streams: Vec::new(),
                secure,
                handshaking: secure,
                connecting: false,
                client_tls: None,
                tls_session: None,
                alpn: None,
                peer_address: peer
                    .as_ref()
                    .map(|peer| peer.address.clone())
                    .unwrap_or_default(),
                peer_port: peer.as_ref().map(|peer| peer.port).unwrap_or(0),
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
                allow_http1,
                settings,
                preface_done: false,
                core_settings_acked: false,
                owed_settings_acks: 0,
                opening: Vec::new(),
                goaway_opaque: Vec::new(),
                peer_settings: None,
                pending_controls: Vec::new(),
                traffic: [0; 2],
                budget,
                acks: Default::default(),
                window: Default::default(),
                broken: None,
                file_reads: Default::default(),
            },
            std::mem::size_of::<H2Conn>() + 16 * 1024,
            &[],
        ));
        net::set_codec(socket.value(), "h2", codec.get(), release);
        if net::set_route(socket.value(), LINK_SUBSYSTEM).is_err() {
            net::destroy(socket.value());
            return None;
        }
        let on_error = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(socket_error, 1; with_flags(perry_ffi::FN_BUILTIN)),
            2,
        );
        perry_ffi::set_closure_capture_f64(on_error, 0, server_handle as f64);
        perry_ffi::set_closure_capture_f64(on_error, 1, session as f64);
        let on_error = f64::from_bits(JsValue::from_object_ptr(on_error as *mut u8).bits());
        net::once(socket.value(), "error", on_error);
        if secure {
            let callback = scope.root_addr(perry_ffi::alloc_closure(
                perry_ffi::js_function_info!(secure_ready, 0; with_flags(perry_ffi::FN_BUILTIN)),
                1,
            ) as i64);
            perry_ffi::set_closure_capture_f64(
                callback.get() as *mut RawClosureHeader,
                0,
                session as f64,
            );
            net::once(
                socket.value(),
                "secure",
                f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits()),
            );
            if asks {
                // A callback can destroy its socket, which tells no `'error'`.
                let callback = scope.root_addr(perry_ffi::alloc_closure(
                    perry_ffi::js_function_info!(handshake_closed, 1; with_flags(perry_ffi::FN_BUILTIN)),
                    1,
                ) as i64);
                perry_ffi::set_closure_capture_f64(
                    callback.get() as *mut RawClosureHeader,
                    0,
                    server_handle as f64,
                );
                net::once(
                    socket.value(),
                    "close",
                    f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits()),
                );
            }
        } else {
            with_session(session, |codec| {
                conn::start_core(codec);
            });
            crate::server::http2_server::origin_frames::announce(server_handle, session);
            start_idle_timeout(server_handle, session, socket);
        }
        listen_for_close(session, socket, false);
        Some((session, secure))
    }
}

/// `last` is for the listener that comes after those of the program.
fn listen_for_close(session: i64, socket: &RootedSocket, last: bool) {
    let on_close = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(socket_closed, 0; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    // SAFETY: the closure was made just now with room for two captures.
    unsafe {
        perry_ffi::set_closure_capture_f64(on_close, 0, session as f64);
        perry_ffi::set_closure_capture_f64(on_close, 1, f64::from(u8::from(last)));
    }
    let on_close = f64::from_bits(JsValue::from_object_ptr(on_close as *mut u8).bits());
    net::once(socket.value(), "close", on_close);
}

/// The session ends its socket, so the listeners that the program has for the
/// `'close'` of the socket run before the session closes.
pub(super) fn close_after_socket(session: i64, socket: &RootedSocket) {
    use crate::server::http2_server::Http2SessionHandle;
    let is_first = perry_ffi::get_handle_mut::<Http2SessionHandle>(session)
        .is_some_and(|session| !std::mem::replace(&mut session.closes_last, true));
    if is_first {
        listen_for_close(session, socket, true);
    }
}

/// Node emits a server session's `'close'` from its socket's `'close'`: when
/// the program destroyed the socket, after all listeners of that.
unsafe extern "C" fn socket_closed(closure: *const RawClosureHeader, this: JsThis) -> f64 {
    use crate::server::http2_server::{Http2SessionHandle, emit_session_close};
    unsafe {
        let session = perry_ffi::closure_capture_f64(closure, 0) as i64;
        let is_last = perry_ffi::closure_capture_f64(closure, 1) != 0.0;
        if !is_last
            && perry_ffi::get_handle::<Http2SessionHandle>(session)
                .is_some_and(|session| session.closes_last)
        {
            return undefined();
        }
        let refused = perry_ffi::get_handle::<Http2SessionHandle>(session)
            .is_some_and(|session| session.encrypted)
            && net::handshake_failed(net::state(this.as_f64()));
        let by_program = perry_ffi::get_handle_mut::<Http2SessionHandle>(session)
            .filter(|session| !is_last && !refused && !session.destroyed);
        if let Some(open) = by_program {
            open.closed = true;
            open.mark_destroyed();
            crate::server::request::next_tick(session, emit_session_close);
            return undefined();
        }
        emit_session_close(session);
        if refused {
            // It holds the socket, and no program ever saw it.
            perry_ffi::drop_handle(session);
        }
        undefined()
    }
}

/// An `'error'` of the socket. A client that never became secure is the
/// server's `'tlsClientError'`, and an open session ends with the error: neither
/// is an uncaught one.
unsafe extern "C" fn socket_error(
    closure: *const RawClosureHeader,
    this: JsThis,
    error: f64,
) -> f64 {
    use crate::server::http2_server::{Http2SessionHandle, fail_socket_session, socket_of_session};
    // SAFETY: the closure captures the server and the session.
    let (server, session) = unsafe {
        (
            perry_ffi::closure_capture_f64(closure, 0) as i64,
            perry_ffi::closure_capture_f64(closure, 1) as i64,
        )
    };
    let scope = TransientRootScope::enter();
    let (socket, error) = (scope.root_nanbox(this.as_f64()), scope.root_nanbox(error));
    let secure = perry_ffi::get_handle::<Http2SessionHandle>(session)
        .is_some_and(|session| session.encrypted);
    if secure && net::handshake_failed(net::state(socket.get())) {
        refuse_client(server, socket.get(), error.get());
    } else if socket_of_session(session).to_bits() != undefined().to_bits() {
        fail_socket_session(session, error.get());
    }
    undefined()
}

fn refuse_client(server: i64, socket: f64, error: f64) {
    crate::server::http_server::emit_to_listeners(server, "tlsClientError", &[error, socket]);
}

/// `'close'` with an error follows the `'error'` that told it.
unsafe extern "C" fn handshake_closed(
    closure: *const RawClosureHeader,
    this: JsThis,
    had_error: f64,
) -> f64 {
    let is_told = had_error.to_bits() == JsValue::TRUE.bits();
    if is_told || !net::handshake_failed(net::state(this.as_f64())) {
        return undefined();
    }
    let scope = TransientRootScope::enter();
    // SAFETY: the closure captures the server.
    let server = unsafe { perry_ffi::closure_capture_f64(closure, 0) } as i64;
    let socket = scope.root_nanbox(this.as_f64());
    let error = net::hung_up();
    refuse_client(server, socket.get(), error);
    undefined()
}

unsafe extern "C" fn secure_ready(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let session = perry_ffi::closure_capture_f64(closure, 0) as i64;
        let Some(socket) = Target::Session(session).socket() else {
            return undefined();
        };
        let scope = TransientRootScope::enter();
        let state = scope.root_nanbox(net::state(socket.value()));
        let alpn = net::record_get(state.get(), "alpnProtocol");
        // A client that offers no ALPN list (`alpnProtocol === false`: Node's
        // own `https.request` by default) speaks HTTP/1.1, as Node's
        // `connectionListener` reads it.
        let no_alpn = alpn.to_bits() == JsValue::FALSE.bits();
        let alpn = crate::server::types::jsvalue_to_owned_string(alpn);
        let choice = with_codec(&socket, |codec| {
            codec.handshaking = false;
            match alpn.as_deref() {
                _ if no_alpn && codec.allow_http1 => {
                    Some((codec.server_handle, std::mem::take(&mut codec.input)))
                }
                Some("http/1.1" | "http/1.0") if codec.allow_http1 => {
                    Some((codec.server_handle, std::mem::take(&mut codec.input)))
                }
                Some("h2") | None => {
                    conn::start_core(codec);
                    None
                }
                _ => {
                    codec.destroyed = true;
                    None
                }
            }
        });
        if let Some(Some((server, leftover))) = choice {
            release(socket.value());
            crate::server::http2_server::release_turnloop_session_socket(session);
            // The HTTP/1 initializer performs the single route store. No read is resubmitted.
            crate::server::turnloop_serve::adopt_alpn_http1(socket.value(), server, leftover);
            let args = [socket.value()];
            crate::server::http_server::emit_to_listeners(server, "secureConnection", &args);
        } else if with_codec(&socket, |codec| codec.destroyed).unwrap_or(true) {
            net::destroy(socket.value());
        } else {
            if let Some(server) = with_codec(&socket, |codec| codec.server_handle) {
                start_idle_timeout(server, session, &socket);
                crate::server::http2_server::announce_session(server, session);
                crate::server::http2_server::origin_frames::announce(server, session);
            }
            conn::flush_id(Target::Session(session));
        }
        undefined()
    }
}

extern "C" fn sink(event: *const tl::NetCompletion) {
    let Some(event) = (unsafe { event.as_ref() }) else {
        return;
    };
    // SAFETY: the runtime keeps the completion live until this sink returns.
    if unsafe { net::dispatch_handshake(event) } {
        return;
    }
    let Some(link) = event.link() else { return };
    let Some(owner) = (unsafe { np::link_event_owner(link) }) else {
        return;
    };
    let socket = RootedSocket::new(owner);
    let session = with_codec(&socket, |codec| {
        if matches!(event.kind, tl::NET_DATA | tl::NET_WROTE) {
            codec.idle.touch();
        }
        if event.kind == tl::NET_WROTE {
            codec.acks.sent();
        }
        codec.session_handle
    });
    match event.kind {
        tl::NET_DATA => {
            let bytes = unsafe { event.bytes() };
            if net::tls_installed(socket.value()) && event.flags & tl::NET_FLAG_PLAINTEXT == 0 {
                net::receive_tls(socket.value(), bytes);
            } else if let Some(session) = session {
                net::received(socket.value(), bytes.len());
                conn::feed(Target::Session(session), bytes);
            }
        }
        tl::NET_EOF => {
            if let Some(session) = session {
                conn::on_eof(Target::Session(session));
            }
        }
        tl::NET_TIMER => {
            if let Some(session) = session {
                net::deadline_expired(socket.value());
                conn::on_timer(Target::Session(session));
            }
        }
        tl::NET_ERROR => {
            if let Some(session) = session {
                conn::on_error(Target::Session(session), unsafe { event.code() }, unsafe {
                    event.syscall()
                });
            }
        }
        tl::NET_WROTE => {
            unsafe { net::dispatch_common(event) };
            if let Some(session) = session.filter(|_| socket.is_current()) {
                read_files(Target::Session(session));
            }
        }
        tl::NET_SHUTDOWN => {
            unsafe {
                net::dispatch_common(event);
            }
            match session {
                // A socket that stays needs its timer, which the end stopped.
                Some(session) if socket.is_current() => {
                    if with_session(session, conn::end_left).unwrap_or(true) {
                        Target::Session(session).fail(false);
                    } else {
                        close_after_socket(session, &socket);
                    }
                }
                None if socket.is_current() => net::destroy(socket.value()),
                _ => {}
            }
        }
        _ => unsafe {
            net::dispatch_common(event);
        },
    }
}

fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}

fn register() {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| assert!(tl::register_link_sink(LINK_SUBSYSTEM, sink)));
}

/// `options` are the bind flags of `target`, with what the cluster adds.
pub(crate) fn listen(
    server_handle: i64,
    target: &H2Target,
    options: tl::BindOptions,
    tls: Option<std::sync::Arc<perry_ext_net::ServerTls>>,
    no_delay: bool,
) -> Result<(u16, String), tl::NetError> {
    register();
    let scope = TransientRootScope::enter();
    let existing = crate::server::http_server::with_base_server(server_handle, |server| {
        server.transport_listener
    })
    .ok_or_else(|| tl::error_from_os(None, "listen"))?;
    let listener = scope.root_nanbox(if net::server_link(existing).is_ok() {
        existing
    } else {
        let callback = scope.root_addr(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(accepted, 1; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        ) as i64);
        unsafe {
            perry_ffi::set_closure_capture_f64(
                callback.get() as *mut RawClosureHeader,
                0,
                server_handle as f64,
            );
        }
        net::new_server(
            undefined(),
            f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits()),
        )
    });
    net::accept_for(
        listener.get(),
        crate::server::http2_server::object::value(server_handle),
    );
    crate::server::http_server::with_base_server_mut(server_handle, |server| {
        server.transport_listener = listener.get()
    });
    if let Some(path) = &target.path {
        net::listen_pipe(listener.get(), path, target.backlog, tls)?;
        return Ok((0, path.to_string()));
    }
    let bind = |host| {
        net::listen_tcp(
            listener.get(),
            host,
            target.port,
            target.backlog,
            options,
            no_delay,
            tls.clone(),
        )
    };
    // Node's default is every address, or every IPv4 one where IPv6 is missing.
    let bound = match target.host.as_deref() {
        Some(host) => bind(host),
        None => bind("::").or_else(|error| match error.code.as_str() {
            "EAFNOSUPPORT" | "EADDRNOTAVAIL" | "EINVAL" => bind("0.0.0.0"),
            _ => Err(error),
        }),
    }?;
    Ok((bound.port, bound.address))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::http2_session_settings::Http2SettingsState;

    #[test]
    fn the_session_of_a_refused_client_is_dropped() {
        crate::test_runtime::install();
        for (secure, kept) in [(true, false), (false, true)] {
            let scope = TransientRootScope::enter();
            // No handshake ran on it.
            let socket = scope.root_nanbox(net::new_socket(net::ROUTE, undefined()));
            let session = crate::server::http2_server::register_turnloop_server_session(
                0,
                socket.get(),
                0,
                secure,
                "h2",
                Http2SettingsState::default(),
            );
            let on_close = scope.root_addr(perry_ffi::alloc_closure(
                perry_ffi::js_function_info!(socket_closed, 0; with_flags(perry_ffi::FN_BUILTIN)),
                2,
            ) as i64);
            let on_close = on_close.get() as *mut RawClosureHeader;
            unsafe {
                perry_ffi::set_closure_capture_f64(on_close, 0, session as f64);
                perry_ffi::set_closure_capture_f64(on_close, 1, 0.0);
                socket_closed(on_close, JsThis::from_f64(socket.get()));
            }
            assert_eq!(perry_ffi::handle_exists(session), kept);
            perry_ffi::drop_handle(session);
        }
    }
}
