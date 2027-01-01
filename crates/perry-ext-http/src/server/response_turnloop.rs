//! The turnloop half of `ServerResponse` (P5), plus the `Connection` /
//! `Keep-Alive` decision both transports share.
//!
//! Split out of `response.rs` so that file stays under the repository's
//! 2000-line-per-file lint cap; declared as a `#[path]` child module of
//! `response` so `use super::*` resolves the way it did inline.

use super::*;

unsafe extern "C" {
    fn js_array_is_array(value: f64) -> f64;
    fn js_math_imul(a: f64, b: f64) -> f64;
}

/// Whether an HTTP/1.x request keeps its connection: HTTP/1.0 only on request,
/// HTTP/1.1 unless it asks to close.
pub(crate) fn request_keeps_alive(wire_version: u8, connection: Option<&str>) -> bool {
    let has_token = |token: &str| {
        connection.is_some_and(|c| c.split(',').any(|t| t.trim().eq_ignore_ascii_case(token)))
    };
    if wire_version == 0 {
        has_token("keep-alive")
    } else {
        !has_token("close")
    }
}

impl ResponseShape {
    /// Inject Node-compatible default `Connection` / `Keep-Alive` headers
    /// (#2132). Node's HTTP/1.x server appends `Connection: keep-alive` plus
    /// `Keep-Alive: timeout=<keepAliveTimeout/1000>` whenever the connection
    /// is kept alive, and `Connection: close` otherwise, unless the handler
    /// already set a `Connection` header explicitly. HTTP/2 manages connection
    /// reuse at the protocol level, so it gets neither header.
    ///
    /// `wire_version` is 0 for HTTP/1.0, 1 for HTTP/1.1 and 2 for HTTP/2+,
    /// matching `turnloop_http::http1::Head::version` (which is 0 or 1) with 2
    /// reserved for the HTTP/2 path.
    ///
    /// # `keepAliveTimeout = 0`
    ///
    /// Node 26.5.1, measured: `keepAliveTimeout = 0` keeps the connection
    /// **alive** — the response carries `Connection: keep-alive` with **no**
    /// `Keep-Alive` header, and the server never closes the idle connection
    /// (still open after 2 s; a 300 ms timeout FINs at 1303 ms and a 1000 ms
    /// timeout at 2002 ms, i.e. `keepAliveTimeout + keepAliveTimeoutBuffer`,
    /// whose default is 1000 ms). Zero means "no timeout", not "no keep-alive".
    ///
    /// Reuse and timeout are separate decisions: reuse comes from the protocol
    /// version and the request's `Connection` tokens, and the timeout only
    /// decides whether a `Keep-Alive: timeout=N` header advertises one.
    pub fn apply_default_connection_headers_for(
        &mut self,
        wire_version: u8,
        req_connection: Option<&str>,
        keep_alive_timeout_ms: f64,
        max_requests: f64,
    ) {
        if self
            .headers
            .iter()
            .any(|(k, _)| k.eq_ignore_ascii_case("connection"))
        {
            return;
        }
        if wire_version >= 2 {
            return;
        }

        if !request_keeps_alive(wire_version, req_connection) {
            self.headers
                .push(("Connection".to_string(), "close".to_string()));
            return;
        }
        self.headers
            .push(("Connection".to_string(), "keep-alive".to_string()));
        if keep_alive_timeout_ms > 0.0 {
            let secs = (keep_alive_timeout_ms / 1000.0).floor().max(0.0) as u64;
            // Fast path: the `Keep-Alive: timeout=N` value is interned for the
            // timeouts servers commonly run with (Node's 5 s default, etc.), so
            // the per-response `format!` only fires for an unusual timeout. The
            // interned string equals `format!("timeout={}", secs)` exactly.
            let mut value = crate::server::response_fast::keep_alive_header_value(secs)
                .map(str::to_string)
                .unwrap_or_else(|| format!("timeout={}", secs));
            // node's `~~this._maxRequestsPerSocket`: `Math.imul` by one is ToInt32.
            let max = unsafe { js_math_imul(max_requests, 1.0) };
            if max > 0.0 {
                value.push_str(&format!(", max={max}"));
            }
            self.headers.push(("Keep-Alive".to_string(), value));
        }
    }
}

/// The `IncomingMessage` handle a response answers, read back after the
/// response's own borrow has ended.
pub(crate) fn req_handle_of(handle: i64) -> i64 {
    if let Some(req) = crate::server::response_payload::field(handle, b"req") {
        return crate::server::http_server::object_handle(req);
    }
    response_state(handle).map(|sr| sr.req_handle).unwrap_or(0)
}

/// Allocate the `ServerResponse` for a request the turnloop HTTP server
/// decoded (P5).
///
/// The handler runs on the thread that owns the connection, so `res.end()`
/// encodes and submits the write itself.
///
/// HTTP/2 stays a registry response in this step: its birth runs inside the
/// session table's lock (`turnloop_h2::stream::dispatch_request`), where a
/// heap birth may not allocate.
pub(crate) fn alloc_server_response_for_turnloop(conn_id: i64, seq: u64, req_handle: i64) -> i64 {
    alloc_h2_writer(conn_id, seq, req_handle, None)
}

pub(crate) fn alloc_h2_writer(
    conn_id: i64,
    seq: u64,
    req_handle: i64,
    client_stream: Option<i64>,
) -> i64 {
    let mut response = ServerResponse::new().with_request_handle(req_handle);
    if let Some(stream) = client_stream {
        response.headers_sent = true;
        response.turnloop_streaming = true;
        response.h2_stream = stream;
    } else {
        response.http2_compat = true;
        response.socket_value = crate::server::http2_server::socket_of_session(conn_id);
    }
    response.turnloop = Some((
        crate::server::turnloop_route::ResponseConnection::H2Session(conn_id),
        seq,
    ));
    register_handle(response)
}

/// The connection a response answers on and its request's sequence number.
pub(crate) type ResponseRoute = (crate::server::turnloop_route::ResponseConnection, u64);

/// The route of request `seq` on the live connection `socket`.
pub(crate) fn response_route(socket: f64, seq: u64) -> Option<ResponseRoute> {
    perry_ext_net::native_transport::snapshot(socket).map(|incarnation| {
        (
            crate::server::turnloop_route::ResponseConnection::Socket { incarnation },
            seq,
        )
    })
}

/// An HTTP/1 exchange's `ServerResponse`, born on node's ServerResponse
/// layout like `new ServerResponse(req)`, with its socket in the object's own
/// `socket` slot. Returns the object word. The birth allocates, so it runs
/// outside the connection borrow. node's `parserOnIncoming` then gives the
/// fresh response the server's `_maxRequestsPerSocket`.
pub(crate) fn alloc_http1_server_response_for_turnloop(
    socket: f64,
    seq: u64,
    req: f64,
    max_requests_per_socket: f64,
) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let response = birth_on_route(socket.get(), response_route(socket.get(), seq), req);
    let response = scope.root_nanbox(response);
    let handle = crate::server::http_server::object_handle(response.get());
    // A [[Set]]: a setter on the prototype runs program code.
    crate::server::response_payload::set_max_requests_per_socket(handle, max_requests_per_socket);
    keep_as_request(socket.get(), response.get());
    response.get()
}

/// node's `res.shouldKeepAlive = keepAlive`. The runtime's own constructor has
/// stored what the version says; the program's class can have stored anything.
fn keep_as_request(socket: f64, response: f64) {
    let id = perry_ext_net::native_transport::RootedSocket::new(socket);
    let response = crate::server::http_server::object_handle(response);
    if let Some((keep, by_version)) = crate::server::turnloop_serve::connection_wish(&id)
        && !(by_version && crate::server::response_lean::is_lean(response))
    {
        crate::server::response_payload::set_should_keep_alive(response, keep);
    }
}

fn birth_on_route(socket: f64, route: Option<ResponseRoute>, req: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    if let Some((crate::server::turnloop_route::ResponseConnection::Socket { .. }, seq)) = route {
        let req = scope.root_nanbox(req);
        let handle = crate::server::response_lean::birth(socket.get(), seq, req.get());
        if handle != 0 {
            return crate::server::request::handle_to_pointer_f64(handle);
        }
        return birth_native(socket.get(), route, req.get());
    }
    birth_native(socket.get(), route, req)
}

fn birth_native(socket: f64, route: Option<ResponseRoute>, req: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    // The request is the response's own `req` field (node's), read back by
    // [`req_handle_of`]: an object address the collector moves is never
    // kept in the native state.
    let mut state = ResponseState::new();
    state.turnloop = route;
    let handle = unsafe { crate::server::response_payload::alloc(state, req) };
    if handle == 0 {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let owner = scope.root_addr(handle);
    crate::server::response_payload::set(owner.get(), ResponseKey::Socket, socket.get());
    crate::server::request::handle_to_pointer_f64(owner.get())
}

/// The response an exchange hands to its listeners: an instance of the
/// server's `ServerResponse` option (node's `new server[kServerResponse](req,
/// options)`), else the native birth. A `node:http` server object queues its
/// socket as `response` ([`born_response`]); a registry server queues a born
/// response, whose connection an option instance takes over.
pub(crate) fn exchange_response(
    server_handle: i64,
    req: f64,
    response: f64,
    route: Option<ResponseRoute>,
) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let typed = crate::server::http_server::object::state(server_handle).is_some();
    let response = scope.root_nanbox(if typed {
        born_response(server_handle, req, response, route)
    } else {
        taken_over_response(server_handle, req, response)
    });
    // A server object's response listens after it has its limits.
    if !typed {
        listen_res_on_finish(response.get(), None);
    }
    response.get()
}

fn listen_res_on_finish(response: f64, listener: Option<f64>) {
    let handle = (response.to_bits() & PTR_MASK) as i64;
    if crate::server::response_payload::is_response(handle) {
        crate::server::response_payload::listen_res_on_finish(handle, listener);
    }
}

/// The one response of an exchange on a `node:http` server object.
fn born_response(server_handle: i64, req: f64, socket: f64, route: Option<ResponseRoute>) -> f64 {
    use crate::server::http_server::object;
    let scope = perry_ffi::TransientRootScope::enter();
    let req = scope.root_nanbox(req);
    let socket = scope.root_nanbox(socket);
    let owner = scope.root_nanbox(object::value(server_handle));
    let custom = object::message_class(&owner, true).and_then(|class| {
        let class = scope.root_nanbox(class);
        let reject = unsafe { perry_ffi::runtime_get(owner.get(), b"rejectNonStandardBodyWrites") };
        construct_option_class(class.get(), req.get(), socket.get(), reject)
    });
    let response = scope.root_nanbox(match custom {
        Some(custom) => {
            let custom = scope.root_nanbox(custom);
            connect_option_instance(custom.get(), socket.get(), route, 0);
            custom.get()
        }
        None => birth_on_route(socket.get(), route, req.get()),
    });
    response.get()
}

/// Give the exchange its server's limits as node's `parserOnIncoming` does.
/// Returns whether the request is past `maxRequestsPerSocket`. A throwing
/// accessor throws.
pub(crate) fn limit_exchange(server: f64, socket: f64, response: f64) -> bool {
    use crate::server::http_server::limits;
    unsafe extern "C" {
        fn js_node_http_response_copy_request_limit(limit: f64, response: f64);
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let server = scope.root_nanbox(server);
    let socket = scope.root_nanbox(socket);
    let response = scope.root_nanbox(response);
    let (limits, max) = limits::request_limits(&scope, &server);
    unsafe { js_node_http_response_copy_request_limit(max.get(), response.get()) };
    let listener = crate::server::http_server::object::response_finish_listener(server.get());
    listen_res_on_finish(response.get(), Some(listener));
    if !JsValue::from_bits(socket.get().to_bits()).is_pointer() {
        return false;
    }
    keep_as_request(socket.get(), response.get());
    let id = perry_ext_net::native_transport::RootedSocket::new(socket.get());
    crate::server::turnloop_serve::inactivity::begin(
        &id,
        crate::server::http_server::object_handle(server.get()),
        response.get(),
    );
    crate::server::turnloop_serve::begin_exchange(&id, &limits)
}

/// node's `new server[kServerResponse](req, { highWaterMark:
/// socket.writableHighWaterMark, rejectNonStandardBodyWrites:
/// server.rejectNonStandardBodyWrites })`. `None` when the instance carries
/// no response state.
fn construct_option_class(class: f64, req: f64, socket: f64, reject: f64) -> Option<f64> {
    unsafe extern "C-unwind" {
        fn js_new_function_construct(class: f64, args: *const f64, len: usize) -> f64;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let class = scope.root_nanbox(class);
    let req = scope.root_nanbox(req);
    let socket = scope.root_nanbox(socket);
    let reject = scope.root_nanbox(reject);
    let options = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    let high_water_mark =
        scope.root_nanbox(if JsValue::from_bits(socket.get().to_bits()).is_pointer() {
            unsafe { perry_ffi::runtime_get(socket.get(), b"writableHighWaterMark") }
        } else {
            f64::from_bits(TAG_UNDEFINED)
        });
    unsafe {
        perry_ffi::runtime_set(options.get(), b"highWaterMark", high_water_mark.get());
        perry_ffi::runtime_set(options.get(), b"rejectNonStandardBodyWrites", reject.get());
    }
    let args = [req.get(), options.get()];
    let custom = unsafe { js_new_function_construct(class.get(), args.as_ptr(), args.len()) };
    (JsValue::from_bits(custom.to_bits()).is_pointer()
        && crate::server::response_payload::is_response((custom.to_bits() & PTR_MASK) as i64))
    .then_some(custom)
}

/// Give a standalone option instance the exchange's connection.
fn connect_option_instance(
    custom: f64,
    socket: f64,
    route: Option<ResponseRoute>,
    req_handle: i64,
) {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(socket);
    let handle = (custom.to_bits() & PTR_MASK) as i64;
    if let Some(state) = response_state_mut(handle) {
        state.turnloop = route;
        state.req_handle = req_handle;
        state.standalone = false;
        state.standalone_req_method = None;
        state.send_date = true;
    }
    crate::server::response_payload::set(handle, ResponseKey::Socket, socket.get());
}

/// `response`, or an instance of a registry server's `ServerResponse` option
/// taking over its connection.
fn taken_over_response(server_handle: i64, req: f64, response: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let req = scope.root_nanbox(req);
    let response = scope.root_nanbox(response);
    let handle_of = |value: f64| (value.to_bits() & PTR_MASK) as i64;
    let Some((class, reject)) = crate::server::http_server::with_base_server(server_handle, |s| {
        (s.response_class, s.reject_non_standard_body_writes)
    })
    .filter(|(class, _)| class.to_bits() != TAG_UNDEFINED) else {
        return response.get();
    };
    let class = scope.root_nanbox(class);
    let socket = scope.root_nanbox(response_socket(handle_of(response.get())));
    let Some(custom) = construct_option_class(
        class.get(),
        req.get(),
        socket.get(),
        f64::from_bits(JsValue::from_bool(reject).bits()),
    ) else {
        return response.get();
    };
    let custom = scope.root_nanbox(custom);
    let Some((route, req_handle)) = response_state_mut(handle_of(response.get()))
        .map(|state| (state.turnloop.take(), state.req_handle))
    else {
        return response.get();
    };
    connect_option_instance(custom.get(), socket.get(), route, req_handle);
    if let Some(max_requests) =
        crate::server::response_payload::field(handle_of(response.get()), b"_maxRequestsPerSocket")
    {
        crate::server::response_payload::set_max_requests_per_socket(
            handle_of(custom.get()),
            max_requests,
        );
    }
    keep_as_request(socket.get(), custom.get());
    crate::server::response_payload::close(handle_of(response.get()));
    custom.get()
}

/// The stream `h2_id` of `session` is gone. `response` is the id it had, which
/// another response can have by now.
pub(crate) fn retire_h2(response: i64, session: i64, h2_id: u32) {
    use crate::server::turnloop_route::ResponseConnection::H2Session;
    let response = perry_ffi::get_handle_mut::<ServerResponse>(response);
    if let Some(response) = response.filter(|response| {
        matches!(response.turnloop, Some((H2Session(of), id)) if of == session && id == u64::from(h2_id))
    }) {
        response.h2_retired = true;
    }
}

/// True when a response's connection died under it (client disconnect /
/// server close), or its HTTP/2 stream did, which leaves the session open.
pub(crate) fn stream_receiver_gone(handle: i64) -> bool {
    if let Some(gone) = crate::server::response_lean::receiver_gone(handle) {
        return gone;
    }
    let Some(sr) = response_state(handle) else {
        return false;
    };
    match sr.turnloop {
        Some((conn, seq)) => {
            !crate::server::turnloop_route::is_live(&conn.root(response_socket(handle)), seq)
        }
        None => false,
    }
}

/// `res.writeContinue()` — acknowledge an `Expect: 100-continue` request.
///
/// #5080: nothing is automatic once a `'checkContinue'` listener has taken
/// the request over — that listener IS the decision — so the call reaches the
/// wire here.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_write_continue(handle: i64) {
    write_interim(handle, 100, 0);
}

/// Send the head of status 100 or 102, which the response's own must not
/// precede. `callback` runs once it is written. HTTP/2 answers whether it was
/// sent, and never throws for a sent head.
pub(crate) fn write_interim(handle: i64, status: u16, callback: i64) -> bool {
    write_information(handle, status, &[], callback)
}

/// [`write_interim`] with header fields, already checked.
pub(crate) fn write_information(
    handle: i64,
    status: u16,
    fields: &[(String, String)],
    callback: i64,
) -> bool {
    if response_state(handle).is_some_and(|sr| sr.http2_compat) {
        let route = response_state(handle).and_then(|sr| sr.turnloop);
        return route.is_some_and(|(conn, seq)| {
            let conn = conn.root(response_socket(handle));
            crate::server::turnloop_route::send_informational(&conn, seq, status, fields)
        });
    }
    if response_headers_sent(handle) {
        perry_ffi::throw_with_code(
            "Cannot write headers after they are sent to the client",
            "ERR_HTTP_HEADERS_SENT",
            perry_ffi::ErrorKind::Error,
        );
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let callback = scope.root_addr(callback);
    let mut notify = || handle_to_pointer_f64(callback.get());
    let notify = (callback.get() != 0).then_some(&mut notify as &mut dyn FnMut() -> f64);
    if let Some((conn, seq)) = response_state(handle).and_then(|sr| sr.turnloop) {
        let mut head = format!("HTTP/1.1 {status} {}\r\n", super::status_text(status));
        for (name, value) in fields {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str("\r\n");
        crate::server::turnloop_route::send_interim(
            &conn.root(response_socket(handle)),
            seq,
            &crate::latin1::encode(head),
            notify,
        );
    }
    true
}

/// `res.writeProcessing()` — emits an HTTP/1.1 102-Processing.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_write_processing(handle: i64) {
    write_interim(handle, 102, 0);
}

/// `res.writeInformation(status[, headers[, callback]])`: any 1xx head but 101.
pub(crate) fn write_information_checked(handle: i64, args: &[f64]) -> bool {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let arg = |index: usize| args.get(index).copied().unwrap_or(undefined);
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_addr(handle);
    let headers = scope.root_nanbox(arg(1));
    let callback = scope.root_addr(crate::server::http2_server::closure_arg(Some(arg(2))));
    if response_headers_sent(response.get()) {
        throw_headers_sent(response.get(), "write");
    }
    let status = JsValue::from_bits(arg(0).to_bits());
    if !status.is_number() {
        server_stream::throw_invalid_type("statusCode", "of type number", arg(0));
    }
    let status = status.to_number();
    if status.fract() != 0.0 {
        crate::agent::throw_out_of_range("statusCode", "an integer", status);
    }
    if !(100.0..=199.0).contains(&status) {
        crate::agent::throw_out_of_range("statusCode", ">= 100 && <= 199", status);
    }
    if status == 101.0 {
        throw_invalid_status(status);
    }
    let mut fields = Vec::new();
    let mut add = |name: f64, value: f64| {
        let value = scope.root_nanbox(value);
        let name = header_values::string(name);
        header_values::validate(0, &name, value.get());
        fields.push((name, header_values::string(value.get())));
    };
    let given = JsValue::from_bits(headers.get().to_bits());
    if given.is_undefined() || given.is_null() {
    } else if unsafe { js_array_is_array(headers.get()) }.to_bits() == TAG_TRUE {
        let at = |index| header_values::array_get(headers.get(), index);
        let count = header_values::array_len(headers.get());
        let pairs = count > 0 && unsafe { js_array_is_array(at(0)) }.to_bits() == TAG_TRUE;
        if !pairs && count % 2 != 0 {
            header_values::throw_invalid_argument(
                "The argument 'headers' is invalid.",
                headers.get(),
            );
        }
        for index in 0..if pairs { count } else { count / 2 } {
            if pairs {
                let pair = scope.root_nanbox(at(index));
                let name = scope.root_nanbox(header_values::array_get(pair.get(), 0));
                add(name.get(), header_values::array_get(pair.get(), 1));
            } else {
                add(at(2 * index), at(2 * index + 1));
            }
        }
    } else if !given.is_pointer() {
        server_stream::throw_invalid_type("headers", "of type object", headers.get());
    } else {
        let names = scope.root_nanbox(header_values::names(headers.get()));
        for index in 0..header_values::array_len(names.get()) {
            let name = scope.root_nanbox(header_values::array_get(names.get(), index));
            let text = header_values::string(name.get());
            let value =
                unsafe { js_get_property(headers.get(), text.as_ptr() as i64, text.len() as i64) };
            add(name.get(), value);
        }
    }
    write_information(response.get(), status as u16, &fields, callback.get())
}
