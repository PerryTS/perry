//! Bun-compatible `serve()` facade over Perry's native HTTP server.

use std::collections::HashMap;
use std::os::raw::c_int;
use std::sync::Mutex;

use perry_ffi::{
    alloc_null_proto_object, alloc_string, get_handle, register_handle, ErrorKind, GcRootVisitor,
    JsClosure, JsValue, RawClosureHeader, StringHeader, TransientRootScope, TransientRootedNanbox,
};

use crate::server::request::{handle_to_pointer_f64, IncomingMessage};
use crate::server::response::{response_socket, response_state, response_state_mut};
use crate::server::server::{
    finalize_or_park_request, js_node_http_server_close, js_node_http_server_close_all_connections,
    object_handle, synthesize_default_response_if_needed, with_base_server, with_base_server_mut,
    HttpPendingRequest, HttpServer,
};
use crate::server::turnloop_route as route;
use crate::server::types::{
    js_handle_clear_side_tables, js_promise_run_microtasks, js_value_is_closure,
    jsvalue_to_owned_string, read_string_header, PTR_MASK, TAG_NULL, TAG_UNDEFINED,
};

mod body_stream;
pub(crate) use body_stream::BodyStream;

#[repr(C)]
struct Promise {
    _opaque: [u8; 0],
}

// Standalone ext-http unit tests do not link the selected stdlib provider.
// The Perry integration test exercises the real cross-crate bridge.
#[cfg(test)]
unsafe fn js_bun_http_request_from_json(
    _snapshot_ptr: *const StringHeader,
    _body: *const u8,
    _body_len: usize,
    _signal: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

#[cfg(test)]
unsafe fn js_bun_http_response_snapshot_json(_response_handle: f64) -> *mut StringHeader {
    std::ptr::null_mut()
}

#[cfg(test)]
unsafe fn js_bun_http_response_body_error(_response_handle: f64) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

#[cfg(not(test))]
unsafe extern "C" {
    fn js_bun_http_request_from_json(
        snapshot_ptr: *const StringHeader,
        body: *const u8,
        body_len: usize,
        signal: f64,
    ) -> f64;
    fn js_bun_http_response_snapshot_json(response_handle: f64) -> *mut StringHeader;
    fn js_bun_http_response_body_error(response_handle: f64) -> f64;
}

unsafe extern "C" {
    fn js_value_is_promise(value: f64) -> i32;
    fn js_promise_state(ptr: *mut Promise) -> i32;
    fn js_promise_value(ptr: *mut Promise) -> f64;
    fn js_promise_reason(ptr: *mut Promise) -> f64;
    fn js_promise_resolved(value: f64) -> *mut Promise;
    fn js_promise_new() -> *mut Promise;
    fn js_promise_then(
        promise: *mut Promise,
        on_fulfilled: *mut RawClosureHeader,
        on_rejected: *mut RawClosureHeader,
    ) -> *mut Promise;
    fn js_abort_controller_new() -> *mut perry_ffi::ObjectHeader;
    fn js_abort_controller_signal(
        controller: *mut perry_ffi::ObjectHeader,
    ) -> *mut perry_ffi::ObjectHeader;
    fn js_abort_controller_abort_reason(controller: *mut perry_ffi::ObjectHeader, reason: f64);
    fn js_dom_exception_new(message: f64, name: f64) -> *mut perry_ffi::ObjectHeader;
    fn js_promise_resolve(promise: *mut Promise, value: f64);
    fn js_get_exception() -> f64;
    fn js_clear_exception();
    fn js_jsvalue_to_string(value: f64) -> *mut StringHeader;
    fn js_object_get_field_by_name(
        obj: *const perry_ffi::ObjectHeader,
        key: *const StringHeader,
    ) -> JsValue;
}

unsafe extern "C" {
    /// perry-runtime's runtime trap (`exception::js_trap_call`): pushes a
    /// handler entry, runs `body(ctx)` under the landing-pad shim, pops the
    /// entry. 0 = returned, 1 = a JS throw landed (value in the exception
    /// slot, not yet cleared). Nounwind on purpose: nothing unwinds out of it,
    /// and a `"C-unwind"` declaration would plant terminate pads in callers.
    fn js_trap_call(
        body: unsafe extern "C-unwind" fn(*mut core::ffi::c_void),
        ctx: *mut core::ffi::c_void,
    ) -> c_int;
}

#[derive(Clone, Copy)]
enum PromiseStage {
    Fetch,
    Error,
}

/// A fetch/error promise still settling, parked on its server
/// (`HttpServer::bun_promises`), whose scanner visits the request, response
/// and controller words and the promise.
pub(crate) struct PendingPromise {
    request: f64,
    response: f64,
    fetch_request: f64,
    controller: f64,
    promise: i64,
    stage: PromiseStage,
}

impl PendingPromise {
    pub(crate) fn scan(&mut self, visitor: &mut GcRootVisitor<'_>) {
        visitor.visit_nanbox_f64_slot(&mut self.request);
        visitor.visit_nanbox_f64_slot(&mut self.response);
        visitor.visit_nanbox_f64_slot(&mut self.controller);
        visitor.visit_i64_slot(&mut self.promise);
    }

    fn root(self, scope: &TransientRootScope) -> TakenPromise {
        let promise = JsValue::from_object_ptr(self.promise as *mut Promise);
        TakenPromise {
            request: scope.root_nanbox(self.request),
            response: scope.root_nanbox(self.response),
            fetch: FetchRequest {
                id: self.fetch_request,
                controller: scope.root_nanbox(self.controller),
            },
            promise: scope.root_nanbox(f64::from_bits(promise.bits())),
            stage: self.stage,
        }
    }
}

/// The Fetch `Request` a handler got, and the controller of its `signal`,
/// rooted in the caller's scope.
#[derive(Clone, Copy)]
struct FetchRequest {
    id: f64,
    controller: TransientRootedNanbox,
}

/// A [`PendingPromise`] taken off its server.
struct TakenPromise {
    request: TransientRootedNanbox,
    response: TransientRootedNanbox,
    fetch: FetchRequest,
    promise: TransientRootedNanbox,
    stage: PromiseStage,
}

struct ResponseSnapshot {
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// The body is a stream that has not ended; `body` is empty.
    streaming: bool,
}

impl ResponseSnapshot {
    fn from_json(json: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(json).ok()?;
        let status = value.get("status")?.as_u64()?.try_into().ok()?;
        let status_text = value.get("status_text")?.as_str()?.to_string();
        let headers = value
            .get("headers")?
            .as_array()?
            .iter()
            .map(|entry| {
                let pair = entry.as_array()?;
                Some((
                    pair.first()?.as_str()?.to_string(),
                    pair.get(1)?.as_str()?.to_string(),
                ))
            })
            .collect::<Option<Vec<_>>>()?;
        let body = value
            .get("body")?
            .as_array()?
            .iter()
            .map(|byte| byte.as_u64().and_then(|byte| byte.try_into().ok()))
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            status,
            status_text,
            headers,
            body,
            streaming: value.get("streaming")?.as_bool()?,
        })
    }
}

/// Bun's default `maxRequestBodySize`.
const DEFAULT_BODY_LIMIT: usize = 128 * 1024 * 1024;
/// Bun's default `idleTimeout`.
const DEFAULT_IDLE_TIMEOUT_MS: f64 = 10_000.0;

static REQUEST_IPS: std::sync::LazyLock<Mutex<HashMap<usize, (usize, String, u16)>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

pub(crate) struct ClosureCallResult {
    pub(crate) value: f64,
    pub(crate) thrown: Option<f64>,
}

/// Run `f` under the runtime's trap; `None` when a JS throw landed.
fn trap<R, F: FnOnce() -> R>(f: F) -> Option<R> {
    struct Ctx<F, R> {
        f: Option<F>,
        ret: Option<R>,
    }
    unsafe extern "C-unwind" fn invoke<F: FnOnce() -> R, R>(raw: *mut core::ffi::c_void) {
        let ctx = unsafe { &mut *(raw as *mut Ctx<F, R>) };
        let f = ctx.f.take().expect("trap shim invoked body twice");
        ctx.ret = Some(f());
    }
    let mut ctx = Ctx {
        f: Some(f),
        ret: None,
    };
    let rc = unsafe {
        js_trap_call(
            invoke::<F, R>,
            &mut ctx as *mut Ctx<_, R> as *mut core::ffi::c_void,
        )
    };
    if rc == 0 {
        Some(
            ctx.ret
                .take()
                .expect("trap shim returned without a body result"),
        )
    } else {
        None
    }
}

pub(crate) unsafe fn call_catching(f: impl FnOnce() -> f64) -> ClosureCallResult {
    unsafe {
        match trap(f) {
            Some(value) => ClosureCallResult {
                value,
                thrown: None,
            },
            None => {
                let exception = js_get_exception();
                js_clear_exception();
                ClosureCallResult {
                    value: f64::from_bits(TAG_UNDEFINED),
                    thrown: Some(exception),
                }
            }
        }
    }
}

pub(crate) fn is_bun_server(handle: i64) -> bool {
    get_handle::<HttpServer>(handle)
        .map(|server| server.is_bun_server)
        .unwrap_or(false)
}

fn field(options: &perry_ffi::TransientRootedNanbox, name: &str) -> JsValue {
    // Allocate the key first, then re-read the rooted options pointer: key
    // allocation may run a moving collection.
    let key = alloc_string(name);
    let object =
        JsValue::from_bits(options.get().to_bits()).as_pointer::<perry_ffi::ObjectHeader>();
    if object.is_null() {
        JsValue::UNDEFINED
    } else {
        unsafe { js_object_get_field_by_name(object, key.as_raw()) }
    }
}

fn field_is_present(options: &perry_ffi::TransientRootedNanbox, name: &str) -> bool {
    let value = field(options, name);
    !value.is_undefined() && !value.is_null() && value != JsValue::FALSE
}

/// `Bun.serve(options)` — create and synchronously bind an HTTP server.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_bun_serve(options: f64) -> i64 {
    unsafe {
        let options_value = JsValue::from_bits(options.to_bits());
        if !options_value.is_pointer() {
            perry_ffi::throw_with_code(
                "Bun.serve requires an options object",
                "ERR_INVALID_ARG_TYPE",
                ErrorKind::TypeError,
            );
        }

        let scope = TransientRootScope::enter();
        let options = scope.root_nanbox(options);
        if ["tls", "key", "cert", "ca"]
            .iter()
            .any(|name| field_is_present(&options, name))
        {
            perry_ffi::throw_with_code(
                "Bun.serve TLS options are not supported by Perry yet",
                "ERR_NOT_SUPPORTED",
                ErrorKind::Error,
            );
        }

        let fetch = scope.root_nanbox(f64::from_bits(field(&options, "fetch").bits()));
        if js_value_is_closure(fetch.get().to_bits() as i64) == 0 {
            perry_ffi::throw_with_code(
                "Bun.serve requires a fetch function",
                "ERR_INVALID_ARG_TYPE",
                ErrorKind::TypeError,
            );
        }
        let error = scope.root_nanbox(f64::from_bits(field(&options, "error").bits()));
        if !JsValue::from_bits(error.get().to_bits()).is_undefined()
            && js_value_is_closure(error.get().to_bits() as i64) == 0
        {
            perry_ffi::throw_with_code(
                "Bun.serve error must be a function",
                "ERR_INVALID_ARG_TYPE",
                ErrorKind::TypeError,
            );
        }

        let development = field(&options, "development");
        let idle_timeout = field(&options, "idleTimeout");
        let body_limit = field(&options, "maxRequestBodySize");
        let mut server = HttpServer::with_handler((fetch.get().to_bits() & PTR_MASK) as i64);
        server.is_bun_server = true;
        server.bun_error_handler = if js_value_is_closure(error.get().to_bits() as i64) != 0 {
            (error.get().to_bits() & PTR_MASK) as i64
        } else {
            0
        };
        server.bun_development = development.to_bool();
        // Time without body bytes, not for the whole request: see `Event::Body`
        // in `turnloop_serve::decode_step`.
        server.request_timeout = DEFAULT_IDLE_TIMEOUT_MS;
        server.bun_body_limit = Some(if body_limit.is_number() {
            body_limit.to_number().max(0.0) as usize
        } else {
            DEFAULT_BODY_LIMIT
        });
        if idle_timeout.is_number() {
            let seconds = idle_timeout.to_number();
            if seconds.is_finite() && seconds >= 0.0 {
                server.idle_timeout = seconds * 1_000.0;
                server.request_timeout = server.idle_timeout;
            }
        }

        crate::server::ensure_gc_scanner_registered();
        let handle = register_handle(server);
        let parsed = crate::server::types::parse_listen_values(std::iter::once(options.get()));
        crate::server::server::listen_http_server(handle, parsed);
        if !get_handle::<HttpServer>(handle)
            .map(|server| server.listening)
            .unwrap_or(false)
        {
            perry_ffi::drop_handle(handle);
            perry_ffi::throw_with_code(
                "Bun.serve failed to bind the requested address",
                "ERR_SERVER_NOT_RUNNING",
                ErrorKind::Error,
            );
        }
        handle
    }
}

fn fetch_request_id(request: f64) -> usize {
    (request.to_bits() & PTR_MASK) as usize
}

/// The head, body and peer of one request, copied out for the Fetch bridge.
struct RequestHead {
    url: String,
    method: String,
    raw_headers: Vec<(String, String)>,
    body: Vec<u8>,
    remote_address: String,
    remote_port: u16,
}

/// Copy a request's head. A server request is an ordinary `IncomingMessage`
/// object: its own `url`, `method` and `rawHeaders` hold the head (the native
/// copies are dropped at birth, `request_payload::alloc_parsed_request`), and
/// its native state, materialized on demand, holds the body and the peer
/// (#16579). A registry request (older direct callers) keeps all of it native.
fn request_head(request: f64) -> Option<RequestHead> {
    let handle = object_handle(request);
    if !crate::server::request_payload::is_request(handle) {
        let im = get_handle::<IncomingMessage>(handle)?;
        return Some(RequestHead {
            url: im.url.clone(),
            method: im.method.clone(),
            raw_headers: im.raw_headers.clone(),
            body: im.body_bytes.clone(),
            remote_address: im.remote_address.clone(),
            remote_port: im.remote_port,
        });
    }
    let scope = TransientRootScope::enter();
    let request = scope.root_nanbox(request);
    // `field` allocates its key and re-reads the rooted word.
    let url = jsvalue_to_owned_string(f64::from_bits(field(&request, "url").bits()))?;
    let method = jsvalue_to_owned_string(f64::from_bits(field(&request, "method").bits()))?;
    let raw = field(&request, "rawHeaders");
    let mut raw_headers = Vec::new();
    if raw.is_pointer() {
        // No allocation below: the array is read in place.
        let array = raw.as_pointer::<perry_ffi::ArrayHeader>();
        let len = unsafe { perry_ffi::js_array_length(array) };
        let text = |i: u32| {
            jsvalue_to_owned_string(f64::from_bits(
                unsafe { perry_ffi::js_array_get(array, i) }.bits(),
            ))
        };
        for i in (0..len.saturating_sub(1)).step_by(2) {
            if let (Some(name), Some(value)) = (text(i), text(i + 1)) {
                raw_headers.push((name, value));
            }
        }
    }
    // Materializing a lean request's state allocates: take the handle from
    // the rooted word afterwards, and copy what is needed at once.
    let im = unsafe { crate::server::request_payload::state(object_handle(request.get())) }?;
    Some(RequestHead {
        url,
        method,
        raw_headers,
        body: std::mem::take(&mut im.body_bytes),
        remote_address: im.remote_address.clone(),
        remote_port: im.remote_port,
    })
}

fn request_url(server_handle: i64, request: &RequestHead) -> String {
    if request.url.starts_with("http://") || request.url.starts_with("https://") {
        return request.url.clone();
    }
    let host = request
        .raw_headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("host"))
        .map(|(_, value)| value.clone());
    let authority = host.unwrap_or_else(|| {
        get_handle::<HttpServer>(server_handle)
            .map(|server| {
                let host = if server.bound_host.contains(':') && !server.bound_host.starts_with('[')
                {
                    format!("[{}]", server.bound_host)
                } else {
                    server.bound_host.clone()
                };
                format!("{}:{}", host, server.bound_port)
            })
            .unwrap_or_else(|| "127.0.0.1".to_string())
    });
    let path = if request.url.starts_with('/') {
        request.url.clone()
    } else {
        format!("/{}", request.url)
    };
    format!("http://{authority}{path}")
}

fn make_fetch_request(
    scope: &TransientRootScope,
    server_handle: i64,
    request: f64,
) -> Option<FetchRequest> {
    let request = request_head(request)?;
    let object = |ptr| f64::from_bits(JsValue::from_object_ptr(ptr).bits());
    let controller = scope.root_nanbox(object(unsafe { js_abort_controller_new() }));
    let signal = scope.root_nanbox(object(unsafe {
        js_abort_controller_signal(controller_ptr(&controller))
    }));
    let snapshot = serde_json::json!({
        "url": request_url(server_handle, &request),
        "method": request.method,
        "headers": request.raw_headers,
    });
    let json = serde_json::to_string(&snapshot).ok()?;
    let json = alloc_string(&json);
    let fetch_request = unsafe {
        js_bun_http_request_from_json(
            json.as_raw(),
            request.body.as_ptr(),
            request.body.len(),
            signal.get(),
        )
    };
    if JsValue::from_bits(fetch_request.to_bits()).is_undefined() {
        return None;
    }
    REQUEST_IPS.lock().ok()?.insert(
        fetch_request_id(fetch_request),
        (
            server_handle as usize,
            request.remote_address,
            request.remote_port,
        ),
    );
    Some(FetchRequest {
        id: fetch_request,
        controller,
    })
}

fn controller_ptr(controller: &TransientRootedNanbox) -> *mut perry_ffi::ObjectHeader {
    JsValue::from_bits(controller.get().to_bits()).as_pointer()
}

/// Abort `request.signal`: the connection closed before the response ended.
fn abort_request(controller: &TransientRootedNanbox) {
    if controller_ptr(controller).is_null() {
        return;
    }
    let scope = TransientRootScope::enter();
    let string = |text: &str| {
        scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(alloc_string(text).as_raw()).bits(),
        ))
    };
    let message = string("The connection was closed.");
    let name = string("AbortError");
    unsafe {
        let reason = js_dom_exception_new(message.get(), name.get());
        js_abort_controller_abort_reason(
            controller_ptr(controller),
            f64::from_bits(JsValue::from_object_ptr(reason).bits()),
        );
    }
}

/// No connection is left to answer on, as when the client left or
/// `stop(true)` ran.
fn exchange_is_gone(request: f64, response: f64) -> bool {
    // A request is a heap object (or, from older direct callers, a registry
    // entry): either is still alive while it is a request.
    let request = object_handle(request);
    if !crate::server::request_payload::is_request(request)
        && get_handle::<IncomingMessage>(request).is_none()
    {
        return true;
    }
    let response = object_handle(response);
    let Some(state) = response_state(response) else {
        return true;
    };
    state.turnloop.is_some_and(|(conn, _)| {
        let _scope = TransientRootScope::enter();
        !route::is_live(&conn.root(response_socket(response)))
    })
}

/// End an exchange that is gone. `answer` is what its handler returned: the
/// body of a `Response`, now or once a promise settles, has no reader left, so
/// it is cancelled. Bun calls no `error` handler for a rejection here.
fn give_up(fetch: &FetchRequest, answer: f64) {
    let scope = TransientRootScope::enter();
    let answer = scope.root_nanbox(answer);
    remove_request_ip(fetch.id);
    abort_request(&fetch.controller);
    if unsafe { js_value_is_promise(answer.get()) } == 0 {
        body_stream::discard(answer.get());
        return;
    }
    let reaction = |info| {
        let closure = perry_ffi::alloc_closure(info, 0);
        scope.root_addr(closure as i64)
    };
    let fulfilled =
        reaction(perry_ffi::js_function_info!(late_answer, 1; with_flags(perry_ffi::FN_BUILTIN)));
    let rejected =
        reaction(perry_ffi::js_function_info!(late_failure, 1; with_flags(perry_ffi::FN_BUILTIN)));
    unsafe {
        js_promise_then(
            JsValue::from_bits(answer.get().to_bits()).as_pointer::<Promise>() as *mut Promise,
            fulfilled.get() as *mut RawClosureHeader,
            rejected.get() as *mut RawClosureHeader,
        );
    }
}

unsafe extern "C" fn late_answer(
    _: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    answer: f64,
) -> f64 {
    body_stream::discard(answer);
    f64::from_bits(TAG_UNDEFINED)
}

unsafe extern "C" fn late_failure(
    _: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    _reason: f64,
) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn handler_for(server_handle: i64, error: bool) -> i64 {
    get_handle::<HttpServer>(server_handle)
        .map(|server| {
            if error {
                server.bun_error_handler
            } else {
                server.handler
            }
        })
        .unwrap_or(0)
}

fn invoke_fetch(server_handle: i64, request: f64) -> ClosureCallResult {
    let scope = TransientRootScope::enter();
    let handler = scope.root_addr(handler_for(server_handle, false));
    if handler.get() == 0 {
        return ClosureCallResult {
            value: f64::from_bits(TAG_UNDEFINED),
            thrown: Some(f64::from_bits(
                perry_ffi::error_value_with_code(
                    "Bun.serve fetch handler is unavailable",
                    "ERR_INVALID_STATE",
                    ErrorKind::Error,
                )
                .bits(),
            )),
        };
    }
    let closure = unsafe { JsClosure::from_raw(handler.get() as *const RawClosureHeader) };
    let server = handle_to_pointer_f64(server_handle);
    unsafe { call_catching(|| closure.call2(perry_ffi::JsThis::from_f64(server), request, server)) }
}

fn invoke_error(server_handle: i64, reason: f64) -> Option<ClosureCallResult> {
    let scope = TransientRootScope::enter();
    let reason = scope.root_nanbox(reason);
    let handler = scope.root_addr(handler_for(server_handle, true));
    if handler.get() == 0 {
        return None;
    }
    let closure = unsafe { JsClosure::from_raw(handler.get() as *const RawClosureHeader) };
    let server = handle_to_pointer_f64(server_handle);
    Some(unsafe {
        call_catching(|| closure.call1(perry_ffi::JsThis::from_f64(server), reason.get()))
    })
}

fn apply_response(
    server_handle: i64,
    response_handle: i64,
    fetch: &FetchRequest,
    value: f64,
) -> bool {
    let roots = TransientRootScope::enter();
    let response_root = roots.root_addr(response_handle);
    let value = roots.root_nanbox(value);
    let snapshot_ptr = unsafe { js_bun_http_response_snapshot_json(value.get()) };
    let Some(snapshot_json) = read_string_header(snapshot_ptr) else {
        return false;
    };
    let Some(snapshot) = ResponseSnapshot::from_json(&snapshot_json) else {
        return false;
    };
    let response_handle = response_root.get();
    let Some(response) = response_state_mut(response_handle) else {
        return false;
    };
    response.status_code = snapshot.status;
    response.status_message = (!snapshot.status_text.is_empty()).then_some(snapshot.status_text);
    response.native_headers.clear();
    response.native_header_value_lists.clear();
    response.raw_header_names.clear();
    response.header_order.clear();
    for (name, value) in snapshot.headers {
        let lower = name.to_ascii_lowercase();
        // Bun frames a stream itself, whatever length the program declared.
        if snapshot.streaming && matches!(&*lower, "content-length" | "transfer-encoding") {
            continue;
        }
        if let Some(previous) = response.native_headers.get(&lower).cloned() {
            response
                .native_header_value_lists
                .entry(lower.clone())
                .or_insert_with(|| vec![previous])
                .push(value.clone());
        } else {
            response.header_order.push(lower.clone());
            response.raw_header_names.insert(lower.clone(), name);
        }
        response.native_headers.insert(lower, value);
    }
    if snapshot.streaming {
        body_stream::start(
            server_handle,
            &response_root,
            &fetch.controller,
            value.get(),
        );
        return true;
    }
    response.buffered_body = snapshot.body;
    synthesize_default_response_if_needed(response_handle);
    true
}

fn remove_request_ip(fetch_request: f64) {
    if let Ok(mut ips) = REQUEST_IPS.lock() {
        ips.remove(&fetch_request_id(fetch_request));
    }
}

fn error_message(reason: f64) -> String {
    let scope = TransientRootScope::enter();
    let reason = scope.root_nanbox(reason);
    let ptr = unsafe { js_jsvalue_to_string(reason.get()) };
    read_string_header(ptr).unwrap_or_else(|| "Internal Server Error".to_string())
}

fn apply_default_error(response_handle: i64, reason: f64) {
    let roots = TransientRootScope::enter();
    let response_root = roots.root_addr(response_handle);
    let message = error_message(reason);
    let response_handle = response_root.get();
    if let Some(response) = response_state_mut(response_handle) {
        response.status_code = 500;
        response.native_headers.insert(
            "content-type".to_string(),
            "text/plain;charset=utf-8".to_string(),
        );
        response
            .raw_header_names
            .insert("content-type".to_string(), "Content-Type".to_string());
        response.header_order.push("content-type".to_string());
        response.buffered_body = message.into_bytes();
    }
    synthesize_default_response_if_needed(response_handle);
}

fn queue_promise(
    context: &HttpPendingRequest,
    fetch: &FetchRequest,
    promise: *mut Promise,
    stage: PromiseStage,
) {
    let entry = PendingPromise {
        request: context.request,
        response: context.response,
        fetch_request: fetch.id,
        controller: fetch.controller.get(),
        promise: promise as i64,
        stage,
    };
    match with_base_server_mut(context.server_handle, move |s| s.bun_promises.push(entry)) {
        Some(()) => {}
        None => {
            let roots = TransientRootScope::enter();
            let response = roots.root_nanbox(context.response);
            let reason = f64::from_bits(
                perry_ffi::error_value_with_code(
                    "Bun.serve promise queue is unavailable",
                    "ERR_INVALID_STATE",
                    ErrorKind::Error,
                )
                .bits(),
            );
            apply_default_error(object_handle(response.get()), reason);
            remove_request_ip(fetch.id);
        }
    }
}

fn settle_value(
    context: &mut HttpPendingRequest,
    fetch: &FetchRequest,
    value: f64,
    stage: PromiseStage,
) {
    if exchange_is_gone(context.request, context.response) {
        give_up(fetch, value);
        return;
    }
    let js_value = JsValue::from_bits(value.to_bits());
    if js_value.is_pointer() && unsafe { js_value_is_promise(value) } != 0 {
        let promise = js_value.as_pointer::<Promise>();
        if !promise.is_null() {
            match unsafe { js_promise_state(promise) } {
                1 => {
                    let value = unsafe { js_promise_value(promise) };
                    settle_value(context, fetch, value, stage);
                }
                2 => {
                    let reason = unsafe { js_promise_reason(promise) };
                    settle_failure(context, fetch, reason, stage);
                }
                _ => queue_promise(context, fetch, promise, stage),
            }
            return;
        }
    }

    // A body that fails while it is sent (a missing `Bun.file`) is an error
    // like a throw: Bun passes it to `error`, or answers 500 without one.
    // Building that error allocates.
    let roots = TransientRootScope::enter();
    let request = roots.root_nanbox(context.request);
    let response = roots.root_nanbox(context.response);
    let body_error = unsafe { js_bun_http_response_body_error(value) };
    context.request = request.get();
    context.response = response.get();
    if body_error.to_bits() != TAG_UNDEFINED {
        settle_failure(context, fetch, body_error, stage);
    } else if apply_response(
        context.server_handle,
        context.response_handle(),
        fetch,
        value,
    ) {
        remove_request_ip(fetch.id);
    } else {
        let reason = f64::from_bits(
            perry_ffi::error_value_with_code(
                "Bun.serve handlers must return a Response",
                "ERR_INVALID_RETURN_VALUE",
                ErrorKind::TypeError,
            )
            .bits(),
        );
        context.request = request.get();
        context.response = response.get();
        settle_failure(context, fetch, reason, stage);
    }
}

fn settle_failure(
    context: &mut HttpPendingRequest,
    fetch: &FetchRequest,
    reason: f64,
    stage: PromiseStage,
) {
    if exchange_is_gone(context.request, context.response) {
        give_up(fetch, f64::from_bits(TAG_UNDEFINED));
        return;
    }
    if matches!(stage, PromiseStage::Error) {
        apply_default_error(context.response_handle(), reason);
        remove_request_ip(fetch.id);
        return;
    }
    let roots = TransientRootScope::enter();
    let request = roots.root_nanbox(context.request);
    let response = roots.root_nanbox(context.response);
    let reason = roots.root_nanbox(reason);
    let call = invoke_error(context.server_handle, reason.get());
    context.request = request.get();
    context.response = response.get();
    match call {
        Some(ClosureCallResult {
            thrown: None,
            value,
        }) => settle_value(context, fetch, value, PromiseStage::Error),
        failed => {
            let reason = failed.and_then(|call| call.thrown).unwrap_or(reason.get());
            settle_failure(context, fetch, reason, PromiseStage::Error);
        }
    }
}

pub(crate) fn process_request(mut pending: HttpPendingRequest) {
    unsafe {
        js_handle_clear_side_tables(pending.request_handle());
        if crate::server::response::is_legacy_response_handle(pending.response_handle()) {
            js_handle_clear_side_tables(pending.response_handle());
        }
    }
    // Rooted for the dispatch; each JS step below writes the fresh word back.
    let exchange_roots = TransientRootScope::enter();
    let res_root = exchange_roots.root_nanbox(pending.response);
    let req_root = exchange_roots.root_nanbox(pending.request);
    let fetch = make_fetch_request(&exchange_roots, pending.server_handle, req_root.get());
    pending.request = req_root.get();
    pending.response = res_root.get();
    let Some(fetch) = fetch else {
        let reason = f64::from_bits(
            perry_ffi::error_value_with_code(
                "Bun.serve could not construct the Request",
                "ERR_INVALID_STATE",
                ErrorKind::Error,
            )
            .bits(),
        );
        pending.request = req_root.get();
        pending.response = res_root.get();
        settle_failure(
            &mut pending,
            &FetchRequest {
                id: f64::from_bits(TAG_UNDEFINED),
                controller: exchange_roots.root_nanbox(f64::from_bits(TAG_UNDEFINED)),
            },
            reason,
            PromiseStage::Fetch,
        );
        pending.request = req_root.get();
        pending.response = res_root.get();
        finalize_or_park_request(&pending);
        return;
    };

    let call = invoke_fetch(pending.server_handle, fetch.id);
    pending.request = req_root.get();
    pending.response = res_root.get();
    if let Some(reason) = call.thrown {
        settle_failure(&mut pending, &fetch, reason, PromiseStage::Fetch);
    } else {
        let scope = TransientRootScope::enter();
        let result = scope.root_nanbox(call.value);
        unsafe {
            js_promise_run_microtasks();
        }
        pending.request = req_root.get();
        pending.response = res_root.get();
        settle_value(&mut pending, &fetch, result.get(), PromiseStage::Fetch);
    }
    pending.request = req_root.get();
    pending.response = res_root.get();
    finalize_or_park_request(&pending);
}

/// Poll promise-returning fetch/error handlers without blocking the JS thread.
pub(crate) fn process_pending_promises() -> i32 {
    let roots = TransientRootScope::enter();
    let mut settled = Vec::new();
    let mut count = 0;
    for server in crate::server::server::owned_server_handles() {
        count += body_stream::pump(server);
        let mut index = 0;
        loop {
            let Some((request, response, promise)) = with_base_server(server, |s| {
                s.bun_promises
                    .get(index)
                    .map(|e| (e.request, e.response, e.promise))
            })
            .flatten() else {
                break;
            };
            let pending = unsafe { js_promise_state(promise as *mut Promise) } == 0;
            if pending && !exchange_is_gone(request, response) {
                index += 1;
            } else if let Some(Some(entry)) = with_base_server_mut(server, |s| {
                (index < s.bun_promises.len()).then(|| s.bun_promises.remove(index))
            }) {
                settled.push((server, entry.root(&roots)));
            }
        }
    }

    count += settled.len() as i32;
    // An entry settled before this one may have run JS.
    for (server_handle, entry) in settled {
        let mut context = HttpPendingRequest {
            exchange_slot: None,
            server_handle,
            request: entry.request.get(),
            response: entry.response.get(),
            route: None,
            skip_default_response: false,
            h2_stream_handle: 0,
            h2_stream_headers: Vec::new(),
            is_check_continue: false,
        };
        settle_value(&mut context, &entry.fetch, entry.promise.get(), entry.stage);
    }
    count
}

/// `server.requestIP(request)`.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_server_request_ip(server_handle: i64, request: f64) -> f64 {
    let Some((address, port)) = REQUEST_IPS.lock().ok().and_then(|ips| {
        ips.get(&fetch_request_id(request))
            .filter(|(owner, _, _)| *owner == server_handle as usize)
            .map(|(_, address, port)| (address.clone(), *port))
    }) else {
        return f64::from_bits(TAG_NULL);
    };
    let family = if address.contains(':') {
        "IPv6"
    } else {
        "IPv4"
    };
    let scope = TransientRootScope::enter();
    let address = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(alloc_string(&address).as_raw()).bits(),
    ));
    let family = scope.root_nanbox(f64::from_bits(
        JsValue::from_string_ptr(alloc_string(family).as_raw()).bits(),
    ));
    f64::from_bits(
        alloc_null_proto_object(&[
            ("address", JsValue::from_bits(address.get().to_bits())),
            ("port", JsValue::from_number(port as f64)),
            ("family", JsValue::from_bits(family.get().to_bits())),
        ])
        .bits(),
    )
}

fn cancel_pending_for_server(server_handle: i64) {
    let roots = TransientRootScope::enter();
    let entries: Vec<_> =
        with_base_server_mut(server_handle, |s| std::mem::take(&mut s.bun_promises))
            .unwrap_or_default()
            .into_iter()
            .map(|entry| entry.root(&roots))
            .collect();
    for entry in entries {
        give_up(&entry.fetch, entry.promise.get());
    }
}

/// The `'close'` callback of a `stop()`: settles its promise.
unsafe extern "C" fn stopped(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    unsafe {
        let promise = perry_ffi::closure_capture_f64(closure, 0);
        js_promise_resolve(
            JsValue::from_bits(promise.to_bits()).as_pointer::<Promise>() as *mut Promise,
            undefined,
        );
    }
    undefined
}

/// `server.stop(closeActiveConnections?)`. The promise settles once the last
/// connection has closed.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_bun_server_stop(server_handle: i64, close_active: f64) -> f64 {
    let state = with_base_server(server_handle, |s| {
        (s.listening, !s.deferred_close_cbs.is_empty())
    });
    let boxed = |promise: *mut Promise| f64::from_bits(JsValue::from_object_ptr(promise).bits());
    let scope = TransientRootScope::enter();
    unsafe {
        let promise = match state {
            Some((false, false)) | None => {
                scope.root_nanbox(boxed(js_promise_resolved(f64::from_bits(TAG_UNDEFINED))))
            }
            Some((listening, _)) => {
                let promise = scope.root_nanbox(boxed(js_promise_new()));
                let callback = perry_ffi::alloc_closure(
                    perry_ffi::js_function_info!(stopped, 0; with_flags(perry_ffi::FN_BUILTIN)),
                    1,
                );
                perry_ffi::set_closure_capture_f64(callback as *mut _, 0, promise.get());
                if listening {
                    js_node_http_server_close(server_handle, callback as i64);
                } else {
                    // An earlier `stop()` still waits for its connections.
                    let _ = with_base_server_mut(server_handle, |s| {
                        crate::server::server::deferred_events::register_close_callback(
                            s,
                            callback as i64,
                        )
                    });
                }
                promise
            }
        };
        if JsValue::from_bits(close_active.to_bits()).to_bool() {
            js_node_http_server_close_all_connections(server_handle);
            cancel_pending_for_server(server_handle);
            // The bodies it cut are cancelled before `stop()` returns.
            body_stream::pump(server_handle);
        }
        promise.get()
    }
}

pub(crate) fn hostname(handle: i64) -> Option<String> {
    get_handle::<HttpServer>(handle)
        .filter(|server| server.is_bun_server)
        .map(|server| server.bound_host.clone())
}

pub(crate) fn port(handle: i64) -> Option<u16> {
    get_handle::<HttpServer>(handle)
        .filter(|server| server.is_bun_server)
        .map(|server| server.bound_port)
}

pub(crate) fn development(handle: i64) -> Option<bool> {
    get_handle::<HttpServer>(handle)
        .filter(|server| server.is_bun_server)
        .map(|server| server.bun_development)
}
