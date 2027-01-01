//! `http.Agent.prototype` and the listener its constructor adds, as in Node's
//! `lib/_http_agent.js`: every method is looked up on the Agent each time, so
//! what the program replaced runs. While nothing about the connection is the
//! program's, the socket `createSocket` hands out is one the transport dials.
//! Otherwise the request runs only on the socket the program hands over; it
//! never dials, whatever the program answers.

use super::pool::{List, Rooted};
use super::*;
use crate::server::call_catching;
use crate::{
    ClientRequestHandle, PendingHttpEvent, client_payloads, client_turnloop, is_string_value,
    push_event, request_agent,
};
use perry_ext_net::native_transport as net;
use perry_ffi::{
    FN_BUILTIN, JsThis, TransientRootScope, call_value, js_function_info, runtime_call,
    runtime_get, runtime_get_for, runtime_set, throw_program_value,
};

/// Who opens a request's connection, and how far that got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Connection {
    /// The transport dials.
    Native,
    /// The Agent, or the program, owes the socket.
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
    fn js_handle_bag_holds_only_listeners(bag: *const ObjectHeader) -> i32;
    fn js_is_emitter_emit(method: f64, emitter: f64) -> i32;
    fn js_object_has_own(object: f64, key: f64) -> f64;
}

unsafe extern "C-unwind" {
    fn js_object_assign_one(target: f64, source: f64) -> f64;
    fn js_object_spread_fresh_leading(prefix: f64, source: f64, tail: u32) -> f64;
    fn js_throw_type_error_property_access(
        receiver_is_null: u32,
        name: *const u8,
        name_len: usize,
    ) -> !;
    fn js_throw_type_error_not_a_function(
        kind: *const u8,
        kind_len: usize,
        name: *const u8,
        name_len: usize,
    ) -> !;
}

/// The methods that say where a request connects. With one of them replaced the
/// transport does not dial: the connection comes from `createConnection`.
const HOOKS: [&str; 6] = [
    "addRequest",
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
const TLS_DIAL: [&[u8]; 15] = [
    b"key",
    b"cert",
    b"secureContext",
    b"minVersion",
    b"maxVersion",
    b"secureProtocol",
    b"ciphers",
    b"sigalgs",
    b"ecdhCurve",
    b"secureOptions",
    b"pfx",
    b"crl",
    b"pskCallback",
    b"clientCertEngine",
    b"privateKeyEngine",
];

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn null() -> f64 {
    f64::from_bits(JsValue::NULL.bits())
}

pub(crate) fn truthy(value: f64) -> bool {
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

/// `value[name]`. An Agent without properties of the program's answers from its
/// record or its prototype, as the general read does.
pub(crate) unsafe fn get(value: f64, name: &'static [u8]) -> f64 {
    unsafe {
        match plain_handle(value) {
            Some(handle) => js_ext_http_agent_dispatch_property(handle, name.as_ptr(), name.len()),
            None => runtime_get(value, name),
        }
    }
}

/// The Agent a value names, unless the program gave it properties of its own.
pub(super) fn plain_handle(value: f64) -> Option<Handle> {
    let handle = socket_address(value);
    if !JsValue::from_bits(value.to_bits()).is_handle()
        || get_handle::<AgentHandle>(handle).is_none()
    {
        return None;
    }
    let bag = JsValue::from_bits(perry_ffi::native_handle_props(handle).unwrap_or(0));
    let plain =
        !bag.is_pointer() || unsafe { js_handle_bag_holds_only_listeners(bag.as_pointer()) } != 0;
    plain.then_some(handle)
}

/// `this[name](...args)` on an Agent, as Node's Agent calls its own methods.
pub(crate) unsafe fn call_method(agent: f64, name: &'static str, args: &[f64]) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    let method = unsafe { get(agent.get(), name.as_bytes()) };
    if !is_function(method) {
        let callee = format!("this.{name}");
        unsafe {
            js_throw_type_error_not_a_function(std::ptr::null(), 0, callee.as_ptr(), callee.len())
        };
    }
    let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
    unsafe { call_value(method, JsThis::from_f64(agent.get()), &args) }
}

/// The native code behind a function value. A Proxy around one is a callback
/// too, but has no closure header to read it from.
fn code_of(value: f64) -> Option<*const u8> {
    use perry_ffi::__fn_info_abi::GC_TYPE_CLOSURE;
    if unsafe { js_value_is_closure(value.to_bits() as i64) } == 0 {
        return None;
    }
    let address = socket_address(value) as *const u8;
    // SAFETY: a callback is a live heap cell, with its GC header in front.
    unsafe {
        (*address.sub(8) == GC_TYPE_CLOSURE)
            .then(|| (*(*(address as *const RawClosureHeader)).info).code)
    }
}

pub(super) fn is_free_listener(value: f64) -> bool {
    is_code(value, on_socket_free as _)
}

/// A name, and whether a value read from an Agent is Perry's own method.
type Method = (&'static [u8], fn(f64, f64) -> bool);

const GET_NAME: Method = (b"getName", |value, _| is_code(value, proto_get_name as _));
const EMIT: Method = (b"emit", is_emit);
const REUSE_SOCKET: Method = (b"reuseSocket", |value, _| {
    is_code(value, proto_reuse_socket as _)
});
const KEEP_SOCKET_ALIVE: Method = (b"keepSocketAlive", |value, _| {
    is_code(value, proto_keep_socket_alive as _)
});
const REMOVE_SOCKET: Method = (b"removeSocket", |value, _| {
    is_code(value, proto_remove_socket as _)
});

pub(super) fn is_emit(value: f64, emitter: f64) -> bool {
    unsafe { js_is_emitter_emit(value, emitter) != 0 }
}

/// Whether `agent` has no properties of its own and inherits each of these
/// methods as Perry made it: calling the native code then shows the program
/// what looking the method up would.
unsafe fn inherits(agent: &Rooted, methods: &[Method]) -> bool {
    if plain_handle(agent.get()).is_none() {
        return false;
    }
    let scope = TransientRootScope::enter();
    unsafe {
        let proto = scope.root_nanbox(js_object_get_prototype_of(agent.get()));
        JsValue::from_bits(proto.get().to_bits()).is_pointer()
            && methods.iter().all(|(name, known)| {
                let value = runtime_get_for(proto.get(), name, agent.get());
                known(value, agent.get())
            })
    }
}

/// Whether the program can see nothing of what `agent` does with a socket that
/// is free: every method that takes part is Perry's.
pub(super) unsafe fn frees_unseen(agent: &Rooted) -> bool {
    unsafe { inherits(agent, &[EMIT, GET_NAME, KEEP_SOCKET_ALIVE, REMOVE_SOCKET]) }
}

fn is_code(value: f64, code: *const u8) -> bool {
    code_of(value) == Some(code)
}

fn is_built_in(value: f64) -> bool {
    let Some(code) = code_of(value) else {
        return false;
    };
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

/// Throw unless the agent can be asked for a connection, as Node's
/// `ClientRequest` does; `undefined`, `null` and `false` name no agent.
pub(crate) unsafe fn check_agent(agent: f64) {
    let value = JsValue::from_bits(agent.to_bits());
    let none = value.is_undefined() || value.is_null() || agent.to_bits() == JsValue::FALSE.bits();
    // [`begin`] looks the method up once for both.
    if plain_handle(agent).is_none() {
        unsafe { check_method(agent, none) };
    }
}

unsafe fn check_method(agent: f64, none: bool) {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    if !none && !is_function(unsafe { get(agent.get(), b"addRequest") }) {
        perry_ffi::throw_with_code(
            &format!(
                "The \"options.agent\" property must be one of Agent-like Object, undefined, or \
                 false. Received {}",
                crate::client_incoming_emitter::describe_received(agent.get())
            ),
            "ERR_INVALID_ARG_TYPE",
            ErrorKind::TypeError,
        );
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

/// Whether the transport can dial what `createSocket` was asked for: nothing
/// the program replaced or configured is its to follow.
unsafe fn dials(agent: &Rooted, options: &Rooted, secure: bool) -> bool {
    let scope = TransientRootScope::enter();
    unsafe {
        let own = scope.root_nanbox(get(agent.get(), b"options"));
        !names(own.get(), &AGENT_DIAL)
            && !truthy(runtime_get(options.get(), b"socketPath"))
            && !(secure && names(options.get(), &TLS_DIAL))
            && HOOKS
                .iter()
                .all(|name| is_built_in(get(agent.get(), name.as_bytes())))
    }
}

/// `agent.options.timeout`, throwing Node's TypeError without options.
unsafe fn options_timeout(agent: &Rooted) -> f64 {
    unsafe {
        let options = get(agent.get(), b"options");
        if crate::is_nullish(options) {
            let null = JsValue::from_bits(options.to_bits()).is_null();
            js_throw_type_error_property_access(u32::from(null), b"timeout".as_ptr(), 7);
        }
        runtime_get(options, b"timeout")
    }
}

/// `agent.options.timeout`, which is also the request's when it sets none. The
/// global Agent's only limits how long a socket stays idle.
pub(crate) unsafe fn timeout(agent: f64) -> Option<u64> {
    if request_agent::native(agent) == 0 {
        return None;
    }
    let scope = TransientRootScope::enter();
    let timeout = unsafe {
        let options = scope.root_nanbox(get(agent, b"options"));
        if !JsValue::from_bits(options.get().to_bits()).is_pointer() {
            return None;
        }
        JsValue::from_bits(runtime_get(options.get(), b"timeout").to_bits())
    };
    (timeout.is_number() && timeout.to_number() > 0.0).then(|| timeout.to_number() as u64)
}

/// Whether a request on `agent` asks the server to keep the connection. A
/// getter of the program that throws keeps none.
pub(crate) fn keeps_alive(agent: f64) -> bool {
    if let Some(agent) = plain_handle(agent).and_then(get_handle::<AgentHandle>) {
        return agent.keep_alive || agent.max_sockets.is_finite();
    }
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let keeps = unsafe {
        call_catching(|| {
            bool_f64(
                truthy(get(agent.get(), b"keepAlive"))
                    || pool::setting(&agent, b"maxSockets").is_finite(),
            )
        })
    };
    keeps.thrown.is_none() && truthy(keeps.value)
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
        runtime_get_for(proto.get(), name.as_bytes(), handle_value(handle))
    }
}

/// `new Agent(options).options`: a copy with `noDelay` on by default, and a
/// null `path` so that a request's path never names a pipe to connect to.
pub(super) unsafe fn options_record(options: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let record = scope.root_nanbox(null_record());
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
    let record = scope.root_nanbox(null_record());
    unsafe {
        js_object_assign_one(record.get(), options.get());
        let own = scope.root_nanbox(get(agent.get(), b"options"));
        js_object_assign_one(record.get(), own.get());
        let path = scope.root_nanbox(runtime_get(record.get(), b"socketPath"));
        if truthy(path.get()) {
            runtime_set(record.get(), b"path", path.get());
        }
        let name = JsValue::from_bits(runtime_get(record.get(), b"servername").to_bits());
        if name.to_owned_string().is_none() {
            let explicit =
                get_handle::<ClientRequestHandle>(request).and_then(|req| req.headers.text("host"));
            let host = explicit.or_else(|| read_string_field(record.get(), "host"));
            let name = host.and_then(|host| crate::tls_servername_from_host_header(&host));
            let name = scope.root_nanbox(string_value(name.as_deref().unwrap_or("")));
            runtime_set(record.get(), b"servername", name.get());
        }
    }
    record.get()
}

/// What `getName` of `http.Agent` reads.
const NAMED_BY: [&str; 5] = ["host", "port", "localAddress", "family", "socketPath"];

/// Whether `request` can queue or find an idle socket without the merged
/// options: `getName` is the built-in one and reads nothing that the Agent's
/// options set, and no `createSocket` of the program will see them.
/// `stock` is whether the caller knows the first and the last.
unsafe fn names_alone(agent: &Rooted, request: Handle, stock: bool) -> bool {
    let scope = TransientRootScope::enter();
    unsafe {
        if is_secure(request)
            || !stock
                && (!is_code(get(agent.get(), b"getName"), proto_get_name as _)
                    || !is_code(get(agent.get(), b"createSocket"), proto_create_socket as _))
        {
            return false;
        }
        let own = scope.root_nanbox(get(agent.get(), b"options"));
        JsValue::from_bits(own.get().to_bits()).is_pointer()
            && NAMED_BY.iter().all(|name| {
                let name = scope.root_nanbox(string_value(name));
                !truthy(js_object_has_own(own.get(), name.get()))
            })
    }
}

/// The options of a request: a copy of the program's, which reads each own
/// enumerable property once and no other, as Node does.
pub(crate) fn own_options(options: f64) -> f64 {
    match JsValue::from_bits(options.to_bits()).is_pointer() {
        // `request_options` adds two fields or more.
        true => unsafe { js_object_spread_fresh_leading(undefined(), options, 2) },
        false => options,
    }
}

/// The options an Agent's methods get: `options`, which come from
/// [`own_options`], with the host and port the request goes to and what its URL
/// says.
unsafe fn request_options(url: Option<&url::Url>, agent: f64, options: f64, from_url: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let options = scope.root_nanbox(options);
    let given = JsValue::from_bits(options.get().to_bits()).is_pointer();
    let record = match given {
        true => options,
        false => scope.root_nanbox(empty_object_f64()),
    };
    unsafe {
        if given && truthy(runtime_get(record.get(), b"signal")) {
            js_object_delete_dynamic_value(record.get(), string_value("signal"));
        }
        let Some(url) = url else {
            return record.get();
        };
        let set = |name: &'static [u8], text: &str| {
            let text = scope.root_nanbox(string_value(text));
            runtime_set(record.get(), name, text.get());
        };
        let host = client_turnloop::dial_host(url).unwrap_or_default();
        if from_url {
            set(b"hostname", &host);
            // The program's own path stays as it was written.
            if !truthy(runtime_get(record.get(), b"path")) {
                set(
                    b"path",
                    &url[url::Position::BeforePath..url::Position::AfterQuery],
                );
            }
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

/// Ask the Agent, or the request's own `createConnection`, for the request's
/// connection, from its constructor. What an Agent throws is what `http.request` throws; a throwing
/// `options.createConnection` fails the request instead, as in Node.
pub(crate) unsafe fn begin(
    request: Handle,
    url: Option<&url::Url>,
    agent: f64,
    options: f64,
    from_url: bool,
) {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let _request = scope.root_nanbox(request_value(request));
    unsafe {
        let options = scope.root_nanbox(request_options(url, agent.get(), options, from_url));
        if crate::is_nullish(agent.get()) {
            // The request's path is no path of a socket.
            let path = scope.root_nanbox(runtime_get(options.get(), b"socketPath"));
            if truthy(path.get()) {
                runtime_set(options.get(), b"path", path.get());
            } else if truthy(runtime_get(options.get(), b"path")) {
                runtime_set(options.get(), b"path", undefined());
            }
            let callback =
                scope.root_nanbox(once(socket_callback(request_value(request), undefined())));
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
        if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
            req.socket_due = true;
        }
        let result = call_catching(|| {
            let stock = !is_secure(request)
                && inherits(
                    &agent,
                    &[
                        (b"addRequest", |value, _| {
                            is_code(value, proto_add_request as _)
                        }),
                        (b"createSocket", |value, _| {
                            is_code(value, proto_create_socket as _)
                        }),
                        GET_NAME,
                        REUSE_SOCKET,
                    ],
                );
            let req = request_value(request);
            if stock {
                add_request(&agent, &scope.root_nanbox(req), &options, true);
                return undefined();
            }
            if plain_handle(agent.get()).is_some() {
                check_method(agent.get(), false);
            }
            call_method(agent.get(), "addRequest", &[req, options.get()])
        });
        if let Some(error) = result.thrown {
            let error = scope.root_nanbox(error);
            abandon(request);
            throw_program_value(error.get());
        }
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

/// Node's `setRequestSocket`.
unsafe fn set_request_socket(agent: &Rooted, request: f64, socket: f64) {
    unsafe {
        match request_of(request) {
            // The program put something else in the queue.
            0 => _ = call_method(request, "onSocket", &[socket]),
            request => settle(request, socket, undefined()),
        }
        // Node reads the timeout here, which throws without options.
        if crate::is_nullish(get(agent.get(), b"options")) {
            options_timeout(agent);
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

/// `req.onSocket(socket, error)`: the answer of the Agent or the program. Only
/// the first one counts. A request that is over gives the socket back to its
/// Agent, or closes it unless another request has it.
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
    let owned = is_socket && pool::owned(socket.get());
    if completed && !owned {
        if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
            req.connection = Connection::Started;
            if truthy(error.get()) {
                req.program_error_bits = error.get().to_bits();
            }
        }
        if is_socket && !client_turnloop::in_use(socket.get()) {
            net::destroy(socket.get());
        }
        push_event(PendingHttpEvent::Socket {
            request_handle: request,
        });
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
    let native = client_turnloop::dials(socket.get());
    let snapshot = if native {
        crate::note_tls_metadata(request, &socket);
        None
    } else {
        net::snapshot(socket.get())
    };
    pool::set_message(socket.get(), request_value(request));
    client_turnloop::adopt(socket.get(), request);
    let Some(req) = get_handle_mut::<ClientRequestHandle>(request) else {
        return;
    };
    req.connection = if native {
        Connection::Native
    } else {
        Connection::Ready
    };
    req.queued_options_bits = 0;
    req.socket_handle = socket_address(socket.get());
    req.socket_snapshot = snapshot;
    req.agent_active = owned;
    push_event(PendingHttpEvent::Socket {
        request_handle: request,
    });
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

// ------------------------------------------------------------------
// Callbacks
// ------------------------------------------------------------------

/// `(error, socket)` for `request`, on `agent` or `undefined`.
fn socket_callback(request: f64, agent: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let request = scope.root_nanbox(request);
    let agent = scope.root_nanbox(agent);
    let closure = perry_ffi::alloc_closure(
        js_function_info!(socket_created, 2; with_flags(FN_BUILTIN)),
        2,
    );
    unsafe {
        perry_ffi::set_closure_capture_f64(closure, 0, request.get());
        perry_ffi::set_closure_capture_f64(closure, 1, agent.get());
    }
    handle_value(closure as Handle)
}

unsafe extern "C" fn socket_created(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    socket: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    unsafe {
        let request = perry_ffi::closure_capture_f64(closure, 0);
        let agent = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        if truthy(error) || crate::is_nullish(agent.get()) {
            settle(request_of(request), socket, error);
        } else {
            set_request_socket(&agent, request, socket);
        }
    }
    undefined()
}

/// The callback `removeSocket` gives `createSocket`: the new socket goes to
/// whoever is first in the queue when it says it is free.
unsafe extern "C" fn socket_replaced(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    socket: f64,
) -> f64 {
    unsafe {
        if truthy(error) {
            let request = client_payloads::capture_handle_at(closure, 0);
            settle(request, undefined(), error);
        } else {
            let scope = TransientRootScope::enter();
            let socket = scope.root_nanbox(socket);
            let event = string_value("free");
            call_method(socket.get(), "emit", &[event]);
        }
    }
    undefined()
}

/// `createSocket`'s `oncreate`: the socket joins the Agent.
unsafe extern "C" fn on_create(
    closure: *const RawClosureHeader,
    _: JsThis,
    error: f64,
    socket: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    unsafe {
        let [agent, request, options, callback] = [0, 1, 2, 3]
            .map(|index| scope.root_nanbox(perry_ffi::closure_capture_f64(closure, index)));
        if truthy(error) {
            return call_value(callback.get(), JsThis::UNDEFINED, &[error]);
        }
        if net::socket_link(socket.get()).is_ok() {
            let key = net::own_get(options.get(), "_agentKey");
            let key = JsValue::from_bits(key.to_bits())
                .to_owned_string()
                .unwrap_or_default();
            pool::push(&agent, List::Sockets, &key, socket.get());
            pool::count(&agent, 1.0);
            pool::install_listeners(&agent, &socket, &options);
            client_turnloop::opened_for(socket.get(), request.get());
        }
        let args = [null(), socket.get()];
        call_value(callback.get(), JsThis::UNDEFINED, &args)
    }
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
        add_request(&agent, &req, &scope.root_nanbox(own), false);
    }
    undefined()
}

/// `agent.addRequest(req, own)`. `stock` is whether `getName` and
/// `createSocket` are the built-in ones.
unsafe fn add_request(agent: &Rooted, req: &Rooted, own: &Rooted, stock: bool) {
    let scope = TransientRootScope::enter();
    unsafe {
        let request = request_of(req.get());
        let merge = || scope.root_nanbox(merged(agent.get(), request, own.get()));
        let options = if request != 0 && names_alone(agent, request, stock) {
            None
        } else {
            Some(merge())
        };
        let key = match &options {
            Some(options) => key_of(agent, options),
            None => read_name(false, own.get()),
        };
        // An Agent may pass the request on to another one.
        if request != 0 && connection(request) != Connection::Waiting {
            return;
        }
        if stock {
            // The request got its Agent's handle when it was made.
            if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
                req.agent_key.clone_from(&key);
                req.pool_agent_bits = agent.get().to_bits();
            }
        } else {
            assign(agent, request, &key);
        }
        let queue = || {
            if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
                req.queued_options_merged = options.is_some();
                req.queued_options_bits = options.as_ref().unwrap_or(own).get().to_bits();
            }
        };
        if stock && pool::queue_unread(agent, &key, req.get()) {
            return queue();
        }
        pool::ensure(agent, List::Sockets, &key);
        let fifo = JsValue::from_bits(get(agent.get(), b"scheduling").to_bits())
            .to_owned_string()
            .as_deref()
            == Some("fifo");
        let mut unseen = stock;
        while let Some(socket) = pool::take(agent, List::Free, &key, fifo) {
            let socket = scope.root_nanbox(socket);
            if net::has_pending_read(socket.get())
                || request != 0
                    && !client_turnloop::usable(
                        request,
                        socket.get(),
                        options.as_ref().unwrap_or(own).get(),
                    )
            {
                // It can run the program, which can replace `reuseSocket`.
                call_method(socket.get(), "destroy", &[]);
                unseen = false;
                continue;
            }
            if unseen {
                reuse_socket(socket.get(), req.get());
            } else {
                call_method(agent.get(), "reuseSocket", &[socket.get(), req.get()]);
            }
            set_request_socket(agent, req.get(), socket.get());
            pool::push(agent, List::Sockets, &key, socket.get());
            return;
        }
        let open = pool::len(agent, List::Free, &key) + pool::len(agent, List::Sockets, &key);
        if open < pool::limit_of(agent, b"maxSockets")
            && pool::setting(agent, b"totalSocketCount") < pool::limit_of(agent, b"maxTotalSockets")
        {
            let callback = scope.root_nanbox(socket_callback(req.get(), agent.get()));
            let options = options.as_ref().unwrap_or(own);
            let args = [req.get(), options.get(), callback.get()];
            call_method(agent.get(), "createSocket", &args);
            return;
        }
        queue();
        pool::push(agent, List::Requests, &key, req.get());
    }
}

/// `request` runs on `agent`, under `key`.
unsafe fn assign(agent: &Rooted, request: Handle, key: &str) {
    let secure = is_secure(request);
    let handle = unsafe { request_agent::pool(agent.get(), if secure { "https" } else { "http" }) };
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request) {
        req.agent_handle = handle;
        req.agent_key = key.to_string();
        req.pool_agent_bits = agent.get().to_bits();
    }
}

fn is_secure(request: Handle) -> bool {
    get_handle::<ClientRequestHandle>(request).is_some_and(|req| req.url.starts_with("https:"))
}

/// `agent.getName(options)`.
unsafe fn key_of(agent: &Rooted, options: &Rooted) -> String {
    let get_name = unsafe { get(agent.get(), b"getName") };
    if is_code(get_name, proto_get_name as _) {
        return unsafe { read_name(false, options.get()) };
    }
    let name = unsafe { call_method(agent.get(), "getName", &[options.get()]) };
    JsValue::from_bits(name.to_bits())
        .to_owned_string()
        .unwrap_or_default()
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
        // Node's `req.timeout || this.options.timeout`; the request's already
        // is the Agent's when it set none.
        match get_handle::<ClientRequestHandle>(request).and_then(|req| req.timeout_ms) {
            Some(ms) if ms > 0 => runtime_set(options.get(), b"timeout", ms as f64),
            _ => {
                let timeout = options_timeout(&agent);
                if truthy(timeout) {
                    runtime_set(options.get(), b"timeout", timeout);
                }
            }
        }
        let key = key_of(&agent, &options);
        assign(&agent, request, &key);
        runtime_set(options.get(), b"_agentKey", string_value(&key));
        runtime_set(options.get(), b"encoding", null());
        let keep_alive = scope.root_nanbox(get(agent.get(), b"keepAlive"));
        if truthy(keep_alive.get()) {
            runtime_set(options.get(), b"keepAlive", keep_alive.get());
            let delay = scope.root_nanbox(get(agent.get(), b"keepAliveMsecs"));
            runtime_set(options.get(), b"keepAliveInitialDelay", delay.get());
        }
        let created = scope.root_addr(perry_ffi::alloc_closure(
            js_function_info!(on_create, 2; with_flags(FN_BUILTIN)),
            4,
        ) as Handle);
        let captures = [
            agent.get(),
            request_value(request),
            options.get(),
            callback.get(),
        ];
        for (index, value) in captures.into_iter().enumerate() {
            perry_ffi::set_closure_capture_f64(created.get() as _, index as u32, value);
        }
        let callback = scope.root_nanbox(once(handle_value(created.get())));
        let socket = if dials(&agent, &options, is_secure(request)) {
            let secure = is_secure(request);
            // Node's TLS client does not read it.
            let list = (!secure).then(|| perry_ext_net::block_list::option(options.get()));
            let list = list.flatten().map(|list| scope.root_nanbox(list));
            let socket = scope.root_nanbox(handle_value(allocate_agent_socket()));
            perry_ext_net::block_list::install(socket.get(), list.map(|list| list.get()));
            socket.get()
        } else {
            let args = [options.get(), callback.get()];
            call_method(agent.get(), "createConnection", &args)
        };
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
    options: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(this.as_f64());
    let socket = scope.root_nanbox(socket);
    let options = scope.root_nanbox(options);
    unsafe {
        let key = key_of(&agent, &options);
        remove_socket(&agent, &socket, &options, &key);
    }
    undefined()
}

/// `agent.removeSocket(socket, options)`, whose name is `key`.
unsafe fn remove_socket(agent: &Rooted, socket: &Rooted, options: &Rooted, key: &str) {
    let scope = TransientRootScope::enter();
    unsafe {
        let writable = truthy(runtime_get(socket.get(), b"writable"));
        pool::remove_listed(agent, List::Sockets, key, socket.get());
        if !writable {
            pool::remove_listed(agent, List::Free, key, socket.get());
        }
        let mut next = pool::first(agent, List::Requests, key).map(|req| (req, options.get()));
        if next.is_none() {
            // Only the first other origin that waits, and only while it has no
            // socket.
            next = pool::keys(agent, List::Requests)
                .first()
                .filter(|key| {
                    let sockets = pool::len(agent, List::Sockets, key);
                    sockets <= 0.0 || sockets.is_nan()
                })
                .and_then(|key| pool::first(agent, List::Requests, key))
                .map(|req| {
                    let options = get_handle::<ClientRequestHandle>(request_of(req))
                        .map_or(0, |req| req.queued_options_bits);
                    (req, f64::from_bits(options))
                });
        }
        let Some((req, options)) = next.filter(|(_, options)| truthy(*options)) else {
            return;
        };
        let req = scope.root_nanbox(req);
        let mut options = scope.root_nanbox(options);
        let request = request_of(req.get());
        let whole = get_handle_mut::<ClientRequestHandle>(request).is_none_or(|req| {
            req.queued_options_bits = 0;
            req.queued_options_merged
        });
        if !whole && !is_code(get(agent.get(), b"createSocket"), proto_create_socket as _) {
            options = scope.root_nanbox(merged(agent.get(), request, options.get()));
        }
        let callback = perry_ffi::alloc_closure(
            js_function_info!(socket_replaced, 2; with_flags(FN_BUILTIN)),
            1,
        );
        perry_ffi::set_closure_capture_f64(callback, 0, req.get());
        let args = [req.get(), options.get(), handle_value(callback as Handle)];
        call_method(agent.get(), "createSocket", &args);
    }
}

/// The `timeout` a server announced in its `Keep-Alive` header, in seconds.
fn announced_timeout(request: Handle) -> Option<f64> {
    let incoming = get_handle::<ClientRequestHandle>(request)?.incoming_handle;
    let response = get_handle::<crate::IncomingMessageHandle>(incoming)?;
    let (_, value) = response
        .headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("keep-alive"))?;
    let seconds = value.strip_prefix("timeout=")?;
    let digits = seconds.len()
        - seconds
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    seconds[..digits].parse().ok()
}

pub(super) unsafe extern "C" fn proto_keep_socket_alive(
    _: *const RawClosureHeader,
    this: JsThis,
    socket: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(this.as_f64());
    let socket = scope.root_nanbox(socket);
    bool_f64(unsafe { keep_socket_alive(&agent, &socket) })
}

unsafe fn keep_socket_alive(agent: &Rooted, socket: &Rooted) -> bool {
    let scope = TransientRootScope::enter();
    unsafe {
        let delay = get(agent.get(), b"keepAliveMsecs");
        call_method(socket.get(), "setKeepAlive", &[bool_f64(true), delay]);
        call_method(socket.get(), "unref", &[]);
        let own = scope.root_nanbox(options_timeout(agent));
        let mut timeout = if truthy(own.get()) {
            pool::number(own.get())
        } else {
            0.0
        };
        let mut keep = true;
        if let Some(seconds) = announced_timeout(request_of(pool::message(socket.get()))) {
            // The timer has to run out before the server closes.
            let buffer = pool::setting(agent, b"agentKeepAliveTimeoutBuffer");
            let announced = (seconds * 1000.0 - buffer).max(0.0);
            keep = announced != 0.0;
            if keep && announced < timeout {
                timeout = announced;
            }
        }
        if pool::number(runtime_get(socket.get(), b"timeout")) != timeout {
            call_method(socket.get(), "setTimeout", &[timeout]);
        }
        keep
    }
}

unsafe extern "C" fn proto_reuse_socket(
    _: *const RawClosureHeader,
    _: JsThis,
    socket: f64,
    req: f64,
) -> f64 {
    unsafe { reuse_socket(socket, req) };
    undefined()
}

unsafe fn reuse_socket(socket: f64, req: f64) {
    let scope = TransientRootScope::enter();
    let req = scope.root_nanbox(req);
    unsafe { call_method(socket, "ref", &[]) };
    if let Some(req) = get_handle_mut::<ClientRequestHandle>(request_of(req.get())) {
        req.reused_socket = true;
    }
}

unsafe extern "C" fn proto_get_name(_: *const RawClosureHeader, _: JsThis, options: f64) -> f64 {
    let name = unsafe { agent_name(false, options) };
    f64::from_bits(JsValue::from_string_ptr(name).bits())
}

unsafe extern "C" fn proto_destroy(_: *const RawClosureHeader, this: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(this.as_f64());
    if let Some(agent) = get_handle_mut::<AgentHandle>(request_agent::native(agent.get())) {
        agent.destroyed = true;
    }
    pool::destroy_all(&agent, List::Free);
    pool::destroy_all(&agent, List::Sockets);
    undefined()
}

// ------------------------------------------------------------------
// The constructor's listeners
// ------------------------------------------------------------------

/// Add the listeners Node's constructor adds to a new Agent.
pub(crate) unsafe fn listen(agent: f64) {
    let scope = TransientRootScope::enter();
    let agent = scope.root_nanbox(agent);
    let listener = |info| {
        let closure = perry_ffi::alloc_closure(info, 1);
        unsafe { perry_ffi::set_closure_capture_f64(closure, 0, agent.get()) };
        scope.root_nanbox(handle_value(closure as Handle))
    };
    let free = listener(js_function_info!(on_socket_free, 2; with_flags(FN_BUILTIN)));
    let added = listener(js_function_info!(on_new_listener, 1; with_flags(FN_BUILTIN)));
    for (event, listener) in [("free", free), ("newListener", added)] {
        let event = scope.root_nanbox(string_value(event));
        unsafe { call_method(agent.get(), "on", &[event.get(), listener.get()]) };
    }
}

/// Node starts to pass `keylog` on when the program first listens for it, and
/// stops watching for that. Here the transport asks whether anyone listens.
unsafe extern "C" fn on_new_listener(
    closure: *const RawClosureHeader,
    _: JsThis,
    name: f64,
) -> f64 {
    let name = JsValue::from_bits(name.to_bits()).to_owned_string();
    if name.as_deref() == Some("keylog") {
        let scope = TransientRootScope::enter();
        let listener = scope.root_nanbox(handle_value(closure as Handle));
        let agent = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
        let event = string_value("newListener");
        unsafe { call_method(agent.get(), "removeListener", &[event, listener.get()]) };
    }
    undefined()
}

/// The Agent's `free` listener: `socket` serves the next request of the queue,
/// waits for one in `freeSockets`, or closes.
unsafe extern "C" fn on_socket_free(
    closure: *const RawClosureHeader,
    _: JsThis,
    socket: f64,
    options: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let options = scope.root_nanbox(options);
    let agent = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    unsafe { socket_free(&agent, &socket, &options, false) }
}

/// What the listener does. `stock` is what [`frees_unseen`] says.
pub(super) unsafe fn socket_free(
    agent: &Rooted,
    socket: &Rooted,
    options: &Rooted,
    stock: bool,
) -> f64 {
    let scope = TransientRootScope::enter();
    unsafe {
        let key = if stock {
            read_name(false, options.get())
        } else {
            key_of(agent, options)
        };
        let destroy = || {
            call_method(socket.get(), "destroy", &[]);
            undefined()
        };
        if !truthy(runtime_get(socket.get(), b"writable")) {
            return destroy();
        }
        if let Some(next) = pool::first(agent, List::Requests, &key) {
            let request = request_of(next);
            let queued =
                get_handle::<ClientRequestHandle>(request).map_or(0, |req| req.queued_options_bits);
            if net::has_pending_read(socket.get())
                || request != 0
                    && !client_turnloop::usable(request, socket.get(), f64::from_bits(queued))
            {
                // Its close opens another one for the request.
                return destroy();
            }
            let next = pool::take(agent, List::Requests, &key, true);
            set_request_socket(agent, next.unwrap_or(undefined()), socket.get());
            return undefined();
        }
        let request = request_of(pool::message(socket.get()));
        if request == 0
            || !client_turnloop::kept(request, socket.get())
            || !truthy(get(agent.get(), b"keepAlive"))
        {
            return destroy();
        }
        let free = pool::len(agent, List::Free, &key);
        let open = free + pool::len(agent, List::Sockets, &key);
        if pool::setting(agent, b"totalSocketCount") > pool::limit_of(agent, b"maxTotalSockets")
            || open > pool::limit_of(agent, b"maxSockets")
            || free >= pool::limit_of(agent, b"maxFreeSockets")
            || !(if stock {
                keep_socket_alive(agent, socket)
            } else {
                truthy(call_method(agent.get(), "keepSocketAlive", &[socket.get()]))
            })
        {
            return destroy();
        }
        let parked = pool::ensure(agent, List::Free, &key).map(|entry| scope.root_nanbox(entry));
        pool::set_message(socket.get(), null());
        if stock {
            remove_socket(agent, socket, options, &key);
        } else {
            call_method(agent.get(), "removeSocket", &[socket.get(), options.get()]);
        }
        match parked {
            Some(entry) => pool::append(entry.get(), socket.get()),
            None => pool::push(agent, List::Free, &key, socket.get()),
        }
    }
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
