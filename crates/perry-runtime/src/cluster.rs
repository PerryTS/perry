//! `node:cluster` primary lifecycle + worker port sharing.
//!
//! Builds on the existing `child_process.fork()` IPC reactor. The primary
//! tracks settings and Worker handles; workers share a listening port via
//! SO_REUSEPORT (#4914): perry-ext-http's `cluster_bind` sets it when
//! `NODE_UNIQUE_ID` marks the process as a cluster worker, and reports the bound address to the primary over the
//! fork IPC channel (`{cmd:"NODE_CLUSTER", act:"listening"}`) so
//! `cluster.on('listening')` fires Node-style. Kernel SO_REUSEPORT balancing
//! is effectively `SCHED_NONE`; true round-robin fd-passing (`SCHED_RR`) and
//! the primary-coordinated shared ephemeral port for `listen(0)` are tracked
//! in #4962.

#[cfg(any(unix, windows))]
pub(crate) mod listen_index;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::array::ArrayHeader;
use crate::closure::{ClosureHeader, js_closure_get_capture_f64};
use crate::object::{
    ObjectHeader, js_object_alloc, js_object_delete_field, js_object_get_field_by_name_f64,
    js_object_keys, js_object_set_field_by_name,
};
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::JSValue;

const TAG_UNDEFINED_F64: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);
const TAG_TRUE_F64: f64 = f64::from_bits(crate::value::TAG_TRUE);
const TAG_FALSE_F64: f64 = f64::from_bits(crate::value::TAG_FALSE);
const CLUSTER_SHAPE_ID: u32 = 0x7FFF_FC80;

#[derive(Default)]
struct ClusterState {
    // The primary freezes its scheduling policy on the first setupPrimary.
    primary_policy: Option<i32>,
    default_policy: i32,
    next_worker_id: u32,
    settings_bits: u64,
    workers_bits: u64,
    self_worker_bits: u64,
    worker_bits_by_id: Vec<(u32, u64)>,
    disconnect_callbacks: Vec<u64>,
}

impl ClusterState {
    fn new() -> Self {
        Self {
            next_worker_id: 1,
            default_policy: match crate::agent_state::env::std_var("NODE_CLUSTER_SCHED_POLICY")
                .as_deref()
            {
                Ok("rr") => 2,
                Ok("none") => 1,
                _ if cfg!(windows) => 1,
                _ => 2,
            },
            ..Self::default()
        }
    }
}

thread_local! {
    static CLUSTER_STATE: RefCell<ClusterState> = RefCell::new(ClusterState::new());
    // The mutable-root scanner registry is thread-local, so this latch must be too.
    static CLUSTER_GC_REGISTERED: Cell<bool> = const { Cell::new(false) };
}

static CLUSTER_WORKER_ID: OnceLock<Option<String>> = OnceLock::new();

fn cluster_worker_id() -> Option<&'static str> {
    CLUSTER_WORKER_ID
        .get_or_init(|| {
            let id = crate::agent_state::env::std_var("NODE_UNIQUE_ID")
                .ok()
                .filter(|value| !value.is_empty());
            if id.is_some() {
                crate::agent_state::env::std_remove_var("NODE_UNIQUE_ID");
            }
            id
        })
        .as_deref()
}

fn empty_object_value() -> f64 {
    let obj = crate::realm_decl! { birth js_object_alloc(0, 0); realm { "node:cluster.default._events", kind = namespace, members = { }; } };
    f64::from_bits(JSValue::object_ptr(obj as *mut u8).bits())
}

/// True when this process was `cluster.fork()`ed — Node's convention is a
/// non-empty `NODE_UNIQUE_ID` in the worker's environment.
pub fn is_cluster_worker() -> bool {
    // A worker_thread has its own module instance and no fork IPC channel.
    // Only the child process's JS agent owns the cluster child module.
    cluster_worker_id().is_some() && !crate::process::worker_restrictions::in_node_worker()
}

/// Stable cross-crate worker check for the separately linked HTTP/Fastify
/// adapters. The runtime consumes `NODE_UNIQUE_ID` during cluster bootstrap,
/// so adapters must query this cached state instead of rereading the env var.
#[unsafe(no_mangle)]
pub extern "C" fn perry_cluster_is_worker() -> i32 {
    is_cluster_worker() as i32
}

/// Worker-side: report a successful `server.listen()` bind to the primary
/// over the fork IPC channel so it can emit `cluster.on('listening')`
/// (#4914). No-op outside cluster workers or when the channel is gone.
/// `#[unsafe(no_mangle)]` because the HTTP/HTTPS/HTTP2 listen sites live in
/// `perry-ext-http`. The C ABI remains the stable interface used by the
/// HTTP listen sites and perry-ffi helpers.
#[unsafe(no_mangle)]
pub extern "C" fn perry_cluster_worker_listening(
    addr_ptr: *const u8,
    addr_len: u32,
    port: i32,
    address_type: i32,
) {
    if !is_cluster_worker() {
        return;
    }
    let address = if addr_ptr.is_null() || addr_len == 0 {
        String::new()
    } else {
        unsafe {
            String::from_utf8_lossy(std::slice::from_raw_parts(addr_ptr, addr_len as usize))
                .into_owned()
        }
    };
    let json = format!(
        "{{\"cmd\":\"NODE_CLUSTER\",\"act\":\"listening\",\"address\":\"{}\",\"port\":{},\"addressType\":{}}}",
        address.replace('\\', "\\\\").replace('"', "\\\""),
        port,
        address_type
    );
    crate::process::ipc::process_ipc_send_raw_json(&json);
}

pub fn cluster_property(property: &str) -> Option<f64> {
    ensure_cluster_runtime();

    let is_worker = is_cluster_worker();

    if is_worker {
        match property {
            "isPrimary" | "isMaster" => return Some(TAG_FALSE_F64),
            "isWorker" => return Some(TAG_TRUE_F64),
            "worker" => return Some(self_worker_value()),
            "workers" | "settings" => return Some(TAG_UNDEFINED_F64),
            _ => {}
        }
    }

    match property {
        "isPrimary" | "isMaster" => Some(TAG_TRUE_F64),
        "isWorker" => Some(TAG_FALSE_F64),
        "worker" => Some(TAG_UNDEFINED_F64),
        "workers" => Some(workers_value()),
        "settings" => Some(settings_value()),
        "schedulingPolicy" => {
            Some(CLUSTER_STATE.with(|state| state.borrow().default_policy as f64))
        }
        "SCHED_RR" => Some(2.0),
        "SCHED_NONE" => Some(1.0),
        "_events" => Some(empty_object_value()),
        "_eventsCount" => Some(0.0),
        "_maxListeners" => Some(TAG_UNDEFINED_F64),
        "on" | "addListener" => Some(TAG_UNDEFINED_F64),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// node:cluster default-import EventEmitter (#3687)
//
// In Node, `node:cluster` is a singleton EventEmitter, so the *default* import
// (`import cluster from "node:cluster"`) exposes `on`/`once`/`emit`/… while the
// *namespace* import (`import * as cluster`) does not (those live on
// EventEmitter.prototype, not as named module exports). Perry models the
// default import as a distinct `cluster.default` native-module namespace whose
// EventEmitter method reads resolve here; the namespace import keeps the
// `undefined` shape via `cluster_property`. The module-level emitter also
// receives the primary-side worker lifecycle events implemented below.
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct ClusterListener {
    callback_bits: u64,
    once: bool,
}

struct ClusterEmitter {
    events: HashMap<String, Vec<ClusterListener>>,
    order: Vec<String>,
    max_listeners: f64,
}

impl Default for ClusterEmitter {
    fn default() -> Self {
        Self {
            events: HashMap::new(),
            order: Vec::new(),
            max_listeners: 10.0,
        }
    }
}

thread_local! {
    static CLUSTER_EMITTER: RefCell<ClusterEmitter> = RefCell::new(ClusterEmitter::default());
}

/// [`cluster_default_value`] for the generic native-module paths
/// (`cjs_default_export_value`), which every program links: a slot that
/// `js_nm_install_cluster` fills, so the cluster default export (an
/// EventEmitter) is linked only with the cluster module. Empty, it fails
/// loudly instead of building a cluster object without its prototype.
static DEFAULT_VALUE: crate::feature_hooks::Hook<fn() -> f64> = crate::feature_hooks::Hook::empty();

pub(crate) fn install_default_value() {
    DEFAULT_VALUE.set(cluster_default_value);
}

#[inline(never)]
pub(crate) fn cluster_default_value_installed() -> f64 {
    DEFAULT_VALUE
        .get()
        .expect("the cluster default export in a program compiled without the cluster module")()
}

/// The `cluster.default` namespace object — the value bound by
/// `import cluster from "node:cluster"`. Cached (see
/// `should_cache_native_module_namespace`), so EventEmitter methods can return
/// it for `cluster.on(...) === cluster` chaining.
pub(crate) fn cluster_default_value() -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let cluster = scope.root_nanbox_f64(crate::object::js_create_native_module_namespace(
        b"cluster.default".as_ptr(),
        "cluster.default".len(),
    ));
    // The export declaration owns EventEmitter and its statics (no events
    // attach hook is installed by a cluster-only program).
    let event_emitter = scope.root_nanbox_f64(crate::node_stream::event_emitter_constructor_value(
        "EventEmitter",
    ));
    if let Some(event_emitter_proto) =
        crate::object::ordinary_function_prototype_value_for_read(event_emitter.get_nanbox_f64())
    {
        let event_emitter_proto = scope.root_nanbox_f64(event_emitter_proto);
        let cluster_addr = (cluster.get_nanbox_u64() & crate::value::POINTER_MASK) as usize;
        let proto_bits = event_emitter_proto.get_nanbox_u64();
        if crate::object::prototype_chain::object_static_prototype(cluster_addr) != Some(proto_bits)
        {
            crate::object::prototype_chain::object_set_static_prototype(cluster_addr, proto_bits);
        }
    }
    cluster.get_nanbox_f64()
}

#[cfg(test)]
mod cluster_default_prototype_tests {
    use super::*;

    #[test]
    fn default_export_inherits_from_event_emitter() {
        let scope = crate::gc::RuntimeHandleScope::new();
        let cluster = scope.root_nanbox_f64(cluster_default_value());
        let event_emitter = scope.root_nanbox_f64(
            crate::object::bound_native_callable_export_value("events", "EventEmitter"),
        );
        let expected = crate::object::ordinary_function_prototype_value_for_read(
            event_emitter.get_nanbox_f64(),
        )
        .expect("EventEmitter must expose a prototype object");

        assert_eq!(
            crate::object::js_object_get_prototype_of(cluster.get_nanbox_f64()).to_bits(),
            expected.to_bits(),
        );
    }
}

fn cluster_emitter_event_name(event: f64) -> Option<String> {
    let jv = JSValue::from_bits(event.to_bits());
    if jv.is_string() || jv.is_short_string() {
        return value_to_string(event);
    }
    // Non-string event names follow EventEmitter ToString semantics.
    let coerced = crate::value::js_jsvalue_to_string(event);
    if coerced.is_null() {
        return None;
    }
    value_to_string(f64::from_bits(JSValue::string_ptr(coerced).bits()))
}

fn cluster_register_listener(event: f64, listener: f64, once: bool, prepend: bool) -> f64 {
    crate::validators::validate_function(listener, "listener");
    if let Some(name) = cluster_emitter_event_name(event) {
        CLUSTER_EMITTER.with(|emitter| {
            let mut emitter = emitter.borrow_mut();
            if !emitter.order.iter().any(|n| n == &name) {
                emitter.order.push(name.clone());
            }
            let entry = ClusterListener {
                callback_bits: listener.to_bits(),
                once,
            };
            let listeners = emitter.events.entry(name).or_default();
            if prepend {
                listeners.insert(0, entry);
            } else {
                listeners.push(entry);
            }
        });
    }
    cluster_default_value()
}

pub(crate) fn cluster_emit_event(event: &str, args: &[f64]) -> bool {
    let listeners = CLUSTER_EMITTER.with(|emitter| {
        let mut emitter = emitter.borrow_mut();
        let Some(listeners) = emitter.events.get_mut(event) else {
            return Vec::new();
        };
        let snapshot = listeners.clone();
        if snapshot.iter().any(|l| l.once) {
            listeners.retain(|l| !l.once);
            if listeners.is_empty() {
                emitter.events.remove(event);
                emitter.order.retain(|n| n != event);
            }
        }
        snapshot
    });
    if listeners.is_empty() {
        return false;
    }
    // The registry may no longer name these, and each call can collect.
    let _held = crate::gc::PinnedValues::new(
        listeners
            .iter()
            .map(|listener| f64::from_bits(listener.callback_bits)),
    );
    for listener in listeners {
        let cb = f64::from_bits(listener.callback_bits);
        unsafe {
            let _ = crate::closure::native_call_value_this(
                cb,
                crate::closure::JsThis::from_f64(cluster_default_value()),
                args.as_ptr(),
                args.len(),
            );
        }
    }
    true
}

fn cluster_emitter_scan(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CLUSTER_EMITTER.with(|emitter| {
        let mut emitter = emitter.borrow_mut();
        for listeners in emitter.events.values_mut() {
            for listener in listeners {
                visitor.visit_nanbox_u64_slot(&mut listener.callback_bits);
            }
        }
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_on(event: f64, listener: f64) -> f64 {
    ensure_cluster_runtime();
    cluster_register_listener(event, listener, false, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_once(event: f64, listener: f64) -> f64 {
    ensure_cluster_runtime();
    cluster_register_listener(event, listener, true, false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_prepend_listener(event: f64, listener: f64) -> f64 {
    ensure_cluster_runtime();
    cluster_register_listener(event, listener, false, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_prepend_once_listener(event: f64, listener: f64) -> f64 {
    ensure_cluster_runtime();
    cluster_register_listener(event, listener, true, true)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_emit(event: f64, args: *const ArrayHeader) -> f64 {
    ensure_cluster_runtime();
    let Some(name) = cluster_emitter_event_name(event) else {
        return TAG_FALSE_F64;
    };
    let values = if args.is_null() {
        crate::gc::HeldValues::new()
    } else {
        let len = crate::array::js_array_length(args);
        let mut out = crate::gc::HeldValues::with_capacity(len as usize);
        for i in 0..len {
            out.push(crate::array::js_array_get_f64(args, i));
        }
        out
    };
    if cluster_emit_event(&name, &values) {
        TAG_TRUE_F64
    } else {
        TAG_FALSE_F64
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_event_names() -> f64 {
    ensure_cluster_runtime();
    let names = CLUSTER_EMITTER.with(|emitter| {
        let emitter = emitter.borrow();
        emitter
            .order
            .iter()
            .filter(|n| emitter.events.get(*n).is_some_and(|l| !l.is_empty()))
            .cloned()
            .collect::<Vec<_>>()
    });
    let mut arr = crate::array::js_array_alloc(names.len() as u32);
    for name in names {
        arr = crate::array::js_array_push(arr, JSValue::string_ptr(str_key(name.as_bytes())));
    }
    box_ptr(arr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_listeners(event: f64) -> f64 {
    ensure_cluster_runtime();
    let Some(name) = cluster_emitter_event_name(event) else {
        return alloc_array_value(0);
    };
    let callbacks = CLUSTER_EMITTER.with(|emitter| {
        emitter
            .borrow()
            .events
            .get(&name)
            .map(|listeners| {
                listeners
                    .iter()
                    .map(|listener| listener.callback_bits)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    });
    let mut arr = crate::array::js_array_alloc(callbacks.len() as u32);
    for bits in callbacks {
        arr = crate::array::js_array_push_f64(arr, f64::from_bits(bits));
    }
    box_ptr(arr as *const u8)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_raw_listeners(event: f64) -> f64 {
    // Perry stores once listeners directly and removes them before dispatch,
    // so the raw and unwrapped listener arrays carry the same callable values.
    js_cluster_listeners(event)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_set_max_listeners(value: f64) -> f64 {
    ensure_cluster_runtime();
    let validated = crate::node_stream::validate_max_listeners(value);
    CLUSTER_EMITTER.with(|emitter| emitter.borrow_mut().max_listeners = validated);
    cluster_default_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_get_max_listeners() -> f64 {
    ensure_cluster_runtime();
    CLUSTER_EMITTER.with(|emitter| emitter.borrow().max_listeners)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_listener_count(event: f64, listener: f64) -> f64 {
    ensure_cluster_runtime();
    let Some(name) = cluster_emitter_event_name(event) else {
        return 0.0;
    };
    let listener_value = JSValue::from_bits(listener.to_bits());
    let filter_listener = !listener_value.is_undefined() && !listener_value.is_null();
    CLUSTER_EMITTER.with(|emitter| {
        emitter
            .borrow()
            .events
            .get(&name)
            .map(|listeners| {
                if filter_listener {
                    let bits = listener.to_bits();
                    listeners
                        .iter()
                        .filter(|entry| entry.callback_bits == bits)
                        .count() as f64
                } else {
                    listeners.len() as f64
                }
            })
            .unwrap_or(0.0)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_remove_listener(event: f64, listener: f64) -> f64 {
    ensure_cluster_runtime();
    crate::validators::validate_function(listener, "listener");
    if let Some(name) = cluster_emitter_event_name(event) {
        let bits = listener.to_bits();
        CLUSTER_EMITTER.with(|emitter| {
            let mut emitter = emitter.borrow_mut();
            if let Some(listeners) = emitter.events.get_mut(&name) {
                if let Some(pos) = listeners.iter().rposition(|l| l.callback_bits == bits) {
                    listeners.remove(pos);
                }
                if listeners.is_empty() {
                    emitter.events.remove(&name);
                    emitter.order.retain(|n| n != &name);
                }
            }
        });
    }
    cluster_default_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_remove_all_listeners(event: f64, has_event: i32) -> f64 {
    ensure_cluster_runtime();
    let target = if has_event != 0 {
        cluster_emitter_event_name(event)
    } else {
        None
    };
    CLUSTER_EMITTER.with(|emitter| {
        let mut emitter = emitter.borrow_mut();
        match target {
            Some(name) => {
                emitter.events.remove(&name);
                emitter.order.retain(|n| n != &name);
            }
            None => {
                emitter.events.clear();
                emitter.order.clear();
            }
        }
    });
    cluster_default_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_remove_all_listeners_args(args: *const ArrayHeader) -> f64 {
    let has_event = !args.is_null() && crate::array::js_array_length(args) > 0;
    let event = if has_event {
        crate::array::js_array_get_f64(args, 0)
    } else {
        TAG_UNDEFINED_F64
    };
    js_cluster_remove_all_listeners(event, has_event as i32)
}

// The settings are copied and coerced by code the declaration does not spell
// out. Each call has the event loop report the merged settings to the
// `setup` listeners (`defer_cluster_setup_event`), with the cluster as
// `this` and not through a program `emit`, as `fork` below.
crate::realm_decl! { "node:cluster.setupMaster", effects = { escapes(arg(0)); calls(native("node:events.EventEmitter.prototype.emit"), this = namespace("node:cluster.default"), args = [str("setup"), unknown], throws = host); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_setup_primary(settings: f64) -> f64 {
    ensure_cluster_runtime();
    apply_setup_primary(settings);
    TAG_UNDEFINED_F64
}

// R-HELD: the runtime calls the cluster listeners for this worker later,
// from the event loop (`cluster_internal_message`, the deferred `fork` and
// `setup` events: `fork`, `setup`, `online`, `listening`, `message`,
// `disconnect`, `exit`), with the cluster as `this` and the worker and the
// address, code or message as arguments. It does not go through a program
// `emit`, so the call is the intrinsic one. The env values and the settings
// are coerced to strings by code the declaration does not spell out (the
// settings come from setupPrimary, whose argument escapes).
crate::realm_decl! { "node:cluster.fork", effects = { escapes(arg(0)); calls(native("node:events.EventEmitter.prototype.emit"), this = namespace("node:cluster.default"), args = [prim(str), unknown, unknown, unknown], throws = host); returns(unknown) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_fork(env: f64) -> f64 {
    ensure_cluster_runtime();
    // The setup, every settings Get (a getter), the validators, the option
    // bag and the worker's decoration allocate or run user code: the env, the
    // settings, the module, the args, the options and the worker are rooted
    // and read back from their roots at each use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let env = scope.root_nanbox_f64(env);

    // node's fork() always calls setupPrimary(): the first call applies the
    // default settings, every later one only emits `setup` again (one tick).
    let needs_setup = CLUSTER_STATE.with(|state| state.borrow().primary_policy.is_none());
    if needs_setup {
        apply_setup_primary(TAG_UNDEFINED_F64);
    } else {
        defer_cluster_setup_event(settings_value());
    }

    let settings = scope.root_nanbox_f64(settings_value());
    let module = scope.root_nanbox_f64(get_field(settings.get_nanbox_f64(), b"exec"));
    if crate::value::JSValue::from_bits(module.get_nanbox_u64()).is_undefined() {
        return TAG_UNDEFINED_F64;
    }

    let args = scope.root_nanbox_f64(get_field(settings.get_nanbox_f64(), b"args"));
    unsafe {
        crate::child_process::js_child_process_validate_command(
            module.get_nanbox_f64(),
            b"exec".as_ptr(),
            4,
        );
    }
    crate::child_process::js_child_process_validate_args(args.get_nanbox_f64());
    let opts = scope
        .root_nanbox_f64(box_ptr(
            build_fork_options(settings.get_nanbox_f64(), env.get_nanbox_f64()) as *const u8,
        ));
    crate::child_process::js_child_process_validate_options(opts.get_nanbox_f64(), 0, 1);
    // The heap copy of an inline module string allocates: nothing is read
    // between it and the fork entry, which copies the string out first.
    let module_ptr = crate::string::js_string_materialize_to_heap(module.get_nanbox_f64()) as i64;
    let worker = scope.root_nanbox_f64(crate::child_process::fork::js_child_process_fork(
        module_ptr,
        args.get_nanbox_f64(),
        opts.get_nanbox_f64(),
    ));
    if object_ptr(worker.get_nanbox_f64()).is_none() {
        return worker.get_nanbox_f64();
    }

    let id = CLUSTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        let id = state.next_worker_id;
        state.next_worker_id = state.next_worker_id.saturating_add(1).max(1);
        id
    });

    decorate_worker(worker.get_nanbox_f64(), id);
    register_worker(id, worker.get_nanbox_f64());
    defer_cluster_fork_event(worker.get_nanbox_f64());
    worker.get_nanbox_f64()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_cluster_disconnect(callback: f64) -> f64 {
    ensure_cluster_runtime();

    if is_closure_value(callback) {
        CLUSTER_STATE.with(|state| {
            state
                .borrow_mut()
                .disconnect_callbacks
                .push(callback.to_bits());
        });
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let workers = CLUSTER_STATE.with(|state| {
        state
            .borrow()
            .worker_bits_by_id
            .iter()
            .map(|&(_, bits)| scope.root_nanbox_u64(bits))
            .collect::<crate::gc::RootedSlice>()
    });
    for worker in workers.iter() {
        // Worker.prototype owns disconnect. Its receiver identifies the IPC channel.
        unsafe {
            crate::runtime_state_key!(b"disconnect").call_value(
                worker.get_nanbox_f64(),
                std::ptr::null(),
                0,
            );
        }
    }

    drain_disconnect_callbacks_if_idle();
    TAG_UNDEFINED_F64
}

fn ensure_cluster_runtime() {
    CLUSTER_GC_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        crate::gc::gc_register_mutable_root_scanner_named("node_cluster", cluster_root_scanner);
        registered.set(true);
    });
}

fn cluster_root_scanner(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CLUSTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        visitor.visit_nanbox_u64_slot(&mut state.settings_bits);
        visitor.visit_nanbox_u64_slot(&mut state.workers_bits);
        visitor.visit_nanbox_u64_slot(&mut state.self_worker_bits);
        for (_, bits) in &mut state.worker_bits_by_id {
            visitor.visit_nanbox_u64_slot(bits);
        }
        for bits in &mut state.disconnect_callbacks {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
    cluster_emitter_scan(visitor);
}

/// The cluster bodies' infos, one per body (each is allocated from several
/// places).
mod infos {
    use super::*;
    use crate::closure::{ClosureHeader, JsFunctionInfo};
    use crate::codegen_abi::{JsBody0, JsBody1, JsBody2};
    pub(super) static CLUSTER_INTERNAL_ONLINE: JsFunctionInfo =
        JsFunctionInfo::of(cluster_internal_online as JsBody0<ClosureHeader>).with_declared(0);
    pub(super) static CLUSTER_INTERNAL_DISCONNECT: JsFunctionInfo =
        JsFunctionInfo::of(cluster_internal_disconnect as JsBody0<ClosureHeader>).with_declared(0);
    pub(super) static CLUSTER_INTERNAL_EXIT: JsFunctionInfo =
        JsFunctionInfo::of(cluster_internal_exit as JsBody2<ClosureHeader>).with_declared(2);
    crate::realm_decl! { info crate::fn_info!(export static pub(super) CLUSTER_WORKER_SEND = crate::cluster::cluster_worker_send, 4; with_declared(4), with_length(0)); realm { "node:cluster.Worker.prototype.send", constructible = true; } }
    crate::realm_decl! { info crate::fn_info!(export static pub(super) CLUSTER_WORKER_KILL = crate::cluster::cluster_worker_kill, 1; with_declared(1), with_length(0)); realm { "node:cluster.Worker.prototype.kill", constructible = true; } }
    crate::realm_decl! { info crate::fn_info!(export static pub(super) CLUSTER_WORKER_DESTROY = crate::cluster::cluster_worker_destroy, 1; with_declared(1), with_length(1)); realm { "node:cluster.Worker.prototype.destroy", constructible = true; } }
    crate::realm_decl! { info crate::fn_info!(export static pub(super) CLUSTER_WORKER_DISCONNECT = crate::cluster::cluster_worker_disconnect, 0; with_declared(0), with_length(0)); realm { "node:cluster.Worker.prototype.disconnect", constructible = true; } }
    crate::realm_decl! { info crate::fn_info!(export static pub(super) CLUSTER_WORKER_IS_CONNECTED = crate::cluster::cluster_worker_is_connected, 0; with_declared(0), with_length(0)); realm { "node:cluster.Worker.prototype.isConnected", constructible = true; } }
    crate::realm_decl! { info crate::fn_info!(export static pub(super) CLUSTER_WORKER_IS_DEAD = crate::cluster::cluster_worker_is_dead, 0; with_declared(0), with_length(0)); realm { "node:cluster.Worker.prototype.isDead", constructible = true; } }
    pub(super) static CLUSTER_SETUP_EMIT_THUNK: JsFunctionInfo =
        JsFunctionInfo::of(cluster_setup_emit_thunk as JsBody0<ClosureHeader>)
            .with_declared(0)
            .with_length(0);
    pub(super) static CLUSTER_FORK_EMIT_THUNK: JsFunctionInfo =
        JsFunctionInfo::of(cluster_fork_emit_thunk as JsBody0<ClosureHeader>)
            .with_declared(0)
            .with_length(0);
    pub(super) static CLUSTER_CALLBACK_THUNK: JsFunctionInfo =
        JsFunctionInfo::of(cluster_callback_thunk as JsBody0<ClosureHeader>)
            .with_declared(0)
            .with_length(0);
    pub(super) static CLUSTER_DISCONNECT_EMIT_THUNK: JsFunctionInfo =
        JsFunctionInfo::of(cluster_disconnect_emit_thunk as JsBody0<ClosureHeader>)
            .with_declared(0)
            .with_length(0);
    pub(super) static CLUSTER_EXIT_EMIT_THUNK: JsFunctionInfo =
        JsFunctionInfo::of(cluster_exit_emit_thunk as JsBody0<ClosureHeader>)
            .with_declared(0)
            .with_length(0);
    pub(super) static CLUSTER_INTERNAL_MESSAGE: JsFunctionInfo =
        JsFunctionInfo::of(cluster_internal_message as JsBody1<ClosureHeader>)
            .with_declared(1)
            .with_length(1);
}

pub(crate) fn ensure_worker_constructor(value: f64) -> f64 {
    let raw = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    if raw == 0 || !crate::closure::is_closure_ptr(raw) {
        return value;
    }
    let existing = crate::closure::closure_get_dynamic_prop(raw, "prototype");
    if object_ptr(existing).is_some() {
        return value;
    }

    ensure_cluster_runtime();
    let proto = crate::realm_decl! { birth js_object_alloc(0, 7); realm { "node:cluster.Worker.prototype", extends = "node:events.EventEmitter.prototype", members = { constructor; send; kill; destroy; disconnect; isConnected; isDead; }; } };
    let proto_value = box_ptr(proto as *const u8);
    set_field(proto_value, b"constructor", value);
    crate::object::set_builtin_property_attrs(
        proto as usize,
        "constructor".to_string(),
        crate::object::PropertyAttrs::new(true, false, true),
    );
    for (name, func, length) in [
        ("send", &infos::CLUSTER_WORKER_SEND, 0),
        ("kill", &infos::CLUSTER_WORKER_KILL, 0),
        ("destroy", &infos::CLUSTER_WORKER_DESTROY, 1),
        ("disconnect", &infos::CLUSTER_WORKER_DISCONNECT, 0),
        ("isConnected", &infos::CLUSTER_WORKER_IS_CONNECTED, 0),
        ("isDead", &infos::CLUSTER_WORKER_IS_DEAD, 0),
    ] {
        let method = crate::closure::js_closure_alloc(func, 0);
        crate::object::set_bound_native_closure_name(method, name);
        crate::object::set_builtin_closure_length(method as usize, length);
        set_field(proto_value, name.as_bytes(), box_ptr(method as *const u8));
        crate::object::set_builtin_property_attrs(
            proto as usize,
            name.to_string(),
            crate::object::PropertyAttrs::new(true, false, true),
        );
    }

    // The export declaration owns EventEmitter and its statics (no events
    // attach hook is installed by a cluster-only program).
    let event_emitter = crate::node_stream::event_emitter_constructor_value("EventEmitter");
    let event_emitter_proto = crate::object::ensure_function_prototype_object(event_emitter);
    if !event_emitter_proto.is_null() {
        crate::object::prototype_chain::object_set_static_prototype(
            proto as usize,
            box_ptr(event_emitter_proto as *const u8).to_bits(),
        );
    }

    crate::closure::closure_set_dynamic_prop(raw, "prototype", proto_value);
    crate::object::set_builtin_property_attrs(
        raw,
        "prototype".to_string(),
        crate::object::PropertyAttrs::new(true, false, false),
    );
    value
}

fn worker_prototype_value() -> f64 {
    let constructor = crate::object::bound_native_callable_export_value("cluster", "Worker");
    let constructor = ensure_worker_constructor(constructor);
    let raw = (constructor.to_bits() & crate::value::POINTER_MASK) as usize;
    crate::closure::closure_get_dynamic_prop(raw, "prototype")
}

pub extern "C" fn js_cluster_worker_new(options: f64) -> f64 {
    ensure_cluster_runtime();
    let worker = alloc_object_value(4);
    set_field(worker, b"__clusterWorker", TAG_TRUE_F64);
    let id = get_field(options, b"id");
    let state = get_field(options, b"state");
    let process = get_field(options, b"process");
    set_field(
        worker,
        b"id",
        if JSValue::from_bits(id.to_bits()).is_undefined() {
            0.0
        } else {
            id
        },
    );
    set_field(
        worker,
        b"state",
        if JSValue::from_bits(state.to_bits()).is_undefined() {
            box_string("none")
        } else {
            state
        },
    );
    if !JSValue::from_bits(process.to_bits()).is_undefined() {
        set_field(worker, b"process", process);
    }
    if let (Some(obj), Some(proto)) = (object_ptr(worker), object_ptr(worker_prototype_value())) {
        crate::object::prototype_chain::object_set_static_prototype(
            obj as usize,
            box_ptr(proto as *const u8).to_bits(),
        );
    }
    worker
}

pub(crate) fn is_worker_instance_value(value: f64) -> bool {
    get_field(value, b"__clusterWorker").to_bits() == TAG_TRUE_F64.to_bits()
}

extern "C" fn cluster_worker_send(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    message: f64,
    a2: f64,
    a3: f64,
    a4: f64,
) -> f64 {
    if is_self_worker_value(this.as_f64()) {
        return crate::process::process_ipc_send_call(message, a2, a3, a4);
    }
    crate::child_process::cp_method_send(std::ptr::null(), this, message, a2, a3, a4)
}

extern "C" fn cluster_worker_kill(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    signal: f64,
) -> f64 {
    if is_self_worker_value(this.as_f64()) {
        let _ = crate::os_hook_slots::js_process_kill(crate::os::js_process_pid(), signal);
        return TAG_UNDEFINED_F64;
    }
    // Node's primary sends `signo || "SIGTERM"`: 0 is no liveness check here.
    let signal = if crate::value::js_is_truthy(signal) == 0 {
        TAG_UNDEFINED_F64
    } else {
        signal
    };
    let _ = crate::child_process::cp_method_kill(std::ptr::null(), this, signal);
    TAG_UNDEFINED_F64
}

extern "C" fn cluster_worker_destroy(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    signal: f64,
) -> f64 {
    cluster_worker_kill(std::ptr::null(), this, signal)
}

extern "C" fn cluster_worker_disconnect(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let worker = scope.root_nanbox_f64(this.as_f64());
    set_field(
        worker.get_nanbox_f64(),
        b"exitedAfterDisconnect",
        TAG_TRUE_F64,
    );
    if is_self_worker_value(worker.get_nanbox_f64()) {
        let _ = crate::process::process_ipc_disconnect_call();
    } else {
        let receiver = crate::closure::JsThis::from_f64(worker.get_nanbox_f64());
        let _ = crate::child_process::cp_method_disconnect(std::ptr::null(), receiver);
    }
    worker.get_nanbox_f64()
}

extern "C" fn cluster_worker_is_connected(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let worker = this.as_f64();
    let connected = if is_self_worker_value(worker) {
        crate::process::ipc::process_ipc_property("connected").unwrap_or(TAG_FALSE_F64)
    } else {
        get_field(worker, b"connected")
    };
    if connected.to_bits() == TAG_TRUE_F64.to_bits() {
        TAG_TRUE_F64
    } else {
        TAG_FALSE_F64
    }
}

extern "C" fn cluster_worker_is_dead(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    if is_worker_dead(this.as_f64()) {
        TAG_TRUE_F64
    } else {
        TAG_FALSE_F64
    }
}

fn settings_value() -> f64 {
    CLUSTER_STATE.with(|state| {
        let bits = state.borrow().settings_bits;
        if bits != 0 {
            return f64::from_bits(bits);
        }
        let settings = alloc_object_value(0);
        state.borrow_mut().settings_bits = settings.to_bits();
        settings
    })
}

fn workers_value() -> f64 {
    CLUSTER_STATE.with(|state| {
        let bits = state.borrow().workers_bits;
        if bits != 0 {
            return f64::from_bits(bits);
        }
        let workers = alloc_object_value(0);
        state.borrow_mut().workers_bits = workers.to_bits();
        workers
    })
}

fn self_worker_value() -> f64 {
    CLUSTER_STATE.with(|state| {
        let bits = state.borrow().self_worker_bits;
        if bits != 0 {
            return f64::from_bits(bits);
        }
        let worker = alloc_object_value(8);
        let id = cluster_worker_id()
            .and_then(|s| s.parse::<f64>().ok())
            .unwrap_or(0.0);
        set_field(worker, b"id", id);
        set_field(
            worker,
            b"process",
            crate::object::js_create_native_module_namespace(b"process".as_ptr(), 7),
        );
        set_field(worker, b"state", box_string("online"));
        set_field(worker, b"exitedAfterDisconnect", TAG_FALSE_F64);
        set_field(worker, b"__clusterWorker", TAG_TRUE_F64);
        set_field(worker, b"__clusterState", box_string("online"));
        if let (Some(obj), Some(proto)) = (object_ptr(worker), object_ptr(worker_prototype_value()))
        {
            crate::object::prototype_chain::object_set_static_prototype(
                obj as usize,
                box_ptr(proto as *const u8).to_bits(),
            );
        }
        state.borrow_mut().self_worker_bits = worker.to_bits();
        worker
    })
}

fn is_self_worker_value(value: f64) -> bool {
    is_cluster_worker()
        && CLUSTER_STATE.with(|state| state.borrow().self_worker_bits == value.to_bits())
}

fn apply_setup_primary(settings_arg: f64) {
    let policy = CLUSTER_STATE
        .with(|state| state.borrow().primary_policy)
        .unwrap_or_else(scheduling_policy_value);
    if !matches!(policy, 1 | 2) {
        crate::fs::validate::throw_error_with_code(
            "Bad cluster scheduling policy: must be one of SCHED_RR or SCHED_NONE",
            "ERR_INTERNAL_ASSERTION",
        );
    }
    // The new settings allocate and the copies run getters: the argument and
    // both settings objects are rooted and read back after each step.
    let scope = crate::gc::RuntimeHandleScope::new();
    let settings_arg = scope.root_nanbox_f64(settings_arg);
    let previous = scope.root_nanbox_f64(settings_value());
    let next = scope.root_nanbox_f64(alloc_default_settings());
    copy_object_fields(previous.get_nanbox_f64(), next.get_nanbox_f64());
    copy_object_fields(settings_arg.get_nanbox_f64(), next.get_nanbox_f64());

    CLUSTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.primary_policy = Some(policy);
        state.settings_bits = next.get_nanbox_u64();
    });
    defer_cluster_setup_event(next.get_nanbox_f64());
}

fn defer_cluster_setup_event(settings: f64) {
    // The closure allocates: the captured value is rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let settings = scope.root_nanbox_f64(settings);
    let deferred = crate::closure::js_closure_alloc(&infos::CLUSTER_SETUP_EMIT_THUNK, 1);
    crate::closure::js_closure_set_capture_f64(deferred, 0, settings.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(deferred as i64);
}

extern "C" fn cluster_setup_emit_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let settings = js_closure_get_capture_f64(closure, 0);
    cluster_emit_event("setup", &[settings]);
    TAG_UNDEFINED_F64
}

fn defer_cluster_fork_event(worker: f64) {
    // The closure allocates: the captured value is rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let worker = scope.root_nanbox_f64(worker);
    let deferred = crate::closure::js_closure_alloc(&infos::CLUSTER_FORK_EMIT_THUNK, 1);
    crate::closure::js_closure_set_capture_f64(deferred, 0, worker.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(deferred as i64);
}

extern "C" fn cluster_fork_emit_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let worker = js_closure_get_capture_f64(closure, 0);
    cluster_emit_event("fork", &[worker]);
    TAG_UNDEFINED_F64
}

fn alloc_default_settings() -> f64 {
    // Each value allocates: the settings object is rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let settings = scope.root_nanbox_f64(alloc_object_value(8));
    let args = default_args_array_value();
    set_field(settings.get_nanbox_f64(), b"args", args);
    let exec = box_string(&default_exec_path());
    set_field(settings.get_nanbox_f64(), b"exec", exec);
    let exec_argv = alloc_array_value(0);
    set_field(settings.get_nanbox_f64(), b"execArgv", exec_argv);
    set_field(settings.get_nanbox_f64(), b"silent", TAG_FALSE_F64);
    settings.get_nanbox_f64()
}

fn default_args_array_value() -> f64 {
    let argv = crate::os::js_process_argv();
    let len = crate::array::js_array_length(argv);
    let mut args = crate::array::js_array_alloc(len.saturating_sub(2));
    for i in 2..len {
        args = crate::array::js_array_push_f64(args, crate::array::js_array_get_f64(argv, i));
    }
    box_ptr(args as *const u8)
}

fn default_exec_path() -> String {
    // A compiled entry is the executable; OS argv[1] is already a user arg.
    crate::process::process_exec_path_string()
}

fn copy_object_fields(src: f64, dst: f64) {
    let Some(src_obj) = object_ptr(src) else {
        return;
    };
    // Each Get can run a getter and each key allocates: the source, the
    // destination and the key list are rooted and read back for every key.
    let scope = crate::gc::RuntimeHandleScope::new();
    let src = scope.root_nanbox_f64(src);
    let dst = scope.root_nanbox_f64(dst);
    let keys = js_object_keys(src_obj);
    if keys.is_null() {
        return;
    }
    let keys = scope.root_raw_mut_ptr(keys);
    let n = keys.with_const_ptr(crate::array::js_array_length);
    for i in 0..n {
        let key_val = keys.with_const_ptr(|p| crate::array::js_array_get_f64(p, i));
        let Some(name) = value_to_string(key_val) else {
            continue;
        };
        let value = get_field(src.get_nanbox_f64(), name.as_bytes());
        set_field(dst.get_nanbox_f64(), name.as_bytes(), value);
    }
}

fn build_fork_options(settings: f64, env_arg: f64) -> *mut ObjectHeader {
    // Every settings Get can run a getter and every key and value allocates:
    // the settings, the env argument and the option bag are rooted and read
    // back at each use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let settings = scope.root_nanbox_f64(settings);
    let env_arg = scope.root_nanbox_f64(env_arg);
    let opts = scope.root_nanbox_f64(box_ptr(js_object_alloc(0, 10) as *const u8));

    // #4914: the default `exec` is this compiled binary itself. A native
    // executable can't be launched via `node <module>` (fork's default
    // interpreter), so when exec is the running executable and no explicit
    // execPath was configured, exec the binary directly. The module arg then
    // doubles as argv[1], matching Node's worker argv convention.
    if JSValue::from_bits(get_field(settings.get_nanbox_f64(), b"execPath").to_bits())
        .is_undefined()
        && let Some(exec) = value_to_string(get_field(settings.get_nanbox_f64(), b"exec"))
    {
        let is_self = crate::process::process_exec_path_string() == exec;
        if is_self {
            let exec = box_string(&exec);
            set_field(opts.get_nanbox_f64(), b"execPath", exec);
        }
    }

    copy_setting_to_option(settings.get_nanbox_f64(), opts.get_nanbox_f64(), b"cwd");
    copy_setting_to_option(
        settings.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        b"execArgv",
    );
    copy_setting_to_option(
        settings.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        b"execPath",
    );
    copy_setting_to_option(
        settings.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        b"inspectPort",
    );
    copy_setting_to_option(
        settings.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        b"serialization",
    );
    copy_setting_to_option(settings.get_nanbox_f64(), opts.get_nanbox_f64(), b"silent");
    copy_setting_to_option(settings.get_nanbox_f64(), opts.get_nanbox_f64(), b"stdio");
    copy_setting_to_option(settings.get_nanbox_f64(), opts.get_nanbox_f64(), b"uid");
    copy_setting_to_option(settings.get_nanbox_f64(), opts.get_nanbox_f64(), b"gid");
    copy_setting_to_option(
        settings.get_nanbox_f64(),
        opts.get_nanbox_f64(),
        b"windowsHide",
    );

    let worker_id = CLUSTER_STATE.with(|state| state.borrow().next_worker_id);
    let env = build_worker_env(env_arg.get_nanbox_f64(), worker_id);
    set_field(opts.get_nanbox_f64(), b"env", env);
    object_ptr(opts.get_nanbox_f64()).expect("fresh option bag")
}

fn copy_setting_to_option(settings: f64, opts: f64, name: &[u8]) {
    // The Get can run a getter: the option bag is rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts);
    let value = get_field(settings, name);
    if !JSValue::from_bits(value.to_bits()).is_undefined() {
        set_field(opts.get_nanbox_f64(), name, value);
    }
}

fn build_worker_env(env_arg: f64, worker_id: u32) -> f64 {
    // The copies run getters and every key and value allocates: the env
    // argument and the new env are rooted and read back at each use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let env_arg = scope.root_nanbox_f64(env_arg);
    let env = scope.root_nanbox_f64(alloc_object_value(16));
    copy_object_fields(crate::process::js_process_env(), env.get_nanbox_f64());
    copy_object_fields(env_arg.get_nanbox_f64(), env.get_nanbox_f64());
    let unique_id = box_string(&worker_id.to_string());
    set_field(env.get_nanbox_f64(), b"NODE_UNIQUE_ID", unique_id);
    // #4962 — forward the primary's scheduling policy so the worker selects the
    // matching listen mechanism (SCHED_RR fd-passing vs SCHED_NONE reuseport).
    let policy = if scheduling_policy_is_sched_none() {
        "none"
    } else {
        "rr"
    };
    let policy = box_string(policy);
    set_field(env.get_nanbox_f64(), b"NODE_CLUSTER_SCHED_POLICY", policy);
    env.get_nanbox_f64()
}

/// Read the primary's `cluster.schedulingPolicy`. Node's non-Windows default is
/// SCHED_RR (2); a user assignment lands in the native-namespace override table
/// (CJS exports are mutable), so we read it back from there. SCHED_NONE is `1`.
fn scheduling_policy_is_sched_none() -> bool {
    CLUSTER_STATE.with(|state| state.borrow().primary_policy == Some(1))
}

fn scheduling_policy_value() -> i32 {
    for module in ["cluster", "cluster.default"] {
        if let Some(v) =
            crate::object::native_namespace_prop_override_get(module, "schedulingPolicy")
        {
            let n = v as i32;
            return n;
        }
    }
    CLUSTER_STATE.with(|state| state.borrow().default_policy)
}

fn decorate_worker(worker: f64, id: u32) {
    // Every key, string and listener closure allocates: the worker and its
    // prototype are rooted and read back at each use.
    let scope = crate::gc::RuntimeHandleScope::new();
    let worker = scope.root_nanbox_f64(worker);
    set_field(worker.get_nanbox_f64(), b"id", id as f64);
    set_field(worker.get_nanbox_f64(), b"process", worker.get_nanbox_f64());
    let state = box_string("none");
    set_field(worker.get_nanbox_f64(), b"state", state);
    set_field(
        worker.get_nanbox_f64(),
        b"exitedAfterDisconnect",
        TAG_UNDEFINED_F64,
    );
    set_field(worker.get_nanbox_f64(), b"__clusterWorker", TAG_TRUE_F64);
    let state = box_string("none");
    set_field(worker.get_nanbox_f64(), b"__clusterState", state);

    let proto = scope.root_nanbox_f64(worker_prototype_value());
    if let (Some(obj), Some(proto)) = (
        object_ptr(worker.get_nanbox_f64()),
        object_ptr(proto.get_nanbox_f64()),
    ) {
        crate::object::prototype_chain::object_set_static_prototype(
            obj as usize,
            box_ptr(proto as *const u8).to_bits(),
        );
        for name in [
            "send",
            "kill",
            "destroy",
            "disconnect",
            "isConnected",
            "isDead",
        ] {
            let key = str_key(name.as_bytes());
            if let Some(obj) = object_ptr(worker.get_nanbox_f64()) {
                js_object_delete_field(obj, key);
            }
        }
    }

    for (event, info) in [
        ("spawn", &infos::CLUSTER_INTERNAL_ONLINE),
        ("disconnect", &infos::CLUSTER_INTERNAL_DISCONNECT),
        ("exit", &infos::CLUSTER_INTERNAL_EXIT),
        ("message", &infos::CLUSTER_INTERNAL_MESSAGE),
    ] {
        let listener = closure_value(info, worker.get_nanbox_f64());
        register_listener(worker.get_nanbox_f64(), event, listener);
    }
}

pub(crate) fn consume_internal_message(worker: f64, message: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let worker = scope.root_nanbox_f64(worker);
    let message = scope.root_nanbox_f64(message);
    let marker = get_field(worker.get_nanbox_f64(), b"__clusterWorker");
    if marker.to_bits() != TAG_TRUE_F64.to_bits() {
        return false;
    }

    let Some(cmd) = value_to_string(get_field(message.get_nanbox_f64(), b"cmd")) else {
        return false;
    };
    if cmd != "NODE_CLUSTER" {
        return false;
    }

    if let Some(act) = value_to_string(get_field(message.get_nanbox_f64(), b"act")) {
        match act.as_str() {
            "online" => mark_worker_online(worker.get_nanbox_f64()),
            #[cfg(any(unix, windows))]
            "queryListener" | "closeListener" => {
                let Some(handle) = worker_reactor_handle(worker.get_nanbox_f64()) else {
                    return true;
                };
                let field = |key| value_to_string(get_field(message.get_nanbox_f64(), key));
                let Some(key) = field(b"key") else {
                    return true;
                };
                let Some(request) = field(b"request").and_then(|s| s.parse().ok()) else {
                    return true;
                };
                if act == "closeListener" {
                    crate::cluster_sched::indexed::remove(handle, request, &key);
                } else if let Some(address) = field(b"address").and_then(|s| s.parse().ok()) {
                    let backlog = number_field(message.get_nanbox_f64(), b"backlog") as u32;
                    let ipv6_only = number_field(message.get_nanbox_f64(), b"ipv6Only") != 0;
                    let rr = !scheduling_policy_is_sched_none();
                    crate::cluster_sched::indexed::query(
                        handle, request, &key, address, backlog, ipv6_only, rr,
                    );
                }
            }
            "queryServer" => {
                primary_handle_query_server(worker.get_nanbox_f64(), message.get_nanbox_f64())
            }
            "listening" => {
                // Worker reported a successful SO_REUSEPORT bind (#4914).
                // Mirror Node: `worker.on('listening', address)` and
                // `cluster.on('listening', (worker, address))`.
                let address = scope.root_nanbox_f64(alloc_object_value(3));
                for key in [b"address".as_slice(), b"port", b"addressType"] {
                    let value = get_field(message.get_nanbox_f64(), key);
                    set_field(address.get_nanbox_f64(), key, value);
                }
                let listening = box_string("listening");
                set_field(worker.get_nanbox_f64(), b"__clusterState", listening);
                emit(
                    worker.get_nanbox_f64(),
                    "listening",
                    &[address.get_nanbox_f64()],
                );
                cluster_emit_event(
                    "listening",
                    &[worker.get_nanbox_f64(), address.get_nanbox_f64()],
                );
            }
            _ => {}
        }
    }
    true
}

/// Primary side of the `listen()` round-trip (#4962): bind/reserve the address
/// once per key, register the worker in its round-robin set, and reply with the
/// resolved port over the worker's IPC channel.
#[cfg(unix)]
fn primary_handle_query_server(worker: f64, message: f64) {
    let Some(handle) = worker_reactor_handle(worker) else {
        return;
    };
    let req_key = value_to_string(get_field(message, b"reqKey")).unwrap_or_default();
    let host = value_to_string(get_field(message, b"host")).unwrap_or_default();
    let req_port = number_field(message, b"port");
    let addr_type = number_field(message, b"addressType");
    let mode = crate::cluster_sched::ListenMode::from_bits(number_field(message, b"rr"));

    let resolved =
        crate::cluster_sched::primary_handle_query(handle, &host, req_port, addr_type, mode);
    let port = resolved.map(|p| p as i32).unwrap_or(-1);
    let json = format!(
        "{{\"cmd\":\"NODE_CLUSTER\",\"act\":\"queryServerReply\",\"reqKey\":\"{}\",\"port\":{}}}",
        req_key.replace('\\', "\\\\").replace('"', "\\\""),
        port
    );
    crate::child_process::reactor::cp_ipc_send_raw_json(handle, &json);
}

#[cfg(not(unix))]
fn primary_handle_query_server(_worker: f64, _message: f64) {}

/// The reactor registry handle (`__cpHandle`) backing a decorated worker — the
/// key used to send IPC frames/fds to that specific child.
#[cfg(any(unix, windows))]
fn worker_reactor_handle(worker: f64) -> Option<u64> {
    let h = get_field(worker, b"__cpHandle");
    let jv = JSValue::from_bits(h.to_bits());
    if jv.is_undefined() || jv.is_null() {
        return None;
    }
    let n = h;
    if n >= 0.0 { Some(n as u64) } else { None }
}

/// Read a numeric field off a parsed IPC message (handles both raw-f64 and
/// int32-tagged number representations).
#[cfg(any(unix, windows))]
fn number_field(message: f64, name: &[u8]) -> i32 {
    let v = get_field(message, name);
    v as i32
}

/// Emit `online` exactly once per worker — both the child reactor's `spawn`
/// event and the worker's own `{act:"online"}` internal message funnel here.
fn mark_worker_online(worker: f64) {
    let already = get_field(worker, b"__clusterOnlineEmitted");
    if already.to_bits() == TAG_TRUE_F64.to_bits() {
        return;
    }
    set_field(worker, b"__clusterOnlineEmitted", TAG_TRUE_F64);
    set_field(worker, b"__clusterState", box_string("online"));
    set_field(worker, b"state", box_string("online"));
    emit(worker, "online", &[]);
    cluster_emit_event("online", &[worker]);
}

fn register_worker(id: u32, worker: f64) {
    // The workers object and the key allocate: the worker is rooted, and the
    // id table (a root of its own) takes its current value after them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let worker = scope.root_nanbox_f64(worker);
    let workers = workers_value();
    set_field(workers, id.to_string().as_bytes(), worker.get_nanbox_f64());
    CLUSTER_STATE.with(|state| {
        state
            .borrow_mut()
            .worker_bits_by_id
            .push((id, worker.get_nanbox_u64()));
    });
}

fn remove_worker(worker: f64) {
    let mut removed_ids = Vec::new();
    CLUSTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        let bits = worker.to_bits();
        let mut kept = Vec::with_capacity(state.worker_bits_by_id.len());
        for (id, worker_bits) in state.worker_bits_by_id.drain(..) {
            if worker_bits == bits {
                removed_ids.push(id);
            } else {
                kept.push((id, worker_bits));
            }
        }
        state.worker_bits_by_id = kept;
    });

    if !removed_ids.is_empty() {
        let workers = workers_value();
        if let Some(obj) = object_ptr(workers) {
            for id in removed_ids {
                let key_name = id.to_string();
                let key = js_string_from_bytes(key_name.as_ptr(), key_name.len() as u32);
                js_object_delete_field(obj, key);
            }
        }
    }
}

fn drain_disconnect_callbacks_if_idle() {
    let callbacks = CLUSTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if !state.worker_bits_by_id.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut state.disconnect_callbacks)
    });

    // The state no longer names these, and each closure allocation can collect.
    let _held = crate::gc::PinnedValues::new(callbacks.iter().copied().map(f64::from_bits));
    for bits in callbacks {
        let deferred = crate::closure::js_closure_alloc(&infos::CLUSTER_CALLBACK_THUNK, 1);
        crate::closure::js_closure_set_capture_ptr(deferred, 0, bits as i64);
        crate::timer::schedule_native_immediate(deferred as i64, &[], "PROCESSWRAP");
    }
}

extern "C" fn cluster_callback_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let callback = f64::from_bits(crate::closure::js_closure_get_capture_ptr(closure, 0) as u64);
    unsafe {
        let _ = crate::closure::js_native_call_value(
            callback,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        );
    }
    TAG_UNDEFINED_F64
}

extern "C" fn cluster_internal_online(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    mark_worker_online(closure_this(closure));
    TAG_UNDEFINED_F64
}

extern "C" fn cluster_internal_disconnect(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    mark_worker_disconnected(closure_this(closure));
    TAG_UNDEFINED_F64
}

extern "C" fn cluster_internal_message(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
) -> f64 {
    cluster_emit_event("message", &[closure_this(closure), message]);
    TAG_UNDEFINED_F64
}

/// Emit `disconnect` once per worker on both the worker object and the
/// cluster — fed by the child reactor's IPC-channel-close event, with an
/// exit-time fallback so the Node-mandated disconnect→exit order holds even
/// if the channel close races process exit.
fn mark_worker_disconnected(worker: f64) {
    let already = get_field(worker, b"__clusterDisconnectEmitted");
    if already.to_bits() == TAG_TRUE_F64.to_bits() {
        return;
    }
    set_field(worker, b"__clusterDisconnectEmitted", TAG_TRUE_F64);
    set_field(worker, b"state", box_string("disconnected"));
    let deferred = crate::closure::js_closure_alloc(&infos::CLUSTER_DISCONNECT_EMIT_THUNK, 1);
    crate::closure::js_closure_set_capture_f64(deferred, 0, worker);
    crate::builtins::js_queue_next_tick(deferred as i64);
}

extern "C" fn cluster_disconnect_emit_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let worker = js_closure_get_capture_f64(closure, 0);
    cluster_emit_event("disconnect", &[worker]);
    TAG_UNDEFINED_F64
}

extern "C" fn cluster_internal_exit(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    code: f64,
    signal: f64,
) -> f64 {
    let worker = closure_this(closure);
    if JSValue::from_bits(get_field(worker, b"exitedAfterDisconnect").to_bits()).is_undefined() {
        set_field(worker, b"exitedAfterDisconnect", TAG_FALSE_F64);
    }
    set_field(worker, b"__clusterState", box_string("dead"));
    set_field(worker, b"state", box_string("dead"));
    mark_worker_disconnected(worker);
    // #4962 — drop the dead worker from any SCHED_RR rotation it joined.
    #[cfg(any(unix, windows))]
    if let Some(handle) = worker_reactor_handle(worker) {
        crate::cluster_sched::primary_remove_worker(handle);
    }
    remove_worker(worker);
    let deferred = crate::closure::js_closure_alloc(&infos::CLUSTER_EXIT_EMIT_THUNK, 3);
    crate::closure::js_closure_set_capture_f64(deferred, 0, worker);
    crate::closure::js_closure_set_capture_f64(deferred, 1, code);
    crate::closure::js_closure_set_capture_f64(deferred, 2, signal);
    crate::timer::schedule_native_immediate(deferred as i64, &[], "PROCESSWRAP");
    invoke_disconnect_callbacks_if_idle();
    TAG_UNDEFINED_F64
}

fn invoke_disconnect_callbacks_if_idle() {
    let callbacks = CLUSTER_STATE.with(|state| {
        let mut state = state.borrow_mut();
        if !state.worker_bits_by_id.is_empty() {
            return Vec::new();
        }
        std::mem::take(&mut state.disconnect_callbacks)
    });
    // The state no longer names these, and each call can collect.
    let _held = crate::gc::PinnedValues::new(callbacks.iter().copied().map(f64::from_bits));
    for bits in callbacks {
        let callback = f64::from_bits(bits);
        unsafe {
            let _ = crate::closure::js_native_call_value(
                callback,
                crate::closure::plain_call_receiver(),
                std::ptr::null(),
                0,
            );
        }
    }
}

extern "C" fn cluster_exit_emit_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let worker = js_closure_get_capture_f64(closure, 0);
    let code = js_closure_get_capture_f64(closure, 1);
    let signal = js_closure_get_capture_f64(closure, 2);
    cluster_emit_event("exit", &[worker, code, signal]);
    TAG_UNDEFINED_F64
}

fn is_worker_dead(worker: f64) -> bool {
    let exit_code = get_field(worker, b"exitCode");
    let signal_code = get_field(worker, b"signalCode");
    !JSValue::from_bits(exit_code.to_bits()).is_null()
        || !JSValue::from_bits(signal_code.to_bits()).is_null()
}

pub(crate) fn exit_worker_on_unexpected_primary_disconnect(unexpected: bool) {
    if unexpected && is_cluster_worker() {
        if crate::agent_state::active() {
            crate::agent_state::end_agent_here(0);
        }
        std::process::exit(0);
    }
}

fn closure_this(closure: *const ClosureHeader) -> f64 {
    if closure.is_null() {
        TAG_UNDEFINED_F64
    } else {
        js_closure_get_capture_f64(closure, 0)
    }
}

fn closure_value(func: *const crate::closure::JsFunctionInfo, captured: f64) -> f64 {
    // The closure allocates: the captured value is rooted across it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let captured = scope.root_nanbox_f64(captured);
    let closure = crate::closure::js_closure_alloc(func, 1);
    crate::closure::js_closure_set_capture_f64(closure, 0, captured.get_nanbox_f64());
    box_ptr(closure as *const u8)
}

fn register_listener(target: f64, event: &str, cb: f64) {
    // The Get's key and a new list allocate: the target and the listener are
    // rooted across them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let cb = scope.root_nanbox_f64(cb);
    let key = listener_key(event);
    let arr = match array_ptr(get_field(target.get_nanbox_f64(), &key)) {
        Some(a) => a,
        None => crate::array::js_array_alloc(2),
    };
    let arr = crate::array::js_array_push_f64(arr, cb.get_nanbox_f64());
    set_field(target.get_nanbox_f64(), &key, box_ptr(arr as *const u8));
}

fn emit(target: f64, event: &str, args: &[f64]) -> bool {
    let key = listener_key(event);
    let mut i = 0;
    let mut fired = false;
    let this_scope = crate::gc::RuntimeHandleScope::new();
    // A listener can collect, so the emitter is rooted ONCE here and re-read
    // at each use.
    let target_handle = this_scope.root_nanbox_f64(target);
    while let Some(arr) = array_ptr(get_field(target_handle.get_nanbox_f64(), &key)) {
        if i >= crate::array::js_array_length(arr) {
            break;
        }
        let cb = crate::array::js_array_get_f64(arr, i);
        unsafe {
            let _ = crate::closure::native_call_value_this(
                cb,
                crate::closure::JsThis::from_f64(target_handle.get_nanbox_f64()),
                args.as_ptr(),
                args.len(),
            );
        }
        fired = true;
        i += 1;
    }
    fired
}

fn listener_key(event: &str) -> Vec<u8> {
    let mut key = b"__cpL_".to_vec();
    key.extend_from_slice(event.as_bytes());
    key
}

fn alloc_object_value(field_count: u32) -> f64 {
    box_ptr(crate::realm_decl! { birth js_object_alloc(CLUSTER_SHAPE_ID, field_count); realm { "node:cluster.settings", kind = namespace, members = { }; "node:cluster.workers", kind = namespace, members = { }; } } as *const u8)
}

fn alloc_array_value(capacity: u32) -> f64 {
    box_ptr(crate::array::js_array_alloc(capacity) as *const u8)
}

fn box_ptr(ptr: *const u8) -> f64 {
    f64::from_bits(JSValue::pointer(ptr).bits())
}

fn box_string(value: &str) -> f64 {
    let ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn str_key(bytes: &[u8]) -> *mut StringHeader {
    js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32)
}

fn get_field(value: f64, name: &[u8]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let key = str_key(name);
    match object_ptr(value.get_nanbox_f64()) {
        Some(obj) => js_object_get_field_by_name_f64(obj, key),
        None => TAG_UNDEFINED_F64,
    }
}

fn set_field(value: f64, name: &[u8], field_value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let field_value = scope.root_nanbox_f64(field_value);
    let key = str_key(name);
    if let Some(obj) = object_ptr(value.get_nanbox_f64()) {
        js_object_set_field_by_name(obj, key, field_value.get_nanbox_f64());
    }
}

fn object_ptr(value: f64) -> Option<*mut ObjectHeader> {
    let bits = value.to_bits();
    if !JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    if crate::buffer::is_registered_buffer(raw) {
        return None;
    }
    // #10556: `x instanceof EventEmitter` asks `is_worker_instance_value`, and a
    // native `new EventEmitter()` is a POINTER_TAG registry handle (`0x38000`)
    // that sailed over the old `0x10000` floor into a header read.
    let header = unsafe { crate::value::addr_class::try_read_gc_header(raw) }?;
    if crate::gc_type_is_not_object!(header.obj_type) {
        return None;
    }
    Some(raw as *mut ObjectHeader)
}

fn array_ptr(value: f64) -> Option<*mut ArrayHeader> {
    let bits = value.to_bits();
    if !JSValue::from_bits(bits).is_pointer() {
        return None;
    }
    let raw = (bits & crate::value::POINTER_MASK) as usize;
    let header = unsafe { crate::value::addr_class::try_read_gc_header(raw) }?;
    match header.obj_type {
        crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY => {
            Some(raw as *mut ArrayHeader)
        }
        _ => None,
    }
}

fn is_closure_value(value: f64) -> bool {
    !crate::closure::extract_closure_ptr(value).is_null()
}

fn value_to_string(value: f64) -> Option<String> {
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if ptr.is_null() || (ptr as usize) < 0x1000 {
        return None;
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        std::str::from_utf8(std::slice::from_raw_parts(data, len))
            .ok()
            .map(|s| s.to_string())
    }
}
