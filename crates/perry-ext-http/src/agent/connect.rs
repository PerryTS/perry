//! `http.Agent.prototype`, and the requests whose connection is the program's:
//! an Agent with its own `addRequest`, `createSocket` or `createConnection`,
//! an object that is no `http.Agent`, or the request's own
//! `createConnection`. Such a request runs only on the socket the program
//! hands over; it never dials, whatever the program answers.

use super::*;
use crate::server::call_catching;
use crate::{
    client_payloads, client_turnloop, continue_client, is_string_value, push_event, request_agent,
    ClientRequestHandle, PendingHttpEvent,
};
use perry_ext_net::native_transport as net;
use perry_ffi::{
    call_value, js_function_info, runtime_call, runtime_get, runtime_set, throw_program_value,
    JsThis, TransientRootScope, FN_BUILTIN,
};

/// Who opens a request's connection, and how far that got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Connection {
    /// The transport dials.
    Native,
    /// The program owes the socket.
    Waiting,
    /// The program's socket is here; the exchange has not started on it.
    Ready,
    /// The exchange runs, or ran, on the program's socket.
    Started,
}

unsafe extern "C" {
    fn js_object_delete_dynamic_value(object: f64, key: f64) -> i32;
    fn js_value_is_closure(value_bits: i64) -> i32;
    fn js_value_typeof_tag(value: f64) -> u32;
    fn js_object_get_prototype_of(value: f64) -> f64;
    fn js_handle_has_own_properties(value: f64) -> i32;
    fn js_reflect_get(target: f64, key: f64, receiver: f64) -> f64;
}

unsafe extern "C-unwind" {
    fn js_object_assign_one(target: f64, source: f64) -> f64;
    fn js_throw_type_error_not_a_function(
        kind: *const u8,
        kind_len: usize,
        name: *const u8,
        name_len: usize,
    ) -> !;
}

/// The methods Node's Agent calls on itself for a request. One that is not
/// built in makes the program responsible for the connection, as a program's
/// own `addRequest` does.
const HOOKS: [&str; 5] = [
    "createSocket",
    "createConnection",
    "keepSocketAlive",
    "reuseSocket",
    "getName",
];

/// What an Agent's options say about its connections that the transport's own
/// dial does not follow. With one of them set, the Agent's methods open the
/// connection from the merged options, built in or not.
const AGENT_DIAL: [&[u8]; 10] = [
    b"host",
    b"port",
    b"path",
    b"socketPath",
    b"lookup",
    b"family",
    b"hints",
    b"autoSelectFamily",
    b"localAddress",
    b"localPort",
];

/// The same for TLS, whether the Agent or the request sets it.
const TLS_DIAL: [&[u8]; 8] = [
    b"key",
    b"cert",
    b"secureContext",
    b"minVersion",
    b"maxVersion",
    b"secureProtocol",
    b"ciphers",
    b"crl",
];

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn null() -> f64 {
    f64::from_bits(JsValue::NULL.bits())
}

fn truthy(value: f64) -> bool {
    unsafe { js_is_truthy(value) != 0 }
}

fn request_value(request: Handle) -> f64 {
    f64::from_bits(client_payloads::handle_word(request))
}

fn socket_address(value: f64) -> Handle {
    (value.to_bits() & PTR_MASK) as Handle
}

/// The client request a value names, 0 for none.
pub(crate) fn request_of(value: f64) -> Handle {
    let handle = socket_address(value);
    let known = JsValue::from_bits(value.to_bits());
    let known = known.is_handle() || known.is_pointer();
    if known && get_handle::<ClientRequestHandle>(handle).is_some() {
        handle
    } else {
        0
    }
}

/// `typeof value === "function"`.
pub(super) fn is_function(value: f64) -> bool {
    const FUNCTION: u32 = 5;
    unsafe { js_value_typeof_tag(value) == FUNCTION }
}

/// `this[name](...args)` on an Agent, as Node's Agent calls its own methods.
pub(super) unsafe fn call_method(agent: f64, name: &'static str, args: &[f64]) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    let method = unsafe { runtime_get(agent.get(), name.as_bytes()) };
    if !is_function(method) {
        let callee = format!("this.{name}");
        unsafe {
            js_throw_type_error_not_a_function(std::ptr::null(), 0, callee.as_ptr(), callee.len())
        };
    }
    let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
    unsafe { call_value(method, JsThis::from_f64(agent.get()), &args) }
}

fn is_built_in(value: f64) -> bool {
    if unsafe { js_value_is_closure(value.to_bits() as i64) } == 0 {
        return false;
    }
    let code = unsafe { (*(*(socket_address(value) as *const RawClosureHeader)).info).code };
    [
        proto_add_request as *const u8,
        proto_create_socket as *const u8,
        proto_create_connection as *const u8,
        proto_keep_socket_alive as *const u8,
        proto_reuse_socket as *const u8,
        proto_get_name as *const u8,
    ]
    .contains(&code)
        || session_cache::is_built_in(code)
}

fn connection(request: Handle) -> Connection {
    get_handle::<ClientRequestHandle>(request).map_or(Connection::Started, |req| req.connection)
}

fn set_connection(request: Handle, connection: Connection) {
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
        req.connection = connection;
    }
}

/// Whether the Agent's methods connect for a request on `agent`. Throws unless
/// the agent can be asked for a connection, as Node's `ClientRequest` does;
/// `undefined`, `null` and `false` name no agent.
pub(crate) unsafe fn connects(agent: f64, options: f64, secure: bool) -> bool {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let options = scope.root_nanbox(options);
    unsafe {
        hooked(agent.get(), true)
            || (!crate::is_nullish(agent.get())
                && (configured(agent.get(), secure) || (secure && names(options.get(), &TLS_DIAL))))
    }
}

/// Whether `options` sets one of `keys`.
unsafe fn names(options: f64, keys: &[&'static [u8]]) -> bool {
    if !JsValue::from_bits(options.to_bits()).is_pointer() {
        return false;
    }
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    keys.iter()
        .any(|key| !crate::is_nullish(unsafe { runtime_get(options.get(), key) }))
}

/// Whether `agent.options`, as the program has it now, needs the Agent's
/// methods to connect.
unsafe fn configured(agent: f64, secure: bool) -> bool {
    let scope = TransientRootScope::enter();
    unsafe {
        let options = scope.root_nanbox(runtime_get(agent, b"options"));
        names(options.get(), &AGENT_DIAL) || (secure && names(options.get(), &TLS_DIAL))
    }
}

/// `agent.options.timeout`, which is also the request's when it sets none.
pub(crate) unsafe fn timeout(agent: f64) -> Option<u64> {
    if crate::is_nullish(agent) {
        return None;
    }
    let scope = TransientRootScope::enter();
    let timeout = unsafe {
        let options = scope.root_nanbox(runtime_get(agent, b"options"));
        if !JsValue::from_bits(options.get().to_bits()).is_pointer() {
            return None;
        }
        JsValue::from_bits(runtime_get(options.get(), b"timeout").to_bits())
    };
    (timeout.is_number() && timeout.to_number() > 0.0).then(|| timeout.to_number() as u64)
}

/// Whether the program replaced one of the methods that connect a request.
/// Throws as [`connects`] does. `adding` is whether `addRequest` is still to
/// be called: a request that waited in the queue is past it.
unsafe fn hooked(agent: f64, adding: bool) -> bool {
    let value = JsValue::from_bits(agent.to_bits());
    if value.is_undefined() || value.is_null() || agent.to_bits() == JsValue::FALSE.bits() {
        return false;
    }
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    // An Agent handle without own properties has only what it inherits, so its
    // prototype is looked up once.
    let proto = if value.is_handle() && unsafe { js_handle_has_own_properties(agent.get()) } == 0 {
        unsafe { js_object_get_prototype_of(agent.get()) }
    } else {
        undefined()
    };
    let inherits = JsValue::from_bits(proto.to_bits()).is_pointer();
    let proto = scope.root_nanbox(proto);
    let method = |name: &'static str| unsafe {
        if inherits {
            let key = string_value(name);
            js_reflect_get(proto.get(), key, agent.get())
        } else {
            runtime_get(agent.get(), name.as_bytes())
        }
    };
    if adding {
        let add_request = method("addRequest");
        if !is_function(add_request) {
            perry_ffi::throw_with_code(
                "The \"options.agent\" property must be one of Agent-like Object, undefined, or false.",
                "ERR_INVALID_ARG_TYPE",
                ErrorKind::TypeError,
            );
        }
        if !is_built_in(add_request) {
            return true;
        }
    }
    HOOKS.iter().any(|name| !is_built_in(method(name)))
}

/// What an Agent handle inherits as `name`, from whatever prototype it has now.
pub(super) unsafe fn inherited(handle: Handle, name: &str) -> f64 {
    let scope = TransientRootScope::enter();
    unsafe {
        let proto = scope.root_nanbox(js_object_get_prototype_of(handle_value(handle)));
        let value = JsValue::from_bits(proto.get().to_bits());
        if !value.is_pointer() && !value.is_handle() {
            return undefined();
        }
        let key = string_value(name);
        js_reflect_get(proto.get(), key, handle_value(handle))
    }
}

/// `new Agent(options).options`: a copy with `noDelay` on by default, and a
/// null `path` so that a request's path never names a pipe to connect to.
pub(super) unsafe fn options_record(options: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let record = scope.root_nanbox(empty_object_f64());
    unsafe {
        js_object_assign_one(record.get(), options.get());
        if JsValue::from_bits(runtime_get(record.get(), b"noDelay").to_bits()).is_undefined() {
            runtime_set(record.get(), b"noDelay", bool_f64(true));
        }
        runtime_set(record.get(), b"path", null());
    }
    record.get()
}

/// `{ ...options, ...agent.options }`, with the TLS server name Node derives
/// from the request's `Host` header.
unsafe fn merged(agent: f64, request: Handle, options: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let options = scope.root_nanbox(options);
    let record = scope.root_nanbox(empty_object_f64());
    unsafe {
        js_object_assign_one(record.get(), options.get());
        let own = scope.root_nanbox(runtime_get(agent.get(), b"options"));
        if truthy(own.get()) {
            js_object_assign_one(record.get(), own.get());
        } else {
            runtime_set(record.get(), b"path", null());
        }
        let path = scope.root_nanbox(runtime_get(record.get(), b"socketPath"));
        if truthy(path.get()) {
            runtime_set(record.get(), b"path", path.get());
        }
        let name = JsValue::from_bits(runtime_get(record.get(), b"servername").to_bits());
        if name.to_owned_string().is_none() {
            let explicit = get_handle::<ClientRequestHandle>(request).and_then(|req| {
                req.headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("host"))
                    .map(|(_, value)| value.clone())
            });
            let host = explicit.or_else(|| read_string_field(record.get(), "host"));
            let name = host.and_then(|host| crate::tls_servername_from_host_header(&host));
            let name = scope.root_nanbox(string_value(name.as_deref().unwrap_or("")));
            runtime_set(record.get(), b"servername", name.get());
        }
    }
    record.get()
}

/// The options an Agent's methods get: a copy of the program's, with the host
/// and port the request goes to and what its URL says.
unsafe fn request_options(request: Handle, agent: f64, options: f64, from_url: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let options = scope.root_nanbox(options);
    let record = scope.root_nanbox(empty_object_f64());
    let url =
        get_handle::<ClientRequestHandle>(request).and_then(|req| url::Url::parse(&req.url).ok());
    unsafe {
        if JsValue::from_bits(options.get().to_bits()).is_pointer() {
            js_object_assign_one(record.get(), options.get());
            js_object_delete_dynamic_value(record.get(), string_value("signal"));
        }
        let Some(url) = url else {
            return record.get();
        };
        let set = |name: &'static [u8], text: &str| {
            let text = scope.root_nanbox(string_value(text));
            runtime_set(record.get(), name, text.get());
        };
        let host = client_turnloop::dial_host(&url).unwrap_or_default();
        if from_url {
            set(b"hostname", &host);
            set(
                b"path",
                &url[url::Position::BeforePath..url::Position::AfterQuery],
            );
        }
        if from_url || request_agent::derives_protocol(&agent) {
            set(b"protocol", &format!("{}:", url.scheme()));
        }
        set(b"host", &host);
        let port = url.port_or_known_default().unwrap_or(80);
        runtime_set(record.get(), b"port", f64::from(port));
    }
    record.get()
}

/// Ask the program for the request's connection, from its constructor. What
/// an Agent throws is what `http.request` throws; a throwing
/// `options.createConnection` fails the request instead, as in Node.
pub(crate) unsafe fn begin(request: Handle, agent: f64, options: f64, from_url: bool) {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let _request = scope.root_nanbox(request_value(request));
    unsafe {
        let options = scope.root_nanbox(request_options(request, agent.get(), options, from_url));
        if crate::is_nullish(agent.get()) {
            let callback = scope.root_nanbox(once(socket_callback(request)));
            let result = call_catching(|| {
                let args = [options.get(), callback.get()];
                runtime_call(options.get(), b"createConnection", &args)
            });
            match result.thrown {
                Some(error) => fail(request, error),
                None if truthy(result.value) => {
                    call_value(callback.get(), JsThis::UNDEFINED, &[null(), result.value]);
                }
                None => {}
            }
            return;
        }
        let result = call_catching(|| {
            let args = [request_value(request), options.get()];
            call_method(agent.get(), "addRequest", &args)
        });
        if let Some(error) = result.thrown {
            let error = scope.root_nanbox(error);
            abandon(request);
            throw_program_value(error.get());
        }
    }
}

/// Keep what a request in the queue would connect with, for [`hand_over`].
pub(crate) unsafe fn note_queued(request: Handle, agent: f64, options: f64, from_url: bool) {
    if !get_handle::<ClientRequestHandle>(request).is_some_and(|req| req.agent_queued) {
        return;
    }
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let _request = scope.root_nanbox(request_value(request));
    let options = unsafe { request_options(request, agent.get(), options, from_url) };
    let options = unsafe { merged(agent.get(), request, options) };
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
        req.queued_options_bits = options.to_bits();
    }
}

/// `request` leaves the queue without a socket. The Agent's methods open its
/// connection as they are now, so one replaced while it waited is the one that
/// decides.
pub(super) fn hand_over(request: Handle) {
    let Some((agent, secure)) = get_handle::<ClientRequestHandle>(request)
        .filter(|req| req.connection == Connection::Native && !req.completed)
        .map(|req| {
            (
                f64::from_bits(req.agent_bits),
                req.url.starts_with("https:"),
            )
        })
    else {
        return;
    };
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    // A getter that throws does so again in `create`, which fails the request.
    let check = unsafe {
        call_catching(|| bool_f64(hooked(agent.get(), false) || configured(agent.get(), secure)))
    };
    if check.thrown.is_none() && !truthy(check.value) {
        return;
    }
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
        req.connection = Connection::Waiting;
        req.pool_agent_bits = req.agent_bits;
        req.connect_options_bits = req.queued_options_bits;
    }
}

/// The constructor threw: nobody holds the request, and its slot is free.
unsafe fn abandon(request: Handle) {
    unsafe {
        if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
            req.completed = true;
            req.close_emitted = true;
        }
        crate::client_abort::cleanup_request_signal(request);
        discard(request);
        crate::finish_agent_request(request, false);
        client_payloads::park_client_exchange(request);
    }
}

/// Give `request` a connection of `handle`'s pool: an idle socket, a new one
/// from `createSocket`, or a place in the queue.
unsafe fn acquire(request: Handle, handle: Handle, key: &str) {
    let scope = TransientRootScope::enter();
    loop {
        let admission = admit_request(handle, key, request);
        let Some(req) = get_handle_mut::<ClientRequestHandle>(request) else {
            return;
        };
        let PoolAdmission::Active { socket, .. } = admission else {
            req.agent_queued = true;
            return;
        };
        req.agent_active = handle != 0;
        let agent = scope.root_nanbox(f64::from_bits(req.pool_agent_bits));
        unsafe {
            if socket == 0 {
                return create(request);
            }
            let socket = scope.root_addr(socket);
            if client_turnloop::idle(request, handle_value(socket.get())) {
                let args = [handle_value(socket.get()), request_value(request)];
                call_method(agent.get(), "reuseSocket", &args);
                return settle(request, handle_value(socket.get()), undefined());
            }
            if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
                req.agent_active = false;
            }
            let next = release_request(handle, key, socket.get(), false);
            crate::resume_agent_waiters(handle, key, next);
        }
    }
}

/// `agent.createSocket(req, options, callback)` for an admitted request.
unsafe fn create(request: Handle) {
    let Some((agent, options)) = get_handle::<ClientRequestHandle>(request)
        .map(|req| (req.pool_agent_bits, req.connect_options_bits))
    else {
        return;
    };
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(f64::from_bits(agent));
    let options = scope.root_nanbox(f64::from_bits(options));
    let callback = scope.root_nanbox(socket_callback(request));
    let args = [request_value(request), options.get(), callback.get()];
    unsafe { call_method(agent.get(), "createSocket", &args) };
}

/// A request that waited in the queue got a slot: `socket` is the one the
/// previous request left, 0 for none.
pub(crate) unsafe fn resume(request: Handle, socket: Handle) {
    let scope = TransientRootScope::enter();
    let socket = scope.root_addr(socket);
    unsafe {
        if socket.get() != 0 {
            if client_turnloop::idle(request, handle_value(socket.get())) {
                return settle(request, handle_value(socket.get()), undefined());
            }
            if let Some(req) = get_handle::<ClientRequestHandle>(request) {
                let (handle, key) = (req.agent_handle, req.agent_key.clone());
                pool::remove(handle, List::Sockets, &key, handle_value(socket.get()));
            }
            net::destroy(handle_value(socket.get()));
        }
        let result = call_catching(|| {
            create(request);
            undefined()
        });
        if let Some(error) = result.thrown {
            fail(request, error);
        }
    }
}

/// End a request with the very value the program gave as its error.
pub(crate) fn fail(request: Handle, error: f64) {
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
        req.connection = Connection::Started;
        req.program_error_bits = error.to_bits();
        push_event(PendingHttpEvent::ProgramError {
            request_handle: request,
        });
    }
}

/// `req.onSocket(socket, error)`: the program's answer. Only the first one
/// counts, and a request that is over closes the socket it no longer needs,
/// unless another request has it.
pub(crate) unsafe fn settle(request: Handle, socket: f64, error: f64) {
    let Some((state, completed)) =
        get_handle::<ClientRequestHandle>(request).map(|req| (req.connection, req.completed))
    else {
        return;
    };
    if state != Connection::Waiting {
        return;
    }
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let error = scope.root_nanbox(error);
    let is_socket = net::socket_link(socket.get()).is_ok();
    if completed {
        set_connection(request, Connection::Started);
        if is_socket && !client_turnloop::in_use(socket.get()) {
            net::destroy(socket.get());
        }
        return;
    }
    if truthy(error.get()) {
        return fail(request, error.get());
    }
    if !is_socket {
        set_connection(request, Connection::Started);
        push_event(PendingHttpEvent::CodedError {
            request_handle: request,
            code: "ERR_INVALID_RETURN_VALUE".into(),
            message: "createConnection must return a net.Socket".into(),
        });
        return;
    }
    let snapshot = net::snapshot(socket.get());
    let Some(req) = get_handle_mut::<ClientRequestHandle>(request) else {
        return;
    };
    let address = socket_address(socket.get());
    req.connection = Connection::Ready;
    req.socket_handle = address;
    req.socket_snapshot = snapshot;
    let ended = req.ended;
    let pool = (req.agent_active && req.agent_handle != 0)
        .then(|| (req.agent_handle, req.agent_key.clone()));
    let mut pooled = false;
    if let Some((handle, key)) = pool {
        pooled = pool::has(handle, List::Sockets, &key, socket.get());
        if !pooled {
            pool::push(handle, List::Sockets, &key, socket.get());
            pool::track(handle, &key, socket.get());
        }
    }
    if !pooled {
        client_turnloop::adopt(socket.get());
    }
    client_turnloop::await_end(socket.get(), request);
    push_event(PendingHttpEvent::Socket {
        request_handle: request,
    });
    unsafe {
        if ended {
            crate::dispatch_waiting(request);
        } else {
            continue_client::defer_arm(request);
        }
    }
}

/// Close the program's socket of a request that ends before using it.
pub(crate) fn discard(request: Handle) {
    if connection(request) != Connection::Ready {
        return;
    }
    set_connection(request, Connection::Started);
    if let Some(req) = get_handle::<ClientRequestHandle>(request) {
        net::destroy(handle_value(req.socket_handle));
    }
}

/// Whether the Agent keeps the socket of a finished request. Built-in
/// `keepSocketAlive` always does.
pub(crate) unsafe fn keeps_socket(request: Handle) -> bool {
    let Some((agent, handle, socket)) = get_handle::<ClientRequestHandle>(request)
        .filter(|req| req.connection != Connection::Native)
        .map(|req| (req.pool_agent_bits, req.agent_handle, req.socket_handle))
    else {
        return true;
    };
    let asks = get_handle::<AgentHandle>(handle)
        .zip(get_handle::<ClientRequestHandle>(request))
        .is_some_and(|(agent, req)| {
            agent.keep_alive && pool::len(handle, List::Requests, &req.agent_key) == 0.0
        });
    if !asks {
        return true;
    }
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(f64::from_bits(agent));
    let socket = scope.root_nanbox(handle_value(socket));
    unsafe {
        let result = call_catching(|| call_method(agent.get(), "keepSocketAlive", &[socket.get()]));
        if let Some(error) = result.thrown {
            net::uncaught(error);
            return false;
        }
        truthy(result.value)
    }
}

// ------------------------------------------------------------------
// Callbacks
// ------------------------------------------------------------------

/// `(error, socket)` for `request`.
fn socket_callback(request: Handle) -> f64 {
    let closure = perry_ffi::alloc_closure(
        js_function_info!(socket_created, 2; with_flags(FN_BUILTIN)),
        1,
    );
    unsafe { perry_ffi::set_closure_capture_f64(closure, 0, request_value(request)) };
    handle_value(closure as Handle)
}

unsafe extern "C" fn socket_created(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    socket: f64,
) -> f64 {
    unsafe {
        settle(
            client_payloads::capture_handle_at(closure, 0),
            socket,
            error,
        )
    };
    undefined()
}

/// `callback`, which only the first call reaches.
fn once(callback: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let callback = scope.root_nanbox(callback);
    let closure =
        perry_ffi::alloc_closure(js_function_info!(call_once, 2; with_flags(FN_BUILTIN)), 1);
    unsafe { perry_ffi::set_closure_capture_f64(closure, 0, callback.get()) };
    handle_value(closure as Handle)
}

unsafe extern "C" fn call_once(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    socket: f64,
) -> f64 {
    unsafe {
        let callback = perry_ffi::closure_capture_f64(closure, 0);
        if callback.to_bits() != TAG_UNDEFINED {
            perry_ffi::set_closure_capture_f64(closure as *mut RawClosureHeader, 0, undefined());
            if truthy(error) {
                call_value(callback, JsThis::UNDEFINED, &[error]);
            } else {
                call_value(callback, JsThis::UNDEFINED, &[null(), socket]);
            }
        }
    }
    undefined()
}

// ------------------------------------------------------------------
// http.Agent.prototype
// ------------------------------------------------------------------

fn check_request(value: f64) -> Handle {
    match request_of(value) {
        0 => perry_ffi::throw_with_code(
            "The \"req\" argument must be an instance of ClientRequest.",
            "ERR_INVALID_ARG_TYPE",
            ErrorKind::TypeError,
        ),
        request => request,
    }
}

unsafe extern "C" fn proto_add_request(
    _: *const RawClosureHeader,
    this: JsThis,
    req: f64,
    options: f64,
    port: f64,
    local_address: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(this.as_f64());
    let options = scope.root_nanbox(options);
    let req = scope.root_nanbox(req);
    unsafe {
        // An Agent with no room queues any object, before a request's own
        // state matters.
        let full = request_agent::native(agent.get()) == 0
            && runtime_get(agent.get(), b"maxSockets") == 0.0;
        let request = match request_of(req.get()) {
            0 if full => 0,
            _ => check_request(req.get()),
        };
        let mut own = options.get();
        if is_string_value(own) {
            // The legacy `addRequest(req, host, port, localAddress)`.
            let (port, local) = (scope.root_nanbox(port), scope.root_nanbox(local_address));
            let record = scope.root_nanbox(empty_object_f64());
            runtime_set(record.get(), b"host", options.get());
            runtime_set(record.get(), b"port", port.get());
            runtime_set(record.get(), b"localAddress", local.get());
            own = record.get();
        }
        let options = scope.root_nanbox(merged(agent.get(), request, own));
        let name = call_method(agent.get(), "getName", &[options.get()]);
        let key = JsValue::from_bits(name.to_bits())
            .to_owned_string()
            .unwrap_or_default();
        if request == 0 {
            queue_foreign(agent.get(), &key, req.get());
            return undefined();
        }
        if connection(request) != Connection::Waiting {
            return undefined();
        }
        // An Agent may pass the request on to another one.
        crate::finish_agent_request(request, false);
        let Some(secure) =
            get_handle::<ClientRequestHandle>(request).map(|req| req.url.starts_with("https:"))
        else {
            return undefined();
        };
        let handle = request_agent::pool(agent.get(), if secure { "https" } else { "http" });
        if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
            req.agent_handle = handle;
            req.agent_key = key.clone();
            req.pool_agent_bits = agent.get().to_bits();
            req.connect_options_bits = options.get().to_bits();
        }
        acquire(request, handle, &key);
    }
    undefined()
}

/// `agent.requests[key].push(value)`, for an Agent without a native pool.
unsafe fn queue_foreign(agent: f64, key: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    unsafe {
        let requests = scope.root_nanbox(runtime_get(agent, b"requests"));
        if !truthy(requests.get()) {
            return;
        }
        let queue = scope.root_nanbox(net::own_get(requests.get(), key));
        if truthy(queue.get()) {
            runtime_call(queue.get(), b"push", &[value.get()]);
        } else {
            let queue = scope.root_addr(perry_ffi::js_array_alloc(1) as Handle);
            let value = JsValue::from_bits(value.get().to_bits());
            let queue =
                scope.root_addr(perry_ffi::js_array_push(queue.get() as _, value) as Handle);
            net::own_set(requests.get(), key, handle_value(queue.get()));
        }
    }
}

unsafe extern "C" fn proto_create_socket(
    _: *const RawClosureHeader,
    this: JsThis,
    req: f64,
    options: f64,
    callback: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(this.as_f64());
    let options = scope.root_nanbox(options);
    let callback = scope.root_nanbox(callback);
    let request = check_request(req);
    unsafe {
        let options = scope.root_nanbox(merged(agent.get(), request, options.get()));
        let name = scope.root_nanbox(call_method(agent.get(), "getName", &[options.get()]));
        runtime_set(options.get(), b"_agentKey", name.get());
        runtime_set(options.get(), b"encoding", null());
        let timeout = get_handle::<ClientRequestHandle>(request).and_then(|req| req.timeout_ms);
        if let Some(ms) = timeout {
            runtime_set(options.get(), b"timeout", ms as f64);
        }
        let keep_alive = scope.root_nanbox(runtime_get(agent.get(), b"keepAlive"));
        if truthy(keep_alive.get()) {
            runtime_set(options.get(), b"keepAlive", keep_alive.get());
            let delay = scope.root_nanbox(runtime_get(agent.get(), b"keepAliveMsecs"));
            runtime_set(options.get(), b"keepAliveInitialDelay", delay.get());
        }
        let callback = scope.root_nanbox(once(callback.get()));
        let args = [options.get(), callback.get()];
        let socket = call_method(agent.get(), "createConnection", &args);
        if truthy(socket) {
            call_value(callback.get(), JsThis::UNDEFINED, &[null(), socket]);
        }
    }
    undefined()
}

unsafe extern "C" fn proto_create_connection(
    _: *const RawClosureHeader,
    _: JsThis,
    first: f64,
    second: f64,
    third: f64,
) -> f64 {
    unsafe { create_connection(false, [first, second, third, undefined()]) }
}

unsafe extern "C" fn proto_remove_socket(
    _: *const RawClosureHeader,
    this: JsThis,
    socket: f64,
    _options: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let handle = request_agent::native(this.as_f64());
    if net::socket_link(socket.get()).is_err() {
        return undefined();
    }
    let writable = truthy(unsafe { runtime_get(socket.get(), b"writable") });
    let address = socket_address(socket.get());
    for key in pool::keys(handle, List::Sockets) {
        pool::finish(handle, &key, socket.get());
    }
    if !writable {
        for key in pool::keys(handle, List::Free) {
            pool::remove(handle, List::Free, &key, socket.get());
        }
    }
    // The request keeps the socket and gives its slot to the next one now, so
    // that its own end releases nothing.
    let mut slot = None;
    iter_handles_of_mut::<ClientRequestHandle, _>(|req| {
        if req.agent_active && req.agent_handle == handle && req.socket_handle == address {
            req.agent_active = false;
            slot = Some(req.agent_key.clone());
        }
    });
    if let Some(key) = slot {
        unsafe {
            crate::resume_agent_waiters(handle, &key, release_request(handle, &key, 0, false))
        };
    }
    undefined()
}

unsafe extern "C" fn proto_keep_socket_alive(
    _: *const RawClosureHeader,
    _: JsThis,
    _socket: f64,
) -> f64 {
    bool_f64(true)
}

unsafe extern "C" fn proto_reuse_socket(
    _: *const RawClosureHeader,
    _: JsThis,
    _socket: f64,
    req: f64,
) -> f64 {
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request_of(req)) {
        req.reused_socket = true;
    }
    undefined()
}

unsafe extern "C" fn proto_get_name(_: *const RawClosureHeader, _: JsThis, options: f64) -> f64 {
    let name = unsafe { agent_name(false, options) };
    f64::from_bits(JsValue::from_string_ptr(name).bits())
}

unsafe extern "C" fn proto_destroy(_: *const RawClosureHeader, this: JsThis) -> f64 {
    destroy_agent(request_agent::native(this.as_f64()));
    undefined()
}

/// Fill `http.Agent.prototype`, in Node's order. Each member is declared on
/// `node:http.Agent.prototype` (prototype_objects.rs).
pub(crate) unsafe fn install_http_prototype(proto: f64) {
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    let method = |name, info, length| unsafe {
        crate::server::enumerable_method(proto.get(), name, info, length)
    };
    method(
        "createConnection",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.createConnection")] reference export crate::agent::connect::proto_create_connection, 3; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
    method(
        "getName",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.getName")] reference export crate::agent::connect::proto_get_name, 1; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
    method(
        "addRequest",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.addRequest")] reference export crate::agent::connect::proto_add_request, 4; with_flags(perry_ffi::FN_BUILTIN)),
        4,
    );
    method(
        "createSocket",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.createSocket")] reference export crate::agent::connect::proto_create_socket, 3; with_flags(perry_ffi::FN_BUILTIN)),
        3,
    );
    method(
        "removeSocket",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.removeSocket")] reference export crate::agent::connect::proto_remove_socket, 2; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    method(
        "keepSocketAlive",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.keepSocketAlive")] reference export crate::agent::connect::proto_keep_socket_alive, 1; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    );
    method(
        "reuseSocket",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.reuseSocket")] reference export crate::agent::connect::proto_reuse_socket, 2; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    );
    method(
        "destroy",
        perry_ffi::fn_info!(#[realm("node:http.Agent.prototype.destroy")] reference export crate::agent::connect::proto_destroy, 0; with_flags(perry_ffi::FN_BUILTIN)),
        0,
    );
}
