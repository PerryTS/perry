//! The turnloop half of `ServerResponse` (P5), plus the `Connection` /
//! `Keep-Alive` decision both transports share.
//!
//! Split out of `response.rs` so that file stays under the repository's
//! 2000-line-per-file lint cap; declared as a `#[path]` child module of
//! `response` so `use super::*` resolves the way it did inline.

use super::*;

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
    /// Perry used to fold the two decisions together — `should_keep_alive &&
    /// keep_alive_timeout_ms > 0.0` — so a server that disabled the timeout
    /// got `Connection: close` on every response and no connection reuse at
    /// all. They are now separate: the *reuse* decision comes from the
    /// protocol version and the request's `Connection` tokens, and the
    /// timeout only decides whether a `Keep-Alive: timeout=N` header advertises
    /// one.
    pub fn apply_default_connection_headers_for(
        &mut self,
        wire_version: u8,
        req_connection: Option<&str>,
        keep_alive_timeout_ms: f64,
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

        let conn_lower = req_connection.map(str::to_ascii_lowercase);
        let has_token = |tok: &str| {
            conn_lower
                .as_deref()
                .map(|c| c.split(',').any(|t| t.trim() == tok))
                .unwrap_or(false)
        };

        // HTTP/1.0 defaults to close (keep-alive only when explicitly
        // requested); HTTP/1.1 defaults to keep-alive unless asked to close.
        let should_keep_alive = if wire_version == 0 {
            has_token("keep-alive")
        } else {
            !has_token("close")
        };

        if !should_keep_alive {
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
            let value = crate::server::response_fast::keep_alive_header_value(secs)
                .map(str::to_string)
                .unwrap_or_else(|| format!("timeout={}", secs));
            self.headers.push(("Keep-Alive".to_string(), value));
        }
    }
}

/// The `IncomingMessage` handle a response answers, read back after the
/// response's own borrow has ended.
pub(crate) fn req_handle_of(handle: i64) -> i64 {
    if let Some(req) = crate::server::response_payload::field(handle, b"req") {
        return crate::server::server::object_handle(req);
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
    let mut response = ServerResponse::new().with_request_handle(req_handle);
    response.http2_compat = true;
    response.socket_value = crate::server::http2_server::socket_of_session(conn_id);
    response.turnloop = Some((
        crate::server::turnloop_route::ResponseConnection::H2Session(conn_id),
        seq,
    ));
    register_handle(response)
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
    let req = scope.root_nanbox(req);
    // The request is the response's own `req` field (node's), read back by
    // [`req_handle_of`]: an object address the collector moves is never
    // kept in the native state.
    let mut state = ResponseState::new();
    state.turnloop = perry_ext_net::native_transport::snapshot(socket.get()).map(|incarnation| {
        (
            crate::server::turnloop_route::ResponseConnection::Socket { incarnation },
            seq,
        )
    });
    let handle = unsafe { crate::server::response_payload::alloc(state, req.get()) };
    if handle == 0 {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let owner = scope.root_addr(handle);
    crate::server::response_payload::set(owner.get(), ResponseKey::Socket, socket.get());
    crate::server::response_payload::set_max_requests_per_socket(
        owner.get(),
        max_requests_per_socket,
    );
    crate::server::request::handle_to_pointer_f64(owner.get())
}

/// The response an exchange hands to its listeners: `response`, or an instance
/// of the server's `ServerResponse` option taking over its connection (node's
/// `new server[kServerResponse](req, options)`).
pub(crate) fn exchange_response(server_handle: i64, req: f64, response: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_nanbox(taken_over_response(server_handle, req, response));
    let handle = (response.get().to_bits() & PTR_MASK) as i64;
    if crate::server::response_payload::is_response(handle) {
        crate::server::response_payload::listen_res_on_finish(handle);
    }
    response.get()
}

fn taken_over_response(server_handle: i64, req: f64, response: f64) -> f64 {
    unsafe extern "C-unwind" {
        fn js_new_function_construct(class: f64, args: *const f64, len: usize) -> f64;
    }
    use crate::server::server::object;
    let scope = perry_ffi::TransientRootScope::enter();
    let req = scope.root_nanbox(req);
    let response = scope.root_nanbox(response);
    let owner = scope.root_nanbox(object::value(server_handle));
    let typed = object::state(server_handle).is_some();
    let class = if typed {
        object::message_class(&owner, true)
    } else {
        let class = crate::server::server::with_base_server(server_handle, |s| s.response_class)
            .unwrap_or(f64::from_bits(TAG_UNDEFINED));
        if class.to_bits() == TAG_UNDEFINED {
            return response.get();
        }
        class
    };
    let class = scope.root_nanbox(class);
    let handle_of = |value: f64| (value.to_bits() & PTR_MASK) as i64;
    // node: `new server[kServerResponse](req, { highWaterMark:
    // socket.writableHighWaterMark, rejectNonStandardBodyWrites:
    // server.rejectNonStandardBodyWrites })`.
    let options = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    let socket = scope.root_nanbox(response_socket(handle_of(response.get())));
    let high_water_mark =
        scope.root_nanbox(if JsValue::from_bits(socket.get().to_bits()).is_pointer() {
            unsafe { perry_ffi::runtime_get(socket.get(), b"writableHighWaterMark") }
        } else {
            f64::from_bits(TAG_UNDEFINED)
        });
    let reject = scope.root_nanbox(if typed {
        unsafe { perry_ffi::runtime_get(owner.get(), b"rejectNonStandardBodyWrites") }
    } else {
        let flag = crate::server::server::with_base_server(server_handle, |s| {
            s.reject_non_standard_body_writes
        })
        .unwrap_or(false);
        f64::from_bits(JsValue::from_bool(flag).bits())
    });
    unsafe {
        perry_ffi::runtime_set(options.get(), b"highWaterMark", high_water_mark.get());
        perry_ffi::runtime_set(options.get(), b"rejectNonStandardBodyWrites", reject.get());
    }
    let args = [req.get(), options.get()];
    let custom = scope
        .root_nanbox(unsafe { js_new_function_construct(class.get(), args.as_ptr(), args.len()) });
    if !JsValue::from_bits(custom.get().to_bits()).is_pointer()
        || !crate::server::response_payload::is_response(handle_of(custom.get()))
    {
        return response.get();
    }
    let Some(exchange) = response_state_mut(handle_of(response.get()))
        .map(|state| (state.turnloop.take(), state.req_handle))
    else {
        return response.get();
    };
    if let Some(state) = response_state_mut(handle_of(custom.get())) {
        (state.turnloop, state.req_handle) = exchange;
        state.standalone = false;
        state.standalone_req_method = None;
        state.send_date = true;
    }
    let socket = response_socket(handle_of(response.get()));
    crate::server::response_payload::set(handle_of(custom.get()), ResponseKey::Socket, socket);
    if typed {
        unsafe extern "C" {
            fn js_node_http_response_copy_request_limit(server: f64, response: f64);
        }
        unsafe { js_node_http_response_copy_request_limit(owner.get(), custom.get()) };
    } else if let Some(max_requests) =
        crate::server::response_payload::field(handle_of(response.get()), b"_maxRequestsPerSocket")
    {
        crate::server::response_payload::set_max_requests_per_socket(
            handle_of(custom.get()),
            max_requests,
        );
    }
    crate::server::response_payload::close(handle_of(response.get()));
    custom.get()
}

/// True when a response's connection died under it (client disconnect /
/// server close): the connection handle is gone.
pub(crate) fn stream_receiver_gone(handle: i64) -> bool {
    let Some(sr) = response_state(handle) else {
        return false;
    };
    match sr.turnloop {
        Some((conn, _)) => {
            !crate::server::turnloop_route::is_live(&conn.root(response_socket(handle)))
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
    if let Some((conn, seq)) = response_state(handle).and_then(|sr| sr.turnloop) {
        crate::server::turnloop_route::send_interim(
            &conn.root(response_socket(handle)),
            seq,
            b"HTTP/1.1 100 Continue\r\n\r\n",
        );
    }
}

/// `res.writeProcessing()` — emits an HTTP/1.1 102-Processing. Stub.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_write_processing(handle: i64) {
    if let Some((conn, seq)) = response_state(handle).and_then(|sr| sr.turnloop) {
        crate::server::turnloop_route::send_interim(
            &conn.root(response_socket(handle)),
            seq,
            b"HTTP/1.1 102 Processing\r\n\r\n",
        );
    }
}
