//! The own members of `Http2ServerRequest.prototype` and
//! `Http2ServerResponse.prototype`. Each has its name in a capture, and reaches
//! the record of its receiver by the same dispatch as a direct use of it.

use perry_ffi::{JsThis, RawClosureHeader, TransientRootScope};

use super::prototypes::{define, method_as, named};
use super::*;
use crate::server::handle_dispatch::{
    http_server_handle_kind, js_ext_http_incoming_message_dispatch_method,
    js_ext_http_incoming_message_dispatch_property,
    js_ext_http_incoming_message_dispatch_property_set,
    js_ext_http_server_response_dispatch_method, js_ext_http_server_response_dispatch_property,
    js_ext_http_server_response_dispatch_property_set,
};

unsafe extern "C" {
    fn js_typeerror_new(message: *mut perry_ffi::StringHeader) -> *mut std::ffi::c_void;
}

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

struct Members {
    getters: &'static [&'static str],
    accessors: &'static [&'static str],
    methods: &'static [(&'static str, u32)],
}

const REQUEST: Members = Members {
    getters: &[
        "aborted",
        "complete",
        "stream",
        "headers",
        "rawHeaders",
        "trailers",
        "rawTrailers",
        "httpVersionMajor",
        "httpVersionMinor",
        "httpVersion",
        "socket",
        "connection",
        "authority",
        "scheme",
    ],
    accessors: &["method", "url"],
    methods: &[("_read", 1), ("setTimeout", 2)],
};

const RESPONSE: Members = Members {
    getters: &[
        "_header",
        "writableEnded",
        "finished",
        "socket",
        "connection",
        "stream",
        "headersSent",
        "writableCorked",
        "writableHighWaterMark",
        "writableObjectMode",
        "writableFinished",
        "writableLength",
        "writableNeedDrain",
    ],
    accessors: &["sendDate", "statusCode", "statusMessage"],
    methods: &[
        ("setTrailer", 2),
        ("addTrailers", 1),
        ("getHeader", 1),
        ("getHeaderNames", 0),
        ("getHeaders", 0),
        ("hasHeader", 1),
        ("removeHeader", 1),
        ("setHeader", 2),
        ("appendHeader", 2),
        ("flushHeaders", 0),
        ("writeHead", 3),
        ("cork", 0),
        ("uncork", 0),
        ("write", 3),
        ("end", 3),
        ("destroy", 1),
        ("setTimeout", 2),
        ("createPushResponse", 2),
        ("writeInformation", 2),
        ("writeContinue", 0),
        ("writeEarlyHints", 1),
    ],
};

/// A compat object.
#[derive(Clone, Copy)]
enum Receiver {
    Request(i64),
    Response(i64),
}

fn receiver(this: JsThis) -> Option<Receiver> {
    let value = JsValue::from_bits(this.as_f64().to_bits());
    let handle = (value.bits() & PTR_MASK) as i64;
    match value.is_handle().then(|| http_server_handle_kind(handle)) {
        Some(3) => Some(Receiver::Response(handle)),
        Some(4) => Some(Receiver::Request(handle)),
        _ => None,
    }
}

/// The name of the member that `closure` is.
fn name_of(closure: *const RawClosureHeader) -> String {
    // SAFETY: every closure of this file is made with its name in a capture.
    let name = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    jsvalue_to_owned_string(name).unwrap_or_default()
}

pub(crate) extern "C" fn read_member(closure: *const RawClosureHeader, this: JsThis) -> f64 {
    let name = name_of(closure);
    let (at, len) = (name.as_ptr(), name.len());
    if name == "stream" {
        let handle = match receiver(this) {
            Some(Receiver::Request(handle) | Receiver::Response(handle)) => handle,
            None => return UNDEFINED,
        };
        return server_stream::of_compat(handle).unwrap_or(UNDEFINED);
    }
    // SAFETY: the name is live.
    unsafe {
        match receiver(this) {
            Some(Receiver::Request(handle)) => {
                js_ext_http_incoming_message_dispatch_property(handle, at, len)
            }
            Some(Receiver::Response(handle)) => {
                js_ext_http_server_response_dispatch_property(handle, at, len)
            }
            None => UNDEFINED,
        }
    }
}

pub(crate) extern "C" fn write_member(
    closure: *const RawClosureHeader,
    this: JsThis,
    value: f64,
) -> f64 {
    let name = name_of(closure);
    let (at, len) = (name.as_ptr(), name.len());
    // SAFETY: the name and the value are live.
    unsafe {
        match receiver(this) {
            Some(Receiver::Request(handle)) => {
                js_ext_http_incoming_message_dispatch_property_set(handle, at, len, value)
            }
            Some(Receiver::Response(handle)) => {
                js_ext_http_server_response_dispatch_property_set(handle, at, len, value)
            }
            None => 0,
        }
    };
    UNDEFINED
}

pub(crate) extern "C" fn call_member(
    closure: *const RawClosureHeader,
    this: JsThis,
    a: f64,
    b: f64,
    c: f64,
) -> f64 {
    let name = name_of(closure);
    let (at, len) = (name.as_ptr(), name.len());
    let args = [a, b, c];
    let args = super::prototypes::given(&args);
    // SAFETY: the name and the arguments are live.
    unsafe {
        match receiver(this) {
            Some(Receiver::Request(handle)) => js_ext_http_incoming_message_dispatch_method(
                handle,
                at,
                len,
                args.as_ptr(),
                args.len(),
            ),
            Some(Receiver::Response(handle)) => js_ext_http_server_response_dispatch_method(
                handle,
                at,
                len,
                args.as_ptr(),
                args.len(),
            ),
            // A late call on a closed one whose record is gone does nothing.
            None if JsValue::from_bits(this.as_f64().to_bits()).is_handle() => UNDEFINED,
            None => {
                let text = format!("{name} was called on an object that is not of node:http2");
                let error = js_typeerror_new(alloc_string(&text).as_raw());
                let error = JsValue::from_object_ptr(error).bits();
                perry_ffi::throw_program_value(f64::from_bits(error))
            }
        }
    }
}

fn getter_info() -> *const perry_ffi::JsFunctionInfo {
    perry_ffi::fn_info!(#[realm(realm_decl! { "node:http2.Http2ServerRequest.prototype.aborted.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.complete.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.stream.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.headers.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.rawHeaders.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.trailers.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.rawTrailers.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.httpVersionMajor.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.httpVersionMinor.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.httpVersion.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.socket.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.connection.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.authority.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.scheme.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.method.<get>", capture = property_key; "node:http2.Http2ServerRequest.prototype.url.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype._header.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableEnded.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.finished.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.socket.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.connection.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.stream.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.headersSent.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableCorked.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableHighWaterMark.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableObjectMode.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableFinished.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableLength.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.writableNeedDrain.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.sendDate.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.statusCode.<get>", capture = property_key; "node:http2.Http2ServerResponse.prototype.statusMessage.<get>", capture = property_key; })] export crate::server::http2_server::compat_prototypes::read_member, 0; with_flags(perry_ffi::FN_BUILTIN))
}

fn setter_info() -> *const perry_ffi::JsFunctionInfo {
    perry_ffi::fn_info!(#[realm(realm_decl! { "node:http2.Http2ServerRequest.prototype.method.<set>", capture = property_key; "node:http2.Http2ServerRequest.prototype.url.<set>", capture = property_key; "node:http2.Http2ServerResponse.prototype.sendDate.<set>", capture = property_key; "node:http2.Http2ServerResponse.prototype.statusCode.<set>", capture = property_key; "node:http2.Http2ServerResponse.prototype.statusMessage.<set>", capture = property_key; })] export crate::server::http2_server::compat_prototypes::write_member, 1; with_flags(perry_ffi::FN_BUILTIN))
}

fn method_info() -> *const perry_ffi::JsFunctionInfo {
    perry_ffi::fn_info!(#[realm(realm_decl! { "node:http2.Http2ServerRequest.prototype._read", capture = property_key; "node:http2.Http2ServerRequest.prototype.setTimeout", capture = property_key; "node:http2.Http2ServerResponse.prototype.setTrailer", capture = property_key; "node:http2.Http2ServerResponse.prototype.addTrailers", capture = property_key; "node:http2.Http2ServerResponse.prototype.getHeader", capture = property_key; "node:http2.Http2ServerResponse.prototype.getHeaderNames", capture = property_key; "node:http2.Http2ServerResponse.prototype.getHeaders", capture = property_key; "node:http2.Http2ServerResponse.prototype.hasHeader", capture = property_key; "node:http2.Http2ServerResponse.prototype.removeHeader", capture = property_key; "node:http2.Http2ServerResponse.prototype.setHeader", capture = property_key; "node:http2.Http2ServerResponse.prototype.appendHeader", capture = property_key; "node:http2.Http2ServerResponse.prototype.flushHeaders", capture = property_key; "node:http2.Http2ServerResponse.prototype.writeHead", capture = property_key; "node:http2.Http2ServerResponse.prototype.cork", capture = property_key; "node:http2.Http2ServerResponse.prototype.uncork", capture = property_key; "node:http2.Http2ServerResponse.prototype.write", capture = property_key; "node:http2.Http2ServerResponse.prototype.end", capture = property_key; "node:http2.Http2ServerResponse.prototype.destroy", capture = property_key; "node:http2.Http2ServerResponse.prototype.setTimeout", capture = property_key; "node:http2.Http2ServerResponse.prototype.createPushResponse", capture = property_key; "node:http2.Http2ServerResponse.prototype.writeInformation", capture = property_key; "node:http2.Http2ServerResponse.prototype.writeContinue", capture = property_key; "node:http2.Http2ServerResponse.prototype.writeEarlyHints", capture = property_key; })] export crate::server::http2_server::compat_prototypes::call_member, 3; with_flags(perry_ffi::FN_BUILTIN))
}

pub(super) fn install(proto: f64, response: bool) {
    let members = if response { RESPONSE } else { REQUEST };
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    let yes = bool_value(true);
    let names = members.getters.iter().map(|name| (*name, false));
    for (name, writes) in names.chain(members.accessors.iter().map(|name| (*name, true))) {
        let getter = scope.root_nanbox(named(getter_info(), name, &format!("get {name}"), 0));
        let setter = scope.root_nanbox(match writes {
            true => named(setter_info(), name, &format!("set {name}"), 1),
            false => UNDEFINED,
        });
        let key = string_value(name);
        define(
            proto.get(),
            key,
            &[
                ("get", getter.get()),
                ("set", setter.get()),
                ("configurable", yes),
            ],
        );
    }
    for (name, length) in members.methods {
        let key = string_value(name);
        method_as(proto.get(), key, name, false, method_info(), *length);
    }
}
