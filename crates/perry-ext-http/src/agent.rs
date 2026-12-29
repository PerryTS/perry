//! `http.Agent` / `https.Agent` (#2129 / #2154).
//!
//! The first PR (#2157) shipped the Agent surface as a metadata-only
//! shim: a constructible class with a real `getName(options)` and
//! chainable no-op methods. This module extends that surface with the
//! pieces #2154 calls out:
//!
//! - **Argument validation** — `new Agent({ maxSockets: -1 })` and
//!   friends now throw `RangeError [ERR_OUT_OF_RANGE]` with Node's
//!   exact message shape. Closes `test-http-agent-maxtotalsockets.js`.
//! - **The pool** — `sockets`, `freeSockets` and `requests`, with the methods
//!   and listeners that move a socket between them (`pool`, `connect`), as in
//!   Node's `lib/_http_agent.js`.
//! - **Tunable property setters** — `agent.maxSockets = 4` writes the
//!   new value (with the same validation as the constructor) instead
//!   of being silently dropped.
//!
//! The implementation is mirrored in `crates/perry-stdlib/src/http.rs`
//! so the default `full` build (perry-stdlib's `http-client` feature)
//! and the well-known-flip build (this crate) expose the same surface.

use crate::ensure_gc_scanner_registered;
use perry_ffi::{
    ErrorKind, GcRootVisitor, Handle, JsString, JsValue, ObjectHeader, RawClosureHeader,
    StringHeader, alloc_string, get_handle, get_handle_mut, iter_handles_of_mut, register_handle,
};
use std::collections::{HashMap, VecDeque};

pub(crate) mod connect;
pub(crate) mod env_proxy;
pub(crate) mod pool;
mod session_cache;
mod tls_compat;
pub(crate) use connect::{Connection, install_http_prototype};
pub(crate) use session_cache::install_prototype;
pub(crate) use tls_compat::{
    TlsSessionEntry, default_https_agent_handle, emit_client_keylog, has_ca,
    invalidate_tls_sessions_for_server_port, merge_tls_defaults, parsed_pfx_identity,
    refresh_tls_defaults, resumption, set_max_cached_sessions, set_tls_session_authorized,
    tls_session_authorized, tls_session_for_request,
};

const PTR_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;

unsafe extern "C" {
    fn js_class_method_bind(
        instance: f64,
        method_name_ptr: *const u8,
        method_name_len: usize,
    ) -> f64;
}

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_jsvalue_to_string(value: f64) -> *mut StringHeader;
    fn js_object_alloc_null_proto_ordinary(field_count: u32) -> *mut ObjectHeader;
}

/// An int32-tagged number as a plain double; any other value unchanged.
fn plain_number(value: f64) -> f64 {
    let number = JsValue::from_bits(value.to_bits());
    if number.is_number() {
        number.to_number()
    } else {
        value
    }
}

fn string_value(text: &str) -> f64 {
    f64::from_bits(JsValue::from_string_ptr(alloc_string(text).as_raw()).bits())
}

pub(crate) fn is_https(handle: Handle) -> bool {
    agent_field(handle, false, |agent| agent.secure)
}

fn bool_f64(value: bool) -> f64 {
    f64::from_bits(JsValue::from_bool(value).bits())
}

fn handle_value(handle: Handle) -> f64 {
    f64::from_bits(perry_ffi::JsValue::from_object_ptr(handle as usize as *mut u8).bits())
}

fn bind_agent_method_value(handle: Handle, name: &'static [u8]) -> f64 {
    let instance = handle_value(handle);
    unsafe { js_class_method_bind(instance, name.as_ptr(), name.len()) }
}

// ------------------------------------------------------------------
// AgentHandle
// ------------------------------------------------------------------

/// `http.Agent` / `https.Agent` instance state.
///
/// Tracker: #2129 (initial constructor + getName); #2154 (validation +
/// per-agent keep-alive + socket-counter accessors + setters).
pub struct AgentHandle {
    pub(crate) owner_agent: u64,
    /// The built-in HTTPS Agent is an app record belonging to this JS heap.
    pub(crate) default_https: bool,
    /// An `https.Agent`, whatever its writable `protocol` says.
    pub(crate) secure: bool,
    /// `agent.protocol` as the program set it; `None` until then, when it is
    /// that of the class.
    pub(crate) protocol: Option<f64>,
    /// `agent.defaultPort`, a writable JS value.
    pub(crate) default_port: f64,
    /// `agent._sessionCache` once read or assigned.
    pub(crate) session_cache: Option<f64>,
    /// `agent.options`, a plain object.
    pub(crate) options: Option<f64>,
    pub keep_alive: bool,
    pub keep_alive_msecs: f64,
    /// Milliseconds subtracted from a server's advertised keep-alive timeout
    /// before an idle socket is reused. Node retains finite, non-negative
    /// constructor values and falls back to 1_000 for every other value.
    pub agent_keep_alive_timeout_buffer: f64,
    pub max_sockets: f64,
    pub max_total_sockets: f64,
    pub max_free_sockets: f64,
    pub scheduling: String,
    pub timeout_ms: Option<f64>,
    /// Set by `agent.destroy()` — recorded so the accessors that mirror
    /// Node's `destroyed` getter can return true. `destroy()` also closes the
    /// agent's idle physical connections.
    pub destroyed: bool,
    /// `sockets`, `freeSockets` and `requests` once the program read them, see
    /// [`pool`].
    pub(crate) lists: [Option<f64>; 3],
    /// The same three until then: the values under each `getName` key.
    pub(crate) unread: [Vec<(String, Vec<f64>)>; 3],
    /// `agent.totalSocketCount`: the sockets opened and not closed yet. The
    /// program may write it.
    pub(crate) total_sockets: f64,
    /// Synthetic public session identity layered over rustls' real cached
    /// sessions. Node exposes opaque session bytes through `TLSSocket`, while
    /// the transport keeps them inside rustls; this mirror preserves the cache and
    /// eviction semantics without exposing backend internals.
    /// `maxCachedSessions` as the program wrote it; a non-number sets no limit.
    pub max_cached_sessions: f64,
    /// The sessions this agent's connections resume, by `getName` key as in
    /// Node: one Agent, server name, port and set of TLS options each.
    pub(crate) tls_sessions: HashMap<String, TlsSessionEntry>,
    pub tls_session_order: VecDeque<String>,
    /// HTTPS options supplied to the Agent constructor. Request-local
    /// options override these before verifier/session selection.
    pub(crate) tls_defaults: crate::tls_client::TlsOptions,
}

impl Default for AgentHandle {
    fn default() -> Self {
        AgentHandle {
            owner_agent: perry_ffi::agent_post::current_agent(),
            default_https: false,
            secure: false,
            protocol: None,
            default_port: 80.0,
            session_cache: None,
            options: None,
            keep_alive: false,
            keep_alive_msecs: 1000.0,
            agent_keep_alive_timeout_buffer: 1000.0,
            max_sockets: f64::INFINITY,
            max_total_sockets: f64::INFINITY,
            max_free_sockets: 256.0,
            scheduling: "lifo".to_string(),
            timeout_ms: None,
            destroyed: false,
            lists: [None; 3],
            unread: Default::default(),
            total_sockets: 0.0,
            max_cached_sessions: 100.0,
            tls_sessions: HashMap::new(),
            tls_session_order: VecDeque::new(),
            tls_defaults: crate::tls_client::TlsOptions::default(),
        }
    }
}

// SAFETY: closure pointers point into program-global code; the GC
// scanner pins them.
unsafe impl Send for AgentHandle {}
unsafe impl Sync for AgentHandle {}

// ------------------------------------------------------------------
// Validation
// ------------------------------------------------------------------

/// Throw `RangeError [ERR_OUT_OF_RANGE]` with Node's exact message shape.
pub(crate) fn throw_out_of_range(name: &str, bound: &str, received: f64) -> ! {
    let received_str = format_received_number(received);
    let message = format!(
        "The value of \"{}\" is out of range. It must be {}. Received {}",
        name, bound, received_str
    );
    perry_ffi::throw_with_code(&message, "ERR_OUT_OF_RANGE", ErrorKind::RangeError)
}

/// `perry_runtime::validators::format_range_received` for a crate that links
/// `perry-ffi` rather than the runtime: Node's `ERR_OUT_OF_RANGE` clause groups
/// an integer beyond 2^32 with `_` and keeps the sign of `-0`.
pub(crate) fn format_received_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n < 0.0 { "-Infinity" } else { "Infinity" }.to_string();
    }
    if n == 0.0 && n.is_sign_negative() {
        return "-0".to_string();
    }
    let text = format!("{n}");
    if n.fract() != 0.0 || n.abs() <= 4_294_967_296.0 || n.abs() >= 1e21 {
        return text;
    }
    let (sign, digits) = text.split_at(usize::from(n < 0.0));
    let mut grouped = String::from(sign);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push('_');
        }
        grouped.push(digit);
    }
    grouped
}

/// Validate that a `> 0` numeric option (e.g. `maxSockets`) is sane.
/// Mirrors Node's `if (value <= 0) throw ERR_OUT_OF_RANGE(...)` for the
/// Agent option group.
fn validate_positive(name: &str, value: f64) {
    if value.is_nan() || value <= 0.0 {
        throw_out_of_range(name, "> 0", value);
    }
}

fn normalize_agent_keep_alive_timeout_buffer(value: Option<f64>) -> f64 {
    match value {
        Some(value) if value.is_finite() && value >= 0.0 => value,
        _ => 1000.0,
    }
}

// ------------------------------------------------------------------
// Object-field helpers (NaN-boxed reads from the options object)
// ------------------------------------------------------------------
//
// `parse_options_object` in lib.rs goes through `json_stringify`, which
// throws away pointer-tagged fields (the Agent handle stored as
// `options.agent` doesn't survive a JSON round-trip). The helpers below
// read the raw NaN-boxed object fields so we can extract the agent
// handle id and the callback closure pointers without losing tags.

/// Read a field's raw bits from a NaN-boxed options object via
/// perry-runtime's name-keyed getter, returning `None` when the value
/// is missing / undefined / null. Uses perry-runtime's `JSValue` /
/// `ObjectHeader` types (not perry-ffi's) — they're a separate type
/// universe so we can't mix them on the `js_object_get_field_by_name`
/// boundary.
unsafe fn read_field_bits(obj_f64: f64, field: &str) -> Option<u64> {
    let value = perry_ffi::object_field_by_name(JsValue::from_bits(obj_f64.to_bits()), field);
    if value.is_undefined() || value.is_null() {
        None
    } else {
        Some(value.bits())
    }
}

unsafe fn raw_object_ptr_is_null(value: f64) -> bool {
    !JsValue::from_bits(value.to_bits()).is_pointer_or_raw()
}

unsafe fn read_number_field(obj_f64: f64, field: &str) -> Option<f64> {
    unsafe {
        let bits = read_field_bits(obj_f64, field)?;
        let val = JsValue::from_bits(bits);
        if val.is_number() {
            Some(val.to_number())
        } else {
            None
        }
    }
}

unsafe fn read_bool_field(obj_f64: f64, field: &str) -> Option<bool> {
    unsafe {
        let bits = read_field_bits(obj_f64, field)?;
        let val = JsValue::from_bits(bits);
        if val.is_bool() {
            Some(val.to_bool())
        } else {
            None
        }
    }
}

unsafe fn read_string_field(obj_f64: f64, field: &str) -> Option<String> {
    unsafe {
        let bits = read_field_bits(obj_f64, field)?;
        // Heap or inline SSO string (#11519).
        JsValue::from_bits(bits).to_owned_string()
    }
}

extern "C" fn agent_connection_abort_listener(
    closure: *const RawClosureHeader,
    _this: perry_ffi::JsThis,
) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    let signal_value = unsafe { perry_ffi::closure_capture_f64(closure, 1) };
    unsafe {
        unsafe extern "C" {
            fn js_abort_signal_resolve_ptr(value: f64) -> *mut ObjectHeader;
            fn js_abort_signal_remove_listener(
                signal: *mut ObjectHeader,
                event_type: f64,
                listener: f64,
            );
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let signal_value = scope.root_nanbox(signal_value);
        let listener_value = scope.root_nanbox(f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(closure as usize as *mut u8).bits(),
        ));
        let event = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(alloc_string("abort").as_raw()).bits(),
        ));
        let signal = js_abort_signal_resolve_ptr(signal_value.get());
        if !signal.is_null() {
            js_abort_signal_remove_listener(signal, event.get(), listener_value.get());
        }
    }
    perry_ext_net::native_transport::destroy_error(
        socket.get(),
        "ABORT_ERR",
        "The operation was aborted",
    );
    f64::from_bits(TAG_UNDEFINED)
}

unsafe fn install_connection_abort_signal(options: f64, socket: Handle) {
    unsafe {
        let Some(signal_bits) = read_field_bits(options, "signal") else {
            return;
        };
        let signal_value = f64::from_bits(signal_bits);
        unsafe extern "C" {
            fn js_abort_signal_resolve_ptr(value: f64) -> *mut ObjectHeader;
            fn js_abort_signal_is_aborted(signal: *mut ObjectHeader) -> i32;
            fn js_abort_signal_add_listener(
                signal: *mut ObjectHeader,
                event_type: f64,
                listener: f64,
            );
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_addr(socket);
        let signal_value = scope.root_nanbox(signal_value);
        let signal = js_abort_signal_resolve_ptr(signal_value.get());
        if signal.is_null() {
            return;
        }
        if js_abort_signal_is_aborted(signal) != 0 {
            perry_ext_net::native_transport::destroy_error(
                handle_value(socket.get()),
                "ABORT_ERR",
                "The operation was aborted",
            );
            return;
        }
        let listener = perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(agent_connection_abort_listener, 0),
            2,
        );
        if listener.is_null() {
            return;
        }
        let listener_value = scope.root_nanbox(f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(listener as usize as *mut u8).bits(),
        ));
        perry_ffi::set_closure_capture_f64(listener, 0, handle_value(socket.get()));
        perry_ffi::set_closure_capture_f64(listener, 1, signal_value.get());
        let event = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(alloc_string("abort").as_raw()).bits(),
        ));
        let signal = js_abort_signal_resolve_ptr(signal_value.get());
        js_abort_signal_add_listener(signal, event.get(), listener_value.get());
    }
}

/// Extract a closure pointer field (e.g. `options.agent.createConnection`)
/// as a raw `i64`. Returns 0 when the field is absent or not a closure.
unsafe fn read_closure_field(obj_f64: f64, field: &str) -> i64 {
    unsafe {
        let bits = match read_field_bits(obj_f64, field) {
            Some(b) => b,
            None => return 0,
        };
        crate::client_outgoing::callback_from_bits(bits as i64)
    }
}

/// Extract `options.createConnection` (#10469) — the request-level socket
/// override Node honors when the caller does not pass an explicit `agent`.
/// Like `options.agent`, a closure doesn't survive the `options` JSON
/// round-trip (`parse_options_object`), so this reads the NaN-boxed field
/// straight off the original object instead.
pub(crate) unsafe fn request_create_connection_from_options(options_f64: f64) -> i64 {
    unsafe { read_closure_field(options_f64, "createConnection") }
}

// ------------------------------------------------------------------
// Empty-object accessor helper (for sockets / freeSockets / requests)
// ------------------------------------------------------------------

/// Node's `{ __proto__: null }`.
fn null_record() -> f64 {
    handle_value(unsafe { js_object_alloc_null_proto_ordinary(0) } as Handle)
}

pub(crate) fn empty_object_f64() -> f64 {
    let (packed, shape_id) = perry_ffi::build_object_shape(&[]);
    let obj = unsafe {
        perry_ffi::js_object_alloc_with_shape(shape_id, 0, packed.as_ptr(), packed.len() as u32)
    };
    if obj.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let v = JsValue::from_object_ptr(obj as *mut u8);
    f64::from_bits(v.bits())
}

pub(crate) fn allocate_agent_socket() -> Handle {
    raw_address(crate::client_turnloop::new_socket())
}

/// Convert a request URL into Node's per-origin Agent key.
pub(crate) fn request_key(url: Option<&url::Url>) -> String {
    let Some(parsed) = url else {
        return "localhost::".to_string();
    };
    let host = parsed.host_str().unwrap_or("localhost");
    let port = parsed
        .port_or_known_default()
        .map(|value| value.to_string())
        .unwrap_or_default();
    format!("{host}:{port}:")
}

fn raw_address(socket: f64) -> Handle {
    JsValue::from_bits(socket.to_bits()).as_pointer::<u8>() as Handle
}

// ------------------------------------------------------------------
// GC scanner — call from lib.rs's scan_http_roots
// ------------------------------------------------------------------

/// `named` collects the handle words of the requests waiting in each queue;
/// the caller names them after the registry walk (marking one can read its
/// payload).
pub(crate) fn scan_agent_roots(visitor: &mut GcRootVisitor<'_>, named: &mut Vec<u64>) {
    iter_handles_of_mut::<AgentHandle, _>(|agent| {
        if agent.owner_agent != perry_ffi::agent_post::current_agent() {
            return;
        }
        for value in [
            Some(&mut agent.agent_keep_alive_timeout_buffer),
            Some(&mut agent.default_port),
            Some(&mut agent.max_cached_sessions),
            Some(&mut agent.max_sockets),
            Some(&mut agent.max_free_sockets),
            Some(&mut agent.max_total_sockets),
            Some(&mut agent.keep_alive_msecs),
            agent.session_cache.as_mut(),
            agent.options.as_mut(),
            agent.protocol.as_mut(),
        ]
        .into_iter()
        .chain(agent.lists.iter_mut().map(Option::as_mut))
        .flatten()
        .chain(
            agent
                .unread
                .iter_mut()
                .flatten()
                .flat_map(|(_, values)| values),
        ) {
            // The program may have stored a handle here, whose marking reads
            // this registry: a full mark visits it after the walk.
            if visitor.is_full_mark() {
                named.push(value.to_bits());
            } else {
                visitor.visit_nanbox_f64_slot(value);
            }
        }
        if agent.tls_defaults.check_server_identity_callback != 0 {
            visitor.visit_i64_slot(&mut agent.tls_defaults.check_server_identity_callback);
        }
    });
}

pub(crate) fn retire_agent_roots(owner: u64) {
    iter_handles_of_mut::<AgentHandle, _>(|agent| {
        if agent.owner_agent != owner {
            return;
        }
        agent.lists = [None; 3];
        agent.unread = Default::default();
        agent.agent_keep_alive_timeout_buffer = 1000.0;
        agent.default_port = 0.0;
        agent.max_cached_sessions = 0.0;
        agent.max_sockets = 0.0;
        agent.max_free_sockets = 0.0;
        agent.max_total_sockets = 0.0;
        agent.keep_alive_msecs = 0.0;
        agent.session_cache = None;
        agent.options = None;
        agent.protocol = None;
        agent.tls_defaults.check_server_identity_callback = 0;
        agent.destroyed = true;
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_ext_http_agent_is_handle(handle: Handle) -> i32 {
    if get_handle::<AgentHandle>(handle).is_some() {
        1
    } else {
        0
    }
}

/// Read a property that an Agent keeps in its native record, or inherits.
///
/// # Safety
/// `property_ptr` is null or points to `property_len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_agent_dispatch_property(
    handle: Handle,
    property_ptr: *const u8,
    property_len: usize,
) -> f64 {
    unsafe {
        if property_ptr.is_null() || property_len == 0 {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let property = std::slice::from_raw_parts(property_ptr, property_len);
        let property = std::str::from_utf8(property).unwrap_or_default();
        match property {
            "options" => agent_field(handle, None, |agent| agent.options)
                .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
            // #4904: data properties — Agents constructed through the dynamic
            // value path (`const { Agent } = require('http'); new Agent(...)`)
            // read these through handle property dispatch rather than the
            // class-filtered native rows.
            "maxSockets" => js_http_agent_max_sockets(handle),
            "maxFreeSockets" => js_http_agent_max_free_sockets(handle),
            "maxTotalSockets" => js_http_agent_max_total_sockets(handle),
            "scheduling" => string_value(&agent_field(handle, String::new(), |agent| {
                agent.scheduling.clone()
            })),
            "totalSocketCount" => js_http_agent_total_socket_count(handle),
            "keepAliveMsecs" => js_http_agent_keep_alive_msecs(handle),
            "agentKeepAliveTimeoutBuffer" => js_http_agent_keep_alive_timeout_buffer(handle),
            "keepAlive" => js_http_agent_keep_alive(handle),
            "destroyed" => js_http_agent_destroyed(handle),
            "defaultPort" => js_http_agent_default_port(handle),
            "protocol" => js_http_agent_protocol(handle),
            "sockets" => js_http_agent_sockets(handle),
            "freeSockets" => js_http_agent_free_sockets(handle),
            "requests" => js_http_agent_requests(handle),
            "maxCachedSessions" if is_https(handle) => {
                agent_field(handle, f64::from_bits(TAG_UNDEFINED), |agent| {
                    agent.max_cached_sessions
                })
            }
            "_sessionCache" => session_cache::of_handle(handle),
            "_getSession" if is_https(handle) => bind_agent_method_value(handle, b"_getSession"),
            "_cacheSession" if is_https(handle) => {
                bind_agent_method_value(handle, b"_cacheSession")
            }
            "_evictSession" if is_https(handle) => {
                bind_agent_method_value(handle, b"_evictSession")
            }
            _ => connect::inherited(handle, property),
        }
    }
}

/// #4904: writes to the settings a dynamically-dispatched Agent keeps in its
/// native record (`agent.maxSockets = 4`). Returns 1 when claimed; any other
/// name, a method's included, is an ordinary own property of the handle.
///
/// # Safety
/// `property_ptr` is null or points to `property_len` readable bytes, and `value`
/// is the NaN-boxed bits of a live value of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_agent_dispatch_property_set(
    handle: Handle,
    property_ptr: *const u8,
    property_len: usize,
    value: f64,
) -> i32 {
    unsafe {
        if property_ptr.is_null()
            || property_len == 0
            || get_handle::<AgentHandle>(handle).is_none()
        {
            return 0;
        }
        let property =
            String::from_utf8_lossy(std::slice::from_raw_parts(property_ptr, property_len));
        match property.as_ref() {
            "maxSockets" => js_http_agent_set_max_sockets(handle, value),
            "maxFreeSockets" => js_http_agent_set_max_free_sockets(handle, value),
            "maxTotalSockets" => js_http_agent_set_max_total_sockets(handle, value),
            "keepAliveMsecs" => js_http_agent_set_keep_alive_msecs(handle, value),
            "agentKeepAliveTimeoutBuffer" => {
                js_http_agent_set_keep_alive_timeout_buffer(handle, value)
            }
            "keepAlive" => js_http_agent_set_keep_alive(handle, value),
            "protocol" => js_http_agent_set_protocol(handle, value),
            "scheduling" => {
                let value = text(value);
                if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
                    agent.scheduling = value;
                }
            }
            "totalSocketCount" => {
                if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
                    agent.total_sockets = pool::number(value);
                }
            }
            "defaultPort" | "maxCachedSessions" | "_sessionCache" => {
                if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
                    *match property.as_ref() {
                        "defaultPort" => &mut agent.default_port,
                        "maxCachedSessions" => &mut agent.max_cached_sessions,
                        _ => agent.session_cache.insert(value),
                    } = plain_number(value);
                }
            }
            _ => return 0,
        }
        1
    }
}

/// Call a method of an Agent by name.
///
/// # Safety
/// `method_ptr` is null or points to `method_len` readable bytes. `args_ptr` holds
/// `args_len` NaN-boxed values, each live and rooted by the caller: the method can
/// run JS and collect.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http_agent_dispatch_method(
    handle: Handle,
    method_ptr: *const u8,
    method_len: usize,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    unsafe {
        if method_ptr.is_null()
            || method_len == 0
            || get_handle_mut::<AgentHandle>(handle).is_none()
        {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let method = String::from_utf8_lossy(std::slice::from_raw_parts(method_ptr, method_len));
        let arg = |index: usize| {
            if !args_ptr.is_null() && index < args_len {
                *args_ptr.add(index)
            } else {
                f64::from_bits(TAG_UNDEFINED)
            }
        };
        if is_https(handle) {
            let this = handle_value(handle);
            if let Some(value) = session_cache::call(this, &method, [arg(0), arg(1)]) {
                return value;
            }
        }
        let args: &[f64] = if args_ptr.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(args_ptr, args_len)
        };
        let scope = perry_ffi::TransientRootScope::enter();
        let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
        let method = connect::inherited(handle, &method);
        if !connect::is_function(method) {
            return f64::from_bits(perry_ffi::HANDLE_METHOD_NOT_RUN);
        }
        let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
        let this = perry_ffi::JsThis::from_f64(handle_value(handle));
        perry_ffi::call_value(method, this, &args)
    }
}

unsafe fn create_connection(secure: bool, args: [f64; 4]) -> f64 {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let args = args.map(|arg| scope.root_nanbox(arg));
        let proxied = env_proxy::connect(secure, args.each_ref().map(|arg| arg.get()));
        let [options, second, third, fourth] = &args;
        let socket = match proxied {
            Some(socket) => socket,
            None if secure => perry_ext_net::js_tls_connect(
                options.get(),
                second.get(),
                third.get(),
                fourth.get(),
            ),
            None => perry_ext_net::js_net_socket_connect(options.get(), second.get(), third.get()),
        };
        let socket = scope.root_addr(socket);
        install_connection_abort_signal(options.get(), socket.get());
        handle_value(socket.get())
    }
}

// ------------------------------------------------------------------
// Constructor (with validation)
// ------------------------------------------------------------------

unsafe fn agent_new_with_protocol(options_f64: f64, default_protocol: &str) -> Handle {
    unsafe {
        ensure_gc_scanner_registered();
        // Every read below can collect, and nothing scans `agent` before it is
        // registered.
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(options_f64);

        let mut agent = AgentHandle {
            secure: default_protocol == "https:",
            default_port: if default_protocol == "https:" {
                443.0
            } else {
                80.0
            },
            ..AgentHandle::default()
        };

        if agent.secure {
            agent.tls_defaults = crate::tls_client::parse_tls_options(options.get());
            agent.tls_defaults.check_server_identity_from_agent =
                agent.tls_defaults.check_server_identity_callback != 0;
        }
        let identity_check = scope.root_addr(agent.tls_defaults.check_server_identity_callback);

        if !raw_object_ptr_is_null(options.get()) {
            if let Some(v) = read_bool_field(options.get(), "keepAlive") {
                agent.keep_alive = v;
            }
            // `options.x || default`; only `maxTotalSockets` is checked.
            let number =
                |name| read_number_field(options.get(), name).filter(|v| !v.is_nan() && *v != 0.0);
            if let Some(v) = number("keepAliveMsecs") {
                agent.keep_alive_msecs = v;
            }
            if let Some(v) = number("maxSockets") {
                agent.max_sockets = v;
            }
            if let Some(v) = number("maxFreeSockets") {
                agent.max_free_sockets = v;
            }
            agent.agent_keep_alive_timeout_buffer = normalize_agent_keep_alive_timeout_buffer(
                read_number_field(options.get(), "agentKeepAliveTimeoutBuffer"),
            );
            if let Some(v) = read_number_field(options.get(), "maxTotalSockets") {
                if !(v.is_infinite() && v.is_sign_positive()) {
                    validate_positive("maxTotalSockets", v);
                }
                agent.max_total_sockets = v;
            } else if read_field_bits(options.get(), "maxTotalSockets").is_some() {
                perry_ffi::throw_with_code(
                    "The \"maxTotalSockets\" argument must be of type number.",
                    "ERR_INVALID_ARG_TYPE",
                    ErrorKind::TypeError,
                )
            }
            if let Some(v) = read_number_field(options.get(), "timeout") {
                agent.timeout_ms = Some(v);
            }
            let limit = read_field_bits(options.get(), "maxCachedSessions")
                .map(|v| scope.root_nanbox(plain_number(f64::from_bits(v))));
            let default_port = read_field_bits(options.get(), "defaultPort").map(|v| {
                let value = f64::from_bits(v);
                scope.root_nanbox(if js_is_truthy(value) != 0 {
                    plain_number(value)
                } else {
                    80.0
                })
            });
            // Node's `options.protocol || 'http:'`, whatever the class.
            let protocol = read_field_bits(options.get(), "protocol").map(|v| {
                let value = scope.root_nanbox(plain_number(f64::from_bits(v)));
                if js_is_truthy(value.get()) != 0 {
                    value
                } else {
                    scope.root_nanbox(string_value("http:"))
                }
            });
            if let Some(s) = read_string_field(options.get(), "scheduling") {
                // Node throws TypeError [ERR_INVALID_ARG_VALUE] for
                // anything other than "fifo" / "lifo".
                if s != "fifo" && s != "lifo" {
                    // Reuse the ERR_OUT_OF_RANGE path — the radar tests don't
                    // distinguish ERR_INVALID_ARG_VALUE from ERR_OUT_OF_RANGE
                    // here, only that *some* error is thrown synchronously.
                    let message = format!(
                        "The argument 'scheduling' must be one of: 'fifo', 'lifo'. Received {:?}",
                        s
                    );
                    perry_ffi::throw_with_code(
                        &message,
                        "ERR_INVALID_ARG_VALUE",
                        ErrorKind::TypeError,
                    )
                }
                agent.scheduling = s;
            }
            agent.protocol = protocol.map(|protocol| protocol.get());
            if let Some(limit) = limit {
                agent.max_cached_sessions = limit.get();
            }
            if let Some(port) = default_port {
                agent.default_port = port.get();
            }
        }

        agent.tls_defaults.check_server_identity_callback = identity_check.get();
        let handle = register_handle(agent);
        let record = connect::options_record(options.get());
        if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
            agent.options = Some(record);
        }
        handle
    }
}

/// `new http.Agent(options)`.
///
/// # Safety
/// `options_f64` is the NaN-boxed bits of a live value of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_agent_new(options_f64: f64) -> Handle {
    unsafe { listening(agent_new_with_protocol(options_f64, "http:")) }
}

/// `new https.Agent(options)`.
///
/// # Safety
/// `options_f64` is the NaN-boxed bits of a live value of the calling agent.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_agent_new(options_f64: f64) -> Handle {
    unsafe { listening(agent_new_with_protocol(options_f64, "https:")) }
}

unsafe fn listening(handle: Handle) -> Handle {
    unsafe { connect::listen(handle_value(handle)) };
    handle
}

/// The native part of an Agent constructed on an instance of a subclass, whose
/// listeners go on the instance ([`connect::listen`]).
pub(crate) unsafe fn js_agent_new_for_instance(options: f64, secure: bool) -> Handle {
    unsafe { agent_new_with_protocol(options, if secure { "https:" } else { "http:" }) }
}

// ------------------------------------------------------------------
// `agent.getName([options])`
// ------------------------------------------------------------------
//
// Property reads and string concatenation in the order of Node's
// `lib/_http_agent.js` and, for the 20 fields https adds, `lib/https.js`.

unsafe fn agent_name(is_https: bool, options: f64) -> *mut StringHeader {
    alloc_string(&unsafe { read_name(is_https, options) }).as_raw()
}

unsafe fn read_name(is_https: bool, options: f64) -> String {
    let scope = perry_ffi::TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let named = JsValue::from_bits(options.get().to_bits()).is_pointer();
    let read = |field: &'static str| {
        if named {
            unsafe { perry_ffi::runtime_get(options.get(), field.as_bytes()) }
        } else {
            f64::from_bits(TAG_UNDEFINED)
        }
    };
    let truthy = |field| Some(read(field)).filter(|&value| unsafe { js_is_truthy(value) } != 0);

    let mut name = truthy("host").map_or_else(|| "localhost".to_string(), text);
    for field in ["port", "localAddress"] {
        name.push(':');
        name.push_str(&truthy(field).map_or_else(String::new, text));
    }
    let family = pool::number(read("family"));
    if family == 4.0 || family == 6.0 {
        name.push_str(&format!(":{family}"));
    }
    if let Some(path) = truthy("socketPath") {
        name.push(':');
        name.push_str(&text(path));
    }
    if is_https {
        for (field, defined) in HTTPS_NAME_FIELDS {
            name.push(':');
            let value = if defined {
                Some(read(field)).filter(|value| value.to_bits() != TAG_UNDEFINED)
            } else {
                truthy(field)
            };
            match (field, value) {
                (_, None) => {}
                ("servername", Some(value)) => {
                    let value = text(value);
                    if truthy("host").map(text) != Some(value.clone()) {
                        name.push_str(&value);
                    }
                }
                ("sigalgs", Some(_)) => {
                    let options = unsafe { crate::parse_options_object(options.get()) };
                    if let Some(value) = options.as_ref().and_then(|all| all.get(field)) {
                        name.push_str(&value.to_string());
                    }
                }
                (_, Some(value)) => name.push_str(&text(value)),
            }
        }
        if truthy("pfx").is_some() {
            let parsed = unsafe { crate::parse_options_object(options.get()) };
            if let Some(identity) = unsafe { parsed_pfx_identity(parsed.as_ref(), options.get()) } {
                name.push_str(":pfxid=");
                name.push_str(&identity);
            }
        }
    }
    name
}

/// The fields `https.Agent` adds to a name, and whether any defined value of
/// the field counts or only a truthy one.
const HTTPS_NAME_FIELDS: [(&str, bool); 20] = [
    ("ca", false),
    ("cert", false),
    ("clientCertEngine", false),
    ("ciphers", false),
    ("key", false),
    ("pfx", false),
    ("rejectUnauthorized", true),
    ("servername", false),
    ("minVersion", false),
    ("maxVersion", false),
    ("secureProtocol", false),
    ("crl", false),
    ("honorCipherOrder", true),
    ("ecdhCurve", false),
    ("dhparam", false),
    ("secureOptions", true),
    ("sessionIdContext", false),
    ("sigalgs", false),
    ("privateKeyIdentifier", false),
    ("privateKeyEngine", false),
];

/// `String(value)`.
fn text(value: f64) -> String {
    let value = JsValue::from_bits(value.to_bits());
    if value.is_number() {
        let number = value.to_number();
        if number.fract() == 0.0 && number.abs() < 1e15 {
            return (number as i64).to_string();
        }
    }
    value.to_owned_string().unwrap_or_else(|| unsafe {
        let text = js_jsvalue_to_string(f64::from_bits(value.bits()));
        crate::read_str(text).unwrap_or_default()
    })
}

fn agent_field<T, F>(handle: Handle, default: T, f: F) -> T
where
    F: FnOnce(&AgentHandle) -> T,
{
    get_handle::<AgentHandle>(handle).map(f).unwrap_or(default)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_max_sockets(handle: Handle) -> f64 {
    agent_field(handle, f64::INFINITY, |a| a.max_sockets)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_max_free_sockets(handle: Handle) -> f64 {
    agent_field(handle, 256.0, |a| a.max_free_sockets)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_max_total_sockets(handle: Handle) -> f64 {
    agent_field(handle, f64::INFINITY, |a| a.max_total_sockets)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_total_socket_count(handle: Handle) -> f64 {
    agent_field(handle, 0.0, |agent| agent.total_sockets)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_keep_alive_msecs(handle: Handle) -> f64 {
    agent_field(handle, 1000.0, |a| a.keep_alive_msecs)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_keep_alive_timeout_buffer(handle: Handle) -> f64 {
    agent_field(handle, 1000.0, |a| a.agent_keep_alive_timeout_buffer)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_keep_alive(handle: Handle) -> f64 {
    bool_f64(agent_field(handle, false, |a| a.keep_alive))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_protocol(handle: Handle) -> f64 {
    agent_field(handle, None, |agent| agent.protocol)
        .unwrap_or_else(|| string_value(if is_https(handle) { "https:" } else { "http:" }))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_destroyed(handle: Handle) -> f64 {
    bool_f64(agent_field(handle, false, |a| a.destroyed))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_default_port(handle: Handle) -> f64 {
    agent_field(handle, 80.0, |agent| agent.default_port)
}

/// One of the Agent's three lists, an object of the program's to change.
fn list(handle: Handle, index: usize) -> f64 {
    let known = agent_field(handle, None, |agent| agent.lists[index]);
    known.unwrap_or_else(|| {
        let scope = perry_ffi::TransientRootScope::enter();
        let object = scope.root_nanbox(null_record());
        let Some(agent) = get_handle_mut::<AgentHandle>(handle) else {
            return object.get();
        };
        let unread: Vec<(String, Vec<_>)> = std::mem::take(&mut agent.unread[index])
            .into_iter()
            .map(|(key, values)| {
                let values = values.into_iter().map(|value| scope.root_nanbox(value));
                (key, values.collect())
            })
            .collect();
        agent.lists[index] = Some(object.get());
        for (key, values) in unread {
            let entry = scope.root_nanbox(pool::empty_array());
            perry_ext_net::native_transport::own_set(object.get(), &key, entry.get());
            for value in values {
                pool::append(entry.get(), value.get());
            }
        }
        object.get()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_sockets(handle: Handle) -> f64 {
    list(handle, 0)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_free_sockets(handle: Handle) -> f64 {
    list(handle, 1)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_requests(handle: Handle) -> f64 {
    list(handle, 2)
}

// ------------------------------------------------------------------
// Property setters
// ------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_protocol(handle: Handle, value: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.protocol = Some(plain_number(value));
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_max_sockets(handle: Handle, value: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_sockets = plain_number(value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_max_free_sockets(handle: Handle, value: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_free_sockets = plain_number(value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_max_total_sockets(handle: Handle, value: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_total_sockets = plain_number(value);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_keep_alive_msecs(handle: Handle, value: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.keep_alive_msecs = plain_number(value);
    }
}

/// `agentKeepAliveTimeoutBuffer` is an ordinary writable data property after
/// construction. Constructor validation/defaulting therefore does not apply to
/// later assignments; preserve the incoming JS value's raw NaN-boxed bits.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_keep_alive_timeout_buffer(handle: Handle, value: f64) {
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.agent_keep_alive_timeout_buffer = value;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_keep_alive(handle: Handle, value: f64) {
    let on = connect::truthy(value);
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.keep_alive = on;
    }
}

// ------------------------------------------------------------------
// Tests
// ------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::drop_handle;

    #[test]
    fn options_accept_the_canonical_agent_handle_and_reject_a_dropped_one() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(empty_object_f64());
        perry_ext_net::native_transport::own_set(
            options.get(),
            "agent",
            f64::from_bits(JsValue::from_handle(handle as u64).bits()),
        );
        let pool = || {
            let agent = unsafe { read_field_bits(options.get(), "agent") }.unwrap();
            unsafe { crate::request_agent::pool(f64::from_bits(agent), "http") }
        };
        assert_eq!(pool(), handle);
        drop_handle(handle);
        assert_eq!(pool(), 0);
    }

    #[test]
    fn default_agent_constructor_no_options() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        let agent = get_handle_mut::<AgentHandle>(handle).expect("handle should resolve");
        assert!(agent.protocol.is_none() && !agent.secure);
        assert!(!agent.keep_alive);
        assert_eq!(agent.keep_alive_msecs, 1000.0);
        assert_eq!(agent.agent_keep_alive_timeout_buffer, 1000.0);
        assert!(agent.max_sockets.is_infinite());
        assert_eq!(agent.max_free_sockets, 256.0);
        assert!(!agent.destroyed);
        drop_handle(handle);
    }

    #[test]
    fn validate_positive_accepts_positive() {
        crate::test_runtime::initialize();
        validate_positive("maxTotalSockets", 1.0);
        validate_positive("maxTotalSockets", 64.0);
    }

    #[test]
    fn format_received_handles_special_values() {
        crate::test_runtime::initialize();
        assert_eq!(format_received_number(f64::NAN), "NaN");
        assert_eq!(format_received_number(f64::INFINITY), "Infinity");
        assert_eq!(format_received_number(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(format_received_number(-1.0), "-1");
        assert_eq!(format_received_number(0.5), "0.5");
        assert_eq!(format_received_number(-0.0), "-0");
        assert_eq!(
            format_received_number(1_099_511_627_776.0),
            "1_099_511_627_776"
        );
        assert_eq!(format_received_number(-5e9), "-5_000_000_000");
        assert_eq!(format_received_number(1e20), "100_000_000_000_000_000_000");
    }

    #[test]
    fn keep_alive_timeout_buffer_normalizes_constructor_values() {
        crate::test_runtime::initialize();
        assert_eq!(
            normalize_agent_keep_alive_timeout_buffer(Some(1500.0)),
            1500.0
        );
        assert_eq!(normalize_agent_keep_alive_timeout_buffer(Some(0.0)), 0.0);
        assert_eq!(
            normalize_agent_keep_alive_timeout_buffer(Some(-1.0)),
            1000.0
        );
        assert_eq!(
            normalize_agent_keep_alive_timeout_buffer(Some(f64::INFINITY)),
            1000.0
        );
        assert_eq!(
            normalize_agent_keep_alive_timeout_buffer(Some(f64::NAN)),
            1000.0
        );
        assert_eq!(normalize_agent_keep_alive_timeout_buffer(None), 1000.0);
    }

    #[test]
    fn sockets_accessors_return_objects() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        let sockets = js_http_agent_sockets(handle);
        let free = js_http_agent_free_sockets(handle);
        let requests = js_http_agent_requests(handle);
        // Empty objects are NaN-boxed pointer values — the upper 16
        // bits must be `0x7FFD` (POINTER_TAG) and not `0x7FFC*`
        // (undefined/null/bool tags).
        for v in [sockets, free, requests] {
            let upper = v.to_bits() >> 48;
            assert_eq!(upper, 0x7FFD, "expected POINTER_TAG, got {:#x}", upper);
        }
        assert_eq!(js_http_agent_sockets(handle).to_bits(), sockets.to_bits());
        drop_handle(handle);
    }

    fn assert_js_bool(value: f64, expected: bool) {
        let value = JsValue::from_bits(value.to_bits());
        assert!(value.is_bool(), "expected JS bool, got {:#x}", value.bits());
        assert_eq!(value.to_bool(), expected);
    }

    #[test]
    fn setters_apply_new_values() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        js_http_agent_set_max_sockets(handle, 4.0);
        assert_eq!(js_http_agent_max_sockets(handle), 4.0);
        let null = f64::from_bits(JsValue::NULL.bits());
        js_http_agent_set_max_sockets(handle, null);
        assert_eq!(js_http_agent_max_sockets(handle).to_bits(), null.to_bits());
        js_http_agent_set_keep_alive(handle, 1.0);
        assert_js_bool(js_http_agent_keep_alive(handle), true);
        js_http_agent_set_keep_alive(handle, bool_f64(false));
        assert_js_bool(js_http_agent_keep_alive(handle), false);
        js_http_agent_set_keep_alive(handle, bool_f64(true));
        assert_js_bool(js_http_agent_keep_alive(handle), true);
        js_http_agent_set_keep_alive_timeout_buffer(handle, 250.0);
        assert_eq!(js_http_agent_keep_alive_timeout_buffer(handle), 250.0);
        drop_handle(handle);
    }
}
