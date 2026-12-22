//! The connection limits of a `node:http` server object are its own ordinary
//! properties, which the program may assign at any time. Each read here
//! happens where node's `_http_server.js` does it. A registry server has no
//! such properties: its setters write [`HttpServer`] itself.
//!
//! Every read of a server object is a JavaScript `Get`, so none of these may
//! run inside a connection borrow. A throwing accessor is an uncaught
//! exception and reads as `undefined`, or as the previous receipt limit: it
//! must not unwind the native frames of a completion or of `res.end()`.

use super::{idle_close, idle_close_ms, object, object_handle, with_base_server, HttpServer};
use std::time::Duration;

use perry_ffi::{JsValue, TransientRootScope, TransientRootedNanbox};

unsafe extern "C" {
    fn js_number_from_value(value: f64) -> f64;
    fn js_perry_event_get(owner: f64, key: f64) -> f64;
    fn js_perry_event_get_or(owner: f64, key: f64, thrown: f64) -> f64;
}

/// The largest integer an `f64` holds exactly, as `sanitize_request_timeout`
/// bounds the same field.
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

fn read(owner: &TransientRootedNanbox, name: &str) -> JsValue {
    let key = super::constructor::key(name);
    JsValue::from_bits(unsafe { js_perry_event_get(owner.get(), key) }.to_bits())
}

/// node's `NumberIsFinite(v) && v >= 0`.
pub(crate) fn finite(value: JsValue) -> Option<f64> {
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
/// (node's `parserOnIncoming`). The second is the property's own value, which
/// the response keeps.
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
    let max = read(&owner, "maxRequestsPerSocket");
    (timeout, f64::from_bits(max.bits()))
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

/// Take the interval at which receipt limits are checked, as the server starts
/// listening (node's `setupConnectionsTracking`).
pub(crate) fn start_checking(server: f64) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(server);
    let ms = advertised(read(&owner, "connectionsCheckingInterval"));
    // As `setInterval` does with a delay out of its range.
    let ms = if (1.0..=2_147_483_647.0).contains(&ms) {
        ms as u64
    } else {
        1
    };
    super::with_base_server_mut(object_handle(owner.get()), |s: &mut HttpServer| {
        s.connections_checking_interval = Duration::from_millis(ms);
    });
}

/// Copy `requestTimeout` and `headersTimeout` to the native state, which the
/// receipt deadline reads (node's `checkConnections`). Returns the time to the
/// next check.
pub(crate) fn refresh_receipt_limits(server: i64) -> Duration {
    let Some((headers, request, interval)) = with_base_server(server, |s| {
        (
            s.headers_timeout,
            s.request_timeout,
            s.connections_checking_interval,
        )
    }) else {
        return super::CONNECTIONS_CHECKING_INTERVAL;
    };
    if object::state(server).is_none() {
        return interval;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server));
    let limit = |name, previous| {
        let key = super::constructor::key(name);
        let value = unsafe { js_perry_event_get_or(owner.get(), key, previous) };
        finite(JsValue::from_bits(value.to_bits())).map_or(0.0, |ms| ms.min(MAX_SAFE_INTEGER))
    };
    let headers = limit("headersTimeout", headers);
    let request = limit("requestTimeout", request);
    super::with_base_server_mut(object_handle(owner.get()), |s: &mut HttpServer| {
        s.headers_timeout = headers;
        s.request_timeout = request;
    });
    interval
}
