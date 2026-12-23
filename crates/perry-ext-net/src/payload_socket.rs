//! Link-routed Socket methods; every reentrant call ends its payload borrow.

use super::payload_delivery::chunk_value;
pub(crate) use super::payload_delivery::data;
use super::payload_transport::{self as p, SocketFields, SOCKET};
use super::{payload_events as events, payload_provider as provider};
use perry_ffi::native_payload::{self as np, OwnerLink, PayloadMiss};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{ArrayHeader, JsThis, JsValue, RawClosureHeader, TransientRootScope};

pub(crate) const HIGH_WATER_MARK: usize = 64 * 1024;

unsafe extern "C" {
    fn js_value_is_closure(bits: i64) -> i32;
    fn js_net_validate_connect_port(port: f64);
    fn js_node_stream_method_once(owner: i64, event: f64, callback: f64) -> f64;
    fn js_array_shift_f64(array: *mut ArrayHeader) -> f64;
    fn js_array_from_jsvalue(elements: *const u64, count: u32) -> *mut ArrayHeader;
    fn js_queue_next_tick(callback: i64);
    fn js_is_truthy(value: f64) -> i32;
}

pub(crate) fn is_callback(value: f64) -> bool {
    // SAFETY: The classifier accepts NaN-boxed JS values, checks their tag before reading a
    // closure, and cannot collect.
    unsafe { js_value_is_closure(value.to_bits() as i64) != 0 }
}

/// The `Error` a socket emits: `.code`, plus `.errno` and `.syscall` when the
/// message has libuv's `"<syscall> <CODE>"` shape, in Node's property order.
pub(crate) fn error(code: &str, message: &str) -> f64 {
    let scope = TransientRootScope::enter();
    let value = perry_ffi::error_value_with_code(message, "", perry_ffi::ErrorKind::Error);
    let error = scope.root_nanbox(f64::from_bits(value.bits()));
    let libuv = libuv_message_parts(message);
    // Looked up in the runtime's table so `code` and `errno` cannot disagree
    // across platforms; Node leaves `errno` off a code libuv does not know.
    if let Some(errno) = libuv
        .map(|(_, code)| tl::errno_for_code(code))
        .filter(|&e| e != 0)
    {
        p::own_set(error.get(), "errno", f64::from(errno));
    }
    p::own_set(error.get(), "code", events::string(code));
    if let Some((syscall, _)) = libuv {
        p::own_set(error.get(), "syscall", events::string(syscall));
    }
    error.get()
}

/// Split libuv's socket-error message shape, `"<syscall> <CODE>"`, into its
/// two halves. Parsing the message keeps it the one source of truth for
/// `.syscall` and `.errno` instead of threading them through every event.
fn libuv_message_parts(msg: &str) -> Option<(&str, &str)> {
    let mut parts = msg.split(' ');
    let syscall = parts.next()?;
    let code = parts.next()?;
    let is_code = code.len() >= 2
        && code.starts_with('E')
        && code
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let is_syscall = !syscall.is_empty()
        && syscall
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
    (is_code && is_syscall).then_some((syscall, code))
}

pub(crate) fn link(owner: f64) -> OwnerLink {
    transport_link(owner).unwrap_or_else(super::payload_prototype::throw_miss)
}

pub(crate) fn transport_link(owner: f64) -> Result<OwnerLink, PayloadMiss> {
    let own = p::socket_link(owner)?;
    // Closed wrappers use their own disposed cell. Their saved completion
    // context can still deliver close, but public methods may not reach a
    // reopened parent's replacement resource through an old parent edge.
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let Ok(payload) = (unsafe { p::socket_ptr(own) }) else {
        return Ok(own);
    };
    // SAFETY: The preceding successful projection proves this payload is live; this access ends
    // before allocation or JS, and TLS results require a fresh generation check.
    if unsafe { !(*payload).ext.tls_parent } {
        return Ok(own);
    }
    // SAFETY: The owner/link is family-checked on this agent; state comes from its traced cell and
    // is rooted before any later allocation.
    let state = unsafe { p::socket_state(own, false) };
    let parent = p::record_get(state, "tlsParent");
    if JsValue::from_bits(parent.to_bits()).is_undefined() {
        Ok(own)
    } else {
        p::socket_link(parent)
    }
}

pub(crate) fn state(owner: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    // SAFETY: The owner/link is family-checked on this agent; state comes from its traced cell and
    // is rooted before any later allocation.
    unsafe {
        p::socket_state(
            p::socket_link(owner.get()).unwrap_or_else(super::payload_prototype::throw_miss),
            true,
        )
    }
}

/// The wrapper and its parent are ordinary objects, with ordinary traced
/// edges in both directions. Existing read tokens continue naming the parent
/// cell; the TLS route reads its wrapper edge when delivering JS events.
pub(crate) fn new_tls_wrapper(parent: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let parent = scope.root_nanbox(parent);
    // A wrapper snapshots its logical parent's public value, independently
    // of whether that parent has a connected transport. The lookup may run JS.
    let allow_half_open = scope.root_nanbox(p::own_get(parent.get(), "allowHalfOpen"));
    let parent_link = link(parent.get());
    let transport_owner =
        // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
        // immediately, before allocation.
        scope.root_nanbox(unsafe { np::link_event_owner(parent_link) }.unwrap_or(parent.get()));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let open = unsafe { p::socket_ptr(parent_link) }.is_ok();
    let owner = scope.root_nanbox(p::alloc_socket(
        super::payload_io::TLS_SUBSYSTEM,
        p::SocketFields {
            tls_parent: true,
            ..Default::default()
        },
    ));
    let state = scope.root_nanbox(state(owner.get()));
    initialize_open_state(owner.get(), state.get());
    p::own_set(owner.get(), "allowHalfOpen", allow_half_open.get());
    p::own_set(owner.get(), "_parent", parent.get());
    let parent_state = scope.root_nanbox(self::state(transport_owner.get()));
    p::record_set(state.get(), "tlsParent", transport_owner.get());
    p::record_set(parent_state.get(), "tlsWrapper", owner.get());
    if !open {
        for key in [
            "bytesRead",
            "bytesWritten",
            "readableEnded",
            "writableEnded",
            "localAddress",
            "localPort",
            "localFamily",
            "peerAddress",
            "peerPort",
            "peerFamily",
        ] {
            let value = scope.root_nanbox(p::record_get(parent_state.get(), key));
            p::record_set(state.get(), key, value.get());
        }
    }
    if open {
        let parent_state = scope.root_nanbox(self::state(transport_owner.get()));
        for key in [
            "refed",
            provider::TCP,
            provider::CONNECT,
            provider::SHUTDOWN,
        ] {
            let value = scope.root_nanbox(p::record_get(parent_state.get(), key));
            p::record_set(state.get(), key, value.get());
        }
        // SAFETY: The parent is rooted; route change freshly validates its live payload and ends
        // before any throw, without replacing the driver or retaining a pointer.
        unsafe {
            if let Err(failure) = p::set_route(parent_link, super::payload_io::TLS_SUBSYSTEM) {
                // Refuse a parent retired while the wrapper's state was built.
                perry_ffi::throw_with_code(
                    &failure.message(),
                    &failure.code,
                    perry_ffi::ErrorKind::Error,
                );
            }
        }
    }
    owner.get()
}

/// Initialize stream state on the ordinary owner. No JS edge enters Rust.
pub(crate) fn new_socket(route: u8, options: f64) -> f64 {
    new_socket_with_trigger(route, options, u64::MAX)
}
pub(crate) fn new_socket_with_trigger(route: u8, options: f64, trigger: u64) -> f64 {
    initialize_socket(route, options, trigger, None)
}
pub(crate) fn initialize_socket(
    route: u8,
    options: f64,
    trigger: u64,
    receiver: Option<f64>,
) -> f64 {
    let scope = TransientRootScope::enter();
    let receiver = receiver.map(|value| scope.root_nanbox(value));
    let options = scope.root_nanbox(options);
    let option = p::own_get(options.get(), "allowHalfOpen");
    // SAFETY: The ordinary property lookup has finished and truthiness cannot
    // allocate or call JS. Constructor coercion is distinct from the strict
    // false check used after EOF; subsequent public writes are not coerced.
    let allow_half_open = unsafe { js_is_truthy(option) != 0 };
    let fields = SocketFields::default();
    let owner = scope.root_nanbox(match receiver {
        Some(receiver) => {
            if !p::attach_socket(receiver.get(), route, fields) {
                super::payload_prototype::throw_miss::<()>(PayloadMiss::Foreign);
            }
            receiver.get()
        }
        None => p::alloc_socket(route, fields),
    });
    let state = scope.root_nanbox(state(owner.get()));
    p::own_set(
        owner.get(),
        "allowHalfOpen",
        f64::from_bits(JsValue::from_bool(allow_half_open).bits()),
    );
    initialize_open_state(owner.get(), state.get());
    let resource = scope.root_nanbox(prepare_tcp(owner.get(), trigger));
    provider::notify(resource.get());
    apply_duplex_options(owner.get(), options.get());
    adopt_fd_option(owner.get(), options.get());
    owner.get()
}

/// Node's Duplex constructor: `readable: false` starts the socket with its
/// readable side ended (no reading, no `end` event), `writable: false` with
/// its writable side finished. Once the other side is done too, the socket
/// destroys itself as an ended Duplex does.
fn apply_duplex_options(owner: f64, options: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let options = scope.root_nanbox(options);
    let is_false = |key: &str| p::own_get(options.get(), key).to_bits() == JsValue::FALSE.bits();
    let readable = !is_false("readable");
    let writable = !is_false("writable");
    if readable && writable {
        return;
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(link(owner.get())) {
            let fields = &mut (*payload).ext;
            if !readable {
                fields.read_ended = true;
                fields.read_end_emitted = true;
            }
            if !writable {
                fields.write_ended = true;
                fields.shutdown_done = true;
            }
        }
    }
}

/// `new net.Socket({ fd })`: the socket owns the program's descriptor (a pipe,
/// FIFO, tty or socket) as its open stream, as under Node. A readable socket
/// starts reading at once, as Node's constructor calls `read(0)`: data that
/// arrives before a consumer is buffered (`readableLength`) in paused mode. A
/// descriptor that cannot be adopted destroys the socket with the error.
fn adopt_fd_option(owner: f64, options: f64) {
    let fd = p::own_get(options, "fd");
    if !JsValue::from_bits(fd.to_bits()).is_number() {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    if !fd.is_finite() || fd < 0.0 || fd.fract() != 0.0 || fd > f64::from(i32::MAX) {
        let failure = error("ERR_OUT_OF_RANGE", "The value of \"fd\" is out of range.");
        destroy(owner.get(), failure);
        return;
    }
    let socket = link(owner.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // core access ends before allocation or JS.
    let result = unsafe {
        p::socket_core(socket)
            .ok()
            .map(|core| tl::link_adopt_descriptor(&mut *core, socket, fd as i32))
    };
    match result {
        Some(Ok(())) => {
            super::native_transport::adopted(owner.get());
            flow(owner.get());
        }
        Some(Err(failure)) => {
            let failure = error(&failure.code, &failure.message());
            destroy(owner.get(), failure);
        }
        None => {}
    }
}

/// A child process's stdio pipe: the parent end of the socketpair the
/// runtime created for a pipe slot becomes a socket that owns it, as Node's
/// `createSocket(handle, readable)` wraps the pipe handle. `options` carries
/// `readable` (false for stdin). The descriptor is consumed on every outcome:
/// it is the runtime's own, never a program fd number, so the `fd` option's
/// fs-registry lookup does not apply.
pub(crate) fn adopt_pipe(options: f64, descriptor: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(initialize_socket(
        super::payload_io::ROUTE,
        options,
        u64::MAX,
        None,
    ));
    #[cfg(unix)]
    {
        use std::os::fd::FromRawFd;
        // SAFETY: the runtime transfers an open descriptor it owns.
        let pipe = unsafe { std::os::fd::OwnedFd::from_raw_fd(descriptor as i32) };
        let socket = link(owner.get());
        // SAFETY: The retained link belongs to this agent; projection checks family/open
        // lifecycle, and core access ends before allocation or JS.
        let result = unsafe {
            match p::socket_core(socket) {
                Ok(core) => Some(tl::link_adopt_stream(&mut *core, socket, pipe)),
                Err(_) => None,
            }
        };
        match result {
            Some(Ok(())) => {
                super::native_transport::adopted(owner.get());
                flow(owner.get());
            }
            Some(Err(failure)) => {
                let failure = error(&failure.code, &failure.message());
                destroy(owner.get(), failure);
            }
            None => {}
        }
    }
    #[cfg(not(unix))]
    {
        let _ = descriptor;
        let failure = error(
            "ERR_FEATURE_UNAVAILABLE_ON_PLATFORM",
            "child process stdio sockets are not available on this platform",
        );
        destroy(owner.get(), failure);
    }
    owner.get()
}

fn prepare_tcp(owner: f64, trigger: u64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state(owner.get()));
    let resource = scope.root_nanbox(provider::publish(
        state.get(),
        provider::TCP,
        b"TCPWRAP",
        trigger,
    ));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(link(owner.get())) {
            (*payload).ext.tcp_async_id = provider::id(resource.get());
        }
    }
    resource.get()
}

fn initialize_open_state(owner: f64, state: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state);
    for key in [
        "destroyed",
        "hadError",
        "readableEnded",
        "writableEnded",
        "writableFinished",
        "unconnectedWriteFailed",
    ] {
        p::record_set(state.get(), key, f64::from_bits(JsValue::FALSE.bits()));
    }
    for key in ["bytesRead", "bytesWritten"] {
        p::record_set(state.get(), key, 0.0);
    }
    for key in [
        "closeError",
        "server",
        "serverGroup",
        "parser",
        "encrypted",
        "authorized",
        "servername",
        "alpnProtocol",
        "authorizationError",
        "protocol",
        "peerCertificateDer",
        "sentIssuersDer",
        "trustedIssuersDer",
        "trustsDefaultRoots",
        "chainAuthorized",
        "ownCertificateDer",
        "checkServerIdentity",
        "identityHost",
        "identityAccepted",
        "identityRefused",
        "session",
        "sessionSupplied",
        "sessionReused",
        "tlsConnected",
        "cipher",
        "tlsWrapper",
        "tlsParent",
        super::payload_lookup::CONNECTION,
        super::payload_lookup::ERRORS,
    ] {
        p::record_set(state.get(), key, p::undefined());
    }
    p::record_set(state.get(), "refed", f64::from_bits(JsValue::TRUE.bits()));
    // SAFETY: This allocation runs on the owning agent; its array result is rooted or installed
    // into a rooted record before further allocation.
    let callbacks = unsafe { perry_ffi::js_array_alloc(0) };
    p::record_set(state.get(), "callbacks", p::boxed_addr(callbacks as i64));
    let _ = owner;
}

pub(crate) fn once(owner: f64, event: &str, callback: f64) {
    if !is_callback(callback) {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let event = events::string(event);
    // SAFETY: The receiver and callback are rooted; listener registration owns their traced edges
    // and runs without a native payload borrow.
    unsafe {
        js_node_stream_method_once(p::raw_owner(owner.get()), event, callback.get());
    }
}

pub(crate) fn connect(owner: f64, arg1: f64, arg2: f64, arg3: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let arg1 = scope.root_nanbox(arg1);
    let arg2 = scope.root_nanbox(arg2);
    let arg3 = scope.root_nanbox(arg3);
    let mut socket = link(owner.get());
    let _transport_owner =
        // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
        // immediately, before allocation.
        scope.root_nanbox(unsafe { np::link_event_owner(socket) }.unwrap_or(owner.get()));
    // SAFETY: The argument is a live JS value on this agent; conversions finish before any payload
    // projection, and allocating paths retain their rooted operands.
    let (host, port, path, callback, lookup) = unsafe {
        if let Some(path) = crate::jsvalue_to_owned_string(arg1.get()) {
            (String::new(), 0.0, Some(path), arg2.get(), p::undefined())
        } else if JsValue::from_bits(arg1.get().to_bits()).is_pointer() {
            let path = crate::get_object_string_field(arg1.get(), "path");
            let port = crate::get_object_number_field(arg1.get(), "port").unwrap_or(0.0);
            let host = crate::get_object_string_field(arg1.get(), "host")
                .or_else(|| crate::get_object_string_field(arg1.get(), "hostname"))
                .unwrap_or_else(|| "localhost".into());
            let lookup = crate::get_object_value_field(arg1.get(), "lookup");
            (
                host,
                port,
                path,
                arg2.get(),
                lookup.unwrap_or_else(p::undefined),
            )
        } else {
            let host = crate::jsvalue_to_owned_string(arg2.get());
            let callback = if host.is_some() {
                arg3.get()
            } else {
                arg2.get()
            };
            (
                host.unwrap_or_else(|| "localhost".into()),
                JsValue::from_bits(arg1.get().to_bits()).to_number(),
                None,
                callback,
                p::undefined(),
            )
        }
    };
    let callback = scope.root_nanbox(callback);
    let lookup = scope.root_nanbox(lookup);
    if path.is_none() {
        // SAFETY: The validator consumes scalar arguments on this agent; no payload borrow is held
        // when it throws.
        unsafe {
            js_net_validate_connect_port(port);
        }
        // Node validates the attempt timeout of every TCP connect, IP hosts included.
        super::payload_lookup::attempt_timeout(arg1.get());
    }
    let wanted = super::payload_lookup::wanted(arg1.get());
    let custom_lookup = path.is_none()
        && crate::ip::classify_ip(&host) == 0
        && super::payload_lookup::validate(lookup.get());
    let own = p::socket_link(owner.get()).unwrap_or_else(super::payload_prototype::throw_miss);
    // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the family
    // without dereferencing a disposed payload.
    if own != socket && unsafe { np::link_lifecycle(own, &SOCKET) } == Ok(np::Lifecycle::Closed) {
        let own_state = scope.root_nanbox(state(owner.get()));
        p::own_set(own_state.get(), "tlsParent", p::undefined());
        socket = own;
    }
    let _account = p::AccountSocket(socket);
    once(owner.get(), "connect", callback.get());
    let state = scope.root_nanbox(state(owner.get()));
    // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the family
    // without dereferencing a disposed payload.
    unsafe {
        if np::link_lifecycle(socket, &SOCKET) == Ok(np::Lifecycle::Closed) {
            p::reopen_socket(socket, super::payload_io::ROUTE).unwrap_or_else(|_| {
                super::payload_prototype::throw_miss::<()>(PayloadMiss::Closed)
            });
            // The ordinary public data property belongs to the logical
            // Socket, not this transport incarnation. Reopen preserves it.
            initialize_open_state(owner.get(), state.get());
        }
    }
    if JsValue::from_bits(p::record_get(state.get(), "unconnectedWriteFailed").to_bits()).to_bool()
    {
        return owner.get();
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let busy = unsafe {
        let fields =
            &(*p::socket_ptr(socket).unwrap_or_else(super::payload_prototype::throw_miss)).ext;
        fields.connecting || fields.opened
    };
    if busy {
        let error = error(
            "ERR_SOCKET_ALREADY_CONNECTED",
            "Socket is already connected",
        );
        events::queue_emit(owner.get(), "error", &[error]);
        return owner.get();
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let fields =
            &mut (*p::socket_ptr(socket).unwrap_or_else(super::payload_prototype::throw_miss)).ext;
        fields.connecting = true;
        fields.host = host.clone();
        fields.port = port as u16;
        fields.wanted = wanted;
    }
    let connection = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    p::record_set(
        state.get(),
        super::payload_lookup::CONNECTION,
        connection.get(),
    );
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let needs_tcp = unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return owner.get();
        };
        (*payload).ext.tcp_async_id == 0
    };
    let tcp = scope.root_nanbox(if needs_tcp {
        prepare_tcp(owner.get(), u64::MAX)
    } else {
        p::record_get(state.get(), provider::TCP)
    });
    let connect = scope.root_nanbox(provider::publish(
        state.get(),
        provider::CONNECT,
        b"TCPCONNECTWRAP",
        provider::id(tcp.get()),
    ));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return owner.get();
        };
        (*payload).ext.connect_async_id = provider::id(connect.get());
    }
    let path_connect = path.clone();
    let result = match (path, custom_lookup) {
        (None, true) => {
            // SAFETY: The retained link belongs to this agent; projection checks family/open
            // lifecycle, and core access ends before `start` runs the lookup.
            let begun = unsafe {
                let core =
                    p::socket_core(socket).unwrap_or_else(super::payload_prototype::throw_miss);
                tl::link_tcp_connect_pending(&mut *core, socket)
            };
            if begun.is_ok() {
                super::payload_lookup::start(
                    owner.get(),
                    arg1.get(),
                    &host,
                    port as u16,
                    lookup.get(),
                );
            }
            begun
        }
        // SAFETY: The retained link belongs to this agent; projection checks family/open
        // lifecycle, and field/core access ends before allocation or JS.
        (path, _) => unsafe {
            let core = p::socket_core(socket).unwrap_or_else(super::payload_prototype::throw_miss);
            match path {
                Some(path) => tl::link_pipe_connect(&mut *core, socket, &path),
                None => tl::link_tcp_connect(&mut *core, socket, &host, port as u16, true),
            }
        },
    };
    if let Err(failure) = result {
        let error = error(&failure.code, &failure.message());
        destroy(owner.get(), error);
        if needs_tcp {
            provider::notify(tcp.get());
        }
        provider::notify(connect.get());
        return owner.get();
    }
    let family = crate::ip::classify_ip(&host);
    if path_connect.is_none() && family != 0 {
        super::payload_lookup::queue_attempt(owner.get(), &host, port, family);
    }
    let snapshot = super::payload_io::snapshot(socket);
    if needs_tcp {
        provider::notify(tcp.get());
    }
    if snapshot
        .as_ref()
        .is_some_and(|snapshot| !super::payload_io::matches(socket, snapshot))
    {
        return owner.get();
    }
    provider::notify(connect.get());
    if snapshot
        .as_ref()
        .is_some_and(|snapshot| !super::payload_io::matches(socket, snapshot))
    {
        return owner.get();
    }
    owner.get()
}

pub(crate) fn update_addresses(socket: OwnerLink) {
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let Ok(core) = p::socket_core(socket) else {
            return;
        };
        let local = tl::link_local_address(&mut *core, socket);
        let peer = tl::link_peer_address(&mut *core, socket);
        let parse = |endpoint: tl::Endpoint| {
            endpoint
                .address
                .parse()
                .ok()
                .map(|ip| std::net::SocketAddr::new(ip, endpoint.port))
        };
        if let Ok(payload) = p::socket_ptr(socket) {
            (*payload).ext.local = local.and_then(parse);
            (*payload).ext.peer = peer.and_then(parse);
        }
    }
}

/// Copy terminal getters before disposing native memory. The owner and state
/// remain ordinary, usable JS objects after the native resource is released.
pub(crate) fn prepare_release(owner: f64, socket: OwnerLink) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let cached = unsafe {
        p::socket_ptr(socket).ok().map(|payload| {
            let fields = &(*payload).ext;
            (
                fields.bytes_read,
                fields.bytes_written,
                fields.read_end_emitted,
                fields.write_ended,
                fields.shutdown_done,
                fields.local,
                fields.peer,
            )
        })
    };
    let state = scope.root_nanbox(state(owner.get()));
    if let Some((read, written, read_ended, write_ended, finished, local, peer)) = cached {
        p::record_set(state.get(), "bytesRead", read as f64);
        p::record_set(state.get(), "bytesWritten", written as f64);
        p::record_set(
            state.get(),
            "readableEnded",
            f64::from_bits(JsValue::from_bool(read_ended).bits()),
        );
        p::record_set(
            state.get(),
            "writableEnded",
            f64::from_bits(JsValue::from_bool(write_ended).bits()),
        );
        p::record_set(
            state.get(),
            "writableFinished",
            f64::from_bits(JsValue::from_bool(finished).bits()),
        );
        for (key, address) in [("local", local), ("peer", peer)] {
            if let Some(address) = address {
                let endpoint = scope.root_nanbox(events::string(&address.ip().to_string()));
                p::record_set(state.get(), &format!("{key}Address"), endpoint.get());
                p::record_set(state.get(), &format!("{key}Port"), address.port() as f64);
                p::record_set(
                    state.get(),
                    &format!("{key}Family"),
                    events::string(if address.is_ipv4() { "IPv4" } else { "IPv6" }),
                );
            }
        }
    } else if p::socket_link(owner.get()).is_ok_and(|own| own != socket) {
        // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
        // immediately, before allocation.
        let Some(parent) = (unsafe { np::link_event_owner(socket) }) else {
            return;
        };
        let parent = scope.root_nanbox(parent);
        let parent_state = scope.root_nanbox(self::state(parent.get()));
        for key in [
            "bytesRead",
            "bytesWritten",
            "readableEnded",
            "writableEnded",
            "writableFinished",
            "localAddress",
            "localPort",
            "localFamily",
            "peerAddress",
            "peerPort",
            "peerFamily",
        ] {
            let value = scope.root_nanbox(p::record_get(parent_state.get(), key));
            p::record_set(state.get(), key, value.get());
        }
    }
    p::record_set(
        state.get(),
        "destroyed",
        f64::from_bits(JsValue::TRUE.bits()),
    );
}

/// The accepted socket stops counting when it is destroyed, even when the
/// transport still owes its close callback. This can queue the server's
/// 'close', so the socket's callbacks and 'error' must be queued before it.
pub(crate) fn leave_server(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state(owner.get()));
    let group = scope.root_nanbox(p::record_get(state.get(), "serverGroup"));
    super::payload_server::child_closed(owner.get(), group.get());
}

pub(crate) fn destroy(owner: f64, error_value: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let error_value = scope.root_nanbox(error_value);
    let socket = link(owner.get());
    let own = p::socket_link(owner.get()).unwrap_or_else(super::payload_prototype::throw_miss);
    let _account = p::AccountSocket(socket);
    // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the family
    // without dereferencing a disposed payload.
    if unsafe { np::link_lifecycle(own, &SOCKET) } == Ok(np::Lifecycle::Closed) {
        return owner.get();
    }
    let state = scope.root_nanbox(state(owner.get()));
    if own == socket {
        let wrapper = scope.root_nanbox(p::record_get(state.get(), "tlsWrapper"));
        if let Ok(wrapper_link) = p::socket_link(wrapper.get()) {
            if wrapper.get().to_bits() != owner.get().to_bits()
                && link(wrapper.get()) == socket
                // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates
                // the family without dereferencing a disposed payload.
                && unsafe { np::link_lifecycle(wrapper_link, &SOCKET) } == Ok(np::Lifecycle::Open)
            {
                destroy(wrapper.get(), error_value.get());
                return owner.get();
            }
        }
    }
    // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the family
    // without dereferencing a disposed payload.
    if own != socket && unsafe { np::link_lifecycle(socket, &SOCKET) } == Ok(np::Lifecycle::Closed)
    {
        // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
        // immediately, before allocation.
        let Some(parent) = (unsafe { np::link_event_owner(socket) }) else {
            return owner.get();
        };
        let parent = scope.root_nanbox(parent);
        let parent_state = scope.root_nanbox(self::state(parent.get()));
        let pending = scope.root_nanbox(super::payload_closed::for_wrapper(
            parent_state.get(),
            owner.get(),
        ));
        let owed = JsValue::from_bits(pending.get().to_bits()).is_pointer();
        let record = scope.root_nanbox(super::payload_closed::record(if owed {
            super::payload_closed::parts(pending.get())
        } else {
            [0; 4]
        }));
        p::record_set(record.get(), "error", error_value.get());
        p::record_set(
            record.get(),
            "hadHandle",
            f64::from_bits(JsValue::TRUE.bits()),
        );
        prepare_release(owner.get(), socket);
        let failure = scope.root_nanbox(error("ERR_STREAM_DESTROYED", "Socket is closed"));
        cancel_callbacks(owner.get(), state.get(), failure.get());
        if !JsValue::from_bits(error_value.get().to_bits()).is_undefined()
            && !JsValue::from_bits(error_value.get().to_bits()).is_null()
        {
            events::queue_emit(owner.get(), "error", &[error_value.get()]);
        }
        leave_server(owner.get());
        provider::capture_socket(state.get(), record.get());
        // SAFETY: The rooted owner retains these family-checked links; memory-only release follows
        // the native borrow, and owed completions retain their own cell references.
        unsafe {
            np::close_link(own, &SOCKET);
        }
        if owed {
            super::payload_closed::append(state.get(), record.get());
        } else {
            super::payload_io::queue_socket_closed(owner.get(), record.get());
        }
        return owner.get();
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let parts = unsafe {
        p::socket_core(socket)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, socket))
    };
    let close_record = scope.root_nanbox(super::payload_closed::record(parts.unwrap_or([0; 4])));
    // SAFETY: The retained link is validated on this agent; its returned JS owner is rooted
    // immediately, before allocation.
    let parent = scope.root_nanbox(unsafe { np::link_event_owner(socket) }.unwrap_or(owner.get()));
    let parent_state = scope.root_nanbox(self::state(parent.get()));
    let wrapper = scope.root_nanbox(p::record_get(parent_state.get(), "tlsWrapper"));
    if p::socket_link(wrapper.get()).is_ok() {
        p::own_set(close_record.get(), "tlsWrapper", wrapper.get());
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
    // and field/core access ends before allocation or JS.
    let (connecting, submitted) = unsafe {
        p::socket_ptr(socket)
            .ok()
            .map_or((false, false), |payload| {
                let fields = &(*payload).ext;
                (fields.connecting, fields.queued > fields.cork_bytes.len())
            })
    };
    let had_handle = own != socket || parts.is_some() || connecting;
    p::own_set(
        close_record.get(),
        "hadHandle",
        f64::from_bits(JsValue::from_bool(had_handle).bits()),
    );
    let had_error = !JsValue::from_bits(error_value.get().to_bits()).is_undefined()
        && !JsValue::from_bits(error_value.get().to_bits()).is_null();
    p::own_set(
        close_record.get(),
        "error",
        if had_error {
            error_value.get()
        } else {
            p::undefined()
        },
    );
    let cancelled = super::payload_lookup::pending_attempt(owner.get(), socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let result = unsafe {
        let core = p::socket_core(socket).unwrap_or_else(super::payload_prototype::throw_miss);
        tl::link_close(&mut *core, socket)
    };
    let owed = match result {
        Ok(owed) => owed,
        // A refused driver close restored the live handle and its pin. Keep
        // its payload installed; disposing it would strand that capability.
        Err(failure) => {
            let failure = error(&failure.code, &failure.message());
            events::queue_emit(owner.get(), "error", &[failure]);
            return owner.get();
        }
    };
    if had_error {
        p::record_set(
            state.get(),
            "hadError",
            f64::from_bits(JsValue::TRUE.bits()),
        );
        p::record_set(state.get(), "closeError", error_value.get());
    }
    prepare_release(owner.get(), socket);
    if own != socket {
        prepare_release(parent.get(), socket);
    }
    // Data handed to the transport fails every pending callback as Node's
    // handle does: ERR_SOCKET_CLOSED_BEFORE_CONNECTION while connecting,
    // ECANCELED once open. Otherwise each callback gets its own stream error.
    let callback_error = if had_error {
        error_value.get()
    } else if submitted && connecting {
        error(
            "ERR_SOCKET_CLOSED_BEFORE_CONNECTION",
            "Socket closed before the connection was established",
        )
    } else if submitted {
        super::payload_io::socket_error_value("write", "ECANCELED", None)
    } else {
        p::undefined()
    };
    cancel_callbacks(owner.get(), state.get(), callback_error);
    // Logical failure follows pending callbacks, independently of the native
    // close acknowledgement. The one-shot lifecycle owns this publication.
    if had_error {
        events::queue_emit(owner.get(), "error", &[error_value.get()]);
    }
    leave_server(owner.get());
    if own != socket {
        leave_server(parent.get());
    }
    if let Some(target) = cancelled {
        super::payload_lookup::cancel_attempt(owner.get(), &target);
    }
    super::native_transport::release_codec(owner.get());
    #[cfg(test)]
    if std::env::var("PERRY_NET_BINDING_SABOTAGE").as_deref() == Ok("churn_backlog") {
        // The N3 fault retains a real owned buffer after its Socket closes.
        // This byte-only leak exists solely in the test executable.
        static LEAK: std::sync::Mutex<Vec<std::collections::VecDeque<u8>>> =
            std::sync::Mutex::new(Vec::new());
        // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
        // and field/core access ends before allocation or JS.
        if let Ok(payload) = unsafe { p::socket_ptr(socket) } {
            // SAFETY: The preceding successful projection proves this payload is live; this access
            // ends before allocation or JS, and TLS results require a fresh generation check.
            let bytes = unsafe { std::mem::take(&mut (*payload).ext.read_buffer) };
            LEAK.lock().unwrap().push(bytes);
        }
    }
    // SAFETY: The rooted owner retains these family-checked links; memory-only release follows the
    // native borrow, and owed completions retain their own cell references.
    unsafe {
        np::close_link(socket, &SOCKET);
        if own != socket {
            np::close_link(own, &SOCKET);
        }
        // N4 fault (test executable only): drop the owed Closed's cell
        // reference at close() instead of when Closed is delivered.
        #[cfg(test)]
        if std::env::var("PERRY_NET_BINDING_SABOTAGE").as_deref() == Ok("early_unref") {
            np::link_unref(socket);
        }
    }
    provider::capture_socket(state.get(), close_record.get());
    if owed {
        super::payload_closed::append(state.get(), close_record.get());
        if own != socket {
            let parent_record =
                scope.root_nanbox(super::payload_closed::record(parts.unwrap_or([0; 4])));
            p::own_set(parent_record.get(), "tlsWrapper", owner.get());
            provider::capture_socket(parent_state.get(), parent_record.get());
            super::payload_closed::append(parent_state.get(), parent_record.get());
        }
    }
    if !owed {
        if own != socket {
            let parent_record = scope.root_nanbox(super::payload_closed::record([0; 4]));
            p::own_set(
                parent_record.get(),
                "hadHandle",
                f64::from_bits(JsValue::FALSE.bits()),
            );
            provider::capture_socket(parent_state.get(), parent_record.get());
            super::payload_io::queue_socket_closed(parent.get(), parent_record.get());
        }
        super::payload_io::queue_socket_closed(owner.get(), close_record.get());
    }
    owner.get()
}

fn array_ptr(array: f64) -> *mut ArrayHeader {
    JsValue::from_bits(array.to_bits()).as_pointer()
}

enum CallbackKind {
    Write,
    End,
}

/// Only the last retired entry stays in the queue. Its undefined callback
/// marks it vacant; registrations only ever publish callable values.
///
/// # Safety
/// The queue is a rooted binding array. Use the result before allocation or JS.
unsafe fn vacant_callback_entry(queue: *mut ArrayHeader) -> Option<*mut ArrayHeader> {
    unsafe {
        if perry_ffi::js_array_length(queue) != 1 {
            return None;
        }
        let entry = perry_ffi::js_array_get(queue, 0).as_pointer::<ArrayHeader>();
        perry_ffi::js_array_get(entry, 1)
            .is_undefined()
            .then_some(entry)
    }
}

fn register_callback(owner: f64, callback: f64, kind: CallbackKind) -> u64 {
    if !is_callback(callback) {
        return 0;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    // A TLS wrapper owns the callback queue but its parent owns the sequence.
    // SAFETY: The rooted owner's projection ends before any allocation or JS.
    let window = unsafe {
        np::project::<p::SocketPayload>(owner.get(), &SOCKET)
            .ok()
            .filter(|w| {
                !(*w.payload).ext.tls_parent && JsValue::from_bits(w.state.to_bits()).is_pointer()
            })
    };
    let socket = window
        .as_ref()
        .map_or_else(|| link(owner.get()), |w| w.link);
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let user = unsafe {
        let payload = match &window {
            Some(w) => w.payload,
            None => p::socket_ptr(socket).unwrap_or_else(super::payload_prototype::throw_miss),
        };
        let fields = &mut (*payload).ext;
        fields.callback_seq = fields.callback_seq.checked_add(1).unwrap_or_else(|| {
            perry_ffi::throw_with_code(
                "Socket callback sequence exhausted",
                "ERR_OUT_OF_RANGE",
                perry_ffi::ErrorKind::RangeError,
            )
        });
        fields.callback_seq
    };
    let state = scope.root_nanbox(window.map_or_else(|| state(owner.get()), |w| w.state));
    let callbacks = scope.root_nanbox(p::record_get(state.get(), "callbacks"));
    // SAFETY: the new entry and the queue are rooted; each call reloads their addresses, and the
    // callback's word is written into the entry before anything can move it.
    unsafe {
        let token = JsValue::from_number(user as f64);
        let end = JsValue::from_bool(matches!(kind, CallbackKind::End));
        if let Some(entry) = vacant_callback_entry(array_ptr(callbacks.get())) {
            // In-bounds stores on our dense entry run the array barrier without growing it.
            perry_ffi::js_array_set(entry, 0, token);
            if perry_ffi::js_array_get(entry, 2).bits() != end.bits() {
                perry_ffi::js_array_set(entry, 2, end);
            }
            perry_ffi::js_array_set(entry, 1, JsValue::from_bits(callback.get().to_bits()));
            return user;
        }
        let entry = [token, JsValue::UNDEFINED, end].map(|v| v.bits());
        let entry = scope.root_addr(js_array_from_jsvalue(entry.as_ptr(), 3) as i64);
        perry_ffi::js_array_set(
            entry.get() as *mut ArrayHeader,
            1,
            JsValue::from_bits(callback.get().to_bits()),
        );
        let updated = perry_ffi::js_array_push(
            array_ptr(callbacks.get()),
            JsValue::from_object_ptr(entry.get() as *mut ArrayHeader),
        );
        p::record_set(state.get(), "callbacks", p::boxed_addr(updated as i64));
    }
    user
}

pub(crate) fn write_callback(owner: f64, callback: f64) -> u64 {
    register_callback(owner, callback, CallbackKind::Write)
}

/// Writes retire in submission order. Consuming the JS queue's prefix also
/// bounds its retained capacity for long-lived sockets; there is no token map.
pub(crate) fn take_callback(owner: f64, user: u64) -> f64 {
    if user == 0 {
        return p::undefined();
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state(owner.get()));
    take_callback_from_state(&scope, state.get(), user)
}

pub(crate) fn take_callback_from_state(scope: &TransientRootScope, state: f64, user: u64) -> f64 {
    let callbacks = scope.root_nanbox(p::record_get(state, "callbacks"));
    // SAFETY: This binding-created array is reached through a rooted record; reads/shift are
    // callback-free, with in-bounds queue entries and no retained element pointer.
    unsafe {
        let callbacks_ptr = array_ptr(callbacks.get());
        if callbacks_ptr.is_null() {
            return p::undefined();
        }
        let count = perry_ffi::js_array_length(callbacks_ptr);
        if count == 0 {
            return p::undefined();
        }
        let entry = perry_ffi::js_array_get(callbacks_ptr, 0);
        let entry_ptr = entry.as_pointer::<ArrayHeader>();
        if perry_ffi::js_array_get(entry_ptr, 0).to_number() as u64 != user {
            return p::undefined();
        }
        let callback = perry_ffi::js_array_get(entry_ptr, 1);
        if count == 1 {
            perry_ffi::js_array_set(entry_ptr, 1, JsValue::UNDEFINED);
        } else {
            js_array_shift_f64(callbacks_ptr);
        }
        f64::from_bits(callback.bits())
    }
}

unsafe extern "C" fn cancel_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let callbacks = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let failure = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 2));
        let resource = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 3));
        // An undefined failure is the stream's own destroyed error, named for the
        // call each callback belongs to.
        let failure_for = |end: bool| {
            if !JsValue::from_bits(failure.get().to_bits()).is_undefined() {
                return failure.get();
            }
            let call = if end { "end" } else { "write" };
            error(
                "ERR_STREAM_DESTROYED",
                &format!("Cannot call {call} after a stream was destroyed"),
            )
        };
        // End callbacks use their actual dispatch array as `this`, as Node does.
        // Move them out of the detached queue entries, leaving only their indices;
        // the array below is the invocation source, not a receiver-only copy.
        let mut end_callbacks = scope.root_addr(perry_ffi::js_array_alloc(0) as i64);
        let count = perry_ffi::js_array_length(array_ptr(callbacks.get()));
        for index in 0..count {
            let entry = scope.root_nanbox(f64::from_bits(
                perry_ffi::js_array_get(array_ptr(callbacks.get()), index).bits(),
            ));
            if perry_ffi::js_array_get(array_ptr(entry.get()), 2).bits() == JsValue::TRUE.bits() {
                let callback = scope.root_nanbox(f64::from_bits(
                    perry_ffi::js_array_get(array_ptr(entry.get()), 1).bits(),
                ));
                let position = perry_ffi::js_array_length(end_callbacks.get() as *mut ArrayHeader);
                end_callbacks = scope.root_addr(perry_ffi::js_array_push(
                    end_callbacks.get() as *mut ArrayHeader,
                    JsValue::from_bits(callback.get().to_bits()),
                ) as i64);
                perry_ffi::js_array_set(
                    array_ptr(entry.get()),
                    1,
                    JsValue::from_number(position as f64),
                );
            }
        }
        loop {
            if perry_ffi::js_array_length(array_ptr(callbacks.get())) == 0 {
                break;
            }
            let entry = scope.root_nanbox(js_array_shift_f64(array_ptr(callbacks.get())));
            if perry_ffi::js_array_get(array_ptr(entry.get()), 2).bits() == JsValue::TRUE.bits() {
                let position =
                    perry_ffi::js_array_get(array_ptr(entry.get()), 1).to_number() as u32;
                let callback = scope.root_nanbox(f64::from_bits(
                    perry_ffi::js_array_get(end_callbacks.get() as *mut ArrayHeader, position)
                        .bits(),
                ));
                // The real queued TickObject already owns context/exception restoration.
                // Reload the rooted dispatch array after each potentially reentrant call.
                events::call(
                    callback.get(),
                    JsThis::from_f64(p::boxed_addr(end_callbacks.get())),
                    &[failure_for(true)],
                );
            } else {
                let callback = scope.root_nanbox(f64::from_bits(
                    perry_ffi::js_array_get(array_ptr(entry.get()), 1).bits(),
                ));
                events::call_in(
                    resource.get(),
                    callback.get(),
                    JsThis::UNDEFINED,
                    &[failure_for(false)],
                );
            }
        }
        let _ = owner;
        p::undefined()
    }
}

pub(crate) fn cancel_callbacks(owner: f64, state: f64, error: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state);
    let error = scope.root_nanbox(error);
    let callbacks = scope.root_nanbox(p::record_get(state.get(), "callbacks"));
    // SAFETY: The queue and its entries are rooted, private dense arrays.
    if unsafe {
        let queue = array_ptr(callbacks.get());
        perry_ffi::js_array_length(queue) == 0 || vacant_callback_entry(queue).is_some()
    } {
        return;
    }
    // SAFETY: This allocation runs on the owning agent; its array result is rooted or installed
    // into a rooted record before further allocation.
    let replacement = unsafe { perry_ffi::js_array_alloc(0) };
    p::record_set(state.get(), "callbacks", p::boxed_addr(replacement as i64));
    let resource = scope.root_nanbox(provider::resource(owner.get()));
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(cancel_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        4,
    ) as i64);
    // SAFETY: The rooted closure was allocated with these capture slots; every JS capture is rooted
    // until the scheduled job owns its traced edge.
    unsafe {
        let job_ptr = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(job_ptr, 0, owner.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 1, callbacks.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 2, error.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 3, resource.get());
        js_queue_next_tick(job.get());
    }
}

unsafe extern "C" fn unopened_write_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let failure = scope.root_nanbox(error("ERR_SOCKET_CLOSED", "Socket is closed"));
        destroy(owner.get(), failure.get())
    }
}

fn unopened_write_failure(owner: f64, callback: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    register_callback(owner.get(), callback.get(), CallbackKind::Write);
    let state = scope.root_nanbox(state(owner.get()));
    if JsValue::from_bits(p::record_get(state.get(), "unconnectedWriteFailed").to_bits()).to_bool()
    {
        return;
    }
    p::record_set(
        state.get(),
        "unconnectedWriteFailed",
        f64::from_bits(JsValue::TRUE.bits()),
    );
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(unopened_write_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    ) as i64);
    // SAFETY: The rooted closure was allocated with these capture slots; every JS capture is rooted
    // until the scheduled job owns its traced edge.
    unsafe {
        perry_ffi::set_closure_capture_f64(job.get() as *mut RawClosureHeader, 0, owner.get());
        js_queue_next_tick(job.get());
    }
}

pub(crate) fn write(owner: f64, chunk: f64, encoding: f64, callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let chunk = scope.root_nanbox(chunk);
    let encoding = scope.root_nanbox(encoding);
    let callback = scope.root_nanbox(callback);
    let callback = scope.root_nanbox(if is_callback(encoding.get()) {
        encoding.get()
    } else {
        callback.get()
    });
    // Validation/decoding may allocate or inspect an invalid encoding. Prove
    // the receiver only afterward, then retain the native window until JS runs.
    // SAFETY: The argument is a live JS value on this agent; conversions finish before any payload
    // projection, and allocating paths retain their rooted operands.
    let encoding_value = if is_callback(encoding.get()) {
        p::undefined()
    } else {
        encoding.get()
    };
    let bytes =
        unsafe { crate::jsvalue::jsvalue_to_encoded_socket_bytes(chunk.get(), encoding_value) }
            .unwrap_or_default();
    // SAFETY: The receiver is rooted and projection validates its agent, family and open lifecycle;
    // the pointer is consumed before allocation/JS or freshly projected afterward.
    let window = match unsafe { super::native_transport::transport_window(owner.get()) } {
        Ok(window) => window,
        Err(miss) => {
            let socket = link(owner.get());
            // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the
            // family without dereferencing a disposed payload.
            if unsafe { np::link_lifecycle(socket, &SOCKET) } == Ok(np::Lifecycle::Closed) {
                if is_callback(callback.get()) {
                    let error = error(
                        "ERR_STREAM_DESTROYED",
                        "Cannot call write after a stream was destroyed",
                    );
                    events::queue_call(owner.get(), callback.get(), &[error]);
                }
                return f64::from_bits(JsValue::FALSE.bits());
            }
            super::payload_prototype::throw_miss(miss)
        }
    };
    let socket = window.link;
    let _account = p::AccountSocket(socket);
    // SAFETY: The preceding successful projection proves this payload is live; this access ends
    // before allocation or JS, and TLS results require a fresh generation check.
    let (unopened, ended) = unsafe {
        let fields = &(*window.payload).ext;
        (
            !fields.opened && !fields.connecting && fields.cork_depth == 0,
            fields.write_ended,
        )
    };
    if unopened {
        unopened_write_failure(owner.get(), callback.get());
        return f64::from_bits(JsValue::FALSE.bits());
    }
    if ended {
        let error = scope.root_nanbox(error("ERR_STREAM_WRITE_AFTER_END", "write after end"));
        if is_callback(callback.get()) {
            events::queue_call(owner.get(), callback.get(), &[error.get()]);
        }
        destroy(owner.get(), error.get());
        return f64::from_bits(JsValue::FALSE.bits());
    }
    let (user, window) = if is_callback(callback.get()) {
        let user = register_callback(owner.get(), callback.get(), CallbackKind::Write);
        // Callback registration allocates, so its old projection ends here.
        // SAFETY: The receiver is rooted and projection validates its agent, family and open
        // lifecycle; the pointer is consumed before allocation/JS or freshly projected afterward.
        let window = unsafe { super::native_transport::transport_window(owner.get()) }
            .unwrap_or_else(super::payload_prototype::throw_miss);
        (user, window)
    } else {
        (0, window)
    };
    let payload = window.payload;
    // SAFETY: The preceding successful projection proves this payload is live; this access ends
    // before allocation or JS, and TLS results require a fresh generation check.
    let may_run_js = unsafe { (*payload).ext.tls.is_some() };
    // Only TLS can reenter JS during submission. Retain the driver's existing
    // generation so an identity-preserving reopen cannot receive old results.
    let write_snapshot = may_run_js
        .then(|| super::payload_io::snapshot(socket))
        .flatten();
    // TLS drive returns before any JS when there is no driver snapshot. That
    // submission is callback-free too; a pending resolve has its own snapshot.
    let may_run_js = may_run_js && write_snapshot.is_some();
    // SAFETY: The preceding successful projection proves this payload is live; this access ends
    // before allocation or JS, and TLS results require a fresh generation check.
    let corked = unsafe {
        let fields = &mut (*window.payload).ext;
        if fields.cork_depth != 0 {
            fields.queued = fields.queued.saturating_add(bytes.len());
            fields.cork_bytes.extend_from_slice(&bytes);
            if user != 0 {
                fields.cork_users.push(user);
            }
            true
        } else {
            false
        }
    };
    if !corked {
        // SAFETY: The freshly projected window is current; plain I/O is callback-free and TLS ends
        // the native borrow before JS. Its generation is rechecked before using results.
        let result = unsafe { super::payload_tls::write_proven(owner.get(), window, &bytes, user) };
        match result {
            // SAFETY: The retained link belongs to this agent; projection checks family/open
            // lifecycle, and field/core access ends before allocation or JS.
            Ok(queued) => unsafe {
                if !may_run_js {
                    (*payload).ext.queued = queued;
                } else if write_snapshot
                    .as_ref()
                    .is_some_and(|snapshot| super::payload_io::matches(socket, snapshot))
                {
                    if let Ok(payload) = p::socket_ptr(socket) {
                        (*payload).ext.queued = queued;
                    }
                }
            },
            Err(failure) => {
                // A TLS drive may have reopened the cell while reporting an
                // old write error. That error cannot destroy the new driver.
                if may_run_js
                    && !write_snapshot
                        .as_ref()
                        .is_some_and(|expected| super::payload_io::matches(socket, expected))
                {
                    return f64::from_bits(JsValue::FALSE.bits());
                }
                let error = error(&failure.code, &failure.message());
                destroy(owner.get(), error);
                return f64::from_bits(JsValue::FALSE.bits());
            }
        }
    }
    // A TLS drive can invoke JS and replace the payload. Plain submission and
    // corking cannot; use their proven pointer rather than validating again.
    let payload = if may_run_js && !corked {
        if !write_snapshot
            .as_ref()
            .is_some_and(|expected| super::payload_io::matches(socket, expected))
        {
            return f64::from_bits(JsValue::FALSE.bits());
        }
        // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
        // and field/core access ends before allocation or JS.
        match unsafe { p::socket_ptr(socket) } {
            Ok(payload) => payload,
            Err(_) => return f64::from_bits(JsValue::FALSE.bits()),
        }
    } else {
        payload
    };
    // SAFETY: The preceding successful projection proves this payload is live; this access ends
    // before allocation or JS, and TLS results require a fresh generation check.
    let below = unsafe {
        let fields = &mut (*payload).ext;
        let below = fields.queued < HIGH_WATER_MARK;
        fields.need_drain |= !below;
        below
    };
    f64::from_bits(JsValue::from_bool(below).bits())
}

pub(crate) fn cork(owner: f64, uncork: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let flush = unsafe {
        p::socket_ptr(socket).ok().is_some_and(|payload| {
            let fields = &mut (*payload).ext;
            if uncork {
                fields.cork_depth = fields.cork_depth.saturating_sub(1);
            } else {
                fields.cork_depth = fields.cork_depth.saturating_add(1);
            }
            uncork && fields.cork_depth == 0
        })
    };
    if flush {
        flush_cork(owner.get());
    }
    owner.get()
}

fn flush_cork(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let Some((bytes, user, unopened, generation)) = (unsafe {
        p::socket_ptr(socket).ok().and_then(|payload| {
            let fields = &mut (*payload).ext;
            if fields.cork_bytes.is_empty() && fields.cork_users.is_empty() {
                return None;
            }
            let bytes = std::mem::take(&mut fields.cork_bytes);
            let users = std::mem::take(&mut fields.cork_users);
            let user = users.first().copied().unwrap_or(0);
            if users.len() > 1 {
                fields.coalesced_users.push_back((user, users));
            }
            fields.queued = fields.queued.saturating_sub(bytes.len());
            let unopened = !fields.opened && !fields.connecting;
            let generation = if fields.tls.is_some() {
                tl::link_snapshot_handle(&mut (*payload).core, socket)
            } else {
                None
            };
            Some((bytes, user, unopened, generation))
        })
    }) else {
        return;
    };
    if unopened {
        unopened_write_failure(owner.get(), p::undefined());
        return;
    }
    let result = super::payload_tls::write(owner.get(), &bytes, user);
    if generation
        .as_ref()
        .is_some_and(|expected| !super::payload_io::matches(socket, expected))
    {
        return;
    }
    match result {
        // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
        // and field/core access ends before allocation or JS.
        Ok(queued) => unsafe {
            if let Ok(payload) = p::socket_ptr(socket) {
                (*payload).ext.queued = queued;
            }
        },
        Err(failure) => {
            let error = error(&failure.code, &failure.message());
            destroy(owner.get(), error);
        }
    }
}

pub(crate) fn end(owner: f64, chunk: f64, encoding: f64, callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let chunk = scope.root_nanbox(chunk);
    let encoding = scope.root_nanbox(encoding);
    let callback = scope.root_nanbox(callback);
    // Normalize end's overload before write can interpret an encoding as its own callback.
    let (chunk_value, encoding_value, callback_value) = if is_callback(chunk.get()) {
        (p::undefined(), p::undefined(), chunk.get())
    } else if is_callback(encoding.get()) {
        (chunk.get(), p::undefined(), encoding.get())
    } else {
        (chunk.get(), encoding.get(), callback.get())
    };
    let chunk = scope.root_nanbox(chunk_value);
    let encoding = scope.root_nanbox(encoding_value);
    let callback = scope.root_nanbox(callback_value);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the family
    // without dereferencing a disposed payload.
    if unsafe { np::link_lifecycle(socket, &SOCKET) } == Ok(np::Lifecycle::Closed) {
        if is_callback(callback.get()) {
            let error = error(
                "ERR_STREAM_DESTROYED",
                "Cannot call end after a stream was destroyed",
            );
            events::queue_call(owner.get(), callback.get(), &[error]);
        }
        return owner.get();
    }
    let entry_generation = super::payload_io::snapshot(socket);
    if !JsValue::from_bits(chunk.get().to_bits()).is_undefined()
        && !JsValue::from_bits(chunk.get().to_bits()).is_null()
    {
        write(owner.get(), chunk.get(), encoding.get(), p::undefined());
        if entry_generation
            .as_ref()
            .is_some_and(|expected| !super::payload_io::matches(socket, expected))
        {
            return owner.get();
        }
    }
    // write() may have disposed the resource. Re-project it before continuing.
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    if unsafe { p::socket_ptr(socket) }.is_err() {
        return owner.get();
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let finished = unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return owner.get();
        };
        (*payload).ext.shutdown_done
    };
    if finished {
        if is_callback(callback.get()) {
            events::queue_call(owner.get(), callback.get(), &[]);
        }
        return owner.get();
    }
    let user = register_callback(owner.get(), callback.get(), CallbackKind::End);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let already_ended = unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return owner.get();
        };
        let fields = &mut (*payload).ext;
        let ended = fields.write_ended;
        if ended {
            if user != 0 {
                fields.extra_end_users.push(user);
            }
        } else {
            fields.write_ended = true;
            fields.cork_depth = 0;
        }
        ended
    };
    if already_ended {
        return owner.get();
    }
    let snapshot = super::payload_io::snapshot(socket);
    let state = scope.root_nanbox(state(owner.get()));
    let tcp = scope.root_nanbox(p::record_get(state.get(), provider::TCP));
    let shutdown = scope.root_nanbox(provider::publish(
        state.get(),
        provider::SHUTDOWN,
        b"SHUTDOWNWRAP",
        provider::id(tcp.get()),
    ));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return owner.get();
        };
        (*payload).ext.shutdown_async_id = provider::id(shutdown.get());
    }
    provider::notify(shutdown.get());
    if snapshot
        .as_ref()
        .is_some_and(|snapshot| !super::payload_io::matches(socket, snapshot))
    {
        return owner.get();
    }
    flush_cork(owner.get());
    if snapshot
        .as_ref()
        .is_some_and(|snapshot| !super::payload_io::matches(socket, snapshot))
    {
        return owner.get();
    }
    let result = super::payload_tls::shutdown(owner.get(), user);
    match result {
        // A pipe, FIFO or tty has no separate write direction to shut down.
        // libuv queues the shutdown behind the writes and reports ENOTSOCK, and
        // Node's afterShutdown ignores the status: end() completes once the
        // writes ahead of it are done, with no error.
        Err(failure) if failure.code == "ENOTSUP" && failure.syscall == "shutdown" => {
            drain_end(owner.get(), user);
        }
        Err(failure) => {
            let error = error(&failure.code, &failure.message());
            destroy(owner.get(), error);
        }
        Ok(()) => {}
    }
    owner.get()
}

/// Complete `end()` on a transport without a write-side shutdown once every
/// queued write is acknowledged: now (on the next tick) when none is
/// outstanding, else from the acknowledgement of the last one
/// ([`super::payload_io::wrote`]).
fn drain_end(owner: f64, user: u64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field access ends before allocation or JS.
    let drained = unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return;
        };
        let fields = &mut (*payload).ext;
        fields.drain_end = Some(user);
        fields.queued == 0
    };
    if !drained {
        return;
    }
    // SAFETY: Projection and handle extraction do not allocate or call JS.
    let Some(parts) = (unsafe {
        p::socket_core(socket)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, socket))
    }) else {
        return;
    };
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(drain_end_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        5,
    ) as i64);
    // SAFETY: The rooted closure was allocated with these capture slots; every JS capture is rooted
    // until the scheduled job owns its traced edge.
    unsafe {
        let closure = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(closure, 0, owner.get());
        for (index, part) in parts.into_iter().enumerate() {
            perry_ffi::set_closure_capture_f64(closure, index as u32 + 1, part as f64);
        }
        js_queue_next_tick(job.get());
    }
}

unsafe extern "C" fn drain_end_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let socket = link(owner.get());
        let _account = p::AccountSocket(socket);
        let parts = std::array::from_fn(|index| {
            perry_ffi::closure_capture_f64(closure, index as u32 + 1) as u32
        });
        let current = p::socket_core(socket)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, socket));
        if current == Some(parts) {
            if let Some(user) = take_drained_end(socket) {
                super::payload_io::shutdown(owner.get(), user);
            }
        }
        p::undefined()
    }
}

/// The pending drained `end()` user once no write is outstanding.
pub(crate) fn take_drained_end(socket: OwnerLink) -> Option<u64> {
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field access ends before allocation or JS.
    unsafe {
        let fields = &mut (*p::socket_ptr(socket).ok()?).ext;
        if fields.queued == 0 {
            fields.drain_end.take()
        } else {
            None
        }
    }
}

pub(crate) fn read(owner: f64, size: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let chunk = unsafe {
        p::socket_ptr(socket).ok().and_then(|payload| {
            let fields = &mut (*payload).ext;
            let buffer = &mut fields.read_buffer;
            if buffer.is_empty() {
                return None;
            }
            let size = JsValue::from_bits(size.to_bits());
            let count = if size.is_number() {
                (size.to_number().max(0.0) as usize).min(buffer.len())
            } else {
                buffer.len()
            };
            if count == 0 {
                return None;
            }
            let mut bytes = buffer.drain(..count).collect::<Vec<u8>>();
            let Some(tag) = fields.encoding else {
                return Some((bytes, None));
            };
            // A size that stops inside a character reads on to the end of it:
            // `null` means an empty buffer.
            let mut text = Vec::new();
            loop {
                let end = fields.read_ended && buffer.is_empty();
                let undecoded = &mut fields.undecoded;
                text.extend_from_slice(&perry_ffi::take_decodable(undecoded, &bytes, tag, end));
                if undecoded.is_empty() {
                    break;
                }
                let Some(next) = buffer.pop_front() else {
                    break;
                };
                bytes = vec![next];
            }
            (!text.is_empty()).then_some((text, Some(tag)))
        })
    };
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field access ends before allocation or JS.
    let restart =
        unsafe { p::socket_ptr(socket).is_ok_and(|payload| read_again(&mut (*payload).ext)) };
    if restart {
        start_read(owner.get(), socket);
    }
    queue_read_end(owner.get());
    match chunk {
        Some((bytes, encoding)) => {
            let value = scope.root_nanbox(chunk_value(&bytes, encoding));
            events::emit(owner.get(), "data", &[value.get()]);
            value.get()
        }
        None => f64::from_bits(JsValue::NULL.bits()),
    }
}

/// An EOF delayed by buffered bytes still belongs to the original driver
/// handle. Captures are ordinary JS values; no native continuation registry.
unsafe extern "C" fn read_end_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let socket = link(owner.get());
        let _account = p::AccountSocket(socket);
        let parts = std::array::from_fn(|index| {
            perry_ffi::closure_capture_f64(closure, index as u32 + 1) as u32
        });
        let current = p::socket_core(socket)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, socket));
        if current == Some(parts) {
            super::payload_io::emit_eof(owner.get());
        }
        p::undefined()
    }
}

pub(crate) fn queue_read_end(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let ready = unsafe {
        p::socket_ptr(socket).ok().is_some_and(|payload| {
            let fields = &(*payload).ext;
            fields.read_ended && !fields.read_end_emitted && fields.read_buffer.is_empty()
        })
    };
    if !ready {
        return;
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let Some(parts) = (unsafe {
        p::socket_core(socket)
            .ok()
            .and_then(|core| tl::link_handle_parts(&mut *core, socket))
    }) else {
        return;
    };
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(read_end_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        5,
    ) as i64);
    // SAFETY: The rooted closure was allocated with these capture slots; every JS capture is rooted
    // until the scheduled job owns its traced edge.
    unsafe {
        let closure = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(closure, 0, owner.get());
        for (index, part) in parts.into_iter().enumerate() {
            perry_ffi::set_closure_capture_f64(closure, index as u32 + 1, part as f64);
        }
        js_queue_next_tick(job.get());
    }
}

pub(crate) fn set_ref(owner: f64, referenced: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(core) = p::socket_core(socket) {
            tl::link_set_ref(&mut *core, socket, referenced);
        }
    }
    let state = scope.root_nanbox(state(owner.get()));
    p::record_set(
        state.get(),
        "refed",
        f64::from_bits(JsValue::from_bool(referenced).bits()),
    );
    owner.get()
}

pub(crate) fn get(owner: f64, key: &str) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    let state = scope.root_nanbox(state(owner.get()));
    if key == "destroyed" {
        return p::record_get(state.get(), key);
    }
    if key == "writableHighWaterMark" || key == "readableHighWaterMark" {
        return HIGH_WATER_MARK as f64;
    }
    if key == "_readableState" || key == "_writableState" {
        let cached = scope.root_nanbox(p::record_get(state.get(), key));
        if JsValue::from_bits(cached.get().to_bits()).is_pointer() {
            return cached.get();
        }
        let object = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        p::record_set(state.get(), key, object.get());
        return object.get();
    }
    enum Scalar {
        Value(f64),
        Text(String),
        Cached,
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let value = unsafe {
        match p::socket_ptr(socket) {
            Ok(payload) => {
                let fields = &(*payload).ext;
                let bool_value =
                    |value| Scalar::Value(f64::from_bits(JsValue::from_bool(value).bits()));
                match key {
                    "connecting" => bool_value(fields.connecting),
                    "pending" => bool_value(!fields.opened),
                    "writable" => bool_value(!fields.write_ended),
                    // Readable.readable: true until `end` is emitted, so an EOF still
                    // behind buffered bytes leaves the socket readable.
                    "readable" => bool_value(!fields.read_end_emitted),
                    "writableEnded" => bool_value(fields.write_ended),
                    "readableEnded" => bool_value(fields.read_end_emitted),
                    "writableFinished" => bool_value(fields.shutdown_done),
                    "closed" | "writableObjectMode" | "readableObjectMode" => bool_value(false),
                    "readableLength" => Scalar::Value(fields.read_buffer.len() as f64),
                    "isPaused" => bool_value(fields.paused),
                    "readableFlowing" => match fields.flowing {
                        Some(value) => bool_value(value),
                        None => Scalar::Value(f64::from_bits(JsValue::NULL.bits())),
                    },
                    "writableNeedDrain" => bool_value(fields.need_drain),
                    "bytesRead" => Scalar::Value(fields.bytes_read as f64),
                    "bytesWritten" => Scalar::Value(
                        fields.bytes_written.saturating_add(fields.queued as u64) as f64,
                    ),
                    "bufferSize" if !fields.opened && !fields.connecting => {
                        Scalar::Value(p::undefined())
                    }
                    "writableLength" | "bufferSize" => Scalar::Value(fields.queued as f64),
                    "writableCorked" => Scalar::Value(fields.cork_depth as f64),
                    "timeout" => Scalar::Value(if fields.timeout_ms == 0 {
                        p::undefined()
                    } else {
                        fields.timeout_ms as f64
                    }),
                    "typeOfService" => Scalar::Value(fields.type_of_service as f64),
                    "readyState" => Scalar::Text(
                        if fields.connecting {
                            "opening"
                        } else if fields.read_ended {
                            if fields.write_ended {
                                "closed"
                            } else {
                                "writeOnly"
                            }
                        } else if fields.write_ended {
                            "readOnly"
                        } else {
                            "open"
                        }
                        .into(),
                    ),
                    "readableEncoding" => match &fields.encoding {
                        Some(encoding) => Scalar::Text(ENCODING_NAMES[*encoding as usize].into()),
                        None => Scalar::Value(f64::from_bits(JsValue::NULL.bits())),
                    },
                    "localAddress" | "remoteAddress" => match if key == "localAddress" {
                        fields.local
                    } else {
                        fields.peer
                    } {
                        Some(address) => Scalar::Text(address.ip().to_string()),
                        None => Scalar::Value(p::undefined()),
                    },
                    "localPort" | "remotePort" => Scalar::Value(
                        (if key == "localPort" {
                            fields.local
                        } else {
                            fields.peer
                        })
                        .map_or(p::undefined(), |address| address.port() as f64),
                    ),
                    "localFamily" | "remoteFamily" => match if key == "localFamily" {
                        fields.local
                    } else {
                        fields.peer
                    } {
                        Some(address) => {
                            Scalar::Text(if address.is_ipv4() { "IPv4" } else { "IPv6" }.into())
                        }
                        None => Scalar::Value(p::undefined()),
                    },
                    _ => Scalar::Cached,
                }
            }
            Err(_) => match key {
                "connecting" | "writable" | "readable" | "writableNeedDrain" => {
                    Scalar::Value(f64::from_bits(JsValue::FALSE.bits()))
                }
                "pending" | "closed" => Scalar::Value(f64::from_bits(JsValue::TRUE.bits())),
                "writableObjectMode" | "readableObjectMode" => {
                    Scalar::Value(f64::from_bits(JsValue::FALSE.bits()))
                }
                "writableLength" | "writableCorked" | "readableLength" => Scalar::Value(0.0),
                "readyState" => Scalar::Text("closed".into()),
                "bufferSize" => Scalar::Value(p::undefined()),
                _ => Scalar::Cached,
            },
        }
    };
    match value {
        Scalar::Value(value) => value,
        Scalar::Text(text) => events::string(&text),
        Scalar::Cached => {
            let key = match key {
                "remoteAddress" => "peerAddress",
                "remotePort" => "peerPort",
                "remoteFamily" => "peerFamily",
                key => key,
            };
            p::record_get(state.get(), key)
        }
    }
}

unsafe extern "C" {
    fn js_net_validate_socket_timeout(value: f64);
    fn js_net_validate_tos(value: f64) -> i32;
}

pub(crate) fn set_timeout(owner: f64, ms: f64, callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The validator consumes scalar arguments on this agent; no payload borrow is held when
    // it throws.
    unsafe {
        js_net_validate_socket_timeout(ms);
    }
    once(owner.get(), "timeout", callback.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(socket) {
            (*payload).ext.timeout_ms = ms.max(0.0) as u64;
            let core = std::ptr::addr_of_mut!((*payload).core);
            if ms > 0.0 {
                let _ = tl::link_deadline_arm(&mut *core, socket, ms as u64);
            } else {
                let _ = tl::link_deadline_cancel(&mut *core, socket);
            }
        }
    }
    owner.get()
}

pub(crate) fn refresh_timeout(socket: OwnerLink) {
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return;
        };
        refresh_timeout_proven(&mut *payload, socket);
    }
}

/// Call only inside a callback-free projected window.
pub(crate) fn refresh_timeout_proven(payload: &mut p::SocketPayload, socket: OwnerLink) {
    let timeout = payload.ext.timeout_ms;
    if timeout != 0 {
        let _ = tl::link_deadline_arm(&mut payload.core, socket, timeout);
    }
}

pub(crate) fn set_tos(owner: f64, value: f64) -> f64 {
    let socket = link(owner);
    // SAFETY: The validator consumes scalar arguments on this agent; no payload borrow is held when
    // it throws.
    let value = unsafe { js_net_validate_tos(value) } as u8;
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(socket) {
            (*payload).ext.type_of_service = value;
        }
    }
    owner
}

/// `readableEncoding` by Buffer encoding tag.
const ENCODING_NAMES: [&str; 7] = [
    "utf8",
    "hex",
    "base64",
    "base64url",
    "latin1",
    "ascii",
    "utf16le",
];

pub(crate) fn set_encoding(owner: f64, encoding: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The argument is a live JS value on this agent; validation finishes before any payload
    // projection.
    let encoding = unsafe { crate::jsvalue::encoding_tag_or_throw(encoding) };
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(socket) {
            (*payload).ext.encoding = Some(encoding);
            (*payload).ext.undecoded.clear();
        }
    }
    owner.get()
}

pub(crate) fn address(owner: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let address = unsafe {
        p::socket_ptr(socket)
            .ok()
            .and_then(|payload| (*payload).ext.local)
    };
    let Some(address) = address else {
        return f64::from_bits(perry_ffi::alloc_object().bits());
    };
    let object = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    p::own_set(
        object.get(),
        "address",
        events::string(&address.ip().to_string()),
    );
    p::own_set(
        object.get(),
        "family",
        events::string(if address.is_ipv4() { "IPv4" } else { "IPv6" }),
    );
    p::own_set(object.get(), "port", address.port() as f64);
    let _ = owner;
    object.get()
}

pub(crate) fn set_paused(owner: f64, paused: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let changed = unsafe {
        p::socket_ptr(socket).is_ok_and(|payload| {
            let fields = &mut (*payload).ext;
            let changed = fields.flowing != Some(!paused);
            fields.paused = paused;
            fields.flowing = Some(!paused);
            changed
        })
    };
    if changed {
        if paused {
            events::emit(owner.get(), "pause", &[]);
        } else {
            schedule_resume(owner.get());
            flow(owner.get());
        }
    }
    owner.get()
}

unsafe extern "C" fn resume_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    // SAFETY: schedule_resume captures a traced socket. Release the borrow
    // before JS, which may pause, resume or destroy it again.
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let resource = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        if provider::resource(owner.get()).to_bits() == resource.get().to_bits()
            && let Ok(payload) = p::socket_ptr(link(owner.get()))
        {
            (*payload).ext.resume_scheduled = false;
        }
        events::emit_in(resource.get(), owner.get(), "resume", &[]);
        if provider::resource(owner.get()).to_bits() == resource.get().to_bits() {
            flow(owner.get());
        }
    }
    p::undefined()
}

fn schedule_resume(owner: f64) {
    // SAFETY: No allocation or JS while borrowing the live transport.
    unsafe {
        let Ok(payload) = p::socket_ptr(link(owner)) else {
            return;
        };
        if std::mem::replace(&mut (*payload).ext.resume_scheduled, true) {
            return;
        }
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let resource = scope.root_nanbox(provider::resource(owner.get()));
    let job = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(resume_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    // SAFETY: these are the two capture slots allocated above.
    unsafe {
        perry_ffi::set_closure_capture_f64(job, 0, owner.get());
        perry_ffi::set_closure_capture_f64(job, 1, resource.get());
        js_queue_next_tick(job as i64);
    }
}

/// Listener registration and resume use the same path. Read buffers belong
/// to this payload until listeners consume them; no pending-data registry.
pub(crate) fn flow(owner: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    let listeners = events::listener_count(owner.get(), "data");
    let readable = listeners != 0 && events::listener_count(owner.get(), "readable") != 0;
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let action = unsafe {
        p::socket_ptr(socket).ok().map(|payload| {
            let fields = &mut (*payload).ext;
            let consume = !fields.paused && !fields.raw_consumer && !readable;
            let resume = consume && listeners != 0 && fields.flowing != Some(true);
            if resume {
                fields.flowing = Some(true);
            }
            let drain = consume
                && fields.flowing == Some(true)
                && !resume
                && !fields.resume_scheduled
                && !fields.read_buffer.is_empty();
            // Pausing keeps a read already started; only an unpaused socket starts one.
            let start = fields.opened
                && !fields.read_started
                && !fields.read_ended
                && (!fields.paused || fields.raw_consumer);
            if start {
                fields.read_started = true;
            }
            let restart = fields.read_stopped && consume && fields.flowing == Some(true);
            if restart {
                fields.read_stopped = false;
            }
            (start || restart || read_again(fields), drain, resume)
        })
    };
    let Some((start, drain, resume)) = action else {
        return;
    };
    if resume {
        schedule_resume(owner.get());
    }
    if start && !start_read(owner.get(), socket) {
        return;
    }
    if drain {
        read(owner.get(), p::undefined());
    } else {
        queue_read_end(owner.get());
    }
}

/// Node's `_read`: a read the high-water mark stopped restarts once the
/// buffer drains below it.
fn read_again(fields: &mut SocketFields) -> bool {
    let again =
        fields.read_stopped && !fields.read_ended && fields.read_buffer.len() < HIGH_WATER_MARK;
    if again {
        fields.read_stopped = false;
    }
    again
}

unsafe extern "C" fn readable_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let socket = link(owner.get());
        let _account = p::AccountSocket(socket);
        // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
        // field access ends before allocation or JS.
        let action = p::socket_ptr(socket).ok().map(|payload| {
            let fields = &mut (*payload).ext;
            let start = fields.opened && !fields.read_started && !fields.read_ended;
            if start {
                fields.read_started = true;
            }
            (start || read_again(fields), !fields.read_buffer.is_empty())
        });
        let Some((start, buffered)) = action else {
            return p::undefined();
        };
        if start && !start_read(owner.get(), socket) {
            return p::undefined();
        }
        if buffered {
            events::emit(owner.get(), "readable", &[]);
        }
        p::undefined()
    }
}

/// Node's `on('readable')`: on the next tick the socket reads (`read(0)`)
/// and, with bytes already buffered, emits `'readable'` for them.
pub(crate) fn readable_listener(owner: f64) {
    // Readable listeners put the socket in pull mode even with a data
    // listener. Explicit read() will deliver the data event.
    // SAFETY: this live projection ends before the tick allocation.
    if let Ok(payload) = unsafe { p::socket_ptr(link(owner)) } {
        unsafe { (*payload).ext.flowing = Some(false) };
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(readable_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    ) as i64);
    // SAFETY: The rooted closure was allocated with this capture slot; the owner is rooted until the
    // scheduled job owns its traced edge.
    unsafe {
        perry_ffi::set_closure_capture_f64(job.get() as *mut RawClosureHeader, 0, owner.get());
        js_queue_next_tick(job.get());
    }
}

/// Returns false when the failure destroyed the socket.
fn start_read(owner: f64, socket: OwnerLink) -> bool {
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
    // and field/core access ends before allocation or JS.
    let result = unsafe {
        p::socket_core(socket)
            .ok()
            .map(|core| tl::link_read_start(&mut *core, socket))
    };
    let Some(Err(failure)) = result else {
        return true;
    };
    let failure = error(&failure.code, &failure.message());
    destroy(owner, failure);
    false
}
