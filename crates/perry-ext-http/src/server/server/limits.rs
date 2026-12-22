//! The connection limits of a `node:http` server object are its own ordinary
//! properties, which the program may assign at any time. Each read here
//! happens where node's `_http_server.js` does it. A registry server has no
//! such properties: its setters write [`HttpServer`] itself.
//!
//! Every read of a server object is a JavaScript `Get`, so none of these may
//! run inside a connection borrow. A throwing accessor is an uncaught
//! exception and reads as `undefined`: it must not unwind the native frames of
//! a completion or of `res.end()`.

use super::{idle_close, idle_close_ms, object, object_handle, with_base_server, HttpServer};
use perry_ffi::{JsValue, TransientRootScope, TransientRootedNanbox};

unsafe extern "C" {
    fn js_number_from_value(value: f64) -> f64;
    fn js_perry_event_get(owner: f64, key: f64) -> f64;
}

/// The largest integer an `f64` holds exactly, as `sanitize_request_timeout`
/// bounds the same field.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn read(owner: &TransientRootedNanbox, name: &str) -> JsValue {
    let key = super::constructor::key(name);
    JsValue::from_bits(unsafe { js_perry_event_get(owner.get(), key) }.to_bits())
}

/// node's `NumberIsFinite(v) && v >= 0`.
fn finite(value: JsValue) -> Option<f64> {
    Some(value.to_number()).filter(|ms| ms.is_finite() && *ms >= 0.0)
}

/// `res._keepAliveTimeout`, which the `Keep-Alive` header divides by 1000, so
/// a numeric string advertises its number. Zero advertises nothing.
fn advertised(value: JsValue) -> f64 {
    let ms = if value.is_any_string() {
        unsafe { js_number_from_value(f64::from_bits(value.bits())) }
    } else {
        value.to_number()
    };
    if ms.is_finite() {
        ms
    } else {
        0.0
    }
}

/// `(keepAliveTimeout, maxRequestsPerSocket)` for a request that arrives now
/// (node's `parserOnIncoming`).
pub(crate) fn request_limits(server: i64) -> (f64, f64) {
    if object::state(server).is_none() {
        return with_base_server(server, |s| {
            (s.keep_alive_timeout, s.max_requests_per_socket)
        })
        .unwrap_or((0.0, 0.0));
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server));
    let timeout = advertised(read(&owner, "keepAliveTimeout"));
    let max = finite(read(&owner, "maxRequestsPerSocket")).unwrap_or(0.0);
    (timeout, max)
}

/// The idle close of a connection whose response finishes now (node's
/// `resOnFinish`), in ms. Zero is never.
pub(crate) fn idle_limit(server: i64) -> u64 {
    if object::state(server).is_none() {
        return with_base_server(server, idle_close_ms).unwrap_or(0);
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server));
    let timeout = read(&owner, "keepAliveTimeout").to_number();
    let buffer = read(&owner, "keepAliveTimeoutBuffer").to_number();
    idle_close(timeout, buffer)
}

/// Copy `requestTimeout` and `headersTimeout` to the native state, which the
/// receipt deadline reads (node's `checkConnections`).
pub(crate) fn refresh_receipt_limits(server: i64) {
    if object::state(server).is_none() {
        return;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server));
    let limit = |name| finite(read(&owner, name)).map_or(0.0, |ms| ms.min(MAX_SAFE_INTEGER));
    let headers = limit("headersTimeout");
    let request = limit("requestTimeout");
    super::with_base_server_mut(object_handle(owner.get()), |s: &mut HttpServer| {
        s.headers_timeout = headers;
        s.request_timeout = request;
    });
}
