//! HTTPS uses the HTTP receiver and parser. Its connection listener negotiates
//! TLS before the secureConnection listener hands the socket to HTTP.
use super::server::{object, object_handle, with_base_server, with_base_server_mut};
use super::tls::NodeTicketKey;
use perry_ext_net::native_transport as net;
use perry_ext_net::{own_options, throw_option_error, ServerOptions, ServerTls};
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};
use std::sync::Arc;

perry_ffi::realm_decl! {
    "node:https.createServer", effects = {
        calls(field(result, on), this = result, args = [str("request"), arg(0)], if_callable = 1);
        calls(field(result, on), this = result, args = [str("request"), arg(1)], if_callable = 1);
        constructs(field(result, symbol(NP_SYMBOL_HTTP_INCOMING_MESSAGE)),
            args = [fresh(node:net.Socket.prototype)], throws = host);
        stores(prim(num) -> field(returned(2), httpVersionMajor));
        stores(prim(num) -> field(returned(2), httpVersionMinor));
        stores(prim(str) -> field(returned(2), httpVersion));
        stores(prim(str) -> field(returned(2), url));
        stores(prim(str) -> field(returned(2), method));
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawHeaders));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_HEADERS_COUNT)));
        constructs(field(result, symbol(NP_SYMBOL_HTTP_SERVER_RESPONSE)), args = [returned(2),
            fresh(Object.prototype, fields = {highWaterMark: prim(num | undefined),
                rejectNonStandardBodyWrites: field(result, rejectNonStandardBodyWrites)})], throws = host);
        calls(field(result, emit), this = result, args = [str("request"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkContinue"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("dropRequest"), returned(2), field(returned(2), socket)], throws = host);
        calls(field(returned(3), writeContinue), this = returned(3), args = [], throws = host);
        calls(field(returned(3), writeHead), this = returned(3), args = [prim(num)], throws = host);
        calls(field(returned(3), end), this = returned(3), args = [], throws = host);
        calls(field(result, emit), this = result,
            args = [str("upgrade"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("connect"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("clientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        reads(field(arg(0), key), field(arg(0), cert), field(arg(0), ca), field(arg(0), crl),
              field(arg(0), requestCert), field(arg(0), rejectUnauthorized), field(arg(0), SNICallback),
              field(arg(0), minVersion), field(arg(0), maxVersion), field(arg(0), ALPNProtocols),
              field(arg(0), alpnProtocols), field(arg(0), ALPNCallback), field(arg(0), sessionTimeout));
        stores(field(arg(0), key) -> field(result, key));
        stores(field(arg(0), cert) -> field(result, cert));
        stores(field(arg(0), ALPNCallback) -> field(result, ALPNCallback));
        stores(fresh(Buffer.prototype) | prim(undefined) -> field(result, ALPNProtocols));
        calls(field(result, emit), this = result, args = [str("secureConnection"), fresh(node:net.Socket.prototype)], throws = host);
        calls(field(result, emit), this = result, args = [str("tlsClientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
        returns(born(HTTP_SERVER, proto = "node:https.Server.prototype"))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_https_create_server(first: f64, second: f64) -> f64 {
    js_node_https_server_new(first, second)
}

perry_ffi::realm_decl! {
    "node:https.Server", effects = {
        calls(field(result, on), this = result, args = [str("request"), arg(0)], if_callable = 1);
        calls(field(result, on), this = result, args = [str("request"), arg(1)], if_callable = 1);
        constructs(field(result, symbol(NP_SYMBOL_HTTP_INCOMING_MESSAGE)),
            args = [fresh(node:net.Socket.prototype)], throws = host);
        stores(prim(num) -> field(returned(2), httpVersionMajor));
        stores(prim(num) -> field(returned(2), httpVersionMinor));
        stores(prim(str) -> field(returned(2), httpVersion));
        stores(prim(str) -> field(returned(2), url));
        stores(prim(str) -> field(returned(2), method));
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawHeaders));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_HEADERS_COUNT)));
        constructs(field(result, symbol(NP_SYMBOL_HTTP_SERVER_RESPONSE)), args = [returned(2),
            fresh(Object.prototype, fields = {highWaterMark: prim(num | undefined),
                rejectNonStandardBodyWrites: field(result, rejectNonStandardBodyWrites)})], throws = host);
        calls(field(result, emit), this = result, args = [str("request"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkContinue"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("dropRequest"), returned(2), field(returned(2), socket)], throws = host);
        calls(field(returned(3), writeContinue), this = returned(3), args = [], throws = host);
        calls(field(returned(3), writeHead), this = returned(3), args = [prim(num)], throws = host);
        calls(field(returned(3), end), this = returned(3), args = [], throws = host);
        calls(field(result, emit), this = result,
            args = [str("upgrade"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("connect"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("clientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        reads(field(arg(0), key), field(arg(0), cert), field(arg(0), ca), field(arg(0), crl),
              field(arg(0), requestCert), field(arg(0), rejectUnauthorized), field(arg(0), SNICallback),
              field(arg(0), minVersion), field(arg(0), maxVersion), field(arg(0), ALPNProtocols),
              field(arg(0), alpnProtocols), field(arg(0), ALPNCallback), field(arg(0), sessionTimeout));
        stores(field(arg(0), key) -> field(result, key));
        stores(field(arg(0), cert) -> field(result, cert));
        stores(field(arg(0), ALPNCallback) -> field(result, ALPNCallback));
        stores(fresh(Buffer.prototype) | prim(undefined) -> field(result, ALPNProtocols));
        calls(field(result, emit), this = result, args = [str("secureConnection"), fresh(node:net.Socket.prototype)], throws = host);
        calls(field(result, emit), this = result, args = [str("tlsClientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
        returns(born(HTTP_SERVER, proto = "node:https.Server.prototype"))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_https_server_new(first: f64, second: f64) -> f64 {
    object::new_server(first, second, true)
}

/// Only native data lives in the payload. JS options and listeners are
/// ordinary, traced properties of the public server.
pub(super) struct HttpsTls {
    config: Arc<ServerTls>,
    ticket_key: Arc<NodeTicketKey>,
    certificate_cn: Option<String>,
}

fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}

fn json(value: f64) -> serde_json::Value {
    perry_ffi::json_stringify(JsValue::from_bits(value.to_bits()))
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub(super) fn configure(options: f64, set: impl Fn(&str, f64)) -> HttpsTls {
    let scope = TransientRootScope::enter();
    // SAFETY: the copy is rooted at once, and lives as long as `get`.
    let options = scope.root_nanbox(unsafe { own_options(options) });
    let get = |name| unsafe { perry_ffi::runtime_get(options.get(), name) };
    let key = scope.root_nanbox(get(b"key"));
    let cert = scope.root_nanbox(get(b"cert"));
    let callback = scope.root_nanbox(get(b"ALPNCallback"));
    let mut protocols = scope.root_nanbox(get(b"ALPNProtocols"));
    if protocols.get().to_bits() == JsValue::UNDEFINED.bits() {
        protocols = scope.root_nanbox(get(b"alpnProtocols"));
    }
    let timeout = json(get(b"sessionTimeout"))
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(300);
    let protocols = json(protocols.get());
    let values = protocols.as_array();
    let has_callback =
        crate::client_outgoing::callback_from_bits(callback.get().to_bits() as i64) != 0;
    if has_callback && values.is_some() {
        perry_ffi::throw_with_code(
            "The ALPNCallback and ALPNProtocols TLS options are mutually exclusive",
            "ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    set("key", key.get());
    set("cert", cert.get());
    set("ALPNCallback", callback.get());
    if has_callback {
        set("ALPNProtocols", undefined());
    } else {
        let wire = values
            .map(|v| encode_alpn(v))
            .unwrap_or_else(|| b"\x08http/1.1".to_vec());
        set(
            "ALPNProtocols",
            object::value(perry_ffi::alloc_buffer(&wire) as i64),
        );
    }
    let enable_h2 = values.is_some_and(|items| items.iter().any(|v| v.as_str() == Some("h2")));
    let ticket_key =
        NodeTicketKey::random(timeout).unwrap_or_else(|_| NodeTicketKey::disabled(timeout));
    let mut alpn = vec![b"http/1.1".to_vec()];
    if enable_h2 {
        alpn.insert(0, b"h2".to_vec());
    }
    // SAFETY: the options are a live value, which the read roots.
    let options = unsafe { ServerOptions::read(options.get()) };
    let config = ServerTls::new(ServerOptions {
        alpn,
        ticketer: Some(ticket_key.clone()),
        ..options
    })
    .unwrap_or_else(|error| throw_option_error(error));
    HttpsTls {
        certificate_cn: perry_ext_net::certificate_common_name(&config.certificate()),
        config,
        ticket_key,
    }
}

fn encode_alpn(values: &[serde_json::Value]) -> Vec<u8> {
    let mut out = Vec::new();
    for value in values {
        let Some(protocol) = value.as_str() else {
            continue;
        };
        let bytes = protocol.as_bytes();
        if bytes.len() <= u8::MAX as usize {
            out.push(bytes.len() as u8);
            out.extend_from_slice(bytes);
        }
    }
    out
}

pub(super) unsafe extern "C" fn handshake(
    _: *const RawClosureHeader,
    this: JsThis,
    socket: f64,
) -> f64 {
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(this.as_f64());
    let socket = scope.root_nanbox(socket);
    let Some(config) = with_base_server(object_handle(server.get()), |s| {
        s.tls.as_ref().map(|tls| tls.config.clone())
    })
    .flatten() else {
        return undefined();
    };
    let state = scope.root_nanbox(net::state(socket.get()));
    net::own_set(state.get(), "httpServer", server.get());
    let on_error = perry_ffi::alloc_closure(perry_ffi::js_function_info!(handshake_error, 1), 0);
    net::once(socket.get(), "error", object::value(on_error as i64));
    let on_secure = perry_ffi::alloc_closure(perry_ffi::js_function_info!(secure, 0), 0);
    net::once(socket.get(), "secure", object::value(on_secure as i64));
    if let Err(message) = net::install_server_tls(socket.get(), &config) {
        net::destroy_error(socket.get(), "ERR_TLS_HANDSHAKE_FAILED", &message);
    }
    undefined()
}

unsafe extern "C" fn secure(_: *const RawClosureHeader, this: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(this.as_f64());
    let server = net::record_get(net::state(socket.get()), "httpServer");
    net::emit(server, "secureConnection", &[socket.get()])
}

unsafe extern "C" fn handshake_error(_: *const RawClosureHeader, this: JsThis, error: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(this.as_f64());
    let error = scope.root_nanbox(error);
    let state = scope.root_nanbox(net::state(socket.get()));
    if !net::handshake_failed(state.get()) {
        return undefined();
    }
    let server = net::record_get(state.get(), "httpServer");
    net::emit(server, "tlsClientError", &[error.get(), socket.get()])
}

pub(super) unsafe extern "C" fn client_error(
    _: *const RawClosureHeader,
    this: JsThis,
    error: f64,
    socket: f64,
) -> f64 {
    // The failed transport is already being destroyed by net.
    net::emit(this.as_f64(), "clientError", &[error, socket])
}

// Maintain the existing client certificate metadata for local HTTPS requests.
// No server, listener or JS value is kept by the client.
pub(super) unsafe extern "C" fn listening(closure: *const RawClosureHeader, this: JsThis) -> f64 {
    if let Some(port) = net::server_port(this.as_f64())
        && let Some(cn) = with_base_server_mut(object_handle(this.as_f64()), |s| {
            s.bound_port = port;
            s.tls.as_ref().and_then(|tls| tls.certificate_cn.clone())
        })
    {
        crate::tls_client::register_internal_https_server(port, cn);
    }
    unsafe { object::listening(closure, this) }
}

pub(super) unsafe extern "C" fn close(
    closure: *const RawClosureHeader,
    this: JsThis,
    callback: f64,
) -> f64 {
    let handle = object_handle(this.as_f64());
    if let Some(port) =
        with_base_server_mut(handle, |s| std::mem::take(&mut s.bound_port)).filter(|&p| p != 0)
    {
        crate::tls_client::unregister_internal_https_server(port);
    }
    unsafe { object::close(closure, this, callback) }
}

pub(super) unsafe fn install_prototype(proto: f64) {
    unsafe {
        perry_ffi::native_payload::prototype_method(
            object_handle(proto) as *mut _,
            "setTicketKeys",
            perry_ffi::fn_info!(#[realm("node:tls.Server.prototype.setTicketKeys", effects = {
                throws(fresh(TypeError.prototype) | fresh(Error.prototype));
                returns(prim(undefined))
            })] reference export crate::server::https_server::set_ticket_keys, 1; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        );
        perry_ffi::native_payload::prototype_method(
            object_handle(proto) as *mut _,
            "setSecureContext",
            perry_ffi::fn_info!(#[realm("node:tls.Server.prototype.setSecureContext")] reference export crate::server::https_server::set_secure_context, 1; with_flags(perry_ffi::FN_BUILTIN)),
            1,
        );
        perry_ffi::native_payload::prototype_method(
            object_handle(proto) as *mut _,
            "addContext",
            perry_ffi::fn_info!(#[realm("node:tls.Server.prototype.addContext")] reference export crate::server::https_server::add_context, 2; with_flags(perry_ffi::FN_BUILTIN)),
            2,
        );
    };
}

fn config_of(server: f64) -> Arc<ServerTls> {
    with_base_server(object_handle(server), |s| {
        s.tls.as_ref().map(|tls| tls.config.clone())
    })
    .flatten()
    .unwrap_or_else(|| {
        perry_ffi::throw_with_code(
            "The receiver is not an HTTPS server",
            "ERR_INVALID_THIS",
            perry_ffi::ErrorKind::TypeError,
        )
    })
}

unsafe extern "C" fn set_secure_context(
    _: *const RawClosureHeader,
    this: JsThis,
    options: f64,
) -> f64 {
    unsafe { config_of(this.as_f64()).set_context_value(options) };
    undefined()
}

unsafe extern "C" fn add_context(
    _: *const RawClosureHeader,
    this: JsThis,
    name: f64,
    options: f64,
) -> f64 {
    unsafe { config_of(this.as_f64()).add_context_value(name, options) };
    undefined()
}

unsafe extern "C" fn set_ticket_keys(_: *const RawClosureHeader, this: JsThis, value: f64) -> f64 {
    let keys = perry_ffi::bytes::no_gc(|scope| {
        perry_ffi::value_byte_slice(JsValue::from_bits(value.to_bits()), scope)
            .map(<[u8; 48]>::try_from)
    });
    let keys = match keys {
        None => perry_ffi::throw_with_code(
            "The session ticket keys argument must be a Buffer or TypedArray",
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        ),
        Some(Err(_)) => perry_ffi::throw_with_code(
            "Session ticket keys must be a 48-byte buffer",
            "ERR_INVALID_ARG_VALUE",
            perry_ffi::ErrorKind::TypeError,
        ),
        Some(Ok(keys)) => keys,
    };
    let (ticket_key, port) = with_base_server(object_handle(this.as_f64()), |s| {
        s.tls
            .as_ref()
            .map(|tls| (tls.ticket_key.clone(), s.bound_port))
    })
    .flatten()
    .unwrap_or_else(|| {
        perry_ffi::throw_with_code(
            "setTicketKeys requires an HTTPS server",
            "ERR_INVALID_THIS",
            perry_ffi::ErrorKind::TypeError,
        )
    });
    if let Err(error) = ticket_key.set_keys(&keys) {
        perry_ffi::throw_with_code(&error, "ERR_TLS_TICKET_KEYS", perry_ffi::ErrorKind::Error);
    }
    // Perry exposes an opaque public session id alongside rustls' real cache.
    // Invalidate only identities for this receiving server so the facade tracks
    // the server-side ticket rotation without discarding unrelated sessions.
    if port != 0 {
        crate::agent::invalidate_tls_sessions_for_server_port(port);
    }
    undefined()
}
