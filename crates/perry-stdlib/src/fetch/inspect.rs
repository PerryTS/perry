//! What `util.inspect` prints of a `Response`, `Request`, `Blob`, `File`,
//! `FormData` and `Headers`: Node's fields, in Node's order.

use super::*;
use perry_runtime::builtins::NativeInspect;

pub(crate) fn describe(value: f64) -> Option<NativeInspect> {
    if headers::is_headers(value) {
        return Some(NativeInspect {
            name: "Headers",
            past_depth: None,
            fields: headers_fields,
        });
    }
    let id = handle_id(value);
    if id == 0 {
        return None;
    }
    let (name, past_depth, fields): (_, _, fn(f64, &mut dyn FnMut(&str, f64))) =
        match js_fetch_handle_kind(id) {
            1 => ("Response", None, response_fields),
            2 => ("Request", None, request_fields),
            4 => ("Blob", Some("[Blob]"), blob_fields),
            5 => ("File", Some("[File]"), blob_fields),
            6 => ("FormData", None, form_data_inspect_fields),
            _ => return None,
        };
    Some(NativeInspect {
        name,
        past_depth,
        fields,
    })
}

fn headers_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let Some(store) = headers::headers_store_of(value) else {
        return;
    };
    for (name, value) in store.inspect_fields() {
        let value = js_string_from_bytes(value.as_ptr(), value.len() as u32);
        emit(&name, f64::from_bits(JSValue::string_ptr(value).bits()));
    }
}

fn response_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    let id = handle_id(value);
    for key in [
        "status",
        "statusText",
        "headers",
        "body",
        "bodyUsed",
        "ok",
        "redirected",
        "type",
        "url",
    ] {
        let field = match key {
            // Reading `body` moves the bytes into a stream; printing must not.
            "body" => Some(response_body_view(id)),
            _ => dispatch_response_property(id, key),
        };
        emit(key, field.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    }
}

fn request_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    let id = handle_id(value);
    for key in [
        "method",
        "url",
        "headers",
        "destination",
        "referrer",
        "referrerPolicy",
        "mode",
        "credentials",
        "cache",
        "redirect",
        "integrity",
        "keepalive",
        "isReloadNavigation",
        "isHistoryNavigation",
        "signal",
    ] {
        let field = match key {
            // Always false: only a browser navigation sets them.
            "isReloadNavigation" | "isHistoryNavigation" => Some(tagged_bool(false)),
            _ => dispatch_request_property(id, key),
        };
        emit(key, field.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    }
}

/// `Blob` and `File`: only a file has the last two.
fn blob_fields(value: f64, emit: &mut dyn FnMut(&str, f64)) {
    let _fetch_roots = lifecycle::pin_handles(&[value]);
    let id = handle_id(value);
    let keys: &[&str] = if js_fetch_handle_kind(id) == 5 {
        &["size", "type", "name", "lastModified"]
    } else {
        &["size", "type"]
    };
    for &key in keys {
        let field = dispatch_blob_property(id, key);
        emit(key, field.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    }
}
