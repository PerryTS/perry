//! Preserve Request identity until construction, including init overrides.
use super::*;
use perry_runtime::gc::RuntimeHandleScope;

/// Construct from the original JS input, rather than its URL alone (#10380).
///
/// # Safety
/// Both arguments must be valid NaN-boxed JS values.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_request_new_from_input(input: f64, init: f64) -> f64 {
    let _fetch_roots = lifecycle::pin_handles(&[input, init]);
    let scope = RuntimeHandleScope::new();
    let input_root = scope.root_nanbox_f64(input);
    let init_root = scope.root_nanbox_f64(init);
    // Subclasses carry their native Request in a hidden field. Unwrapping
    // can allocate, so keep the wrapper and init rooted first; then pin the
    // recovered registry handle for the rest of construction.
    let native_input = perry_runtime::object::js_fetch_unwrap_handle(input_root.get_nanbox_f64());
    let _source_pin = lifecycle::pin_handles(&[native_input]);
    let source_id = handle_id(native_input);
    let source = REQUEST_REGISTRY.lock().unwrap().get(&source_id).cloned();
    let from_request = source.is_some();
    let mut request = source.unwrap_or_else(|| {
        let url = js_request_input_to_url(input_root.get_nanbox_f64());
        RequestRecord {
            props: 0,
            url: string_from_header(url).unwrap_or_default(),
            method: "GET".to_string(),
            body: None,
            body_used: false,
            headers: HeadersStore::default(),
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
            signal: f64::from_bits(TAG_UNDEFINED),
            cached_headers: 0,
            body_stream: None,
        }
    });
    let signal_root = scope.root_nanbox_f64(request.signal);
    request.headers = request_headers_snapshot(&request);
    request.cached_headers = 0;
    // The input keeps its stream, which the getters below can move, until the
    // transfer at the end.
    request.body_stream = None;
    request.body_used = false;

    // Re-read the rooted init after allocating the key: a getter may allocate
    // or run user JS, and the following field read must see its relocated value.
    let has_init_member = Cell::new(false);
    let field = |name: &[u8]| -> f64 {
        if matches!(
            init_root.get_nanbox_f64().to_bits(),
            TAG_UNDEFINED | TAG_NULL
        ) {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = perry_runtime::value::js_nanbox_string(key as i64);
        let value =
            perry_runtime::object::js_object_get_property_key(init_root.get_nanbox_f64(), key);
        if value.to_bits() != TAG_UNDEFINED {
            has_init_member.set(true);
        }
        value
    };
    let string_field = |name: &[u8]| -> Option<String> {
        let value = field(name);
        if value.to_bits() == TAG_UNDEFINED {
            return None;
        }
        let ptr = perry_runtime::value::js_jsvalue_to_string(value);
        string_from_header(ptr)
    };

    // Read each init member once. An absent (or undefined) member inherits;
    // an explicit headers value replaces the whole header list.
    let body_root = scope.root_nanbox_f64(js_response_body_convert(field(b"body")));
    if let Some(value) = string_field(b"cache") {
        request.cache = value;
    }
    if let Some(value) = string_field(b"credentials") {
        request.credentials = value;
    }
    let duplex = string_field(b"duplex");
    if let Some(value) = duplex.as_ref() {
        if value != "half" {
            throw_fetch_type_error("Request duplex must be half");
        }
        request.duplex = value.clone();
    }
    let headers = field(b"headers");
    if headers.to_bits() != TAG_UNDEFINED {
        request.headers = headers::headers_store_from_init(headers);
    }
    if let Some(value) = string_field(b"integrity") {
        request.integrity = value;
    }
    let keepalive = field(b"keepalive");
    if keepalive.to_bits() != TAG_UNDEFINED {
        request.keepalive = body_metadata::bool_from_js(keepalive);
    }
    if let Some(value) = string_field(b"method") {
        if value.is_empty()
            || !value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
        {
            throw_fetch_type_error(&format!("'{value}' is not a valid HTTP method."));
        }
        if is_forbidden_method(&value.to_ascii_uppercase()) {
            throw_fetch_type_error(&format!("'{value}' HTTP method is unsupported."));
        }
        request.method = normalize_method(&value);
    }
    if let Some(value) = string_field(b"mode") {
        request.mode = value;
    }
    if let Some(value) = string_field(b"redirect") {
        request.redirect = value;
    }
    let referrer = string_field(b"referrer");
    let referrer_policy = string_field(b"referrerPolicy");
    let signal = field(b"signal");
    if signal.to_bits() != TAG_UNDEFINED {
        if signal.to_bits() != TAG_NULL
            && perry_runtime::event_target_hook_slots::js_abort_signal_resolve_ptr(signal).is_null()
        {
            throw_fetch_type_error("Request signal must be an AbortSignal");
        }
        signal_root.set_nanbox_f64(signal);
    }

    for (name, value, allowed) in [
        (
            "cache",
            request.cache.as_str(),
            &[
                "default",
                "no-store",
                "reload",
                "no-cache",
                "force-cache",
                "only-if-cached",
            ][..],
        ),
        (
            "credentials",
            request.credentials.as_str(),
            &["omit", "same-origin", "include"][..],
        ),
        (
            "mode",
            request.mode.as_str(),
            &["cors", "same-origin", "no-cors"][..],
        ),
        (
            "redirect",
            request.redirect.as_str(),
            &["follow", "error", "manual"][..],
        ),
    ] {
        if !allowed.contains(&value) {
            throw_fetch_type_error(&format!("Invalid Request {name}: {value}"));
        }
    }
    if request.cache == "only-if-cached" && request.mode != "same-origin" {
        throw_fetch_type_error("only-if-cached requires same-origin mode");
    }

    if has_init_member.get() {
        request.referrer = referrer.unwrap_or_else(|| "about:client".to_string());
        request.referrer_policy = referrer_policy.unwrap_or_default();
    }

    let has_override_body = !matches!(
        body_root.get_nanbox_f64().to_bits(),
        TAG_UNDEFINED | TAG_NULL
    );
    if (request.body.is_some() || has_override_body)
        && matches!(request.method.as_str(), "GET" | "HEAD")
    {
        throw_fetch_type_error("Request with GET/HEAD method cannot have body.");
    }
    let mut body_stream = None;
    if has_override_body {
        // The body's bytes are copied before the stream is taken, which may
        // run an async iterable's JS.
        let ptr = js_response_body_init_ptr(body_root.get_nanbox_f64()) as *const StringHeader;
        let bytes = dispatch::body_bytes_from_header(ptr).map(Ok);
        let bytes = bytes.or_else(take_pending_fetch_body).transpose();
        let content_type = take_pending_fetch_body_content_type();
        let stream =
            take_pending_fetch_body_stream().map(|stream| scope.root_nanbox_f64(stream.value()));
        if stream.is_some() {
            if request.keepalive {
                throw_fetch_type_error("keepalive");
            }
            if duplex.is_none() {
                throw_fetch_type_error(
                    "RequestInit: duplex option is required when sending a body.",
                );
            }
            if !matches!(request.mode.as_str(), "same-origin" | "cors") {
                throw_fetch_type_error("Streaming requests require same-origin or cors mode");
            }
        }
        // A file that could not be read is a stream that fails: every reader of
        // the body and `fetch` raise the error of the read.
        let (bytes, unread) = match bytes {
            Ok(bytes) => (bytes, None),
            Err(error) => {
                let error = file_error_value(error);
                let stream = crate::streams::alloc_errored_readable(error);
                (None, Some(scope.root_nanbox_f64(stream.value())))
            }
        };
        body_stream = stream.or(unread);
        request.body = if body_stream.is_some() {
            Some(Vec::new())
        } else {
            bytes
        };
        if let Some(content_type) = content_type {
            if !request.headers.has("content-type") {
                request.headers.set("content-type", &content_type);
            }
        }
    } else if from_request && request.body.is_some() {
        // Transfer only after validation. An override body leaves the input's
        // body untouched; inheriting consumes it, including an empty body.
        if request_body_is_unusable(source_id) {
            throw_fetch_type_error(
                "Cannot construct a Request with a Request object that has already been used.",
            );
        }
        let stream = {
            let mut registry = REQUEST_REGISTRY.lock().unwrap();
            let source = registry.get_mut(&source_id).expect("pinned Request");
            source.body_used = true;
            source.body_stream
        };
        body_stream = stream.map(|bits| {
            let proxy = crate::streams::proxy_readable(crate::streams::RsRef::from_bits(bits));
            scope.root_nanbox_f64(proxy.value())
        });
    }
    request.signal = body_metadata::signal_or_default(signal_root.get_nanbox_f64());
    request.body_stream = body_stream.map(|stream| stream.get_nanbox_u64());
    let id = alloc_fetch_handle_id();
    gc::ensure_gc_registered();
    REQUEST_REGISTRY.lock().unwrap().insert(id, request);
    handle_to_f64(id)
}
