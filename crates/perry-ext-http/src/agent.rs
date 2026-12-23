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
//! - **`sockets` / `freeSockets` / `requests` accessors** — expose the
//!   per-origin active, idle, and queued counts used by maxSockets admission.
//! - **Per-agent keep-alive** — `options.agent = new Agent({...})` keeps
//!   physical connections alive per the agent's `keepAlive` /
//!   `maxFreeSockets` / `keepAliveMsecs` configuration
//!   (`client_turnloop::pool`, keyed by agent), instead of ignoring the
//!   agent.
//! - **Tunable property setters** — `agent.maxSockets = 4` writes the
//!   new value (with the same validation as the constructor) instead
//!   of being silently dropped.
//! - **`createConnection` / `createSocket` setter storage** — the
//!   user-supplied closure is stored and GC-rooted on the agent so later
//!   code reading `agent.createConnection` gets back the same function.
//! - **`createConnection` / `createSocket` request-path invocation** — when
//!   `http.request` services a request whose agent defines a
//!   `createConnection` or `createSocket` override, the override is invoked
//!   (on the main thread) to produce a `net.Socket`, and the HTTP/1.1 exchange
//!   runs on that same Socket core and TLS session, with a separate pure
//!   framing payload. `createConnection`
//!   returns the socket synchronously (see `try_create_connection_socket`
//!   here); `createSocket(req, options, cb)` follows Node's
//!   `Agent.prototype.addRequest` contract and delivers the socket via its
//!   `cb(err, socket)` callback (see `invoke_create_socket` +
//!   `http_create_socket_cb` in `lib.rs`). `createSocket` takes precedence
//!   when both are set, mirroring Node. This is Node's full socket-injection
//!   behavior (#2154).
//!
//! The implementation is mirrored in `crates/perry-stdlib/src/http.rs`
//! so the default `full` build (perry-stdlib's `http-client` feature)
//! and the well-known-flip build (this crate) expose the same surface.

use crate::ensure_gc_scanner_registered;
use perry_ffi::{
    alloc_string, get_handle, get_handle_mut, iter_handles_of_mut, register_handle, ErrorKind,
    GcRootVisitor, Handle, JsClosure, JsString, JsValue, ObjectHeader, RawClosureHeader,
    StringHeader,
};
use std::collections::{HashMap, VecDeque};

mod session_cache;
mod tls_compat;
pub(crate) use session_cache::install_prototype;
pub(crate) use tls_compat::{
    default_https_agent_handle, emit_client_keylog, invalidate_tls_sessions_for_server_port,
    merge_tls_defaults, parsed_pfx_identity, request_key_from_options, resumption,
    set_max_cached_sessions, set_tls_session_authorized, tls_session_authorized,
    tls_session_for_request, TlsSessionEntry,
};
use tls_compat::{emit_default_https_agent, sync_default_https_agent};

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

fn bind_agent_method(handle: Handle, name: &'static [u8]) -> i64 {
    (bind_agent_method_value(handle, name).to_bits() & PTR_MASK) as i64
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
    /// agent's idle physical connections (`client_turnloop::purge_agent`).
    pub destroyed: bool,
    /// User-supplied `createConnection` override closure pointer. Stored and
    /// GC-rooted; the request path invokes it before the default transport.
    pub create_connection: i64,
    /// User-supplied `createSocket` override closure pointer (same notes
    /// as `create_connection`).
    pub create_socket: i64,
    /// Active sockets per host:port key (= `getName(options)`).
    /// Incremented at dispatch, decremented when the response or error
    /// pump fires on the main thread.
    pub sockets: HashMap<String, u32>,
    /// Idle keep-alive connection count per host, mirrored from the actual
    /// Socket ownership edges below.
    pub free_sockets: HashMap<String, u32>,
    /// Queued request count per host, mirrored by `queued_requests` below.
    pub requests: HashMap<String, u32>,
    /// Request handles waiting for a per-origin `maxSockets` slot. Kept
    /// separately from the public counts so the next request can be resumed
    /// when the active response reaches a terminal edge.
    pub queued_requests: HashMap<String, Vec<Handle>>,
    /// Actual ordinary Socket ownership edges backing the count mirrors.
    pub active_socket_handles: HashMap<String, Vec<Handle>>,
    pub free_socket_handles: HashMap<String, Vec<Handle>>,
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
    pub next_tls_session: u64,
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
            keep_alive: false,
            keep_alive_msecs: 1000.0,
            agent_keep_alive_timeout_buffer: 1000.0,
            max_sockets: f64::INFINITY,
            max_total_sockets: f64::INFINITY,
            max_free_sockets: 256.0,
            scheduling: "lifo".to_string(),
            timeout_ms: None,
            destroyed: false,
            create_connection: 0,
            create_socket: 0,
            sockets: HashMap::new(),
            free_sockets: HashMap::new(),
            requests: HashMap::new(),
            queued_requests: HashMap::new(),
            active_socket_handles: HashMap::new(),
            free_socket_handles: HashMap::new(),
            max_cached_sessions: 100.0,
            tls_sessions: HashMap::new(),
            tls_session_order: VecDeque::new(),
            next_tls_session: 0,
            tls_defaults: crate::tls_client::TlsOptions::default(),
        }
    }
}

// SAFETY: closure pointers point into program-global code; the GC
// scanner pins them.
unsafe impl Send for AgentHandle {}
unsafe impl Sync for AgentHandle {}

/// The `(keep_alive, max_free_sockets, keep_alive_msecs)` pool config for
/// `handle`, or `None` when the handle isn't a live AgentHandle. Read at each
/// dispatch by the transport's keep-alive policy (`client_turnloop::pool`).
pub(crate) fn agent_pool_config(handle: Handle) -> Option<(bool, f64, f64)> {
    get_handle_mut::<AgentHandle>(handle)
        .map(|a| (a.keep_alive, a.max_free_sockets, a.keep_alive_msecs))
}

/// Close the actual idle Socket owners when an Agent pool option changes.
fn invalidate_agent_client(handle: Handle) {
    crate::client_turnloop::purge_agent(handle);
}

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
        let upper = bits >> 48;
        if upper == 0x7FFD {
            (bits & PTR_MASK) as i64
        } else if upper == 0 && bits >= 0x10000 {
            bits as i64
        } else {
            0
        }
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

fn empty_object_f64() -> f64 {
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

fn handle_map_object_f64(values: &HashMap<String, Vec<Handle>>) -> f64 {
    // Clone snapshots carry actual Socket addresses. Root them before the
    // object/array allocations below can move their owners.
    let scope = perry_ffi::TransientRootScope::enter();
    let rooted: HashMap<&str, Vec<_>> = values
        .iter()
        .map(|(key, handles)| (key.as_str(), scope.root_addrs(handles)))
        .collect();
    let mut entries: Vec<(&str, &Vec<Handle>)> = values
        .iter()
        .filter(|(_, handles)| !handles.is_empty())
        .map(|(key, handles)| (key.as_str(), handles))
        .collect();
    entries.sort_by_key(|(key, _)| *key);
    if entries.is_empty() {
        return empty_object_f64();
    }

    let keys: Vec<&str> = entries.iter().map(|(key, _)| *key).collect();
    let (packed, shape_id) = perry_ffi::build_object_shape(&keys);
    let object = unsafe {
        perry_ffi::js_object_alloc_with_shape(
            shape_id,
            keys.len() as u32,
            packed.as_ptr(),
            packed.len() as u32,
        )
    };
    if object.is_null() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let object = scope.root_nanbox(f64::from_bits(
        JsValue::from_object_ptr(object as *mut u8).bits(),
    ));
    for (index, (_, handles)) in entries.iter().enumerate() {
        let mut array = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(
                unsafe { perry_ffi::js_array_alloc(handles.len() as u32) } as *mut u8
            )
            .bits(),
        ));
        for handle in &rooted[entries[index].0] {
            let current =
                JsValue::from_bits(array.get().to_bits()).as_pointer::<perry_ffi::ArrayHeader>();
            let pushed = unsafe {
                perry_ffi::js_array_push(
                    current,
                    JsValue::from_bits(handle_value(handle.get()).to_bits()),
                )
            };
            array = scope.root_nanbox(f64::from_bits(
                JsValue::from_object_ptr(pushed as *mut u8).bits(),
            ));
        }
        let object_ptr = JsValue::from_bits(object.get().to_bits()).as_pointer::<ObjectHeader>();
        unsafe {
            perry_ffi::js_object_set_field(
                object_ptr,
                index as u32,
                JsValue::from_bits(array.get().to_bits()),
            );
        }
    }
    object.get()
}

pub(crate) fn allocate_agent_socket() -> Handle {
    let _ = crate::client_turnloop::available();
    let owner = perry_ext_net::native_transport::new_socket(
        crate::client_turnloop::SUBSYSTEM,
        f64::from_bits(TAG_UNDEFINED),
    );
    JsValue::from_bits(owner.to_bits()).as_pointer::<u8>() as Handle
}

/// A Socket's ordinary close listener removes its existing Agent ownership
/// edge. The closure and Socket are traced together, without a global hook.
unsafe extern "C" fn agent_socket_closed(
    closure: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    _: f64,
) -> f64 {
    unsafe {
        let handle = perry_ffi::closure_capture_f64(closure, 0) as Handle;
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        // A listener may have reopened the same cell before this close listener.
        // Its current driver capability then belongs to the new use.
        if !JsValue::from_bits(
            perry_ext_net::native_transport::get(socket.get(), "destroyed").to_bits(),
        )
        .to_bool()
        {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let raw = JsValue::from_bits(socket.get().to_bits()).as_pointer::<u8>() as Handle;
        if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
            for (counts, sockets) in [
                (&mut agent.sockets, &mut agent.active_socket_handles),
                (&mut agent.free_sockets, &mut agent.free_socket_handles),
            ] {
                for (key, owners) in sockets.iter_mut() {
                    owners.retain(|owner| *owner != raw);
                    if owners.is_empty() {
                        counts.remove(key);
                    } else {
                        counts.insert(key.clone(), owners.len() as u32);
                    }
                }
                sockets.retain(|_, owners| !owners.is_empty());
            }
        }
        sync_default_https_agent(handle);
        f64::from_bits(TAG_UNDEFINED)
    }
}

pub(crate) fn track_agent_socket(handle: Handle, socket: Handle) {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_addr(socket);
    let callback = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(agent_socket_closed, 1; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    ) as i64);
    unsafe {
        perry_ffi::set_closure_capture_f64(
            callback.get() as *mut RawClosureHeader,
            0,
            handle as f64,
        );
        perry_ffi::set_closure_capture_f64(
            callback.get() as *mut RawClosureHeader,
            1,
            handle_value(socket.get()),
        );
    }
    perry_ext_net::native_transport::once(
        handle_value(socket.get()),
        "close",
        handle_value(callback.get()),
    );
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PoolAdmission {
    Active { reused: bool, socket: Handle },
    Queued,
}

/// Convert a request URL into Node's per-origin Agent key.
pub(crate) fn request_key(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return "localhost::".to_string();
    };
    let host = parsed.host_str().unwrap_or("localhost");
    let port = parsed
        .port_or_known_default()
        .map(|value| value.to_string())
        .unwrap_or_default();
    format!("{host}:{port}:")
}

/// Acquire an Agent slot or append the request to the per-origin queue.
pub(crate) fn admit_request(handle: Handle, key: &str, request_handle: Handle) -> PoolAdmission {
    let result = admit_request_inner(handle, key, request_handle);
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = match result {
        PoolAdmission::Active { socket, .. } => Some(scope.root_addr(socket)),
        PoolAdmission::Queued => None,
    };
    sync_default_https_agent(handle);
    match result {
        PoolAdmission::Active { reused, .. } => PoolAdmission::Active {
            reused,
            socket: socket.unwrap().get(),
        },
        PoolAdmission::Queued => PoolAdmission::Queued,
    }
}

fn admit_request_inner(handle: Handle, key: &str, request_handle: Handle) -> PoolAdmission {
    let mut reused = false;
    let mut socket = 0;
    {
        let Some(agent) = get_handle_mut::<AgentHandle>(handle) else {
            return PoolAdmission::Active {
                reused: false,
                socket: 0,
            };
        };
        if let Some(owners) = agent.free_socket_handles.get_mut(key) {
            socket = if agent.scheduling == "fifo" && !owners.is_empty() {
                owners.remove(0)
            } else {
                owners.pop().unwrap_or(0)
            };
            let remaining = owners.len();
            if remaining == 0 {
                agent.free_socket_handles.remove(key);
                agent.free_sockets.remove(key);
            } else {
                agent.free_sockets.insert(key.to_string(), remaining as u32);
            }
            reused = socket != 0;
        }
        if !reused {
            let active = agent.sockets.get(key).copied().unwrap_or(0);
            let total: u32 = agent.sockets.values().copied().sum();
            if active as f64 >= agent.max_sockets || total as f64 >= agent.max_total_sockets {
                let queue = agent.queued_requests.entry(key.to_string()).or_default();
                queue.push(request_handle);
                agent.requests.insert(key.to_string(), queue.len() as u32);
                return PoolAdmission::Queued;
            }
        }
        *agent.sockets.entry(key.to_string()).or_default() += 1;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_addr(if socket == 0 {
        allocate_agent_socket()
    } else {
        socket
    });
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent
            .active_socket_handles
            .entry(key.to_string())
            .or_default()
            .push(socket.get());
    }
    if !reused {
        track_agent_socket(handle, socket.get());
    }
    PoolAdmission::Active {
        reused,
        socket: socket.get(),
    }
}

/// Reserve the next logical slot under the app borrow, then allocate, close
/// and emit outside it. Active/free lists own the actual Socket objects.
pub(crate) fn release_request(
    handle: Handle,
    key: &str,
    socket: Handle,
    keep_alive: bool,
) -> Option<(Handle, bool, Handle)> {
    let scope = perry_ffi::TransientRootScope::enter();
    let socket = scope.root_addr(socket);
    let keep_alive = keep_alive
        && socket.get() != 0
        && !JsValue::from_bits(
            perry_ext_net::native_transport::get(handle_value(socket.get()), "destroyed").to_bits(),
        )
        .to_bool();
    let (next, parked) = {
        let agent = get_handle_mut::<AgentHandle>(handle)?;
        if let Some(active) = agent.sockets.get_mut(key) {
            *active = active.saturating_sub(1);
            if *active == 0 {
                agent.sockets.remove(key);
            }
        }
        if let Some(owners) = agent.active_socket_handles.get_mut(key) {
            owners.retain(|owner| *owner != socket.get());
            if owners.is_empty() {
                agent.active_socket_handles.remove(key);
            }
        }
        let next = agent
            .queued_requests
            .get_mut(key)
            .and_then(|queue| (!queue.is_empty()).then(|| queue.remove(0)));
        let remaining = agent.queued_requests.get(key).map(Vec::len).unwrap_or(0);
        if remaining == 0 {
            agent.queued_requests.remove(key);
            agent.requests.remove(key);
        } else {
            agent.requests.insert(key.to_string(), remaining as u32);
        }
        if next.is_some() {
            *agent.sockets.entry(key.to_string()).or_default() += 1;
            (next, false)
        } else if keep_alive
            && agent.keep_alive
            && !agent.destroyed
            && (agent
                .free_socket_handles
                .get(key)
                .map(Vec::len)
                .unwrap_or(0) as f64)
                < agent.max_free_sockets.max(0.0)
        {
            let owners = agent
                .free_socket_handles
                .entry(key.to_string())
                .or_default();
            owners.push(socket.get());
            agent
                .free_sockets
                .insert(key.to_string(), owners.len() as u32);
            (None, true)
        } else {
            (None, false)
        }
    };
    if let Some(request) = next {
        let reused = keep_alive;
        let next_socket = scope.root_addr(if reused {
            socket.get()
        } else {
            allocate_agent_socket()
        });
        if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
            agent
                .active_socket_handles
                .entry(key.to_string())
                .or_default()
                .push(next_socket.get());
        }
        if !reused {
            track_agent_socket(handle, next_socket.get());
        }
        if !reused && socket.get() != 0 {
            perry_ext_net::native_transport::destroy(handle_value(socket.get()));
        }
        sync_default_https_agent(handle);
        return Some((request, reused, next_socket.get()));
    }
    sync_default_https_agent(handle);
    if parked {
        perry_ext_net::native_transport::emit(handle_value(socket.get()), "free", &[]);
        emit_default_https_agent(
            handle,
            "free",
            handle_value(socket.get()),
            f64::from_bits(TAG_UNDEFINED),
        );
    } else if socket.get() != 0 {
        perry_ext_net::native_transport::destroy(handle_value(socket.get()));
    }
    None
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
        named.extend(
            agent
                .queued_requests
                .values()
                .flatten()
                .map(|&request| crate::client_payloads::handle_word(request)),
        );
        for sockets in agent
            .active_socket_handles
            .values_mut()
            .chain(agent.free_socket_handles.values_mut())
        {
            for socket in sockets {
                visitor.visit_i64_slot(socket);
            }
        }
        for value in [
            Some(&mut agent.agent_keep_alive_timeout_buffer),
            Some(&mut agent.default_port),
            Some(&mut agent.max_cached_sessions),
            agent.session_cache.as_mut(),
            agent.protocol.as_mut(),
        ]
        .into_iter()
        .flatten()
        {
            // The program may have stored a handle here, whose marking reads
            // this registry: a full mark visits it after the walk.
            if visitor.is_full_mark() {
                named.push(value.to_bits());
            } else {
                visitor.visit_nanbox_f64_slot(value);
            }
        }
        if agent.create_connection != 0 {
            visitor.visit_i64_slot(&mut agent.create_connection);
        }
        if agent.create_socket != 0 {
            visitor.visit_i64_slot(&mut agent.create_socket);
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
        agent.active_socket_handles.clear();
        agent.free_socket_handles.clear();
        agent.sockets.clear();
        agent.free_sockets.clear();
        agent.queued_requests.clear();
        agent.requests.clear();
        agent.create_connection = 0;
        agent.create_socket = 0;
        agent.agent_keep_alive_timeout_buffer = 1000.0;
        agent.default_port = 0.0;
        agent.max_cached_sessions = 0.0;
        agent.session_cache = None;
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
        let property =
            String::from_utf8_lossy(std::slice::from_raw_parts(property_ptr, property_len));
        match property.as_ref() {
            "createConnection" => {
                let raw = js_http_agent_create_connection(handle);
                f64::from_bits(perry_ffi::JsValue::from_object_ptr(raw as usize as *mut u8).bits())
            }
            "createSocket" => {
                let raw = js_http_agent_create_socket(handle);
                f64::from_bits(perry_ffi::JsValue::from_object_ptr(raw as usize as *mut u8).bits())
            }
            "keepSocketAlive" => bind_agent_method_value(handle, b"keepSocketAlive"),
            "reuseSocket" => bind_agent_method_value(handle, b"reuseSocket"),
            "getName" => bind_agent_method_value(handle, b"getName"),
            "destroy" => bind_agent_method_value(handle, b"destroy"),
            // #4904: data properties — Agents constructed through the dynamic
            // value path (`const { Agent } = require('http'); new Agent(...)`)
            // read these through handle property dispatch rather than the
            // class-filtered native rows.
            "maxSockets" => js_http_agent_max_sockets(handle),
            "maxFreeSockets" => js_http_agent_max_free_sockets(handle),
            "maxTotalSockets" => js_http_agent_max_total_sockets(handle),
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
            _ => f64::from_bits(TAG_UNDEFINED),
        }
    }
}

/// #4904: property writes on a dynamically-dispatched Agent —
/// `agent.maxSockets = 4` and the `agent.createConnection = fn`
/// monkeypatch pattern Node's own tests use. Returns 1 when claimed.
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
            "defaultPort" | "maxCachedSessions" | "_sessionCache" => {
                if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
                    *match property.as_ref() {
                        "defaultPort" => &mut agent.default_port,
                        "maxCachedSessions" => &mut agent.max_cached_sessions,
                        _ => agent.session_cache.insert(value),
                    } = plain_number(value);
                }
            }
            "createConnection" | "createSocket" => {
                let bits = value.to_bits();
                let ptr = if JsValue::from_bits(bits).is_pointer() {
                    (bits & PTR_MASK) as i64
                } else {
                    0
                };
                if property.as_ref() == "createConnection" {
                    js_http_agent_set_create_connection(handle, ptr);
                } else {
                    js_http_agent_set_create_socket(handle, ptr);
                }
            }
            _ => return 0,
        }
        1
    }
}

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
        match method.as_ref() {
            "getName" => {
                let ptr = js_http_agent_get_name(handle, arg(0));
                f64::from_bits(JsValue::from_string_ptr(ptr).bits())
            }
            "destroy" => handle_value(js_http_agent_destroy(handle)),
            "keepSocketAlive" | "reuseSocket" => handle_value(js_http_agent_noop_self(handle)),
            // Node's default implementation is `net.createConnection`. Keeping
            // this as a real socket factory matters when user code wraps the
            // method, inspects the options, and delegates with `.call(agent, ...)`.
            "createConnection" => {
                create_connection(is_https(handle), [arg(0), arg(1), arg(2), arg(3)])
            }
            name if is_https(handle) => {
                session_cache::call(handle_value(handle), name, [arg(0), arg(1)])
                    .unwrap_or(f64::from_bits(TAG_UNDEFINED))
            }
            _ => f64::from_bits(TAG_UNDEFINED),
        }
    }
}

unsafe fn create_connection(secure: bool, args: [f64; 4]) -> f64 {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let options = scope.root_nanbox(args[0]);
        let socket = if secure {
            perry_ext_net::js_tls_connect(args[0], args[1], args[2], args[3])
        } else {
            perry_ext_net::js_net_socket_connect(args[0], args[1], args[2])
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
            // Booleans first so `keepAlive: false` plus `maxSockets: -1`
            // still hits the maxSockets validator (test-suite expects the
            // RangeError to win).
            if let Some(v) = read_bool_field(options.get(), "keepAlive") {
                agent.keep_alive = v;
            }
            if let Some(v) = read_number_field(options.get(), "keepAliveMsecs") {
                if v.is_nan() || v < 0.0 {
                    throw_out_of_range("keepAliveMsecs", ">= 0", v);
                }
                agent.keep_alive_msecs = v;
            }
            agent.agent_keep_alive_timeout_buffer = normalize_agent_keep_alive_timeout_buffer(
                read_number_field(options.get(), "agentKeepAliveTimeoutBuffer"),
            );
            if let Some(v) = read_number_field(options.get(), "maxSockets") {
                if !(v.is_infinite() && v.is_sign_positive()) {
                    validate_positive("maxSockets", v);
                }
                agent.max_sockets = v;
            }
            if let Some(v) = read_number_field(options.get(), "maxFreeSockets") {
                if !(v.is_infinite() && v.is_sign_positive()) {
                    validate_positive("maxFreeSockets", v);
                }
                agent.max_free_sockets = v;
            }
            if let Some(v) = read_number_field(options.get(), "maxTotalSockets") {
                if !(v.is_infinite() && v.is_sign_positive()) {
                    validate_positive("maxTotalSockets", v);
                }
                agent.max_total_sockets = v;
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
            // createConnection / createSocket closure storage. GC-rooted via
            // `scan_agent_roots`. Invoking these on the request path needs
            // net.Socket bridging — tracked as a #2154 follow-up.
            let create_connection =
                scope.root_addr(read_closure_field(options.get(), "createConnection"));
            agent.create_socket = read_closure_field(options.get(), "createSocket");
            agent.create_connection = create_connection.get();
            agent.protocol = protocol.map(|protocol| protocol.get());
            if let Some(limit) = limit {
                agent.max_cached_sessions = limit.get();
            }
            if let Some(port) = default_port {
                agent.default_port = port.get();
            }
        }

        agent.tls_defaults.check_server_identity_callback = identity_check.get();
        register_handle(agent)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_agent_new(options_f64: f64) -> Handle {
    unsafe { agent_new_with_protocol(options_f64, "http:") }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_https_agent_new(options_f64: f64) -> Handle {
    unsafe { agent_new_with_protocol(options_f64, "https:") }
}

// ------------------------------------------------------------------
// `agent.getName([options])`
// ------------------------------------------------------------------
//
// PR #2259 brought https.Agent.getName parity (`lib/https.js` appends 20
// extension fields on top of the http base name). This module re-uses
// that logic via `parse_options_object` on a serde_json::Value so the
// truthy/defined coercion matches Node's `lib/_http_agent.js` +
// `lib/https.js` byte-for-byte (the `test-https-agent-getname.js`
// 20-colon empty-options string is the load-bearing fixture).

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_agent_get_name(
    handle: Handle,
    options_f64: f64,
) -> *mut StringHeader {
    unsafe { agent_name(is_https(handle), options_f64) }
}

unsafe fn agent_name(is_https: bool, options_f64: f64) -> *mut StringHeader {
    unsafe {
        let opts = crate::parse_options_object(options_f64);
        let mut name = build_http_agent_name(opts.as_ref());
        if is_https {
            append_https_agent_name_fields(&mut name, opts.as_ref());
            if let Some(identity) = parsed_pfx_identity(opts.as_ref(), options_f64) {
                name.push_str(":pfxid=");
                name.push_str(&identity);
            }
        }
        alloc_string(&name).as_raw()
    }
}

fn build_http_agent_name(opts: Option<&serde_json::Value>) -> String {
    let opts = match opts {
        Some(v) => v,
        None => return "localhost::".to_string(),
    };

    let host = opts
        .get("host")
        .and_then(|v| v.as_str())
        .unwrap_or("localhost");
    let port = opts
        .get("port")
        .map(|v| {
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_i64().map(|n| n.to_string()))
                .or_else(|| v.as_f64().map(|n| (n as i64).to_string()))
                .unwrap_or_default()
        })
        .unwrap_or_default();
    let local_address = opts
        .get("localAddress")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let mut name = format!("{}:{}:{}", host, port, local_address);

    // Per Node's `lib/_http_agent.js`: family is appended first when it
    // is exactly 4 or 6, then socketPath. Both are independent.
    if let Some(family) = opts.get("family") {
        let f = family.as_i64().unwrap_or(0);
        if f == 4 || f == 6 {
            name.push(':');
            name.push_str(&f.to_string());
        }
    }
    if let Some(socket_path) = opts.get("socketPath").and_then(|v| v.as_str()) {
        name.push(':');
        name.push_str(socket_path);
    }

    name
}

/// Append the 20 extension fields that `lib/https.js`'s Agent.getName
/// adds on top of the http parent. Each field has its own `:` separator
/// regardless of whether the value is present, so an Agent with no
/// options produces 20 trailing colons.
fn append_https_agent_name_fields(name: &mut String, opts: Option<&serde_json::Value>) {
    let opts = match opts {
        Some(v) => v,
        None => {
            for _ in 0..20 {
                name.push(':');
            }
            return;
        }
    };

    let host_str = opts.get("host").and_then(|v| v.as_str()).unwrap_or("");

    let push_truthy_string = |name: &mut String, field: &str| {
        name.push(':');
        if let Some(v) = opts.get(field) {
            if json_value_is_truthy(v) {
                name.push_str(&json_value_to_string(v));
            }
        }
    };
    let push_defined = |name: &mut String, field: &str| {
        name.push(':');
        if let Some(v) = opts.get(field) {
            if !v.is_null() {
                name.push_str(&json_value_to_string(v));
            }
        }
    };

    push_truthy_string(name, "ca");
    push_truthy_string(name, "cert");
    push_truthy_string(name, "clientCertEngine");
    push_truthy_string(name, "ciphers");
    push_truthy_string(name, "key");
    push_truthy_string(name, "pfx");
    push_defined(name, "rejectUnauthorized");

    // servername appears only when truthy AND distinct from host.
    name.push(':');
    if let Some(sn) = opts.get("servername") {
        if json_value_is_truthy(sn) {
            let sn_str = json_value_to_string(sn);
            if sn_str != host_str {
                name.push_str(&sn_str);
            }
        }
    }

    push_truthy_string(name, "minVersion");
    push_truthy_string(name, "maxVersion");
    push_truthy_string(name, "secureProtocol");
    push_truthy_string(name, "crl");
    push_defined(name, "honorCipherOrder");
    push_truthy_string(name, "ecdhCurve");
    push_truthy_string(name, "dhparam");
    push_defined(name, "secureOptions");
    push_truthy_string(name, "sessionIdContext");

    // sigalgs goes through JSON.stringify per Node.
    name.push(':');
    if let Some(v) = opts.get("sigalgs") {
        if json_value_is_truthy(v) {
            name.push_str(&serde_json::to_string(v).unwrap_or_default());
        }
    }

    push_truthy_string(name, "privateKeyIdentifier");
    push_truthy_string(name, "privateKeyEngine");
}

fn json_value_is_truthy(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Null => false,
        serde_json::Value::Bool(b) => *b,
        serde_json::Value::Number(n) => {
            n.as_f64().map(|f| f != 0.0 && !f.is_nan()).unwrap_or(false)
        }
        serde_json::Value::String(s) => !s.is_empty(),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => true,
    }
}

fn json_value_to_string(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(b) => {
            if *b {
                "true".to_string()
            } else {
                "false".to_string()
            }
        }
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(arr) => arr
            .iter()
            .map(json_value_to_string)
            .collect::<Vec<_>>()
            .join(","),
        serde_json::Value::Object(map) => {
            if let (Some(serde_json::Value::String(ty)), Some(serde_json::Value::Array(data))) =
                (map.get("type"), map.get("data"))
            {
                if ty == "Buffer" {
                    let bytes: Vec<u8> = data
                        .iter()
                        .filter_map(|el| el.as_u64().map(|n| n as u8))
                        .collect();
                    return String::from_utf8_lossy(&bytes).into_owned();
                }
            }
            "[object Object]".to_string()
        }
    }
}

// ------------------------------------------------------------------
// keepSocketAlive / reuseSocket — chainable no-ops (the transport owns the
// keep-alive pool, so there is no per-socket hook to forward to);
// destroy is real (closes the agent's idle connections below).
// ------------------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_noop_self(handle: Handle) -> Handle {
    unsafe {
        perry_ffi::warn_stub(
            c"http.Agent keepSocketAlive/reuseSocket",
            c"the client transport owns the keep-alive pool; per-socket hooks are no-ops",
            Some(c"#4917"),
        )
    };
    handle
}

/// `agent.destroy()` — flag the agent as destroyed (so the `destroyed`
/// getter returns true) and close its idle physical connections. Returns
/// the handle for chainability.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_destroy(handle: Handle) -> Handle {
    let sockets = get_handle_mut::<AgentHandle>(handle)
        .map(|agent| {
            agent.destroyed = true;
            let sockets: Vec<_> = agent
                .active_socket_handles
                .values()
                .chain(agent.free_socket_handles.values())
                .flatten()
                .copied()
                .collect();
            agent.sockets.clear();
            agent.free_sockets.clear();
            agent.active_socket_handles.clear();
            agent.free_socket_handles.clear();
            // Keep queued requests: the next released admission reconnects.
            sockets
        })
        .unwrap_or_default();
    let scope = perry_ffi::TransientRootScope::enter();
    let sockets = scope.root_addrs(&sockets);
    for socket in sockets {
        perry_ext_net::native_transport::destroy(handle_value(socket.get()));
    }
    sync_default_https_agent(handle);
    handle
}

fn agent_field<T, F>(handle: Handle, default: T, f: F) -> T
where
    F: FnOnce(&AgentHandle) -> T,
{
    get_handle_mut::<AgentHandle>(handle)
        .map(|a| f(a))
        .unwrap_or(default)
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
    agent_field(handle, 0usize, |agent| {
        agent
            .active_socket_handles
            .values()
            .map(Vec::len)
            .sum::<usize>()
            + agent
                .free_socket_handles
                .values()
                .map(Vec::len)
                .sum::<usize>()
    }) as f64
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

/// `agent.sockets` — per-origin arrays sized to the active connection count.
/// Returns a NaN-boxed object pointer (bits as f64). #2154 / #4975.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_sockets(handle: Handle) -> f64 {
    let sockets = agent_field(handle, HashMap::new(), |agent| {
        agent.active_socket_handles.clone()
    });
    handle_map_object_f64(&sockets)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_free_sockets(handle: Handle) -> f64 {
    let sockets = agent_field(handle, HashMap::new(), |agent| {
        agent.free_socket_handles.clone()
    });
    handle_map_object_f64(&sockets)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_requests(handle: Handle) -> f64 {
    let requests = agent_field(handle, HashMap::new(), |agent| {
        agent.queued_requests.clone()
    });
    handle_map_object_f64(&requests)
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
    if !(value.is_infinite() && value.is_sign_positive()) {
        validate_positive("maxSockets", value);
    }
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_sockets = value;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_max_free_sockets(handle: Handle, value: f64) {
    if !(value.is_infinite() && value.is_sign_positive()) {
        validate_positive("maxFreeSockets", value);
    }
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_free_sockets = value;
    }
    invalidate_agent_client(handle);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_max_total_sockets(handle: Handle, value: f64) {
    if !(value.is_infinite() && value.is_sign_positive()) {
        validate_positive("maxTotalSockets", value);
    }
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.max_total_sockets = value;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_keep_alive_msecs(handle: Handle, value: f64) {
    if value.is_nan() || value < 0.0 {
        throw_out_of_range("keepAliveMsecs", ">= 0", value);
    }
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.keep_alive_msecs = value;
    }
    invalidate_agent_client(handle);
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
    let on = value != 0.0 && !value.is_nan();
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.keep_alive = on;
    }
    invalidate_agent_client(handle);
}

// ------------------------------------------------------------------
// createConnection / createSocket closure storage
// ------------------------------------------------------------------
//
// Node's Agent lets the caller override how a fresh socket is produced
// (`agent.createConnection = fn`). Today's perry-ext-http doesn't wire
// the override into the request path — full happy-path interop needs a
// net.Socket-shaped JS object that http.ClientRequest can write to,
// which is tracked as a #2154 follow-up. But storing the closure means
// reading `agent.createConnection` round-trips to the same function
// (closes the `===` checks several Node tests do).

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_create_connection(handle: Handle, closure_ptr: i64) {
    ensure_gc_scanner_registered();
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.create_connection = closure_ptr;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_set_create_socket(handle: Handle, closure_ptr: i64) {
    ensure_gc_scanner_registered();
    if let Some(agent) = get_handle_mut::<AgentHandle>(handle) {
        agent.create_socket = closure_ptr;
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_create_connection(handle: Handle) -> i64 {
    let stored = agent_field(handle, 0i64, |a| a.create_connection);
    if stored != 0 {
        stored
    } else {
        bind_agent_method(handle, b"createConnection")
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_agent_create_socket(handle: Handle) -> i64 {
    let stored = agent_field(handle, 0i64, |a| a.create_socket);
    if stored != 0 {
        stored
    } else {
        bind_agent_method(handle, b"createSocket")
    }
}

/// #2154 — if this agent has a `createConnection` override, build the
/// connection-options object Node passes it (`{ host, port, path: null }`),
/// invoke the override **on the calling (main) thread** — JS closure calls
/// must run on the thread that owns the heap per the arena-safety rule — and return
/// the `net.Socket` handle id it produced. Returns `None` when no override
/// is set or the return value isn't a usable socket handle, so the caller
/// falls back to the default transport.
///
/// # Safety
///
/// Must be called on the main thread. `handle` must be a live AgentHandle.
pub(crate) unsafe fn try_create_connection_socket(
    handle: Handle,
    host: &str,
    port: u16,
) -> Option<i64> {
    unsafe {
        let cc = agent_field(handle, 0i64, |a| a.create_connection);
        if cc == 0 {
            return None;
        }
        invoke_create_connection_closure(cc, Some(handle), host, port)
    }
}

/// #10469 — invoke the request option's own `createConnection` override
/// (no explicit Agent involved, so there's no `AgentHandle` to pull
/// `keepAlive` defaults from — Node's own default Agent has `keepAlive:
/// false`, matched by `build_connect_options(None, ...)`).
pub(crate) unsafe fn try_request_create_connection_socket(
    closure_ptr: i64,
    host: &str,
    port: u16,
) -> Option<i64> {
    unsafe {
        if closure_ptr == 0 {
            return None;
        }
        invoke_create_connection_closure(closure_ptr, None, host, port)
    }
}

/// Shared tail of both `createConnection` invocation paths: root
/// `closure_ptr` *before* calling `build_connect_options` (it allocates —
/// without rooting first, a GC during that allocation could move the
/// closure out from under the raw `i64` copy, matching the ordering the
/// original #2154 code used), call it with `{ host, port, path: null,
/// keepAlive, keepAliveInitialDelay }`, and extract the `net.Socket` handle id it
/// returns. Main thread only — JS closure calls must not run on a tokio
/// worker.
unsafe fn invoke_create_connection_closure(
    closure_ptr: i64,
    agent_handle: Option<Handle>,
    host: &str,
    port: u16,
) -> Option<i64> {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let cc = scope.root_addr(closure_ptr);
        let options = scope.root_nanbox(build_connect_options(agent_handle, host, port));
        let closure = JsClosure::from_raw(cc.get() as *const RawClosureHeader);
        let ret = closure.call1(perry_ffi::JsThis::UNDEFINED, options.get());

        let owner = scope.root_nanbox(ret);
        perry_ext_net::native_transport::socket_link(owner.get()).ok()?;
        Some(JsValue::from_bits(owner.get().to_bits()).as_pointer::<u8>() as Handle)
    }
}

/// #2154 — the agent's `createSocket` override closure pointer (0 when no
/// override is set). Node's `Agent.prototype.addRequest` calls
/// `createSocket(req, options, cb)`; lib.rs prefers this over
/// `createConnection` on the request path when it's set.
pub(crate) fn create_socket_override(handle: Handle) -> i64 {
    agent_field(handle, 0i64, |a| a.create_socket)
}

/// Build the connection options handed to a `createConnection` /
/// `createSocket` override. Node also copies the Agent's TCP keep-alive
/// settings onto this object; wrappers commonly inspect those fields before
/// delegating to the original `createConnection` implementation.
/// Returns a NaN-boxed object pointer as `f64`, or NaN-boxed `undefined` on
/// allocation failure.
pub(crate) unsafe fn build_connect_options(handle: Option<Handle>, host: &str, port: u16) -> f64 {
    unsafe {
        let obj: *mut perry_ffi::ObjectHeader =
            perry_ffi::runtime_layouts::RECORD_F7_0::alloc_record();
        if obj.is_null() {
            return f64::from_bits(TAG_UNDEFINED);
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let obj = scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(obj as *mut u8).bits(),
        ));
        let host_s = alloc_string(host);
        perry_ffi::js_object_set_field(
            JsValue::from_bits(obj.get().to_bits()).as_pointer(),
            0,
            JsValue::from_string_ptr(host_s.as_raw()),
        );
        // A plain f64 number is its own NaN-box; reconstruct the JsValue from its
        // bits so the override reads `options.port` as a number.
        perry_ffi::js_object_set_field(
            JsValue::from_bits(obj.get().to_bits()).as_pointer(),
            1,
            JsValue::from_bits((port as f64).to_bits()),
        );
        // node's `path` here is the socket path (`socketPath`), never the request
        // path: a string makes `net.createConnection` dial an IPC endpoint.
        perry_ffi::js_object_set_field(
            JsValue::from_bits(obj.get().to_bits()).as_pointer(),
            2,
            JsValue::NULL,
        );
        let (keep_alive, keep_alive_msecs) = match handle {
            Some(h) => agent_field(h, (false, 1000.0), |agent| {
                (agent.keep_alive, agent.keep_alive_msecs)
            }),
            None => (false, 1000.0),
        };
        perry_ffi::js_object_set_field(
            JsValue::from_bits(obj.get().to_bits()).as_pointer(),
            3,
            JsValue::from_bits(bool_f64(keep_alive).to_bits()),
        );
        perry_ffi::js_object_set_field(
            JsValue::from_bits(obj.get().to_bits()).as_pointer(),
            4,
            JsValue::from_bits(keep_alive_msecs.to_bits()),
        );
        obj.get()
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
        assert_eq!(agent.keep_alive, false);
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
        validate_positive("maxSockets", 1.0);
        validate_positive("maxSockets", 64.0);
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
        drop_handle(handle);
    }

    #[test]
    fn max_sockets_queues_and_resumes_fifo() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        js_http_agent_set_max_sockets(handle, 1.0);
        let key = "localhost:8080:";

        let first_socket = match admit_request(handle, key, 101) {
            PoolAdmission::Active {
                reused: false,
                socket,
            } => socket,
            other => panic!("unexpected admission: {other:?}"),
        };
        assert_eq!(admit_request(handle, key, 102), PoolAdmission::Queued);
        let agent = get_handle::<AgentHandle>(handle).unwrap();
        assert_eq!(agent.sockets.get(key), Some(&1));
        assert_eq!(agent.requests.get(key), Some(&1));

        let second_socket = match release_request(handle, key, first_socket, false) {
            Some((102, false, socket)) => socket,
            other => panic!("unexpected release: {other:?}"),
        };
        let agent = get_handle::<AgentHandle>(handle).unwrap();
        assert_eq!(agent.sockets.get(key), Some(&1));
        assert!(!agent.requests.contains_key(key));

        assert_eq!(release_request(handle, key, second_socket, false), None);
        let agent = get_handle::<AgentHandle>(handle).unwrap();
        assert!(!agent.sockets.contains_key(key));
        drop_handle(handle);
    }

    fn assert_js_bool(value: f64, expected: bool) {
        let value = JsValue::from_bits(value.to_bits());
        assert!(value.is_bool(), "expected JS bool, got {:#x}", value.bits());
        assert_eq!(value.to_bool(), expected);
    }

    #[test]
    fn destroy_marks_destroyed() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        assert_js_bool(js_http_agent_destroyed(handle), false);
        let _ = js_http_agent_destroy(handle);
        assert_js_bool(js_http_agent_destroyed(handle), true);
        drop_handle(handle);
    }

    #[test]
    fn destroy_preserves_queued_requests_for_reconnect() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        js_http_agent_set_max_sockets(handle, 1.0);
        let key = "localhost:8080:";
        let first_socket = match admit_request(handle, key, 101) {
            PoolAdmission::Active {
                reused: false,
                socket,
            } => socket,
            other => panic!("unexpected admission: {other:?}"),
        };
        assert_eq!(admit_request(handle, key, 102), PoolAdmission::Queued);

        let _ = js_http_agent_destroy(handle);
        let agent = get_handle::<AgentHandle>(handle).unwrap();
        assert_eq!(agent.requests.get(key), Some(&1));
        assert_eq!(agent.queued_requests.get(key), Some(&vec![102]));
        assert!(matches!(
            release_request(handle, key, first_socket, false),
            Some((102, false, _))
        ));
        drop_handle(handle);
    }

    #[test]
    fn setters_apply_new_values() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        js_http_agent_set_max_sockets(handle, 4.0);
        assert_eq!(js_http_agent_max_sockets(handle), 4.0);
        js_http_agent_set_keep_alive(handle, 1.0);
        assert_js_bool(js_http_agent_keep_alive(handle), true);
        js_http_agent_set_keep_alive_timeout_buffer(handle, 250.0);
        assert_eq!(js_http_agent_keep_alive_timeout_buffer(handle), 250.0);
        drop_handle(handle);
    }

    /// Was `client_for_agent_memoizes`: there is no per-agent reqwest client
    /// to memoize any more. What that cache existed for — requests on one
    /// agent sharing a pool configured from its options, and a setter taking
    /// effect — is now the keep-alive policy read at each dispatch.
    #[test]
    fn client_for_agent_memoizes() {
        crate::test_runtime::initialize();
        let handle = unsafe { js_http_agent_new(f64::from_bits(TAG_UNDEFINED)) };
        assert_eq!(agent_pool_config(handle), Some((false, 256.0, 1000.0)));
        js_http_agent_set_keep_alive(handle, 1.0);
        js_http_agent_set_max_free_sockets(handle, 3.0);
        assert_eq!(agent_pool_config(handle), Some((true, 3.0, 1000.0)));
        drop_handle(handle);
        assert_eq!(agent_pool_config(handle), None);
    }
}
