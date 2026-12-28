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

use crate::server::http2_server::async_iterator;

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

/// The members only an `https.Agent` has.
fn is_https_agent_member(name: &str) -> bool {
    matches!(
        name,
        "_getSession" | "_cacheSession" | "_evictSession" | "_sessionCache" | "maxCachedSessions"
    )
}

/// Whether the handle is an agent that has a listed member called `name`.
fn agent_has(handle: i64, name: &str, listed: fn(&str) -> bool) -> bool {
    if is_https_agent_member(name) {
        return crate::agent::is_https(handle);
    }
    listed(name) && crate::js_ext_http_agent_is_handle(handle) != 0
}

fn is_agent_method(name: &str) -> bool {
    matches!(
        name,
        "getName"
            | "destroy"
            | "keepSocketAlive"
            | "reuseSocket"
            | "createConnection"
            | "createSocket"
            | "addRequest"
            | "removeSocket"
    ) || is_emitter_method(name)
}

/// The methods an Agent inherits from `EventEmitter.prototype`.
fn is_emitter_method(name: &str) -> bool {
    matches!(
        name,
        "on" | "once"
            | "addListener"
            | "prependListener"
            | "prependOnceListener"
            | "emit"
            | "removeListener"
            | "off"
            | "removeAllListeners"
            | "setMaxListeners"
            | "getMaxListeners"
            | "listeners"
            | "rawListeners"
            | "listenerCount"
            | "eventNames"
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
            | "scheduling"
            | "keepAliveMsecs"
            | "agentKeepAliveTimeoutBuffer"
            | "keepAlive"
            | "destroyed"
            | "defaultPort"
            | "protocol"
            | "sockets"
            | "freeSockets"
            | "requests"
            | "addRequest"
            | "removeSocket"
            | "options"
    ) || is_emitter_method(name)
}

fn is_agent_writable(name: &str) -> bool {
    matches!(
        name,
        "maxSockets"
            | "maxFreeSockets"
            | "maxTotalSockets"
            | "totalSocketCount"
            | "scheduling"
            | "keepAliveMsecs"
            | "agentKeepAliveTimeoutBuffer"
            | "keepAlive"
            | "defaultPort"
            | "protocol"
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
            | "on"
            | "once"
            | "addListener"
            | "prependListener"
            | "prependOnceListener"
            | "removeListener"
            | "off"
            | "removeAllListeners"
            | "listeners"
            | "rawListeners"
            | "emit"
    )
}

fn is_client_request_property(name: &str) -> bool {
    is_client_request_method(name)
        || matches!(
            name,
            "method"
                | "agent"
                | "protocol"
                | "host"
                | "path"
                | "aborted"
                | "destroyed"
                | "closed"
                | "writable"
                | "finished"
                | "reusedSocket"
                | "maxHeadersCount"
                | "writableEnded"
                | "writableFinished"
                | "writableHighWaterMark"
                | "writableNeedDrain"
                | "writableObjectMode"
                | "errored"
                | "writableLength"
                | "writableCorked"
                | "headersSent"
                | "_header"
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
    "prependListener",
    "prependOnceListener",
    "removeAllListeners",
    "listenerCount",
    "listeners",
    "rawListeners",
    "eventNames",
    "setMaxListeners",
    "getMaxListeners",
    "isPaused",
    "unshift",
    "emit",
    "pipe",
    "unpipe",
    "pause",
    "resume",
    "read",
    "destroy",
    "removeListener",
    "off",
    "iterator",
    "@@asyncIterator",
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
                | "rawTrailers"
                | "trailersDistinct"
                | "socket"
                | "connection"
                | "req"
                | "readable"
                | "readableEnded"
                | "readableDidRead"
                | "readableAborted"
                | "aborted"
                | "closed"
                | "destroyed"
                | "errored"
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

/// Mirrors perry-stdlib's `dispatch_client_incoming_method` plus the rest of
/// the Readable and EventEmitter surface. `wrap` and `setTimeout` are absent:
/// see `docs/src/stdlib/http.md`.
pub(crate) unsafe fn incoming_message_method(handle: i64, name: &str, args: &[f64]) -> Option<f64> {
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
            "@@asyncIterator" => async_iterator::create(handle, true),
            "iterator" => {
                let destroys = async_iterator::destroy_on_return(args.first().copied());
                async_iterator::create(handle, destroys)
            }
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
                args.get(1)
                    .copied()
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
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
            "prependListener" => crate::client_incoming_emitter::prepend(handle, args, false),
            "prependOnceListener" => crate::client_incoming_emitter::prepend(handle, args, true),
            "removeAllListeners" => crate::client_incoming_emitter::remove_all(handle, args),
            "listenerCount" => crate::client_incoming_emitter::listener_count(handle, args),
            "listeners" => crate::client_incoming_emitter::listeners(handle, args, false),
            "rawListeners" => crate::client_incoming_emitter::listeners(handle, args, true),
            "eventNames" => crate::client_incoming_emitter::event_names(handle),
            "setMaxListeners" => crate::client_incoming_emitter::set_max_listeners(handle, args),
            "getMaxListeners" => crate::client_incoming_emitter::get_max_listeners(handle),
            "isPaused" => crate::client_incoming_read::is_paused(handle),
            "unshift" => crate::client_incoming_read::unshift(handle, args),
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
        if agent_has(handle, name, is_agent_method) {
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
        if agent_has(handle, name, is_agent_property) {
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
            "readable" | "readableEnded" | "readableDidRead" | "readableAborted" | "aborted"
            | "closed" | "destroyed" | "errored" => {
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
            "rawTrailers" => im::raw_trailers(handle),
            "trailersDistinct" => im::trailers_distinct(handle),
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
        if !agent_has(handle, name, is_agent_writable) {
            return 0;
        }
        crate::js_ext_http_agent_dispatch_property_set(handle, property_ptr, property_len, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    use crate::{IncomingMessageHandle, with_handle_mut};
    use std::collections::HashMap;

    fn incoming_message() -> i64 {
        perry_ffi::register_handle(IncomingMessageHandle {
            owner_agent: perry_ffi::agent_post::current_agent(),
            status_code: 200,
            status_message: "OK".to_string(),
            headers: Vec::new(),
            trailers: Vec::new(),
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
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let event = roots.root_nanbox(string("x"));
        let cb = roots.root_nanbox(listener(&roots, 1));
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
            "prependListener",
            "prependOnceListener",
            "removeAllListeners",
            "listenerCount",
            "listeners",
            "rawListeners",
            "eventNames",
            "setMaxListeners",
            "getMaxListeners",
            "isPaused",
            "unshift",
        ] {
            let value = read_property(handle, name)
                .unwrap_or_else(|| panic!("res.{name} is not claimed by the property dispatch"));
            assert_eq!(
                value.to_bits() >> 48,
                0x7FFD,
                "res.{name} must read as a function, got {:#x}",
                value.to_bits()
            );
            let args: Vec<f64> = match name {
                "setMaxListeners" => vec![10.0],
                "prependListener" | "prependOnceListener" => vec![event.get(), cb.get()],
                _ => Vec::new(),
            };
            assert!(
                call(handle, name, &args).is_some(),
                "res.{name}() must be claimed by the method dispatch"
            );
        }
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn a_detached_method_runs_on_the_message_it_was_read_from() {
        crate::test_runtime::initialize();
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

    thread_local! {
        static UNPIPED: std::cell::RefCell<Vec<(String, u64, u64)>> =
            const { std::cell::RefCell::new(Vec::new()) };
    }

    extern "C" fn record_emit(
        _: *const perry_ffi::RawClosureHeader,
        this: perry_ffi::JsThis,
        event: f64,
        source: f64,
        _info: f64,
    ) -> f64 {
        let event = perry_ffi::JsValue::from_bits(event.to_bits())
            .to_owned_string()
            .unwrap_or_default();
        UNPIPED.with(|seen| {
            seen.borrow_mut()
                .push((event, this.bits(), source.to_bits()))
        });
        f64::from_bits(TAG_UNDEFINED)
    }

    /// A destination whose `emit` records `(event, this, args[1])`.
    fn recording_destination(roots: &perry_ffi::TransientRootScope) -> f64 {
        unsafe extern "C" {
            fn js_object_set_field_by_name(
                object: *mut perry_ffi::ObjectHeader,
                key: *const perry_ffi::StringHeader,
                value: f64,
            );
        }
        let dest = roots.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        let emit = roots
            .root_addr(
                perry_ffi::alloc_closure(perry_ffi::js_function_info!(record_emit, 3), 0) as i64,
            );
        let key = roots.root_addr(crate::alloc_string("emit").as_raw() as i64);
        unsafe {
            js_object_set_field_by_name(
                perry_ffi::JsValue::from_bits(dest.get().to_bits()).as_pointer(),
                key.get() as *const perry_ffi::StringHeader,
                f64::from_bits(
                    perry_ffi::JsValue::from_object_ptr(emit.get() as usize as *mut u8).bits(),
                ),
            );
        }
        dest.get()
    }

    #[test]
    fn unpipe_tells_each_dropped_destination() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let a = roots.root_nanbox(recording_destination(&roots));
        let b = roots.root_nanbox(recording_destination(&roots));
        let c = roots.root_nanbox(recording_destination(&roots));
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.pipes = vec![a.get().to_bits(), b.get().to_bits(), c.get().to_bits()];
        });
        let take = || UNPIPED.with(|seen| std::mem::take(&mut *seen.borrow_mut()));
        take();

        call(handle, "unpipe", &[b.get()]).unwrap();
        assert_eq!(
            take(),
            vec![(
                "unpipe".to_string(),
                b.get().to_bits(),
                response_value(handle)
            )]
        );
        call(handle, "unpipe", &[b.get()]).unwrap();
        assert!(take().is_empty(), "a destination not piped hears nothing");
        call(handle, "unpipe", &[]).unwrap();
        let rest = take();
        assert_eq!(
            rest.iter().map(|(_, this, _)| *this).collect::<Vec<_>>(),
            vec![a.get().to_bits(), c.get().to_bits()]
        );
        assert!(
            rest.iter()
                .all(|(event, _, src)| event == "unpipe" && *src == response_value(handle))
        );
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn unpipe_pauses_when_none_remain_and_pipe_resumes() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let a = roots.root_nanbox(recording_destination(&roots));
        let b = roots.root_nanbox(recording_destination(&roots));
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.pipes = vec![a.get().to_bits(), b.get().to_bits()];
        });
        let pipes_and_paused = || {
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
                (im.pipes.clone(), im.read.paused)
            })
            .unwrap()
        };

        call(handle, "unpipe", &[a.get()]).unwrap();
        assert_eq!(pipes_and_paused(), (vec![b.get().to_bits()], false));
        call(handle, "unpipe", &[a.get()]).unwrap();
        assert_eq!(pipes_and_paused(), (vec![b.get().to_bits()], false));
        call(handle, "unpipe", &[]).unwrap();
        assert_eq!(pipes_and_paused(), (Vec::new(), true));
        call(handle, "pipe", &[a.get()]).unwrap();
        assert_eq!(pipes_and_paused(), (vec![a.get().to_bits()], false));
        perry_ffi::drop_handle(handle);
    }

    fn string(value: &str) -> f64 {
        f64::from_bits(
            perry_ffi::JsValue::from_string_ptr(crate::alloc_string(value).as_raw()).bits(),
        )
    }

    fn response_value(handle: i64) -> u64 {
        perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits()
    }

    thread_local! {
        static SEEN_THIS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    }

    extern "C" fn record_this(
        _: *const perry_ffi::RawClosureHeader,
        this: perry_ffi::JsThis,
    ) -> f64 {
        SEEN_THIS.with(|seen| seen.set(this.bits()));
        f64::from_bits(TAG_UNDEFINED)
    }

    fn this_recorder() -> i64 {
        perry_ffi::alloc_closure(perry_ffi::js_function_info!(record_this, 0), 0) as i64
    }

    fn seen_this() -> u64 {
        SEEN_THIS.with(|seen| seen.replace(0))
    }

    #[test]
    fn emit_without_listeners_reports_false() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let event = roots.root_nanbox(string("custom"));
        assert_eq!(
            call(handle, "emit", &[event.get()]).unwrap().to_bits(),
            TAG_FALSE
        );
        perry_ffi::drop_handle(handle);
    }

    fn thrown_by(f: impl FnOnce()) -> Option<f64> {
        perry_runtime::exception::catch_js_throw(f).err()
    }

    #[test]
    fn an_error_emit_without_a_listener_throws_as_node_does() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let event = roots.root_nanbox(string("error"));
        let error = roots.root_nanbox(f64::from_bits(
            perry_ffi::error_value_with_code("boom", "E_TEST", perry_ffi::ErrorKind::Error).bits(),
        ));

        let thrown = thrown_by(|| {
            call(handle, "emit", &[event.get(), error.get()]);
        })
        .expect("emit('error', err) with no listener must throw");
        assert_eq!(thrown.to_bits(), error.get().to_bits(), "the Error itself");

        let detail = roots.root_nanbox(string("str"));
        let thrown = thrown_by(|| {
            call(handle, "emit", &[event.get(), detail.get()]);
        })
        .expect("emit('error', 'str') with no listener must throw");
        let field = |name: &str| {
            perry_ffi::object_field_by_name(perry_ffi::JsValue::from_bits(thrown.to_bits()), name)
                .to_owned_string()
        };
        assert_eq!(field("code").as_deref(), Some("ERR_UNHANDLED_ERROR"));
        assert_eq!(
            field("message").as_deref(),
            Some("Unhandled error. ('str')")
        );

        let listener = roots.root_addr(this_recorder());
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.listeners
                .insert("error".to_string(), vec![listener.get()]);
        });
        assert!(
            thrown_by(|| {
                call(handle, "emit", &[event.get(), error.get()]);
            })
            .is_none()
        );
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn listeners_run_with_this_set_to_the_response() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let listener = roots.root_addr(this_recorder());
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.listeners.insert("x".to_string(), vec![listener.get()]);
            im.listeners
                .insert("data".to_string(), vec![listener.get()]);
        });
        seen_this();

        unsafe { crate::client_events::fire_incoming_event(handle, "x", None) };
        assert_eq!(seen_this(), response_value(handle), "a native event");

        let event = roots.root_nanbox(string("x"));
        call(handle, "emit", &[event.get()]).unwrap();
        assert_eq!(seen_this(), response_value(handle), "res.emit");

        unsafe { crate::client_incoming_read::deliver_to_consumers(handle, b"chunk", false) };
        assert_eq!(seen_this(), response_value(handle), "a 'data' chunk");
        perry_ffi::drop_handle(handle);
    }

    thread_local! {
        static CALLED: std::cell::RefCell<Vec<u32>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    extern "C" fn record_id(
        closure: *const perry_ffi::RawClosureHeader,
        _: perry_ffi::JsThis,
    ) -> f64 {
        let id = unsafe { perry_ffi::closure_capture_f64(closure, 0) } as u32;
        CALLED.with(|called| called.borrow_mut().push(id));
        f64::from_bits(TAG_UNDEFINED)
    }

    /// A listener that records `id` when it runs.
    fn listener(roots: &perry_ffi::TransientRootScope, id: u32) -> f64 {
        let closure = roots
            .root_addr(
                perry_ffi::alloc_closure(perry_ffi::js_function_info!(record_id, 0), 1) as i64,
            );
        unsafe {
            perry_ffi::set_closure_capture_f64(
                closure.get() as *mut perry_ffi::RawClosureHeader,
                0,
                id as f64,
            );
        }
        f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(closure.get() as usize as *mut u8).bits(),
        )
    }

    fn called() -> Vec<u32> {
        CALLED.with(|called| std::mem::take(&mut *called.borrow_mut()))
    }

    fn array_bits(value: f64) -> Vec<u64> {
        let array =
            perry_ffi::JsValue::from_bits(value.to_bits()).as_pointer::<perry_ffi::ArrayHeader>();
        let len = unsafe { perry_ffi::js_array_length(array) };
        (0..len)
            .map(|i| unsafe { perry_ffi::js_array_get(array, i) }.bits())
            .collect()
    }

    fn array_strings(value: f64) -> Vec<String> {
        array_bits(value)
            .into_iter()
            .map(|bits| {
                perry_ffi::JsValue::from_bits(bits)
                    .to_owned_string()
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn prepended_and_once_listeners_keep_node_order_and_introspection() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let roots = perry_ffi::TransientRootScope::enter();
        let x = roots.root_nanbox(string("x"));
        let y = roots.root_nanbox(string("y"));
        let a = roots.root_nanbox(listener(&roots, 1));
        let b = roots.root_nanbox(listener(&roots, 2));
        let c = roots.root_nanbox(listener(&roots, 3));
        call(handle, "on", &[x.get(), a.get()]).unwrap();
        call(handle, "prependListener", &[x.get(), b.get()]).unwrap();
        call(handle, "prependOnceListener", &[x.get(), c.get()]).unwrap();
        call(handle, "on", &[y.get(), b.get()]).unwrap();

        assert_eq!(call(handle, "listenerCount", &[x.get()]), Some(3.0));
        assert_eq!(
            call(handle, "listenerCount", &[x.get(), c.get()]),
            Some(1.0)
        );
        assert_eq!(
            array_bits(call(handle, "listeners", &[x.get()]).unwrap()),
            vec![c.get().to_bits(), b.get().to_bits(), a.get().to_bits()]
        );
        let raw = array_bits(call(handle, "rawListeners", &[x.get()]).unwrap());
        assert_ne!(
            raw[0],
            c.get().to_bits(),
            "a once listener is listed raw as its wrapper"
        );
        assert_eq!(&raw[1..], &[b.get().to_bits(), a.get().to_bits()]);
        assert_eq!(
            call(handle, "listenerCount", &[x.get(), f64::from_bits(raw[0])]),
            Some(1.0),
            "the once wrapper counts as its own listener"
        );
        let not_callable = thrown_by(|| {
            call(handle, "prependListener", &[x.get(), 42.0]);
        })
        .expect("a non-function listener is refused at registration");
        assert_eq!(
            perry_ffi::object_field_by_name(
                perry_ffi::JsValue::from_bits(not_callable.to_bits()),
                "code"
            )
            .to_owned_string()
            .as_deref(),
            Some("ERR_INVALID_ARG_TYPE")
        );
        assert_eq!(call(handle, "listenerCount", &[x.get()]), Some(3.0));
        assert_eq!(
            array_strings(call(handle, "eventNames", &[]).unwrap()),
            vec!["x", "y"]
        );

        called();
        call(handle, "emit", &[x.get()]).unwrap();
        call(handle, "emit", &[x.get()]).unwrap();
        assert_eq!(called(), vec![3, 2, 1, 2, 1]);

        call(handle, "removeAllListeners", &[y.get()]).unwrap();
        assert_eq!(call(handle, "listenerCount", &[y.get()]), Some(0.0));
        assert_eq!(
            array_strings(call(handle, "eventNames", &[]).unwrap()),
            vec!["x"]
        );
        call(handle, "on", &[y.get(), a.get()]).unwrap();
        call(
            handle,
            "removeAllListeners",
            &[f64::from_bits(TAG_UNDEFINED)],
        )
        .unwrap();
        assert_eq!(
            array_strings(call(handle, "eventNames", &[]).unwrap()),
            vec!["x", "y"],
            "an explicit undefined names one key, not every event"
        );
        call(handle, "removeAllListeners", &[]).unwrap();
        assert!(array_strings(call(handle, "eventNames", &[]).unwrap()).is_empty());
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn the_client_installed_end_listener_counts_until_removed() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        crate::client_incoming_emitter::install_response_on_end(handle);
        let roots = perry_ffi::TransientRootScope::enter();
        let end = roots.root_nanbox(string("end"));
        let x = roots.root_nanbox(string("x"));
        let a = roots.root_nanbox(listener(&roots, 1));
        call(handle, "on", &[x.get(), a.get()]).unwrap();
        call(handle, "on", &[end.get(), a.get()]).unwrap();
        assert_eq!(
            array_strings(call(handle, "eventNames", &[]).unwrap()),
            vec!["end", "x"]
        );
        assert_eq!(call(handle, "listenerCount", &[end.get()]), Some(2.0));
        let listed = array_bits(call(handle, "listeners", &[end.get()]).unwrap());
        assert_eq!(listed.len(), 2);
        assert_eq!(
            listed[0] >> 48,
            0x7FFD,
            "the internal listener is a function"
        );
        assert_eq!(listed[1], a.get().to_bits());

        call(handle, "removeAllListeners", &[end.get()]).unwrap();
        assert_eq!(call(handle, "listenerCount", &[end.get()]), Some(0.0));
        assert_eq!(
            array_strings(call(handle, "eventNames", &[]).unwrap()),
            vec!["x"]
        );
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn max_listeners_default_set_and_validation() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        assert_eq!(call(handle, "getMaxListeners", &[]), Some(10.0));
        call(handle, "setMaxListeners", &[3.0]).unwrap();
        assert_eq!(call(handle, "getMaxListeners", &[]), Some(3.0));
        let code_of = |thrown: f64| {
            perry_ffi::object_field_by_name(perry_ffi::JsValue::from_bits(thrown.to_bits()), "code")
                .to_owned_string()
        };
        let negative = thrown_by(|| {
            call(handle, "setMaxListeners", &[-1.0]);
        })
        .expect("a negative count throws");
        assert_eq!(code_of(negative).as_deref(), Some("ERR_OUT_OF_RANGE"));
        let roots = perry_ffi::TransientRootScope::enter();
        let text = roots.root_nanbox(string("3"));
        let wrong_type = thrown_by(|| {
            call(handle, "setMaxListeners", &[text.get()]);
        })
        .expect("a string count throws");
        assert_eq!(code_of(wrong_type).as_deref(), Some("ERR_INVALID_ARG_TYPE"));
        assert_eq!(call(handle, "getMaxListeners", &[]), Some(3.0));
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn is_paused_follows_pause_resume_and_readable() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        let paused = || call(handle, "isPaused", &[]).unwrap().to_bits() == TAG_TRUE;
        assert!(!paused());
        call(handle, "pause", &[]).unwrap();
        assert!(paused());
        call(handle, "resume", &[]).unwrap();
        assert!(!paused());
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| {
            im.read.readable_listening = true
        });
        assert!(paused(), "a 'readable' listener sets flowing to false");
        perry_ffi::drop_handle(handle);
    }

    #[test]
    fn unshift_puts_bytes_back_in_front_and_refuses_after_end() {
        crate::test_runtime::initialize();
        let handle = incoming_message();
        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.body = b"body".to_vec());
        let roots = perry_ffi::TransientRootScope::enter();
        let a = roots.root_nanbox(string("a"));
        let hex = roots.root_nanbox(string("6869"));
        let hex_name = roots.root_nanbox(string("hex"));
        let base64 = roots.root_nanbox(string("YR"));
        let base64_name = roots.root_nanbox(string("base64"));
        assert_eq!(
            call(handle, "unshift", &[a.get()]).unwrap().to_bits(),
            TAG_TRUE
        );
        assert_eq!(
            call(handle, "unshift", &[hex.get(), hex_name.get()])
                .unwrap()
                .to_bits(),
            TAG_TRUE
        );
        call(handle, "unshift", &[base64.get(), base64_name.get()]).unwrap();
        assert_eq!(
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.body.clone()).unwrap(),
            b"ahiabody".to_vec(),
            "base64 decodes as Buffer.from does, trailing bits included"
        );

        with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.read.ended = true);
        assert_eq!(
            call(handle, "unshift", &[a.get()]).unwrap().to_bits(),
            TAG_FALSE
        );
        assert!(
            with_handle_mut::<IncomingMessageHandle, _, _>(handle, |im| im.read.destroyed
                && im.read.pending_error != 0)
            .unwrap(),
            "unshift after 'end' destroys the message with an error"
        );
        perry_ffi::drop_handle(handle);
    }
}
