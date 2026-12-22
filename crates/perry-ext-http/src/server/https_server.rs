//! HTTPS uses the HTTP receiver and parser. Its connection listener negotiates
//! TLS before the secureConnection listener hands the socket to HTTP.
use super::server::{object, object_handle, with_base_server, with_base_server_mut};
use super::tls::{self, DynamicCertResolver, NodeTicketKey};
use perry_ext_net::native_transport as net;
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};
use std::sync::Arc;

unsafe extern "C" {
    /// Node's option checks, shared with `node:tls`. Runs option getters.
    fn js_tls_create_secure_context(options: f64) -> f64;
    fn js_array_is_array(value: f64) -> f64;
    fn js_reflect_get(target: f64, key: f64, receiver: f64) -> f64;
}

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
            args = [str("upgrade"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("clientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        reads(field(arg(0), minVersion), field(arg(0), maxVersion), field(arg(0), secureProtocol), field(arg(0), sigalgs),
            field(arg(0), ecdhCurve), field(arg(0), ciphers), field(arg(0), certificateCompression), field(arg(0), passphrase),
            field(arg(0), cert), field(arg(0), key), field(arg(0), ca), field(arg(0), pfx), field(arg(0), ALPNProtocols),
            field(arg(0), secureContext), field(field(arg(0), secureContext), minVersion), field(field(arg(0), secureContext), maxVersion),
            elems(field(arg(0), certificateCompression)), elems(field(arg(0), cert)), elems(field(arg(0), key)), elems(field(arg(0), ca)),
            field(elems(field(arg(0), key)), pem));
        coerce(field(arg(0), minVersion), ShallowInspect);
        coerce(field(arg(0), maxVersion), ShallowInspect);
        coerce(field(arg(0), sigalgs), ShallowInspect);
        coerce(field(arg(0), ecdhCurve), ShallowInspect);
        coerce(field(arg(0), ciphers), ShallowInspect);
        coerce(field(arg(0), certificateCompression), ShallowInspect);
        coerce(field(arg(0), passphrase), ShallowInspect);
        coerce(field(arg(0), cert), ShallowInspect);
        coerce(field(arg(0), key), ShallowInspect);
        coerce(field(arg(0), ca), ShallowInspect);
        reads(elems(field(arg(0), ALPNProtocols)), field(arg(0), alpnProtocols), elems(field(arg(0), alpnProtocols)),
              field(arg(0), ALPNCallback), field(arg(0), sessionTimeout), field(arg(0), ticketKeys));
        stores(field(arg(0), key) -> field(result, key));
        stores(field(arg(0), cert) -> field(result, cert));
        stores(field(arg(0), ALPNCallback) -> field(result, ALPNCallback));
        stores(fresh(Buffer.prototype) | prim(undefined) -> field(result, ALPNProtocols));
        calls(field(result, emit), this = result, args = [str("secureConnection"), fresh(node:net.Socket.prototype)], throws = host);
        calls(field(result, emit), this = result, args = [str("tlsClientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | fresh(Error.prototype));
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
            args = [str("upgrade"), returned(2), field(returned(2), socket), fresh(Buffer.prototype)], throws = host);
        calls(field(result, emit), this = result,
            args = [str("clientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        reads(field(arg(0), minVersion), field(arg(0), maxVersion), field(arg(0), secureProtocol), field(arg(0), sigalgs),
            field(arg(0), ecdhCurve), field(arg(0), ciphers), field(arg(0), certificateCompression), field(arg(0), passphrase),
            field(arg(0), cert), field(arg(0), key), field(arg(0), ca), field(arg(0), pfx), field(arg(0), ALPNProtocols),
            field(arg(0), secureContext), field(field(arg(0), secureContext), minVersion), field(field(arg(0), secureContext), maxVersion),
            elems(field(arg(0), certificateCompression)), elems(field(arg(0), cert)), elems(field(arg(0), key)), elems(field(arg(0), ca)),
            field(elems(field(arg(0), key)), pem));
        coerce(field(arg(0), minVersion), ShallowInspect);
        coerce(field(arg(0), maxVersion), ShallowInspect);
        coerce(field(arg(0), sigalgs), ShallowInspect);
        coerce(field(arg(0), ecdhCurve), ShallowInspect);
        coerce(field(arg(0), ciphers), ShallowInspect);
        coerce(field(arg(0), certificateCompression), ShallowInspect);
        coerce(field(arg(0), passphrase), ShallowInspect);
        coerce(field(arg(0), cert), ShallowInspect);
        coerce(field(arg(0), key), ShallowInspect);
        coerce(field(arg(0), ca), ShallowInspect);
        reads(elems(field(arg(0), ALPNProtocols)), field(arg(0), alpnProtocols), elems(field(arg(0), alpnProtocols)),
              field(arg(0), ALPNCallback), field(arg(0), sessionTimeout), field(arg(0), ticketKeys));
        stores(field(arg(0), key) -> field(result, key));
        stores(field(arg(0), cert) -> field(result, cert));
        stores(field(arg(0), ALPNCallback) -> field(result, ALPNCallback));
        stores(fresh(Buffer.prototype) | prim(undefined) -> field(result, ALPNProtocols));
        calls(field(result, emit), this = result, args = [str("secureConnection"), fresh(node:net.Socket.prototype)], throws = host);
        calls(field(result, emit), this = result, args = [str("tlsClientError"), fresh(Error.prototype), fresh(node:net.Socket.prototype)], throws = host);
        throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | fresh(Error.prototype));
        returns(born(HTTP_SERVER, proto = "node:https.Server.prototype"))
    }
}
#[unsafe(no_mangle)]
pub extern "C" fn js_node_https_server_new(first: f64, second: f64) -> f64 {
    object::new_server(first, second, true)
}

/// Only native data lives in the payload. JS options and listeners are
/// ordinary, traced properties of the public server.
pub(super) struct ServerTls {
    config: Arc<rustls::ServerConfig>,
    ticket_key: Arc<NodeTicketKey>,
    configured_keys: Option<[u8; 48]>,
    resolver: Arc<DynamicCertResolver>,
    certificate_cn: Option<String>,
}

fn undefined() -> f64 {
    f64::from_bits(JsValue::UNDEFINED.bits())
}

fn boxed(value: f64) -> JsValue {
    JsValue::from_bits(value.to_bits())
}

/// The bytes of a string or of a buffer view. Runs no JavaScript.
fn value_bytes(value: f64) -> Option<Vec<u8>> {
    if let Some(text) = boxed(value).to_owned_string() {
        return Some(text.into_bytes());
    }
    perry_ffi::bytes::no_gc(|scope| {
        perry_ffi::value_byte_slice(boxed(value), scope).map(<[u8]>::to_vec)
    })
}

/// Calls `f` with each element, or returns false for a value that is no array.
/// An element read can run a getter.
fn each_element(value: f64, mut f: impl FnMut(f64)) -> bool {
    if !boxed(unsafe { js_array_is_array(value) }).to_bool() {
        return false;
    }
    let scope = TransientRootScope::enter();
    let list = scope.root_nanbox(value);
    let length = boxed(unsafe { perry_ffi::runtime_get(list.get(), b"length") }).to_number();
    let mut index = 0.0;
    while index < length {
        f(unsafe { js_reflect_get(list.get(), index, list.get()) });
        index += 1.0;
    }
    true
}

/// PEM bytes of a checked `key` or `cert` option: a string, a view, or a list
/// of them. With `allow_key_object` an entry can also be `{ pem }`; the `pem`
/// of a certificate entry is not read. The last entry of a list wins, as a
/// later certificate of one type replaces the earlier one in Node.
fn material(value: f64, allow_key_object: bool) -> Vec<u8> {
    let mut last = Vec::new();
    let is_list = each_element(value, |item| {
        let bytes = value_bytes(item).or_else(|| {
            (allow_key_object && boxed(item).is_pointer())
                .then(|| unsafe { perry_ffi::runtime_get(item, b"pem") })
                .and_then(value_bytes)
        });
        if let Some(bytes) = bytes.filter(|b| !b.is_empty()) {
            last = bytes;
        }
    });
    if is_list {
        last
    } else {
        value_bytes(value).unwrap_or_default()
    }
}

/// `options.sessionTimeout`. Node ignores every falsy value.
fn session_timeout(value: f64) -> Option<u32> {
    let js = boxed(value);
    if js.is_undefined()
        || js.is_null()
        || js.to_owned_string().is_some_and(|text| text.is_empty())
        || (js.is_bool() && !js.to_bool())
        || (js.is_number() && (value == 0.0 || value.is_nan()))
    {
        return None;
    }
    if !js.is_number() {
        perry_ffi::throw_with_code(
            "The \"options.sessionTimeout\" property must be of type number",
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        );
    }
    if value.fract() != 0.0 || !(0.0..=f64::from(i32::MAX)).contains(&value) {
        perry_ffi::throw_with_code(
            "The value of \"options.sessionTimeout\" is out of range",
            "ERR_OUT_OF_RANGE",
            perry_ffi::ErrorKind::RangeError,
        );
    }
    Some(value as u32)
}

/// Protocol names of an `ALPNProtocols` list or of its wire format.
fn alpn_names(value: f64) -> Option<Vec<Vec<u8>>> {
    let mut names = Vec::new();
    if each_element(value, |item| {
        if let Some(name) = boxed(item).to_owned_string() {
            names.push(name.into_bytes());
        }
    }) {
        return Some(names);
    }
    if !boxed(value).is_pointer() {
        return None;
    }
    let wire = value_bytes(value)?;
    let mut rest = &wire[..];
    while let Some((&length, tail)) = rest.split_first() {
        let Some(name) = tail.get(..length as usize) else {
            break;
        };
        names.push(name.to_vec());
        rest = &tail[length as usize..];
    }
    Some(names)
}

pub(super) fn configure(
    options: f64,
    get: impl Fn(&str) -> f64,
    set: impl Fn(&str, f64),
) -> ServerTls {
    let scope = TransientRootScope::enter();
    unsafe { js_tls_create_secure_context(options) };
    let key = scope.root_nanbox(get("key"));
    let cert = scope.root_nanbox(get("cert"));
    let callback = scope.root_nanbox(get("ALPNCallback"));
    let mut protocols = scope.root_nanbox(get("ALPNProtocols"));
    if protocols.get().to_bits() == JsValue::UNDEFINED.bits() {
        protocols = scope.root_nanbox(get("alpnProtocols"));
    }
    let timeout = session_timeout(get("sessionTimeout")).unwrap_or(300);
    let values = alpn_names(protocols.get());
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
            .as_deref()
            .map(encode_alpn)
            .unwrap_or_else(|| b"\x08http/1.1".to_vec());
        set(
            "ALPNProtocols",
            object::value(perry_ffi::alloc_buffer(&wire) as i64),
        );
    }
    let enable_h2 = values
        .as_ref()
        .is_some_and(|items| items.iter().any(|name| name == b"h2"));
    let configured_keys = option_keys(get("ticketKeys"));
    let (selected, certificate_cn) = credentials(key.get(), cert.get());
    let resolver = Arc::new(DynamicCertResolver::new(selected));
    let ticket_key = ticketer(configured_keys, timeout);
    let mut config = server_config(&resolver, &ticket_key, enable_h2);
    if let Some(names) = values.filter(|names| !enable_h2 && !names.is_empty()) {
        Arc::make_mut(&mut config).alpn_protocols = names;
    }
    ServerTls {
        config,
        ticket_key,
        configured_keys,
        resolver,
        certificate_cn,
    }
}

fn server_config(
    resolver: &Arc<DynamicCertResolver>,
    keys: &Arc<NodeTicketKey>,
    enable_h2: bool,
) -> Arc<rustls::ServerConfig> {
    let mut config =
        tls::server_config(resolver.clone(), enable_h2).unwrap_or_else(|e| invalid_certificate(&e));
    tls::install_ticket_key(&mut config, keys.clone());
    config
}

fn invalid_certificate(message: &str) -> ! {
    perry_ffi::throw_with_code(
        message,
        "ERR_SSL_CTX_USE_CERTIFICATE_CHAIN",
        perry_ffi::ErrorKind::Error,
    )
}

fn credentials(key: f64, cert: f64) -> (Option<Arc<rustls::sign::CertifiedKey>>, Option<String>) {
    let scope = TransientRootScope::enter();
    let cert = scope.root_nanbox(cert);
    let key = material(key, true);
    let cert = material(cert.get(), false);
    if !tls::has_pem_material(&key, &cert) {
        return (None, None);
    }
    let chain = tls::parse_cert_chain(&cert);
    let certificate_cn = chain
        .first()
        .and_then(|c| crate::tls_client::certificate_common_name(c.as_ref()));
    let private = tls::parse_private_key(&key).unwrap_or_else(|| {
        perry_ffi::throw_with_code(
            "Invalid private key",
            "ERR_OSSL_UNSUPPORTED",
            perry_ffi::ErrorKind::Error,
        )
    });
    let selected = tls::certified_key(chain, private).unwrap_or_else(|e| invalid_certificate(&e));
    (Some(selected), certificate_cn)
}

fn ticketer(keys: Option<[u8; 48]>, timeout: u32) -> Arc<NodeTicketKey> {
    let provider =
        NodeTicketKey::random(timeout).unwrap_or_else(|_| NodeTicketKey::disabled(timeout));
    if let Some(keys) = keys {
        provider.set_keys(&keys).unwrap_or_else(|e| {
            perry_ffi::throw_with_code(&e, "ERR_TLS_TICKET_KEYS", perry_ffi::ErrorKind::Error)
        });
    }
    provider
}

fn encode_alpn(names: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for bytes in names {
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
    if let Err(message) = net::install_server_tls(socket.get(), config) {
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
    if net::record_get(state.get(), "tlsConnected").to_bits() == JsValue::TRUE.bits() {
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

fn option_keys(value: f64) -> Option<[u8; 48]> {
    (!JsValue::from_bits(value.to_bits()).is_undefined()).then(|| ticket_bytes(value, true))
}

fn ticket_bytes(value: f64, option: bool) -> [u8; 48] {
    let keys = perry_ffi::bytes::no_gc(|scope| {
        perry_ffi::value_byte_slice(JsValue::from_bits(value.to_bits()), scope)
            .map(<[u8; 48]>::try_from)
    });
    match keys {
        None => perry_ffi::throw_with_code(
            "The session ticket keys argument must be a Buffer or TypedArray",
            "ERR_INVALID_ARG_TYPE",
            perry_ffi::ErrorKind::TypeError,
        ),
        Some(Err(_)) if option => perry_ffi::throw_with_code(
            "The ticketKeys property must be exactly 48 bytes",
            "ERR_INVALID_ARG_VALUE",
            perry_ffi::ErrorKind::TypeError,
        ),
        Some(Err(_)) => perry_ffi::throw_with_code(
            perry_tls_session::server::TICKET_LENGTH_ERROR,
            "ERR_INTERNAL_ASSERTION",
            perry_ffi::ErrorKind::Error,
        ),
        Some(Ok(keys)) => keys,
    }
}

fn with_tls<T>(server: f64, f: impl FnOnce(&mut ServerTls, u16) -> T) -> T {
    let Some(state) = object::state(object_handle(server)) else {
        invalid_receiver()
    };
    // Only native state may be accessed in f. No JS calls or heap allocations.
    let state = unsafe { &mut *state };
    let Some(tls) = state.tls.as_deref_mut() else {
        invalid_receiver()
    };
    f(tls, state.bound_port)
}

fn invalid_receiver() -> ! {
    perry_ffi::throw_with_code(
        "Expected a TLS server",
        "ERR_INVALID_THIS",
        perry_ffi::ErrorKind::TypeError,
    )
}

pub(super) fn get_ticket_keys(server: f64) -> f64 {
    let keys = with_tls(server, |tls, _| tls.ticket_key.keys()).unwrap_or_else(|| {
        perry_ffi::throw_with_code(
            "Ticket keys unavailable",
            "ERR_TLS_TICKET_KEYS",
            perry_ffi::ErrorKind::Error,
        )
    });
    object::value(perry_ffi::alloc_buffer(&keys) as i64)
}

pub(super) fn set_ticket_keys(server: f64, value: f64) -> f64 {
    let keys = ticket_bytes(value, false);
    let (ticket_key, port) = with_tls(server, |tls, port| (tls.ticket_key.clone(), port));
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

pub(super) fn set_secure_context(server: f64, options: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(server);
    let options = scope.root_nanbox(options);
    unsafe { js_tls_create_secure_context(options.get()) };
    let get = |name| unsafe { perry_ffi::runtime_get(options.get(), name) };
    let key = scope.root_nanbox(get(b"key"));
    let cert = scope.root_nanbox(get(b"cert"));
    let keys = option_keys(get(b"ticketKeys"));
    let timeout = session_timeout(get(b"sessionTimeout"));
    let (selected, cn) = credentials(key.get(), cert.get());
    unsafe {
        perry_ffi::runtime_set(server.get(), b"key", key.get());
        perry_ffi::runtime_set(server.get(), b"cert", cert.get());
    }
    let (resolver, configured, lifetime, protocols) = with_tls(server.get(), |tls, _| {
        (
            tls.resolver.clone(),
            tls.configured_keys,
            tls.ticket_key.timeout(),
            tls.config.alpn_protocols.clone(),
        )
    });
    let configured_keys = keys.or(configured);
    let provider = ticketer(configured_keys, timeout.unwrap_or(lifetime));
    let h2 = protocols.iter().any(|p| p == b"h2");
    let mut config = server_config(&resolver, &provider, h2);
    Arc::make_mut(&mut config).alpn_protocols = protocols;
    let port = with_tls(server.get(), |tls, port| {
        resolver.set_default(selected);
        tls.config = config;
        tls.ticket_key = provider;
        tls.configured_keys = configured_keys;
        tls.certificate_cn.clone_from(&cn);
        port
    });
    if port != 0 {
        crate::agent::invalidate_tls_sessions_for_server_port(port);
        crate::tls_client::register_internal_https_server(port, cn);
    }
    undefined()
}

pub(super) fn add_context(server: f64, name: f64, context: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let server = scope.root_nanbox(server);
    let context = scope.root_nanbox(context);
    let name = JsValue::from_bits(name.to_bits())
        .to_owned_string()
        .unwrap_or_default();
    unsafe { js_tls_create_secure_context(context.get()) };
    let key = scope.root_nanbox(unsafe { perry_ffi::runtime_get(context.get(), b"key") });
    let cert = unsafe { perry_ffi::runtime_get(context.get(), b"cert") };
    if let (Some(key), _) = credentials(key.get(), cert) {
        with_tls(server.get(), |tls, _| tls.resolver.add(name, key));
    }
    undefined()
}
