//! Runtime handle-dispatch EXTENSION registration for HTTP-client handles
//! (`ClientRequest`, the client `IncomingMessage`, `Agent`).
//!
//! The client-side twin of `server/dispatch_ext.rs` (Wall 10). perry-stdlib's
//! `js_handle_{method,property,property_set}_dispatch` carry these arms behind
//! `external-http-client-pump`, which only an auto-optimized stdlib has. The
//! prebuilt `full` archive `PERRY_NO_AUTO_OPTIMIZE=1` links compiles them OUT,
//! so a client handle reached through an erased receiver — the `req` returned
//! by `const request = http.request; request(opts)` in ws, or any handle passed
//! through untyped code — answered `undefined` for `req.on` / `req.end` and the
//! request was never sent (#10428).
//!
//! Registered extensions run before the stdlib primary regardless of its
//! features. Each one claims a call only when the handle belongs to this crate
//! AND the name is in the same vocabulary the stdlib arms gate on (keep these
//! lists in sync with `perry-stdlib/src/common/dispatch_http.rs` and the
//! `external-http-client-pump` arms in `dispatch/{method,property}_dispatch.rs`
//! and `dispatch/init.rs`); any other name falls through unchanged.

use std::sync::Once;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const TAG_NULL: u64 = 0x7FFC_0000_0000_0002;
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const PTR_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

unsafe extern "C" {
    fn js_register_handle_method_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *const f64, usize, *mut f64) -> i32,
    );
    fn js_register_handle_property_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *mut f64) -> i32,
    );
    fn js_register_handle_property_set_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, f64) -> i32,
    );
    fn js_class_method_bind(
        instance: f64,
        method_name_ptr: *const u8,
        method_name_len: usize,
    ) -> f64;
}

/// Register the three client handle-dispatch extensions. Called from the
/// client's one-time initialization, which every request and agent factory
/// runs before a handle exists.
pub(crate) fn ensure_registered() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| unsafe {
        js_register_handle_method_dispatch_extension(http_client_method_dispatch_ext);
        js_register_handle_property_dispatch_extension(http_client_property_dispatch_ext);
        js_register_handle_property_set_dispatch_extension(http_client_property_set_dispatch_ext);
    });
}

fn is_agent_method(name: &str) -> bool {
    matches!(
        name,
        "getName" | "destroy" | "keepSocketAlive" | "reuseSocket" | "createConnection"
    )
}

fn is_agent_property(name: &str) -> bool {
    matches!(
        name,
        "createConnection"
            | "createSocket"
            | "keepSocketAlive"
            | "reuseSocket"
            | "getName"
            | "destroy"
            | "maxSockets"
            | "maxFreeSockets"
            | "maxTotalSockets"
            | "totalSocketCount"
            | "keepAliveMsecs"
            | "agentKeepAliveTimeoutBuffer"
            | "keepAlive"
            | "destroyed"
            | "defaultPort"
            | "protocol"
            | "sockets"
            | "freeSockets"
            | "requests"
            | "_sessionCache"
    )
}

fn is_agent_writable(name: &str) -> bool {
    matches!(
        name,
        "maxSockets"
            | "maxFreeSockets"
            | "maxTotalSockets"
            | "keepAliveMsecs"
            | "agentKeepAliveTimeoutBuffer"
            | "keepAlive"
            | "createConnection"
            | "createSocket"
    )
}

fn is_client_request_method(name: &str) -> bool {
    matches!(
        name,
        "end"
            | "write"
            | "setHeader"
            | "setTimeout"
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
            | "on"
            | "once"
            | "addListener"
            | "prependListener"
            | "removeListener"
            | "off"
            | "removeAllListeners"
    )
}

fn is_client_request_property(name: &str) -> bool {
    is_client_request_method(name)
        || matches!(
            name,
            "method"
                | "protocol"
                | "host"
                | "path"
                | "aborted"
                | "destroyed"
                | "finished"
                | "reusedSocket"
                | "maxHeadersCount"
                | "writableEnded"
                | "writableFinished"
                | "socket"
                | "connection"
                | "constructor"
        )
}

/// The client `IncomingMessage` methods [`incoming_message_method`] answers.
/// A property read of any of them yields a bound method, so `typeof res.pipe`,
/// `"pipe" in res` and a detached `res.pipe` agree with what a call reaches.
const INCOMING_MESSAGE_METHODS: &[&str] = &[
    "setEncoding",
    "on",
    "once",
    "addListener",
    "emit",
    "pipe",
    "unpipe",
    "pause",
    "resume",
    "read",
    "destroy",
    "removeListener",
    "off",
];

fn is_incoming_message_method(name: &str) -> bool {
    INCOMING_MESSAGE_METHODS.contains(&name)
}

fn is_incoming_message_property(name: &str) -> bool {
    is_incoming_message_method(name)
        || matches!(
            name,
            "statusCode"
                | "statusMessage"
                | "headers"
                | "trailers"
                | "socket"
                | "connection"
                | "req"
                | "readable"
                | "readableEnded"
                | "closed"
                | "destroyed"
        )
}

#[inline]
pub(crate) unsafe fn name_str<'a>(ptr: *const u8, len: usize) -> &'a str {
    unsafe {
        if ptr.is_null() || len == 0 {
            ""
        } else {
            std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).unwrap_or("")
        }
    }
}

#[inline]
unsafe fn claim(out: *mut f64, value: f64) -> i32 {
    unsafe {
        if !out.is_null() {
            *out = value;
        }
        1
    }
}

/// Mirrors perry-stdlib's `dispatch_client_incoming_method` plus the
/// Readable surface (`read`, `pause`, `resume`, `destroy`, `removeListener`,
/// `unpipe`, `emit`).
unsafe fn incoming_message_method(handle: i64, name: &str, args: &[f64]) -> Option<f64> {
    unsafe {
        if !is_incoming_message_method(name)
            || crate::client_surface::js_http_is_incoming_message(handle) == 0
        {
            return None;
        }
        let self_ref =
            f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits());
        // `string_arg_ptr`, not a bare mask: an inline SSO event name or encoding
        // has no header behind its bits (#11519). The natives copy it out.
        let arg_ptr = |n: usize| perry_ffi::string_arg_ptr(args[n]);
        Some(match name {
            "pause" => crate::client_incoming_read::pause(handle),
            "resume" => crate::client_incoming_read::resume(handle),
            "read" => crate::client_incoming_read::read(
                handle,
                args.first()
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
            ),
            "destroy" => crate::client_incoming_read::destroy(
                handle,
                args.first()
                    .copied()
                    .filter(|error| !matches!(error.to_bits(), TAG_UNDEFINED | TAG_NULL)),
            ),
            "removeListener" | "off" if args.len() >= 2 => {
                let event = perry_ffi::JsValue::from_bits(args[0].to_bits())
                    .to_owned_string()
                    .unwrap_or_default();
                crate::client_incoming_read::remove_listener(
                    handle,
                    &event,
                    (args[1].to_bits() & PTR_MASK) as i64,
                )
            }
            "setEncoding" if !args.is_empty() => {
                crate::client_surface::js_http_incoming_message_set_encoding(handle, arg_ptr(0));
                self_ref
            }
            "on" | "addListener" if args.len() >= 2 => {
                crate::js_http_on(handle, arg_ptr(0), (args[1].to_bits() & PTR_MASK) as i64);
                self_ref
            }
            "once" if args.len() >= 2 => {
                crate::js_http_once(handle, arg_ptr(0), (args[1].to_bits() & PTR_MASK) as i64);
                self_ref
            }
            "pipe" if !args.is_empty() => {
                crate::client_surface::js_http_incoming_message_pipe(handle, args[0])
            }
            "unpipe" => crate::client_incoming_read::unpipe(handle, args.first().copied()),
            "emit" if !args.is_empty() => {
                let event = perry_ffi::JsValue::from_bits(args[0].to_bits())
                    .to_owned_string()
                    .unwrap_or_default();
                crate::client_incoming_read::emit(handle, &event, &args[1..])
            }
            "emit" => f64::from_bits(TAG_FALSE),
            _ => f64::from_bits(TAG_UNDEFINED),
        })
    }
}

unsafe extern "C" fn http_client_method_dispatch_ext(
    handle: i64,
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe {
        let name = name_str(method_ptr, method_len);
        if name.is_empty() {
            return 0;
        }
        if is_agent_method(name) && crate::js_ext_http_agent_is_handle(handle) != 0 {
            let v = crate::js_ext_http_agent_dispatch_method(
                handle, method_ptr, method_len, args_ptr, args_len,
            );
            return claim(out, v);
        }
        if is_client_request_method(name)
            && crate::client_request_surface::js_ext_http_client_request_is_handle(handle) != 0
        {
            let v = crate::client_request_surface::js_ext_http_client_request_dispatch_method(
                handle, method_ptr, method_len, args_ptr, args_len,
            );
            return claim(out, v);
        }
        let args: &[f64] = if args_ptr.is_null() || args_len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(args_ptr, args_len)
        };
        match incoming_message_method(handle, name, args) {
            Some(v) => claim(out, v),
            None => 0,
        }
    }
}

unsafe extern "C" fn http_client_property_dispatch_ext(
    handle: i64,
    property_ptr: *const u8,
    property_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe {
        let name = name_str(property_ptr, property_len);
        if name.is_empty() {
            return 0;
        }
        if is_agent_property(name) && crate::js_ext_http_agent_is_handle(handle) != 0 {
            let v = crate::js_ext_http_agent_dispatch_property(handle, property_ptr, property_len);
            return claim(out, v);
        }
        if is_client_request_property(name)
            && crate::client_request_surface::js_ext_http_client_request_is_handle(handle) != 0
        {
            let v = crate::client_request_surface::js_ext_http_client_request_dispatch_property(
                handle,
                property_ptr,
                property_len,
            );
            return claim(out, v);
        }
        if !is_incoming_message_property(name)
            || crate::client_surface::js_http_is_incoming_message(handle) == 0
        {
            return 0;
        }
        use crate::client_surface as im;
        let v = match name {
            _ if is_incoming_message_method(name) => {
                // The receiver is the boxed handle a call returns as `this`, not
                // the bare id: the bound method dispatches on what it captured.
                let receiver = f64::from_bits(
                    perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits(),
                );
                js_class_method_bind(receiver, name.as_ptr(), name.len())
            }
            "readable" | "readableEnded" | "closed" | "destroyed" => {
                crate::client_incoming_read::state_property(handle, name)
            }
            "statusCode" => im::js_http_status_code(handle),
            "statusMessage" => {
                let ptr = im::js_http_status_message(handle);
                if ptr.is_null() {
                    f64::from_bits(TAG_UNDEFINED)
                } else {
                    f64::from_bits(0x7FFF_0000_0000_0000 | (ptr as u64 & PTR_MASK))
                }
            }
            "headers" => im::js_http_response_headers(handle),
            "trailers" => im::js_http_response_trailers(handle),
            "socket" | "connection" => im::js_http_incoming_message_socket(handle),
            _ => im::js_http_incoming_message_req(handle),
        };
        claim(out, v)
    }
}

unsafe extern "C" fn http_client_property_set_dispatch_ext(
    handle: i64,
    property_ptr: *const u8,
    property_len: usize,
    value: f64,
) -> i32 {
    unsafe {
        let name = name_str(property_ptr, property_len);
        if !is_agent_writable(name) || crate::js_ext_http_agent_is_handle(handle) == 0 {
            return 0;
        }
        crate::js_ext_http_agent_dispatch_property_set(handle, property_ptr, property_len, value);
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{with_handle_mut, IncomingMessageHandle};
    use std::collections::HashMap;

    fn incoming_message() -> i64 {
        perry_ffi::register_handle(IncomingMessageHandle {
            owner_agent: perry_ffi::agent_post::current_agent(),
            status_code: 200,
            status_message: "OK".to_string(),
            headers: Vec::new(),
            trailers: HashMap::new(),
            body: Vec::new(),
            listeners: HashMap::new(),
            encoding: None,
            decoder_pending: Vec::new(),
            pipes: Vec::new(),
            socket_handle: 0,
            request_handle: 0,
            http_version: (1, 1),
            complete: false,
            read: Default::default(),
        })
    }

    fn read_property(handle: i64, name: &str) -> Option<f64> {
        let mut out = f64::from_bits(TAG_UNDEFINED);
        let claimed = unsafe {
            http_client_property_dispatch_ext(handle, name.as_ptr(), name.len(), &mut out)
        };
        (claimed == 1).then_some(out)
    }

    fn call(handle: i64, name: &str, args: &[f64]) -> Option<f64> {
        let mut out = f64::from_bits(TAG_UNDEFINED);
        let claimed = unsafe {
            http_client_method_dispatch_ext(
                handle,
                name.as_ptr(),
                name.len(),
                args.as_ptr(),
                args.len(),
                &mut out,
            )
        };
        (claimed == 1).then_some(out)
    }

    #[test]
    fn every_callable_readable_method_reads_as_a_bound_method() {
        perry_ffi::initialize_runtime_fixture();
        let handle = incoming_message();
        for name in [
            "on",
            "once",
            "addListener",
            "off",
            "removeListener",
            "emit",
            "pipe",
            "unpipe",
            "read",
            "pause",
            "resume",
            "setEncoding",
            "destroy",
        ] {
            let value = read_property(handle, name)
                .unwrap_or_else(|| panic!("res.{name} is not claimed by the property dispatch"));
            assert_eq!(
                value.to_bits() >> 48,
                0x7FFD,
                "res.{name} must read as a function, got {:#x}",
                value.to_bits()
            );
            assert!(
                call(handle, name, &[]).is_some(),
                "res.{name}() must be claimed by the method dispatch"
            );
        }
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn a_detached_method_runs_on_the_message_it_was_read_from() {
        perry_ffi::initialize_runtime_fixture();
        ensure_registered();
        let handle = incoming_message();
        let pause = read_property(handle, "pause").unwrap();
        unsafe {
            perry_ffi::call_value(pause, perry_ffi::JsThis::UNDEFINED, &[]);
        }
        assert_eq!(
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.read.paused),
            Some(true),
            "const p = res.pause; p() must pause res"
        );
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn unpipe_pauses_when_none_remain_and_pipe_resumes() {
        perry_ffi::initialize_runtime_fixture();
        let handle = incoming_message();
        let a = f64::from_bits(0x7FFD_0000_0000_1000);
        let b = f64::from_bits(0x7FFD_0000_0000_2000);
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.pipes = vec![a.to_bits(), b.to_bits()];
        });
        let pipes_and_paused = || {
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
                (im.pipes.clone(), im.read.paused)
            })
            .unwrap()
        };

        call(handle, "unpipe", &[a]).unwrap();
        assert_eq!(pipes_and_paused(), (vec![b.to_bits()], false));
        call(handle, "unpipe", &[a]).unwrap();
        assert_eq!(pipes_and_paused(), (vec![b.to_bits()], false));
        call(handle, "unpipe", &[]).unwrap();
        assert_eq!(pipes_and_paused(), (Vec::new(), true));
        call(handle, "pipe", &[a]).unwrap();
        assert_eq!(pipes_and_paused(), (vec![a.to_bits()], false));
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn emit_without_listeners_reports_false() {
        perry_ffi::initialize_runtime_fixture();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let event = roots.root_addr(crate::alloc_string("custom").as_raw() as i64);
        let event = f64::from_bits(0x7FFF_0000_0000_0000 | (event.get() as u64 & PTR_MASK));
        assert_eq!(call(handle, "emit", &[event]).unwrap().to_bits(), TAG_FALSE);
        perry_ffi::drop_handle(handle);
    }
}
