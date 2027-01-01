//! `node:http` / `node:https` / `node:http2` exports reached as VALUES
//! (#2533, #4904, #10428).
//!
//! The method-call form on an import binding (`http.createServer(...)`) lowers
//! through codegen's static native table. A captured / aliased export — a
//! CommonJS `require('http').createServer(cb)`, `const { request } =
//! require('http')`, ws' `const request = isSecure ? https.request :
//! http.request`, fastify's `http.createServer(options.http, handler)` — instead
//! reaches perry-runtime's http dispatch bucket as a bound-method closure, and
//! the runtime calls back through `js_set_native_http_dispatch`.
//!
//! The dispatcher lives with the implementations it routes to and is
//! registered by `js_ext_http_nm_install`, the install symbol codegen emits
//! wherever it materializes an http/https/http2 namespace or bound export, in
//! every compile mode that routes the module to this crate
//! (`perry_codegen::NativeRouting`).

use perry_ffi::{ArrayHeader, JsValue, TransientRootScope};

use super::types::js_value_is_closure;

const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;

type HttpDispatchFn =
    unsafe extern "C" fn(*const u8, usize, *const u8, usize, *const f64, usize) -> f64;

unsafe extern "C" {
    fn js_set_native_http_dispatch(f: HttpDispatchFn);
    fn js_nm_install_http();
    fn js_json_parse(text: *const perry_ffi::StringHeader) -> u64;
}

/// Install the runtime's http dispatch bucket together with this crate's
/// export dispatcher, so the first value-form call already has a provider.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_nm_install() {
    unsafe {
        js_set_native_http_dispatch(js_ext_http_native_dispatch);
        js_nm_install_http();
    }
}

/// The caller's argument buffer. Slots are re-read at each use rather than
/// borrowed as a slice: the factories below can collect, and a moving
/// collection rewrites rooted slots in place.
#[derive(Clone, Copy)]
struct Args {
    ptr: *const f64,
    len: usize,
}

impl Args {
    unsafe fn get(self, n: usize) -> f64 {
        unsafe {
            if n < self.len {
                *self.ptr.add(n)
            } else {
                f64::from_bits(TAG_UNDEFINED)
            }
        }
    }
}

fn handle_value(handle: i64) -> f64 {
    if handle == 0 {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
    }
}

/// `get` / `request` keep the COMPLETE argument list and go through the same
/// overload normalizer as a statically-known call (#4975): picking only the
/// first non-closure argument lost `(url, options, callback)` and treated
/// WHATWG URL objects as plain option bags.
unsafe fn client_overload(module: &str, method: &str, args: Args) -> i64 {
    unsafe {
        let roots = TransientRootScope::enter();
        let rooted_args = (0..args.len)
            .map(|n| roots.root_nanbox(args.get(n)))
            .collect::<Vec<_>>();
        let array = roots.root_addr(perry_ffi::js_array_alloc(args.len as u32) as i64);
        for arg in rooted_args {
            let _ = perry_ffi::js_array_push(
                array.get() as *mut ArrayHeader,
                JsValue::from_bits(arg.get().to_bits()),
            );
        }
        let array = array.get();
        match (module, method) {
            ("http", "get") => crate::js_http_get_overload(array),
            ("http", "request" | "ClientRequest") => crate::js_http_request_overload(array),
            ("https", "get") => crate::js_https_get_overload(array),
            _ => crate::js_https_request_overload(array),
        }
    }
}

/// HTTP/2 factories pass the handler pointer separately from options.
unsafe fn create_http2_server(secure: bool, args: Args) -> f64 {
    unsafe {
        let mut handler_ptr: i64 = 0;
        let mut options = f64::from_bits(TAG_UNDEFINED);
        for n in 0..args.len.min(2) {
            let arg = args.get(n);
            if js_value_is_closure(arg.to_bits() as i64) != 0 {
                handler_ptr = (arg.to_bits() & POINTER_MASK) as i64;
            } else if JsValue::from_bits(arg.to_bits()).is_pointer() {
                options = arg;
            }
        }
        let handler = handle_value(handler_ptr);
        match secure {
            true => super::js_node_http2_create_secure_server(options, handler_ptr),
            false => super::js_node_http2_create_server(options, handler),
        }
    }
}

/// What `new` of a bound http constructor runs (perry-runtime's class
/// registry http arm reaches it through the dispatcher below): each arm
/// calls the constructor's body, whose declared effects are those of `new`.
unsafe fn http_native_construct(method: &str, args: Args) -> i64 {
    unsafe {
        match method.as_bytes() {
            b"OutgoingMessage" => super::js_node_http_outgoing_message_new(),
            b"IncomingMessage" => super::js_node_http_incoming_message_standalone_new(args.get(0)),
            b"ServerResponse" => super::js_node_http_server_response_standalone_new(args.get(0)),
            _ => 0,
        }
    }
}

/// Runtime callback for the http/https/http2 (and `bun.serve`) value forms.
/// Each arm calls the entry point the static native-table row for that export
/// uses; construction (`new http.Agent(opts)`, `new http.IncomingMessage(s)`)
/// reaches the same arms through perry-runtime's class-registry http arm.
///
/// # Safety
/// The name pointers must describe UTF-8 bytes; `args_ptr` must point to
/// `args_len` NaN-boxed values (or be null when `args_len` is 0).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_native_dispatch(
    module_ptr: *const u8,
    module_len: usize,
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe {
        let name = |ptr: *const u8, len: usize| {
            if ptr.is_null() {
                ""
            } else {
                std::str::from_utf8(std::slice::from_raw_parts(ptr, len)).unwrap_or("")
            }
        };
        let module = name(module_ptr, module_len);
        let method = name(method_ptr, method_len);
        // Private cold protocol: select the body once while the runtime builds
        // the sealed prototype. Calls themselves enter that body directly.
        if module == "#http-prototype-method-info" {
            return super::response_methods::info(method);
        }

        let args = Args {
            ptr: args_ptr,
            len: if args_ptr.is_null() { 0 } else { args_len },
        };
        let arg = |n: usize| args.get(n);
        let handle = match (module, method) {
            ("bun", "serve") => super::bun_server::js_bun_serve(arg(0)),
            ("http", "createServer") => {
                return super::js_node_http_create_server_with_options(arg(0), arg(1));
            }
            ("http", "Server") => return super::js_node_http_server_new(arg(0), arg(1)),
            ("https", "createServer") => return super::js_node_https_create_server(arg(0), arg(1)),
            ("https", "Server") => return super::js_node_https_server_new(arg(0), arg(1)),
            ("#tls-server", _) => {
                return super::https_server::tls_method(arg(0), method, arg(1), arg(2));
            }
            ("http" | "https", "#Server.prototype") => {
                super::http_server::object::install_prototype(arg(0), module == "https");
                return arg(0);
            }
            ("http", "#Agent.prototype") => {
                crate::agent::install_http_prototype(arg(0));
                return arg(0);
            }
            ("https", "#Agent.prototype") => {
                crate::agent::install_prototype(arg(0));
                return arg(0);
            }
            ("http" | "https", "#Agent.listen") => {
                crate::agent::connect::listen(arg(0));
                return arg(0);
            }
            ("http" | "https", "#Server.call") => {
                return super::http_server::object::call_server(
                    arg(0),
                    arg(1),
                    arg(2),
                    module == "https",
                );
            }
            ("http", "OutgoingMessage" | "IncomingMessage" | "ServerResponse") => {
                http_native_construct(method, args)
            }
            // `ServerResponse.call(this, req)` / `super(req)` (perry-runtime's
            // native_this_alias): `this` becomes the response.
            ("http", "#ServerResponse.call") => {
                super::response::server_response_construct_this(arg(0), arg(1))
            }
            // `OutgoingMessage.call(this)` / `super()`: node's constructor on
            // `this`, which carries no native state.
            ("http", "#OutgoingMessage.call") => {
                super::response::outgoing_message_construct_this(arg(0))
            }
            // `IncomingMessage.call(this, socket)` / `super(socket)`: the
            // message state, then node's constructor on `this`.
            ("http", "#IncomingMessage.call") => {
                let receiver = super::request_payload::construct_this(arg(0), arg(1));
                (receiver.to_bits() & POINTER_MASK) as i64
            }
            ("http" | "https", "get" | "request") | ("http", "ClientRequest") => {
                client_overload(module, method, args)
            }
            ("http", "Agent") => crate::js_http_agent_new(arg(0)),
            ("https", "Agent") => crate::js_https_agent_new(arg(0)),
            ("http" | "https", "#Agent.new") => {
                crate::agent::js_agent_new_for_instance(arg(0), module == "https")
            }
            ("http2", "connect") => {
                // The listener may take the place of the options.
                let listener = match js_value_is_closure(arg(2).to_bits() as i64) {
                    0 => 0,
                    _ => (arg(2).to_bits() & POINTER_MASK) as i64,
                };
                return super::http2_server::js_node_http2_connect(arg(0), arg(1), listener);
            }
            ("http2", "getDefaultSettings") => {
                return super::http2_settings::js_node_http2_get_default_settings();
            }
            ("http2", "getPackedSettings") => {
                let bits = arg(0).to_bits() as i64;
                super::http2_settings::js_node_http2_get_packed_settings(bits) as i64
            }
            ("http2", "getUnpackedSettings") => {
                let bits = arg(0).to_bits() as i64;
                let options = arg(1).to_bits() as i64;
                let text =
                    super::http2_settings::js_node_http2_get_unpacked_settings(bits, options);
                return f64::from_bits(js_json_parse(text));
            }
            ("http2", "#prototype") => {
                let name = JsValue::from_bits(arg(1).to_bits())
                    .to_owned_string()
                    .unwrap_or_default();
                super::http2_server::prototypes::install(arg(0), &name);
                return arg(0);
            }
            ("http2", "createServer" | "#Http2Server") => {
                return create_http2_server(false, args);
            }
            ("http2", "createSecureServer" | "#Http2SecureServer") => {
                return create_http2_server(true, args);
            }
            _ => 0,
        };
        handle_value(handle)
    }
}
