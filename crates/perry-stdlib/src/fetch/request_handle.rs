//! Helpers for the `fetch(Request)` form — recovering a `Request` object's
//! url/method/body/headers from the registry and resolving the final fetch
//! inputs (with `init` overrides). Split out of `mod.rs` to keep it small.

/// Resolved inputs for a fetch call, after applying any `init` overrides over a
/// `Request` object's own fields.
pub(crate) struct FetchInputs {
    pub url: String,
    pub method: String,
    /// Request body as raw bytes — preserved byte-for-byte so binary payloads
    /// are never corrupted by a lossy UTF-8 round-trip.
    pub body: Option<Vec<u8>>,
    /// A body still to be read; `body` is then empty.
    pub body_stream: Option<crate::streams::RsRef>,
    /// The header fields in the order they are sent, one per (lowercase) name.
    pub custom_headers: Vec<(String, String)>,
    pub redirect: super::FetchRedirectMode,
}

impl FetchInputs {
    /// Add `name: value` unless the request already names that header, an
    /// empty value included.
    pub(crate) fn default_header(&mut self, name: &str, value: &str) {
        if !self.custom_headers.iter().any(|(sent, _)| sent == name) {
            self.custom_headers
                .push((name.to_string(), value.to_string()));
        }
    }
}

/// Fields recovered from a `Request` object for the `fetch(Request)` form.
struct RequestFetchFields {
    url: String,
    method: String,
    body: Option<Vec<u8>>,
    body_stream: Option<crate::streams::RsRef>,
    headers: Vec<(String, String)>,
    redirect: String,
}

/// The Request's body was read before `fetch(request)` inherited it.
struct RequestBodyUsed;

/// Recover url/method/body/headers from a live `Request` handle, or `None` when
/// the id isn't a live Request handle (e.g. a genuinely bad/undefined first arg).
/// Without an `init.body` (`inherit_body`), the fetch takes the Request's body
/// the way Node's `new Request(input, init)` does: the bytes move out, or the
/// stream is handed over still unread, and the Request is used, and a Request whose body was already used is refused.
fn request_fields_from_handle(
    maybe_handle: usize,
    inherit_body: bool,
) -> Option<Result<RequestFetchFields, RequestBodyUsed>> {
    let unusable = super::request_body_is_unusable(maybe_handle);
    let mut guard = super::REQUEST_REGISTRY.lock().unwrap();
    let req = guard.get_mut(&maybe_handle)?;
    let (body, body_stream) = if inherit_body && req.body.is_some() {
        if unusable {
            return Some(Err(RequestBodyUsed));
        }
        req.body_used = true;
        let stream = req.body_stream.map(crate::streams::RsRef::from_bits);
        (req.body.as_mut().map(std::mem::take), stream)
    } else {
        (None, None)
    };
    let headers = req.headers.request_fields();
    Some(Ok(RequestFetchFields {
        url: req.url.clone(),
        method: req.method.clone(),
        // Keep the body as raw bytes; never lossy-convert to `String` (which
        // would replace invalid UTF-8 with U+FFFD and corrupt binary bodies).
        body,
        body_stream,
        headers,
        redirect: req.redirect.clone(),
    }))
}

/// Resolve the final fetch inputs from the pre-extracted `init` strings,
/// recovering Request-object fields for the `fetch(Request)` form. `init`
/// members win over the Request's own fields (the WHATWG rule). Returns
/// `Err(error_bits)` for a missing/invalid URL.
pub(crate) fn resolve_fetch_inputs(
    url_from_header: Option<String>,
    method_from_header: Option<String>,
    body_bytes: Option<Vec<u8>>,
    url_handle: usize,
    pending_redirect: i32,
) -> Result<FetchInputs, u64> {
    let mut request_fields = if url_from_header.is_none() {
        match request_fields_from_handle(url_handle, body_bytes.is_none()) {
            Some(Err(RequestBodyUsed)) => {
                // Allocated after the registry guard is released (#8163).
                return Err(unsafe {
                    super::fetch_type_error_bits(
                        "Cannot construct a Request with a Request object that has already been used.",
                    )
                });
            }
            Some(Ok(fields)) => Some(fields),
            None => None,
        }
    } else {
        None
    };

    let url = match url_from_header {
        Some(u) => u,
        None => match request_fields.as_ref() {
            Some(rf) => rf.url.clone(),
            None => return Err(unsafe { super::fetch_error_bits("Invalid URL") }),
        },
    };

    let method = method_from_header
        .or_else(|| request_fields.as_ref().map(|rf| rf.method.clone()))
        .unwrap_or_else(|| "GET".to_string());

    // `body_bytes` is already raw bytes (binary bodies preserved byte-for-byte by
    // the caller's buffer/typed-array probe; string bodies read as their UTF-8
    // bytes), so use it as-is and only fall back to the Request's own body.
    let body = body_bytes.or_else(|| request_fields.as_mut().and_then(|rf| rf.body.take()));

    let body_stream = request_fields.as_ref().and_then(|rf| rf.body_stream);

    let custom_headers = request_fields
        .as_mut()
        .map(|rf| std::mem::take(&mut rf.headers))
        .unwrap_or_default();

    let redirect = match pending_redirect {
        1 => super::FetchRedirectMode::Follow,
        2 => super::FetchRedirectMode::Error,
        3 => super::FetchRedirectMode::Manual,
        -1 => {
            return Err(unsafe {
                super::fetch_type_error_bits(
                    "Request redirect mode must be follow, error, or manual",
                )
            });
        }
        _ => match request_fields.as_ref().map(|rf| rf.redirect.as_str()) {
            Some("error") => super::FetchRedirectMode::Error,
            Some("manual") => super::FetchRedirectMode::Manual,
            Some("follow") | None => super::FetchRedirectMode::Follow,
            Some(_) => {
                return Err(unsafe {
                    super::fetch_type_error_bits(
                        "Request redirect mode must be follow, error, or manual",
                    )
                });
            }
        },
    };

    let mut inputs = FetchInputs {
        url,
        method,
        body,
        body_stream,
        custom_headers,
        redirect,
    };
    // Fetch supplies this transport default; Request.headers itself stays empty
    // when the init did not specify headers. Preserve an explicit empty value.
    inputs.default_header("accept", "*/*");
    Ok(inputs)
}

#[cfg(test)]
mod tests {
    use super::resolve_fetch_inputs;

    /// The fields go out in list order (a map would shuffle them), repeated
    /// `set-cookie` entries combined, and the `accept` default comes last and
    /// only when the request does not name it.
    #[test]
    fn request_headers_are_sent_in_list_order() {
        let mut store = super::super::HeadersStore::default();
        for (name, value) in [
            ("x-h", "8"),
            ("set-cookie", "a=1"),
            ("X-C", "3"),
            ("x-a", "1"),
            ("set-cookie", "b=2"),
            ("x-h", "9"),
            ("x-b", ""),
        ] {
            store.append(name, value);
        }
        let mut inputs = super::FetchInputs {
            url: String::new(),
            method: String::new(),
            body: None,
            body_stream: None,
            custom_headers: store.request_fields(),
            redirect: super::super::FetchRedirectMode::Follow,
        };
        inputs.default_header("x-b", "kept empty");
        inputs.default_header("accept", "*/*");
        let sent: Vec<String> = inputs
            .custom_headers
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect();
        assert_eq!(
            sent,
            [
                "x-h=8, 9",
                "set-cookie=a=1, b=2",
                "x-c=3",
                "x-a=1",
                "x-b=",
                "accept=*/*"
            ]
        );
    }

    #[test]
    fn pending_redirect_code_selects_the_fetch_redirect_mode() {
        let _band = crate::fetch::handle_band_test_lock();
        use super::super::FetchRedirectMode;

        let resolve = |pending: i32| {
            resolve_fetch_inputs(
                Some("https://example.com/".to_string()),
                Some("GET".to_string()),
                None,
                0,
                pending,
            )
            .map(|inputs| inputs.redirect)
        };

        // 0 = "no `init.redirect`", which inherits the Request's mode — and
        // with no Request handle (`url_handle` 0) that is `follow`.
        assert_eq!(resolve(0).ok(), Some(FetchRedirectMode::Follow));
        assert_eq!(resolve(1).ok(), Some(FetchRedirectMode::Follow));
        assert_eq!(resolve(2).ok(), Some(FetchRedirectMode::Error));
        assert_eq!(resolve(3).ok(), Some(FetchRedirectMode::Manual));
        // -1 is the runtime bridge's "not follow/error/manual" verdict, which
        // must reject rather than silently fall back to following.
        assert!(resolve(-1).is_err());
    }
}
