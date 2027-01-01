//! Link-token completion sink. JS runs after the driver's turn has returned.

use super::{payload_closed as closed, payload_events as events, payload_server as server};
use super::{payload_provider as provider, payload_socket as socket, payload_transport as p};
use perry_ffi::native_payload::{self as np, OwnerLink};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};

pub(crate) const ROUTE: u8 = crate::TURNLOOP_SUBSYSTEM;
pub(crate) const TLS_SUBSYSTEM: u8 = 4;

pub(crate) fn register() {
    static REGISTERED: std::sync::Once = std::sync::Once::new();
    REGISTERED.call_once(|| {
        assert!(
            tl::register_link_sink(ROUTE, sink),
            "net link sink registration refused"
        );
        assert!(
            tl::register_link_sink(TLS_SUBSYSTEM, sink),
            "TLS wrapper link sink registration refused"
        );
    });
}

pub(crate) fn enabled() -> bool {
    register();
    tl::available(ROUTE)
}

pub(crate) fn snapshot(socket: OwnerLink) -> Option<tl::HandleSnapshot> {
    // SAFETY: The caller retains this link on its owning agent; projection validates family/open
    // lifecycle and the snapshot/core read is callback-free.
    unsafe {
        p::socket_core(socket)
            .ok()
            .and_then(|core| tl::link_snapshot_handle(&mut *core, socket))
    }
}
pub(crate) fn matches(socket: OwnerLink, snapshot: &tl::HandleSnapshot) -> bool {
    // SAFETY: The caller retains this link on its owning agent; projection validates family/open
    // lifecycle and the snapshot/core read is callback-free.
    unsafe {
        p::socket_core(socket)
            .ok()
            .is_some_and(|core| tl::link_handle_matches(&mut *core, socket, snapshot))
    }
}

pub(crate) extern "C" fn sink(completion: *const tl::NetCompletion) {
    if completion.is_null() {
        return;
    }
    // SAFETY: The runtime keeps the completion and its spans valid until this sink returns; these
    // reads do not retain the borrowed metadata.
    let event = unsafe { &*completion };
    let Some(link) = event.link() else {
        return;
    };
    // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
    // immediately, before allocation.
    let Some(owner) = (unsafe { np::link_event_owner(link) }) else {
        return;
    };
    let scope = TransientRootScope::enter();
    let original = scope.root_nanbox(owner);
    if event.kind == tl::NET_DATA && event.flags & tl::NET_FLAG_STALE == 0 {
        // SAFETY: The runtime keeps the completion and its spans valid until this sink returns;
        // these reads do not retain the borrowed metadata. Payload projection validates
        // family/lifecycle, and its borrow ends before event callbacks.
        unsafe {
            if let Ok(window) = np::project::<p::SocketPayload>(original.get(), &p::SOCKET) {
                let payload = &mut *window.payload;
                if payload.ext.tls.is_none() && !payload.ext.tls_parent {
                    let bytes = event.bytes();
                    payload.ext.bytes_read =
                        payload.ext.bytes_read.saturating_add(bytes.len() as u64);
                    socket::refresh_timeout_proven(payload, window.link);
                    let (window, listeners) =
                        match events::listener_count_fast(original.get(), "data") {
                            Some(count) => (window, count),
                            None => {
                                // Only the listener read was inconclusive. Keep the
                                // plain transport route, but end the native window
                                // across Get and reject a close or reconnect.
                                let Some(snapshot) =
                                    tl::link_snapshot_handle(&mut payload.core, link)
                                else {
                                    return;
                                };
                                let count = events::listener_count(original.get(), "data");
                                let Ok(fresh) =
                                    np::project::<p::SocketPayload>(original.get(), &p::SOCKET)
                                else {
                                    return;
                                };
                                if !tl::link_handle_matches(
                                    &mut (*fresh.payload).core,
                                    fresh.link,
                                    &snapshot,
                                ) {
                                    return;
                                }
                                (fresh, count)
                            }
                        };
                    super::payload_delivery::data_proven(
                        &scope, &original, window, bytes, listeners,
                    );
                    return;
                }
            }
        }
    }
    // Plain write acknowledgements carry no JS values. The completion's link
    // pins its owner, and this one projection proves the callback-free window.
    if event.kind == tl::NET_WROTE && event.user == 0 && event.flags & tl::NET_FLAG_STALE == 0 {
        // SAFETY: The receiver is rooted and projection validates its agent, family and open
        // lifecycle; the pointer is consumed before allocation/JS or freshly projected afterward.
        unsafe {
            if let Ok(window) = np::project::<p::SocketPayload>(original.get(), &p::SOCKET) {
                let payload = &mut *window.payload;
                if payload.ext.tls.is_none()
                    && !payload.ext.tls_parent
                    && payload.ext.coalesced_users.is_empty()
                    && !payload.ext.need_drain
                    && !payload.ext.write_resource
                    && payload.ext.drain_end.is_none()
                {
                    if tl::link_snapshot_handle(&mut payload.core, window.link).is_some() {
                        payload.ext.bytes_written =
                            payload.ext.bytes_written.saturating_add(event.len as u64);
                        payload.ext.queued =
                            event.queued.saturating_add(payload.ext.cork_bytes.len());
                        socket::refresh_timeout_proven(payload, window.link);
                    }
                    return;
                }
            }
        }
    }
    let owner = scope.root_nanbox(
        if p::socket_link(original.get()).is_ok()
            && (event.kind == tl::NET_CLOSED || super::payload_tls::installed(link))
        {
            // SAFETY: The owner/link is family-checked on this agent; state comes from its traced
            // cell and is rooted before any later allocation.
            let state = scope.root_nanbox(unsafe { p::socket_state(link, false) });
            let pending = scope.root_nanbox(
                // SAFETY: The runtime keeps the completion and its spans valid until this sink
                // returns; these reads do not retain the borrowed metadata.
                unsafe { event.closed_handle_parts() }
                    .map(|parts| closed::peek(state.get(), parts))
                    .unwrap_or_else(p::undefined),
            );
            let saved = scope.root_nanbox(p::record_get(pending.get(), "tlsWrapper"));
            let wrapper = scope.root_nanbox(if p::socket_link(saved.get()).is_ok() {
                saved.get()
            } else if event.kind != tl::NET_CLOSED
                || (!JsValue::from_bits(pending.get().to_bits()).is_pointer()
                    && event.flags & tl::NET_FLAG_STALE == 0)
            {
                let current = scope.root_nanbox(p::record_get(state.get(), "tlsWrapper"));
                if p::socket_link(current.get())
                    // SAFETY: The retained link belongs to this agent; projection checks
                    // family/open lifecycle, and field/core access ends before allocation or JS.
                    .is_ok_and(|own| unsafe { p::socket_ptr(own) }.is_ok())
                {
                    current.get()
                } else {
                    original.get()
                }
            } else {
                original.get()
            });
            if p::socket_link(wrapper.get()).is_ok() {
                wrapper.get()
            } else {
                original.get()
            }
        } else {
            original.get()
        },
    );
    if p::server_link(owner.get()).is_ok() {
        match event.kind {
            tl::NET_ACCEPT => server::accepted(owner.get(), completion),
            tl::NET_ERROR => {
                // SAFETY: The retained link belongs to this agent; projection checks family/open
                // lifecycle, and field/core access ends before allocation or JS.
                let snapshot = unsafe {
                    p::server_core(link)
                        .ok()
                        .and_then(|core| tl::link_snapshot_handle(&mut *core, link))
                };
                let error = socket::error(
                    // SAFETY: The runtime keeps the completion and its spans valid until this sink
                    // returns; these reads do not retain the borrowed metadata.
                    unsafe { event.code() }.unwrap_or("EIO"),
                    &error_message(event, None),
                );
                let error = scope.root_nanbox(error);
                let name = events::string("error");
                events::server_emit_in(
                    provider::resource(owner.get()),
                    owner.get(),
                    &[name, error.get()],
                );
                // SAFETY: The retained link belongs to this agent; projection checks family/open
                // lifecycle, and field/core access ends before allocation or JS.
                if snapshot.as_ref().is_some_and(|snapshot| unsafe {
                    p::server_core(link)
                        .ok()
                        .is_some_and(|core| tl::link_handle_matches(&mut *core, link, snapshot))
                }) {
                    server::close(owner.get(), p::undefined());
                }
            }
            _ => {}
        }
        return;
    }
    if p::socket_link(owner.get()).is_err() {
        return;
    }
    let _account = p::AccountSocket(link);
    match event.kind {
        tl::NET_CONNECT => connected(owner.get()),
        tl::NET_DATA => {
            // SAFETY: The runtime keeps the completion and its spans valid until this sink returns;
            // these reads do not retain the borrowed metadata.
            let bytes = unsafe { event.bytes() };
            if event.flags & tl::NET_FLAG_PLAINTEXT == 0 && super::payload_tls::installed(link) {
                super::payload_tls::receive(owner.get(), bytes, true);
                return;
            }
            // SAFETY: The retained link belongs to this agent; projection checks family/open
            // lifecycle, and field/core access ends before allocation or JS.
            unsafe {
                if let Ok(payload) = p::socket_ptr(link) {
                    (*payload).ext.bytes_read =
                        (*payload).ext.bytes_read.saturating_add(bytes.len() as u64);
                }
            }
            socket::refresh_timeout(link);
            socket::data(owner.get(), bytes);
        }
        tl::NET_EOF => eof(owner.get()),
        tl::NET_WROTE => {
            if super::payload_tls::installed(link) {
                super::payload_tls::wrote(owner.get(), event.len, false);
            } else {
                wrote(
                    owner.get(),
                    event.user,
                    event.len,
                    event.queued,
                    event.flags & tl::NET_FLAG_SYNC_WRITE != 0,
                );
            }
        }
        tl::NET_SHUTDOWN => shutdown(owner.get(), event.user),
        tl::NET_CLOSED => {
            if owner.get().to_bits() != original.get().to_bits() {
                // A wrapper may reopen on its own cell before this parent
                // handle's Closed arrives. It remains an owner event only.
                let mut closed = *event;
                if socket::link(owner.get()) != link {
                    closed.flags |= tl::NET_FLAG_STALE;
                }
                // Dispose both resources before either close listener runs.
                // A listener may reopen either object during the first emit.
                let wrapper_record = scope.root_nanbox(prepare_socket_closed(owner.get(), &closed));
                let parent_record = scope.root_nanbox(prepare_socket_closed(original.get(), event));
                // Node's TLSSocket emits its 'close' from the parent's.
                emit_socket_closed(original.get(), parent_record.get());
                emit_socket_closed(owner.get(), wrapper_record.get());
            } else {
                socket_closed(owner.get(), event);
            }
        }
        tl::NET_ERROR => {
            // A shutdown completion follows all accepted writes. Node completes
            // its finalizer when the peer is already gone, without turning a
            // successful child exit into an unhandled socket error.
            // SAFETY: Completion strings live through this sink; projection only reads
            // native state, without retaining a borrow across callbacks or allocation.
            let ended_peer = event.flags & tl::NET_FLAG_STALE == 0
                && event.terminal != 0
                && event.queued == 0
                && unsafe {
                    event.code() == Some("ENOTCONN")
                        && event.syscall() == Some("shutdown")
                        && p::socket_ptr(link).is_ok_and(|payload| {
                            let fields = &(*payload).ext;
                            fields.opened
                                && !fields.connecting
                                && fields.write_ended
                                && !fields.shutdown_done
                        })
                };
            // The reset of a peer that closed first overtakes the shutdown on
            // Windows. Both sides are done, and the shutdown's end closes.
            // SAFETY: as above.
            let reset_after_end = cfg!(windows)
                && unsafe {
                    event.code() == Some("ECONNRESET")
                        && event.syscall() == Some("read")
                        && p::socket_ptr(link).is_ok_and(|payload| {
                            let fields = &(*payload).ext;
                            fields.read_end_emitted && fields.write_ended && !fields.shutdown_done
                        })
                };
            if ended_peer {
                shutdown(owner.get(), event.user);
            } else if !reset_after_end {
                let target = connect_target(link, event);
                let error = scope.root_nanbox(socket_error_value(
                    // SAFETY: The runtime keeps the completion and its spans valid until this sink
                    // returns; these reads do not retain the borrowed metadata.
                    unsafe { event.syscall() }.unwrap_or("read"),
                    // SAFETY: as above.
                    unsafe { event.code() }.unwrap_or("EIO"),
                    target.as_ref(),
                ));
                // SAFETY: as above.
                // SAFETY: as above.
                let error = match unsafe { event.syscall() } {
                    Some("getaddrinfo") => {
                        super::payload_lookup::failed(owner.get(), error.get());
                        error
                    }
                    Some("connect") => match super::payload_lookup::connect_error(
                        owner.get(),
                        error.get(),
                        target.as_ref(),
                    ) {
                        Some(error) => scope.root_nanbox(error),
                        None => return,
                    },
                    _ => error,
                };
                socket::destroy(owner.get(), error.get());
            }
        }
        tl::NET_TIMER => {
            if !super::payload_tls::timed_out(owner.get()) {
                events::emit(owner.get(), "timeout", &[]);
            }
        }
        // SAFETY: The runtime keeps the completion and its spans valid until this sink returns.
        tl::NET_LOOKUP => super::payload_lookup::resolved(owner.get(), unsafe { event.bytes() }),
        tl::NET_ATTEMPT => super::payload_lookup::attempted(owner.get(), event),
        _ => {}
    }
}

#[cfg(all(test, unix))]
pub(super) fn deliver_for_test(completion: &tl::NetCompletion) {
    sink(completion);
}

/// The peer a failed `connect` was attempting, which Node puts in the message
/// and on the error. A hostname whose every address failed has no handle left.
fn connect_target(link: OwnerLink, event: &tl::NetCompletion) -> Option<tl::Endpoint> {
    // SAFETY: The runtime keeps the completion and its spans valid until this sink returns.
    if unsafe { event.syscall() } != Some("connect") {
        return None;
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
    // and the address read is callback-free.
    let peer = unsafe {
        let core = p::socket_core(link).ok()?;
        tl::link_peer_address(&mut *core, link).filter(|peer| !peer.address.is_empty())
    };
    peer.or_else(|| pipe_target(link))
}

/// The path of a socket that connects to a pipe. It has no port and no family.
pub(crate) fn pipe_target(link: OwnerLink) -> Option<tl::Endpoint> {
    // SAFETY: The projection checks family and lifecycle; the read ends before any JS.
    unsafe {
        let fields = &(*p::socket_ptr(link).ok()?).ext;
        fields.pipe.then(|| tl::Endpoint {
            address: fields.host.clone(),
            port: 0,
            family: 0,
        })
    }
}

fn error_message(event: &tl::NetCompletion, target: Option<&tl::Endpoint>) -> String {
    socket_error_message(
        // SAFETY: The runtime keeps the completion and its spans valid until this sink returns;
        // these reads do not retain the borrowed metadata.
        unsafe { event.syscall() }.unwrap_or("read"),
        // SAFETY: The runtime keeps the completion and its spans valid until this sink returns;
        // these reads do not retain the borrowed metadata.
        unsafe { event.code() }.unwrap_or("EIO"),
        target,
    )
}

/// Node's message for a socket failure: `"<syscall> <CODE>"`, followed by the
/// peer for a failed connect (`connect ECONNREFUSED 127.0.0.1:1`), whose port
/// is left out when it is 0, as it is for a pipe.
pub fn socket_error_message(syscall: &str, code: &str, target: Option<&tl::Endpoint>) -> String {
    match target {
        Some(target) if target.port == 0 => format!("{syscall} {code} {}", target.address),
        Some(target) => format!("{syscall} {code} {}:{}", target.address, target.port),
        None => format!("{syscall} {code}"),
    }
}

/// The `Error` a `net.Socket` emits for a socket failure: the message from
/// [`socket_error_message`], with `.code`, `.errno` and `.syscall`, and
/// `.address` / `.port` when `target` names the peer a connect was attempting.
/// Other transports on the loop (an HTTP/2 client session) build theirs here so
/// the two cannot drift. The caller roots the result before allocating again.
pub fn socket_error_value(syscall: &str, code: &str, target: Option<&tl::Endpoint>) -> f64 {
    let scope = TransientRootScope::enter();
    let error = scope.root_nanbox(socket::error(
        code,
        &socket_error_message(syscall, code, target),
    ));
    if let Some(target) = target {
        p::own_set(error.get(), "address", events::string(&target.address));
        if target.port != 0 {
            p::own_set(error.get(), "port", f64::from(target.port));
        }
    }
    error.get()
}

/// libuv's description for the codes a `listen()` can fail with.
fn listen_error_description(code: &str) -> &'static str {
    match code {
        "EADDRINUSE" => "address already in use",
        "EEXIST" => "file already exists",
        "EACCES" => "permission denied",
        "EADDRNOTAVAIL" => "address not available",
        "EINVAL" => "invalid argument",
        "ENOTFOUND" => "getaddrinfo ENOTFOUND",
        "EAFNOSUPPORT" => "address family not supported",
        "EMFILE" => "too many open files",
        "ENOTSUP" => "operation not supported on socket",
        "EAGAIN" => "resource temporarily unavailable",
        _ => "listen failed",
    }
}

/// Node's message for a failed listen: `<syscall> <CODE>: <description>`, then
/// `<address>:<port>`, or the address alone when there is no port (a pipe).
fn listen_error_message(code: &str, syscall: &str, address: &str, port: i32) -> String {
    let description = listen_error_description(code);
    if address.is_empty() {
        format!("{syscall} {code}: {description}")
    } else if port > 0 {
        format!("{syscall} {code}: {description} {address}:{port}")
    } else {
        format!("{syscall} {code}: {description} {address}")
    }
}

/// The `Error` a server emits for a failed `listen()`, shared by `net` and the
/// HTTP servers. `port` is -1 for a pipe, as in Node. The caller roots the
/// result before allocating again.
pub fn listen_error_value(code: &str, errno: i32, syscall: &str, address: &str, port: i32) -> f64 {
    let scope = TransientRootScope::enter();
    let message = listen_error_message(code, syscall, address, port);
    let value = perry_ffi::error_value_with_code(&message, "", perry_ffi::ErrorKind::Error);
    let error = scope.root_nanbox(f64::from_bits(value.bits()));
    p::own_set(error.get(), "code", events::string(code));
    p::own_set(error.get(), "errno", f64::from(errno));
    p::own_set(error.get(), "syscall", events::string(syscall));
    p::own_set(error.get(), "address", events::string(address));
    if port != 0 {
        p::own_set(error.get(), "port", f64::from(port));
    }
    error.get()
}

pub(crate) fn connected(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let Some(snapshot) = snapshot(link) else {
        return;
    };
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(link) {
            (*payload).ext.connecting = false;
            (*payload).ext.opened = true;
        }
    }
    socket::update_addresses(link);
    socket::refresh_timeout(link);
    super::payload_tls::begin_connected(owner.get());
    if !matches(link, &snapshot) {
        return;
    }
    let state = scope.root_nanbox(socket::state(owner.get()));
    let connect = scope.root_nanbox(p::record_get(state.get(), provider::CONNECT));
    // A TLS socket around a socket that was connecting repeats its 'connect'.
    // SAFETY: the retained link belongs to this agent; the returned JS owner is
    // rooted before any allocation.
    let raw = scope.root_nanbox(unsafe { np::link_event_owner(link) }.unwrap_or(owner.get()));
    events::emit_in(connect.get(), raw.get(), "connect", &[]);
    provider::retire(connect.get());
    if !matches(link, &snapshot) {
        return;
    }
    if raw.get().to_bits() != owner.get().to_bits() {
        events::emit(owner.get(), "connect", &[]);
        if !matches(link, &snapshot) {
            return;
        }
    }
    events::emit(raw.get(), "ready", &[]);
    if !matches(link, &snapshot) {
        return;
    }
    socket::flow(owner.get());
}

pub(crate) fn eof(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    if super::payload_tls::handshaking(link) {
        return super::payload_tls::hang_up(owner.get());
    }
    if end_reading(owner.get()) {
        socket::queue_read_end(owner.get());
    }
}

/// Node's `onEofChunk`: nothing more is read, and `'readable'` tells it.
/// `false` when that was known, or a listener closed the socket.
pub(crate) fn end_reading(owner: f64) -> bool {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    // SAFETY: Receipt only marks the callback-free transport state. Deliver
    // end on the existing generation-bound nextTick, like endReadableNT,
    // so promise continuations cannot overtake the deferred writable end.
    let undecoded = unsafe {
        let Ok(payload) = p::socket_ptr(link) else {
            return false;
        };
        let fields = &mut (*payload).ext;
        if fields.read_ended {
            return false;
        }
        fields.read_ended = true;
        std::mem::take(&mut fields.undecoded)
    };
    let Some(snapshot) = snapshot(link) else {
        return false;
    };
    if !undecoded.is_empty() {
        super::payload_delivery::flush_undecoded(owner.get(), undecoded);
        if !eof_owner_matches(owner.get(), link, &snapshot) {
            return false;
        }
    }
    // Readable.onEofChunk notifies even a flowing socket before endReadableNT.
    events::emit(owner.get(), "readable", &[]);
    eof_owner_matches(owner.get(), link, &snapshot)
}

pub(crate) fn emit_eof(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let Some(snapshot) = snapshot(link) else {
        return;
    };
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let emit = unsafe {
        p::socket_ptr(link).ok().is_some_and(|payload| {
            let fields = &mut (*payload).ext;
            if fields.read_end_emitted || !fields.read_buffer.is_empty() {
                return false;
            }
            fields.read_end_emitted = true;
            true
        })
    };
    if !emit {
        return;
    }
    if let Some(error) = super::payload_tls::ended_before_secure(owner.get()) {
        // Node's own listener comes first, so 'end' finds the socket destroyed.
        socket::destroy(owner.get(), error);
        events::emit(owner.get(), "end", &[]);
        return;
    }
    events::emit(owner.get(), "end", &[]);
    if !eof_owner_matches(owner.get(), link, &snapshot) {
        return;
    }
    // End listeners may change the policy. Ordinary lookup may itself run a
    // getter that destroys or reconnects either the wrapper or its transport.
    let auto_end = p::own_get(owner.get(), "allowHalfOpen").to_bits() == JsValue::FALSE.bits();
    if !eof_owner_matches(owner.get(), link, &snapshot) {
        return;
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let action = unsafe {
        p::socket_ptr(link).ok().map(|payload| {
            let fields = &(*payload).ext;
            (fields.write_ended, fields.shutdown_done)
        })
    };
    if auto_end && matches!(action, Some((false, _))) {
        queue_eof_end(owner.get(), link, &snapshot);
    } else if let Some((_, true)) = action {
        socket::destroy(owner.get(), p::undefined());
    }
}

/// Both the logical event owner and the physical transport must still belong
/// to this EOF. A live parent alone does not make a retired TLS wrapper live.
fn eof_owner_matches(owner: f64, link: OwnerLink, snapshot: &tl::HandleSnapshot) -> bool {
    p::socket_link(owner).is_ok_and(|own| {
        // SAFETY: Family/lifecycle projection is callback-free on this agent.
        unsafe { p::socket_ptr(own) }.is_ok()
    }) && socket::transport_link(owner) == Ok(link)
        && matches(link, snapshot)
}

unsafe extern "C" {
    fn js_queue_next_tick(callback: i64);
    fn js_async_hooks_provider_enter(async_id: u64);
    fn js_async_hooks_provider_leave(async_id: u64);
}

/// Like readable's endWritableNT, do not end inside the end event. Only the
/// decision is sampled there; the deferred job checks the original handle
/// and current writable/closed state, without reading the policy a second time.
fn queue_eof_end(owner: f64, link: OwnerLink, snapshot: &tl::HandleSnapshot) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    if !eof_owner_matches(owner.get(), link, snapshot) {
        return;
    }
    // SAFETY: Projection and handle extraction do not allocate or call JS.
    let Some(parts) = (unsafe {
        p::socket_core(link)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, link))
    }) else {
        return;
    };
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(eof_end_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        5,
    ) as i64);
    if !eof_owner_matches(owner.get(), link, snapshot) {
        return;
    }
    // SAFETY: The rooted closure has five traced capture slots. The owner is
    // reloaded after allocation; numeric handle parts are not heap addresses.
    unsafe {
        let closure = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(closure, 0, owner.get());
        for (index, part) in parts.into_iter().enumerate() {
            perry_ffi::set_closure_capture_f64(closure, index as u32 + 1, part as f64);
        }
        // What this end makes, such as 'finish', belongs to the socket.
        let resource = provider::id(provider::resource(owner.get()));
        js_async_hooks_provider_enter(resource);
        js_queue_next_tick(job.get());
        js_async_hooks_provider_leave(resource);
    }
}

unsafe extern "C" fn eof_end_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let parts = std::array::from_fn(|index| {
            perry_ffi::closure_capture_f64(closure, index as u32 + 1) as u32
        });
        let Ok(link) = socket::transport_link(owner.get()) else {
            return p::undefined();
        };
        let Some(snapshot) = snapshot(link) else {
            return p::undefined();
        };
        if !eof_owner_matches(owner.get(), link, &snapshot) {
            return p::undefined();
        }
        // SAFETY: No allocation or callback occurs within this projection. Both
        // logical owner and transport were checked above; no borrow reaches end().
        let should_end = p::socket_core(link)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, link))
            == Some(parts)
            && p::socket_ptr(link)
                .ok()
                .is_some_and(|payload| !(*payload).ext.write_ended);
        if should_end {
            socket::end(owner.get(), p::undefined(), p::undefined(), p::undefined());
        }
        p::undefined()
    }
}

/// `sync`: the kernel took the write whole when it was written (Node's
/// `req.async === false`, [`tl::NET_FLAG_SYNC_WRITE`]).
pub(crate) fn wrote(owner: f64, user: u64, len: usize, queued: usize, sync: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    // SAFETY: The rooted receiver is checked for family and open lifecycle.
    // No native borrow survives callback dispatch.
    if let Ok(window) = unsafe { np::project::<p::SocketPayload>(owner.get(), &p::SOCKET) } {
        let link = window.link;
        // SAFETY: The projection is live until allocation or JS.
        let payload = unsafe { &mut *window.payload };
        if !payload.ext.tls_parent
            && (user == 0 || payload.ext.tls.is_none())
            && payload.ext.coalesced_users.is_empty()
            && !payload.ext.need_drain
            && !payload.ext.write_resource
            && payload.ext.drain_end.is_none()
        {
            if tl::link_snapshot_handle(&mut payload.core, link).is_none() {
                return;
            }
            payload.ext.bytes_written = payload.ext.bytes_written.saturating_add(len as u64);
            payload.ext.queued = queued.saturating_add(payload.ext.cork_bytes.len());
            socket::refresh_timeout_proven(payload, link);
            if user != 0 {
                let resource = if sync {
                    None
                } else {
                    Some(scope.root_nanbox(p::record_get(window.state, provider::TCP)))
                };
                let callback =
                    scope.root_nanbox(socket::take_callback_from_state(&scope, window.state, user));
                call_write_callback(callback.get(), resource.as_ref());
                // The callback itself can end, destroy or reopen the socket.
                finish_drained_end(owner.get(), link);
            }
            return;
        }
    }
    let link = socket::link(owner.get());
    if snapshot(link).is_none() {
        return;
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let users = unsafe {
        p::socket_ptr(link).ok().map(|payload| {
            let fields = &mut (*payload).ext;
            fields.bytes_written = fields.bytes_written.saturating_add(len as u64);
            fields.queued = queued.saturating_add(fields.cork_bytes.len());
            if fields
                .coalesced_users
                .front()
                .is_some_and(|group| group.0 == user)
            {
                // The front predicate and pop share this exclusive, callback-free borrow.
                fields
                    .coalesced_users
                    .pop_front()
                    .expect("observed coalesced front")
                    .1
            } else {
                vec![user]
            }
        })
    };
    socket::refresh_timeout(link);
    // The acknowledged callbacks no longer belong to the writable queue.
    // Root them and their original provider before a drain listener can
    // destroy/reopen the Socket or enqueue another write.
    let callbacks = users
        .unwrap_or_default()
        .into_iter()
        .map(|user| scope.root_nanbox(socket::take_callback(owner.get(), user)))
        .collect::<Vec<_>>();
    let resource = scope.root_nanbox(provider::write_resource(owner.get()));
    let settled = scope.root_nanbox(provider::settle_writes(owner.get()));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let drain = unsafe {
        p::socket_ptr(link).ok().is_some_and(|payload| {
            let fields = &mut (*payload).ext;
            if fields.need_drain && fields.queued == 0 {
                fields.need_drain = false;
                true
            } else {
                false
            }
        })
    };
    if drain {
        events::emit_in(resource.get(), owner.get(), "drain", &[]);
    }
    // Node emits drain before the completed write callbacks. They are already
    // successful completions, including if the drain listener closed its old
    // transport; none of these calls projects the possibly replaced payload.
    for callback in callbacks {
        call_write_callback(callback.get(), (!sync).then_some(&resource));
    }
    provider::retire(settled.get());
    finish_drained_end(owner.get(), link);
}

fn call_write_callback(callback: f64, resource: Option<&perry_ffi::TransientRootedNanbox>) {
    if !socket::is_callback(callback) {
        return;
    }
    let null = f64::from_bits(JsValue::NULL.bits());
    if let Some(resource) = resource {
        events::call_in(resource.get(), callback, JsThis::UNDEFINED, &[null]);
    } else {
        // A synchronous write already runs in the TickObject queued by
        // post_whole. That tick owns its hooks, context and exception restoration.
        events::call(callback, JsThis::UNDEFINED, &[null]);
    }
}

fn finish_drained_end(owner: f64, link: OwnerLink) {
    // The last acknowledged write completes an end() the transport could not
    // shut down (a pipe drains instead).
    if snapshot(link).is_some()
        && let Some(user) = socket::take_drained_end(link)
    {
        shutdown(owner, user);
    }
}

pub(crate) fn shutdown(owner: f64, user: u64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let Some(snapshot) = snapshot(link) else {
        return;
    };
    let state = scope.root_nanbox(socket::state(owner.get()));
    let resource = scope.root_nanbox(p::record_get(state.get(), provider::SHUTDOWN));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let users = unsafe {
        p::socket_ptr(link).ok().map(|payload| {
            let fields = &mut (*payload).ext;
            fields.shutdown_done = true;
            let mut users = vec![user];
            users.append(&mut fields.extra_end_users);
            users
        })
    };
    // Node's Writable: `prefinish` once the final write-side step is done,
    // then the end() callbacks, then `finish`.
    events::emit_in(resource.get(), owner.get(), "prefinish", &[]);
    let null = f64::from_bits(JsValue::NULL.bits());
    for user in users.unwrap_or_default() {
        if !matches(link, &snapshot) {
            return;
        }
        let callback = scope.root_nanbox(socket::take_callback(owner.get(), user));
        if socket::is_callback(callback.get()) {
            events::call_in(resource.get(), callback.get(), JsThis::UNDEFINED, &[null]);
        }
    }
    if !matches(link, &snapshot) {
        return;
    }
    events::emit_in(resource.get(), owner.get(), "finish", &[]);
    provider::retire(resource.get());
    if !matches(link, &snapshot) {
        return;
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let read_ended = unsafe {
        p::socket_ptr(link)
            .ok()
            .is_some_and(|payload| (*payload).ext.read_end_emitted)
    };
    if read_ended {
        socket::destroy(owner.get(), p::undefined());
    }
}

pub(crate) fn socket_closed(owner: f64, event: &tl::NetCompletion) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let record = scope.root_nanbox(prepare_socket_closed(owner.get(), event));
    // The runtime delivers a closed socket's Closed in the close-callbacks
    // phase, after the ticks that cancel its callbacks and emit its error:
    // 'close' is emitted inside it, as Node emits it inside the handle's
    // close callback.
    emit_socket_closed(owner.get(), record.get());
}

fn prepare_socket_closed(owner: f64, event: &tl::NetCompletion) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let link = socket::link(owner.get());
    let Ok(own) = p::socket_link(owner.get()) else {
        return p::undefined();
    };
    // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
    // immediately, before allocation.
    let parent = scope.root_nanbox(unsafe { np::link_event_owner(link) }.unwrap_or(owner.get()));
    let state = scope.root_nanbox(socket::state(owner.get()));
    // A socket closed while resolving had no handle; destroy filed it as [0; 4].
    let mut record = scope.root_nanbox(closed::take(
        state.get(),
        // SAFETY: The runtime keeps the completion and its spans valid until this sink returns;
        // these reads do not retain the borrowed metadata.
        unsafe { event.closed_handle_parts() }.unwrap_or([0; 4]),
    ));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    if event.flags & tl::NET_FLAG_STALE == 0 && unsafe { p::socket_ptr(link) }.is_ok() {
        if !JsValue::from_bits(record.get().to_bits()).is_pointer() {
            record = scope.root_nanbox(closed::record(
                // SAFETY: The runtime keeps the completion and its spans valid until this sink
                // returns; these reads do not retain the borrowed metadata.
                unsafe { event.closed_handle_parts() }.unwrap_or([0; 4]),
            ));
        }
        socket::prepare_release(owner.get(), link);
        if own != link {
            socket::prepare_release(parent.get(), link);
            let parent_state = scope.root_nanbox(socket::state(parent.get()));
            let parent_record = scope.root_nanbox(closed::record(
                // SAFETY: The runtime keeps the completion and its spans valid until this sink
                // returns; these reads do not retain the borrowed metadata.
                unsafe { event.closed_handle_parts() }.unwrap_or([0; 4]),
            ));
            provider::capture_socket(parent_state.get(), parent_record.get());
            closed::append(parent_state.get(), parent_record.get());
        }
        let error = scope.root_nanbox(socket::error("ERR_STREAM_DESTROYED", "Socket is closed"));
        socket::cancel_callbacks(owner.get(), state.get(), error.get());
        socket::leave_server(owner.get());
        if own != link {
            socket::leave_server(parent.get());
        }
        provider::capture_socket(state.get(), record.get());
        super::native_transport::release_codec(owner.get());
        // The driver already retired this handle. No close is submitted here.
        // SAFETY: The rooted owner retains these family-checked links; memory-only release follows
        // the native borrow, and owed completions retain their own cell references.
        unsafe {
            np::close_link(link, &p::SOCKET);
        }
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    if own != link && event.flags & tl::NET_FLAG_STALE == 0 && unsafe { p::socket_ptr(own) }.is_ok()
    {
        if !JsValue::from_bits(record.get().to_bits()).is_pointer() {
            record = scope.root_nanbox(closed::record(
                // SAFETY: The runtime keeps the completion and its spans valid until this sink
                // returns; these reads do not retain the borrowed metadata.
                unsafe { event.closed_handle_parts() }.unwrap_or([0; 4]),
            ));
            socket::prepare_release(owner.get(), link);
            let error =
                scope.root_nanbox(socket::error("ERR_STREAM_DESTROYED", "Socket is closed"));
            socket::cancel_callbacks(owner.get(), state.get(), error.get());
            socket::leave_server(owner.get());
            provider::capture_socket(state.get(), record.get());
        }
        // The driver resource belongs to the parent. Dispose the wrapper's
        // idle payload as well, while its ordinary event object remains.
        // SAFETY: The rooted owner retains these family-checked links; memory-only release follows
        // the native borrow, and owed completions retain their own cell references.
        unsafe {
            np::close_link(own, &p::SOCKET);
        }
    }
    record.get()
}

fn emit_socket_closed(owner: f64, record: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let record = scope.root_nanbox(record);
    let record_exists = JsValue::from_bits(record.get().to_bits()).is_pointer();
    if let Some((job, after)) = record_exists
        .then(|| closed::take_callbacks(record.get()))
        .flatten()
    {
        let job = scope.root_nanbox(job);
        let tick = || JsValue::from_bits(job.get().to_bits()).as_pointer::<u8>() as i64;
        // Each in a tick of its own, so that one that throws holds up no other.
        // SAFETY: the closure is rooted and its address is read at the call.
        unsafe {
            if after {
                // They run in the context of resources that 'close' would retire.
                let keep = f64::from_bits(JsValue::TRUE.bits());
                p::own_set(record.get(), KEEP_RESOURCES, keep);
                queue_socket_closed(owner.get(), record.get());
                js_queue_next_tick(tick());
                queue_close_job(
                    owner.get(),
                    record.get(),
                    perry_ffi::js_function_info!(retire_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
                );
            } else {
                js_queue_next_tick(tick());
                queue_socket_closed(owner.get(), record.get());
            }
        }
        return;
    }
    let error = scope.root_nanbox(if record_exists {
        p::record_get(record.get(), "error")
    } else {
        p::undefined()
    });
    let had_error = !JsValue::from_bits(error.get().to_bits()).is_undefined()
        && !JsValue::from_bits(error.get().to_bits()).is_null();
    let resource = scope.root_nanbox(if record_exists {
        p::record_get(record.get(), provider::TCP)
    } else {
        p::undefined()
    });
    let had_handle = !record_exists
        || p::record_get(record.get(), "hadHandle").to_bits() != JsValue::FALSE.bits();
    let args = if had_handle {
        vec![f64::from_bits(JsValue::from_bool(had_error).bits())]
    } else {
        Vec::new()
    };
    events::emit_in(resource.get(), owner.get(), "close", &args);
    if record_exists
        && p::record_get(record.get(), KEEP_RESOURCES).to_bits() != JsValue::TRUE.bits()
    {
        provider::retire_socket(record.get());
    }
}

/// On a close record whose resources a later [`retire_tick`] retires.
const KEEP_RESOURCES: &str = "keepResources";

unsafe extern "C" fn retire_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    // SAFETY: `queue_close_job` filled both slots.
    provider::retire_socket(unsafe { perry_ffi::closure_capture_f64(closure, 1) });
    p::undefined()
}

unsafe extern "C" fn close_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let record = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        emit_socket_closed(owner.get(), record.get());
        p::undefined()
    }
}

unsafe extern "C" fn closed_wrapper_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let record = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let state = scope.root_nanbox(socket::state(owner.get()));
        // Only the wrapper's idle payload is ours. Its parent may already have
        // reopened by this tick; never project or close that replacement core.
        let Ok(own) = p::socket_link(owner.get()) else {
            return p::undefined();
        };
        if !p::socket_ptr(own).is_ok_and(|payload| (*payload).ext.tls_parent) {
            return p::undefined();
        }
        p::record_set(state.get(), "tlsParent", p::undefined());
        p::record_set(
            state.get(),
            "destroyed",
            f64::from_bits(JsValue::TRUE.bits()),
        );
        np::close_link(own, &p::SOCKET);
        emit_socket_closed(owner.get(), record.get());
        p::undefined()
    }
}

pub(crate) fn queue_closed_wrapper(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let record = scope.root_nanbox(closed::record([0; 4]));
    queue_close_job(
        owner.get(),
        record.get(),
        perry_ffi::js_function_info!(closed_wrapper_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
    );
}

pub(crate) fn queue_socket_closed(owner: f64, record: f64) {
    #[cfg(test)]
    if std::env::var("PERRY_NET_BINDING_SABOTAGE").as_deref() == Ok("late_close") {
        emit_socket_closed(owner, record);
        return;
    }
    queue_close_job(
        owner,
        record,
        perry_ffi::js_function_info!(close_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
    );
}

fn queue_close_job(owner: f64, record: f64, info: &'static perry_ffi::JsFunctionInfo) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let record = scope.root_nanbox(record);
    let job = scope.root_addr(perry_ffi::alloc_closure(info, 2) as i64);
    // SAFETY: The rooted closure was allocated with these capture slots; every JS capture is rooted
    // until the scheduled job owns its traced edge.
    unsafe {
        let ptr = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(ptr, 0, owner.get());
        perry_ffi::set_closure_capture_f64(ptr, 1, record.get());
        unsafe extern "C" {
            fn js_queue_next_tick(job: i64);
        }
        js_queue_next_tick(job.get());
    }
}

#[cfg(test)]
mod listen_error_tests {
    use super::listen_error_message;

    #[test]
    fn message_matches_nodes_shape() {
        assert_eq!(
            listen_error_message("EADDRINUSE", "listen", "127.0.0.1", 47421),
            "listen EADDRINUSE: address already in use 127.0.0.1:47421"
        );
        assert_eq!(
            listen_error_message("EACCES", "listen", "0.0.0.0", 80),
            "listen EACCES: permission denied 0.0.0.0:80"
        );
        assert_eq!(
            listen_error_message("ENOTSUP", "listen", "127.0.0.1", 8080),
            "listen ENOTSUP: operation not supported on socket 127.0.0.1:8080"
        );
    }

    #[test]
    fn message_without_a_port_names_the_address_alone() {
        assert_eq!(
            listen_error_message("EADDRINUSE", "listen", "/tmp/s.sock", -1),
            "listen EADDRINUSE: address already in use /tmp/s.sock"
        );
        assert_eq!(
            listen_error_message("EADDRINUSE", "listen", "", 0),
            "listen EADDRINUSE: address already in use"
        );
    }
}
