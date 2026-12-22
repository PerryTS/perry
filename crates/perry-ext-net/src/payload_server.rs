//! Listener methods and accepted child ownership on ordinary JS objects.

use super::payload_transport::{self as p, ServerFields, SERVER};
use super::{
    payload_closed as closed, payload_events as events, payload_provider as provider,
    payload_socket as socket,
};
use perry_ffi::native_payload::{self as np, OwnerLink, PayloadMiss};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{ArrayHeader, JsThis, JsValue, RawClosureHeader, TransientRootScope};

unsafe extern "C" {
    #[cfg(unix)]
    fn perry_cluster_is_worker() -> i32;
    #[cfg(unix)]
    fn perry_cluster_worker_listening(host: *const u8, len: u32, port: i32, family: i32);
    fn js_net_validate_listen_port(port: f64);
    fn js_reflect_get(target: f64, key: f64, receiver: f64) -> f64;
    fn js_value_typeof_tag(value: f64) -> u32;
    fn js_is_truthy(value: f64) -> i32;
    fn js_number_from_value(value: f64) -> f64;
    fn js_node_stream_method_once(owner: i64, event: f64, callback: f64) -> f64;
}

pub(crate) fn link(owner: f64) -> OwnerLink {
    p::server_link(owner).unwrap_or_else(super::payload_prototype::throw_miss)
}
pub(crate) fn state(owner: f64) -> f64 {
    // SAFETY: The owner/link is family-checked on this agent; state comes from its traced cell and
    // is rooted before any later allocation.
    unsafe { p::server_state(link(owner), true) }
}

pub(crate) fn new_server(route: u8, options: f64, callback: f64) -> f64 {
    initialize_server(route, options, callback, None)
}
pub(crate) fn initialize_server(
    route: u8,
    options: f64,
    callback: f64,
    receiver: Option<f64>,
) -> f64 {
    let scope = TransientRootScope::enter();
    let receiver = receiver.map(|value| scope.root_nanbox(value));
    let options = scope.root_nanbox(options);
    let callback = scope.root_nanbox(if socket::is_callback(options.get()) {
        options.get()
    } else {
        callback
    });
    let fields = ServerFields {
        // SAFETY: The argument is a live JS value on this agent; conversions finish before any
        // payload projection, and allocating paths retain their rooted operands.
        allow_half_open: unsafe { crate::get_object_bool_field(options.get(), "allowHalfOpen") }
            .unwrap_or(false),
        // SAFETY: The argument is a live JS value on this agent; conversions finish before any
        // payload projection, and allocating paths retain their rooted operands.
        pause_on_connect: unsafe { crate::get_object_bool_field(options.get(), "pauseOnConnect") }
            .unwrap_or(false),
        ..ServerFields::default()
    };
    let options = (fields.allow_half_open, fields.pause_on_connect);
    let owner = scope.root_nanbox(match receiver {
        Some(receiver) => {
            if !p::attach_server(receiver.get(), route, fields) {
                super::payload_prototype::throw_miss::<()>(PayloadMiss::Foreign);
            }
            receiver.get()
        }
        None => p::alloc_server(route, fields),
    });
    let state = scope.root_nanbox(state(owner.get()));
    p::own_set(owner.get(), "_connections", 0.0);
    p::own_set(
        owner.get(),
        "_usingWorkers",
        f64::from_bits(JsValue::from_bool(false).bits()),
    );
    let workers = unsafe { perry_ffi::js_array_alloc(0) };
    p::own_set(owner.get(), "_workers", p::boxed_addr(workers as i64));
    p::record_set(state.get(), "refed", f64::from_bits(JsValue::TRUE.bits()));
    p::record_set(
        state.get(),
        "allowHalfOpen",
        f64::from_bits(JsValue::from_bool(options.0).bits()),
    );
    p::record_set(
        state.get(),
        "pauseOnConnect",
        f64::from_bits(JsValue::from_bool(options.1).bits()),
    );
    if socket::is_callback(callback.get()) {
        unsafe extern "C" {
            fn js_node_stream_method_on(owner: i64, event: f64, callback: f64) -> f64;
        }
        // SAFETY: The receiver and callback are rooted; listener registration owns their traced
        // edges and runs without a native payload borrow.
        unsafe {
            js_node_stream_method_on(
                p::raw_owner(owner.get()),
                events::string("connection"),
                callback.get(),
            );
        }
    }
    owner.get()
}

fn call_method<const N: usize>(receiver: f64, name: &str, args: &[f64; N]) -> f64 {
    let scope = TransientRootScope::enter();
    let receiver = scope.root_nanbox(receiver);
    let args = args.map(|v| scope.root_nanbox(v));
    let key = events::string(name);
    // SAFETY: the receiver and arguments survive both the property read and call.
    unsafe {
        let method = js_reflect_get(receiver.get(), key, receiver.get());
        let args = args.map(|v| v.get());
        perry_ffi::call_value(method, JsThis::from_f64(receiver.get()), &args)
    }
}

unsafe extern "C" fn worker_exit(closure: *const RawClosureHeader, _: JsThis, list: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let list = scope.root_nanbox(list);
    let owner = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    let workers = scope.root_nanbox(p::own_get(owner, "_workers"));
    let index = call_method(workers.get(), "indexOf", &[list.get()]);
    call_method(workers.get(), "splice", &[index, 1.0]);
    p::undefined()
}

pub(crate) fn setup_worker(owner: f64, list: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let list = scope.root_nanbox(list);
    p::own_set(
        owner.get(),
        "_usingWorkers",
        f64::from_bits(JsValue::TRUE.bits()),
    );
    let workers = p::own_get(owner.get(), "_workers");
    call_method(workers, "push", &[list.get()]);
    let event = scope.root_nanbox(events::string("exit"));
    let callback = perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(worker_exit, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    );
    // SAFETY: the new closure owns one traced capture for the server.
    unsafe { perry_ffi::set_closure_capture_f64(callback, 0, owner.get()) };
    call_method(
        list.get(),
        "once",
        &[event.get(), p::boxed_addr(callback as i64)],
    );
}

fn once(owner: f64, event: &str, callback: f64) {
    if !socket::is_callback(callback) {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    // SAFETY: The receiver and callback are rooted; listener registration owns their traced edges
    // and runs without a native payload borrow.
    unsafe {
        js_node_stream_method_once(
            p::raw_owner(owner.get()),
            events::string(event),
            callback.get(),
        );
    }
}

pub(crate) fn listen(owner: f64, args: &[f64]) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let at = |i| scope.root_nanbox(args.get(i).copied().unwrap_or_else(p::undefined));
    let first = at(0);
    let second = at(1);
    let third = at(2);
    let callback = scope.root_nanbox(args.last().copied().unwrap_or_else(p::undefined));
    let server = link(owner.get());
    // Node rejects an active listener before registering the new callback.
    // SAFETY: the rooted owner retains the link. The borrow ends before any JS call.
    if unsafe { p::server_ptr(server).is_ok_and(|payload| (*payload).ext.listening) } {
        perry_ffi::throw_with_code(
            "Listen method has been called more than once without closing.",
            "ERR_SERVER_ALREADY_LISTEN",
            perry_ffi::ErrorKind::Error,
        );
    }
    // normalizeArgs selects the last argument when typeof is "function",
    // including callable proxies. Registration can re-enter or throw before
    // backlog coercion or port validation.
    if unsafe { js_value_typeof_tag(callback.get()) } == 5 {
        let event = events::string("listening");
        call_method(owner.get(), "once", &[event, callback.get()]);
    }
    // Node accepts backlog after a path, port or host. Its first nonzero
    // numeric candidate wins, including a numeric string.
    let backlog_arg = || unsafe {
        let n = js_number_from_value(second.get());
        if n > 0.0 {
            n
        } else if args.len() < 3 {
            0.0
        } else {
            let n = js_number_from_value(third.get());
            if n >= 0.0 {
                n
            } else {
                f64::from_bits(JsValue::FALSE.bits())
            }
        }
    };
    let (path, requested_host, port, backlog, exclusive, flags) = unsafe {
        let value = JsValue::from_bits(first.get().to_bits());
        let path = crate::jsvalue_to_owned_string(first.get())
            .filter(|_| !(js_number_from_value(first.get()) >= 0.0));
        if let Some(path) = path {
            (Some(path), None, -1.0, backlog_arg(), false, 0)
        } else if value.is_pointer() && !socket::is_callback(first.get()) {
            let path = crate::get_object_string_field(first.get(), "path");
            let host = crate::get_object_string_field(first.get(), "host");
            let port = crate::get_object_number_field(first.get(), "port").unwrap_or(0.0);
            let backlog = crate::get_object_number_field(first.get(), "backlog")
                .filter(|n| *n != 0.0)
                .unwrap_or_else(backlog_arg);
            let exclusive = crate::get_object_value_field(first.get(), "exclusive")
                .is_some_and(|v| js_is_truthy(v) != 0);
            let flag = |name| {
                crate::get_object_value_field(first.get(), name)
                    .is_some_and(|v| v.to_bits() == JsValue::TRUE.bits())
            };
            let ipv6_only = flag("ipv6Only");
            let reuse = flag("reusePort");
            let flags = i32::from(ipv6_only) | (i32::from(reuse) << 1);
            (path, host, port, backlog, exclusive || reuse, flags)
        } else {
            let host = crate::jsvalue_to_owned_string(second.get());
            let port = if args.is_empty() || socket::is_callback(first.get()) {
                0.0
            } else {
                js_number_from_value(first.get())
            };
            (None, host, port, backlog_arg(), false, 0)
        }
    };
    if path.is_none() {
        // SAFETY: The validator consumes scalar arguments on this agent; no payload borrow is held
        // when it throws.
        unsafe {
            js_net_validate_listen_port(port);
        }
    }
    #[cfg(unix)]
    if !exclusive && path.is_none() && unsafe { perry_cluster_is_worker() } != 0 {
        // The primary supplies a handle before the worker calls _listen2.
        let _account = p::AccountServer(server);
        reopen(owner.get(), server);
        let host = requested_host.as_deref().unwrap_or("");
        let result = unsafe {
            let core = p::server_core(server).unwrap_or_else(super::payload_prototype::throw_miss);
            tl::link_cluster_listen(
                &mut *core,
                server,
                host,
                port as u16,
                listen_backlog(backlog),
            )
        };
        match result {
            Ok(registration) => unsafe {
                let payload =
                    p::server_ptr(server).unwrap_or_else(super::payload_prototype::throw_miss);
                (*payload).ext.cluster = Some(registration);
            },
            Err(failure) => {
                listen_error(owner.get(), host, port as i32, failure);
                return owner.get();
            }
        }
    }
    #[cfg(not(unix))]
    let _ = exclusive;
    let (address, port, family, flags) = if let Some(path) = path {
        (events::string(&path), -1.0, -1.0, p::undefined())
    } else {
        let address = requested_host
            .as_deref()
            .map_or(f64::from_bits(JsValue::NULL.bits()), events::string);
        let family =
            if requested_host.is_some_and(|host| host.parse::<std::net::Ipv6Addr>().is_ok()) {
                6.0
            } else {
                4.0
            };
        (address, port, family, f64::from(flags))
    };
    call_method(
        owner.get(),
        "_listen2",
        &[address, port, family, backlog, p::undefined(), flags],
    );
    owner.get()
}

fn listen_backlog(value: f64) -> u32 {
    if value > 0.0 {
        value as u32
    } else {
        511
    }
}

fn reopen(owner: f64, server: OwnerLink) {
    let scope = TransientRootScope::enter();
    // SAFETY: This owner retains a stable cell on its agent; lifecycle lookup validates the family
    // without dereferencing a disposed payload.
    unsafe {
        if np::link_lifecycle(server, &SERVER) == Ok(np::Lifecycle::Closed) {
            let state = scope.root_nanbox(state(owner));
            let allow_half_open =
                JsValue::from_bits(p::record_get(state.get(), "allowHalfOpen").to_bits()).to_bool();
            let pause_on_connect =
                JsValue::from_bits(p::record_get(state.get(), "pauseOnConnect").to_bits())
                    .to_bool();
            p::reopen_server(
                server,
                super::payload_io::ROUTE,
                ServerFields {
                    allow_half_open,
                    pause_on_connect,
                    ..ServerFields::default()
                },
            )
            .unwrap_or_else(|_| super::payload_prototype::throw_miss::<()>(PayloadMiss::Closed));
        }
    }
}

fn listen_error(owner: f64, address: &str, port: i32, failure: tl::NetError) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let errno = if failure.errno != 0 {
        failure.errno
    } else {
        tl::errno_for_code(&failure.code)
    };
    let error =
        super::payload_io::listen_error_value(&failure.code, errno, "listen", address, port);
    events::queue_server(owner.get(), "error", Some(error));
    // A failed bind releases its handle but never starts a server close.
    // SAFETY: the rooted owner retains the link. No payload borrow is live.
    unsafe { np::close_link(link(owner.get()), &SERVER) };
}

/// _listen2 consumes the normalized endpoint. A wrapper can call the saved
/// method without re-registering callbacks or looking up the override again.
pub(crate) fn setup_listen_handle(owner: f64, address: f64, port: f64, backlog: f64, flags: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let server = link(owner.get());
    let _account = p::AccountServer(server);
    let address = unsafe { crate::jsvalue_to_owned_string(address) }.unwrap_or_else(|| "::".into());
    let backlog = listen_backlog(backlog);
    if port != -1.0 {
        // A direct call or a forwarding wrapper can supply its own port.
        unsafe { js_net_validate_listen_port(port) };
    }
    reopen(owner.get(), server);
    #[cfg(unix)]
    let shared = unsafe { p::server_ptr(server).is_ok_and(|p| (*p).ext.cluster.is_some()) };
    #[cfg(not(unix))]
    let shared = false;
    // The cluster registration already owns the worker's bound listener.
    let result = unsafe {
        let core = p::server_core(server).unwrap_or_else(super::payload_prototype::throw_miss);
        let result = if shared {
            Ok(())
        } else if port == -1.0 {
            tl::link_pipe_listen(&mut *core, server, &address, backlog)
        } else {
            tl::link_tcp_listen(
                &mut *core,
                server,
                &address,
                port as u16,
                backlog,
                flags as i32 & 2 != 0,
                true,
            )
        };
        result.and_then(|_| tl::link_accept_start(&mut *core, server))
    };
    if let Err(failure) = result {
        listen_error(owner.get(), &address, port as i32, failure);
        return;
    }
    #[cfg(unix)]
    if shared {
        let local = unsafe {
            p::server_core(server)
                .ok()
                .and_then(|core| tl::link_local_address(&mut *core, server))
        };
        if let Some(local) = local {
            unsafe {
                perry_cluster_worker_listening(
                    local.address.as_ptr(),
                    local.address.len() as u32,
                    i32::from(local.port),
                    local.family,
                );
            }
        }
    }
    finish_listen(owner.get(), (port == -1.0).then_some(address));
}

/// The HTTP listener uses the same Server acceptance and child ownership,
/// retaining this ordinary object on its logical HTTP server. Binding errors
/// return synchronously to its existing deferred error path.
pub(crate) fn listen_tcp(
    owner: f64,
    host: &str,
    port: u16,
    backlog: u32,
    reuse_port: bool,
    no_delay: bool,
    tls_config: Option<std::sync::Arc<rustls::ServerConfig>>,
) -> Result<tl::Endpoint, tl::NetError> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let server = link(owner.get());
    let _account = p::AccountServer(server);
    reopen(owner.get(), server);
    unsafe {
        (*p::server_ptr(server).unwrap_or_else(super::payload_prototype::throw_miss))
            .ext
            .tls_config = tls_config.map(|config| {
            std::sync::Arc::new(super::payload_tls::ServerTls(config))
                as std::sync::Arc<dyn super::payload_transport::TlsAcceptor>
        });
    }
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let endpoint = unsafe {
        let core = p::server_core(server).unwrap_or_else(super::payload_prototype::throw_miss);
        tl::link_tcp_listen(
            &mut *core, server, host, port, backlog, reuse_port, no_delay,
        )?;
        tl::link_accept_start(&mut *core, server)?;
        tl::link_local_address(&mut *core, server).ok_or_else(|| tl::NetError {
            code: "EBADF".into(),
            syscall: "getsockname".into(),
            errno: -9,
            no_loop: false,
        })?
    };
    finish_listen(owner.get(), None);
    Ok(endpoint)
}

fn finish_listen(owner: f64, path: Option<String>) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let server = link(owner.get());
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let parts = unsafe {
        let Ok(core) = p::server_core(server) else {
            return;
        };
        let endpoint = tl::link_local_address(&mut *core, server);
        let local = endpoint.and_then(|endpoint| {
            endpoint
                .address
                .parse()
                .ok()
                .map(|ip| std::net::SocketAddr::new(ip, endpoint.port))
        });
        let Ok(payload) = p::server_ptr(server) else {
            return;
        };
        let fields = &mut (*payload).ext;
        fields.local = local;
        fields.path = path;
        fields.listening = true;
        let Some(parts) = tl::link_handle_parts(&mut *core, server) else {
            return;
        };
        parts
    };
    let state = scope.root_nanbox(state(owner.get()));
    let group = scope.root_nanbox(closed::record(parts));
    p::record_set(group.get(), "server", owner.get());
    p::record_set(
        group.get(),
        "closing",
        f64::from_bits(JsValue::FALSE.bits()),
    );
    p::record_set(
        group.get(),
        "listenerClosed",
        f64::from_bits(JsValue::FALSE.bits()),
    );
    // SAFETY: This allocation runs on the owning agent; its array result is rooted or installed
    // into a rooted record before further allocation.
    let children = unsafe { perry_ffi::js_array_alloc(0) };
    p::record_set(group.get(), "children", p::boxed_addr(children as i64));
    p::record_set(state.get(), "activeGroup", group.get());
    let resource = scope.root_nanbox(provider::publish(
        state.get(),
        provider::SERVER,
        b"TCPSERVERWRAP",
        u64::MAX,
    ));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        let Ok(payload) = p::server_ptr(server) else {
            return;
        };
        (*payload).ext.async_id = provider::id(resource.get());
    }
    p::record_set(group.get(), provider::SERVER, resource.get());
    events::queue_server(owner.get(), "listening", None);
    provider::notify(resource.get());
}

pub(crate) fn close(owner: f64, callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let server = link(owner.get());
    let _account = p::AccountServer(server);
    let state = scope.root_nanbox(state(owner.get()));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let listening = unsafe {
        p::server_ptr(server)
            .ok()
            .is_some_and(|payload| (*payload).ext.listening)
    };
    if !listening {
        if socket::is_callback(callback.get()) {
            let error = scope.root_nanbox(socket::error(
                "ERR_SERVER_NOT_RUNNING",
                "Server is not running.",
            ));
            let wrapper = scope.root_addr(perry_ffi::alloc_closure(
                perry_ffi::js_function_info!(not_running_callback, 0; with_flags(perry_ffi::FN_BUILTIN)), 2,
            ) as i64);
            // SAFETY: The rooted closure was allocated with these capture slots; every JS capture
            // is rooted until the scheduled job owns its traced edge.
            unsafe {
                let wrapper = wrapper.get() as *mut RawClosureHeader;
                perry_ffi::set_closure_capture_f64(wrapper, 0, callback.get());
                perry_ffi::set_closure_capture_f64(wrapper, 1, error.get());
            }
            once(owner.get(), "close", p::boxed_addr(wrapper.get()));
        }
        // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle,
        // and field/core access ends before allocation or JS.
        if unsafe { p::server_ptr(server) }.is_ok() {
            // SAFETY: The rooted owner retains these family-checked links; memory-only release
            // follows the native borrow, and owed completions retain their own cell references.
            unsafe {
                np::close_link(server, &SERVER);
            }
        }
        if JsValue::from_bits(p::own_get(owner.get(), "_connections").to_bits()).to_number() == 0.0
        {
            events::queue_server(owner.get(), "close", None);
        }
        return owner.get();
    }
    once(owner.get(), "close", callback.get());
    let group = scope.root_nanbox(p::record_get(state.get(), "activeGroup"));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let (path, options) = unsafe {
        let Ok(payload) = p::server_ptr(server) else {
            return owner.get();
        };
        let fields = &(*payload).ext;
        (
            fields.path.clone(),
            (fields.allow_half_open, fields.pause_on_connect),
        )
    };
    // Unlink synchronously. A late old Closed must never unlink a new bind.
    #[cfg(unix)]
    if let Some(path) = path {
        let _ = std::fs::remove_file(path);
    }
    #[cfg(not(unix))]
    let _ = path;
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let owed = unsafe {
        let Ok(core) = p::server_core(server) else {
            return owner.get();
        };
        tl::link_close(&mut *core, server)
    };
    let owed = match owed {
        Ok(owed) => owed,
        Err(failure) => {
            let error = socket::error(&failure.code, &failure.message());
            events::queue_server(owner.get(), "error", Some(error));
            return owner.get();
        }
    };
    #[cfg(unix)]
    {
        // Release after the driver accepted close, outside every payload borrow.
        let token = unsafe {
            p::server_ptr(server)
                .ok()
                .and_then(|p| (*p).ext.cluster.take())
        };
        if let Some(token) = token {
            token.release();
        }
    }
    // SAFETY: The rooted owner retains these family-checked links; memory-only release follows the
    // native borrow, and owed completions retain their own cell references.
    unsafe {
        np::close_link(server, &SERVER);
    }
    p::record_set(
        state.get(),
        "allowHalfOpen",
        f64::from_bits(JsValue::from_bool(options.0).bits()),
    );
    p::record_set(
        state.get(),
        "pauseOnConnect",
        f64::from_bits(JsValue::from_bool(options.1).bits()),
    );
    if JsValue::from_bits(group.get().to_bits()).is_pointer() {
        p::record_set(group.get(), "closing", f64::from_bits(JsValue::TRUE.bits()));
        if owed {
            closed::append(state.get(), group.get());
        } else {
            p::record_set(
                group.get(),
                "listenerClosed",
                f64::from_bits(JsValue::TRUE.bits()),
            );
            finish_group(group.get(), true);
        }
    } else if !owed {
        events::queue_server(owner.get(), "close", None);
    }
    owner.get()
}

unsafe extern "C" fn not_running_callback(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        // The enclosing emitter owns the trap. Nothing owned is live in this
        // forwarding frame when the user callback throws through it.
        let callback = perry_ffi::closure_capture_f64(closure, 0);
        let error = perry_ffi::closure_capture_f64(closure, 1);
        perry_ffi::call_value(callback, JsThis::UNDEFINED, &[error])
    }
}

/// `server.address()` as JSON (`null` when not listening), for callers that
/// hold the server as a raw address rather than a JS value.
pub(crate) fn address_json(owner: f64) -> String {
    let server = link(owner);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let address = unsafe {
        p::server_ptr(server).ok().and_then(|payload| {
            let fields = &(*payload).ext;
            fields
                .listening
                .then(|| (fields.path.clone(), fields.local))
        })
    };
    match address {
        Some((Some(path), _)) => {
            serde_json::to_string(&path).unwrap_or_else(|_| "null".to_string())
        }
        Some((None, Some(local))) => format!(
            "{{\"port\":{},\"address\":\"{}\",\"family\":\"{}\"}}",
            local.port(),
            local.ip(),
            if local.is_ipv4() { "IPv4" } else { "IPv6" }
        ),
        _ => "null".to_string(),
    }
}

pub(crate) fn address(owner: f64) -> f64 {
    let server = link(owner);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let address = unsafe {
        p::server_ptr(server).ok().and_then(|payload| {
            let fields = &(*payload).ext;
            fields
                .listening
                .then(|| (fields.path.clone(), fields.local))
        })
    };
    let Some((path, local)) = address else {
        return f64::from_bits(JsValue::NULL.bits());
    };
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    if let Some(path) = path {
        return events::string(&path);
    }
    let Some(local) = local else {
        return f64::from_bits(JsValue::NULL.bits());
    };
    let object = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    p::own_set(
        object.get(),
        "address",
        events::string(&local.ip().to_string()),
    );
    p::own_set(
        object.get(),
        "family",
        events::string(if local.is_ipv4() { "IPv4" } else { "IPv6" }),
    );
    p::own_set(object.get(), "port", local.port() as f64);
    let _ = owner;
    object.get()
}

pub(crate) fn get(owner: f64, key: &str) -> f64 {
    let server = link(owner);
    if key == "listening" {
        return f64::from_bits(
            // SAFETY: The retained link belongs to this agent; projection checks family/open
            // lifecycle, and field/core access ends before allocation or JS.
            JsValue::from_bool(unsafe {
                p::server_ptr(server)
                    .ok()
                    .is_some_and(|payload| (*payload).ext.listening)
            })
            .bits(),
        );
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state(owner.get()));
    if key == "_connections" || key == "maxConnections" || key == "dropMaxConnection" {
        p::own_get(owner.get(), key)
    } else {
        p::record_get(state.get(), key)
    }
}

pub(crate) fn get_connections(owner: f64, callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    let count = get(owner.get(), "_connections");
    if socket::is_callback(callback.get()) {
        events::queue_call(
            owner.get(),
            callback.get(),
            &[f64::from_bits(JsValue::NULL.bits()), count],
        );
    }
    p::undefined()
}

pub(crate) fn set_ref(owner: f64, referenced: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let server = link(owner.get());
    let _account = p::AccountServer(server);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    unsafe {
        if let Ok(core) = p::server_core(server) {
            tl::link_set_ref(&mut *core, server, referenced);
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

fn array_ptr(value: f64) -> *mut ArrayHeader {
    JsValue::from_bits(value.to_bits()).as_pointer()
}

fn finish_group(group: f64, synthetic: bool) {
    let scope = TransientRootScope::enter();
    let group = scope.root_nanbox(group);
    let children = scope.root_nanbox(p::record_get(group.get(), "children"));
    // SAFETY: This binding-created array is reached through a rooted record; reads/shift are
    // callback-free, with in-bounds queue entries and no retained element pointer.
    if unsafe { perry_ffi::js_array_length(array_ptr(children.get())) } != 0 {
        return;
    }
    if !JsValue::from_bits(p::record_get(group.get(), "closing").to_bits()).to_bool()
        || !JsValue::from_bits(p::record_get(group.get(), "listenerClosed").to_bits()).to_bool()
    {
        return;
    }
    // Consume the pending close before running user listeners. This is the
    // ordinary close callback's lifecycle, not a transport-generation latch.
    p::record_set(
        group.get(),
        "closing",
        f64::from_bits(JsValue::FALSE.bits()),
    );
    let owner = scope.root_nanbox(p::record_get(group.get(), "server"));
    let resource = scope.root_nanbox(p::record_get(group.get(), provider::SERVER));
    if synthetic {
        events::queue_server_in(resource.get(), owner.get(), "close", None, true);
    } else {
        let event = events::string("close");
        events::server_emit_in(resource.get(), owner.get(), &[event]);
        provider::retire(resource.get());
    }
}

fn finish_pending(owner: f64, synthetic: bool) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    if JsValue::from_bits(p::own_get(owner.get(), "_connections").to_bits()).to_number() != 0.0 {
        return;
    }
    let state = scope.root_nanbox(state(owner.get()));
    let array = scope.root_nanbox(p::record_get(state.get(), "closeCallbacks"));
    if !JsValue::from_bits(array.get().to_bits()).is_pointer() {
        return;
    }
    // SAFETY: This binding-created array is reached through a rooted record; reads/shift are
    // callback-free, with in-bounds queue entries and no retained element pointer.
    let count = unsafe { perry_ffi::js_array_length(array_ptr(array.get())) };
    let groups: Vec<_> = (0..count)
        .map(|index| {
            // SAFETY: This binding-created array is reached through a rooted record; reads/shift
            // are callback-free, with in-bounds queue entries and no retained element pointer.
            scope.root_nanbox(f64::from_bits(unsafe {
                perry_ffi::js_array_get(array_ptr(array.get()), index).bits()
            }))
        })
        .collect();
    for group in groups {
        if !JsValue::from_bits(p::record_get(group.get(), "listenerClosed").to_bits()).to_bool() {
            continue;
        }
        let group = scope.root_nanbox(closed::take(state.get(), closed::parts(group.get())));
        if JsValue::from_bits(group.get().to_bits()).is_pointer() {
            finish_group(group.get(), synthetic);
        }
    }
}

pub(crate) fn listener_closed(owner: f64, event: &tl::NetCompletion) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state(owner.get()));
    // SAFETY: The runtime keeps the completion and its spans valid until this sink returns; these
    // reads do not retain the borrowed metadata.
    let Some(parts) = (unsafe { event.closed_handle_parts() }) else {
        return;
    };
    let group = scope.root_nanbox(closed::take(state.get(), parts));
    if !JsValue::from_bits(group.get().to_bits()).is_pointer() {
        return;
    }
    p::record_set(
        group.get(),
        "listenerClosed",
        f64::from_bits(JsValue::TRUE.bits()),
    );
    closed::append(state.get(), group.get());
    finish_pending(owner.get(), false);
}

pub(crate) fn child_closed(child: f64, group: f64) {
    let scope = TransientRootScope::enter();
    let child = scope.root_nanbox(child);
    let group = scope.root_nanbox(group);
    if !JsValue::from_bits(group.get().to_bits()).is_pointer() {
        return;
    }
    let children = scope.root_nanbox(p::record_get(group.get(), "children"));
    // SAFETY: This binding-created array is reached through a rooted record; reads/shift are
    // callback-free, with in-bounds queue entries and no retained element pointer.
    let count = unsafe { perry_ffi::js_array_length(array_ptr(children.get())) };
    let values: Vec<_> = (0..count)
        .map(|index| {
            // SAFETY: This binding-created array is reached through a rooted record; reads/shift
            // are callback-free, with in-bounds queue entries and no retained element pointer.
            scope.root_nanbox(f64::from_bits(unsafe {
                perry_ffi::js_array_get(array_ptr(children.get()), index).bits()
            }))
        })
        .collect();
    let Some(index) = values
        .iter()
        .position(|value| value.get().to_bits() == child.get().to_bits())
    else {
        return;
    };
    let mut remaining =
        // SAFETY: This allocation runs on the owning agent; its array result is rooted or installed
        // into a rooted record before further allocation.
        scope.root_addr(unsafe { perry_ffi::js_array_alloc(count.saturating_sub(1)) } as i64);
    for (position, value) in values.iter().enumerate() {
        if position != index {
            // SAFETY: The binding-created arrays and each element are rooted; push reloads their
            // addresses and its result is rooted before another allocation.
            remaining = scope.root_addr(unsafe {
                perry_ffi::js_array_push(
                    remaining.get() as *mut ArrayHeader,
                    JsValue::from_bits(value.get().to_bits()),
                )
            } as i64);
        }
    }
    p::record_set(group.get(), "children", p::boxed_addr(remaining.get()));
    let server = scope.root_nanbox(p::record_get(group.get(), "server"));
    let count = JsValue::from_bits(p::own_get(server.get(), "_connections").to_bits()).to_number();
    p::own_set(server.get(), "_connections", (count - 1.0).max(0.0));
    finish_pending(server.get(), true);
}

pub(crate) fn accepted(owner: f64, completion: *const tl::NetCompletion) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let server = link(owner.get());
    let _account = p::AccountServer(server);
    let state = scope.root_nanbox(state(owner.get()));
    let group = scope.root_nanbox(p::record_get(state.get(), "activeGroup"));
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let Some((allow_half_open, pause_on_connect, tls_config, snapshot)) = (unsafe {
        p::server_ptr(server).ok().and_then(|payload| {
            let fields = &(*payload).ext;
            let core = std::ptr::addr_of_mut!((*payload).core);
            tl::link_snapshot_handle(&mut *core, server).map(|snapshot| {
                (
                    fields.allow_half_open,
                    fields.pause_on_connect,
                    fields.tls_config.clone(),
                    snapshot,
                )
            })
        })
    }) else {
        return;
    };
    let count = JsValue::from_bits(p::own_get(owner.get(), "_connections").to_bits()).to_number();
    let max = JsValue::from_bits(p::own_get(owner.get(), "maxConnections").to_bits());
    if max.is_number() && count >= max.to_number().max(0.0) {
        // SAFETY: this sink still owns the unclaimed accept completion.
        let endpoints = unsafe { tl::accepted_addresses(&*completion) };
        let event = scope.root_nanbox(events::string("drop"));
        let resource = scope.root_nanbox(provider::resource(owner.get()));
        if let Some((local, remote)) = endpoints {
            let data = scope.root_nanbox(f64::from_bits(
                perry_ffi::alloc_null_proto_object(&[]).bits(),
            ));
            for (endpoint, address, port, family) in [
                (local, "localAddress", "localPort", "localFamily"),
                (remote, "remoteAddress", "remotePort", "remoteFamily"),
            ] {
                let text = events::string(&endpoint.address);
                p::own_set(data.get(), address, text);
                p::own_set(data.get(), port, f64::from(endpoint.port));
                let version = events::string(if endpoint.family == 4 { "IPv4" } else { "IPv6" });
                p::own_set(data.get(), family, version);
            }
            events::server_emit_in(resource.get(), owner.get(), &[event.get(), data.get()]);
        } else {
            events::server_emit_in(resource.get(), owner.get(), &[event.get()]);
        }
        return; // The runtime closes the accepted install slot on return.
    }
    let resource = scope.root_nanbox(p::record_get(group.get(), provider::SERVER));
    let child = scope.root_nanbox(socket::new_socket_with_trigger(
        super::payload_io::ROUTE,
        p::undefined(),
        provider::id(resource.get()),
    ));
    let child_link = socket::link(child.get());
    let _child_account = p::AccountSocket(child_link);
    // SAFETY: The runtime keeps the completion and its spans valid until this sink returns; these
    // reads do not retain the borrowed metadata. Payload projection validates family/lifecycle, and
    // its borrow ends before event callbacks.
    unsafe {
        let Ok(core) = p::server_core(server) else {
            return;
        };
        if !tl::link_handle_matches(&mut *core, server, &snapshot) {
            return;
        }
        let Ok(child_core) = p::socket_core(child_link) else {
            return;
        };
        if tl::link_install_accepted(&mut *child_core, child_link, &*completion).is_err() {
            return;
        }
        let Ok(payload) = p::socket_ptr(child_link) else {
            return;
        };
        let fields = &mut (*payload).ext;
        fields.opened = true;
        fields.paused = pause_on_connect;
        fields.flowing = pause_on_connect.then_some(false);
    }
    socket::update_addresses(child_link);
    let child_state = scope.root_nanbox(socket::state(child.get()));
    p::own_set(
        child.get(),
        "allowHalfOpen",
        f64::from_bits(JsValue::from_bool(allow_half_open).bits()),
    );
    p::own_set(child_state.get(), "server", owner.get());
    p::own_set(child_state.get(), "serverGroup", group.get());
    let children = scope.root_nanbox(p::record_get(group.get(), "children"));
    // SAFETY: The binding-created arrays and each element are rooted; push reloads their addresses
    // and its result is rooted before another allocation.
    let updated = unsafe {
        perry_ffi::js_array_push(
            array_ptr(children.get()),
            JsValue::from_bits(child.get().to_bits()),
        )
    };
    p::record_set(group.get(), "children", p::boxed_addr(updated as i64));
    p::own_set(owner.get(), "_connections", count + 1.0);
    if let Some(acceptor) = tls_config {
        if let Err(message) = acceptor.install(child.get()) {
            let error = socket::error("ERR_TLS_HANDSHAKE_FAILED", &message);
            socket::destroy(child.get(), error);
            return;
        }
    }
    // Node's constructor `read(0)`: the accepted socket reads before its
    // `connection` listeners run, so pausing there keeps the read going.
    if !pause_on_connect {
        socket::flow(child.get());
    }
    let child_snapshot = super::payload_io::snapshot(child_link);
    let child_resource = scope.root_nanbox(provider::resource(child.get()));
    let event = events::string("connection");
    events::server_emit_in(child_resource.get(), owner.get(), &[event, child.get()]);
    // Listener callbacks can close/reopen the child. Starting its read belongs
    // to whatever owner listeners requested; flow re-fetches its current T.
    if child_snapshot
        .as_ref()
        .is_some_and(|snapshot| super::payload_io::matches(child_link, snapshot))
    {
        socket::flow(child.get());
    }
    let _ = JsThis::UNDEFINED;
}
