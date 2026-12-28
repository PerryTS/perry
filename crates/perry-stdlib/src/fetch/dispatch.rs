//! Untyped Web Fetch handle dispatch (refs #421, #1698).
//!
//! Split out of `fetch/mod.rs` to keep that file under the 2,000-line lint
//! gate (mirrors the `headers.rs` extraction). As a child module of `fetch`,
//! this sees `mod.rs`'s private items (the `*_REGISTRY` statics,
//! `handle_to_f64`, `handle_id`, `js_class_method_bind` decls, `request_headers_handle`,
//! `response_body_stream`, the `TAG_*` consts, the `js_request_*` / `js_fetch_*`
//! / `js_blob_*` / `js_headers_*` FFIs, …) through the glob `use super::*` — no
//! extra visibility changes required.
//!
//! These functions back `HANDLE_METHOD_DISPATCH` / `HANDLE_PROPERTY_DISPATCH`
//! (registered by `common/dispatch.rs`): when codegen loses a handle's static
//! Web-Fetch type (any-typed npm packages, computed keys, `as any`), method
//! calls and property reads land here. Each gates on registry-membership +
//! name vocabulary; fetch-family ids are unified (`NEXT_FETCH_HANDLE_ID`) so a
//! Request id never collides with a Response/Headers/Blob id.

use super::*;
use perry_runtime::{js_get_string_pointer_unified, js_jsvalue_to_string};

/// WebIDL's conversion of a `BodyInit`: an object of no body kind becomes its
/// string. Any other value is returned as it is, because its bytes are copied
/// (`js_response_body_init_ptr`) after the init's getters, which may write to it.
///
/// It leaves no per-thread state, so the caller may run any JS between the two.
#[unsafe(no_mangle)]
pub extern "C" fn js_response_body_convert(value: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    if !JSValue::from_bits(value.to_bits()).is_pointer() {
        return value;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(value);
    let is_bytes = perry_runtime::buffer::bytes::no_gc(|scope| {
        perry_runtime::buffer::bytes::bytes(value, scope).is_ok()
    });
    // The BunFile and iterator probes read properties, which can collect.
    let kept = is_bytes
        || data_body_id(value).is_some()
        || is_url_search_params(value)
        || crate::streams::is_readable_stream(crate::streams::RsRef::from_value(value))
        || perry_runtime::node_submodules::blob::is_object_blob(value)
        || perry_runtime::bun_compat::is_bun_file(value)
        || unsafe { crate::streams::has_async_iterator(rooted.get_nanbox_f64()) };
    if kept {
        return rooted.get_nanbox_f64();
    }
    let string = js_jsvalue_to_string(rooted.get_nanbox_f64());
    perry_runtime::value::js_nanbox_string(string as i64)
}

/// The registry id of a Blob, File or FormData, or of the one that backs an
/// instance of a subclass.
fn data_body_id(value: f64) -> Option<usize> {
    let native = perry_runtime::object::js_fetch_unwrap_handle(value);
    let native = JSValue::from_bits(native.to_bits());
    let id = native.is_handle().then(|| native.as_handle())?;
    matches!(js_fetch_handle_kind(id), 4..=6).then_some(id)
}

/// A Node readable that is a native handle (a client `IncomingMessage`, an
/// http2 compat request). `Symbol.asyncIterator` does not read as a function
/// there; `read` does.
pub(super) fn is_native_readable(value: f64) -> bool {
    let native = JSValue::from_bits(value.to_bits());
    if !native.is_handle() || js_fetch_handle_kind(native.as_handle()) != 0 {
        return false;
    }
    let read = js_string_from_bytes(b"read".as_ptr(), 4);
    let read = perry_runtime::value::js_nanbox_string(read as i64);
    let read = unsafe { perry_runtime::object::js_object_get_property_key(value, read) };
    let read = JSValue::from_bits(read.to_bits());
    read.is_pointer() && perry_runtime::closure::is_closure_ptr(read.as_pointer::<u8>() as usize)
}

fn is_url_search_params(value: f64) -> bool {
    let object = JSValue::from_bits(value.to_bits());
    object.is_pointer()
        && (perry_runtime::url_hooks::shape_is_url_search_params(object.as_pointer())
            || perry_runtime::url_hooks::url_search_params_backing_of(value).is_some())
}

/// Node's `extractBody`: the bytes of a `BodyInit` and the Content-Type they
/// give. The type goes to `PENDING_FETCH_BODY_CONTENT_TYPE`.
///
/// A string body is returned as a `*const StringHeader` (as i64). Every other
/// kind returns null and leaves its bytes or its stream in the pending cells
/// for the constructor, so a body over the maximum string length is accepted.
///
/// The realm declarations of `fetch`, `Request` and `Response` state what
/// this and `js_response_body_convert` run on a body: `coerce(body,
/// ToPrimitive)` (the ToString arm) and `coerce(body, AsyncIterate)` (the
/// async-iterable arm); a byte view, Blob or ReadableStream
/// runs no protocol (a stream's source callbacks are declared on its
/// constructor). Change them together.
#[unsafe(no_mangle)]
pub extern "C" fn js_response_body_init_ptr(value: f64) -> i64 {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let rooted = scope.root_nanbox_f64(value);
    reset_pending_fetch_body_init();
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_undefined() || jsval.is_null() {
        return 0;
    }
    if let Some(text) = perry_runtime::validators::key_string(value) {
        set_pending_fetch_body_content_type(Some(BODY_CONTENT_TYPE_TEXT_PLAIN.into()));
        return js_string_from_bytes(text.as_ptr(), text.len() as u32) as i64;
    }
    if jsval.is_any_string() {
        set_pending_fetch_body_content_type(Some(BODY_CONTENT_TYPE_TEXT_PLAIN.into()));
        return js_get_string_pointer_unified(value);
    }
    // A byte view is not a StringHeader: its data sits at another offset (#5435).
    if let Some(bytes) = unsafe { body_value_buffer_bytes(value) } {
        set_pending_fetch_body_bytes(Some(bytes));
        return 0;
    }
    if let Some(id) = data_body_id(value) {
        let (bytes, content_type) = match body_metadata::serialize_form_data(id) {
            Some((bytes, content_type)) => (bytes, content_type),
            None => match BLOB_REGISTRY.lock().unwrap().get(&id) {
                Some(blob) => (blob.body.clone(), blob.content_type.clone()),
                None => Default::default(),
            },
        };
        set_pending_fetch_body_bytes(Some(bytes));
        set_pending_fetch_body_content_type(
            (!content_type.is_empty()).then(|| content_type.into()),
        );
        return 0;
    }
    // The consumer reads the stream: its data may come later.
    let stream = crate::streams::RsRef::from_value(value);
    if crate::streams::is_readable_stream(stream) {
        let (locked, disturbed) = crate::streams::readable_body_state(stream);
        if locked || disturbed {
            unsafe { throw_fetch_type_error(BODY_UNUSABLE_STREAM_MESSAGE) };
        }
        PENDING_FETCH_BODY_STREAM.with(|pending| pending.set(value.to_bits()));
        return 0;
    }
    if is_native_readable(value) {
        set_pending_fetch_body_iterable(value);
        return 0;
    }
    if jsval.is_pointer() {
        // A blob of `fs.openAsBlob`: the file's bytes now, and the blob's type.
        let blob = rooted.get_nanbox_f64();
        match perry_runtime::node_submodules::blob::object_blob_contents(blob) {
            Some(Ok((bytes, content_type))) => {
                set_pending_fetch_body_bytes(Some(bytes));
                set_pending_fetch_body_content_type(
                    (!content_type.is_empty()).then(|| content_type.into()),
                );
                return 0;
            }
            Some(Err(_)) => {
                set_pending_fetch_body_file_error(BodyFileError::Blob);
                return 0;
            }
            None => {}
        }
        // `new Response(Bun.file(path))`: the file's bytes, typed by its
        // extension as Bun types them. A BunFile is a plain object.
        if let Some(file) = perry_runtime::bun_compat::bun_file_body(rooted.get_nanbox_f64()) {
            set_pending_fetch_body_content_type(Some(file.mime.into()));
            match file.bytes {
                Ok(bytes) => set_pending_fetch_body_bytes(Some(bytes)),
                // Bun reads the file when the body is sent, so the read error
                // surfaces there (`js_bun_http_response_body_error`).
                Err(errno) => {
                    set_pending_fetch_body_file_error(BodyFileError::BunFile(file.path, errno))
                }
            }
            return 0;
        }
        // An async iterable: a generator, a Node stream, an `IncomingMessage`.
        // The consumer converts it; see `PENDING_FETCH_BODY_ITERABLE`.
        if unsafe { crate::streams::has_async_iterator(rooted.get_nanbox_f64()) } {
            let disturbed =
                perry_runtime::node_stream::js_node_stream_is_disturbed(rooted.get_nanbox_f64());
            if disturbed.to_bits() == TAG_TRUE {
                unsafe { throw_fetch_type_error(BODY_UNUSABLE_STREAM_MESSAGE) };
            }
            set_pending_fetch_body_iterable(rooted.get_nanbox_f64());
            return 0;
        }
    }
    let content_type = if is_url_search_params(rooted.get_nanbox_f64()) {
        "application/x-www-form-urlencoded;charset=UTF-8"
    } else {
        BODY_CONTENT_TYPE_TEXT_PLAIN
    };
    let string = js_jsvalue_to_string(rooted.get_nanbox_f64());
    // Below the ToString, whose JS may construct a Response of its own.
    set_pending_fetch_body_content_type(Some(content_type.into()));
    string as i64
}

/// Read a body `*const StringHeader` losslessly as raw bytes (no UTF-8
/// validation). Mirrors `string_from_header` but never round-trips through
/// `str::from_utf8`, so a binary body materialized by `js_response_body_init_ptr`
/// (a Buffer / Uint8Array / ArrayBuffer copied verbatim into a StringHeader)
/// keeps every byte instead of being dropped when the bytes aren't valid UTF-8.
/// Refs #5435. `None` for a null/sub-page pointer (no body).
pub(crate) unsafe fn body_bytes_from_header(ptr: *const StringHeader) -> Option<Vec<u8>> {
    if ptr.is_null() || (ptr as usize) < 0x1000 {
        return None;
    }
    let len = (*ptr).byte_len as usize;
    let data_ptr = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    Some(std::slice::from_raw_parts(data_ptr, len).to_vec())
}

/// If `value` is a binary body — a typed array, Buffer/Uint8Array, or
/// ArrayBuffer — return a copy of its raw bytes; `None` for anything else
/// (strings, stream handles, numbers) so callers fall back to string coercion.
///
/// A typed array / buffer is laid out as `BufferHeader` (length at offset 0,
/// data at offset 8) or `TypedArrayHeader`, NOT `StringHeader` (data at offset
/// 20). Feeding such a pointer straight to `string_from_header` read the byte
/// length correctly but the data at the wrong offset — zero-filled padding —
/// so `new Response(new Uint8Array([1,2,3]))` came back all zeroes (#5435).
/// Materializing the real bytes here lets the body round-trip byte-for-byte.
pub(crate) unsafe fn body_value_buffer_bytes(value: f64) -> Option<Vec<u8>> {
    let jsval = JSValue::from_bits(value.to_bits());
    // A typed array / Buffer / ArrayBuffer body is a POINTER_TAG value; decode
    // it via the shared `JSValue` accessors rather than reconstructing the tag
    // mask here. A raw untagged heap pointer (no NaN-box tag) is also accepted.
    // A string body is STRING_TAG, so `is_pointer()` is false and it falls
    // through to the ordinary string coercion.
    let addr = if jsval.is_pointer() {
        jsval.as_pointer::<u8>() as usize
    } else {
        let bits = value.to_bits();
        if (bits >> 48) == 0 && bits >= 0x10000 {
            bits as usize
        } else {
            return None;
        }
    };
    body_addr_buffer_bytes(addr)
}

/// Registry-probe core shared by `body_value_buffer_bytes` (which first decodes
/// a NaN-boxed body *value* to an address) and `js_request_new` (whose body
/// argument codegen already decoded to a raw heap address via
/// `js_get_string_pointer_unified`). Returns a copy of the raw bytes when `addr`
/// is a registered typed array / Buffer / ArrayBuffer, else `None` so the caller
/// falls back to a StringHeader read. A Buffer/Uint8Array body fed straight to
/// `string_from_header` read its byte length off the right field but its data
/// off the StringHeader data offset (20) instead of the buffer data offset (8),
/// shifting every binary body left by 12 bytes (#5483, the Request-side twin of
/// #5435's zero-fill).
pub(crate) unsafe fn body_addr_buffer_bytes(addr: usize) -> Option<Vec<u8>> {
    if addr < 0x1000 {
        return None;
    }
    let value = perry_runtime::value::js_nanbox_pointer(addr as i64);
    perry_runtime::buffer::bytes::no_gc(|scope| {
        perry_runtime::buffer::bytes::bytes(value, scope)
            .ok()
            .map(<[u8]>::to_vec)
    })
}

/// Extract a fetch *request* body as raw bytes for the send paths
/// (`js_fetch_with_options`, `js_fetch_post`). The `body_ptr` codegen hands us is
/// the body value unboxed to its raw heap address (`unbox_to_i64`), so it can be
/// either a binary body — a Buffer / Uint8Array / typed array / ArrayBuffer, data
/// at offset 8 — or a `StringHeader` (a string body, data at offset 20). Probe
/// the buffer / typed-array registry first so a binary body round-trips
/// byte-for-byte; only fall back to the `string_from_header` read when the
/// address isn't a registered binary body.
///
/// Reading a binary body straight through `string_from_header` took the byte
/// length off the right field but the data off the StringHeader data offset (20)
/// instead of the buffer data offset (8), shifting every binary payload left by
/// 12 bytes — `fetch(url, { body: Buffer.from("0123456789ABCDEF") })` arrived as
/// `"CDEF" + zero-fill` (#5757). This is the `fetch(url, init)` twin of
/// #5435/#5483, which fixed the Response body and the `Request` constructor but
/// left the fetch send path reading the body as a string.
pub(crate) unsafe fn fetch_request_body_bytes(body_ptr: *const StringHeader) -> Option<Vec<u8>> {
    if body_ptr.is_null() || (body_ptr as usize) < 0x1000 {
        return None;
    }
    if let Some(bytes) = body_addr_buffer_bytes(body_ptr as usize) {
        return Some(bytes);
    }
    super::string_from_header(body_ptr).map(String::into_bytes)
}

fn form_data_bound_method_value(form_id: usize, method_name: &'static str) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(form_id)]);
    if let Some(bits) = super::body_metadata::FORM_DATA_REGISTRY
        .lock()
        .unwrap()
        .get(&form_id)
        .and_then(|record| record.method_values.get(method_name))
        .copied()
    {
        return f64::from_bits(bits);
    }

    // Register before allocating: the collection that allocation can run
    // scans the cache.
    super::gc::ensure_gc_registered();
    let closure =
        perry_runtime::closure::js_closure_alloc(&perry_runtime::closure::BOUND_METHOD_INFO, 3);
    perry_runtime::closure::js_closure_set_capture_f64(closure, 0, handle_to_f64(form_id));
    perry_runtime::closure::closure_set_capture_word(closure, 1, method_name.as_ptr() as i64);
    perry_runtime::closure::closure_set_capture_word(closure, 2, method_name.len() as i64);
    let value = perry_runtime::value::js_nanbox_pointer(closure as i64);
    if let Some(record) = super::body_metadata::FORM_DATA_REGISTRY
        .lock()
        .unwrap()
        .get_mut(&form_id)
    {
        record.method_values.insert(method_name, value.to_bits());
    }
    value
}

/// `instanceof` kind-probe for fetch handles (registered with the runtime at
/// init via `js_register_fetch_handle_kind_probe`). Returns 0 = none,
/// 1 = Response, 2 = Request, 4 = Blob, 5 = File, 6 = FormData (3 is unused:
/// a Headers is an ordinary object).
/// Lets `x instanceof Response` (etc.) resolve for the pointer-tagged
/// small-integer handles these types use instead of heap objects.
/// `Object.prototype.toString` / `Symbol.toStringTag` use it too (#10555).
#[unsafe(no_mangle)]
pub extern "C" fn js_fetch_handle_kind(id: usize) -> u8 {
    if FETCH_RESPONSES.lock().unwrap().contains_key(&id) {
        return 1;
    }
    if REQUEST_REGISTRY.lock().unwrap().contains_key(&id) {
        return 2;
    }
    if let Some(blob) = BLOB_REGISTRY.lock().unwrap().get(&id) {
        return if blob.file_name.is_some() { 5 } else { 4 };
    }
    if super::body_metadata::is_registered_form_data(id) {
        return 6;
    }
    0
}

// ----------------- Untyped property dispatch (refs #421) -----------------
//
// When user code accesses a property on a Web Fetch handle whose static type
// isn't known to codegen (e.g. hono's bundled JS where TS annotations are
// stripped: `(request) => request.url`), the codegen falls through to
// `js_object_get_field_by_name` in perry-runtime. That dispatcher strips
// the POINTER_TAG, sees a small id, and routes to `HANDLE_PROPERTY_DISPATCH`
// (registered by perry-stdlib's `dispatch.rs`). The functions below let the
// stdlib dispatcher resolve Web Fetch properties without exposing the
// per-subsystem registries publicly.

/// Try to read a property off a Request handle by registry id.
/// Returns `Some(value)` only when both (a) the id is in REQUEST_REGISTRY AND
/// (b) the property name is one this type exposes. Returns `None` otherwise so
/// the dispatcher falls through to the next handler — Web Fetch registries use
/// disjoint integer-id namespaces (Request id 1 ≠ Response id 1), so a
/// "membership only" Some(undefined) catch-all would shadow legitimate
/// property reads on a Response handle whose id collides with a Request id.
#[doc(hidden)]
pub fn dispatch_request_property(req_id: usize, prop: &str) -> Option<f64> {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(req_id)]);
    // `request.headers` — lazily allocate a Headers registry entry backed by
    // the request's stored header map and cache the id so repeat reads return
    // the same handle (`req.headers === req.headers`). Mirrors the Response
    // path. Without this arm `.headers` fell through to a numeric handle and
    // `req.headers.get(...)` threw "(number).get is not a function" — the
    // root cause of every Hono adapter crashing on the first request (#1649).
    if prop == "headers" {
        // Membership check first so a non-Request id falls through.
        REQUEST_REGISTRY.lock().unwrap().get(&req_id)?;
        return Some(request_headers_handle(req_id));
    }
    // #1698: body methods read AS VALUES (`typeof req.json`, `req[key]` where
    // key is a runtime string, `const f = req.json`). Return a bound-method
    // closure so `typeof` reports "function" and the value stays callable —
    // calling it routes back through `js_native_call_method` → small-handle →
    // `dispatch_request_method`. Mirrors #1670's stream property dispatch.
    if matches!(
        prop,
        "json" | "text" | "arrayBuffer" | "blob" | "bytes" | "formData" | "clone"
    ) {
        // Membership check first so a non-Request id falls through.
        REQUEST_REGISTRY.lock().unwrap().get(&req_id)?;
        unsafe extern "C" {
            fn js_class_method_bind(
                instance: f64,
                method_name_ptr: *const u8,
                method_name_len: usize,
            ) -> f64;
        }
        let name: &'static [u8] = match prop {
            "json" => b"json",
            "text" => b"text",
            "arrayBuffer" => b"arrayBuffer",
            "blob" => b"blob",
            "bytes" => b"bytes",
            "formData" => b"formData",
            "clone" => b"clone",
            _ => unreachable!(),
        };
        return Some(unsafe {
            js_class_method_bind(handle_to_f64(req_id), name.as_ptr(), name.len())
        });
    }
    // #8163: never allocate a JS string WHILE holding the `REQUEST_REGISTRY`
    // guard. The Fetch root scanner takes that same lock during a collection on
    // this thread, so it would self-deadlock. Snapshot the bytes
    // under the guard, release it, and allocate after. Arms that answer
    // without allocating (`keepalive`, `signal`) still return
    // directly. See `fetch::gc`.
    enum RequestProp {
        /// Bytes to turn into a JS string once the registry lock is released.
        Bytes(Vec<u8>),
        /// An answer that needed no allocation.
        Ready(f64),
    }
    if prop == "bodyUsed" {
        REQUEST_REGISTRY.lock().unwrap().get(&req_id)?;
        return Some(tagged_bool(request_body_is_used(req_id)));
    }
    if prop == "body" {
        REQUEST_REGISTRY.lock().unwrap().get(&req_id)?;
        return Some(request_body_value(req_id));
    }
    let snapshot = {
        let guard = REQUEST_REGISTRY.lock().unwrap();
        let req = guard.get(&req_id)?;
        match prop {
            "url" => RequestProp::Bytes(req.url.as_bytes().to_vec()),
            "method" => RequestProp::Bytes(req.method.as_bytes().to_vec()),
            "destination" => RequestProp::Bytes(req.destination.as_bytes().to_vec()),
            "referrer" => RequestProp::Bytes(req.referrer.as_bytes().to_vec()),
            "referrerPolicy" => RequestProp::Bytes(req.referrer_policy.as_bytes().to_vec()),
            "mode" => RequestProp::Bytes(req.mode.as_bytes().to_vec()),
            "credentials" => RequestProp::Bytes(req.credentials.as_bytes().to_vec()),
            "cache" => RequestProp::Bytes(req.cache.as_bytes().to_vec()),
            "redirect" => RequestProp::Bytes(req.redirect.as_bytes().to_vec()),
            "integrity" => RequestProp::Bytes(req.integrity.as_bytes().to_vec()),
            "duplex" => RequestProp::Bytes(req.duplex.as_bytes().to_vec()),
            "keepalive" => RequestProp::Ready(tagged_bool(req.keepalive)),
            "signal" => RequestProp::Ready(req.signal),
            // Other Request properties not yet wired — fall through so other
            // dispatchers (or the final undefined fallback) can answer.
            _ => return None,
        }
    };
    match snapshot {
        RequestProp::Ready(value) => Some(value),
        RequestProp::Bytes(bytes) => {
            let p = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
            Some(f64::from_bits(JSValue::string_ptr(p).bits()))
        }
    }
}

/// #1698: try to dispatch a method call on a Request handle by registry id.
/// Returns `Some(result)` only when the id is a known Request AND `method` is a
/// body-consuming method. Returns `None` (fall through) otherwise. Mirrors
/// `dispatch_response_method`. This is the runtime path that makes computed-key
/// and any-typed calls work — `req[key]()`, `(req as any).json()`, and Hono's
/// internal `raw[key]()` all lose the static `Request` type at codegen and land
/// in `js_native_call_method` → small-handle range check → `js_handle_method_dispatch`
/// → here. (The typed `req.json()` direct-call form is still handled earlier by
/// the codegen `module == "Request"` arm from #1688.) Fetch-family ids are
/// unified (`NEXT_FETCH_HANDLE_ID`), so a Request id never collides with a
/// Response/Headers/Blob id and the registry-membership gate is unambiguous.
#[doc(hidden)]
pub fn dispatch_request_method(req_id: usize, method: &str, _args: &[f64]) -> Option<f64> {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(req_id)]);
    {
        let guard = REQUEST_REGISTRY.lock().unwrap();
        guard.get(&req_id)?;
    }
    let req_f64 = handle_to_f64(req_id);
    unsafe {
        match method {
            "text" => {
                let promise = js_request_text(req_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "json" => {
                let promise = js_request_json(req_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "arrayBuffer" => {
                let promise = js_request_array_buffer(req_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "blob" => {
                let promise = js_request_blob(req_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "bytes" => {
                let promise = js_request_bytes(req_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "formData" => {
                let promise = js_request_form_data(req_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "clone" => Some(js_request_clone(req_f64)),
            _ => None,
        }
    }
}

/// Try to read a property off a Response handle by registry id.
/// Returns `None` if the id isn't a known Response or the property is unknown.
#[doc(hidden)]
pub fn dispatch_response_property(resp_id: usize, prop: &str) -> Option<f64> {
    if prop == "bodyUsed" {
        // Another kind of handle has no `bodyUsed`: a Blob and a FormData are
        // asked after this one.
        FETCH_RESPONSES.lock().unwrap().get(&resp_id)?;
        return Some(tagged_bool(response_body_is_used(resp_id)));
    }
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(resp_id)]);
    // `response.headers` — use the same backing handle as the typed accessor.
    // This preserves both object identity and mutations (notably
    // `NextResponse.cookies`' Set-Cookie writes) across module boundaries.
    if prop == "headers" {
        FETCH_RESPONSES.lock().unwrap().get(&resp_id)?;
        return Some(response_headers_handle(resp_id));
    }
    // `response.body` — `ReadableStream | null` per the Web Fetch spec.
    // Returns a NaN-boxed (POINTER_TAG) single-chunk ReadableStream handle
    // over the buffered body so `typeof res.body === 'object'` and
    // `res.body.getReader()` route through the untyped stream dispatch
    // (see dispatch_readable_stream_method). `null` when the response was
    // constructed with no body. Cached so `.body` is stable across reads
    // (the spec mandates a single stream; a fresh stream each call would
    // silently unlock a held reader) (#1650).
    if prop == "body" {
        // Membership check first so a non-Response id falls through.
        FETCH_RESPONSES.lock().unwrap().get(&resp_id)?;
        return Some(response_body_stream(resp_id));
    }
    if matches!(
        prop,
        "text" | "json" | "arrayBuffer" | "blob" | "bytes" | "formData" | "clone" | "textStream"
    ) {
        FETCH_RESPONSES.lock().unwrap().get(&resp_id)?;
        unsafe extern "C" {
            fn js_class_method_bind(
                instance: f64,
                method_name_ptr: *const u8,
                method_name_len: usize,
            ) -> f64;
        }
        let name: &'static [u8] = match prop {
            "text" => b"text",
            "json" => b"json",
            "arrayBuffer" => b"arrayBuffer",
            "blob" => b"blob",
            "bytes" => b"bytes",
            "formData" => b"formData",
            "clone" => b"clone",
            "textStream" => b"textStream",
            _ => unreachable!(),
        };
        return Some(unsafe {
            js_class_method_bind(handle_to_f64(resp_id), name.as_ptr(), name.len())
        });
    }
    // Snapshot under the guard, allocate after dropping it: a collection
    // triggered by the string allocation locks this registry (`lifecycle`).
    let text = {
        let guard = FETCH_RESPONSES.lock().unwrap();
        let resp = guard.get(&resp_id)?;
        match prop {
            "status" => return Some(resp.status as f64),
            "statusText" => resp.status_text.clone(),
            "type" => resp.type_name.clone(),
            "url" => resp.url.clone(),
            "ok" => {
                return Some(f64::from_bits(if resp.status >= 200 && resp.status < 300 {
                    TAG_TRUE
                } else {
                    TAG_FALSE
                }));
            }
            "bodyUsed" => return Some(tagged_bool(resp.body_used)),
            "redirected" => return Some(tagged_bool(resp.redirected)),
            _ => return None,
        }
    };
    let p = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    Some(f64::from_bits(JSValue::string_ptr(p).bits()))
}

/// Try to read a property off a FormData handle by registry id. FormData
/// exposes prototype methods as function-valued properties, so any-typed
/// feature checks such as `typeof form.append === "function"` work.
#[doc(hidden)]
pub fn dispatch_form_data_property(form_id: usize, prop: &str) -> Option<f64> {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(form_id)]);
    if !form_data_contains_handle(form_id) {
        return None;
    }
    let method_name: &'static str = match prop {
        "append" => "append",
        "delete" => "delete",
        "entries" | "Symbol.iterator" | "@@iterator" => "entries",
        "forEach" => "forEach",
        "get" => "get",
        "getAll" => "getAll",
        "has" => "has",
        "keys" => "keys",
        "set" => "set",
        "values" => "values",
        _ => return None,
    };
    Some(form_data_bound_method_value(form_id, method_name))
}

/// Try to dispatch a method call on a Response handle. Returns `Some(result)`
/// only when the id is a known Response AND the method is supported. Returns
/// `None` (fall through to the next dispatcher) otherwise. Required because
/// Web Fetch handle id namespaces are disjoint from each other and from other
/// stdlib registries — id collision (Request id 1 ≠ Response id 1) means
/// claiming membership alone would shadow legitimate calls on other handles.
#[doc(hidden)]
pub fn dispatch_response_method(resp_id: usize, method: &str, _args: &[f64]) -> Option<f64> {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(resp_id)]);
    {
        let guard = FETCH_RESPONSES.lock().unwrap();
        guard.get(&resp_id)?;
    }
    let resp_f64 = handle_to_f64(resp_id);
    unsafe {
        match method {
            "text" => {
                let promise = js_fetch_response_text(resp_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "json" => {
                let promise = js_fetch_response_json(resp_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "arrayBuffer" => {
                let promise = js_response_array_buffer(resp_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "blob" => {
                let promise = js_response_blob(resp_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "bytes" => {
                let promise = js_response_bytes(resp_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "formData" => {
                let promise = js_response_form_data(resp_f64);
                Some(f64::from_bits(JSValue::pointer(promise as *mut u8).bits()))
            }
            "clone" => Some(js_response_clone(resp_f64)),
            "textStream" => Some(js_response_text_stream(resp_f64)),
            _ => None,
        }
    }
}

/// Try to dispatch a method call on a FormData handle. Returns `None` for
/// unknown ids or methods.
#[doc(hidden)]
pub fn dispatch_form_data_method(form_id: usize, method: &str, args: &[f64]) -> Option<f64> {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(form_id)]);
    if !form_data_contains_handle(form_id) {
        return None;
    }
    let form_f64 = handle_to_f64(form_id);
    let arg = |i: usize| -> f64 {
        args.get(i)
            .copied()
            .unwrap_or(f64::from_bits(TAG_UNDEFINED))
    };
    unsafe {
        match method {
            "append" => Some(js_form_data_append(
                form_f64,
                args.first()
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
                args.get(1)
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
                args.get(2)
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
            )),
            "set" => Some(js_form_data_set(
                form_f64,
                args.first()
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
                args.get(1)
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
                args.get(2)
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
            )),
            "delete" => Some(js_form_data_delete(form_f64, arg(0))),
            "get" => Some(js_form_data_get(form_f64, arg(0))),
            "getAll" => Some(js_form_data_get_all(form_f64, arg(0))),
            "has" => Some(js_form_data_has(form_f64, arg(0))),
            "entries" | "Symbol.iterator" | "@@iterator" => Some(js_form_data_entries(form_f64)),
            "keys" => Some(js_form_data_keys(form_f64)),
            "values" => Some(js_form_data_values(form_f64)),
            "forEach" => {
                let cb = args
                    .first()
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED));
                let this_arg = args
                    .get(1)
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED));
                Some(form_data_for_each_with(form_f64, form_f64, cb, this_arg))
            }
            _ => None,
        }
    }
}

impl BlobData {
    fn interface(&self) -> &'static str {
        if self.file_name.is_some() {
            "File"
        } else {
            "Blob"
        }
    }
}

pub fn dispatch_blob_method(blob_id: usize, method: &str, args: &[f64]) -> Option<f64> {
    let interface = BLOB_REGISTRY.lock().unwrap().get(&blob_id)?.interface();
    let handle = handle_to_f64(blob_id);
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64_slice(args);
    let callee =
        perry_runtime::object::fetch_handle_property(blob_id, interface, method.as_bytes());
    if callee.is_undefined() {
        return None;
    }
    let args = perry_runtime::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
    Some(unsafe {
        perry_runtime::closure::js_native_call_value(
            f64::from_bits(callee.bits()),
            perry_runtime::JsThis::from_f64(handle),
            args.as_ptr(),
            args.len(),
        )
    })
}

pub fn dispatch_blob_property(blob_id: usize, prop: &str) -> Option<f64> {
    let _fetch_roots = lifecycle::pin_handles(&[handle_to_f64(blob_id)]);
    let text = {
        let guard = BLOB_REGISTRY.lock().unwrap();
        let blob = guard.get(&blob_id)?;
        match prop {
            "size" => return Some(blob.body.len() as f64),
            "type" => blob.content_type.clone(),
            "name" => blob.file_name.clone()?,
            "lastModified" => return blob.last_modified_ms,
            _ => {
                let interface = blob.interface();
                drop(guard);
                let value = perry_runtime::object::fetch_handle_property(
                    blob_id,
                    interface,
                    prop.as_bytes(),
                );
                return Some(f64::from_bits(value.bits()));
            }
        }
    };
    let p = js_string_from_bytes(text.as_ptr(), text.len() as u32);
    Some(f64::from_bits(JSValue::string_ptr(p).bits()))
}
