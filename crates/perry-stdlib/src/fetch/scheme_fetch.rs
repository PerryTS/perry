//! The Fetch standard's "scheme fetch" for every scheme but `http(s)`, as
//! Node's undici answers it: `blob:` and `data:` are served from memory,
//! `about:`, `file:` and any other scheme are network errors. The turnloop
//! engine carries `http(s)` only, so these are settled here, before it.
//!
//! The response owns its bytes: a `blob:` URL is resolved when `fetch()` is
//! called and the Blob's bytes (or the requested range of them) are copied
//! once into the response, so revoking the URL or dropping the Blob later
//! does not touch a started fetch.

use super::transport_error::{FetchFailure, Rejection};
use super::*;
use crate::common::async_bridge::queue_promise_resolution_with_abort;

struct Local {
    status: u16,
    status_text: &'static str,
    headers: HeadersStore,
    body: Vec<u8>,
    /// False for a HEAD response: its body is null.
    body_present: bool,
}

/// Settle `promise_ptr` for a request whose URL is not `http(s)`. Returns
/// false, touching nothing, for an `http(s)` URL, one that does not parse, or
/// one a browser page resolves: those belong to the engine, which also gives
/// the parse failure its rejection.
pub(super) fn settle(
    url: &str,
    method: &str,
    headers: &[(String, String)],
    signal: Option<&perry_runtime::gc::RuntimeHandle<'_>>,
    promise_ptr: usize,
) -> bool {
    let Ok(mut parsed) = url::Url::parse(url) else {
        return false;
    };
    if matches!(parsed.scheme(), "http" | "https") {
        return false;
    }
    #[cfg(target_os = "wasi")]
    if is_the_pages(&parsed) {
        return false;
    }
    // The response URL is the request URL without its fragment.
    parsed.set_fragment(None);
    match fetch(url, &parsed, method, headers) {
        Ok(local) => {
            let id = alloc_fetch_handle_id();
            FETCH_RESPONSES.lock().unwrap().insert(
                id,
                FetchResponse {
                    props: 0,
                    status: local.status,
                    status_text: local.status_text.to_string(),
                    headers: local.headers,
                    body: local.body,
                    body_present: local.body_present,
                    body_used: false,
                    type_name: "basic".to_string(),
                    url: parsed.into(),
                    redirected: false,
                    cached_headers: 0,
                    cached_body_stream: None,
                    body_stream: None,
                    file_error: None,
                },
            );
            queue_promise_resolution_with_abort(
                promise_ptr,
                true,
                handle_to_f64(id).to_bits(),
                signal.map(abort_bridge::signal_key),
            );
        }
        Err(rejection) => {
            // Build the error on this agent so an abort can replace it in
            // the same queue as a success. This may move the signal, so its
            // key is read afterwards.
            let bits = rejection.into_js_bits();
            let key = signal.map(abort_bridge::signal_key);
            queue_promise_resolution_with_abort(promise_ptr, false, bits, key);
        }
    }
    true
}

/// A browser page answers every scheme but what the program itself holds: a
/// `data:` URL and the `blob:` URLs it created.
#[cfg(target_os = "wasi")]
fn is_the_pages(url: &url::Url) -> bool {
    let held = match url.scheme() {
        "data" => true,
        "blob" => crate::fetch_blob::object_url_blob_id(url.as_str()).is_some(),
        _ => false,
    };
    !held && crate::turnloop_client::web::has_page()
}

fn network_error(message: &str) -> Rejection {
    Rejection::Failure(FetchFailure::refused(message, None))
}

fn fetch(
    input: &str,
    url: &url::Url,
    method: &str,
    headers: &[(String, String)],
) -> Result<Local, Rejection> {
    // `new Request()` checks the URL and the method before any scheme fetch.
    if !url.username().is_empty() || url.password().is_some() {
        return Err(Rejection::credentials(input));
    }
    if http::Method::from_bytes(method.as_bytes()).is_err() {
        return Err(Rejection::invalid_method(method));
    }
    if ["CONNECT", "TRACE", "TRACK"]
        .iter()
        .any(|m| method.eq_ignore_ascii_case(m))
    {
        return Err(Rejection::forbidden_method(method));
    }
    match url.scheme() {
        "blob" => blob(url, method, headers),
        "data" => data(url, method),
        "about" => Err(network_error("about scheme is not supported")),
        "file" => Err(network_error("not implemented... yet...")),
        _ => Err(network_error("unknown scheme")),
    }
}

fn blob(url: &url::Url, method: &str, headers: &[(String, String)]) -> Result<Local, Rejection> {
    if url.query().is_some_and(|query| !query.is_empty()) {
        return Err(network_error(
            "NetworkError when attempting to fetch resource.",
        ));
    }
    let invalid = || network_error("invalid method");
    if !method.eq_ignore_ascii_case("GET") {
        return Err(invalid());
    }
    let id = crate::fetch_blob::object_url_blob_id(url.as_str()).ok_or_else(invalid)?;
    // The header list's `range` value: repeated entries combine with ", ",
    // as `Headers.get` combines them (and the result is then not one range).
    let mut range: Option<String> = None;
    for (_, value) in headers
        .iter()
        .filter(|(name, _)| name.eq_ignore_ascii_case("range"))
    {
        match &mut range {
            Some(combined) => {
                combined.push_str(", ");
                combined.push_str(value);
            }
            None => range = Some(value.clone()),
        }
    }
    let (body, content_type, full_length, content_range) = {
        let registry = BLOB_REGISTRY.lock().unwrap();
        let blob = registry.get(&id).ok_or_else(invalid)?;
        let full_length = blob.body.len();
        match range.as_deref() {
            None => (
                blob.body.clone(),
                blob.content_type.clone(),
                full_length,
                None,
            ),
            Some(value) => {
                let (start, end) = blob_range(value, full_length as f64)?;
                let (from, to) = blob_slice_bounds(start, end + 1.0, full_length);
                (
                    blob.body[from..to].to_vec(),
                    blob.content_type.clone(),
                    full_length,
                    Some((start, end)),
                )
            }
        }
    };
    let mut response_headers = HeadersStore::default();
    response_headers.append("content-length", &body.len().to_string());
    let (status, status_text) = match content_range {
        None => (200, "OK"),
        Some((start, end)) => {
            let content_range = format!(
                "bytes {}-{}/{full_length}",
                js_number_text(start),
                js_number_text(end)
            );
            response_headers.append("content-range", &content_range);
            (206, "Partial Content")
        }
    };
    response_headers.append("content-type", &content_type);
    Ok(Local {
        status,
        status_text,
        headers: response_headers,
        body,
        body_present: true,
    })
}

/// The range a `Range` header selects from a Blob of `full_length` bytes,
/// as (first, last) positions, with undici's arithmetic: a suffix range
/// counts back from the end and is not clamped, so its first position can be
/// negative (`bytes=-99` of 11 bytes is `-88..10`) and the slice then clamps.
fn blob_range(value: &str, full_length: f64) -> Result<(f64, f64), Rejection> {
    let (start, end) =
        simple_range(value).ok_or_else(|| network_error("failed to fetch the data URL"))?;
    match start {
        None => {
            let suffix = end.unwrap_or(0.0);
            let start = full_length - suffix;
            Ok((start, start + suffix - 1.0))
        }
        Some(start) => {
            if start >= full_length {
                return Err(network_error(
                    "Range start is greater than the blob's size.",
                ));
            }
            let end = match end {
                Some(end) if end < full_length => end,
                _ => full_length - 1.0,
            };
            Ok((start, end))
        }
    }
}

/// `Blob.prototype.slice(start, end)`'s relative positions, as byte offsets.
fn blob_slice_bounds(start: f64, end: f64, size: usize) -> (usize, usize) {
    let relative = |position: f64| {
        let size = size as f64;
        if position < 0.0 {
            (size + position).max(0.0)
        } else {
            position.min(size)
        }
    };
    let from = relative(start) as usize;
    let to = (relative(end) as usize).max(from);
    (from, to)
}

/// The Fetch standard's "parse a single range header value" with whitespace
/// allowed: `bytes=<first>-<last>` where either number may be absent, but not
/// both, and first must not exceed last. Numbers are read as JavaScript
/// reads a digit string.
fn simple_range(value: &str) -> Option<(Option<f64>, Option<f64>)> {
    // A header value carries no leading or trailing HTTP whitespace.
    let data = value.trim_matches(|c| matches!(c, '\t' | '\n' | '\r' | ' '));
    let rest = data.strip_prefix("bytes")?;
    let skip_space = |s: &str| s.trim_start_matches(['\t', ' ']).to_string();
    let rest = skip_space(rest);
    let rest = skip_space(rest.strip_prefix('=')?);
    let digits = |s: &str| -> (Option<f64>, String) {
        let n = s.bytes().take_while(u8::is_ascii_digit).count();
        let number = (n > 0).then(|| s[..n].parse::<f64>().unwrap_or(f64::INFINITY));
        (number, s[n..].to_string())
    };
    let (start, rest) = digits(&rest);
    let rest = skip_space(&rest);
    let rest = skip_space(rest.strip_prefix('-')?);
    let (end, rest) = digits(&rest);
    if !rest.is_empty() {
        return None;
    }
    match (start, end) {
        (None, None) => None,
        (Some(start), Some(end)) if start > end => None,
        range => Some(range),
    }
}

/// A position as JavaScript prints it (`-1e+23` for a huge suffix range).
fn js_number_text(value: f64) -> String {
    let text = perry_runtime::string::js_number_to_string(value);
    // SAFETY: `js_number_to_string` returns a live string header.
    unsafe { string_from_header(text) }.unwrap_or_default()
}

fn data(url: &url::Url, method: &str) -> Result<Local, Rejection> {
    let (mime_type, body) =
        process_data_url(url).ok_or_else(|| network_error("failed to fetch the data URL"))?;
    let mut headers = HeadersStore::default();
    headers.append("Content-Type", &mime_type);
    // Any method is served; a HEAD response's body is null.
    let head = method.eq_ignore_ascii_case("HEAD");
    Ok(Local {
        status: 200,
        status_text: "OK",
        headers,
        body: if head { Vec::new() } else { body },
        body_present: !head,
    })
}

/// The Fetch standard's `data:` URL processor: the serialized MIME type and
/// the body bytes, or `None` for failure. `url` has no fragment.
pub(crate) fn process_data_url(url: &url::Url) -> Option<(String, Vec<u8>)> {
    let input = url.as_str().strip_prefix("data:")?;
    let (mime_type, encoded_body) = input.split_once(',')?;
    let mut mime_type = mime_type
        .trim_matches(|c| matches!(c, '\t' | '\n' | '\x0c' | '\r' | ' '))
        .to_string();
    let mut body = percent_decode(encoded_body.as_bytes());
    // `;base64`, after any spaces, ends a base64 body's MIME type.
    let base64 = mime_type.len() >= 6
        && mime_type[mime_type.len() - 6..].eq_ignore_ascii_case("base64")
        && mime_type[..mime_type.len() - 6]
            .trim_end_matches(' ')
            .ends_with(';');
    if base64 {
        body = perry_runtime::string::forgiving_base64_decode(&body)?;
        mime_type.truncate(mime_type.len() - 6);
        mime_type.truncate(mime_type.trim_end_matches(' ').len() - 1);
    }
    if mime_type.starts_with(';') {
        mime_type.insert_str(0, "text/plain");
    }
    let mime_type = perry_runtime::util_mime::parse_and_serialize_mime_type(&mime_type)
        .unwrap_or_else(|| "text/plain;charset=US-ASCII".to_string());
    Some((mime_type, body))
}

/// URL percent-decoding: `%` and two hex digits is that byte; anything else,
/// a malformed `%` included, is itself.
fn percent_decode(input: &[u8]) -> Vec<u8> {
    let hex = |b: u8| (b as char).to_digit(16);
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        if input[i] == b'%'
            && let (Some(hi), Some(lo)) = (
                input.get(i + 1).copied().and_then(hex),
                input.get(i + 2).copied().and_then(hex),
            )
        {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(input[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data_url(input: &str) -> Option<(String, Vec<u8>)> {
        let mut url = url::Url::parse(input).unwrap();
        url.set_fragment(None);
        process_data_url(&url)
    }

    #[test]
    fn data_url_processor_matches_the_standard() {
        let ok = |input: &str, mime: &str, body: &[u8]| {
            assert_eq!(
                data_url(input),
                Some((mime.to_string(), body.to_vec())),
                "{input}"
            )
        };
        ok("data:,a%20b", "text/plain;charset=US-ASCII", b"a b");
        ok("data:text/plain;base64,aGk=", "text/plain", b"hi");
        ok("data:;base64,aG k", "text/plain;charset=US-ASCII", b"hi");
        ok("data:text/plain; base64 ,aGk=", "text/plain", b"hi");
        ok("data:text/plain;base64,a%47k=", "text/plain", b"hi");
        ok(
            "data:TEXT/PLAIN;CHARSET=\"utf-8\",x",
            "text/plain;charset=utf-8",
            b"x",
        );
        ok(
            "data:text/plain;a=\"b;c\";d=e,x",
            "text/plain;a=\"b;c\";d=e",
            b"x",
        );
        ok("data:text/plain;bad param;x=y,z", "text/plain;x=y", b"z");
        ok("data:nonsense,x", "text/plain;charset=US-ASCII", b"x");
        ok(
            "data:,%FF%00%zz",
            "text/plain;charset=US-ASCII",
            b"\xff\x00%zz",
        );
        ok("data:,x#frag", "text/plain;charset=US-ASCII", b"x");
        assert_eq!(data_url("data:nocomma"), None);
        assert_eq!(data_url("data:;base64,aGk=="), None);
        assert_eq!(data_url("data:;base64,a"), None);
    }

    #[test]
    fn range_header_values() {
        assert_eq!(simple_range("bytes=2-5"), Some((Some(2.0), Some(5.0))));
        assert_eq!(simple_range("bytes = 1 - 2 "), Some((Some(1.0), Some(2.0))));
        assert_eq!(simple_range("bytes=-3"), Some((None, Some(3.0))));
        assert_eq!(simple_range("bytes=6-"), Some((Some(6.0), None)));
        for bad in [
            "bytes=-",
            "bytes=5-2",
            "Bytes=1-2",
            "bytes=1-2,4-5",
            "items=1-2",
        ] {
            assert_eq!(simple_range(bad), None, "{bad}");
        }
        assert_eq!(blob_range("bytes=-99", 11.0).ok(), Some((-88.0, 10.0)));
        assert_eq!(blob_range("bytes=-0", 11.0).ok(), Some((11.0, 10.0)));
        assert_eq!(blob_range("bytes=0-99", 11.0).ok(), Some((0.0, 10.0)));
        assert!(blob_range("bytes=11-", 11.0).is_err());
        assert_eq!(blob_slice_bounds(-88.0, 11.0, 11), (0, 11));
        assert_eq!(blob_slice_bounds(11.0, 11.0, 11), (11, 11));
        assert_eq!(blob_slice_bounds(-1.0, 0.0, 0), (0, 0));
    }
}
