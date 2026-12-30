//! An HTTP/1 server request is an ordinary object born on
//! `IncomingMessage.prototype` with node's fields (`url`, `method`,
//! `rawHeaders`, `headers` built once through `_addHeaderLine`); its Rust
//! `IncomingMessage` rides along as the native payload for the transport
//! data no field carries (peer, TLS, the buffered body). The handle the
//! native side passes around is the object pointer.
use super::request::IncomingMessage;
pub(crate) use super::types::PTR_MASK;
use super::types::TAG_UNDEFINED;
use perry_ext_net::native_transport::RootedSocket;
use perry_ffi::{JsValue, TransientRootScope, native_payload as payload, native_stream};
/// Request state tied to its connection.
impl perry_ffi::native_stream::Payload for IncomingMessage {
    const RELEASE: perry_ffi::native_stream::ReleaseKind =
        perry_ffi::native_stream::ReleaseKind::Foreign;
}
static VTABLE: native_stream::PayloadVTable =
    native_stream::payload_vtable::<IncomingMessage>(None);
static FAMILY: payload::PayloadFamily = payload::PayloadFamily::new::<IncomingMessage>(
    perry_ffi::native_class_ids::HTTP_SERVER_INCOMING_MESSAGE,
    "IncomingMessage",
    false,
    &VTABLE,
);
unsafe extern "C" {
    fn js_array_alloc_with_length(length: u32) -> *mut perry_ffi::ArrayHeader;
    fn js_gc_enter_unsafe_zone();
    fn js_gc_exit_unsafe_zone();
    fn js_node_http_request_lean_flags(request: f64) -> f64;
    fn js_node_http_request_set_lean_flags(request: f64, flags: f64);
    fn js_node_http_incoming_message_create(proto: f64) -> f64;
    fn js_node_http_incoming_message_set_complete(this: f64);
    fn js_node_http_incoming_message_set_trailers(this: f64, raw: f64);
    fn js_node_http_incoming_message_set_dumped(this: f64);
    fn js_node_http_incoming_message_birth(
        this: f64,
        socket: f64,
        raw_headers: f64,
        major: f64,
        minor: f64,
        version: f64,
        url: f64,
        method: f64,
    ) -> f64;
    fn js_node_http_incoming_message_abort_signal(this: f64);
    fn js_node_http_incoming_message_init(this: f64, socket: f64);
    fn js_node_http_incoming_message_dump_unread(this: f64);
    fn js_run_native_callback_checkpoint() -> i32;
    fn js_node_http_incoming_message_parser_fields(
        this: f64,
        raw_headers: f64,
        major: f64,
        minor: f64,
        version: f64,
        url: f64,
        method: f64,
    ) -> f64;
}
unsafe extern "C-unwind" {
    fn js_new_function_construct(class: f64, args: *const f64, len: usize) -> f64;
}
pub(crate) fn value(handle: i64) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}
/// Is `handle` a heap request carrying its payload (open or closed).
pub(crate) fn is_request(handle: i64) -> bool {
    (handle as usize) >= perry_ffi::RECEIVER_HANDLE_FLOOR
        && (lean_flags(handle).is_some() || payload::has_attached(value(handle), &VTABLE))
}
/// What the connection decoded of a request, before it becomes an object.
pub(crate) struct ParsedRequest {
    pub(crate) method: String,
    pub(crate) url: String,
    pub(crate) raw_headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
    /// What came after a chunked body, for one that is not still arriving.
    pub(crate) trailers: Vec<(String, String)>,
    pub(crate) version: u8,
    /// The body is still arriving: the connection pushes the rest.
    pub(crate) body_open: bool,
}
/// The body was delivered.
const DELIVERED: u32 = 1;
/// The exchange is over.
const CLOSED: u32 = 2;
/// The flags of a request whose object is its only state; `None` when it has
/// a native one.
fn lean_flags(handle: i64) -> Option<u32> {
    if (handle as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
        return None;
    }
    let flags =
        JsValue::from_bits(unsafe { js_node_http_request_lean_flags(value(handle)) }.to_bits());
    (!flags.is_undefined()).then(|| flags.to_number() as u32)
}
pub(crate) fn is_lean(handle: i64) -> bool {
    lean_flags(handle).is_some()
}
/// Set `flag`; whether it was clear. `None` when the request has a native
/// state.
fn latch(handle: i64, flag: u32) -> Option<bool> {
    let flags = lean_flags(handle)?;
    if flags & flag == 0 {
        let word = JsValue::from_number(f64::from(flags | flag)).bits();
        unsafe { js_node_http_request_set_lean_flags(value(handle), f64::from_bits(word)) };
    }
    Some(flags & flag == 0)
}
pub(crate) fn latch_closed(handle: i64) -> Option<bool> {
    latch(handle, CLOSED)
}
/// Run `work` with collections held off: [`state`] reads as a plain accessor,
/// so its callers hold unrooted addresses while the attach allocates.
pub(super) fn holding_collection(work: impl FnOnce()) {
    struct Held;
    impl Drop for Held {
        fn drop(&mut self) {
            unsafe { js_gc_exit_unsafe_zone() };
        }
    }
    unsafe { js_gc_enter_unsafe_zone() };
    let _held = Held;
    work();
}
/// Give the request the native state the general path works on.
#[cold]
fn materialize(handle: i64, flags: u32) {
    let mut im = native_message(ParsedRequest {
        method: String::new(),
        url: String::new(),
        raw_headers: Vec::new(),
        body: Vec::new(),
        trailers: Vec::new(),
        version: 1,
        body_open: false,
    });
    im.data_emitted = flags & DELIVERED != 0;
    im.close_emitted = flags & CLOSED != 0;
    im.retired = im.close_emitted;
    holding_collection(|| {
        let socket = perry_ext_net::native_transport::own_get(value(handle), "socket");
        if let Some(peer) = perry_ext_net::native_transport::endpoint(socket, true) {
            (im.remote_address, im.remote_port) = (peer.address, peer.port);
        }
        let bytes = retained_bytes(&im);
        let _ = unsafe { payload::attach(value(handle), &FAMILY, im, bytes) };
    });
}
fn native_message(parsed: ParsedRequest) -> IncomingMessage {
    let mut im = IncomingMessage::new(
        parsed.method,
        parsed.url,
        Default::default(),
        parsed.raw_headers,
        parsed.body,
        String::new(),
        0,
    );
    im.http_version = version_text(parsed.version).to_string();
    im.body_open = parsed.body_open;
    im.raw_trailers = parsed.trailers;
    im
}
fn version_text(version: u8) -> &'static str {
    if version == 0 { "1.0" } else { "1.1" }
}
pub(crate) unsafe fn state(handle: i64) -> Option<&'static mut IncomingMessage> {
    unsafe {
        if (handle as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
            return None;
        }
        if let Some(flags) = lean_flags(handle) {
            materialize(handle, flags);
        }
        payload::get_attached(value(handle), &VTABLE)
    }
}
fn string_value(text: &str) -> f64 {
    f64::from_bits(JsValue::from_string_ptr(perry_ffi::alloc_string(text).as_raw()).bits())
}
/// node's flat `[name, value, ...]` list of header lines.
fn raw_lines(
    roots: &TransientRootScope,
    lines: &[(String, String)],
) -> perry_ffi::TransientRootedNanbox {
    let length = u32::try_from(lines.len().saturating_mul(2)).unwrap_or(u32::MAX);
    let array = unsafe { js_array_alloc_with_length(length) };
    let raw = roots.root_nanbox(f64::from_bits(JsValue::from_object_ptr(array).bits()));
    // The hole-filled array is safe to scan while each string is allocated.
    // Reload it after allocation; the private in-bounds store cannot grow it.
    for (index, text) in lines.iter().flat_map(|(k, v)| [k, v]).enumerate() {
        let word = JsValue::from_bits(string_value(text).to_bits());
        let array = JsValue::from_bits(raw.get().to_bits()).as_pointer::<perry_ffi::ArrayHeader>();
        unsafe { perry_ffi::js_array_set(array, index as u32, word) };
    }
    raw
}
/// node's parser: `new server[kIncomingMessage](socket)`, then the head's
/// fields. With no `IncomingMessage` option (`class` undefined) the realm
/// constructor's construct is the birth on the request layout, the payload,
/// then node's constructor and fields in one pass. With the option, the
/// class is constructed as node does (its `super(socket)` attaches a
/// standalone payload before node's constructor runs, [`construct_this`]),
/// the server's message state then replaces the standalone one, and the
/// parser's fields are [[Set]]s. Returns the object word. Allocates and runs
/// program code: the caller holds no borrow and roots what it keeps.
pub(crate) unsafe fn alloc_parsed_request(
    mut parsed: ParsedRequest,
    socket: f64,
    class: Option<f64>,
    peer: impl FnOnce() -> (String, u16),
) -> f64 {
    unsafe {
        let roots = TransientRootScope::enter();
        let socket = roots.root_nanbox(socket);
        let class = class.map(|v| roots.root_nanbox(v));
        let raw = raw_lines(&roots, &parsed.raw_headers);
        let (major, minor) = (1.0, f64::from(parsed.version.min(1)));
        let version = roots.root_nanbox(string_value(version_text(parsed.version)));
        let url = roots.root_nanbox(string_value(&parsed.url));
        let method = roots.root_nanbox(string_value(&parsed.method));
        // The object's own fields hold the head from here on.
        parsed.raw_headers = Vec::new();
        parsed.url = String::new();
        parsed.method = String::new();
        // Only a request whose body was whole, and empty, at its head is
        // lean: a body still arriving needs the native state it is fed through.
        let whole = parsed.body.is_empty() && parsed.trailers.is_empty() && !parsed.body_open;
        if class.is_none() && whole {
            let owner = roots.root_nanbox(js_node_http_incoming_message_create(f64::from_bits(
                TAG_UNDEFINED,
            )));
            js_node_http_incoming_message_birth(
                owner.get(),
                socket.get(),
                raw.get(),
                major,
                minor,
                version.get(),
                url.get(),
                method.get(),
            );
            let handle = (owner.get().to_bits() & PTR_MASK) as i64;
            js_node_http_request_set_lean_flags(
                owner.get(),
                f64::from_bits(JsValue::from_number(0.0).bits()),
            );
            if !is_lean(handle) {
                materialize(handle, 0);
            }
            return owner.get();
        }
        let mut im = native_message(parsed);
        (im.remote_address, im.remote_port) = peer();
        if let Some(class) = class {
            let args = [socket.get()];
            let custom = roots.root_nanbox(js_new_function_construct(
                class.get(),
                args.as_ptr(),
                args.len(),
            ));
            let handle = (custom.get().to_bits() & PTR_MASK) as i64;
            if is_request(handle) {
                if let Some(state) = state(handle) {
                    *state = im;
                }
            } else if JsValue::from_bits(custom.get().to_bits()).is_pointer() {
                let bytes = retained_bytes(&im);
                let _ = payload::attach(custom.get(), &FAMILY, im, bytes);
            }
            return js_node_http_incoming_message_parser_fields(
                custom.get(),
                raw.get(),
                major,
                minor,
                version.get(),
                url.get(),
                method.get(),
            );
        }
        let owner = roots.root_nanbox(js_node_http_incoming_message_create(f64::from_bits(
            TAG_UNDEFINED,
        )));
        let bytes = retained_bytes(&im);
        if !payload::attach(owner.get(), &FAMILY, im, bytes) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        js_node_http_incoming_message_birth(
            owner.get(),
            socket.get(),
            raw.get(),
            major,
            minor,
            version.get(),
            url.get(),
            method.get(),
        );
        owner.get()
    }
}
/// `new IncomingMessage(socket)` with no connection: the object on
/// `IncomingMessage.prototype`, the payload, then node's constructor.
/// Returns the object word (undefined when the payload cannot attach).
pub(crate) unsafe fn standalone(im: IncomingMessage, socket: f64) -> f64 {
    unsafe {
        let roots = TransientRootScope::enter();
        let socket = roots.root_nanbox(socket);
        let owner = roots.root_nanbox(js_node_http_incoming_message_create(f64::from_bits(
            TAG_UNDEFINED,
        )));
        let bytes = retained_bytes(&im);
        if !payload::attach(owner.get(), &FAMILY, im, bytes) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        js_node_http_incoming_message_init(owner.get(), socket.get());
        owner.get()
    }
}
/// `IncomingMessage.call(this, socket)` / `super(socket)`: a receiver with
/// no message state gets a standalone one (as `new IncomingMessage(socket)`)
/// before node's constructor runs on it, so a constructed option class is a
/// request like the realm constructor's. Returns the receiver word.
pub(crate) unsafe fn construct_this(this: f64, socket: f64) -> f64 {
    unsafe {
        let roots = TransientRootScope::enter();
        let this = roots.root_nanbox(this);
        let socket = roots.root_nanbox(socket);
        let handle = (this.get().to_bits() & PTR_MASK) as i64;
        if JsValue::from_bits(this.get().to_bits()).is_pointer() && !is_request(handle) {
            let im = super::request::standalone_message();
            let bytes = retained_bytes(&im);
            let _ = payload::attach(this.get(), &FAMILY, im, bytes);
        }
        js_node_http_incoming_message_init(this.get(), socket.get());
        this.get()
    }
}
fn retained_bytes(im: &IncomingMessage) -> usize {
    std::mem::size_of::<IncomingMessage>()
        + im.method.capacity()
        + im.url.capacity()
        + im.body_bytes.capacity()
        + im.raw_headers
            .iter()
            .map(|(k, v)| k.capacity() + v.capacity())
            .sum::<usize>()
        + im.headers
            .iter()
            .map(|(k, v)| k.capacity() + v.capacity())
            .sum::<usize>()
}
fn truthy(v: f64) -> bool {
    super::response_payload::truthy(v)
}
/// The body as node's parser delivers it once the handler has run
/// (`parserOnBody` then `parserOnMessageComplete`): `push(body)` when there
/// is one, `complete = true`, `push(null)`. A body still arriving is pushed
/// by its connection instead ([`push_body`]).
pub(crate) fn deliver_body(handle: i64, connection: Option<&RootedSocket>) {
    if (handle as usize) < perry_ffi::RECEIVER_HANDLE_FLOOR {
        return;
    }
    // Once per request (`data_emitted` latches the delivery).
    let (body, trailers, open) = match latch(handle, DELIVERED) {
        Some(false) => return,
        // A lean request's body was complete, and empty, at dispatch.
        Some(true) => (Vec::new(), Vec::new(), false),
        None => {
            // SAFETY: the vtable admits only a live IncomingMessage. The
            // borrow ends before the body buffer is allocated or pushed.
            match unsafe { payload::get_attached::<IncomingMessage>(value(handle), &VTABLE) } {
                Some(im) if !im.data_emitted => {
                    im.data_emitted = true;
                    let trailers = std::mem::take(&mut im.raw_trailers);
                    (std::mem::take(&mut im.body_bytes), trailers, im.body_open)
                }
                _ => return,
            }
        }
    };
    if open {
        let roots = TransientRootScope::enter();
        let owner = roots.root_nanbox(value(handle));
        if let Some(id) = connection {
            super::turnloop_serve::flush_body_of(id, owner.get());
        }
        return;
    }
    push_body(handle, &body, Some(&trailers), connection);
}
/// Whether the request `handle` may receive pushed body bytes: it was
/// dispatched and [`deliver_body`] ran.
pub(crate) fn takes_body(handle: i64) -> bool {
    is_request(handle) && unsafe { state(handle) }.is_some_and(|im| im.data_emitted)
}
/// node's `parserOnBody` / `parserOnMessageComplete` on a heap request:
/// The message of a request that takes its connection over: no body follows.
pub(crate) fn complete(handle: i64) {
    if is_request(handle) {
        unsafe {
            js_node_http_incoming_message_set_complete(super::request::handle_to_pointer_f64(
                handle,
            ))
        };
    } else if let Some(im) = perry_ffi::get_handle_mut::<IncomingMessage>(handle) {
        im.complete = true;
    }
}

/// `push(bytes)` when there are any, then on `end`, which has the trailers,
/// `complete = true` and `push(null)`. Returns whether the stream wants more (its buffer is below
/// the high-water mark once the microtasks the push queued have run), which
/// is node's `readStop` decision. A throwing listener stops the parser of
/// `connection`, which the program cannot replace as it can `req.socket`.
pub(crate) fn push_body(
    handle: i64,
    bytes: &[u8],
    end: Option<&[(String, String)]>,
    connection: Option<&RootedSocket>,
) -> bool {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    // node's `parserOnBody` drops the body of a dumped request: `_dump()` took
    // its `'data'` listeners, and one added later must not see a part of it.
    if !bytes.is_empty() && !truthy(unsafe { perry_ffi::runtime_get(owner.get(), b"_dumped") }) {
        let buf = perry_ffi::alloc_buffer(bytes);
        let chunk = roots.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(buf as usize as *mut u8).bits(),
        ));
        let pushed = unsafe {
            super::bun_server::call_catching(|| {
                perry_ffi::runtime_call(owner.get(), b"push", &[chunk.get()])
            })
        };
        if let Some(error) = pushed.thrown {
            let error = roots.root_nanbox(error);
            if let Some(id) = connection {
                super::turnloop_serve::callback_threw(id, super::turnloop_serve::BODY_THREW);
            }
            perry_ext_net::native_transport::uncaught(error.get());
            unsafe { super::types::js_promise_run_microtasks_await_loop() };
            return true;
        }
        // node's parser reaches JS once per callback (`kOnBody`, then
        // `kOnMessageComplete`), and each callback ends with the tick and
        // microtask drain: what the handler scheduled (`resume_` -> `read(0)`
        // -> `_read`) runs on the buffered body before the message completes.
        // A tick that throws, such as the one a `'data'` listener of a body
        // that came with its head runs in, fails the callback like the push.
        if unsafe { js_run_native_callback_checkpoint() } != 0 {
            if let Some(id) = connection {
                super::turnloop_serve::callback_threw(id, super::turnloop_serve::BODY_THREW);
            }
            return true;
        }
    }
    if let Some(trailers) = end {
        unsafe {
            js_node_http_incoming_message_set_complete(owner.get());
            if !trailers.is_empty() {
                let raw = raw_lines(&roots, trailers);
                js_node_http_incoming_message_set_trailers(owner.get(), raw.get());
            }
            perry_ffi::runtime_call(
                owner.get(),
                b"push",
                &[f64::from_bits(perry_ffi::JsValue::NULL.bits())],
            );
        }
        return true;
    }
    // A destroyed request discards what it is pushed; reading on drains the
    // connection rather than stalling it.
    if truthy(unsafe { perry_ffi::runtime_get(owner.get(), b"destroyed") }) {
        return true;
    }
    let length = unsafe { perry_ffi::runtime_get(owner.get(), b"readableLength") };
    let limit = unsafe { perry_ffi::runtime_get(owner.get(), b"readableHighWaterMark") };
    length < limit || length.is_nan() || limit.is_nan()
}
/// The exchange is over (node's `resOnFinish` / `abortIncoming`): the signal
/// aborts. The unread body was dumped by the response's finish
/// ([`dump_unread`]), or the request was destroyed.
pub(crate) fn close(handle: i64) {
    unsafe { js_node_http_incoming_message_abort_signal(value(handle)) };
}
/// node's `resOnFinish` check: `_dump()` unless a reader consumes the body,
/// a `resume()` is scheduled or the request is destroyed (perry-runtime's
/// body, on the request's slots).
pub(crate) fn dump_unread(handle: i64) {
    unsafe { js_node_http_incoming_message_dump_unread(value(handle)) };
}
/// The connection died before the response ended: node's `abortIncoming`,
/// `req.destroy(new ConnResetException('aborted'))`. `_destroy` marks the
/// message aborted and emits `'aborted'`; the stream is destroyed unended, so
/// its `'close'` sees `readableEnded === false`.
pub(crate) fn abort_incoming(handle: i64) {
    let roots = TransientRootScope::enter();
    let owner = roots.root_nanbox(value(handle));
    if truthy(unsafe { perry_ffi::runtime_get(owner.get(), b"destroyed") }) {
        return;
    }
    let err = roots.root_nanbox(f64::from_bits(
        perry_ffi::error_value_with_code("aborted", "ECONNRESET", perry_ffi::ErrorKind::Error)
            .bits(),
    ));
    unsafe { perry_ffi::runtime_call(owner.get(), b"destroy", &[err.get()]) };
}
/// node's `IncomingMessage.prototype` methods on a heap request.
pub(crate) unsafe fn method(handle: i64, name: &str, args: &[f64]) -> Option<f64> {
    unsafe {
        let roots = TransientRootScope::enter();
        let owner = roots.root_nanbox(value(handle));
        let undef = f64::from_bits(TAG_UNDEFINED);
        match name {
            // `_read`, `_destroy` and `_dump` are perry-runtime's own bodies
            // (`node_stream::http_incoming`); `_dumpAndCloseReadable` is `_dump`.
            // `_dump`: drop the body without a reader.
            "_dump" | "_dumpAndCloseReadable" => {
                if !truthy(perry_ffi::runtime_get(owner.get(), b"_dumped")) {
                    js_node_http_incoming_message_set_dumped(owner.get());
                    let data = roots.root_nanbox(string_value("data"));
                    perry_ffi::runtime_call(owner.get(), b"removeAllListeners", &[data.get()]);
                    perry_ffi::runtime_call(owner.get(), b"resume", &[]);
                }
                Some(undef)
            }
            // `setTimeout(msecs, cb)`: `cb` hears the request's `'timeout'`.
            "setTimeout" => {
                let a = roots.root_nanbox(args.first().copied().unwrap_or(undef));
                let b = roots.root_nanbox(args.get(1).copied().unwrap_or(undef));
                if truthy(b.get()) {
                    let event = roots.root_nanbox(string_value("timeout"));
                    perry_ffi::runtime_call(owner.get(), b"on", &[event.get(), b.get()]);
                }
                let socket = roots.root_nanbox(perry_ffi::runtime_get(owner.get(), b"socket"));
                if JsValue::from_bits(socket.get().to_bits()).is_pointer() {
                    perry_ffi::runtime_call(socket.get(), b"setTimeout", &[a.get()]);
                }
                Some(owner.get())
            }
            _ => None,
        }
    }
}
// ---------------------------------------------------------------------------
// Typed entries (`req.url` on a receiver the compiler knows is an
// IncomingMessage) reach a heap request as the object's own [[Get]] /
// [[Call]]: its fields are the truth, a registry message is served natively.
// ---------------------------------------------------------------------------

/// `req[name]` of a heap request, `None` for a registry message.
pub(crate) fn get(handle: i64, name: &'static [u8]) -> Option<f64> {
    is_request(handle).then(|| unsafe { perry_ffi::runtime_get(value(handle), name) })
}
/// [`get`] as a string entry's result (`String(v)` for a non-string).
pub(crate) fn get_str(handle: i64, name: &'static [u8]) -> Option<*mut perry_ffi::StringHeader> {
    let v = get(handle, name)?;
    let js = JsValue::from_bits(v.to_bits());
    if js.is_string() {
        return Some(js.as_string_ptr());
    }
    let text = super::types::jsvalue_to_owned_string(v).unwrap_or_default();
    Some(perry_ffi::alloc_string(&text).as_raw())
}
/// [`get`] as a flag entry's result.
pub(crate) fn get_flag(handle: i64, name: &'static [u8]) -> Option<i32> {
    get(handle, name).map(|v| truthy(v) as i32)
}
/// `req[name](...args)` on a heap request.
pub(crate) fn call(handle: i64, name: &'static [u8], args: &[f64]) -> Option<f64> {
    if !is_request(handle) {
        return None;
    }
    let roots = TransientRootScope::enter();
    let rooted: Vec<_> = args.iter().map(|a| roots.root_nanbox(*a)).collect();
    let owner = roots.root_nanbox(value(handle));
    let args: Vec<f64> = rooted.iter().map(|r| r.get()).collect();
    Some(unsafe { perry_ffi::runtime_call(owner.get(), name, &args) })
}
/// A string argument of a typed entry as a JS value.
pub(crate) fn string_arg(ptr: *const perry_ffi::StringHeader) -> f64 {
    if ptr.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    f64::from_bits(JsValue::from_string_ptr(ptr as *mut perry_ffi::StringHeader).bits())
}
/// A closure argument of a typed entry as a JS value.
pub(crate) fn closure_arg(cb: i64) -> f64 {
    if cb == 0 {
        return f64::from_bits(TAG_UNDEFINED);
    }
    value(cb)
}
