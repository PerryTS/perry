//! The members of the prototypes of `node:http2`. perry-runtime makes each
//! constructor with its chain and asks for the members here, once.
//!
//! A server is no `net.Server` with a transport and a stream keeps no state of
//! `Duplex`, so they also have the members of those that reach their records.

use perry_ffi::native_payload::PayloadPrototype;
use perry_ffi::{JsThis, RawClosureHeader, TransientRootScope};

use super::object::handle_of;
use super::*;
use crate::server::handle_dispatch::{server_method, server_property};
use crate::server::request;

unsafe extern "C" {
    fn js_object_define_property(object: f64, key: f64, descriptor: f64) -> f64;
    fn js_symbol_for(key: f64) -> f64;
    fn js_symbol_well_known_async_iterator() -> f64;
    fn js_server_install_async_dispose(proto: f64, http: bool);
    fn js_util_inspect(value: f64, options: f64) -> f64;
    fn js_node_stream_method_on(emitter: i64, event: f64, listener: f64) -> f64;
    fn js_node_stream_method_prepend_listener(emitter: i64, event: f64, listener: f64) -> f64;
    fn js_node_stream_method_remove_listener(emitter: i64, event: f64, listener: f64) -> f64;
    fn js_node_stream_method_remove_all_listeners(emitter: i64, event: f64) -> f64;
}

const UNDEFINED: f64 = f64::from_bits(TAG_UNDEFINED);

/// Define `key` of `object` as Node's `ObjectDefineProperty` does.
pub(super) fn define(object: f64, key: f64, fields: &[(&str, f64)]) {
    let scope = TransientRootScope::enter();
    let (object, key) = (scope.root_nanbox(object), scope.root_nanbox(key));
    let fields: Vec<_> = fields
        .iter()
        .map(|(name, value)| (*name, JsValue::from_bits(value.to_bits())))
        .collect();
    let descriptor = perry_ffi::alloc_null_proto_object(&fields);
    // SAFETY: three live values.
    unsafe {
        js_object_define_property(object.get(), key.get(), f64::from_bits(descriptor.bits()))
    };
}

/// An ordinary field of an object.
fn define_field(object: f64, name: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let (object, value) = (scope.root_nanbox(object), scope.root_nanbox(value));
    let (key, yes) = (string_value(name), bool_value(true));
    define(
        object.get(),
        key,
        &[
            ("value", value.get()),
            ("writable", yes),
            ("enumerable", yes),
            ("configurable", yes),
        ],
    );
}

/// A function called `name`. Its body can read the key of its member from a
/// capture.
pub(super) fn named(
    info: *const perry_ffi::JsFunctionInfo,
    member: &str,
    name: &str,
    length: u32,
) -> f64 {
    let scope = TransientRootScope::enter();
    let member = scope.root_nanbox(string_value(member));
    // SAFETY: every record of a native body is a static.
    let info = unsafe { &*info };
    let function = scope.root_nanbox(handle_to_pointer_f64(
        perry_ffi::alloc_closure(info, 1) as i64
    ));
    let closure = (function.get().to_bits() & PTR_MASK) as *mut RawClosureHeader;
    // SAFETY: made just now with room for one capture.
    unsafe { perry_ffi::set_closure_capture_f64(closure, 0, member.get()) };
    let text = scope.root_nanbox(string_value(name));
    let yes = bool_value(true);
    for (field, value) in [("name", text.get()), ("length", f64::from(length))] {
        let field = scope.root_nanbox(string_value(field));
        define(
            function.get(),
            field.get(),
            &[("value", value), ("configurable", yes)],
        );
    }
    function.get()
}

/// A method under `key`, whose function is called `name`.
pub(super) fn method_as(
    proto: f64,
    key: f64,
    name: &str,
    enumerable: bool,
    info: *const perry_ffi::JsFunctionInfo,
    length: u32,
) {
    let scope = TransientRootScope::enter();
    let (proto, key) = (scope.root_nanbox(proto), scope.root_nanbox(key));
    let method = scope.root_nanbox(named(info, name, name, length));
    let yes = bool_value(true);
    define(
        proto.get(),
        key.get(),
        &[
            ("value", method.get()),
            ("writable", yes),
            ("enumerable", bool_value(enumerable)),
            ("configurable", yes),
        ],
    );
}

/// The arguments of a call, without those that were not given.
pub(super) fn given(args: &[f64]) -> &[f64] {
    let is_given = |arg: &f64| arg.to_bits() != TAG_UNDEFINED;
    &args[..args.iter().rposition(is_given).map_or(0, |last| last + 1)]
}

macro_rules! getters {
    ($proto:expr, $read:path; $($name:literal),+ $(,)?) => {$({
        unsafe extern "C" fn get(_: *const RawClosureHeader, this: JsThis) -> f64 {
            match handle_of(this.as_f64()) {
                0 => UNDEFINED,
                handle => $read(handle, $name),
            }
        }
        $proto.getter($name, perry_ffi::js_function_info!(get, 0; with_flags(perry_ffi::FN_BUILTIN)));
    })+};
}

macro_rules! body {
    ($call:path, $name:literal, $count:tt [$($arg:ident)*]) => {{
        unsafe extern "C" fn run(
            _: *const RawClosureHeader,
            this: JsThis,
            $($arg: f64),*
        ) -> f64 {
            match handle_of(this.as_f64()) {
                0 => invalid_receiver($name),
                handle => $call(handle, $name, given(&[$($arg),*])),
            }
        }
        perry_ffi::js_function_info!(run, $count; with_flags(perry_ffi::FN_BUILTIN))
    }};
}

/// Each with the arguments that its body reads and its `length`.
macro_rules! methods {
    ($proto:expr, $call:path; $($name:literal $count:tt $args:tt $length:literal),+ $(,)?) => {
        $($proto.method($name, body!($call, $name, $count $args), $length);)+
    };
}

/// What a program assigns for the connections of a server reaches its record.
macro_rules! limits {
    ($target:expr, $enumerable:expr; $($name:literal),+ $(,)?) => {$({
        unsafe extern "C" fn get(_: *const RawClosureHeader, this: JsThis) -> f64 {
            server_property(handle_of(this.as_f64()), $name)
        }
        unsafe extern "C" fn set(_: *const RawClosureHeader, this: JsThis, value: f64) -> f64 {
            if !set_http1_limit(handle_of(this.as_f64()), $name, value) {
                define_field(this.as_f64(), $name, value);
            }
            UNDEFINED
        }
        let scope = TransientRootScope::enter();
        let target = scope.root_nanbox($target);
        let closure = |info| {
            scope.root_nanbox(handle_to_pointer_f64(perry_ffi::alloc_closure(info, 0) as i64))
        };
        let get = closure(perry_ffi::js_function_info!(get, 0; with_flags(perry_ffi::FN_BUILTIN)));
        let set = closure(perry_ffi::js_function_info!(set, 1; with_flags(perry_ffi::FN_BUILTIN)));
        define(
            target.get(),
            string_value($name),
            &[
                ("get", get.get()),
                ("set", set.get()),
                ("enumerable", bool_value($enumerable)),
                ("configurable", bool_value(true)),
            ],
        );
    })+};
}

pub(super) fn invalid_receiver(method: &str) -> f64 {
    perry_ffi::throw_with_code(
        &format!("{method} was called on an object that is not of node:http2"),
        "ERR_INVALID_THIS",
        perry_ffi::ErrorKind::TypeError,
    )
}

/// Install the members of the prototype of the constructor `name`.
pub(crate) fn install(proto: f64, name: &str) {
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    // SAFETY: the runtime gives the prototype object it just made.
    let members = || unsafe {
        PayloadPrototype::from_raw((proto.get().to_bits() & PTR_MASK) as *mut std::ffi::c_void)
    };
    let key = |name: &str| scope.root_nanbox(string_value(name)).get();
    match name {
        "#Http2Server" | "#Http2SecureServer" => {
            install_server(&mut members(), name == "#Http2SecureServer");
            // SAFETY: the arguments of a call are live.
            unsafe { js_server_install_async_dispose(proto.get(), true) };
            // For the HTTP/1 connections of `allowHTTP1`.
            limits!(proto.get(), false;
                "maxRequestsPerSocket", "keepAliveTimeout", "keepAliveTimeoutBuffer",
                "headersTimeout", "requestTimeout",
            );
        }
        "Http2ServerRequest" | "Http2ServerResponse" => {
            compat_prototypes::install(proto.get(), name == "Http2ServerResponse");
        }
        "#Http2Session" => {
            install_session(&mut members());
            let info = body!(dispatch::session_method, "setTimeout", 2 [a b]);
            method_as(
                proto.get(),
                key("setTimeout"),
                "setStreamTimeout",
                true,
                info,
                2,
            );
            install_inspect(
                proto.get(),
                perry_ffi::js_function_info!(inspect_session, 2),
            );
        }
        "#ServerHttp2Session" => {
            let mut members = members();
            getters!(members, dispatch::session_property; "server");
            methods!(members, dispatch::session_method; "altsvc" 2 [a b] 2, "origin" 4 [a b c d] 0);
        }
        "#ClientHttp2Session" => {
            methods!(members(), dispatch::session_method; "request" 2 [a b] 2);
        }
        "#Http2Stream" => {
            install_stream(&mut members());
            for (name, called, info) in [
                (
                    "setTimeout",
                    "setStreamTimeout",
                    body!(stream_call, "setTimeout", 2 [a b]),
                ),
                (
                    "priority",
                    "deprecated",
                    body!(stream_call, "priority", 1[a]),
                ),
            ] {
                let length = if name == "priority" { 1 } else { 2 };
                method_as(proto.get(), key(name), called, true, info, length);
            }
            // SAFETY: a well-known symbol.
            let iterator = scope.root_nanbox(unsafe { js_symbol_well_known_async_iterator() });
            let info = body!(stream_call, "@@asyncIterator", 0 []);
            method_as(
                proto.get(),
                iterator.get(),
                "[Symbol.asyncIterator]",
                true,
                info,
                0,
            );
            install_inspect(proto.get(), perry_ffi::js_function_info!(inspect_stream, 2));
        }
        "#ServerHttp2Stream" => {
            let mut members = members();
            getters!(members, stream_property; "pushAllowed");
            methods!(members, stream_call;
                "pushStream" 3 [a b c] 3,
                "respond" 2 [a b] 2,
                "respondWithFD" 3 [a b c] 3,
                "respondWithFile" 3 [a b c] 3,
                "additionalHeaders" 1 [a] 1,
            );
        }
        _ => {}
    }
}

fn stream_call(handle: i64, name: &str, args: &[f64]) -> f64 {
    // SAFETY: the arguments of a call are live.
    unsafe { dispatch::stream_method(handle, name, args) }
}

fn stream_property(handle: i64, name: &str) -> f64 {
    crate::server::http2_stream_props::stream_property(handle, name)
}

fn server_call(handle: i64, name: &str, args: &[f64]) -> f64 {
    // SAFETY: the arguments of a call are live.
    unsafe { server_method(handle, name, args) }
}

fn install_server(members: &mut PayloadPrototype, secure: bool) {
    methods!(members, server_call;
        "setTimeout" 2 [a b] 2,
        "updateSettings" 1 [a] 1,
        "close" 1 [a] 0,
        "listen" 8 [a b c d e f g h] 0,
        "address" 0 [] 0,
        "getConnections" 1 [a] 1,
        "ref" 0 [] 0,
        "unref" 0 [] 0,
    );
    getters!(members, server_property; "listening");
    if secure {
        methods!(members, server_call;
            "closeIdleConnections" 0 [] 0,
            "setSecureContext" 1 [a] 1,
            "addContext" 2 [a b] 2,
            "getTicketKeys" 0 [] 0,
            "setTicketKeys" 1 [a] 1,
            "_getServerData" 0 [] 0,
            "_setServerData" 1 [a] 1,
        );
    }
}

fn install_session(members: &mut PayloadPrototype) {
    getters!(members, dispatch::session_property;
        "encrypted", "alpnProtocol", "originSet", "connecting", "closed", "destroyed", "socket",
        "type", "goawayCode", "goawayLastStreamID", "pendingSettingsAck", "state",
        "localSettings", "remoteSettings",
    );
    methods!(members, dispatch::session_method;
        "setNextStreamID" 1 [a] 1,
        "setLocalWindowSize" 1 [a] 1,
        "ping" 2 [a b] 2,
        "settings" 2 [a b] 2,
        "goaway" 3 [a b c] 0,
        "destroy" 2 [a b] 0,
        "close" 1 [a] 1,
        "_onTimeout" 0 [] 0,
        "ref" 0 [] 0,
        "unref" 0 [] 0,
    );
}

fn install_stream(members: &mut PayloadPrototype) {
    getters!(members, stream_property;
        "bufferSize", "endAfterHeaders", "sentHeaders", "sentTrailers", "sentInfoHeaders",
        "pending", "id", "session", "headersSent", "aborted", "headRequest", "rstCode", "state",
        "closed",
        // Of Duplex.
        "destroyed", "errored", "readable", "readableEnded", "writable", "writableEnded",
        "writableFinished",
    );
    methods!(members, stream_call;
        "_onTimeout" 0 [] 0,
        "sendTrailers" 1 [a] 1,
        "close" 2 [a b] 0,
        "read" 1 [a] 1,
        "pause" 0 [] 0,
        "resume" 0 [] 0,
        "pipe" 2 [a b] 2,
        "setEncoding" 1 [a] 1,
        "iterator" 1 [a] 1,
        "write" 3 [a b c] 3,
        "end" 3 [a b c] 3,
        "cork" 0 [] 0,
        "uncork" 0 [] 0,
        "destroy" 2 [a b] 2,
    );
    macro_rules! listening {
        ($($name:literal => $body:ident / $count:tt / $length:literal),+ $(,)?) => {
            $(members.method(
                $name,
                perry_ffi::js_function_info!($body, $count; with_flags(perry_ffi::FN_BUILTIN)),
                $length,
            );)+
        };
    }
    // `once` and `prependOnceListener` go through these.
    listening!(
        "on" => on / 2 / 2,
        "addListener" => on / 2 / 2,
        "prependListener" => prepend / 2 / 2,
        "removeListener" => remove / 2 / 2,
        "off" => remove / 2 / 2,
        "removeAllListeners" => remove_all / 1 / 1,
    );
}

fn emitter_of(this: JsThis) -> i64 {
    (this.as_f64().to_bits() & PTR_MASK) as i64
}

/// `on` of Node's `Readable` starts the flow, and the last `'readable'`
/// listener that goes gives it back.
fn follow(this: JsThis, event: f64, added: bool) {
    let handle = handle_of(this.as_f64());
    if handle == 0 {
        return;
    }
    let event = raw_event_name(event).filter(|_| event.to_bits() != TAG_UNDEFINED);
    match event.as_deref() {
        Some(event) if added => request::listened(server_stream::reader(handle), event),
        Some("readable") | None if !added => {
            request::readable_removed(server_stream::reader(handle));
        }
        _ => {}
    }
}

unsafe extern "C" fn on(_: *const RawClosureHeader, this: JsThis, event: f64, cb: f64) -> f64 {
    // SAFETY: the runtime's own method, with what the program gave.
    let value = unsafe { js_node_stream_method_on(emitter_of(this), event, cb) };
    follow(this, event, true);
    value
}

unsafe extern "C" fn prepend(_: *const RawClosureHeader, this: JsThis, event: f64, cb: f64) -> f64 {
    // SAFETY: as in `on`.
    let value = unsafe { js_node_stream_method_prepend_listener(emitter_of(this), event, cb) };
    follow(this, event, true);
    value
}

unsafe extern "C" fn remove(_: *const RawClosureHeader, this: JsThis, event: f64, cb: f64) -> f64 {
    // SAFETY: as in `on`.
    let value = unsafe { js_node_stream_method_remove_listener(emitter_of(this), event, cb) };
    follow(this, event, false);
    value
}

unsafe extern "C" fn remove_all(_: *const RawClosureHeader, this: JsThis, event: f64) -> f64 {
    // SAFETY: as in `on`.
    let value = unsafe { js_node_stream_method_remove_all_listeners(emitter_of(this), event) };
    follow(this, event, false);
    value
}

fn install_inspect(proto: f64, info: &'static perry_ffi::JsFunctionInfo) {
    let scope = TransientRootScope::enter();
    let proto = scope.root_nanbox(proto);
    let name = "nodejs.util.inspect.custom";
    // SAFETY: the name is a live string.
    let symbol = scope.root_nanbox(unsafe { js_symbol_for(string_value(name)) });
    method_as(
        proto.get(),
        symbol.get(),
        &format!("[{name}]"),
        false,
        info,
        2,
    );
}

/// Node's `[inspect.custom]` of both: some of the members under one name.
fn inspect(this: f64, depth: f64, class: &str, members: &[(&str, &'static [u8])]) -> f64 {
    if numeric_value(depth).is_some_and(|depth| depth < 0.0) {
        return this;
    }
    let scope = TransientRootScope::enter();
    let this = scope.root_nanbox(this);
    // SAFETY: `this` is rooted, and a getter can only give a live value.
    let read = |member| scope.root_nanbox(unsafe { perry_ffi::runtime_get(this.get(), member) });
    let values: Vec<_> = members
        .iter()
        .map(|(name, member)| (*name, read(member)))
        .collect();
    let object = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    for (name, value) in &values {
        let value = match *name {
            "id" if value.get().to_bits() == TAG_UNDEFINED => string_value("<pending>"),
            _ => value.get(),
        };
        let value = scope.root_nanbox(value);
        define_field(object.get(), name, value.get());
    }
    // SAFETY: two live values.
    let text = unsafe { js_util_inspect(object.get(), UNDEFINED) };
    string_value(&format!(
        "{class} {}",
        raw_event_name(text).unwrap_or_default()
    ))
}

unsafe extern "C" fn inspect_session(
    _: *const RawClosureHeader,
    this: JsThis,
    depth: f64,
    _: f64,
) -> f64 {
    let members: [(&str, &'static [u8]); 6] = [
        ("type", b"type"),
        ("closed", b"closed"),
        ("destroyed", b"destroyed"),
        ("state", b"state"),
        ("localSettings", b"localSettings"),
        ("remoteSettings", b"remoteSettings"),
    ];
    inspect(this.as_f64(), depth, "Http2Session", &members)
}

unsafe extern "C" fn inspect_stream(
    _: *const RawClosureHeader,
    this: JsThis,
    depth: f64,
    _: f64,
) -> f64 {
    let members: [(&str, &'static [u8]); 6] = [
        ("id", b"id"),
        ("closed", b"closed"),
        ("destroyed", b"destroyed"),
        ("state", b"state"),
        ("readableState", b"_readableState"),
        ("writableState", b"_writableState"),
    ];
    inspect(this.as_f64(), depth, "Http2Stream", &members)
}

/// Node's own fields of a server. `timeout` reaches the record.
pub(crate) fn server_fields(server: f64) {
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(server);
    let no = bool_value(false);
    // SAFETY: an empty array.
    let workers = JsValue::from_object_ptr(unsafe { perry_ffi::js_array_alloc(0) });
    let workers = scope.root_nanbox(f64::from_bits(workers.bits()));
    for (name, value) in [
        ("_connections", 0.0),
        ("_handle", null_value()),
        ("_usingWorkers", no),
        ("_workers", workers.get()),
        ("_unref", no),
        ("_listeningId", 1.0),
        ("allowHalfOpen", no),
        ("pauseOnConnect", no),
        ("noDelay", no),
        ("keepAlive", no),
        ("keepAliveInitialDelay", 0.0),
        ("highWaterMark", 65536.0),
    ] {
        define_field(server.get(), name, value);
    }
    limits!(server.get(), true; "timeout");
}
