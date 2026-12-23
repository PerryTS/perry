use super::*;

pub(super) fn alloc_response(
    status: u16,
    status_text: String,
    headers: HeadersStore,
    body: Vec<u8>,
    body_present: bool,
) -> usize {
    let id = alloc_fetch_handle_id();
    FETCH_RESPONSES.lock().unwrap().insert(
        id,
        FetchResponse {
            props: 0,
            status,
            status_text,
            headers,
            body,
            body_present,
            body_used: false,
            type_name: "default".to_string(),
            url: String::new(),
            redirected: false,
            cached_headers: 0,
            cached_body_stream: None,
            body_stream: None,
            file_error: None,
        },
    );
    id
}

/// Validate a `ResponseInit` the way Node's `initializeResponse` does, in its
/// order: status range, then statusText, then the body/null-body-status
/// conflict. Shared by `new Response` and `Response.json` so the two
/// construction paths cannot disagree (#10360). Returns (status, statusText).
///
/// - `status`: NaN / 0.0 are the codegen "no status field" sentinels. Node
///   defaults missing status to 200; any explicit value is truncated toward
///   zero then range-checked against 200..=599 (199.9 → RangeError, 599.9 →
///   599). Refs #2640.
/// - `statusText`: Node defaults it to the empty string (NOT the canonical
///   reason phrase) and validates the reason-phrase token. Refs #2640.
/// - A body with a null-body status (204/205/304) is a TypeError in Node, but
///   Bun accepts it, so `--platform bun` programs skip the check.
pub(super) unsafe fn response_init(
    status: f64,
    status_text_ptr: *const StringHeader,
    body_present: bool,
) -> (u16, String) {
    let status_u16 = if status.is_nan() || status == 0.0 {
        200
    } else {
        let truncated = status.trunc();
        if !(200.0..=599.0).contains(&truncated) {
            throw_fetch_range_error(
                "init[\"status\"] must be in the range of 200 to 599, inclusive.",
            );
        }
        truncated as u16
    };
    let status_text = match string_from_header(status_text_ptr) {
        Some(s) => {
            if !is_valid_status_text(&s) {
                throw_fetch_type_error("Invalid statusText");
            }
            s
        }
        None => String::new(),
    };
    if body_present
        && is_null_body_status(status_u16)
        && perry_runtime::bun_compat::js_bun_platform_enabled() == 0
    {
        throw_fetch_type_error(&format!(
            "Response constructor: Invalid response status code {status_u16}"
        ));
    }
    (status_u16, status_text)
}

/// new Response(body, statusOpt, statusTextPtrOpt, headersHandleOpt)
/// - body_ptr: StringHeader for the body, or null (no body, or the stream /
///   bytes `js_response_body_init_ptr` handed over out of band)
/// - status: f64 (200 default)
/// - status_text_ptr: StringHeader for statusText, or null for ""
/// - headers_handle: f64 numeric handle from js_headers_new, or 0
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_response_new(
    body_ptr: *const StringHeader,
    status: f64,
    status_text_ptr: *const StringHeader,
    headers_handle: f64,
) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[status, headers_handle]);
    // Taking the stream can run an async-iterable body's JS: root the one
    // string argument still read afterwards.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let status_text = (!status_text_ptr.is_null()).then(|| scope.root_string_ptr(status_text_ptr));
    let (pending_bytes, file_error) = match take_pending_fetch_body() {
        Some(Err(error)) => (Some(Vec::new()), Some(error)),
        body => (body.and_then(Result::ok), None),
    };
    // Consume before validation so a throwing constructor cannot leak body
    // metadata into the next Response construction on this thread, and before
    // the stream, whose iterator's JS may construct one.
    let body_content_type = take_pending_fetch_body_content_type();
    let body_stream = take_pending_fetch_body_stream();
    // Lossless raw-byte read so binary bodies survive byte-for-byte (#5435).
    // A binary body arrives as bytes with a null pointer.
    let body_opt = dispatch::body_bytes_from_header(body_ptr).or(pending_bytes);
    let body_present = body_opt.is_some() || body_stream.is_some();
    let body = body_opt.unwrap_or_default();
    let status_text_ptr = status_text.map_or(std::ptr::null(), |h| h.get_raw_const_ptr());
    let (status_u16, status_text) = response_init(status, status_text_ptr, body_present);
    // `init.headers` is any HeadersInit (a Headers object, a record, an
    // iterable of pairs, a Proxy) or absent (`undefined`, or the 0.0
    // sentinel codegen passes when the init names no headers): copy it the
    // way `new Headers(init)` would, which throws for `null` as node does.
    let mut headers = match headers_handle.to_bits() {
        0 | TAG_UNDEFINED => HeadersStore::default(),
        _ => headers::headers_store_from_init(headers_handle),
    };
    if let Some(content_type) = body_content_type {
        if headers.get("content-type").is_none() {
            headers.set("content-type", &content_type);
        }
    }
    // A Response owns a private copy of the list: an init Headers object is
    // copied, never shared, and `response.headers` is born on its first read.
    let id = alloc_response(status_u16, status_text, headers, body, body_present);
    if file_error.is_some() {
        if let Some(resp) = FETCH_RESPONSES.lock().unwrap().get_mut(&id) {
            resp.file_error = file_error;
        }
    }
    if body_stream.is_some() {
        if let Some(resp) = FETCH_RESPONSES.lock().unwrap().get_mut(&id) {
            if let Some(stream_id) = body_stream {
                resp.body_stream = Some(stream_id.bits());
                resp.cached_body_stream = Some(stream_id.bits());
            }
        }
    }
    handle_to_f64(id)
}

/// response.headers — returns a Headers handle (f64). Lazily allocates a Headers entry
/// from the response's stored header HashMap if one doesn't exist yet.
#[unsafe(no_mangle)]
pub extern "C" fn js_response_get_headers(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    response_headers_handle(id)
}

/// response.clone() — duplicates the response (deep copy of body + headers)
#[unsafe(no_mangle)]
pub extern "C" fn js_response_clone(handle: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let id = handle_id(handle);
    // Neither the "already consumed" throw nor the stream tee (which can throw
    // and allocates) may run under the guard: a throw unwinds without running
    // `Drop`, leaving the registry locked for good, and the collector locks
    // this registry (`lifecycle`). Decide under the guard, act after it.
    let state = FETCH_RESPONSES.lock().unwrap().get(&id).map(|resp| {
        (
            resp.body_present && resp.body_used,
            resp.body_stream.map(crate::streams::RsRef::from_bits),
        )
    });
    let Some((consumed, stream_id)) = state else {
        return f64::from_bits(TAG_UNDEFINED);
    };
    if consumed
        || stream_id.is_some_and(|id| {
            let (locked, disturbed) = crate::streams::readable_body_state(id);
            locked || disturbed
        })
    {
        unsafe { throw_fetch_type_error("Response.clone: Body has already been consumed.") };
    }
    let teed = stream_id.map(|stream_id| unsafe { crate::streams::tee_readable_stream(stream_id) });
    let cloned = {
        let mut guard = FETCH_RESPONSES.lock().unwrap();
        guard.get_mut(&id).map(|resp| {
            let cloned_stream_id = teed.map(|(original, cloned)| {
                resp.body_stream = Some(original.bits());
                resp.cached_body_stream = Some(original.bits());
                cloned
            });
            FetchResponse {
                props: 0,
                status: resp.status,
                status_text: resp.status_text.clone(),
                headers: response_headers_snapshot(resp),
                body: resp.body.clone(),
                body_present: resp.body_present,
                body_used: false,
                type_name: resp.type_name.clone(),
                url: resp.url.clone(),
                redirected: resp.redirected,
                cached_headers: 0,
                cached_body_stream: cloned_stream_id.map(|s| s.bits()),
                body_stream: cloned_stream_id.map(|s| s.bits()),
                file_error: resp.file_error.clone(),
            }
        })
    };
    if let Some(new_resp) = cloned {
        let new_id = alloc_fetch_handle_id();
        FETCH_RESPONSES.lock().unwrap().insert(new_id, new_resp);
        return handle_to_f64(new_id);
    }
    f64::from_bits(TAG_UNDEFINED)
}
