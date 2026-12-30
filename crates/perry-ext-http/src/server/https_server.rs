//! HTTPS uses the HTTP receiver and parser. Its connection listener negotiates
//! TLS before the secureConnection listener hands the socket to HTTP.
use super::http_server::{object, object_handle, with_base_server, with_base_server_mut};
use perry_ext_net::native_transport as net;
use perry_ext_net::{ServerOptions, ServerTls, own_options, throw_option_error};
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
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawTrailers));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_TRAILERS_COUNT)));
        constructs(field(result, symbol(NP_SYMBOL_HTTP_SERVER_RESPONSE)), args = [returned(2),
            fresh(Object.prototype, fields = {highWaterMark: prim(num | undefined),
                rejectNonStandardBodyWrites: field(result, rejectNonStandardBodyWrites)})], throws = host);
        calls(field(result, emit), this = result, args = [str("request"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkContinue"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkExpectation"), returned(2), returned(3)], throws = host);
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
              field(arg(0), alpnProtocols), field(arg(0), ALPNCallback), field(arg(0), sessionTimeout),
              field(arg(0), ticketKeys), field(arg(0), handshakeTimeout), field(arg(0), pskCallback),
              field(arg(0), pfx), field(arg(0), passphrase), field(arg(0), ciphers),
              field(arg(0), honorCipherOrder), field(arg(0), sigalgs), field(arg(0), ecdhCurve),
              field(arg(0), secureOptions), field(arg(0), secureProtocol));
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
        stores(fresh(Array.prototype, elems = [prim(str)]) -> field(returned(2), rawTrailers));
        stores(prim(num) -> field(returned(2), symbol(NP_SYMBOL_K_TRAILERS_COUNT)));
        constructs(field(result, symbol(NP_SYMBOL_HTTP_SERVER_RESPONSE)), args = [returned(2),
            fresh(Object.prototype, fields = {highWaterMark: prim(num | undefined),
                rejectNonStandardBodyWrites: field(result, rejectNonStandardBodyWrites)})], throws = host);
        calls(field(result, emit), this = result, args = [str("request"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkContinue"), returned(2), returned(3)], throws = host);
        calls(field(result, emit), this = result, args = [str("checkExpectation"), returned(2), returned(3)], throws = host);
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
              field(arg(0), alpnProtocols), field(arg(0), ALPNCallback), field(arg(0), sessionTimeout),
              field(arg(0), ticketKeys), field(arg(0), handshakeTimeout), field(arg(0), pskCallback),
              field(arg(0), pfx), field(arg(0), passphrase), field(arg(0), ciphers),
              field(arg(0), honorCipherOrder), field(arg(0), sigalgs), field(arg(0), ecdhCurve),
              field(arg(0), secureOptions), field(arg(0), secureProtocol));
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
    pub(super) config: Arc<ServerTls>,
    certificate_cn: Option<String>,
}

fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}

pub(super) unsafe fn is_truthy(value: f64) -> bool {
    unsafe extern "C" {
        fn js_is_truthy(value: f64) -> i32;
    }
    unsafe { js_is_truthy(value) != 0 }
}

/// The second value is the `SNICallback` and the `ALPNCallback`, not rooted.
pub(super) fn configure(options: f64, set: impl Fn(&str, f64)) -> (HttpsTls, [f64; 2]) {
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
    // SAFETY: it is a live value.
    let given = unsafe { is_truthy(protocols.get()) }
        .then(|| unsafe { perry_ext_net::parse_alpn(protocols.get()) });
    // SAFETY: it is a live value.
    let has_callback = unsafe { perry_ext_net::is_function(callback.get()) };
    if has_callback && given.is_some() {
        perry_ffi::throw_with_code(
            "The ALPNCallback and ALPNProtocols TLS options are mutually exclusive",
            "ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    let alpn = given.unwrap_or_else(|| vec![b"http/1.1".to_vec()]);
    let sni_callback = scope.root_nanbox(get(b"SNICallback"));
    set("key", key.get());
    set("cert", cert.get());
    set("ALPNCallback", callback.get());
    if has_callback {
        set("ALPNProtocols", undefined());
    } else {
        let wire = encode_alpn(&alpn);
        set(
            "ALPNProtocols",
            object::value(perry_ffi::alloc_buffer(&wire) as i64),
        );
    }
    // SAFETY: the options are a live value, which the read roots.
    let options = unsafe { ServerOptions::read(options.get()) };
    let config = ServerTls::new(ServerOptions { alpn, ..options })
        .unwrap_or_else(|error| throw_option_error(error));
    let tls = HttpsTls {
        certificate_cn: perry_ext_net::certificate_common_name(&config.certificate()),
        config,
    };
    (tls, [sni_callback.get(), callback.get()])
}

/// The wire format, which `server.ALPNProtocols` shows.
fn encode_alpn(protocols: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for name in protocols {
        if let Ok(length) = u8::try_from(name.len()) {
            out.push(length);
            out.extend_from_slice(name);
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
    if config.asks() {
        net::set_server_callbacks(socket.get(), object::tls_callbacks(server.get()));
        // A callback can destroy its socket, which tells no `'error'`.
        let on_close =
            perry_ffi::alloc_closure(perry_ffi::js_function_info!(handshake_closed, 1), 0);
        net::once(socket.get(), "close", object::value(on_close as i64));
    }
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

/// `'close'` with an error follows the `'error'` that told it.
unsafe extern "C" fn handshake_closed(
    closure: *const RawClosureHeader,
    this: JsThis,
    had_error: f64,
) -> f64 {
    let is_told = had_error.to_bits() == JsValue::TRUE.bits();
    if is_told || !net::handshake_failed(net::state(this.as_f64())) {
        return undefined();
    }
    let scope = TransientRootScope::enter();
    let socket = scope.root_nanbox(this.as_f64());
    let error = net::hung_up();
    // SAFETY: the values are live, and the listener does not read its closure.
    unsafe { handshake_error(closure, JsThis::from_f64(socket.get()), error) }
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

/// A method of `tls.Server.prototype` called on an `https.Server`.
///
/// # Safety
/// `first` and `second` are live JS values.
pub(super) unsafe fn tls_method(server: f64, method: &str, first: f64, second: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(server);
    let config = config_of(server.get());
    let old = config.ticket_keys();
    unsafe {
        match method {
            "setSecureContext" => config.set_context_value(first),
            "addContext" => config.add_context_value(first, second),
            "getTicketKeys" => return config.ticket_keys_value(),
            _ => config.set_ticket_keys_value(first),
        }
    }
    if config.ticket_keys() != old {
        forget_sessions(server.get());
    }
    undefined()
}

/// Perry exposes an opaque public session id alongside rustls' real cache.
/// Invalidate only identities for this receiving server so the facade tracks
/// the server-side ticket rotation without discarding unrelated sessions.
fn forget_sessions(server: f64) {
    let port = with_base_server(object_handle(server), |s| s.bound_port);
    if let Some(port) = port.filter(|port| *port != 0) {
        crate::agent::invalidate_tls_sessions_for_server_port(port);
    }
}
