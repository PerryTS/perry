//! Node-compatible argument validation for `http.request` / `http.get`
//! (and the `https` twins). Node throws on bad method / path / headers /
//! protocol / URL / option types *before* a connection is attempted; Perry
//! previously accepted the bad input silently, so the corpus'
//! `assert.throws(...)` cases failed with "Missing expected exception"
//! (#4907).
//!
//! Each helper either returns normally or `js_throw`s a `TypeError` carrying
//! the matching `ERR_*` code (the same mechanism `agent.rs` uses for
//! `ERR_OUT_OF_RANGE`). Throwing unwinds through the codegen call site back
//! to the JS `try` / `assert.throws` frame.

use perry_ffi::{ErrorKind, JsValue, throw_with_code};

/// Node HTTP token bytes (RFC 7230 `tchar`, mirrored from
/// `lib/_http_common.js` `tokenRegExp`). Used for both method names and
/// header field names.
fn is_token_byte(b: u8) -> bool {
    matches!(b,
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'
        | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*'
        | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

pub(crate) fn is_valid_token(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(is_token_byte)
}

/// `http.request` / `get` with a string argument treats it as a WHATWG URL:
/// `url = urlToHttpOptions(new URL(input))`. A bare hostname
/// (`'www.nodejs.org'`), a scheme-less address (`'127.0.0.1'`), or a
/// host-less URL (`'http://:80/'`) all make `new URL(...)` throw
/// `TypeError [ERR_INVALID_URL]`. Mirror that here, before Perry's lenient
/// `"{proto}://{raw}"` prepend (#769) would otherwise paper over it.
pub(crate) fn validate_client_url_string(raw: &str) {
    let invalid = match url::Url::parse(raw) {
        Ok(u) => u.host_str().map(|h| h.is_empty()).unwrap_or(true),
        Err(_) => true,
    };
    if invalid {
        throw_with_code("Invalid URL", "ERR_INVALID_URL", ErrorKind::TypeError);
    }
}

/// The options that take part in the checks of [`validate_client_options`], in
/// the order in which Node reports them. `request_agent::check_protocol` checks
/// the protocol, which depends on the agent and the URL.
pub(crate) fn validate_client_options(
    opts: &serde_json::Value,
    read: impl Fn(&'static str) -> f64,
) {
    let refuse = |name: &str, option: &'static str, expected: &str| -> ! {
        crate::server::http2_server::server_stream::throw_invalid_type(name, expected, read(option))
    };
    let Some(obj) = opts.as_object() else {
        return;
    };

    // Node rejects anything outside `!-ÿ` (`INVALID_PATH_REGEX`).
    if let Some(path) = obj.get("path").and_then(|v| v.as_str())
        && path.chars().any(|c| !(0x21..=0xff).contains(&(c as u32)))
    {
        throw_with_code(
            "Request path contains unescaped characters",
            "ERR_UNESCAPED_CHARACTERS",
            ErrorKind::TypeError,
        );
    }
    // `opts` is a JSON copy, where a number that is not finite is null.
    let number = |option: &'static str| {
        obj.get(option)?;
        let value = JsValue::from_bits(read(option).to_bits());
        if !value.is_number() {
            refuse(option, option, "of type number");
        }
        Some(value.to_number())
    };
    if let Some(timeout) = number("timeout")
        && !(timeout >= 0.0 && timeout.is_finite())
    {
        let range = "a non-negative finite number";
        crate::agent::throw_out_of_range("timeout", range, timeout);
    }
    let signal = read("signal");
    if crate::server::response_payload::truthy(signal) && !crate::client_abort::is_signal(signal) {
        refuse("signal", "signal", "an instance of AbortSignal");
    }
    // The message quotes the method as given, before it is upper-cased. An
    // empty or absent one is `GET`.
    match obj.get("method") {
        None | Some(serde_json::Value::Null) => {}
        Some(serde_json::Value::String(method)) => {
            if !method.is_empty() && !is_valid_token(method) {
                throw_with_code(
                    &format!("Method must be a valid HTTP token [\"{method}\"]"),
                    "ERR_INVALID_HTTP_TOKEN",
                    ErrorKind::TypeError,
                );
            }
        }
        Some(_) => refuse("options.method", "method", "of type string"),
    }
    if let Some(size) = number("maxHeaderSize") {
        if size.fract() != 0.0 || !size.is_finite() {
            crate::agent::throw_out_of_range("maxHeaderSize", "an integer", size);
        }
        if !(0.0..=MAX_SAFE_INTEGER).contains(&size) {
            let range = ">= 0 && <= 9007199254740991";
            crate::agent::throw_out_of_range("maxHeaderSize", range, size);
        }
    }
    for (name, option) in [
        ("options.insecureHTTPParser", "insecureHTTPParser"),
        ("options.joinDuplicateHeaders", "joinDuplicateHeaders"),
    ] {
        if obj.get(option).is_some_and(|value| !value.is_boolean()) {
            refuse(name, option, "of type boolean");
        }
    }
}

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
