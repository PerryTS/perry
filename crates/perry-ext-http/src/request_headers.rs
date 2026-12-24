//! Client-side `options.headers` normalization.
//!
//! Node accepts an object and a raw array, `[[name, value], ...]` or
//! `[name, value, ...]`. The raw form preserves duplicate fields and deliberately suppresses implicit
//! `Authorization`/`Host` generation. Perry's transport uses a map, so duplicate
//! values are combined with the separators Node exposes through
//! `IncomingMessage.headers` (`; ` for cookies, `, ` otherwise).

use std::collections::HashMap;

use crate::server::response::header_values;

use perry_base64::{engine::general_purpose, Engine as _};
use perry_ffi::{alloc_string, JsValue, StringHeader};

fn header_value_string(name: &str, value: &serde_json::Value) -> String {
    if let Some(values) = value.as_array() {
        let separator = if name.eq_ignore_ascii_case("cookie") {
            "; "
        } else {
            ", "
        };
        return values
            .iter()
            .map(|value| header_value_string(name, value))
            .collect::<Vec<_>>()
            .join(separator);
    }

    match value {
        serde_json::Value::String(value) => value.clone(),
        serde_json::Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

/// Add a checked field. Nothing of a refused request has been set up yet.
fn append_header(out: &mut HashMap<String, String>, name: &str, value: &serde_json::Value) {
    header_values::check_name("Header name", name);
    if !header_values::json_is_valid(value) {
        header_values::throw_invalid_char("header content", name);
    }
    let value = header_value_string(name, value);
    if let Some(existing) = out
        .iter_mut()
        .find_map(|(key, current)| key.eq_ignore_ascii_case(name).then_some(current))
    {
        existing.push_str(if name.eq_ignore_ascii_case("cookie") {
            "; "
        } else {
            ", "
        });
        existing.push_str(&value);
    } else {
        out.insert(name.to_string(), value);
    }
}

unsafe extern "C-unwind" {
    /// `decodeURIComponent`: throws a URIError for a malformed escape.
    fn js_decode_uri_component(value: f64) -> i64;
    fn js_object_has_own(object: f64, key: f64) -> f64;
}

/// The credentials of a URL string as `user:password`, unless the options have
/// an `auth` of their own: an undefined one still hides the URL's, as in Node.
pub(crate) unsafe fn url_auth(url: f64, options: f64) -> Option<String> {
    let scope = perry_ffi::TransientRootScope::enter();
    let url = scope.root_nanbox(url);
    if JsValue::from_bits(options.to_bits()).is_pointer() {
        let options = scope.root_nanbox(options);
        let key = JsValue::from_string_ptr(alloc_string("auth").as_raw());
        let own = unsafe { js_object_has_own(options.get(), f64::from_bits(key.bits())) };
        if JsValue::from_bits(own.to_bits()).to_bool() {
            return None;
        }
    }
    let parts = {
        let url = JsValue::from_bits(url.get().to_bits()).to_owned_string()?;
        let url = url::Url::parse(&url).ok()?;
        let password = url.password().unwrap_or_default();
        if url.username().is_empty() && password.is_empty() {
            return None;
        }
        [url.username(), password].map(|part| {
            let part = JsValue::from_string_ptr(alloc_string(part).as_raw());
            scope.root_nanbox(f64::from_bits(part.bits()))
        })
    };
    // No Rust string is alive here: a throw runs no destructors.
    let decoded = parts.map(|part| {
        let decoded = unsafe { js_decode_uri_component(part.get()) };
        let decoded = JsValue::from_string_ptr(decoded as *mut StringHeader);
        scope.root_nanbox(f64::from_bits(decoded.bits()))
    });
    let [user, password] = decoded.map(|part| {
        JsValue::from_bits(part.get().to_bits())
            .to_owned_string()
            .unwrap_or_default()
    });
    Some(format!("{user}:{password}"))
}

pub(crate) fn headers_from_options(
    opts: &serde_json::Value,
    url_auth: Option<String>,
) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let headers = opts.get("headers");
    let headers_are_array = headers.is_some_and(serde_json::Value::is_array);

    match headers {
        Some(serde_json::Value::Object(headers)) => {
            for (name, value) in headers {
                append_header(&mut out, name, value);
            }
        }
        Some(serde_json::Value::Array(headers))
            if headers.first().is_some_and(|h| !h.is_array()) =>
        {
            if headers.len() % 2 != 0 {
                let shown: Vec<_> = headers
                    .iter()
                    .map(|item| item.as_str().map_or(item.to_string(), |s| format!("'{s}'")))
                    .collect();
                perry_ffi::throw_with_code(
                    &format!(
                        "The argument 'headers' is invalid. Received [ {} ]",
                        shown.join(", ")
                    ),
                    "ERR_INVALID_ARG_VALUE",
                    perry_ffi::ErrorKind::TypeError,
                );
            }
            for field in headers.chunks_exact(2) {
                append_header(&mut out, &header_value_string("", &field[0]), &field[1]);
            }
        }
        Some(serde_json::Value::Array(headers)) => {
            for pair in headers {
                let Some(pair) = pair.as_array() else {
                    continue;
                };
                let (Some(name), Some(value)) =
                    (pair.first().and_then(|v| v.as_str()), pair.get(1))
                else {
                    continue;
                };
                append_header(&mut out, name, value);
            }
        }
        _ => {}
    }

    let auth = match opts.get("auth") {
        Some(auth) => auth.as_str(),
        None => url_auth.as_deref(),
    };
    if let Some(auth) = auth.filter(|auth| !headers_are_array && !auth.is_empty()) {
        // As in Node, an empty `authorization` header counts as none.
        out.retain(|name, value| !(value.is_empty() && name.eq_ignore_ascii_case("authorization")));
        if !out
            .keys()
            .any(|name| name.eq_ignore_ascii_case("authorization"))
        {
            let encoded = general_purpose::STANDARD.encode(auth.as_bytes());
            out.insert("Authorization".to_string(), format!("Basic {encoded}"));
        }
    }
    out
}
