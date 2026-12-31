/// The closure address of an untyped listener argument. Any other value is
/// node's TypeError, never an address.
#[cfg(feature = "external-net-pump")]
pub(crate) fn listener_address(value: f64) -> i64 {
    // SAFETY: a null name selects the default argument name.
    unsafe {
        perry_runtime::fs::validate::js_validate_event_listener(
            value.to_bits() as i64,
            std::ptr::null(),
            0,
        )
    }
}

#[cfg(feature = "external-http-client-pump")]
const PTR_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

#[cfg(feature = "external-http-client-pump")]
pub(super) unsafe fn dispatch_client_request_method(
    handle: i64,
    method_name: &str,
    args: &[f64],
) -> Option<f64> {
    if !matches!(
        method_name,
        "end"
            | "write"
            | "setHeader"
            | "appendHeader"
            | "setHeaders"
            | "addTrailers"
            | "setTimeout"
            | "clearTimeout"
            | "listenerCount"
            | "getHeader"
            | "hasHeader"
            | "removeHeader"
            | "getHeaderNames"
            | "getHeaders"
            | "getRawHeaderNames"
            | "abort"
            | "destroy"
            | "flushHeaders"
            | "cork"
            | "uncork"
            | "setNoDelay"
            | "setSocketKeepAlive"
            | "onSocket"
            | "emit"
            // #4909 — listener management: `.on('finish'|'timeout'|…, cb)`
            // on an untyped receiver silently dropped the listener (the
            // ext dispatcher handles these now; the gate hid them).
            | "on"
            | "once"
            | "addListener"
            | "prependListener"
            | "removeListener"
            | "off"
            | "removeAllListeners"
    ) {
        return None;
    }

    if unsafe { crate::common::wrapper_imports::js_ext_http_client_request_is_handle(handle) } == 0
    {
        return None;
    }

    Some(unsafe {
        crate::common::wrapper_imports::js_ext_http_client_request_dispatch_method(
            handle,
            method_name.as_ptr(),
            method_name.len(),
            args.as_ptr(),
            args.len(),
        )
    })
}

#[cfg(feature = "external-http-client-pump")]
pub(super) unsafe fn dispatch_client_request_property(
    handle: i64,
    property_name: &str,
) -> Option<f64> {
    if !matches!(
        property_name,
        "on" | "end"
            | "write"
            | "setHeader"
            | "appendHeader"
            | "setHeaders"
            | "addTrailers"
            | "setTimeout"
            | "clearTimeout"
            | "listenerCount"
            | "method"
            | "protocol"
            | "host"
            | "path"
            | "getHeader"
            | "hasHeader"
            | "removeHeader"
            | "getHeaderNames"
            | "getHeaders"
            | "getRawHeaderNames"
            | "abort"
            | "destroy"
            | "flushHeaders"
            | "cork"
            | "uncork"
            | "setNoDelay"
            | "setSocketKeepAlive"
            | "onSocket"
            | "emit"
            | "aborted"
            | "destroyed"
            | "finished"
            | "reusedSocket"
            | "maxHeadersCount"
            | "writableEnded"
            | "writableFinished"
            | "writableHighWaterMark"
            | "writableNeedDrain"
            | "writableLength"
            | "writableCorked"
            | "headersSent"
            | "socket"
            | "connection"
            // #4909 — listener management binds + `constructor.name`.
            | "once"
            | "addListener"
            | "prependListener"
            | "removeListener"
            | "off"
            | "removeAllListeners"
            | "constructor"
    ) {
        return None;
    }

    if unsafe { crate::common::wrapper_imports::js_ext_http_client_request_is_handle(handle) } == 0
    {
        return None;
    }

    Some(unsafe {
        crate::common::wrapper_imports::js_ext_http_client_request_dispatch_property(
            handle,
            property_name.as_ptr(),
            property_name.len(),
        )
    })
}

#[cfg(feature = "external-http-client-pump")]
pub(super) unsafe fn dispatch_client_incoming_method(
    handle: i64,
    method_name: &str,
    args: &[f64],
) -> Option<f64> {
    if !matches!(
        method_name,
        "setEncoding" | "on" | "once" | "addListener" | "pipe"
    ) {
        return None;
    }

    if unsafe { crate::common::wrapper_imports::js_http_is_incoming_message(handle) } == 0 {
        return None;
    }

    let self_ref = perry_runtime::value::js_nanbox_pointer(handle);
    // String arguments go through `js_ffi_arg_ptr`, not a bare mask: an inline
    // SSO event name or encoding (`"data"`, `"end"`, `"utf8"` built at
    // runtime) has no header behind its bits (#11519). The natives copy the
    // name out before returning. A value of any other type is passed as null.
    let string_arg = |value: f64| {
        if perry_runtime::JSValue::from_bits(value.to_bits()).is_any_string() {
            perry_runtime::value::js_ffi_arg_ptr(value) as *const perry_runtime::StringHeader
        } else {
            std::ptr::null()
        }
    };
    let callback_arg =
        |value: f64| match !perry_runtime::closure::extract_closure_ptr(value).is_null() {
            true => (value.to_bits() & PTR_MASK) as i64,
            false => 0,
        };
    let value = match method_name {
        "setEncoding" if !args.is_empty() => {
            let ptr = string_arg(args[0]);
            unsafe {
                crate::common::wrapper_imports::js_http_incoming_message_set_encoding(handle, ptr);
            }
            self_ref
        }
        "on" | "addListener" if args.len() >= 2 => {
            let event = string_arg(args[0]);
            let callback = callback_arg(args[1]);
            unsafe {
                crate::common::wrapper_imports::js_http_on(handle, event, callback);
            }
            self_ref
        }
        "once" if args.len() >= 2 => {
            let event = string_arg(args[0]);
            let callback = callback_arg(args[1]);
            unsafe {
                crate::common::wrapper_imports::js_http_once(handle, event, callback);
            }
            self_ref
        }
        // `res.pipe(dest)` — register the destination and return it (Node's
        // pipe-returns-destination contract; node-fetch reads the response
        // body via `res.pipe(new PassThrough())`).
        "pipe" if !args.is_empty() => unsafe {
            crate::common::wrapper_imports::js_http_incoming_message_pipe(handle, args[0])
        },
        _ => f64::from_bits(0x7FFC_0000_0000_0001),
    };
    Some(value)
}

/// `res.<name>` as a bound method. The receiver is the boxed handle the
/// method arms return as `this`, not the bare id: the bound method dispatches
/// on what it captured.
#[cfg(feature = "external-http-client-pump")]
fn bind_client_incoming_method(handle: i64, name: &'static [u8]) -> f64 {
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    let receiver = perry_runtime::value::js_nanbox_pointer(handle);
    unsafe { js_class_method_bind(receiver, name.as_ptr(), name.len()) }
}

#[cfg(feature = "external-http-client-pump")]
pub(super) unsafe fn dispatch_client_incoming_property(
    handle: i64,
    property_name: &str,
) -> Option<f64> {
    if !matches!(
        property_name,
        "statusCode"
            | "statusMessage"
            | "headers"
            | "trailers"
            | "setEncoding"
            | "socket"
            | "connection"
            | "req"
            // #10467 — rawHeaders / httpVersion* / complete.
            | "rawHeaders"
            | "httpVersion"
            | "httpVersionMajor"
            | "httpVersionMinor"
            | "complete"
    ) {
        return None;
    }

    if unsafe { crate::common::wrapper_imports::js_http_is_incoming_message(handle) } == 0 {
        return None;
    }

    if property_name == "setEncoding" {
        return Some(bind_client_incoming_method(handle, b"setEncoding"));
    }

    use perry_runtime::JSValue;
    let value = match property_name {
        "statusCode" => unsafe { crate::common::wrapper_imports::js_http_status_code(handle) },
        "statusMessage" => {
            let ptr = unsafe { crate::common::wrapper_imports::js_http_status_message(handle) };
            if ptr.is_null() {
                f64::from_bits(0x7FFC_0000_0000_0001)
            } else {
                f64::from_bits(JSValue::string_ptr(ptr).bits())
            }
        }
        "headers" => unsafe { crate::common::wrapper_imports::js_http_response_headers(handle) },
        "trailers" => unsafe { crate::common::wrapper_imports::js_http_response_trailers(handle) },
        "socket" | "connection" => unsafe {
            crate::common::wrapper_imports::js_http_incoming_message_socket(handle)
        },
        "req" => unsafe { crate::common::wrapper_imports::js_http_incoming_message_req(handle) },
        "rawHeaders" => unsafe {
            crate::common::wrapper_imports::js_http_response_raw_headers(handle)
        },
        "httpVersion" => {
            let ptr =
                unsafe { crate::common::wrapper_imports::js_http_response_http_version(handle) };
            if ptr.is_null() {
                f64::from_bits(0x7FFC_0000_0000_0001)
            } else {
                f64::from_bits(JSValue::string_ptr(ptr).bits())
            }
        }
        "httpVersionMajor" => unsafe {
            crate::common::wrapper_imports::js_http_response_http_version_major(handle)
        },
        "httpVersionMinor" => unsafe {
            crate::common::wrapper_imports::js_http_response_http_version_minor(handle)
        },
        "complete" => unsafe { crate::common::wrapper_imports::js_http_response_complete(handle) },
        _ => f64::from_bits(0x7FFC_0000_0000_0001),
    };
    Some(value)
}

#[cfg(all(test, feature = "external-http-client-pump"))]
mod tests {
    use super::*;

    #[test]
    fn a_bound_incoming_method_captures_the_boxed_handle() {
        let handle = 7;
        let bound = bind_client_incoming_method(handle, b"setEncoding");
        let closure = (bound.to_bits() & PTR_MASK) as *const perry_runtime::closure::ClosureHeader;
        let receiver = perry_runtime::closure::js_closure_get_capture_f64(closure, 0);
        assert_eq!(
            receiver.to_bits(),
            perry_runtime::value::js_nanbox_pointer(handle).to_bits(),
            "the bound method must dispatch on the handle value, not on the number {handle}"
        );
    }
}
