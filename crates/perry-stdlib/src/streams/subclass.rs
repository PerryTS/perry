// ─────────────────────────────────────────────────────────────────────
// Public helpers used by other crates / tests
// ─────────────────────────────────────────────────────────────────────

use super::*;

// ─────────────────────────────────────────────────────────────────────
// Subclass support (issue #562)
//
// User classes extending `WritableStream` / `ReadableStream` /
// `TransformStream` (and the constructible reader/writer families) get an
// underlying-stream registry handle allocated at `super(...)` time and held
// by `this` in the runtime's stream-subclass private element (not a
// property: no key listing, descriptor or `in` sees it). The dispatch arms
// in `lower_call.rs` and the prototype members route the receiver /
// destination through `js_stream_unwrap_handle` before the FFI call so
// subclass instances and bare handles are interchangeable.
// ─────────────────────────────────────────────────────────────────────

unsafe extern "C" {
    fn js_stream_subclass_handle_set(owner: f64, handle: f64) -> bool;
    fn js_stream_subclass_handle_get(owner: f64) -> f64;
}

/// The handle subclass instance `value` holds, `None` when it holds none.
unsafe fn held_handle(value: f64) -> Option<f64> {
    let held = js_stream_subclass_handle_get(value);
    (held.to_bits() != TAG_UNDEFINED).then_some(held)
}

unsafe fn this_object_ptr(this_bits: f64) -> Option<*mut ObjectHeader> {
    let bits = this_bits.to_bits();
    let top16 = bits >> 48;
    if top16 != 0x7FFD {
        return None;
    }
    let raw = (bits & POINTER_MASK) as *mut ObjectHeader;
    if !perry_runtime::value::addr_class::is_above_handle_band(raw as usize) {
        return None;
    }
    Some(raw)
}

pub(super) unsafe fn attach_handle_to_this(this_bits: f64, handle_id: usize) {
    if this_object_ptr(this_bits).is_some() {
        // Held as the handle's JS value; `js_stream_unwrap_handle` reads it
        // back.
        js_stream_subclass_handle_set(this_bits, stream_value(handle_id));
    }
}

/// Resolve a stream receiver / argument to its registry handle value.
///
/// For stream handles (the value `js_writable_stream_new` etc. return) the
/// input is returned unchanged. For NaN-boxed pointer-tagged
/// JS objects (subclass instances), reads the handle the instance holds.
/// Falls back to the input when it holds none — caller's downstream FFI will then no-op on a
/// 0-or-bogus handle exactly as it did pre-#562.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_stream_unwrap_handle(value: f64) -> f64 {
    let bits = value.to_bits();
    let top16 = bits >> 48;
    if top16 != 0x7FFD {
        return value;
    }
    if this_object_ptr(value).is_none() {
        return value;
    }
    // A readable-family object is its own handle, and so is a subclass
    // `this`, which carries the ReadableStream payload itself (its payload
    // slot answers without a key lookup).
    if matches!(
        objects::class_id_of(value),
        perry_runtime::native_class_ids::WEB_READABLE_STREAM
            ..=perry_runtime::native_class_ids::WEB_RS_BYOB_READER
    ) || objects::rs_payload::<ReadableStreamData>(value).is_some()
    {
        return value;
    }
    held_handle(value).unwrap_or(value)
}

// Pair conversion can call user getters and allocate its hidden-field key.
// Keep that scoped rooting local to pipeThrough instead of legacy dispatch.
#[cold]
#[inline(never)]
pub(super) unsafe fn unwrap_pair_stream_handle(value: f64) -> f64 {
    if this_object_ptr(value).is_none() {
        return value;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(value);
    unwrap_rooted_pair_stream_handle(receiver)
}

// The caller owns this root for the entire conversion, including allocations
// and getter calls. Borrow it rather than parking a second copy in a new scope.
#[inline]
pub(super) unsafe fn unwrap_rooted_pair_stream_handle(
    receiver: perry_runtime::gc::RuntimeHandle<'_>,
) -> f64 {
    if this_object_ptr(receiver.get_nanbox_f64()).is_none() {
        return receiver.get_nanbox_f64();
    }
    held_handle(receiver.get_nanbox_f64()).unwrap_or(receiver.get_nanbox_f64())
}

#[inline]
pub(super) fn box_promise(p: *mut Promise) -> f64 {
    f64::from_bits(JSValue::pointer(p as *const u8).bits())
}

/// #1545: probe used by `js_native_call_method` to recognise a numeric receiver
/// as a live Web Streams handle (readable/writable/reader/writer). Only ids in
/// the reserved stream range that are present in a registry qualify.
#[unsafe(no_mangle)]
pub extern "C" fn js_stream_handle_is_registered(id: usize) -> bool {
    js_stream_handle_kind(id) != 0
}

/// #1545: classify a Web Streams registry id for `instanceof`, dispatch,
/// and `Object.prototype.toString` tags.
/// 0 = not a stream, 1 = ReadableStream, 2 = WritableStream, 3 = reader,
/// 4 = writer, 5 = TransformStream; a readable stream's controller (RSTREAM
/// R2: `stream id | STREAM_CONTROLLER_BIT`, live while the stream is) is
/// 6 = ReadableStreamDefaultController, 7 = TransformStreamDefaultController
/// (the readable side of a TransformStream), 8 = ReadableByteStreamController;
/// 9 = ReadableStreamBYOBReader; a byte stream's BYOB request (`stream id |
/// STREAM_BYOB_REQUEST_BIT`) is 10 = ReadableStreamBYOBRequest; a writable
/// stream's controller (`stream id | STREAM_CONTROLLER_BIT`) is
/// 11 = WritableStreamDefaultController.
#[unsafe(no_mangle)]
pub extern "C" fn js_stream_handle_kind(id: usize) -> u8 {
    if !(STREAM_HANDLE_ID_START..STREAM_HANDLE_ID_END).contains(&id) {
        return object_kind(id);
    }
    let transform = state::transform_controller_transform(id);
    if transform != 0 {
        return if ts_exists(TsRef(transform)) {
            7
        } else if ws_exists(WsRef(transform)) {
            11
        } else {
            0
        };
    }
    if ws_exists(WsRef(id)) {
        return 2;
    }
    if writer_exists(WriterRef(id)) {
        return 4;
    }
    if ts_exists(TsRef(id)) {
        return 5;
    }
    0
}

/// The kind ([`js_stream_handle_kind`] numbering) of a readable-family
/// object: its class id says which member it is (a controller of a
/// TransformStream's readable side is a TransformStreamDefaultController).
pub(super) fn object_kind(id: usize) -> u8 {
    use perry_runtime::native_class_ids as ids;
    let Some(obj) = state::object_at(id) else {
        return 0;
    };
    match objects::class_id_of(obj) {
        ids::WEB_RS_DEFAULT_READER => 3,
        ids::WEB_RS_BYOB_READER => 9,
        ids::WEB_RS_DEFAULT_CONTROLLER => 6,
        ids::WEB_RS_BYTE_CONTROLLER => 8,
        ids::WEB_RS_BYOB_REQUEST => 10,
        _ if rs_exists(RsRef(id)) => 1,
        _ => 0,
    }
}

/// #1545: runtime method dispatch for Web Streams handles whose static type
/// the codegen could not track. The static `module == "readable_stream"` /
/// `"reader"` / … NativeMethodCall arms only fire when the receiver is a local
/// whose inferred type is the stream class. Chained / member results lose that
/// type — e.g. `src.pipeThrough(ts).getReader()`, `ts.readable.getReader()`,
/// `rs.tee()[0].getReader()`, `const r = rs.getReader(); r.read()` — and lower
/// to a generic method call that reaches `js_native_call_method` →
/// `js_handle_method_dispatch` with the stream handle.
///
/// A readable-family member is a GC object whose class id says which member it
/// is; every other Web Streams handle lives in one shared id space based at
/// `STREAM_HANDLE_ID_START` (see `idalloc::next_stream_id`) and is present in
/// exactly one of the writable-side registries, so routing by
/// `(class id or registry membership, method name)` is unambiguous and can never collide
/// with another handle subsystem. Returns `None` when the handle isn't a stream
/// handle or the method isn't a stream method, so the generic dispatcher falls
/// through to the next arm unchanged.
pub(crate) unsafe fn dispatch_stream_method(
    handle: f64,
    method: &str,
    args: &[f64],
) -> Option<f64> {
    let id = stream_id(handle);
    if id == 0 {
        return None;
    }
    let arg0 = args
        .first()
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));
    let arg1 = args
        .get(1)
        .copied()
        .unwrap_or(f64::from_bits(TAG_UNDEFINED));

    // A BYOB request answers its two operations, an invalidated one by
    // throwing.
    if objects::class_id_of(handle) == perry_runtime::native_class_ids::WEB_RS_BYOB_REQUEST {
        let requested = state::byob_request_stream(handle);
        return match method {
            "respond" => Some(super::byob::byob_request_respond(requested, arg0)),
            "respondWithNewView" => Some(super::byob::byob_request_respond_with_new_view(
                requested, arg0,
            )),
            _ => None,
        };
    }
    // IDs have one registry owner; eviction clears every registry before reuse.
    // Skip registries that cannot handle this method, dropping each guard
    // before the FFI call re-locks it. Controllers alias only readable IDs.
    let is_reader =
        matches!(method, "read" | "releaseLock" | "cancel") && reader_exists(ReaderRef(id));
    if is_reader {
        match method {
            // BYOB readers fill the caller-supplied view (#4915); default
            // readers ignore the argument inside read_with_view.
            "read" if !args.is_empty() => {
                return Some(box_promise(super::byob::js_reader_read_with_view(
                    handle, arg0,
                )))
            }
            "read" => return Some(box_promise(js_reader_read(handle))),
            "releaseLock" => return Some(js_reader_release_lock(handle)),
            "cancel" => return Some(box_promise(js_reader_cancel(handle, arg0))),
            _ => return None,
        }
    }
    let is_writer = matches!(method, "write" | "close" | "abort" | "releaseLock")
        && writer_exists(WriterRef(id));
    if is_writer {
        match method {
            "write" => return Some(box_promise(js_writer_write(handle, arg0))),
            "close" => return Some(box_promise(js_writer_close(handle))),
            "abort" => return Some(box_promise(js_writer_abort(handle, arg0))),
            "releaseLock" => return Some(js_writer_release_lock(handle)),
            _ => return None,
        }
    }
    let is_readable = matches!(
        method,
        "getReader" | "values" | "@@asyncIterator" | "cancel" | "tee" | "pipeTo" | "pipeThrough"
    ) && rs_exists(RsRef(id));
    if is_readable {
        match method {
            "getReader" => return Some(js_readable_stream_get_reader_with_options(handle, arg0)),
            "values" | "@@asyncIterator" => return Some(js_readable_stream_values(handle)),
            "cancel" => return Some(box_promise(js_readable_stream_cancel(handle, arg0))),
            "tee" => return Some(js_readable_stream_tee(handle)),
            "pipeTo" => return Some(box_promise(js_readable_stream_pipe_to(handle, arg0, arg1))),
            "pipeThrough" => {
                // Non-object pairs with default options need no scoped roots
                // or getter conversion. Preserve the legacy endpoint sequence;
                // the registry lookups and validation reject invalid handles.
                if arg1.to_bits() == TAG_UNDEFINED && !is_object_value(arg0) {
                    let transform = js_stream_unwrap_handle(arg0);
                    let writable = js_transform_stream_writable(transform);
                    let readable = js_transform_stream_readable(transform);
                    let output =
                        js_readable_stream_pipe_through_validate(handle, writable, readable, arg1);
                    let pipe = js_readable_stream_pipe_to(handle, writable, arg1);
                    js_promise_mark_internally_handled(pipe);
                    return Some(output);
                }
                return Some(js_readable_stream_pipe_through_pair(handle, arg0, arg1));
            }
            _ => return None,
        }
    }
    // A writable stream's controller answers `error(e)` only.
    let written = state::writable_controller_stream(handle);
    if written != 0 {
        return match method {
            "error" => Some(super::writable::writable_controller_error(written, arg0)),
            _ => None,
        };
    }
    // RSTREAM R3: a controller (start/pull/transform/flush callbacks receive
    // it) is its own handle; its methods never answer on the stream itself.
    let controlled = controller_stream_id(handle);
    let kind = if controlled != 0 {
        js_stream_handle_kind(id)
    } else {
        0
    };
    if kind != 0 {
        match method {
            "enqueue" => return Some(js_readable_stream_controller_enqueue(handle, arg0)),
            "close" if kind != 7 => return Some(js_readable_stream_controller_close(handle)),
            "terminate" if kind == 7 => {
                let result = js_readable_stream_controller_close(handle);
                if let Some(writable_id) = transform_writable_for_readable(controlled) {
                    let reason = f64::from_bits(make_type_error_with_message(
                        "Invalid state: TransformStream has been terminated",
                    ));
                    let _ = js_writable_stream_abort_inner(stream_value(writable_id), reason, true);
                }
                return Some(result);
            }
            "error" => return Some(js_readable_stream_controller_error(handle, arg0)),
            _ => return None,
        }
    }
    let is_writable = matches!(method, "getWriter" | "abort" | "close") && ws_exists(WsRef(id));
    if is_writable {
        match method {
            "getWriter" => return Some(js_writable_stream_get_writer(handle)),
            "abort" => return Some(box_promise(js_writable_stream_abort(handle, arg0))),
            "close" => return Some(box_promise(js_writable_stream_close(handle))),
            _ => return None,
        }
    }
    None
}

/// #1670: property reads on a Web Streams handle that reached the
/// generic field-get path (e.g. inline `res.body.locked`, where the
/// intermediate stream id never became a typed local). Returns the WHATWG
/// getter property value, a bound-method closure for callable members (so
/// `typeof rs.getReader === "function"` and a subsequent call routes back
/// through `js_native_call_method`'s #1545 stream branch → `dispatch_stream_method`),
/// or `undefined` for any other property. Crucially this NEVER dereferences
/// the id as a pointer — the pre-#1670 generic field-get segfaulted on
/// `res.body.locked`. Gated by the caller on stream-registry membership.
pub(crate) unsafe fn dispatch_stream_property(handle: f64, name: &str) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let id = stream_id(handle);
    // Kind: 1=ReadableStream, 2=WritableStream, 3=reader, 4=writer.
    let kind = js_stream_handle_kind(id);
    if kind == 0 {
        return undefined;
    }
    // WHATWG getter properties (the rest fall through to bound-method /
    // undefined). `locked` is the one #1670 exercises (`res.body.locked`).
    match (kind, name) {
        (1, "locked") => return js_readable_stream_locked(handle),
        (6..=8, "desiredSize") => return js_readable_stream_controller_desired_size(handle),
        // Non-null only while a BYOB read is parked on this byte stream (#4915).
        (8, "byobRequest") => {
            return super::byob::js_readable_stream_controller_byob_request(handle)
        }
        (2, "locked") => return js_writable_stream_locked(handle),
        (3 | 9, "closed") => return box_promise(js_reader_closed(handle)),
        (10, "view") => return super::byob::byob_request_view(handle),
        (4, "closed") => return box_promise(js_writer_closed(handle)),
        (4, "ready") => return box_promise(js_writer_ready(handle)),
        (4, "desiredSize") => return js_writer_desired_size(handle),
        (5, "readable") => return js_transform_stream_readable(handle),
        (5, "writable") => return js_transform_stream_writable(handle),
        (11, "signal") => {
            return super::writable::writable_controller_signal(state::writable_controller_stream(
                handle,
            ))
        }
        _ => {}
    }
    // #5437: expando properties stored via `stream.prop = v` (React's
    // renderToReadableStream reads back `stream.allReady`).
    if let Some(v) = super::stream_expando_get(id, name) {
        return v;
    }
    // Callable members → bound-method closure so `typeof` reports
    // "function". The name must be a `&'static [u8]` because
    // `js_class_method_bind` stores the raw pointer in the closure.
    // The receiver is the raw float handle (not NaN-boxed) so that when the
    // bound method is called, `js_native_call_method`'s stream branch fires.
    // RSTREAM R5: a family with a prototype answers with the prototype's own
    // member (`s.getReader === ReadableStream.prototype.getReader`).
    if let Some(member) = super::prototypes::prototype_member(kind, name) {
        return member;
    }
    let method: Option<&'static [u8]> = match (kind, name) {
        (2, "getWriter") => Some(b"getWriter"),
        (2, "abort") => Some(b"abort"),
        (2, "close") => Some(b"close"),
        (4, "write") => Some(b"write"),
        (4, "close") => Some(b"close"),
        (4, "abort") => Some(b"abort"),
        (4, "releaseLock") => Some(b"releaseLock"),
        (7 | 8, "enqueue") => Some(b"enqueue"),
        (7 | 8, "error") => Some(b"error"),
        (8, "close") => Some(b"close"),
        (7, "terminate") => Some(b"terminate"),
        (11, "error") => Some(b"error"),
        _ => None,
    };
    if let Some(name_bytes) = method {
        unsafe extern "C" {
            fn js_class_method_bind(
                instance: f64,
                method_name_ptr: *const u8,
                method_name_len: usize,
            ) -> f64;
        }
        return js_class_method_bind(handle, name_bytes.as_ptr(), name_bytes.len());
    }
    undefined
}

/// `super({ start, pull, cancel })` dispatch for `class X extends ReadableStream`.
/// Allocates the underlying readable handle, stashes it on `this`, runs
/// the user `start` callback synchronously (mirrors `js_readable_stream_new`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_readable_stream_subclass_init(
    this_bits: f64,
    start_bits: f64,
    pull_bits: f64,
    cancel_bits: f64,
    hwm: f64,
) -> f64 {
    ensure_gc_registered();
    let (start, pull, cancel) = (
        closure_from_bits(start_bits.to_bits()),
        closure_from_bits(pull_bits.to_bits()),
        closure_from_bits(cancel_bits.to_bits()),
    );
    // `this` itself becomes the stream (payload, slots, controller).
    let mut id = attach_readable(this_bits, start, pull, cancel, hwm);
    if id == 0 {
        id = alloc_readable(start, pull, cancel, hwm);
        attach_handle_to_this(this_bits, id);
    }
    let id = invoke_start(id);
    maybe_pull(id);
    f64::from_bits(TAG_UNDEFINED)
}

/// `super({ write, close, abort })` dispatch for `class X extends WritableStream`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_writable_stream_subclass_init(
    this_bits: f64,
    write_bits: f64,
    close_bits: f64,
    abort_bits: f64,
    hwm: f64,
) -> f64 {
    ensure_gc_registered();
    let id = alloc_writable(
        closure_from_bits(write_bits.to_bits()),
        closure_from_bits(close_bits.to_bits()),
        closure_from_bits(abort_bits.to_bits()),
        hwm,
    );
    attach_handle_to_this(this_bits, id);
    f64::from_bits(TAG_UNDEFINED)
}

/// `super({ transform, flush })` dispatch for `class X extends TransformStream`.
/// Allocates the transform-stream pair (readable + writable + the
/// writable's `owner_transform`) — same shape as
/// `js_transform_stream_new` — and stashes the transform handle id on
/// `this`. `pipeThrough(subclass)` then calls `js_transform_stream_writable`
/// / `_readable` after `js_stream_unwrap_handle`, finding the same
/// readable / writable sub-handles.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_transform_stream_subclass_init(
    this_bits: f64,
    start_bits: f64,
    transform_bits: f64,
    flush_bits: f64,
    hwm: f64,
) -> f64 {
    // `super({ start, transform, flush })`: the transformer's `start(controller)`
    // runs at construction like `new TransformStream({...})` (eventsource-parser's
    // `EventSourceParserStream` builds its parser there).
    let handle = js_transform_stream_new(start_bits, transform_bits, flush_bits, hwm, hwm);
    attach_handle_to_this(this_bits, stream_id(handle));
    f64::from_bits(TAG_UNDEFINED)
}

/// A Fetch body chunk's bytes. Unlike `read_bytes_from_chunk`, a string chunk
/// (valid in an async-iterable body) is UTF-8 encoded rather than dropped.
pub(super) unsafe fn body_chunk_bytes(chunk_bits: u64) -> Option<Vec<u8>> {
    if JSValue::from_bits(chunk_bits).is_any_string() {
        let mut scratch = [0u8; perry_runtime::value::SHORT_STRING_MAX_LEN];
        let (ptr, len) = perry_runtime::string::str_bytes_from_jsvalue(
            f64::from_bits(chunk_bits),
            &mut scratch,
        )?;
        return Some(if ptr.is_null() {
            Vec::new()
        } else {
            std::slice::from_raw_parts(ptr, len as usize).to_vec()
        });
    }
    read_bytes_from_chunk(chunk_bits)
}

/// Consume a body through the default-reader protocol. A real parked read is
/// required for tee branches and transforms to produce their next chunk.
/// Each delivered chunk loses its stream-queue owner before the next pull.
#[doc(hidden)]
pub(crate) fn drain_readable_into_bytes(stream: RsRef) -> Vec<u8> {
    let stream_id = stream.0;
    unsafe {
        // The loop runs microtasks (JS): the reader, which holds the stream,
        // is rooted across them and read back each turn.
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let reader_root =
            scope.root_nanbox_f64(js_readable_stream_get_reader(stream_value(stream_id)));
        let done_key = scope.root_string_ptr(js_string_from_bytes(b"done".as_ptr(), 4));
        let value_key = scope.root_string_ptr(js_string_from_bytes(b"value".as_ptr(), 5));
        let mut out = Vec::new();
        for _ in 0..1_000_000 {
            // Keep only the current promise/result alive across producer
            // callbacks; previous chunks have already become native bytes.
            let pull_scope = perry_runtime::gc::RuntimeHandleScope::new();
            let promise = pull_scope.root_raw_mut_ptr(js_reader_read(reader_root.get_nanbox_f64()));
            // This read is private to the drain: polling `js_promise_state`
            // below IS its reaction, and an errored stream rejects it with the
            // error the drain's caller reports through its own path (fetch's
            // `drain_body_stream`). Without the mark that rejection surfaces as
            // an unhandled rejection of an error the program already handled
            // (#9202). Same mark the stream machinery puts on its internal
            // promises (#1545).
            js_promise_mark_internally_handled(promise.get_raw_mut_ptr());
            for _ in 0..100_000 {
                if js_promise_state(promise.get_raw_mut_ptr()) != 0 {
                    break;
                }
                if js_promise_run_microtasks() == 0 {
                    break;
                }
            }
            // Retain the synchronous materializer's existing live-I/O/error
            // boundary. Ordinary buffered, tee and microtask pull sources
            // are driven by the parked read above.
            if js_promise_state(promise.get_raw_mut_ptr()) != 1 {
                break;
            }
            let result = pull_scope.root_nanbox_f64(js_promise_value(promise.get_raw_mut_ptr()));
            let obj = js_nanbox_get_pointer(result.get_nanbox_f64()) as *const ObjectHeader;
            let done = js_object_get_field_by_name(obj, done_key.get_raw_const_ptr());
            if perry_runtime::value::js_is_truthy(f64::from_bits(done.bits())) != 0 {
                break;
            }
            let obj = js_nanbox_get_pointer(result.get_nanbox_f64()) as *const ObjectHeader;
            let chunk = js_object_get_field_by_name(obj, value_key.get_raw_const_ptr());
            if let Some(bytes) = body_chunk_bytes(chunk.bits()) {
                out.extend_from_slice(&bytes);
            }
        }
        let _ = js_reader_release_lock(reader_root.get_nanbox_f64());
        out
    }
}

pub(crate) fn readable_body_state(stream: RsRef) -> (bool, bool) {
    with_rs(stream, |s| (s.reader_handle().is_some(), s.disturbed)).unwrap_or((false, false))
}

/// The stream of a body that was read to its end (`request.body` after
/// `text()`): closed, empty, disturbed, and locked to the reader that read it,
/// which Node's `fullyReadBody` never releases.
pub(crate) fn alloc_read_body_stream() -> RsRef {
    let stream = alloc_readable_from_bytes(Vec::new());
    unsafe {
        js_readable_stream_get_reader(stream_value(stream.0));
    }
    with_rs(stream, |s| s.disturbed = true);
    stream
}

/// True while `stream` names a ReadableStream (a body handed to fetch).
pub(crate) fn is_readable_stream(stream: RsRef) -> bool {
    js_stream_handle_kind(stream.0) == 1
}
