//! Standalone responses are ordinary objects; only Rust response data lives
//! in their payload. The hidden JS state owns sockets and callback arrays.
use super::response::ResponseState;
use super::types::{PTR_MASK, TAG_TRUE, TAG_UNDEFINED};
use perry_ffi::{JsValue, TransientRootScope, native_payload as payload, native_stream};
/// Response state tied to its connection.
impl perry_ffi::native_stream::Payload for ResponseState {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Foreign;
}
static VTABLE: native_stream::PayloadVTable = native_stream::payload_vtable::<ResponseState>(None);
static FAMILY: payload::PayloadFamily = payload::PayloadFamily::new::<ResponseState>(
    perry_ffi::native_class_ids::HTTP_SERVER_RESPONSE,
    "ServerResponse",
    false,
    &VTABLE,
);
unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_node_http_response_state_get(owner: f64) -> f64;
    fn js_node_http_response_state_set(owner: f64, state: f64);
    fn js_array_from_jsvalue(elements: *const u64, count: u32) -> *mut perry_ffi::ArrayHeader;
    fn js_node_http_server_response_create(proto: f64) -> f64;
    fn js_node_http_server_response_init(this: f64, req: f64);
    fn js_node_http_response_set_status(response: f64, code: f64, message: f64);
    fn js_node_http_response_store_header(response: f64, head: f64);
    fn js_node_http_response_set_content_length(response: f64, n: f64);
    fn js_node_http_response_mark_header_sent(response: f64);
    fn js_node_http_response_mark_ended(response: f64);
    fn js_node_http_response_mark_destroyed(response: f64, closed: bool);
    fn js_node_http_response_clear_send_date(response: f64);
    fn js_node_http_response_set_max_requests_per_socket(response: f64, n: f64);
    fn js_node_http_response_set_should_keep_alive(response: f64, keep: bool);
}
fn value(handle: i64) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}
/// Is `handle` a heap object carrying a response payload (open or closed):
/// a direct `new ServerResponse(req)` or the `this` of
/// `ServerResponse.call(this, req)` / `super(req)`.
pub(crate) fn is_response(handle: i64) -> bool {
    super::response_lean::is_lean(handle) || has_native_response(handle)
}
pub(super) fn has_native_response(handle: i64) -> bool {
    (handle as usize) >= perry_ffi::RECEIVER_HANDLE_FLOOR
        && payload::has_attached(value(handle), &VTABLE)
}
/// Attach a native state to a response born without one.
pub(crate) fn attach_state(handle: i64, state: ResponseState) -> bool {
    let bytes = retained_bytes(&state);
    unsafe { payload::attach(value(handle), &FAMILY, state, bytes) }
}
/// A response born on its layout with `state` as its private state and no
/// native payload: its object is its only state. 0 when the prototype was
/// written, so the birth left the layout. `socket` is stored after the array's
/// allocation, which may move it.
pub(crate) unsafe fn alloc_lean(state: &[u64], socket: f64, req: f64) -> i64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let req = scope.root_nanbox(req);
        let socket = scope.root_nanbox(socket);
        let state = js_array_from_jsvalue(state.as_ptr(), state.len() as u32);
        perry_ffi::js_array_set(
            state,
            Key::Socket as u32,
            JsValue::from_bits(socket.get().to_bits()),
        );
        let state = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(state.cast::<u8>()).bits(),
        ));
        let proto = payload::prototype(&FAMILY, "http");
        let owner = scope.root_nanbox(js_node_http_server_response_create(proto));
        js_node_http_response_state_set(owner.get(), state.get());
        if !super::response_lean::is_lean((owner.get().to_bits() & PTR_MASK) as i64) {
            return 0;
        }
        js_node_http_server_response_init(owner.get(), req.get());
        (owner.get().to_bits() & PTR_MASK) as i64
    }
}
pub(crate) unsafe fn state(handle: i64) -> Option<&'static mut ResponseState> {
    unsafe {
        if (handle as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
            return None;
        }
        if super::response_lean::is_lean(handle) {
            super::response_lean::materialize(handle);
        }
        payload::get_attached(value(handle), &VTABLE)
    }
}
/// `new ServerResponse(req)`: born on node's response layout, the native state
/// attached (its key is the layout's first), then node's constructor fields.
pub(crate) unsafe fn alloc(state: ResponseState, req: f64) -> i64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let req = scope.root_nanbox(req);
        let proto = payload::prototype(&FAMILY, "http");
        let owner = scope.root_nanbox(js_node_http_server_response_create(proto));
        let bytes = retained_bytes(&state);
        if !payload::attach(owner.get(), &FAMILY, state, bytes) {
            return 0;
        }
        js_node_http_server_response_init(owner.get(), req.get());
        (owner.get().to_bits() & PTR_MASK) as i64
    }
}
/// `ServerResponse.call(this, req)` / `super(req)`: node's constructor runs
/// on `this`, so the native state is attached to `this` itself and node's
/// fields are stored on it.
pub(crate) unsafe fn attach_to(this: f64, state: ResponseState, req: f64) -> bool {
    unsafe {
        let scope = TransientRootScope::enter();
        let this = scope.root_nanbox(this);
        let req = scope.root_nanbox(req);
        let bytes = retained_bytes(&state);
        if !payload::attach(this.get(), &FAMILY, state, bytes) {
            return false;
        }
        js_node_http_server_response_init(this.get(), req.get());
        true
    }
}
fn retained_bytes(s: &ResponseState) -> usize {
    std::mem::size_of::<ResponseState>()
        + s.buffered_body.capacity()
        + s.header_fields.as_ref().map_or(0, |f| f.retained_bytes())
        + s.committed_headers.as_ref().map_or(0, |headers| {
            headers.capacity() * std::mem::size_of::<(String, String)>()
                + headers
                    .iter()
                    .map(|(k, v)| k.capacity() + v.capacity())
                    .sum::<usize>()
        })
        + s.native_headers
            .iter()
            .map(|(k, v)| k.capacity() + v.capacity())
            .sum::<usize>()
        + s.native_header_value_lists
            .iter()
            .map(|(k, v)| {
                k.capacity()
                    + v.capacity() * std::mem::size_of::<String>()
                    + v.iter().map(String::capacity).sum::<usize>()
            })
            .sum::<usize>()
        + s.raw_header_names
            .iter()
            .map(|(k, v)| k.capacity() + v.capacity())
            .sum::<usize>()
        + s.header_order.capacity() * std::mem::size_of::<String>()
        + s.header_order.iter().map(String::capacity).sum::<usize>()
        + s.trailers
            .iter()
            .map(|(k, v)| k.capacity() + v.capacity())
            .sum::<usize>()
        + s.status_message.as_ref().map_or(0, String::capacity)
        + s.standalone_req_method.as_ref().map_or(0, String::capacity)
}
pub(crate) fn restate(handle: i64) {
    if let Some(s) = unsafe { state(handle) } {
        payload::set_external_bytes(value(handle), &VTABLE, retained_bytes(s));
    }
}
/// Fixed JS state slots in a private traced record: the edges only the
/// native side holds. node's own fields live on the response object.
#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Key {
    Socket,
    WriteCallbacks,
    /// `end(cb)` callbacks: run when the response finishes, or at its
    /// `close` when it never does (node's `kEndCallbacks`).
    EndCallbacks,
    /// Set when the response finished (node's `kWritableFinished`): the socket
    /// took the last chunk, so `'finish'` is being emitted.
    WritableFinished,
    /// Lowercase header directory retained when the native payload closes.
    HeaderNames,
    /// The connection's ordinal of the request this answers, while the
    /// response has no native state.
    Seq,
    /// The incarnation of the socket's handle the request arrived on, while
    /// the response has no native state: the program can reconnect a socket.
    Incarnation,
}
pub(crate) fn js_state(handle: i64) -> f64 {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let old = unsafe { js_node_http_response_state_get(owner.get()) };
    if old.to_bits() != TAG_UNDEFINED {
        return old;
    }
    let empty = [TAG_UNDEFINED; KEYS];
    let state = unsafe { js_array_from_jsvalue(empty.as_ptr(), empty.len() as u32) };
    let state = roots.root_nanbox(f64::from_bits(
        JsValue::from_object_ptr(state.cast::<u8>()).bits(),
    ));
    #[cfg(test)]
    if std::env::var_os("PERRY_TEST_HTTP_STATE_BY_NAME").is_some() {
        payload::own(owner.get(), "#<perry:native-payload-js-state>", state.get());
        return state.get();
    }
    unsafe { js_node_http_response_state_set(owner.get(), state.get()) };
    state.get()
}
/// Header values occupy the variable tail after the fixed private fields.
pub(crate) const HEADER_VALUES_START: u32 = KEYS as u32;
pub(crate) const KEYS: usize = Key::Incarnation as usize + 1;
pub(crate) fn existing_state(handle: i64) -> f64 {
    unsafe { js_node_http_response_state_get(value(handle)) }
}
pub(crate) fn store_state(handle: i64, state: f64) {
    unsafe { js_node_http_response_state_set(value(handle), state) };
}
/// Read the private array without creating it. This only reads data slots;
/// callers have already classified and rooted the response.
pub(crate) fn get_existing(handle: i64, key: Key) -> f64 {
    let state = existing_state(handle);
    if state.to_bits() == TAG_UNDEFINED {
        return state;
    }
    unsafe {
        f64::from_bits(
            perry_ffi::js_array_get(JsValue::from_bits(state.to_bits()).as_pointer(), key as u32)
                .bits(),
        )
    }
}
pub(crate) fn get(handle: i64, key: Key) -> f64 {
    let state = js_state(handle);
    unsafe {
        f64::from_bits(
            perry_ffi::js_array_get(
                (state.to_bits() & PTR_MASK) as *const perry_ffi::ArrayHeader,
                key as u32,
            )
            .bits(),
        )
    }
}
pub(crate) fn set(handle: i64, key: Key, v: f64) {
    let roots = TransientRootScope::enter();
    let v = roots.root_nanbox(v);
    let state = js_state(handle);
    unsafe {
        perry_ffi::js_array_set(
            (state.to_bits() & PTR_MASK) as *mut perry_ffi::ArrayHeader,
            key as u32,
            JsValue::from_bits(v.get().to_bits()),
        )
    };
}
pub(crate) fn push(handle: i64, key: Key, callback: i64) {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let cb = roots.root_nanbox(value(callback));
    let arr = append_callback(get(handle, key), cb.get());
    set((owner.get().to_bits() & PTR_MASK) as i64, key, arr);
}
fn append_callback(old: f64, cb: f64) -> f64 {
    let roots = TransientRootScope::enter();
    let cb = roots.root_nanbox(cb);
    let arr = if old.to_bits() == TAG_UNDEFINED {
        unsafe { perry_ffi::js_array_alloc(0) }
    } else {
        (old.to_bits() & PTR_MASK) as *mut perry_ffi::ArrayHeader
    };
    let arr = unsafe { perry_ffi::js_array_push(arr, JsValue::from_bits(cb.get().to_bits())) };
    f64::from_bits(JsValue::from_object_ptr(arr.cast::<u8>()).bits())
}
fn callback_values(arr: f64) -> Vec<i64> {
    if arr.to_bits() == TAG_UNDEFINED {
        return Vec::new();
    }
    let p = (arr.to_bits() & PTR_MASK) as *const perry_ffi::ArrayHeader;
    unsafe {
        (0..perry_ffi::js_array_length(p))
            .map(|i| (perry_ffi::js_array_get(p, i).bits() & PTR_MASK) as i64)
            .collect()
    }
}
pub(crate) fn callbacks(handle: i64, key: Key, take: bool) -> Vec<i64> {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let arr = roots.root_nanbox(get(handle, key));
    if take {
        set(
            (owner.get().to_bits() & PTR_MASK) as i64,
            key,
            f64::from_bits(TAG_UNDEFINED),
        );
    }
    callback_values(arr.get())
}
/// Keep the headers readable after the native memory is released (node keeps
/// them on the object); the object and its fields survive explicit release,
/// sweep is the backstop.
pub(crate) fn close(handle: i64) {
    if super::response_lean::is_lean(handle) {
        return;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    super::response::header_values::close_headers((owner.get().to_bits() & PTR_MASK) as i64);
    unsafe { payload::close_attached(owner.get(), &VTABLE) };
}
fn closed(handle: i64) -> bool {
    !super::response_lean::is_lean(handle)
        && is_response(handle)
        && unsafe { state(handle) }.is_none()
}

// ---------------------------------------------------------------------------
// A heap response's node fields. `new ServerResponse(req)` and the `this` of
// `ServerResponse.call(this, req)` carry node's instance fields themselves;
// the native side writes them where node does (`writeHead` -> `statusMessage`,
// `statusCode`, `_header`; the flush -> `_headerSent`; `end` -> `finished`;
// `destroy` -> `destroyed`) and reads the ones a program may write
// (`statusCode`, `statusMessage`, `sendDate`, `strictContentLength`) when the
// head is rendered, as node's `_implicitHeader`/`_storeHeader` do. Events go
// through the object's own `emit`.
// ---------------------------------------------------------------------------

/// `value[name]` of a heap response, `None` for a live server's numeric handle.
pub(crate) fn field(handle: i64, name: &'static [u8]) -> Option<f64> {
    is_response(handle).then(|| unsafe { perry_ffi::runtime_get(value(handle), name) })
}
/// [`field`] once the response's native memory is released.
pub(crate) fn closed_field(handle: i64, name: &'static [u8]) -> Option<f64> {
    if closed(handle) {
        field(handle, name)
    } else {
        None
    }
}
/// The program's own `res[name] = v` (a setter the program's store reached:
/// its value is the program's, modelled by that store) on a heap response;
/// false for a numeric handle. The runtime's own writes of the response's
/// keys go through the typed writers below.
pub(crate) fn program_set(handle: i64, name: &'static [u8], v: f64) -> bool {
    if !is_response(handle) {
        return false;
    }
    unsafe { perry_ffi::runtime_set(value(handle), name, v) };
    true
}
// The runtime's writes of the response layout's keys: perry-runtime's typed
// writers (`js_node_http_response_*`), each value of its key's declared type.
/// `this._contentLength = n` (node's `end`).
pub(crate) fn set_content_length(handle: i64, n: f64) {
    if is_response(handle) {
        unsafe { js_node_http_response_set_content_length(value(handle), n) };
    }
}
/// `this._headerSent = true` (node's first `_send`).
pub(crate) fn mark_header_sent(handle: i64) {
    if is_response(handle) {
        unsafe { js_node_http_response_mark_header_sent(value(handle)) };
    }
}
/// `this.destroyed = true` (node's `onServerResponseClose`).
pub(crate) fn mark_destroyed(handle: i64) {
    if is_response(handle) {
        unsafe { js_node_http_response_mark_destroyed(value(handle), false) };
    }
}
/// [`mark_destroyed`] with the `'close'` latch set, for a response no program
/// holds: there is nobody to emit it to.
pub(crate) fn mark_closed(handle: i64) {
    if is_response(handle) {
        unsafe { js_node_http_response_mark_destroyed(value(handle), true) };
    }
}
/// `this.sendDate = false` (node's `removeHeader('date')`).
pub(crate) fn clear_send_date(handle: i64) {
    if is_response(handle) {
        unsafe { js_node_http_response_clear_send_date(value(handle)) };
    }
}
/// `res._maxRequestsPerSocket = server.maxRequestsPerSocket`.
pub(crate) fn set_max_requests_per_socket(handle: i64, n: f64) {
    if is_response(handle) {
        unsafe { js_node_http_response_set_max_requests_per_socket(value(handle), n) };
    }
}
/// `res.shouldKeepAlive = keep`.
pub(crate) fn set_should_keep_alive(handle: i64, keep: bool) {
    if is_response(handle) {
        unsafe { js_node_http_response_set_should_keep_alive(value(handle), keep) };
    }
}
pub(crate) fn truthy(v: f64) -> bool {
    unsafe { js_is_truthy(v) != 0 }
}

fn string_value(text: &str) -> f64 {
    f64::from_bits(JsValue::from_string_ptr(perry_ffi::alloc_string(text).as_raw()).bits())
}
/// `res.on(event, cb)` / `res.once(...)` reached natively on a heap response:
/// node's emitter method of the object itself.
pub(crate) fn add_listener(handle: i64, method: &'static [u8], event: &str, callback: i64) -> f64 {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let cb = roots.root_nanbox(value(callback));
    let event = roots.root_nanbox(string_value(event));
    unsafe { perry_ffi::runtime_call(owner.get(), method, &[event.get(), cb.get()]) };
    owner.get()
}
/// node's `emitCloseNT`: `'close'` fires once, latched by `_closed`, on a
/// response marked `destroyed`.
pub(crate) fn emit_close(handle: i64) {
    // Each property operation can run JS and move the response: re-read it.
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let h = || (owner.get().to_bits() & PTR_MASK) as i64;
    if field(h(), b"_closed").is_some_and(truthy) {
        return;
    }
    unsafe { js_node_http_response_mark_destroyed(owner.get(), true) };
    emit(h(), "close");
}
/// `this.emit('finish')`.
pub(crate) fn emit_finish(handle: i64) {
    emit(handle, "finish");
}
fn dump_response_request(owner: f64) -> f64 {
    if JsValue::from_bits(owner.to_bits()).is_pointer() {
        let handle = (owner.to_bits() & PTR_MASK) as i64;
        if let Some(req) = field(handle, b"req") {
            let request = (req.to_bits() & PTR_MASK) as i64;
            if JsValue::from_bits(req.to_bits()).is_pointer()
                && super::request_payload::is_request(request)
            {
                let roots = TransientRootScope::enter();
                let response = roots.root_nanbox(owner);
                super::request_payload::dump_unread(request);
                super::turnloop_serve::inactivity::finished(response.get());
            }
        }
    }
    f64::from_bits(TAG_UNDEFINED)
}

extern "C" fn res_on_finish(
    closure: *const perry_ffi::RawClosureHeader,
    _this: perry_ffi::JsThis,
) -> f64 {
    dump_response_request(unsafe { perry_ffi::closure_capture_f64(closure, 0) })
}

extern "C" fn shared_finish(
    _closure: *const perry_ffi::RawClosureHeader,
    this: perry_ffi::JsThis,
) -> f64 {
    dump_response_request(this.as_f64())
}

pub(super) fn shared_res_on_finish_listener() -> f64 {
    let listener = perry_ffi::alloc_closure(perry_ffi::js_function_info!(shared_finish, 0), 0);
    f64::from_bits(JsValue::from_object_ptr(listener).bits())
}

/// `res.on('finish', resOnFinish)`, as node's server does before the program
/// sees the response.
pub(crate) fn listen_res_on_finish(handle: i64, listener: Option<f64>) {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let listener = roots.root_nanbox(match listener {
        Some(listener) => listener,
        None => {
            let listener =
                perry_ffi::alloc_closure(perry_ffi::js_function_info!(res_on_finish, 0), 1);
            unsafe { perry_ffi::set_closure_capture_f64(listener, 0, owner.get()) };
            f64::from_bits(JsValue::from_object_ptr(listener).bits())
        }
    });
    unsafe extern "C" {
        fn js_node_http_response_first_finish_listener(response: f64, listener: f64) -> bool;
    }
    if unsafe { js_node_http_response_first_finish_listener(owner.get(), listener.get()) } {
        return;
    }
    let event = roots.root_nanbox(string_value("finish"));
    unsafe { perry_ffi::runtime_call(owner.get(), b"on", &[event.get(), listener.get()]) };
}
/// Whether the response's `'close'` has fired.
pub(crate) fn close_emitted(handle: i64) -> bool {
    field(handle, b"_closed").is_some_and(truthy)
}
/// `this.emit(event)`, as node's response does.
pub(crate) fn emit(handle: i64, event: &str) {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let event = roots.root_nanbox(string_value(event));
    unsafe { perry_ffi::runtime_call(owner.get(), b"emit", &[event.get()]) };
}
/// The fields a program may have written, read into the native state before
/// the head is rendered (node reads them in `_implicitHeader` and
/// `_storeHeader`). Returns a `statusCode` that `writeHead` refuses.
pub(crate) fn sync_head_fields(handle: i64) -> Option<f64> {
    if !is_response(handle) {
        return None;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let get = |name: &'static [u8]| unsafe { perry_ffi::runtime_get(owner.get(), name) };
    let status = roots.root_nanbox(get(b"statusCode"));
    let code = super::response::status_code(status.get());
    if let Some(code) = code
        && !JsValue::from_bits(status.get().to_bits()).is_number()
    {
        // node's `this.statusCode = statusCode`: a later read converts nothing.
        unsafe { perry_ffi::runtime_set(owner.get(), b"statusCode", f64::from(code)) };
    }
    let message = JsValue::from_bits(get(b"statusMessage").to_bits()).to_owned_string();
    let send_date = truthy(get(b"sendDate"));
    let strict = truthy(get(b"strictContentLength"));
    let keep_alive = truthy(get(b"shouldKeepAlive"));
    if let Some(s) = unsafe { state((owner.get().to_bits() & PTR_MASK) as i64) } {
        if !s.header_committed {
            s.status_code = code.unwrap_or(s.status_code);
            s.status_message = message;
        }
        s.send_date = send_date;
        s.strict_content_length = strict;
        s.should_keep_alive = Some(keep_alive);
    }
    code.is_none().then(|| status.get())
}
/// Explicit writeHead supplies the status and reads its current message in
/// write_head_fields. Only the rendering options need synchronizing here.
pub(crate) fn sync_head_options(handle: i64) {
    if !is_response(handle) {
        return;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let send_date = truthy(unsafe { perry_ffi::runtime_get(owner.get(), b"sendDate") });
    let strict = truthy(unsafe { perry_ffi::runtime_get(owner.get(), b"strictContentLength") });
    let keep_alive = truthy(unsafe { perry_ffi::runtime_get(owner.get(), b"shouldKeepAlive") });
    if let Some(s) = unsafe { state((owner.get().to_bits() & PTR_MASK) as i64) } {
        s.send_date = send_date;
        s.strict_content_length = strict;
        s.should_keep_alive = Some(keep_alive);
    }
}
/// node's `writeHead(statusCode[, reason])` field writes: `statusMessage`
/// (the reason, or the current message, or the status text), then
/// `statusCode`.
pub(crate) fn write_head_fields(handle: i64, code: u16, reason: Option<String>) {
    if !is_response(handle) {
        return;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let message = match reason {
        Some(reason) => reason,
        None => {
            let current = unsafe { perry_ffi::runtime_get(owner.get(), b"statusMessage") };
            match JsValue::from_bits(current.to_bits()).to_owned_string() {
                Some(m) if !m.is_empty() => m,
                _ => super::response::status_text(code).to_string(),
            }
        }
    };
    let message_value = roots.root_nanbox(string_value(&message));
    let h = (owner.get().to_bits() & PTR_MASK) as i64;
    unsafe { js_node_http_response_set_status(owner.get(), code as f64, message_value.get()) };
    let valid = super::response::header_values::header_value_bytes_valid(message.as_bytes());
    if let Some(s) = unsafe { state(h) } {
        s.status_code = code;
        s.status_message = Some(message);
        if !valid {
            // No head is committed: each later attempt throws again, as in Node.
            s.header_committed = false;
            s.committed_headers = None;
        }
    }
    if !valid {
        perry_ffi::throw_with_code(
            "Invalid character in statusMessage",
            "ERR_INVALID_CHAR",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}
/// `this._header = head`: the head the response renders (node's
/// `_storeHeader`).
pub(crate) fn set_header_text(handle: i64, head: &[u8]) {
    if !is_response(handle) {
        return;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let text = roots.root_nanbox(string_value(&String::from_utf8_lossy(head)));
    unsafe { js_node_http_response_store_header(owner.get(), text.get()) };
}
/// The fields node's `end` and first `_send` write.
pub(crate) fn mark_ended(handle: i64) {
    if !is_response(handle) {
        return;
    }
    unsafe { js_node_http_response_mark_ended(value(handle)) };
}
/// node's `OutgoingMessage.destroy`: `destroyed`, then the socket's destroy
/// (whose `close` the response relays, see [`relay_socket_close`]).
pub(crate) fn destroy(handle: i64) -> bool {
    if !is_response(handle) {
        return false;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let h = |o: f64| (o.to_bits() & PTR_MASK) as i64;
    if field(h(owner.get()), b"destroyed").is_some_and(truthy) {
        return true;
    }
    unsafe { js_node_http_response_mark_destroyed(owner.get(), false) };
    let socket = roots.root_nanbox(get(h(owner.get()), Key::Socket));
    if JsValue::from_bits(socket.get().to_bits()).is_pointer() {
        unsafe { perry_ffi::runtime_call(socket.get(), b"destroy", &[]) };
    }
    true
}
extern "C" fn socket_close_relay(
    closure: *const perry_ffi::RawClosureHeader,
    _this: perry_ffi::JsThis,
) -> f64 {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure.cast(), 0) });
    let h = (owner.get().to_bits() & PTR_MASK) as i64;
    emit_close(h);
    run_end_callbacks((owner.get().to_bits() & PTR_MASK) as i64);
    f64::from_bits(TAG_UNDEFINED)
}
/// Whether every callback returned; a throw skips the ones after it.
fn run_end_callbacks(handle: i64) -> bool {
    let roots = TransientRootScope::enter();
    let cbs = roots.root_addrs(&callbacks(handle, Key::EndCallbacks, true));
    let undefined = f64::from_bits(TAG_UNDEFINED);
    cbs.iter()
        .all(|cb| super::response_end::call_program(undefined, cb.get(), || []))
}
/// node's `assignSocket`: the socket's `close` becomes the response's
/// (`onServerResponseClose`).
pub(crate) fn relay_socket_close(handle: i64, socket: f64) {
    if !is_response(handle) || !JsValue::from_bits(socket.to_bits()).is_pointer() {
        return;
    }
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let socket = roots.root_nanbox(socket);
    let relay = perry_ffi::alloc_closure(perry_ffi::js_function_info!(socket_close_relay, 0), 1);
    unsafe { perry_ffi::set_closure_capture_f64(relay, 0, owner.get()) };
    let relay = roots.root_nanbox(f64::from_bits(JsValue::from_object_ptr(relay).bits()));
    let event = roots.root_nanbox(string_value("close"));
    unsafe { perry_ffi::runtime_call(socket.get(), b"on", &[event.get(), relay.get()]) };
}
extern "C" fn flushed(
    closure: *const perry_ffi::RawClosureHeader,
    _this: perry_ffi::JsThis,
    error: f64,
) -> f64 {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure.cast(), 0) });
    let h = || (owner.get().to_bits() & PTR_MASK) as i64;
    // A response destroyed before its socket took the last chunk never
    // finishes; its callbacks run at its `close`.
    if field(h(), b"destroyed").is_some_and(truthy) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    // A write that failed never finished the response.
    let error = JsValue::from_bits(error.to_bits());
    if error.is_undefined() || error.is_null() {
        set(h(), Key::WritableFinished, f64::from_bits(TAG_TRUE));
    }
    if run_end_callbacks(h()) {
        emit_finish(h());
    }
    f64::from_bits(TAG_UNDEFINED)
}
/// The heap response's final socket write: node finishes (the queued write
/// callbacks, the end callback, then `finish`) when the socket has taken the
/// last chunk, and a destroyed response runs those callbacks at its `close`.
pub(crate) fn finish_on_flush(handle: i64, socket: f64, write_cbs: &[i64], end_cb: i64) {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    let socket = roots.root_nanbox(socket);
    let pending = roots.root_addrs(write_cbs);
    for cb in &pending {
        push(
            (owner.get().to_bits() & PTR_MASK) as i64,
            Key::EndCallbacks,
            cb.get(),
        );
    }
    if end_cb != 0 {
        push(
            (owner.get().to_bits() & PTR_MASK) as i64,
            Key::EndCallbacks,
            end_cb,
        );
    }
    let done = perry_ffi::alloc_closure(perry_ffi::js_function_info!(flushed, 1), 1);
    unsafe { perry_ffi::set_closure_capture_f64(done, 0, owner.get()) };
    let done = roots.root_nanbox(f64::from_bits(JsValue::from_object_ptr(done).bits()));
    let empty = roots.root_nanbox(string_value(""));
    unsafe { perry_ffi::runtime_call(socket.get(), b"write", &[empty.get(), done.get()]) };
}

#[cfg(test)]
#[path = "response_payload_tests.rs"]
mod tests;
