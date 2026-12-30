//! Minimal Web messaging globals used by Node-compatible `globalThis` and
//! `node:worker_threads` constructor identity.

use crate::closure::{ClosureHeader, js_closure_alloc};
use crate::object::{self, ObjectHeader};
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::JSValue;
use std::cell::Cell;
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

mod broadcast_operations;
mod node_event_target;
mod port_operations;
pub(crate) use node_event_target::node_event_target_prototype;
pub mod port_transfer;
#[cfg(test)]
mod port_transfer_tests;
pub mod port_transport;
mod worker_async_dispose;
mod worker_metadata;
pub use broadcast_operations::{
    BroadcastChannelOperation, broadcast_channel_id, broadcast_channel_object_with_id,
    register_broadcast_channel_dispatch,
};
pub use port_operations::install_core_methods as install_message_port_core_methods;
pub use port_operations::js_register_worker_threads_message_port_dispatch;
pub use port_operations::{
    MessagePortOperation, message_port_id, message_port_object_with_id, post_message_arguments,
};
pub(crate) use worker_async_dispose::{install as install_worker_async_dispose, settle_with_call};
pub(crate) use worker_metadata::install_worker_metadata_getters;
pub use worker_metadata::{
    WORKER_OWN_KEYS, WorkerMetadataField, register_worker_metadata_provider, worker_id,
    worker_object_with_id,
};

type MessageChannelFactory = extern "C" fn() -> f64;
type BroadcastChannelFactory = extern "C" fn(f64) -> f64;

static WORKER_THREADS_MESSAGE_CHANNEL_FACTORY: AtomicPtr<()> = AtomicPtr::new(null_mut());
static WORKER_THREADS_BROADCAST_CHANNEL_FACTORY: AtomicPtr<()> = AtomicPtr::new(null_mut());

#[unsafe(no_mangle)]
pub extern "C" fn js_register_worker_threads_messaging_constructors(
    message_channel: MessageChannelFactory,
    broadcast_channel: BroadcastChannelFactory,
) {
    WORKER_THREADS_MESSAGE_CHANNEL_FACTORY.store(message_channel as *mut (), Ordering::Release);
    WORKER_THREADS_BROADCAST_CHANNEL_FACTORY.store(broadcast_channel as *mut (), Ordering::Release);
}

fn worker_threads_message_channel_factory() -> Option<MessageChannelFactory> {
    let ptr = WORKER_THREADS_MESSAGE_CHANNEL_FACTORY.load(Ordering::Acquire);
    if ptr.is_null() {
        None
    } else {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        Some(unsafe { std::mem::transmute::<*mut (), MessageChannelFactory>(ptr) })
    }
}

fn worker_threads_broadcast_channel_factory() -> Option<BroadcastChannelFactory> {
    let ptr = WORKER_THREADS_BROADCAST_CHANNEL_FACTORY.load(Ordering::Acquire);
    if ptr.is_null() {
        None
    } else {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        Some(unsafe { std::mem::transmute::<*mut (), BroadcastChannelFactory>(ptr) })
    }
}

fn js_undefined() -> f64 {
    f64::from_bits(JSValue::undefined().bits())
}

fn js_null() -> f64 {
    f64::from_bits(JSValue::null().bits())
}

fn js_bool(value: bool) -> f64 {
    f64::from_bits(JSValue::bool(value).bits())
}

fn boxed_object(obj: *mut ObjectHeader) -> f64 {
    crate::value::js_nanbox_pointer(obj as i64)
}

fn key(name: &str) -> *mut StringHeader {
    js_string_from_bytes(name.as_ptr(), name.len() as u32)
}

fn set_field(obj: *mut ObjectHeader, name: &str, value: f64) {
    object::js_object_set_field_by_name(obj, key(name), value);
}

/// `globalThis[name]` at run time: the runtime's by-name global read (realm
/// table `RUNTIME_GLOBAL_READS`).
/// The realm's original constructor `name`: a port, channel or broadcast
/// channel the runtime builds is born with it, whatever the global binding
/// holds now (node never reads the global object to build one).
fn get_global_constructor(name: &str) -> f64 {
    object::builtin_constructor_value(name)
}

fn constructor_prototype(name: &str) -> f64 {
    let ctor = get_global_constructor(name);
    let ctor_ptr = crate::value::js_nanbox_get_pointer(ctor) as usize;
    if ctor_ptr == 0 {
        return js_undefined();
    }
    crate::closure::closure_get_dynamic_prop(ctor_ptr, "prototype")
}

fn set_object_prototype(obj: *mut ObjectHeader, prototype: f64) {
    if obj.is_null() {
        return;
    }
    if crate::value::js_nanbox_get_pointer(prototype) != 0 {
        object::prototype_chain::object_set_static_prototype(obj as usize, prototype.to_bits());
    }
}

fn closure_value(info: *const crate::closure::JsFunctionInfo, name: &str, arity: u32) -> f64 {
    let closure = js_closure_alloc(info, 0);
    object::set_bound_native_closure_name(closure, name);
    object::set_builtin_closure_length(closure as usize, arity);
    crate::value::js_nanbox_pointer(closure as i64)
}

fn install_method(
    obj: *mut ObjectHeader,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
    arity: u32,
) {
    set_field(obj, name, closure_value(info, name, arity));
}

// Runtime-only wrappers and listeners belong to one agent. Endpoint ownership,
// queues and peer links live in port_transport and contain no heap references.

#[derive(Default)]
struct PortState {
    lease: port_transport::Lease,
    owner: crate::agent::AgentId,
    /// Explicit `start()` enables delivery even without a `message` listener.
    started: bool,
    refed: bool,
    /// Whether the port had a `message` listener at the last count (node refs
    /// and starts a port on its first listener, unrefs it after the last).
    has_listeners: bool,
}

/// Consume the runtime transport's existing inbox without scheduling delivery.
pub fn take_runtime_port_message(receiver: f64) -> Option<f64> {
    if message_port_id(receiver) != Some(0) {
        return None;
    }
    let address = crate::value::js_nanbox_get_pointer(receiver) as usize;
    let lease = with_port_states(|states| states.get(&address).map(|state| state.lease))?;
    port_transport::receive(lease).map(|message| {
        f64::from_bits(unsafe { crate::thread::deserialize_nanbox_on_current_thread(&message) })
    })
}

static PORT_STATES: Mutex<Option<HashMap<usize, PortState>>> = Mutex::new(None);

mod root_guard_tls {
    use super::*;
    type Value = Cell<bool>;
    type Storage = crate::tls_hot::HotCell<Value, { std::mem::needs_drop::<Value>() as usize }>;
    crate::__perry_thread_local_storage!(Storage, const { Value::new(false) });
    pub(super) fn resolve(idx: u32) -> Result<*mut u8, crate::tls_hot::AccessError> {
        STORAGE.try_with(|cell| {
            cell.arm_guard(idx);
            cell.value_addr()
        })
    }
    /// This key's resolver: the hook slot the installer fills.
    pub(super) enum Resolve {}
    impl crate::tls_hot::HotResolve for Resolve {
        fn resolve(idx: u32) -> Result<*mut u8, crate::tls_hot::AccessError> {
            crate::messaging_hook_slots::resolve_root_guard(idx)
        }
    }
    crate::__perry_linked_slot! {
        pub(super) static KEY: crate::tls_hot::HotKey<Value, Resolve> =
            crate::tls_hot::HotKey::new(crate::tls_hot::SlotId::named(concat!(
                module_path!(),
                "::GC_SCANNER_REGISTERED@",
                line!(),
                ":",
                column!()
            )));
    }
}
use root_guard_tls::KEY as GC_SCANNER_REGISTERED;
pub(crate) fn install_root_tls_resolver() {
    crate::messaging_hook_slots::install_root_resolver(root_guard_tls::resolve);
}

fn ensure_gc_scanner_registered() {
    GC_SCANNER_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        crate::gc::gc_register_mutable_root_scanner_named(
            "messaging_ports",
            port_states_root_scanner_mut,
        );
        registered.set(true);
    });
}

/// Trace only this agent's wrappers and listener values, rewriting moving keys.
pub fn port_states_root_scanner_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    let mut guard = crate::gc::lock_gc_root_registry(&PORT_STATES);
    let Some(map) = guard.as_mut() else {
        return;
    };

    let agent = crate::agent::current_agent();
    // Rewrite any keys whose port object was evacuated so the entry stays
    // reachable under its new address. Collect first to avoid mutating the map
    // while its key iterator is borrowed.
    let relocations: Vec<(usize, usize)> = map
        .iter()
        .filter_map(|(&address, state)| (state.owner == agent).then_some(address))
        .filter_map(|old| {
            let mut new = old;
            visitor.visit_usize_slot(&mut new);
            (new != old).then_some((old, new))
        })
        .collect();
    for (old, new) in relocations {
        if let Some(state) = map.remove(&old) {
            map.insert(new, state);
        }
    }
}

/// Remove freed wrapper roots. Native ownership retirement is generation checked.
pub(crate) fn release_port_states_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    let removed = {
        let mut guard = PORT_STATES
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(map) = guard.as_mut() else {
            return;
        };
        let mut removed = Vec::new();
        map.retain(|&port, state| {
            let keep = !freed.contains(port);
            if !keep {
                removed.push(state.lease);
            }
            keep
        });
        removed
    };
    for lease in removed {
        port_transport::close(lease);
    }
}

/// Test probe (#11471): does `PORT_STATES` hold an entry for `port`?
#[doc(hidden)]
pub fn port_state_registered_for_test(port: usize) -> bool {
    PORT_STATES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .as_ref()
        .is_some_and(|map| map.contains_key(&port))
}

fn with_port_states<R>(f: impl FnOnce(&mut HashMap<usize, PortState>) -> R) -> R {
    // #11541: every entry is created through here (the root scanner and the
    // release below lock `PORT_STATES` directly), so the thread-exit hook is
    // registered before the first one instead of being named in
    // `arena::thread_exit`'s dispatcher, which linked it into every binary.
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        crate::arena::thread_exit::register_thread_exit_range_hook(
            release_port_states_in_freed_ranges,
        );
    });
    let mut guard = PORT_STATES.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    f(map)
}

/// Resolve the current method receiver (`this`) to a port object pointer.
fn this_port_ptr(this: crate::closure::JsThis) -> usize {
    let this = this.as_f64();
    crate::value::js_nanbox_get_pointer(this) as usize
}

/// Register two freshly-created ports as an entangled pair.
fn entangle_ports(port1: *mut ObjectHeader, port2: *mut ObjectHeader) {
    ensure_gc_scanner_registered();
    register_runtime_pump();
    let (a, b) = port_transport::pair();
    with_port_states(|map| {
        for (address, lease) in [(port1 as usize, a), (port2 as usize, b)] {
            map.insert(
                address,
                PortState {
                    lease,
                    owner: crate::agent::current_agent(),
                    ..Default::default()
                },
            );
        }
    });
}

fn runtime_port_lease(value: f64) -> Option<port_transport::Lease> {
    let address = crate::value::js_nanbox_get_pointer(value) as usize;
    with_port_states(|map| {
        map.get(&address)
            .filter(|state| state.owner == crate::agent::current_agent())
            .map(|state| state.lease)
    })
}
fn adopt_runtime_port(lease: port_transport::Lease) -> f64 {
    ensure_gc_scanner_registered();
    register_runtime_pump();
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(message_port_object_with_id(0));
    object.with_mut_ptr(init_port_object);
    let address = object.with_mut_ptr::<ObjectHeader, _>(|object| object as usize);
    with_port_states(|map| {
        map.insert(
            address,
            PortState {
                lease,
                owner: crate::agent::current_agent(),
                ..Default::default()
            },
        );
    });
    object.with_mut_ptr(boxed_object)
}
fn register_runtime_pump() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| unsafe {
        unsafe extern "C" {
            fn js_register_agent_aux_pump(pump: extern "C" fn() -> i32);
            fn js_register_aux_has_active(active: extern "C" fn() -> i32);
        }
        js_register_agent_aux_pump(pump_runtime_ports);
        js_register_aux_has_active(runtime_ports_active);
    });
    crate::event_pump::claim_agent_loop_route();
}
extern "C" fn runtime_ports_active() -> i32 {
    with_port_states(|map| {
        i32::from(map.values().any(|state| {
            state.owner == crate::agent::current_agent()
                && state.refed
                && port_transport::alive(state.lease)
                && !port_transport::closed(state.lease)
        }))
    })
}
extern "C" fn pump_runtime_ports() -> i32 {
    if !crate::timer::timers_phase_has_run() {
        return 0;
    }
    let addresses = with_port_states(|map| {
        map.iter()
            .filter_map(|(&address, state)| {
                (state.owner == crate::agent::current_agent()
                    && state.started
                    && port_transport::pending(state.lease))
                .then_some(address)
            })
            .collect::<Vec<_>>()
    });
    let mut count = 0;
    for address in addresses {
        // Node drains a port in one turn, including what its listeners post
        // meanwhile (MessagePort::OnMessage), with a microtask checkpoint after
        // each message.
        for _ in 0..PORT_DRAIN_LIMIT {
            if !deliver_one_message(address) {
                break;
            }
            count += 1;
            crate::promise::microtasks::run_poll_callback_checkpoint();
        }
    }
    count
}

/// Node's per-turn bound on one port's drain beyond its initial queue.
const PORT_DRAIN_LIMIT: usize = 1000;

fn deliver_one_message(port_ptr: usize) -> bool {
    let Some(lease) = with_port_states(|map| {
        let state = map.get(&port_ptr)?;
        (state.owner == crate::agent::current_agent() && state.started).then_some(state.lease)
    }) else {
        return false;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let port = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(port_ptr as i64));
    let Some(message) = port_transport::receive(lease) else {
        return false;
    };
    // The dispatch is over: the event and its data are no longer needed.
    let _ = unsafe { dispatch_port_message(&scope, &port, &message) };
    true
}

/// Both port pumps use Node's hybrid dispatch. The worker global receives
/// the same event type and data as its parent port.
///
/// # Safety
/// `message` must come from the structured clone writer.
pub unsafe fn dispatch_port_message<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    port: &crate::gc::RuntimeHandle<'_>,
    message: &crate::thread::SerializedValue,
) -> (
    &'static str,
    crate::gc::RuntimeHandle<'s>,
    crate::gc::RuntimeHandle<'s>,
) {
    let (name, data, ports) = crate::thread::deserialize_message_event(message, true);
    let data = scope.root_nanbox_f64(data);
    let ports = scope.root_nanbox_f64(ports);
    let make_event = || {
        crate::event_target_hook_slots::named_node_message_event(
            name,
            data.get_nanbox_f64(),
            ports.get_nanbox_f64(),
        )
    };
    let message_type = scope.root_nanbox_f64(crate::value::js_nanbox_string(key(name) as i64));
    crate::event_target_hook_slots::hybrid_dispatch(
        crate::value::js_nanbox_get_pointer(port.get_nanbox_f64()) as *mut ObjectHeader,
        message_type.get_nanbox_f64(),
        data.get_nanbox_f64(),
        &make_event,
    );
    (name, data, ports)
}

/// Recount after a listener change: the first `message` listener references
/// and starts the port, removing the last one unreferences and stops it.
fn update_listener_refs(state: &mut PortState, total: usize) {
    if total > 0 && !state.has_listeners {
        state.has_listeners = true;
        if port_transport::alive(state.lease) {
            state.refed = true;
            state.started = true;
        }
    } else if total == 0 && state.has_listeners {
        state.has_listeners = false;
        state.started = false;
        state.refed = false;
    }
}

pub(crate) fn message_listeners_changed(target: *mut ObjectHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let port = scope.root_nanbox_f64(boxed_object(target));
    let Some(id) = message_port_id(port.get_nanbox_f64()) else {
        return;
    };
    let count = crate::event_target_hook_slots::message_listener_count(target);
    if id != 0 {
        port_operations::dispatch_validated(
            port_operations::MessagePortOperation::ListenersChanged,
            crate::closure::JsThis::from_f64(port.get_nanbox_f64()),
            id,
            count as f64,
            js_undefined(),
        );
        return;
    }
    with_port_states(|map| {
        if let Some(state) = map.get_mut(&(target as usize)) {
            update_listener_refs(state, count);
        }
    });
}

/// The runtime-only port's listener-count change (the count is in `type_value`).
fn runtime_node_operation(
    operation: port_operations::MessagePortOperation,
    port: usize,
    type_value: f64,
    _value: f64,
) -> f64 {
    if matches!(
        operation,
        port_operations::MessagePortOperation::ListenersChanged
    ) {
        with_port_states(|map| {
            if let Some(state) = map.get_mut(&port) {
                update_listener_refs(state, type_value as usize);
            }
        });
    }
    js_undefined()
}

/// Posting serializes on the source heap; only the owning agent's pump reads it.
extern "C" fn port_post_message(
    _closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    data: f64,
    transfer: f64,
) -> f64 {
    let Some(lease) =
        runtime_port_lease(this.as_f64()).filter(|lease| port_transport::alive(*lease))
    else {
        return js_undefined();
    };
    let message = port_transfer::serialize(data, transfer, Some(lease), |transfer| {
        crate::thread::js_worker_transfer_sequence(transfer)
    });
    match message {
        Ok(message) => port_transfer::send(lease, message),
        Err(error) => port_transfer::throw_data_clone_error(&error),
    }
    js_bool(true)
}

fn start_port(self_ptr: usize) {
    with_port_states(|map| {
        if let Some(state) = map.get_mut(&self_ptr)
            && port_transport::alive(state.lease)
        {
            state.started = true;
        }
    });
}

extern "C" fn port_start(_closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    start_port(this_port_ptr(this));
    js_undefined()
}

extern "C" fn port_close(_closure: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
    if let Some(lease) = runtime_port_lease(this.as_f64()) {
        port_transport::close(lease);
        with_port_states(|map| {
            map.retain(|_, state| {
                state.owner != crate::agent::current_agent() || port_transport::alive(state.lease)
            })
        });
    }
    js_undefined()
}

fn is_message_type(type_value: f64) -> bool {
    crate::node_submodules::diagnostics::decode_string_value(type_value)
        .map(|s| s == "message")
        .unwrap_or(false)
}

/// Install the Node-shaped prototype members for the three messaging
/// constructors. MessagePort core methods share receiver-owned dispatch with
/// both channel implementations.
pub fn populate_messaging_prototype(builtin_name: &str, proto: *mut ObjectHeader, ctor: f64) {
    if proto.is_null() {
        return;
    }
    set_field(proto, "constructor", ctor);
    object::set_builtin_property_attrs(
        proto as usize,
        "constructor".to_string(),
        object::PropertyAttrs::new(true, false, true),
    );

    match builtin_name {
        "MessagePort" => {
            // onmessage/onmessageerror are accessors (event_target::prototype).
            port_operations::install_core_methods(proto);
        }
        "MessageChannel" => {}
        "BroadcastChannel" => {
            broadcast_operations::install_core_methods(proto);
            set_field(proto, "onmessage", js_null());
            set_field(proto, "onmessageerror", js_null());
        }
        _ => return,
    }
    object::set_intrinsic_to_string_tag(proto, builtin_name);
}

/// A port carries only `[[MessagePortId]]` and its EventTarget state; every
/// member lives on `MessagePort.prototype` and its parents (node's shape).
pub fn init_port_object(object: *mut ObjectHeader) {
    crate::feature_hooks::js_runtime_install_event_target();
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(object);
    let proto = constructor_prototype("MessagePort");
    object.with_mut_ptr(|object| set_object_prototype(object, proto));
    object.with_mut_ptr(|object| crate::event_target_hook_slots::initialize_target(object, false));
    object.with_mut_ptr(node_event_target::setup_port_referencing);
}

fn message_port_object() -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(message_port_object_with_id(0));
    object.with_mut_ptr(init_port_object);
    object.with_mut_ptr(|object| object)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_message_channel_new() -> f64 {
    if let Some(factory) = worker_threads_message_channel_factory() {
        return factory();
    }
    same_thread_message_channel_new()
}

/// Test probe (#11471): the same-thread `MessageChannel` this crate builds when
/// perry-stdlib's worker_threads factory is not installed (a stdlib test
/// binary installs it, which would bypass `PORT_STATES`).
#[doc(hidden)]
pub fn same_thread_message_channel_new_for_test() -> f64 {
    same_thread_message_channel_new()
}

fn same_thread_message_channel_new() -> f64 {
    let obj = object::js_object_alloc(0, 0);
    set_object_prototype(obj, constructor_prototype("MessageChannel"));
    let port1 = message_port_object();
    let port2 = message_port_object();
    entangle_ports(port1, port2);
    set_field(obj, "port1", boxed_object(port1));
    set_field(obj, "port2", boxed_object(port2));
    boxed_object(obj)
}

pub(crate) extern "C" fn js_message_channel_constructor_call_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    crate::fs::validate::throw_type_error_with_code(
        "Cannot call constructor without `new`",
        "ERR_CONSTRUCT_CALL_REQUIRED",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_broadcast_channel_new_counted(name: f64, argc: u32) -> f64 {
    if argc == 0 {
        crate::fs::validate::throw_type_error_with_code(
            "The \"name\" argument must be specified",
            "ERR_MISSING_ARGS",
        );
    }
    js_broadcast_channel_new(name)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_broadcast_channel_new(name: f64) -> f64 {
    if let Some(factory) = worker_threads_broadcast_channel_factory() {
        return factory(name);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let name = scope.root_nanbox_f64(crate::builtins::js_template_string_coerce_box(name));
    let object = scope.root_raw_mut_ptr(broadcast_channel_object_with_id(0, name.get_nanbox_f64()));
    let constructor = scope.root_nanbox_f64(get_global_constructor("BroadcastChannel"));
    for (name, value) in [
        ("constructor", constructor.get_nanbox_f64()),
        ("onmessage", js_null()),
        ("onmessageerror", js_null()),
    ] {
        let value = scope.root_nanbox_f64(value);
        let name = key(name);
        object.with_mut_ptr(|object| {
            object::js_object_set_field_by_name(object, name, value.get_nanbox_f64())
        });
    }
    object.with_mut_ptr(boxed_object)
}

pub(crate) extern "C" fn js_broadcast_channel_constructor_call_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    crate::node_submodules::diagnostics::throw_type_error_no_code(
        b"Class constructor BroadcastChannel cannot be invoked without 'new'",
    )
}

pub(crate) extern "C" fn js_message_port_constructor_call_error(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    throw_message_port_constructor_error()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_message_port_constructor_error() -> f64 {
    throw_message_port_constructor_error()
}

fn throw_message_port_constructor_error() -> ! {
    crate::fs::validate::throw_type_error_with_code(
        "Constructor cannot be called",
        "ERR_CONSTRUCT_CALL_INVALID",
    )
}

#[cfg(test)]
#[path = "messaging/constructor_tests.rs"]
mod constructor_tests;
