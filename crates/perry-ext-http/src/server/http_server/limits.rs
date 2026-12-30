//! The connection limits of a `node:http` server object are its own ordinary
//! properties, which the program may assign at any time. Each read here
//! happens where node's `_http_server.js` does it. A registry server has no
//! such properties: its setters write [`HttpServer`] itself.
//!
//! Every read of a server object is a JavaScript `Get`, so none of these may
//! run inside a connection borrow. [`request_limits`] runs under the exchange's
//! exception boundary. In every other read a throwing accessor is an uncaught
//! exception and reads as `undefined`, or as the previous receipt limit: it
//! must not unwind the native frames of a completion or of `res.end()`.

use super::{HttpServer, idle_close, idle_close_ms, object, object_handle, with_base_server};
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
    if ms.is_finite() { ms } else { 0.0 }
}

/// What a request that arrives now takes from its server (node's
/// `parserOnIncoming`).
pub(crate) struct RequestLimits {
    pub(crate) keep_alive_timeout: f64,
    /// `~~maxRequestsPerSocket` is what the `Keep-Alive` header advertises.
    pub(crate) max_requests: f64,
    /// The limit requests are counted against: only a number is one.
    pub(crate) request_limit: f64,
}

pub(crate) fn registry_request_limits(server: i64) -> RequestLimits {
    let (keep_alive_timeout, max) = with_base_server(server, |s| {
        (s.keep_alive_timeout, s.max_requests_per_socket)
    })
    .unwrap_or((0.0, 0.0));
    RequestLimits {
        keep_alive_timeout,
        max_requests: max,
        request_limit: max,
    }
}

/// The limits of a server object, and `maxRequestsPerSocket` as the program
/// set it, which the response keeps. A throwing accessor throws. A value that
/// does not convert advertises nothing: the request still reaches its handler.
pub(crate) fn request_limits(
    scope: &TransientRootScope,
    owner: &TransientRootedNanbox,
) -> (RequestLimits, TransientRootedNanbox) {
    let get = |name| unsafe { perry_ffi::runtime_get(owner.get(), name) };
    let keep_alive_timeout = advertised(JsValue::from_bits(get(b"keepAliveTimeout").to_bits()));
    let max = scope.root_nanbox(get(b"maxRequestsPerSocket"));
    let request_limit = JsValue::from_bits(max.get().to_bits()).to_number();
    let max_requests = if request_limit.is_nan() {
        let convert = || unsafe { js_number_from_value(max.get()) };
        let converted = unsafe { crate::server::bun_server::call_catching(convert) };
        converted.thrown.map_or(converted.value, |_| 0.0)
    } else {
        request_limit
    };
    let limits = RequestLimits {
        keep_alive_timeout,
        max_requests,
        request_limit,
    };
    (limits, max)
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

/// `server.timeout`, in ms. Zero is none.
pub(crate) fn socket_timeout(server: i64) -> u64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server));
    finite(read(&owner, "timeout")).unwrap_or(0.0) as u64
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

/// `http.maxHeaderSize`.
pub(crate) const MAX_HEADER_SIZE: usize = 16 * 1024;

/// The `maxHeaderSize` of a connection that starts now (node's
/// `connectionListenerInternal`): zero and what is no number are the default.
pub(crate) fn max_header_size(server: i64) -> usize {
    if object::state(server).is_none() {
        return MAX_HEADER_SIZE;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(object::value(server));
    match read(&owner, "maxHeaderSize").to_number() as usize {
        0 => MAX_HEADER_SIZE,
        size => size,
    }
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
