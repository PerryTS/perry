//! Body/blob clone + response stream helpers, split from `fetch/mod.rs`
//! for the 2000-line file cap (#9682 added the shared TLS plumbing).

use super::*;

/// Clone the bytes backing the given Blob handle. Returns `None` for an
/// unknown handle.
#[doc(hidden)]
pub fn blob_bytes_clone(blob_id: usize) -> Option<Vec<u8>> {
    BLOB_REGISTRY
        .lock()
        .unwrap()
        .get(&blob_id)
        .map(|b| b.body.clone())
}

/// Each call creates an independent byte stream over the immutable contents.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_blob_stream(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    let bytes = blob_bytes_clone(id).unwrap_or_default();
    crate::streams::alloc_readable_from_bytes(bytes).value()
}

/// Shared `response.body` resolver used by both the typed codegen path
/// (`js_response_body`) and the untyped property dispatcher
/// (`dispatch_response_property`). Returns a single-chunk ReadableStream
/// handle over the buffered body, or `null` when the response carries no
/// body (`Response.body: ReadableStream | null`). The handle is a stream-band
/// registry handle (`streams::stream_value`), so the runtime
/// machinery answers `typeof` (`"object"`), `instanceof ReadableStream`,
/// and `.getReader()` / `reader.read()`. The stream id is cached on the
/// FetchResponse so `.body` is stable across reads — the spec mandates a
/// single stream, and a fresh one each call would silently unlock a held
/// reader (#1650).
pub(crate) fn response_body_stream(resp_id: usize) -> f64 {
    if FETCH_RESPONSES
        .lock()
        .unwrap()
        .get(&resp_id)
        .is_none_or(|r| !r.body_present)
    {
        return f64::from_bits(TAG_NULL);
    }
    if let Some(id) = FETCH_RESPONSES
        .lock()
        .unwrap()
        .get(&resp_id)
        .and_then(|r| r.body_stream)
        .map(crate::streams::RsRef::from_bits)
    {
        return id.value();
    }
    if let Some(id) = FETCH_RESPONSES
        .lock()
        .unwrap()
        .get(&resp_id)
        .and_then(|r| r.cached_body_stream)
        .map(crate::streams::RsRef::from_bits)
    {
        return id.value();
    }
    let stream = if let Some(error) = take_file_error(resp_id, false) {
        // The stream now carries the failed read of a `Bun.file` body.
        crate::streams::alloc_errored_readable(file_error_value(error))
    } else {
        let bytes = match FETCH_RESPONSES.lock().unwrap().get_mut(&resp_id) {
            Some(r) if r.body_present => std::mem::take(&mut r.body),
            Some(_) => return f64::from_bits(TAG_NULL),
            None => return f64::from_bits(TAG_NULL),
        };
        crate::streams::alloc_readable_from_bytes(bytes)
    };
    if let Some(resp) = FETCH_RESPONSES.lock().unwrap().get_mut(&resp_id) {
        resp.cached_body_stream = Some(stream.bits());
        resp.body_stream = Some(stream.bits());
    }
    stream.value()
}

/// The stream `util.inspect` prints for a response's body, without the effect
/// of a `body` read: a body no one has read yet shows an equivalent stream.
pub(crate) fn response_body_view(resp_id: usize) -> f64 {
    let (stream, used) = {
        let guard = FETCH_RESPONSES.lock().unwrap();
        match guard.get(&resp_id) {
            Some(r) if r.body_present => (r.body_stream.or(r.cached_body_stream), r.body_used),
            _ => return f64::from_bits(TAG_NULL),
        }
    };
    match stream {
        Some(bits) => crate::streams::RsRef::from_bits(bits).value(),
        None if used => crate::streams::alloc_read_body_stream().value(),
        None => crate::streams::alloc_readable_from_bytes(vec![0]).value(),
    }
}

/// `response.body` — `ReadableStream | null` per the Web Fetch spec. The
/// returned handle is a stream-band registry handle (`streams::stream_value`)
/// so the #1545 runtime machinery answers `typeof`/`instanceof`/method
/// dispatch; `null` when the response has no body. (#1650)
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_body(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    response_body_stream(handle_id(handle))
}

/// `response.textStream()`: the body piped through a `TextDecoderStream`, so
/// it consumes the body like the other readers; a null body yields an empty
/// stream.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_text_stream(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let resp_id = handle_id(handle);
    let locked = FETCH_RESPONSES
        .lock()
        .unwrap()
        .get(&resp_id)
        .and_then(|r| r.body_stream.map(crate::streams::RsRef::from_bits))
        .is_some_and(|id| crate::streams::readable_body_state(id).0);
    if locked || response_body_is_used(resp_id) {
        throw_fetch_type_error(BODY_ALREADY_USED_MESSAGE);
    }
    let body = response_body_stream(resp_id);
    if body.to_bits() == TAG_NULL {
        return crate::streams::alloc_closed_readable().value();
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let decoder = crate::streams::js_stream_web_text_decoder_stream_new(undefined, undefined);
    let text = crate::streams::js_readable_stream_pipe_through_pair(body, decoder, undefined);
    // The pipe's first read is deferred, but the body is already spoken for.
    if let Some(resp) = FETCH_RESPONSES.lock().unwrap().get_mut(&resp_id) {
        resp.body_used = true;
    }
    text
}

/// Response.json(value, init?) — static method. Allocates a Response with the
/// JSON-stringified body and `Content-Type: application/json`, honoring the
/// optional `init` (#2638): `init.status` (default 200), `init.statusText`
/// (default "" — Node does NOT derive it from the status code for this
/// factory) and `init.headers` (a Headers handle; user headers are applied
/// first, then `content-type` defaults to `application/json` only if the init
/// didn't already set it). The value is passed as NaN-boxed JSValue bits (f64).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_static_json(
    value: f64,
    init_status: f64,
    init_status_text_ptr: *const StringHeader,
    headers_handle: f64,
) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    // A `toJSON` or a getter of the data can collect, and both are read below it.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let status_text = scope.root_string_ptr(init_status_text_ptr);
    let init_headers = scope.root_nanbox_f64(headers_handle);
    // `JSON.stringify(data)`, which answers `undefined` for a value with no
    // JSON form.
    unsafe extern "C" {
        fn js_json_stringify_full(value: f64, replacer: f64, spacer: f64) -> i64;
    }
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let json = js_json_stringify_full(value, undefined, undefined) as u64;
    if json == TAG_UNDEFINED {
        throw_fetch_type_error("Value is not JSON serializable");
    }
    let str_ptr = perry_runtime::js_get_string_pointer_unified(f64::from_bits(json));
    let body_str = string_from_header(str_ptr as *const StringHeader).unwrap_or_default();
    // Same init validation as `new Response` (#10360): Node range-checks the
    // status, validates statusText (default "", not the reason phrase), and
    // rejects the always-present JSON body under a null-body status.
    let (status_u16, status_text) =
        super::response_ctor::response_init(init_status, status_text.get_raw_const_ptr(), true);
    // Start from any user-provided headers, then add the default content-type
    // only if the init headers didn't already set one.
    let mut headers = headers::headers_store_of(init_headers.get_nanbox_f64()).unwrap_or_default();
    if !headers.has("content-type") {
        headers.set("content-type", "application/json");
    }
    handle_to_f64(alloc_response(
        status_u16,
        status_text,
        headers,
        body_str.into_bytes(),
        true,
    ))
}

/// Response.redirect(url, status) — static method. Allocates a redirect response.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_static_redirect(
    url_ptr: *const StringHeader,
    status: f64,
) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[status]);
    let url = string_from_header(url_ptr).unwrap_or_default();
    let status_u16 = redirect_status_from_value(status);
    if !is_redirect_status(status_u16) {
        throw_fetch_range_error(&format!("Invalid status code {status_u16}"));
    }
    let location = match parse_redirect_location(&url) {
        Ok(location) => location,
        Err(_) => throw_fetch_type_error(&format!("Failed to parse URL from {url}")),
    };
    let mut headers = HeadersStore::default();
    headers.set("location", &location);
    handle_to_f64(alloc_response(
        status_u16 as u16,
        String::new(),
        headers,
        Vec::new(),
        false,
    ))
}

// ----------------- Request FFI -----------------
// The `Request` constructors (`js_request_new` / `js_request_new_from_init`)
// live in the `request_ctor` sibling module (re-exported below) to keep this
// file under the 2,000-line lint gate (#5458).

#[cfg(test)]
mod storage_tests {
    use super::*;
    #[test]
    fn clone_after_body_transfer_drives_both_tee_branches() {
        crate::test_runtime::initialize();
        let expected = vec![9; 65536];
        let id = alloc_response(
            200,
            "OK".into(),
            HeadersStore::default(),
            expected.clone(),
            true,
        );
        response_body_stream(id);
        let cloned = js_response_clone(handle_to_f64(id));
        assert_eq!(consume_response_body(handle_to_f64(id)).unwrap(), expected);
        assert_eq!(consume_response_body(cloned).unwrap(), expected);
    }
    #[test]
    fn consumption_releases_the_responses_native_body_capacity() {
        let expected = vec![7; 65536];
        let id = alloc_response(
            200,
            "OK".into(),
            HeadersStore::default(),
            expected.clone(),
            true,
        );
        assert_eq!(consume_response_body(handle_to_f64(id)).unwrap(), expected);
        let retained = FETCH_RESPONSES.lock().unwrap()[&id].body.capacity();
        assert_eq!(
            retained, 0,
            "consumed native body must not remain allocated"
        );
        assert!(consume_response_body(handle_to_f64(id)).is_err());
    }
    #[test]
    fn body_stream_becomes_the_owner_and_body_methods_drain_it() {
        crate::test_runtime::initialize();
        let expected = vec![8; 65536];
        let id = alloc_response(
            200,
            "OK".into(),
            HeadersStore::default(),
            expected.clone(),
            true,
        );
        let stream = response_body_stream(id);
        assert_eq!(stream.to_bits(), response_body_stream(id).to_bits());
        let retained = FETCH_RESPONSES.lock().unwrap()[&id].body.capacity();
        assert_eq!(retained, 0);
        assert_eq!(consume_response_body(handle_to_f64(id)).unwrap(), expected);
    }
}

pub(crate) fn response_body_is_used(resp_id: usize) -> bool {
    let state = FETCH_RESPONSES.lock().unwrap().get(&resp_id).map(|r| {
        (
            r.body_used,
            r.body_stream.map(crate::streams::RsRef::from_bits),
        )
    });
    state.is_some_and(|(used, stream)| {
        used || stream.is_some_and(|id| crate::streams::readable_body_state(id).1)
    })
}
