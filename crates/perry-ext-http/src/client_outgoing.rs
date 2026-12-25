//! #4909 — client `OutgoingMessage` write/end callback + backpressure +
//! `setTimeout` surface. Mirrors the #4954 server-side fix
//! (`js_node_http_res_write_full` / `js_node_http_res_end_full`) on the
//! `http.ClientRequest` path: the static native-dispatch table routed
//! `req.write` / `req.end` to single-arg entry points that dropped the
//! `(encoding?, callback?)` tail, returned the handle from `write()`
//! (truthy forever, so `while (req.write(buf))` producer loops never
//! terminated), and silently discarded Buffer chunks.

use super::*;

unsafe extern "C" {
    fn js_value_is_closure(value_bits: i64) -> i32;
}

/// Return the closure pointer carried by `value_bits` if it is a real
/// callable (POINTER_TAG + closure magic), else 0. `js_value_is_closure`
/// keeps a Buffer/object chunk — also POINTER_TAG — from being mistaken
/// for a callback.
pub(crate) fn callback_from_bits(value_bits: i64) -> i64 {
    if unsafe { js_value_is_closure(value_bits) } != 0 {
        (value_bits as u64 & PTR_MASK) as i64
    } else {
        0
    }
}

/// Pick the callback from a `(encoding?, callback?)` trailing arg pair,
/// the later slot first — mirroring Node's `(chunk, encoding, callback)`
/// rule. A string encoding is not callable, so it is skipped.
pub(crate) fn pick_trailing_callback(arg2: i64, arg3: i64) -> i64 {
    let c3 = callback_from_bits(arg3);
    if c3 != 0 {
        c3
    } else {
        callback_from_bits(arg2)
    }
}

/// `req.write(chunk[, encoding][, callback])`, routed from the static native
/// dispatch table. Answers a NaN-boxed boolean.
///
/// # Safety
///
/// FFI entry; `handle` must be a live `ClientRequestHandle` (or absent).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_write_full(
    handle: Handle,
    chunk: f64,
    arg2: i64,
    arg3: i64,
) -> f64 {
    let callback = pick_trailing_callback(arg2, arg3);
    let encoding = f64::from_bits(arg2 as u64);
    let below = client_stream::write(handle, chunk, encoding, callback);
    f64::from_bits(if below { TAG_TRUE } else { TAG_FALSE })
}

/// `req.end([chunk][, encoding][, callback])` — the full Node surface
/// routed from the static native dispatch table. Handles the `end(cb)`
/// form (callback in the first slot) as well as
/// `end(chunk[, encoding][, callback])`.
///
/// # Safety
///
/// FFI entry; `handle` must be a live `ClientRequestHandle` (or absent).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_client_request_end_full(
    handle: Handle,
    chunk: f64,
    arg2: i64,
    arg3: i64,
) -> Handle {
    let first_cb = callback_from_bits(chunk.to_bits() as i64);
    if first_cb != 0 {
        client_stream::end(handle, f64::from_bits(TAG_UNDEFINED), chunk, first_cb);
    } else {
        let callback = pick_trailing_callback(arg2, arg3);
        client_stream::end(handle, chunk, f64::from_bits(arg2 as u64), callback);
    }
    handle
}

/// `req.setTimeout(msecs[, callback])` — the full Node surface. The
/// callback registers as a `'timeout'` listener, and a real timer is
/// armed immediately: Node's inactivity timer runs on the socket from
/// assignment, so `'timeout'` must fire even when the request was never
/// `end()`ed (the transport deadline alone only covered dispatched
/// requests — the canonical `req.setTimeout(n); req.on('timeout', …)`
/// pattern on a never-responding server hung forever, #4909).
///
/// # Safety
///
/// FFI entry; `handle` must be a live `ClientRequestHandle` (or absent).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_set_timeout_full(
    handle: Handle,
    ms: f64,
    callback_bits: i64,
) -> Handle {
    unsafe {
        let cb = callback_from_bits(callback_bits);
        if cb != 0 {
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| {
                req.listeners
                    .entry("timeout".to_string())
                    .or_default()
                    .push(ClientEventListener::persistent(cb));
            });
        }
        client_request_set_timeout_impl(handle, ms);
        let effective =
            with_handle_mut::<ClientRequestHandle, _, _>(handle, |req| req.timeout_ms).flatten();
        if let Some(ms) = effective {
            arm_client_timeout(handle, ms);
        }
        handle
    }
}

/// Arm a one-shot timer that pushes `PendingHttpEvent::Timeout` once the socket
/// was quiet for `ms` milliseconds. An older one stands down.
pub(crate) fn arm_client_timeout(request_handle: Handle, ms: u64) {
    crate::client_turnloop::arm_request_timeout(request_handle, ms);
}

/// Emit Node's `TimeoutOverflowWarning` for an out-of-range socket timeout.
/// Socket timeouts clamp to `TIMEOUT_MAX`, unlike the global timer path.
pub(crate) unsafe fn emit_socket_timeout_overflow_warning(ms: f64) {
    let value_text = if ms.is_finite() && ms.fract() == 0.0 {
        format!("{}", ms as i64)
    } else {
        format!("{ms}")
    };
    let message = format!(
        "{value_text} does not fit into a 32-bit signed integer.\n\
         Timer duration was truncated to 2147483647."
    );
    perry_ffi::emit_warning(&message, "TimeoutOverflowWarning");
}
