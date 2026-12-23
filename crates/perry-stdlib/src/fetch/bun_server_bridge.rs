//! Registry bridge for the `Bun.serve` adapter in `perry-ext-http`.
//!
//! Fetch `Request` and `Response` values are numeric handles owned by this
//! module, so the external HTTP provider cannot safely inspect their private
//! registries. These two FFI helpers exchange copied request/response snapshots
//! as JSON while keeping registry access here.

use super::*;

#[derive(serde::Deserialize)]
struct BunHttpRequestSnapshot {
    url: String,
    method: String,
    headers: Vec<(String, String)>,
}

#[derive(serde::Serialize)]
struct BunHttpResponseSnapshot {
    status: u16,
    status_text: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    /// The body is still being produced: `body` is empty and
    /// [`js_bun_http_response_reader`] hands its chunks over.
    streaming: bool,
}

/// Construct a Fetch `Request` from a server-side HTTP request snapshot.
///
/// The `body_len` bytes at `body` are copied; an empty body is no body.
/// Returns `undefined` when `snapshot_ptr` is null or malformed.
///
/// # Safety
/// `snapshot_ptr` must be null or a live Perry `StringHeader`, and `body`
/// readable for `body_len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_bun_http_request_from_json(
    snapshot_ptr: *const StringHeader,
    body: *const u8,
    body_len: usize,
) -> f64 {
    let body = (body_len != 0).then(|| std::slice::from_raw_parts(body, body_len).to_vec());
    let Some(snapshot_json) = string_from_header(snapshot_ptr) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    let Ok(snapshot) = serde_json::from_str::<BunHttpRequestSnapshot>(&snapshot_json) else {
        return f64::from_bits(TAG_UNDEFINED);
    };

    let mut headers = HeadersStore::default();
    for (name, value) in snapshot.headers {
        headers.append(&name, &value);
    }

    // Allocating the default AbortSignal can collect, so do it before taking
    // the request-registry lock (see fetch::gc's locking contract).
    let signal = body_metadata::signal_or_default(f64::from_bits(TAG_UNDEFINED));
    let id = alloc_fetch_handle_id();
    let record = RequestRecord {
        props: 0,
        url: snapshot.url,
        method: snapshot.method,
        body,
        body_used: false,
        headers,
        destination: String::new(),
        referrer: "about:client".to_string(),
        referrer_policy: String::new(),
        mode: "cors".to_string(),
        credentials: "same-origin".to_string(),
        cache: "default".to_string(),
        redirect: "follow".to_string(),
        integrity: String::new(),
        keepalive: false,
        duplex: "half".to_string(),
        signal,
        cached_headers: 0,
        body_error: None,
        read_body_stream_id: None,
    };
    gc::ensure_gc_registered();
    REQUEST_REGISTRY.lock().unwrap().insert(id, record);
    handle_to_f64(id)
}

/// The error a Bun.serve response's body raises when it is sent, or
/// `undefined`. A `Bun.file` body whose file cannot be read rejects with the
/// read's ENOENT-style error, which Bun.serve hands to its `error` handler.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_http_response_body_error(response_handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[response_handle]);
    let id = handle_id(response_handle);
    take_response_file_error(id)
        .or_else(|| {
            // `response.body` moves the failure into the stream.
            let stream = FETCH_RESPONSES.lock().unwrap().get(&id)?.body_stream?;
            crate::streams::errored_readable_reason(crate::streams::RsRef::from_bits(stream))
        })
        .unwrap_or(f64::from_bits(TAG_UNDEFINED))
}

/// Consume a Fetch `Response` and return its observable wire snapshot as JSON.
///
/// Returns null for a non-Response handle or an already-consumed body. Header
/// mutations made through `response.headers` are included.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_http_response_snapshot_json(response_handle: f64) -> *mut StringHeader {
    let _fetch_roots = lifecycle::pin_handles(&[response_handle]);
    let response_id = handle_id(response_handle);
    if !FETCH_RESPONSES.lock().unwrap().contains_key(&response_id) {
        return std::ptr::null_mut();
    }
    let streaming = live_body(response_id).is_some();
    let body = if streaming {
        Vec::new()
    } else if let Ok(body) = consume_response_body(response_handle) {
        body
    } else {
        return std::ptr::null_mut();
    };
    let snapshot = {
        let guard = FETCH_RESPONSES.lock().unwrap();
        let Some(response) = guard.get(&response_id) else {
            return std::ptr::null_mut();
        };
        let headers = response_headers_snapshot(response);
        BunHttpResponseSnapshot {
            status: response.status,
            status_text: response.status_text.clone(),
            headers: headers.entries,
            body,
            streaming,
        }
    };
    let Ok(json) = serde_json::to_string(&snapshot) else {
        return std::ptr::null_mut();
    };
    js_string_from_bytes(json.as_ptr(), json.len() as u32)
}

/// The stream of an unread body that has not ended yet.
fn live_body(response_id: usize) -> Option<crate::streams::RsRef> {
    let stream = {
        let guard = FETCH_RESPONSES.lock().unwrap();
        let response = guard.get(&response_id)?;
        if response.body_used || !response.body_present {
            return None;
        }
        crate::streams::RsRef::from_bits(response.body_stream?)
    };
    let (locked, disturbed) = crate::streams::readable_body_state(stream);
    (!locked && !disturbed && crate::streams::readable_is_live(stream)).then_some(stream)
}

/// Consume the live stream body of a Fetch `Response` and return its reader,
/// or `undefined` for any other body.
#[unsafe(no_mangle)]
pub extern "C" fn js_bun_http_response_reader(response_handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[response_handle]);
    let id = handle_id(response_handle);
    let Some(stream) = live_body(id) else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    if let Some(response) = FETCH_RESPONSES.lock().unwrap().get_mut(&id) {
        response.body_used = true;
    }
    unsafe { crate::streams::js_readable_stream_get_reader(stream.value()) }
}

/// Start a read whose outcome [`js_bun_http_body_take`] reports.
///
/// # Safety
/// `reader` is a reader [`js_bun_http_response_reader`] returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_bun_http_body_read(reader: f64) -> *mut perry_runtime::Promise {
    let read = crate::streams::js_reader_read(reader);
    perry_runtime::promise::js_promise_mark_internally_handled(read);
    read
}

/// `js_bun_http_body_take`: the read has not settled.
const BODY_PENDING: i32 = 0;
/// A chunk was passed to the sink.
const BODY_CHUNK: i32 = 1;
/// The stream ended.
const BODY_DONE: i32 = 2;
/// The stream failed, or produced a chunk that is not bytes.
const BODY_FAILED: i32 = 3;

/// The outcome of a read. A chunk's bytes go to `sink`; a failure is printed,
/// as Bun does: the head is out, so no `error` handler can answer it.
///
/// # Safety
/// `read` came from [`js_bun_http_body_read`], and `sink` accepts `ctx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_bun_http_body_take(
    read: *mut perry_runtime::Promise,
    sink: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize),
    ctx: *mut std::ffi::c_void,
) -> i32 {
    match perry_runtime::promise::js_promise_state(read) {
        0 => return BODY_PENDING,
        1 => {}
        _ => {
            let reason = perry_runtime::promise::js_promise_reason(read);
            perry_runtime::builtins::js_console_error_dynamic(reason);
            return BODY_FAILED;
        }
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let result = scope.root_nanbox_f64(perry_runtime::promise::js_promise_value(read));
    let field = |name: &[u8]| {
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let object = perry_runtime::value::js_nanbox_get_pointer(result.get_nanbox_f64());
        perry_runtime::object::js_object_get_field_by_name(object as *const _, key)
    };
    if perry_runtime::value::js_is_truthy(f64::from_bits(field(b"done").bits())) != 0 {
        return BODY_DONE;
    }
    match crate::streams::body_chunk_bytes(field(b"value").bits()) {
        Some(bytes) => {
            sink(ctx, bytes.as_ptr(), bytes.len());
            BODY_CHUNK
        }
        None => {
            let error = fetch_type_error_bits(
                "A Response stream chunk must be a string, ArrayBufferView or ArrayBuffer",
            );
            perry_runtime::builtins::js_console_error_dynamic(f64::from_bits(error));
            BODY_FAILED
        }
    }
}

/// Cancel a body nobody will receive: its source's `cancel()` runs.
///
/// # Safety
/// `reader` is a reader [`js_bun_http_response_reader`] returned.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_bun_http_body_cancel(reader: f64) {
    let canceled = crate::streams::js_reader_cancel(reader, f64::from_bits(TAG_UNDEFINED));
    perry_runtime::promise::js_promise_mark_internally_handled(canceled);
}
