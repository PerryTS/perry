//! `node:tls` helper/catalog surface backed by rustls.
//!
//! Client socket transport still lives in `net`; this module covers the
//! module-level helpers, SecureContext shape, TLS server acceptor, and the
//! TLSSocket introspection surface layered over rustls.
//!
//! The server's sockets are turnloop handles (`turnloop_server`), with
//! `perry-tls-session`'s sans-I/O rustls session above them. There is no tokio
//! in this module (turnloop P8 lane L).

use std::collections::HashMap;
use std::io::Cursor;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, Once, OnceLock};

use crate::common::string_from_header;
use perry_runtime::gc::RuntimeHandleScope;
use perry_runtime::{
    js_array_alloc, js_array_is_array, js_array_push, js_closure_call2,
    js_get_string_pointer_unified, js_nanbox_pointer, js_object_alloc, js_object_get_field_by_name,
    js_object_set_field_by_name, js_string_from_bytes, ClosureHeader, JSValue, ObjectHeader,
    StringHeader,
};
use perry_tls_session::server::{DynamicCertResolver, NodeTicketKey};
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

const TAG_UNDEFINED_BITS: u64 = 0x7FFC_0000_0000_0001;
const TLS_DISPATCH_MISSING_BITS: u64 = TAG_UNDEFINED_BITS;

mod client_verifier;
mod dispatch;
mod event_pump;
mod listeners;
pub use listeners::*;
mod liveness;
// Drives the turnloop listener, so it borrows the HTTP client's loop-owner
// lease (the one serializer for tests that must own this agent's loop).
#[cfg(all(test, feature = "turnloop-http-client"))]
mod liveness_tests;
mod module_api;
mod socket_api;
pub(crate) use dispatch::install_client_socket_arm;
pub(crate) use module_api::install_ext_net_connect;
mod turnloop_server;
#[cfg(all(test, feature = "turnloop-http-client"))]
mod turnloop_server_tests;
// Re-export the handle-dispatch and module-level entry points so
// `crate::tls::…` (and the `pub use tls::*` glob in `lib.rs`) keep resolving
// them exactly as before the split.
pub use dispatch::{dispatch_tls_handle, dispatch_tls_property, should_dispatch_tls_handle};
pub use event_pump::{
    is_tls_server_handle, is_tls_socket_handle, js_tls_has_active_handles, js_tls_process_pending,
    record_tls_client_handle,
};
pub use module_api::{
    js_tls_check_server_identity, js_tls_convert_alpn_protocols, js_tls_create_secure_context,
    js_tls_get_ca_certificates, js_tls_get_ciphers, js_tls_native_dispatch,
    js_tls_root_certificates, js_tls_secure_context_constructor,
    js_tls_set_default_ca_certificates,
};
pub use socket_api::{
    js_tls_socket_export_keying_material, js_tls_socket_get_certificate, js_tls_socket_get_cipher,
    js_tls_socket_get_ephemeral_key_info, js_tls_socket_get_finished,
    js_tls_socket_get_peer_certificate, js_tls_socket_get_peer_finished,
    js_tls_socket_get_peer_x509_certificate, js_tls_socket_get_protocol, js_tls_socket_get_session,
    js_tls_socket_get_shared_sigalgs, js_tls_socket_get_x509_certificate,
    js_tls_socket_is_session_reused, js_tls_socket_set_key_cert,
    js_tls_socket_set_max_send_fragment,
};

static NEXT_TLS_HANDLE_ID: OnceLock<Mutex<i64>> = OnceLock::new();
static TLS_SERVERS: OnceLock<Mutex<HashMap<i64, TlsServerState>>> = OnceLock::new();
static TLS_SOCKETS: OnceLock<Mutex<HashMap<i64, TlsSocketState>>> = OnceLock::new();
static TLS_PENDING_EVENTS: OnceLock<Mutex<Vec<PendingTlsEvent>>> = OnceLock::new();
static RUSTLS_PROVIDER_INSTALLED: Once = Once::new();

thread_local! {
    // The mutable-root scanner registry is thread-local, so this latch must be too.
    static TLS_GC_REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `requestCert` and `rejectUnauthorized`. They belong to the server: a later
/// secure context replaces the trusted certificates, not this choice.
#[derive(Clone, Copy, Default)]
struct ClientAuth {
    request: bool,
    reject: bool,
}

struct TlsServerState {
    /// A turnloop listener is open for this server (`turnloop_server`), so
    /// `close()` has one to close.
    listener_open: bool,
    bound_port: u16,
    bound_host: String,
    listening: bool,
    active_connections: usize,
    closing: bool,
    close_event_queued: bool,
    config: Option<Arc<rustls::ServerConfig>>,
    ticket_key: Arc<NodeTicketKey>,
    configured_keys: Option<[u8; 48]>,
    client_auth: ClientAuth,
    allow_half_open: bool,
    pause_on_connect: bool,
    certificate: Vec<u8>,
    cert_resolver: Option<Arc<DynamicCertResolver>>,
    sni_callback: i64,
    alpn_callback: i64,
    alpn_protocols: Vec<Vec<u8>>,
    sni_errors: HashMap<String, String>,
}

struct TlsSocketState {
    /// The socket is an established server-side connection on a live turnloop
    /// handle (`turnloop_server`): `write` / `end` / `destroy` reach it. It
    /// replaced a tokio task's command channel, and keeps that channel's
    /// liveness meaning: set once the handshake completes, cleared only when
    /// the record is removed at `'close'`.
    live_transport: bool,
    #[allow(dead_code)] // captured socket local address for future localAddress exposure
    local_addr: Option<SocketAddr>,
    #[allow(dead_code)] // captured socket peer address for future remoteAddress exposure
    peer_addr: Option<SocketAddr>,
    authorized: bool,
    server_side: bool,
    max_send_fragment: usize,
    allow_half_open: bool,
    locally_constructed: bool,
    authorization_error: Option<String>,
    protocol: Option<String>,
    alpn_protocol: Option<String>,
    servername: Option<String>,
    peer_certificate: Vec<u8>,
    own_certificate: Vec<u8>,
    server_handle: Option<i64>,
}

enum PendingTlsEvent {
    ServerListening(i64),
    ServerSecureConnection(i64, i64),
    ServerClose(i64),
    ServerError(i64, String),
    ServerTlsClientError(i64, i64, String, Option<String>),
    SocketData(i64, Vec<u8>),
    SocketEnd(i64),
    SocketClose(i64),
    SocketError(i64, String),
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED_BITS)
}

fn nanbox_str(s: &str) -> f64 {
    {
        let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
        f64::from_bits(JSValue::string_ptr(ptr).bits())
    }
}

unsafe fn value_to_string(value: f64) -> Option<String> {
    let ptr = js_get_string_pointer_unified(value);
    if ptr != 0 {
        return string_from_header(ptr as *const StringHeader);
    }
    let coerced = perry_runtime::builtins::js_string_coerce(value);
    string_from_header(coerced as *const StringHeader)
}

fn f64_from_raw_bits(raw_bits: i64) -> f64 {
    f64::from_bits(raw_bits as u64)
}

fn js_is_undefined_or_null(value: f64) -> bool {
    let jsv = JSValue::from_bits(value.to_bits());
    jsv.is_undefined() || jsv.is_null()
}

fn pointer_addr(value: f64) -> Option<usize> {
    let jsv = JSValue::from_bits(value.to_bits());
    if jsv.is_pointer() {
        Some((value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as usize)
    } else {
        None
    }
}

fn is_array_value(value: f64) -> bool {
    JSValue::from_bits(js_array_is_array(value).to_bits()).as_bool()
}

fn array_addr(value: f64) -> *const perry_runtime::ArrayHeader {
    pointer_addr(value).unwrap_or(0) as *const perry_runtime::ArrayHeader
}

unsafe fn object_field(value: f64, name: &str) -> f64 {
    if pointer_addr(value).is_none() {
        return undefined();
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
    collection_point(Point::FieldKey);
    // The key allocation can move the object, so its address is taken here.
    let object = pointer_addr(value.get_nanbox_f64()).unwrap_or(0) as *const ObjectHeader;
    key.with_const_ptr(|key| f64::from_bits(js_object_get_field_by_name(object, key).bits()))
}

unsafe fn object_field_string(value: f64, name: &str) -> Option<String> {
    let field = object_field(value, name);
    if js_is_undefined_or_null(field) {
        None
    } else {
        value_to_string(field)
    }
}

unsafe fn set_field(obj: *mut ObjectHeader, key: &str, value: f64) {
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let key = scope.root_string_ptr(js_string_from_bytes(key.as_ptr(), key.len() as u32));
    obj.with_mut_ptr(|obj| {
        key.with_const_ptr(|key| js_object_set_field_by_name(obj, key, value.get_nanbox_f64()))
    });
}

unsafe fn set_str_field(obj: *mut ObjectHeader, key: &str, value: &str) {
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = nanbox_str(value);
    obj.with_mut_ptr(|obj| set_field(obj, key, value));
}

fn type_name(value: f64) -> &'static str {
    let jsv = JSValue::from_bits(value.to_bits());
    if jsv.is_undefined() {
        "undefined"
    } else if jsv.is_null() {
        "object"
    } else if jsv.is_bool() {
        "boolean"
    } else if jsv.is_any_string() {
        "string"
    } else if jsv.is_number() {
        "number"
    } else if jsv.is_pointer() {
        "object"
    } else {
        "object"
    }
}

fn throw_type_error(message: &str, code: &'static str) -> ! {
    perry_runtime::fs::validate::throw_type_error_with_code(message, code)
}

fn throw_plain_type_error(message: &str) -> ! {
    let msg = perry_runtime::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::type_error(msg))
}

fn is_closure_value(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_pointer() && perry_runtime::closure::is_closure_ptr(js.as_pointer::<u8>() as usize)
}

fn throw_error(message: &str, code: &'static str) -> ! {
    {
        let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
        perry_runtime::node_submodules::register_error_code_pub(msg, code);
        perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(msg))
    }
}

unsafe fn string_array(items: &[String]) -> *mut perry_runtime::ArrayHeader {
    let scope = RuntimeHandleScope::new();
    let arr = scope.root_nanbox_f64(js_nanbox_pointer(js_array_alloc(items.len() as u32) as i64));
    for item in items {
        let s = JSValue::string_ptr(js_string_from_bytes(item.as_ptr(), item.len() as u32));
        let grown = js_array_push(array_addr(arr.get_nanbox_f64()) as *mut _, s);
        arr.set_nanbox_f64(js_nanbox_pointer(grown as i64));
    }
    array_addr(arr.get_nanbox_f64()) as *mut _
}

/// Allocation boundaries the rooting tests collect at.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Point {
    FieldKey,
    ConfigCert,
    CreateServer,
    SniHostname,
}

#[cfg(test)]
use rooting_tests::collection_point;
#[cfg(not(test))]
#[inline(always)]
fn collection_point(_: Point) {}

fn servers() -> &'static Mutex<HashMap<i64, TlsServerState>> {
    TLS_SERVERS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn sockets() -> &'static Mutex<HashMap<i64, TlsSocketState>> {
    TLS_SOCKETS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pending_events() -> &'static Mutex<Vec<PendingTlsEvent>> {
    TLS_PENDING_EVENTS.get_or_init(|| Mutex::new(Vec::new()))
}

fn next_tls_handle_id() -> i64 {
    let lock = NEXT_TLS_HANDLE_ID.get_or_init(|| Mutex::new(0x70000));
    let mut guard = lock.lock().unwrap();
    let id = *guard;
    *guard += 1;
    id
}

fn nanbox_handle(handle: i64) -> f64 {
    perry_runtime::value::js_nanbox_handle(handle)
}

fn raw_handle_value(handle: i64) -> f64 {
    f64::from_bits(handle as u64)
}

fn ensure_crypto_provider_installed() {
    RUSTLS_PROVIDER_INSTALLED.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn ensure_tls_gc_scanner_registered() {
    ensure_tls_thread_exit_hook_registered();
    TLS_GC_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        perry_runtime::gc::gc_register_mutable_root_scanner_named("stdlib:tls", scan_tls_roots_mut);
        registered.set(true);
    });
}

/// #11471: `TLS_SERVERS` and `TLS_LISTENERS` are
/// process-global but hold raw closure addresses from the thread that created
/// the server or called `.on()`/`.once()`. Registered before the first insert
/// into any of them (`register_listener`, `js_tls_create_server` via
/// `ensure_tls_gc_scanner_registered`).
fn ensure_tls_thread_exit_hook_registered() {
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        perry_runtime::arena::thread_exit::register_thread_exit_range_hook(
            release_tls_tables_in_freed_ranges,
        )
    });
}

/// Thread-exit hook (#11471): an exiting thread's arena is about to be freed,
/// so drop every listener closure address inside it, and every
/// server record whose SNICallback / ALPNCallback lives there. Such a server
/// was created by that thread (its turnloop listener was on that thread's
/// loop), so the whole record goes, releasing its keep-alive count exactly as
/// the `'close'` path does. Runs in a TLS destructor: process-global locks
/// only, taken one at a time, poison tolerated.
fn release_tls_tables_in_freed_ranges(freed: &perry_runtime::arena::thread_exit::FreedRanges) {
    release_listeners(freed);
    if let Some(all) = TLS_SERVERS.get() {
        let mut all = all
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        all.retain(|_, server| {
            let dead =
                freed.holds_i64(server.sni_callback) || freed.holds_i64(server.alpn_callback);
            if dead {
                liveness::step(liveness::server_keeps_alive(server), false);
            }
            !dead
        });
    }
}

#[cfg(test)]
pub(crate) mod thread_exit_probe {
    //! #11471 test probes: populate / observe the TLS tables through the same
    //! insert paths the public surface uses.
    use super::*;

    /// Insert a server record carrying `sni_callback` (as `js_tls_create_server`
    /// does after reading `options.SNICallback`) and register `listener` on it
    /// as a `once` listener. Returns the server id.
    pub(crate) fn insert_server_for_test(sni_callback: i64, listener: i64) -> i64 {
        ensure_tls_gc_scanner_registered();
        let id = next_tls_handle_id();
        servers().lock().unwrap().insert(
            id,
            TlsServerState {
                listener_open: false,
                bound_port: 0,
                bound_host: String::new(),
                listening: false,
                active_connections: 0,
                closing: false,
                close_event_queued: false,
                config: None,
                ticket_key: NodeTicketKey::disabled(300),
                configured_keys: None,
                client_auth: ClientAuth::default(),
                allow_half_open: false,
                pause_on_connect: false,
                certificate: Vec::new(),
                cert_resolver: None,
                sni_callback,
                alpn_callback: 0,
                alpn_protocols: Vec::new(),
                sni_errors: HashMap::new(),
            },
        );
        register_listener(id, "secureConnection".into(), listener, true, false);
        id
    }

    pub(crate) fn server_present(id: i64) -> bool {
        servers().lock().unwrap().contains_key(&id)
    }

    pub(crate) fn listener_present(id: i64, cb: i64) -> bool {
        has_listener(id, cb, false)
    }

    pub(crate) fn once_flag_present(id: i64, cb: i64) -> bool {
        has_listener(id, cb, true)
    }
}

fn scan_tls_roots_mut(visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>) {
    scan_listeners(visitor);
    if let Ok(mut all) = servers().lock() {
        for server in all.values_mut() {
            if server.sni_callback != 0 {
                visitor.visit_i64_slot(&mut server.sni_callback);
            }
            if server.alpn_callback != 0 {
                visitor.visit_i64_slot(&mut server.alpn_callback);
            }
        }
    }
}

fn push_tls_event(event: PendingTlsEvent) {
    pending_events().lock().unwrap().push(event);
    perry_runtime::event_pump::js_notify_main_thread();
}

fn tls_server_connection_started(server_id: i64) -> bool {
    let mut all = servers().lock().unwrap();
    let Some(server) = all.get_mut(&server_id) else {
        return false;
    };
    if server.closing || server.close_event_queued {
        return false;
    }
    liveness::update_server(server, |server| server.active_connections += 1);
    true
}

fn tls_server_connection_finished(server_id: i64) {
    let emit_close = {
        let mut all = servers().lock().unwrap();
        let Some(server) = all.get_mut(&server_id) else {
            return;
        };
        liveness::update_server(server, |server| {
            server.active_connections = server.active_connections.saturating_sub(1);
        });
        let emit = server.closing && server.active_connections == 0 && !server.close_event_queued;
        if emit {
            server.close_event_queued = true;
        }
        emit
    };
    if emit_close {
        push_tls_event(PendingTlsEvent::ServerClose(server_id));
    }
}

fn tls_server_begin_close(server_id: i64) {
    let emit_close = {
        let mut all = servers().lock().unwrap();
        let Some(server) = all.get_mut(&server_id) else {
            return;
        };
        liveness::update_server(server, |server| {
            server.listening = false;
            server.closing = true;
        });
        let emit = server.active_connections == 0 && !server.close_event_queued;
        if emit {
            server.close_event_queued = true;
        }
        emit
    };
    if emit_close {
        push_tls_event(PendingTlsEvent::ServerClose(server_id));
    }
}

fn json_escape(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

unsafe fn string_header_from_string(s: &str) -> *mut StringHeader {
    js_string_from_bytes(s.as_ptr(), s.len() as u32)
}

unsafe fn json_value_from_str(json: &str) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let source = scope.root_string_ptr(string_header_from_string(json));
    f64::from_bits(perry_runtime::json::js_json_parse_or_null(source.get_raw_const_ptr()).bits())
}

unsafe fn buffer_from_bytes(bytes: &[u8]) -> f64 {
    let result = perry_runtime::buffer::bytes::from_slice(
        perry_runtime::buffer::bytes::Brand::Buffer,
        bytes,
    );
    #[cfg(test)]
    crate::buffer_b1_test_support::sabotage_output("tls", result);
    result
}

unsafe fn jsvalue_to_bytes(value: f64) -> Option<Vec<u8>> {
    let v = JSValue::from_bits(value.to_bits());
    if v.is_undefined() || v.is_null() {
        return None;
    }
    if v.is_any_string() {
        return value_to_string(value).map(|s| s.into_bytes());
    }
    if v.is_pointer() {
        return perry_runtime::buffer::bytes::no_gc(|scope| {
            perry_runtime::buffer::bytes::bytes(value, scope)
                .ok()
                .map(<[u8]>::to_vec)
        });
    }
    None
}

unsafe fn alpn_protocols_from_value(value: f64) -> Result<Option<Vec<Vec<u8>>>, &'static str> {
    if js_is_undefined_or_null(value) {
        return Ok(None);
    }
    if is_array_value(value) {
        let scope = RuntimeHandleScope::new();
        let list = scope.root_nanbox_f64(value);
        let len = perry_runtime::js_array_length(array_addr(list.get_nanbox_f64()));
        let mut protocols = Vec::with_capacity(len as usize);
        for index in 0..len {
            // Reading or copying an item can collect.
            let arr = array_addr(list.get_nanbox_f64());
            let item = perry_runtime::array::js_array_get_f64(arr, index);
            if !JSValue::from_bits(item.to_bits()).is_any_string() {
                return Err("type");
            }
            let bytes = value_to_string(item).unwrap_or_default().into_bytes();
            if bytes.len() > u8::MAX as usize {
                return Err("range");
            }
            protocols.push(bytes);
        }
        return Ok(Some(protocols));
    }
    let Some(encoded) = jsvalue_to_bytes(value) else {
        return Err("plain-type");
    };
    let mut protocols = Vec::new();
    let mut offset = 0usize;
    while offset < encoded.len() {
        let len = encoded[offset] as usize;
        offset += 1;
        if len == 0 || offset + len > encoded.len() {
            return Err("plain-type");
        }
        protocols.push(encoded[offset..offset + len].to_vec());
        offset += len;
    }
    Ok(Some(protocols))
}

fn validate_alpn_protocols(value: f64) -> Option<Vec<Vec<u8>>> {
    match unsafe { alpn_protocols_from_value(value) } {
        Ok(protocols) => protocols,
        Err("range") => perry_runtime::fs::validate::throw_range_error_named(
            "ALPN protocol names must not exceed 255 bytes",
            "ERR_OUT_OF_RANGE",
        ),
        Err("type") => throw_type_error(
            "The \"ALPNProtocols\" option must contain only strings",
            "ERR_INVALID_ARG_TYPE",
        ),
        Err(_) => throw_plain_type_error(
            "The \"ALPNProtocols\" option must be an Array or ArrayBufferView",
        ),
    }
}

unsafe fn validate_server_options(options: f64) -> (f64, bool, bool, Option<Vec<Vec<u8>>>) {
    if js_is_undefined_or_null(options) {
        return (options, false, false, None);
    }
    if is_closure_value(options) {
        return (undefined(), false, false, None);
    }
    if pointer_addr(options).is_none() || is_array_value(options) {
        throw_type_error(
            &format!(
                "The \"options\" argument must be of type object. Received {}",
                type_name(options)
            ),
            "ERR_INVALID_ARG_TYPE",
        );
    }

    let scope = RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(options);
    let option = |name| object_field(handle.get_nanbox_f64(), name);
    let _ = perry_runtime::tls::js_tls_create_secure_context(options);
    for field in ["handshakeTimeout", "sessionTimeout"] {
        let value = option(field);
        let js = JSValue::from_bits(value.to_bits());
        if !js.is_undefined() && !js.is_number() {
            throw_type_error(
                &format!("The \"options.{field}\" property must be of type number"),
                "ERR_INVALID_ARG_TYPE",
            );
        }
    }
    let sni_callback = option("SNICallback");
    if !js_is_undefined_or_null(sni_callback) && !is_closure_value(sni_callback) {
        throw_type_error(
            "The \"options.SNICallback\" property must be of type function",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let alpn_callback = scope.root_nanbox_f64(option("ALPNCallback"));
    let alpn_value = option("ALPNProtocols");
    let alpn_callback = alpn_callback.get_nanbox_f64();
    if !js_is_undefined_or_null(alpn_callback) {
        if !is_closure_value(alpn_callback) {
            throw_type_error(
                "The \"options.ALPNCallback\" property must be of type function",
                "ERR_INVALID_ARG_TYPE",
            );
        }
        if !js_is_undefined_or_null(alpn_value) {
            throw_type_error(
                "ALPNCallback and ALPNProtocols are mutually exclusive",
                "ERR_TLS_ALPN_CALLBACK_WITH_PROTOCOLS",
            );
        }
    }
    let protocols = validate_alpn_protocols(alpn_value);

    let allow_half_open = perry_runtime::value::js_is_truthy(option("allowHalfOpen")) != 0;
    let pause_on_connect = perry_runtime::value::js_is_truthy(option("pauseOnConnect")) != 0;
    (
        handle.get_nanbox_f64(),
        allow_half_open,
        pause_on_connect,
        protocols,
    )
}

unsafe fn configured_ticket_keys(options: f64) -> Option<[u8; 48]> {
    let ticket_keys = object_field(options, "ticketKeys");
    if JSValue::from_bits(ticket_keys.to_bits()).is_undefined() {
        return None;
    }
    if JSValue::from_bits(ticket_keys.to_bits()).is_any_string() {
        throw_type_error(
            "The \"options.ticketKeys\" property must be an ArrayBufferView",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let Some(bytes) = jsvalue_to_bytes(ticket_keys) else {
        throw_type_error(
            "The \"options.ticketKeys\" property must be an ArrayBufferView",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    Some(bytes.try_into().unwrap_or_else(|_| {
        throw_type_error(
            "The \"options.ticketKeys\" property must be exactly 48 bytes",
            "ERR_INVALID_ARG_VALUE",
        );
    }))
}

fn make_ticketer(keys: Option<[u8; 48]>, timeout: u32) -> Arc<NodeTicketKey> {
    let provider =
        NodeTicketKey::random(timeout).unwrap_or_else(|_| NodeTicketKey::disabled(timeout));
    if let Some(keys) = keys {
        provider
            .set_keys(&keys)
            .unwrap_or_else(|e| throw_error(&e, "ERR_TLS_TICKET_KEYS"));
    }
    provider
}

unsafe fn pem_bytes_from_option(options: f64, field: &str) -> Vec<u8> {
    if js_is_undefined_or_null(options) {
        return Vec::new();
    }
    let value = object_field(options, field);
    jsvalue_to_bytes(value).unwrap_or_default()
}

unsafe fn array_materials(value: f64) -> Vec<Vec<u8>> {
    let scope = RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(value);
    let len = perry_runtime::js_array_length(array_addr(list.get_nanbox_f64()));
    // Reading or copying an item can collect.
    (0..len)
        .filter_map(|index| {
            let array = array_addr(list.get_nanbox_f64());
            jsvalue_to_bytes(perry_runtime::array::js_array_get_f64(array, index))
        })
        .collect()
}

unsafe fn pem_materials_from_option(options: f64, field: &str) -> Vec<Vec<u8>> {
    if js_is_undefined_or_null(options) {
        return Vec::new();
    }
    let value = object_field(options, field);
    if is_array_value(value) {
        return array_materials(value);
    }
    jsvalue_to_bytes(value)
        .map(|value| vec![value])
        .unwrap_or_default()
}

fn parse_cert_chain(pem: &[u8]) -> Vec<CertificateDer<'static>> {
    let mut cursor = Cursor::new(pem);
    rustls_pemfile::certs(&mut cursor)
        .filter_map(|cert| cert.ok())
        .collect()
}

fn parse_private_key(pem: &[u8]) -> Option<PrivateKeyDer<'static>> {
    let mut cursor = Cursor::new(pem);
    if let Some(Ok(key)) = rustls_pemfile::pkcs8_private_keys(&mut cursor).next() {
        return Some(PrivateKeyDer::Pkcs8(key));
    }
    let mut cursor = Cursor::new(pem);
    if let Some(Ok(key)) = rustls_pemfile::rsa_private_keys(&mut cursor).next() {
        return Some(PrivateKeyDer::Pkcs1(key));
    }
    let mut cursor = Cursor::new(pem);
    if let Some(Ok(key)) = rustls_pemfile::ec_private_keys(&mut cursor).next() {
        return Some(PrivateKeyDer::Sec1(key));
    }
    None
}

unsafe fn build_server_config_from_options(
    options: f64,
    client_auth: ClientAuth,
) -> Result<(Arc<rustls::ServerConfig>, Arc<DynamicCertResolver>), String> {
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let cert_pem = pem_bytes_from_option(options.get_nanbox_f64(), "cert");
    collection_point(Point::ConfigCert);
    let key_pem = pem_bytes_from_option(options.get_nanbox_f64(), "key");
    let certs = parse_cert_chain(&cert_pem);
    let Some(key) = parse_private_key(&key_pem) else {
        return Err("tls.createServer: no recognized PEM private key".to_string());
    };
    if certs.is_empty() {
        return Err("tls.createServer: empty certificate chain".to_string());
    }
    ensure_crypto_provider_installed();
    // #4906: bypass `with_single_cert`'s webpki leaf parse, which rejects
    // the X.509 v1 certs in Node's test fixtures (`UnsupportedCertVersion`).
    // Node serves whatever cert/key the user supplies; load the signing
    // key directly and install a fixed-cert resolver. (Mirrors
    // `perry-ext-http::tls::build_server_config`.)
    // The minimal auto-optimized `tls` graph uses rustls's default AWS-LC
    // provider (installed by `ensure_crypto_provider_installed`) and does not
    // enable the optional `ring` module. Load the key through that same
    // provider so a TLS-only program can build without unrelated features
    // pulling `ring` in by feature unification.
    let signing_key = rustls::crypto::ring::default_provider()
        .key_provider
        .load_private_key(key)
        .map_err(|e| format!("rustls: build server config: {e}"))?;
    let certified_key = Arc::new(rustls::sign::CertifiedKey::new(certs, signing_key));

    let resolver = Arc::new(DynamicCertResolver::new(Some(certified_key)));

    let version_mask = perry_runtime::tls::js_tls_effective_version_mask(options.get_nanbox_f64());
    let mut versions = Vec::new();
    if version_mask & 0b10 != 0 {
        versions.push(&rustls::version::TLS13);
    }
    if version_mask & 0b01 != 0 {
        versions.push(&rustls::version::TLS12);
    }
    let builder = rustls::ServerConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_protocol_versions(&versions)
    .map_err(|error| format!("tls protocol versions: {error}"))?;
    let builder = if client_auth.request {
        let mut roots = rustls::RootCertStore::empty();
        let mut configured = Vec::new();
        let mut materials = pem_materials_from_option(options.get_nanbox_f64(), "ca");
        if materials.is_empty() && perry_runtime::tls::js_tls_default_ca_is_configured() != 0 {
            let configured = perry_runtime::tls::js_tls_get_ca_certificates(undefined());
            if is_array_value(configured) {
                materials = array_materials(configured);
            }
        }
        for material in materials {
            let mut cursor = Cursor::new(material);
            for cert in rustls_pemfile::certs(&mut cursor).flatten() {
                configured.push(cert.as_ref().to_vec());
                let _ = roots.add(cert);
            }
        }
        let verifier = rustls::server::WebPkiClientVerifier::builder(Arc::new(roots));
        let verifier = if client_auth.reject {
            verifier
        } else {
            verifier.allow_unauthenticated()
        };
        let verifier = verifier
            .build()
            .map_err(|error| format!("tls client verifier: {error}"))?;
        builder.with_client_cert_verifier(Arc::new(client_verifier::NodeConfiguredClientVerifier {
            inner: verifier,
            configured,
        }))
    } else {
        builder.with_no_client_auth()
    };
    let mut config = builder.with_cert_resolver(resolver.clone());
    config.alpn_protocols = Vec::new();
    Ok((Arc::new(config), resolver))
}

fn build_empty_server_config() -> Arc<rustls::ServerConfig> {
    ensure_crypto_provider_installed();
    Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_cert_resolver(Arc::new(DynamicCertResolver::new(None))),
    )
}

unsafe fn failed_server_socket(server_handle: i64, servername: Option<String>) -> i64 {
    let socket_id = next_tls_handle_id();
    sockets().lock().unwrap().insert(
        socket_id,
        TlsSocketState {
            live_transport: false,
            local_addr: None,
            peer_addr: None,
            authorized: false,
            server_side: true,
            max_send_fragment: 16 * 1024,
            allow_half_open: false,
            locally_constructed: false,
            authorization_error: None,
            protocol: None,
            alpn_protocol: None,
            servername,
            peer_certificate: Vec::new(),
            own_certificate: servers()
                .lock()
                .unwrap()
                .get(&server_handle)
                .map(|server| server.certificate.clone())
                .unwrap_or_default(),
            server_handle: Some(server_handle),
        },
    );
    socket_id
}

extern "C" fn tls_sni_completion(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    error: f64,
    context: f64,
) -> f64 {
    unsafe {
        let scope = RuntimeHandleScope::new();
        let error = scope.root_nanbox_f64(error);
        let context = scope.root_nanbox_f64(context);
        let server_handle = perry_runtime::closure::js_closure_get_capture_ptr(closure, 0) as i64;
        let hostname = value_to_string(perry_runtime::closure::js_closure_get_capture_f64(
            closure, 1,
        ))
        .unwrap_or_default();
        collection_point(Point::SniHostname);
        if !js_is_undefined_or_null(error.get_nanbox_f64()) {
            let message = pointer_addr(error.get_nanbox_f64())
                .map(|_| object_field(error.get_nanbox_f64(), "message"))
                .and_then(|value| value_to_string(value))
                .or_else(|| value_to_string(error.get_nanbox_f64()))
                .unwrap_or_else(|| "TLS SNI callback failed".to_string());
            if let Some(server) = servers().lock().unwrap().get_mut(&server_handle) {
                server.sni_errors.insert(hostname, message);
            }
            return undefined();
        }
        let context = context.get_nanbox_f64();
        if js_is_undefined_or_null(context) {
            return undefined();
        }
        if let Ok((_config, resolver)) =
            build_server_config_from_options(context, ClientAuth::default())
        {
            let selected = resolver.selected(None).expect("configured certificate");
            if let Some(server_resolver) = servers()
                .lock()
                .unwrap()
                .get(&server_handle)
                .and_then(|server| server.cert_resolver.clone())
            {
                server_resolver.add(hostname, selected);
            }
        }
        undefined()
    }
}

/// Run main-thread TLS selection callbacks before the async client task starts.
/// Returns 0 on success, 1 for an invalid ALPN callback result, 2 for static
/// ALPN mismatch, and 3 for an SNI callback error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_client_preflight(
    port: f64,
    servername_ptr: *const u8,
    servername_len: usize,
    options: f64,
) -> i32 {
    let servername = if servername_ptr.is_null() {
        String::new()
    } else {
        String::from_utf8_lossy(std::slice::from_raw_parts(servername_ptr, servername_len))
            .into_owned()
    };
    let server_handle = servers()
        .lock()
        .unwrap()
        .iter()
        .find(|(_, server)| server.listening && (port == 0.0 || server.bound_port == port as u16))
        .map(|(handle, _)| *handle);
    let Some(server_handle) = server_handle else {
        return 0;
    };
    let (sni_callback, alpn_callback, server_protocols) = servers()
        .lock()
        .unwrap()
        .get(&server_handle)
        .map(|server| {
            (
                server.sni_callback,
                server.alpn_callback,
                server.alpn_protocols.clone(),
            )
        })
        .unwrap_or_default();
    // The callbacks and everything below allocate.
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let sni_callback = scope.root_raw_const_ptr(sni_callback as *const ClosureHeader);
    let alpn_callback = scope.root_raw_const_ptr(alpn_callback as *const ClosureHeader);
    let is_set = |callback: &perry_runtime::gc::RuntimeHandle<'_>| {
        callback.with_const_ptr(|callback: *const ClosureHeader| !callback.is_null())
    };

    if is_set(&sni_callback) && !servername.is_empty() {
        let name = scope.root_nanbox_f64(nanbox_str(&servername));
        let completion = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(tls_sni_completion, 2; with_declared(2)),
            2,
        );
        let name = name.get_nanbox_f64();
        perry_runtime::closure::closure_set_capture_word(completion, 0, server_handle);
        perry_runtime::closure::js_closure_set_capture_f64(completion, 1, name);
        sni_callback.with_const_ptr(|callback| {
            js_closure_call2(
                callback,
                perry_runtime::closure::plain_call_receiver(),
                name,
                js_nanbox_pointer(completion as i64),
            )
        });
        let error = servers()
            .lock()
            .unwrap()
            .get_mut(&server_handle)
            .and_then(|server| server.sni_errors.remove(&servername));
        if let Some(message) = error {
            let socket_id = failed_server_socket(server_handle, Some(servername));
            push_tls_event(PendingTlsEvent::ServerTlsClientError(
                server_handle,
                socket_id,
                message,
                None,
            ));
            return 3;
        }
    }

    let client_protocols =
        validate_alpn_protocols(object_field(options.get_nanbox_f64(), "ALPNProtocols"))
            .unwrap_or_default();
    if is_set(&alpn_callback) {
        let socket_id = failed_server_socket(server_handle, Some(servername.clone()));
        let protocols: Vec<String> = client_protocols
            .iter()
            .map(|protocol| String::from_utf8_lossy(protocol).into_owned())
            .collect();
        let protocols = scope.root_nanbox_f64(js_nanbox_pointer(string_array(&protocols) as i64));
        // The rebind below can allocate a replacement closure, so the argument
        // stays rooted across it.
        let argument = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
        argument.with_mut_ptr(|p| set_field(p, "protocols", protocols.get_nanbox_f64()));
        let callback_socket = nanbox_handle(socket_id);
        // Node invokes an object-literal ALPNCallback with the pending
        // TLSSocket as `this`, not the closure's original options-object
        // receiver.
        let rebound_callback = perry_runtime::closure::js_closure_unbox_callee_checked_rebind(
            alpn_callback.with_const_ptr(|p: *const ClosureHeader| nanbox_handle(p as i64)),
            callback_socket,
        );
        let selected = perry_runtime::closure::js_closure_call1(
            rebound_callback as *const ClosureHeader,
            perry_runtime::closure::JsThis::from_f64(callback_socket),
            argument.with_mut_ptr(|p: *mut ObjectHeader| js_nanbox_pointer(p as i64)),
        );
        let selected = value_to_string(selected).map(String::into_bytes);
        if let Some(socket) = sockets().lock().unwrap().remove(&socket_id) {
            liveness::step(liveness::socket_keeps_alive(&socket), false);
        }
        clear_listeners(socket_id);
        if selected
            .as_ref()
            .is_none_or(|selected| !client_protocols.contains(selected))
        {
            let socket_id = failed_server_socket(server_handle, Some(servername));
            push_tls_event(PendingTlsEvent::ServerTlsClientError(
                server_handle,
                socket_id,
                "ALPN callback returned a protocol that was not offered".to_string(),
                Some("ERR_TLS_ALPN_CALLBACK_INVALID_RESULT".to_string()),
            ));
            return 1;
        }
    } else if !server_protocols.is_empty()
        && !client_protocols.is_empty()
        && !server_protocols
            .iter()
            .any(|protocol| client_protocols.contains(protocol))
    {
        let socket_id = failed_server_socket(server_handle, Some(servername));
        push_tls_event(PendingTlsEvent::ServerTlsClientError(
            server_handle,
            socket_id,
            "no application protocol".to_string(),
            Some("ERR_SSL_NO_APPLICATION_PROTOCOL".to_string()),
        ));
        return 2;
    }
    socket_api::record_original_servername(server_handle, servername);
    0
}

unsafe fn build_error_object(message: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(js_object_alloc(perry_runtime::error::CLASS_ID_ERROR, 0));
    obj.with_mut_ptr(|obj| set_str_field(obj, "name", "Error"));
    obj.with_mut_ptr(|obj| set_str_field(obj, "message", message));
    obj.with_mut_ptr(|obj: *mut ObjectHeader| js_nanbox_pointer(obj as i64))
}

unsafe fn build_error_object_with_code(message: &str, code: Option<&str>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(build_error_object(message));
    if let (Some(code), Some(address)) = (code, pointer_addr(error.get_nanbox_f64())) {
        set_str_field(address as *mut ObjectHeader, "code", code);
    }
    error.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_create_server(options_bits: i64, listener_bits: i64) -> i64 {
    crate::common::async_bridge::ensure_pump_registered();
    ensure_tls_gc_scanner_registered();
    let scope = RuntimeHandleScope::new();
    let original_options = scope.root_nanbox_f64(f64_from_raw_bits(options_bits));
    let mut listener = scope.root_nanbox_f64(f64_from_raw_bits(listener_bits));
    let _ = socket_api::shared_signature_algorithms();
    if is_closure_value(original_options.get_nanbox_f64()) {
        listener = scope.root_nanbox_f64(original_options.get_nanbox_f64());
    }
    let (options, allow_half_open, pause_on_connect, protocols) =
        validate_server_options(original_options.get_nanbox_f64());
    let options = scope.root_nanbox_f64(options);
    let option = |name| object_field(options.get_nanbox_f64(), name);
    let sni_callback = scope.root_nanbox_f64(option("SNICallback"));
    let alpn_callback = scope.root_nanbox_f64(option("ALPNCallback"));
    let client_auth = ClientAuth {
        request: perry_runtime::value::js_is_truthy(option("requestCert")) != 0,
        reject: perry_runtime::value::js_is_truthy(option("rejectUnauthorized")) != 0,
    };
    collection_point(Point::CreateServer);
    let configured_protocols = protocols.clone().unwrap_or_default();
    let configured_keys = configured_ticket_keys(options.get_nanbox_f64());
    let timeout = option("sessionTimeout");
    let ticket_key = make_ticketer(
        configured_keys,
        if timeout.is_finite() {
            timeout as u32
        } else {
            300
        },
    );
    let (mut config, resolver) =
        build_server_config_from_options(options.get_nanbox_f64(), client_auth).unwrap_or_else(
            |_| {
                (
                    build_empty_server_config(),
                    Arc::new(DynamicCertResolver::new(None)),
                )
            },
        );
    // Nothing below allocates on the JS heap, so the addresses stay valid.
    let closure_addr = |value: f64| pointer_addr(value).unwrap_or(0) as i64;
    let sni_callback = closure_addr(sni_callback.get_nanbox_f64());
    let alpn_callback = closure_addr(alpn_callback.get_nanbox_f64());
    let cfg = Arc::make_mut(&mut config);
    cfg.cert_resolver = resolver.clone();
    cfg.ticketer = ticket_key.clone();
    if let Some(protocols) = protocols {
        cfg.alpn_protocols = protocols;
    } else if alpn_callback != 0 {
        cfg.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec(), b"acme-tls/1".to_vec()];
    }
    let id = next_tls_handle_id();
    servers().lock().unwrap().insert(
        id,
        TlsServerState {
            listener_open: false,
            bound_port: 0,
            bound_host: String::new(),
            listening: false,
            active_connections: 0,
            closing: false,
            close_event_queued: false,
            config: Some(config),
            ticket_key,
            configured_keys,
            client_auth,
            allow_half_open,
            pause_on_connect,
            certificate: resolver.certificate(None),
            cert_resolver: Some(resolver),
            sni_callback,
            alpn_callback,
            alpn_protocols: configured_protocols,
            sni_errors: HashMap::new(),
        },
    );
    let listener = listener.get_nanbox_f64();
    if is_closure_value(listener) {
        let listener = closure_addr(listener);
        register_listener(id, "secureConnection".into(), listener, false, false);
    }
    id
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_tlssocket_constructor(socket_bits: i64, options_bits: i64) -> i64 {
    let socket = f64_from_raw_bits(socket_bits);
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(f64_from_raw_bits(options_bits));
    // Only its kind is read below, never its address.
    if !js_is_undefined_or_null(options.get_nanbox_f64()) {
        let _ = validate_alpn_protocols(object_field(options.get_nanbox_f64(), "ALPNProtocols"));
    }
    let options = options.get_nanbox_f64();
    let standalone = js_is_undefined_or_null(socket);
    let requested_half_open = !js_is_undefined_or_null(options)
        && perry_runtime::value::js_is_truthy(object_field(options, "allowHalfOpen")) != 0;
    let handle = next_tls_handle_id();
    sockets().lock().unwrap().insert(
        handle,
        TlsSocketState {
            live_transport: false,
            local_addr: None,
            peer_addr: None,
            authorized: false,
            server_side: false,
            max_send_fragment: 16 * 1024,
            allow_half_open: standalone && requested_half_open,
            locally_constructed: true,
            authorization_error: None,
            protocol: Some("TLSv1.3".to_string()),
            alpn_protocol: None,
            servername: None,
            peer_certificate: Vec::new(),
            own_certificate: Vec::new(),
            server_handle: None,
        },
    );
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_listen(
    handle: i64,
    port: f64,
    host_or_callback_bits: i64,
    callback_bits: i64,
) -> i64 {
    crate::common::async_bridge::ensure_pump_registered();
    ensure_tls_gc_scanner_registered();
    let port = port as u16;
    let host_or_callback = f64_from_raw_bits(host_or_callback_bits);
    let callback = f64_from_raw_bits(callback_bits);
    let host = if JSValue::from_bits(host_or_callback.to_bits()).is_any_string() {
        value_to_string(host_or_callback).unwrap_or_else(|| "0.0.0.0".to_string())
    } else {
        "0.0.0.0".to_string()
    };
    let callback_bits = if pointer_addr(callback).is_some() {
        callback_bits
    } else if pointer_addr(host_or_callback).is_some()
        && !JSValue::from_bits(host_or_callback.to_bits()).is_any_string()
    {
        host_or_callback_bits
    } else {
        TAG_UNDEFINED_BITS as i64
    };
    let config = {
        let mut all = servers().lock().unwrap();
        let Some(server) = all.get_mut(&handle) else {
            return handle;
        };
        let config = server
            .config
            .clone()
            .unwrap_or_else(build_empty_server_config);
        server.bound_port = port;
        server.bound_host = host.clone();
        liveness::update_server(server, |server| {
            server.listening = true;
            server.active_connections = 0;
            server.closing = false;
            server.close_event_queued = false;
        });
        let cb = pointer_addr(f64_from_raw_bits(callback_bits)).unwrap_or(0) as i64;
        if cb != 0 {
            register_listener(handle, "listening".into(), cb, true, false);
        }
        (config, server.cert_resolver.clone(), server.allow_half_open)
    };
    let (config, cert_resolver, allow_half_open) = config;
    turnloop_server::listen(
        handle,
        host,
        port,
        turnloop_server::Acceptor {
            config,
            cert_resolver,
            allow_half_open,
        },
    );
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_close(handle: i64, callback_bits: i64) -> i64 {
    let cb = pointer_addr(f64_from_raw_bits(callback_bits)).unwrap_or(0) as i64;
    if cb != 0 {
        register_listener(handle, "close".into(), cb, true, false);
    }
    let listener_open = servers()
        .lock()
        .unwrap()
        .get_mut(&handle)
        .is_some_and(|server| std::mem::take(&mut server.listener_open));
    tls_server_begin_close(handle);
    if listener_open {
        turnloop_server::close_listener(handle);
    }
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_address(handle: i64) -> *mut StringHeader {
    let json = match servers().lock().unwrap().get(&handle) {
        Some(server) if server.listening => {
            let family = if server.bound_host.contains(':') {
                "IPv6"
            } else {
                "IPv4"
            };
            format!(
                "{{\"port\":{},\"address\":\"{}\",\"family\":\"{}\"}}",
                server.bound_port,
                json_escape(&server.bound_host),
                family
            )
        }
        _ => "null".to_string(),
    };
    string_header_from_string(&json)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_set_secure_context(handle: i64, options_bits: i64) {
    let options = f64_from_raw_bits(options_bits);
    let js = JSValue::from_bits(options.to_bits());
    if js.is_null()
        || js.is_undefined()
        || pointer_addr(options).is_none()
        || is_array_value(options)
    {
        throw_type_error(
            "The \"options\" argument must be of type object",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let client_auth = servers()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|server| server.client_auth)
        .unwrap_or_default();
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let _ = perry_runtime::tls::js_tls_create_secure_context(options.get_nanbox_f64());
    let keys = configured_ticket_keys(options.get_nanbox_f64());
    let timeout = object_field(options.get_nanbox_f64(), "sessionTimeout");
    let built = build_server_config_from_options(options.get_nanbox_f64(), client_auth);
    let (mut config, selected) = match built {
        Ok((config, resolver)) => (config, resolver.selected(None)),
        Err(_)
            if pem_bytes_from_option(options.get_nanbox_f64(), "key").is_empty()
                && pem_bytes_from_option(options.get_nanbox_f64(), "cert").is_empty() =>
        {
            (build_empty_server_config(), None)
        }
        Err(message) => throw_error(&message, "ERR_OSSL_UNSUPPORTED"),
    };
    let current = servers()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|server| (server.configured_keys, server.ticket_key.timeout()));
    let Some((configured, lifetime)) = current else {
        return;
    };
    let configured_keys = keys.or(configured);
    let timeout = if timeout.is_finite() {
        timeout as u32
    } else {
        lifetime
    };
    // This can throw, and the thrown error allocates. A collection scans
    // `servers()`, so the lock must not be held here.
    let ticket_key = make_ticketer(configured_keys, timeout);
    let mut all = servers().lock().unwrap();
    let Some(server) = all.get_mut(&handle) else {
        return;
    };
    let Some(resolver) = server.cert_resolver.clone() else {
        return;
    };
    let cfg = Arc::make_mut(&mut config);
    if let Some(previous) = &server.config {
        cfg.alpn_protocols.clone_from(&previous.alpn_protocols);
    }
    server.configured_keys = configured_keys;
    server.ticket_key = ticket_key;
    cfg.ticketer = server.ticket_key.clone();
    resolver.set_default(selected);
    server.certificate = resolver.certificate(None);
    cfg.cert_resolver = resolver;
    server.config = Some(config.clone());
    if server.listening {
        drop(all);
        turnloop_server::replace_config(handle, config);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_add_context(
    handle: i64,
    hostname: f64,
    context: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let handle_context = scope.root_nanbox_f64(context);
    if !JSValue::from_bits(hostname.to_bits()).is_any_string() {
        throw_plain_type_error("The \"hostname\" argument must be of type string");
    }
    let Some(hostname) = value_to_string(hostname) else {
        throw_type_error(
            "The \"hostname\" argument must be of type string",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    if hostname.is_empty() {
        throw_type_error(
            "The \"hostname\" argument must not be empty",
            "ERR_TLS_REQUIRED_SERVER_NAME",
        );
    }
    let context = handle_context.get_nanbox_f64();
    if !perry_runtime::tls::is_secure_context_instance(context)
        && (pointer_addr(context).is_none() || is_array_value(context))
    {
        throw_type_error(
            "The \"context\" argument must be a SecureContext or options object",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let _ = perry_runtime::tls::js_tls_create_secure_context(context);
    let context = handle_context.get_nanbox_f64();
    let Ok((_config, resolver)) = build_server_config_from_options(context, ClientAuth::default())
    else {
        throw_type_error("Invalid TLS context", "ERR_INVALID_ARG_VALUE");
    };
    let selected = resolver.selected(None).expect("configured certificate");
    if let Some(server) = servers().lock().unwrap().get_mut(&handle) {
        if let Some(server_resolver) = &server.cert_resolver {
            server_resolver.add(hostname, selected);
        }
    }
    undefined()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_get_ticket_keys(handle: i64) -> f64 {
    let keys = servers()
        .lock()
        .unwrap()
        .get(&handle)
        .and_then(|server| server.ticket_key.keys())
        .unwrap_or([0; 48]);
    buffer_from_bytes(&keys)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_server_set_ticket_keys(handle: i64, value_bits: i64) {
    let value = f64_from_raw_bits(value_bits);
    if JSValue::from_bits(value.to_bits()).is_any_string() {
        throw_type_error(
            "The \"keys\" argument must be an ArrayBufferView",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let Some(bytes) = jsvalue_to_bytes(value) else {
        throw_type_error(
            "The \"keys\" argument must be an ArrayBufferView",
            "ERR_INVALID_ARG_TYPE",
        );
    };
    let Ok(keys) = <[u8; 48]>::try_from(bytes) else {
        throw_error(
            perry_tls_session::server::TICKET_LENGTH_ERROR,
            "ERR_INTERNAL_ASSERTION",
        );
    };
    let provider = servers()
        .lock()
        .unwrap()
        .get(&handle)
        .map(|s| s.ticket_key.clone());
    if let Some(provider) = provider {
        provider
            .set_keys(&keys)
            .unwrap_or_else(|e| throw_error(&e, "ERR_TLS_TICKET_KEYS"));
    }
}

// TLS methods are called only by symbols emitted into generated object files.
// Keep every public FFI entry point in the auto-optimized stdlib archive so
// whole-program LTO cannot discard them before the generated object is linked.
struct KeepTlsFfi<const N: usize>(
    [*const (); N], // link-time keepalive anchor; field never read
);
// SAFETY: the pointers are retained for linking only and are never read or
// dereferenced, so sharing the static anchor between threads is sound.
unsafe impl<const N: usize> Sync for KeepTlsFfi<N> {}
#[used(compiler)]
static KEEP_TLS_FFI: KeepTlsFfi<23> = KeepTlsFfi([
    js_tls_create_server as *const (),
    js_tls_tlssocket_constructor as *const (),
    js_tls_server_listen as *const (),
    js_tls_server_close as *const (),
    js_tls_server_address as *const (),
    js_tls_server_on as *const (),
    js_tls_server_once as *const (),
    js_tls_server_remove_listener as *const (),
    js_tls_server_remove_all_listeners as *const (),
    js_tls_server_listener_count as *const (),
    js_tls_server_event_names as *const (),
    js_tls_server_set_secure_context as *const (),
    js_tls_server_get_ticket_keys as *const (),
    js_tls_server_set_ticket_keys as *const (),
    js_tls_socket_get_protocol as *const (),
    js_tls_socket_get_cipher as *const (),
    js_tls_socket_get_peer_certificate as *const (),
    js_tls_socket_get_certificate as *const (),
    js_tls_socket_get_session as *const (),
    js_tls_socket_is_session_reused as *const (),
    js_tls_socket_export_keying_material as *const (),
    js_tls_socket_set_max_send_fragment as *const (),
    js_tls_process_pending as *const (),
]);

#[cfg(test)]
mod b1_output_tests;
#[cfg(test)]
mod rooting_tests;
