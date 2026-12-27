//! worker_threads module for Perry
//!
//! Provides parentPort and workerData support for worker processes.
//! Communication is via stdin/stdout JSON IPC:
//! - workerData: Read from PERRY_WORKER_DATA environment variable, JSON-parsed
//! - parentPort.postMessage(data): JSON-stringify data, write to stdout
//! - parentPort.on('message', callback): Async stdin reader, dispatch on main thread

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{self, BufRead, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, LazyLock, Mutex};

use perry_runtime::agent::AgentId;
use perry_runtime::closure::ClosureHeader;
use perry_runtime::messaging::port_transport::{self, Lease};
use perry_runtime::string::{js_string_from_bytes, StringHeader};
use perry_runtime::thread::{deserialize_nanbox_on_current_thread, SerializedValue};
use perry_runtime::value::JSValue;

// #7764: async-bridge entry points that exist in both feature configurations.
mod async_shim;
mod broadcast_channel;
mod channel_pump;
mod clone;
mod direct_message;
mod entry_table;
mod environment_data;
mod inbox;
mod message_port;
mod native_dispatch;
pub(crate) use native_dispatch::dispatch as dispatch_worker_threads_callable;
#[cfg(test)]
mod message_port_receiver_tests;
#[cfg(test)]
mod receive_tests;
pub(crate) use message_port::dispatch_core_operation as dispatch_message_port_core_operation;
mod parent_port;
#[cfg(test)]
mod parent_port_tests;
#[cfg(test)]
mod port_transfer_tests;
mod thread_values;
#[cfg(test)]
mod worker_constructor_tests;
mod worker_error;
#[cfg(test)]
mod worker_error_tests;
#[cfg(test)]
mod worker_metadata_tests;
mod worker_options;
use worker_error::{plain_error_message, worker_error_message};
#[cfg(test)]
mod to_string_tag_tests;
#[cfg(test)]
mod worker_owner_tests;
mod worker_pump;
mod worker_surface;

// Re-export the channel-pump entry points so `crate::worker_threads::*`
// (and the crate-root re-export in lib.rs) keep resolving them.
pub use channel_pump::{
    js_worker_threads_channels_has_pending, js_worker_threads_channels_process_pending,
};
// Same for the BroadcastChannel constructor and the main-thread pump entry
// points, which moved into sibling modules to keep this file under the
// 2000-line lint cap.
pub(crate) use broadcast_channel::dispatch_broadcast_channel_operation;
pub use broadcast_channel::js_worker_threads_broadcast_channel_new;
pub use entry_table::{js_worker_threads_register_entry, js_worker_threads_worker_new_by_spec};
pub use thread_values::{
    js_worker_threads_is_main_thread, js_worker_threads_parent_port,
    js_worker_threads_resource_limits, js_worker_threads_thread_id, js_worker_threads_thread_name,
};
pub use worker_pump::{js_worker_threads_has_pending, js_worker_threads_process_pending};

use clone::clone_message;
use message_port::message_port_object;
pub(crate) use message_port::register_codec as register_message_port_codec;
#[cfg(test)]
use worker_pump::deliver_parent_port_message;
use worker_pump::start_stdin_reader;

use worker_options::{WorkerOptions, WorkerResourceLimits};
use worker_surface::{
    empty_object, js_worker_threads_is_worker, js_worker_threads_worker_off,
    js_worker_threads_worker_on, js_worker_threads_worker_once,
    js_worker_threads_worker_post_message, js_worker_threads_worker_ref,
    js_worker_threads_worker_reload, js_worker_threads_worker_terminate,
    js_worker_threads_worker_unref, worker_id_from_receiver, worker_object, worker_profile_handle,
    worker_readable_stream_object, worker_resource_limits_object,
};

// JSON functions are in perry-stdlib/src/framework/json.rs (behind http-server feature).
// They are #[unsafe(no_mangle)] pub extern "C" so we can link to them at link time.
// JSValue is #[repr(transparent)] over u64, so it's u64 at C ABI level.
unsafe extern "C" {
    fn js_json_parse(text_ptr: *const StringHeader) -> u64; // returns JSValue bits
    fn js_json_stringify(value: f64, type_hint: u32) -> *mut StringHeader;
    fn js_v8_get_heap_statistics() -> f64;
    fn js_process_cpu_usage(prior: f64) -> f64;
    fn js_perf_event_loop_utilization(util1: f64, util2: f64) -> f64;
    fn js_nm_install_process();
}

thread_local! {
    /// Queue of pending messages (raw JSON strings) from stdin
    static PENDING_MESSAGES: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Whether the stdin reader has been started
    static STDIN_READER_STARTED: RefCell<bool> = const { RefCell::new(false) };
    /// Whether stdin has reached EOF
    static STDIN_EOF: RefCell<bool> = const { RefCell::new(false) };
    /// Same-process MessageChannel ports keyed by port id (#3157). Ids grow, so
    /// the map iterates in creation order: the order the pump visits ports in.
    static MESSAGE_PORTS: RefCell<BTreeMap<u64, MessagePortState>> = const { RefCell::new(BTreeMap::new()) };
    /// Ports whose `close` event is due, in the order they began closing. The
    /// lease travels with the id so the endpoint closes even if the port's
    /// state left `MESSAGE_PORTS` first.
    static CLOSING_PORTS: RefCell<Vec<(u64, Lease)>> = const { RefCell::new(Vec::new()) };
    /// Same-process BroadcastChannel instances keyed by channel id, which the
    /// pump visits in creation order.
    static BROADCAST_CHANNELS: RefCell<BTreeMap<u64, BroadcastChannelState>> = const { RefCell::new(BTreeMap::new()) };
    /// Monotonic counter handing out BroadcastChannel ids.
    static NEXT_BROADCAST_ID: RefCell<u64> = const { RefCell::new(10_000) };
    /// Non-zero while running inside an in-process Worker thread.
    static CURRENT_WORKER_ID: Cell<u64> = const { Cell::new(0) };
    /// The agent that created the in-process Worker running on this thread:
    /// where its `parentPort.postMessage` events are delivered.
    static CURRENT_PARENT_AGENT: Cell<AgentId> = const { Cell::new(perry_runtime::agent::PRIMARY_AGENT) };
    /// workerData for the current in-process Worker.
    static CURRENT_WORKER_DATA: RefCell<Option<u64>> = const { RefCell::new(None) };
    /// Worker threadName for the current in-process Worker.
    static CURRENT_THREAD_NAME: RefCell<String> = const { RefCell::new(String::new()) };
    /// Worker resourceLimits for the current in-process Worker.
    static CURRENT_RESOURCE_LIMITS: Cell<WorkerResourceLimits> = const { Cell::new(WorkerResourceLimits::node_default()) };
    /// Set by the Web Worker `close()` global. Checked after entry startup and
    /// after every delivered message so the worker exits without waiting for
    /// another parent command.
    static CURRENT_WORKER_CLOSE_REQUESTED: Cell<bool> = const { Cell::new(false) };
    // The mutable-root scanner registry is thread-local, so these latches must be too.
    static ENVIRONMENT_DATA_GC_REGISTERED: Cell<bool> = const { Cell::new(false) };
    static WORKER_GC_REGISTERED: Cell<bool> = const { Cell::new(false) };
}

/// Per-port state for a same-process MessageChannel (#3157). A `MessageChannel`
/// creates two ports linked as peers; `port.postMessage(v)` structured-clones
/// `v` (`clone.rs`) and enqueues it on the PEER's `inbox`. The event-loop pump drains
/// inboxes and fires the `message` callback; `receiveMessageOnPort(port)` pops a
/// single queued message synchronously without involving the pump.
#[derive(Default)]
struct MessagePortState {
    lease: Lease,
    /// NaN-boxed wrapper remains local to this agent.
    object_bits: u64,
    /// The Web Worker global's `message` listeners (the port's own listeners,
    /// node-style and EventTarget alike, live in its EventTarget list).
    message_event_cbs: Vec<EventListener>,
    /// The Web Worker global's `close` listeners.
    close_event_cbs: Vec<EventListener>,
    /// Explicit `start()` enables delivery even with only `messageerror`
    /// listeners. Removing the last `message` listener stops it again.
    started: bool,
    /// Whether a close event still needs to be delivered.
    close_pending: bool,
    close_seen: bool,
    /// Node's MessagePort handle reference state. A newly-created port is
    /// unreferenced; attaching its first message listener references it, and
    /// ref()/unref() then update this flag explicitly.
    refed: bool,
    /// The port's EventTarget reports its `message` listener count separately
    /// from the worker global's listeners.
    has_port_listeners: bool,
    /// The port's `MESSAGEPORT` async resource (node: a MessagePort is its own
    /// async resource; its message callbacks run inside it, in the context the
    /// port was created in). `None` for ports that carry no resource of their own.
    async_ids: Option<perry_runtime::async_hook_slots::AsyncResourceIds>,
}

impl MessagePortState {
    fn has_message_listeners(&self) -> bool {
        self.has_port_listeners || !self.message_event_cbs.is_empty()
    }
    fn update_listener_refs(&mut self, had_listeners: bool) {
        let listening = self.has_message_listeners();
        if listening != had_listeners {
            self.started = listening;
            self.refed = listening && !self.closed();
        }
    }
    fn closed(&self) -> bool {
        !port_transport::alive(self.lease)
    }
    fn pending(&self) -> bool {
        port_transport::pending(self.lease)
    }
    /// The peer closed, every queued message was read, and this port's own
    /// `close` event is not queued yet.
    fn peer_closed(&self) -> bool {
        !self.close_seen && port_transport::closed(self.lease)
    }
}
static NEXT_PORT_ID: AtomicU64 = AtomicU64::new(100);
fn next_port_id() -> u64 {
    NEXT_PORT_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Default)]
struct BroadcastChannelState {
    /// String-coerced channel name. Instances with equal names receive each
    /// other's posts within the current process.
    name: String,
    /// NaN-boxed BroadcastChannel object value, used as MessageEvent target.
    object_bits: u64,
    /// Queue of delivered structured clones (oldest first).
    inbox: VecDeque<SerializedValue>,
}

#[derive(Clone, Copy)]
struct EventListener {
    callback_bits: u64,
    once: bool,
}

static NEXT_WORKER_ID: AtomicU64 = AtomicU64::new(1);
static WORKERS: LazyLock<Mutex<HashMap<u64, WorkerRecord>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
/// Worker → parent events, each tagged with the agent that created the Worker
/// (#11433). Every agent's pump reaches `js_worker_threads_process_pending` —
/// a Worker's own await loop included — so an untagged queue let a Worker drain
/// the events addressed to its parent: its first `postMessage` was then
/// dispatched on the Worker's own thread, against listeners that live in the
/// parent's heap, and the parent never saw it.
static PARENT_EVENTS: LazyLock<Mutex<VecDeque<(AgentId, WorkerEvent)>>> =
    LazyLock::new(|| Mutex::new(VecDeque::new()));

type WorkerEntry = extern "C" fn();

enum WorkerCommand {
    Reload,
    DirectMessage {
        message: SerializedValue,
        source_thread_id: u64,
        ack: Sender<direct_message::DirectMessageResult>,
    },
    Terminate,
}

/// The parent's end of a worker's command channel. Every send also wakes the
/// worker's own loop: while the worker has I/O in flight it blocks in that
/// loop, not on this channel (see the wait in `js_worker_threads_worker_new`).
#[derive(Clone)]
struct WorkerSender {
    tx: Sender<WorkerCommand>,
    /// An unreadable startup leaves only the termination channel active.
    unreadable_startup: bool,
    /// The worker's agent id, published by the worker thread before it runs
    /// any JS (so before it can have I/O in flight); 0 until then.
    agent: std::sync::Arc<AtomicU64>,
    /// #12633: how `terminate()` reaches the worker while it runs JS. A
    /// `Terminate` command is read only when the worker returns to its event
    /// loop; this stops it at the next loop back-edge poll as well.
    termination: perry_runtime::loop_interrupt::TerminationHandle,
}

impl WorkerSender {
    fn new(tx: Sender<WorkerCommand>, unreadable_startup: bool) -> Self {
        Self {
            tx,
            unreadable_startup,
            agent: std::sync::Arc::new(AtomicU64::new(0)),
            termination: perry_runtime::loop_interrupt::TerminationHandle::new(),
        }
    }

    fn send(&self, command: WorkerCommand) -> Result<(), mpsc::SendError<WorkerCommand>> {
        self.tx.send(command)?;
        let agent = self.agent.load(Ordering::SeqCst);
        if agent != 0 {
            perry_runtime::event_pump::notify_agent_loop(agent);
        }
        Ok(())
    }
}

struct WorkerRecord {
    /// Agent whose heap owns the handle, callbacks, and async resources.
    owner_agent: perry_runtime::agent::AgentId,
    sender: WorkerSender,
    data_port: Lease,
    /// NaN-boxed Worker handle used as the target for property handlers such
    /// as `worker.onmessage = fn`. Kept as a mutable GC root below.
    object_bits: u64,
    listeners: HashMap<String, Vec<WorkerListener>>,
    alive: bool,
    thread_name: Arc<str>,
    resource_limits: WorkerResourceLimits,
    refed: bool,
    terminate_promises: Vec<usize>,
    async_resources: [perry_runtime::async_hook_slots::AsyncResourceIds; 3],
    async_resource_bits: [u64; 3],
}

impl WorkerRecord {
    /// Update the state queried by the owning agent's liveness check, and move
    /// that agent's live-refed count with it. Call with the `WORKERS` lock held.
    fn set_liveness(&mut self, alive: bool, refed: bool) {
        let before = self.alive && self.refed;
        self.alive = alive;
        self.refed = refed;
        match (before, alive && refed) {
            (false, true) => {
                agent_counts(self.owner_agent, true)
                    .expect("created on demand")
                    .live_refed
                    .fetch_add(1, Ordering::AcqRel);
            }
            (true, false) => {
                // A retired owner has no counts left to release.
                if let Some(counts) = agent_counts(self.owner_agent, false) {
                    let previous = counts.live_refed.fetch_sub(1, Ordering::AcqRel);
                    debug_assert!(previous > 0, "live worker count underflow");
                }
            }
            _ => {}
        }
    }
}

/// One agent's share of the process-global Worker state, kept as counters so
/// the liveness check after every callback is O(1) (#12448) instead of a scan
/// of `PARENT_EVENTS` and every `WorkerRecord` ever created under two
/// process-global locks.
#[derive(Default)]
struct AgentWorkerCounts {
    /// Entries in `PARENT_EVENTS` addressed to this agent. Changed only with
    /// the `PARENT_EVENTS` lock held.
    events: AtomicUsize,
    /// This agent's `WorkerRecord`s that are alive and refed. Changed only
    /// with the `WORKERS` lock held.
    live_refed: AtomicUsize,
}

/// Lock order: `WORKERS` / `PARENT_EVENTS` before this. The entry is removed
/// when its agent retires.
static AGENT_WORKER_COUNTS: LazyLock<Mutex<HashMap<AgentId, Arc<AgentWorkerCounts>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

thread_local! {
    static OWN_WORKER_COUNTS: RefCell<Option<(AgentId, Arc<AgentWorkerCounts>)>> =
        const { RefCell::new(None) };
}

/// `agent`'s counters; `create` adds them when missing. No TLS access: this
/// runs from the thread-exit hook too.
fn agent_counts(agent: AgentId, create: bool) -> Option<Arc<AgentWorkerCounts>> {
    let mut counts = AGENT_WORKER_COUNTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if create {
        Some(counts.entry(agent).or_default().clone())
    } else {
        counts.get(&agent).cloned()
    }
}

/// The calling agent's counters, cached per thread.
fn with_own_counts<R>(f: impl FnOnce(&AgentWorkerCounts) -> R) -> R {
    let agent = perry_runtime::agent::current_agent();
    OWN_WORKER_COUNTS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if !matches!(&*slot, Some((cached, _)) if *cached == agent) {
            // The retire hook removes the entry this creates.
            worker_pump::ensure_parent_event_retire_hook();
            *slot = Some((agent, agent_counts(agent, true).expect("created on demand")));
        }
        f(&slot.as_ref().expect("filled above").1)
    })
}

/// `perry_runtime::agent::retire_agent` hook: a retired agent is never asked
/// about its liveness again.
fn forget_agent_counts(agent: AgentId) {
    AGENT_WORKER_COUNTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&agent);
}

struct WorkerListener {
    callback_bits: u64,
    once: bool,
    /// True for listeners registered via the Web-style `addEventListener`,
    /// which receive a `MessageEvent` wrapper instead of the raw payload that
    /// the Node-style `on`/`once` listeners receive.
    web_event: bool,
    /// Set as a `once` listener runs, so that a nested emit does not repeat it.
    fired: Arc<AtomicBool>,
}

enum WorkerEvent {
    DataReady(u64),
    Online(u64),
    /// The worker ended on an uncaught exception: a clone of the thrown value.
    Error(u64, worker_error::WorkerErrorMessage),
    Exit(u64, i32),
    /// `postMessageToThread(0, ...)`: the message, its sender, the answer.
    DirectMessage(
        SerializedValue,
        u64,
        Sender<direct_message::DirectMessageResult>,
    ),
}

fn ensure_environment_data_gc_scanner() {
    ENVIRONMENT_DATA_GC_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        perry_runtime::gc::gc_register_mutable_root_scanner_named(
            "stdlib:worker_threads:environmentData",
            scan_environment_data_roots_mut,
        );
        registered.set(true);
    });
}

fn ensure_worker_gc_scanner() {
    WORKER_GC_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        perry_runtime::gc::gc_register_mutable_root_scanner_named(
            "stdlib:worker_threads:workers",
            scan_worker_roots_mut,
        );
        registered.set(true);
    });
}

fn scan_environment_data_roots_mut(visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>) {
    environment_data::scan_roots(visitor);
    // Keep MessageChannel port listener closures live + rewritten across GC
    // moves (#3157). Stored as NaN-boxed closure value bits.
    MESSAGE_PORTS.with(|ports| {
        for state in ports.borrow_mut().values_mut() {
            visitor.visit_nanbox_u64_slot(&mut state.object_bits);
            for listener in state
                .message_event_cbs
                .iter_mut()
                .chain(state.close_event_cbs.iter_mut())
            {
                visitor.visit_nanbox_u64_slot(&mut listener.callback_bits);
            }
        }
    });
    BROADCAST_CHANNELS.with(|channels| {
        for state in channels.borrow_mut().values_mut() {
            visitor.visit_nanbox_u64_slot(&mut state.object_bits);
        }
    });
}

/// #11471: `WORKERS` is process-global, but each record holds the Worker
/// object, listener closures, terminate promise and async-resource objects of
/// the thread that constructed the Worker (nested Workers are supported, so
/// that need not be the main thread). Registered before the first insert.
fn ensure_worker_thread_exit_hook_registered() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| {
        perry_runtime::arena::thread_exit::register_thread_exit_range_hook(
            release_worker_records_in_freed_ranges,
        )
    });
}

/// Thread-exit hook (#11471): drop every Worker record whose JS values live in
/// the exiting thread's arena. Such a record belongs to the dying thread (the
/// only one that can observe that Worker), so the whole record goes: its
/// liveness state is released first, and dropping its command
/// `Sender` disconnects the child's receive loop, which ends it as a parent
/// exit should. Runs in a TLS destructor: one process-global lock, no JS.
fn release_worker_records_in_freed_ranges(freed: &perry_runtime::arena::thread_exit::FreedRanges) {
    let mut workers = WORKERS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    workers.retain(|_, worker| {
        let dead = freed.holds_bits(worker.object_bits)
            || worker
                .listeners
                .values()
                .flatten()
                .any(|listener| freed.holds_bits(listener.callback_bits))
            || worker
                .terminate_promises
                .iter()
                .any(|promise| freed.contains(*promise))
            || worker
                .async_resource_bits
                .iter()
                .any(|bits| freed.holds_bits(*bits));
        if dead {
            worker.set_liveness(false, false);
        }
        !dead
    });
}

/// #11471 test probes over `WORKERS`.
#[cfg(test)]
pub(crate) mod thread_exit_probe {
    use super::*;

    /// Insert a live, refed record for `object_bits` exactly as
    /// `js_worker_threads_worker_new` does (minus spawning the thread), with
    /// `callback_bits` as a `message` listener. Returns the worker id.
    pub(crate) fn insert_worker_for_test(object_bits: u64, callback_bits: u64) -> u64 {
        ensure_worker_thread_exit_hook_registered();
        let worker_id = NEXT_WORKER_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, _rx) = mpsc::channel::<WorkerCommand>();
        let undefined = perry_runtime::JSValue::undefined().bits();
        let mut listeners = HashMap::new();
        listeners.insert(
            "message".to_string(),
            vec![WorkerListener {
                callback_bits,
                once: false,
                web_event: false,
                fired: Arc::default(),
            }],
        );
        let mut record = WorkerRecord {
            data_port: port_transport::pair().0,
            owner_agent: perry_runtime::agent::current_agent(),
            sender: WorkerSender::new(tx, false),
            object_bits,
            listeners,
            alive: false,
            thread_name: Arc::from("metadata-test"),
            resource_limits: WorkerResourceLimits::node_default(),
            refed: false,
            terminate_promises: Vec::new(),
            async_resources: [perry_runtime::async_hook_slots::AsyncResourceIds {
                async_id: 0,
                trigger_async_id: 0,
            }; 3],
            async_resource_bits: [undefined; 3],
        };
        let mut workers = WORKERS.lock().unwrap();
        record.set_liveness(true, true);
        workers.insert(worker_id, record);
        worker_id
    }

    pub(crate) fn worker_present(worker_id: u64) -> bool {
        WORKERS.lock().unwrap().contains_key(&worker_id)
    }
}

fn scan_worker_roots_mut(visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>) {
    CURRENT_WORKER_DATA.with(|slot| {
        if let Some(bits) = slot.borrow_mut().as_mut() {
            visitor.visit_nanbox_u64_slot(bits);
        }
    });
    if let Ok(mut workers) = WORKERS.lock() {
        let owner_agent = perry_runtime::agent::current_agent();
        for worker in workers.values_mut() {
            // These records are process-global, but their GC objects belong
            // to the creating agent. Another agent must never trace or move them.
            if worker.owner_agent != owner_agent {
                continue;
            }
            visitor.visit_nanbox_u64_slot(&mut worker.object_bits);
            for listeners in worker.listeners.values_mut() {
                for listener in listeners {
                    visitor.visit_nanbox_u64_slot(&mut listener.callback_bits);
                }
            }
            for promise in &mut worker.terminate_promises {
                visitor.visit_usize_slot(promise);
            }
            for resource in &mut worker.async_resource_bits {
                visitor.visit_nanbox_u64_slot(resource);
            }
        }
    }
}

/// Unbox a NaN-boxed closure value into a `*const ClosureHeader`.
fn closure_ptr_from_bits(bits: u64) -> *const ClosureHeader {
    perry_runtime::value::js_nanbox_get_pointer(f64::from_bits(bits)) as *const ClosureHeader
}

fn string_header_to_string(str_ptr: *const StringHeader) -> Option<String> {
    unsafe { crate::common::string_from_header_lossy(str_ptr) }
}

fn string_value_to_string(value: f64) -> Option<String> {
    let raw_ptr = perry_runtime::value::js_get_string_pointer_unified(value) as *const StringHeader;
    string_header_to_string(raw_ptr)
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

fn is_undefined(value: f64) -> bool {
    JSValue::from_bits(value.to_bits()).is_undefined()
}

fn object_value(obj: *mut perry_runtime::object::ObjectHeader) -> f64 {
    f64::from_bits(JSValue::pointer(obj as *const u8).bits())
}

fn set_object_field(obj: *mut perry_runtime::object::ObjectHeader, name: &str, value: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let value = scope.root_nanbox_f64(value);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    perry_runtime::object::js_object_set_field_by_name(
        obj.get_raw_mut_ptr(),
        key,
        value.get_nanbox_f64(),
    );
}

fn get_object_field(obj: *const perry_runtime::object::ObjectHeader, name: &str) -> f64 {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    perry_runtime::object::js_object_get_field_by_name_f64(obj, key)
}

/// The realm's original constructor `name`: a port or channel this module
/// builds is born with it, whatever the global binding holds now (node never
/// reads the global object to build one).
fn get_global_constructor(name: &str) -> f64 {
    perry_runtime::object::builtin_constructor_value(name)
}

fn constructor_prototype(name: &str) -> f64 {
    let ctor = get_global_constructor(name);
    let ctor_ptr = perry_runtime::value::js_nanbox_get_pointer(ctor) as usize;
    if ctor_ptr == 0 {
        return js_undefined();
    }
    perry_runtime::closure::closure_get_dynamic_prop(ctor_ptr, "prototype")
}

fn set_object_prototype(obj: *mut perry_runtime::object::ObjectHeader, prototype: f64) {
    if obj.is_null() {
        return;
    }
    if perry_runtime::value::js_nanbox_get_pointer(prototype) != 0 {
        perry_runtime::object::js_object_set_prototype_of(object_value(obj), prototype);
    }
}

fn closure_value(info: *const perry_runtime::closure::JsFunctionInfo) -> f64 {
    let closure = perry_runtime::closure::js_closure_alloc(info, 0);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn closure_value_with_worker_id(
    info: *const perry_runtime::closure::JsFunctionInfo,
    worker_id: u64,
) -> f64 {
    let closure = perry_runtime::closure::js_closure_alloc(info, 1);
    perry_runtime::closure::closure_set_capture_word(closure, 0, worker_id as i64);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}

fn closure_arg_bits(value: f64) -> u64 {
    let ptr = perry_runtime::value::js_nanbox_get_pointer(value);
    if ptr != 0 {
        perry_runtime::value::js_nanbox_pointer(ptr).to_bits()
    } else {
        value.to_bits()
    }
}

fn captured_worker_id(closure: *const ClosureHeader) -> u64 {
    perry_runtime::closure::js_closure_get_capture_ptr(closure, 0) as u64
}

fn get_object_field_from_value(obj_value: f64, name: &str) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(obj_value);
    if perry_runtime::value::js_nanbox_get_pointer(value.get_nanbox_f64()) == 0 {
        return js_undefined();
    }
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    perry_runtime::object::js_object_get_field_by_name_f64(
        perry_runtime::value::js_nanbox_get_pointer(value.get_nanbox_f64()) as *const _,
        key,
    )
}

fn object_ptr_from_value(value: f64) -> Option<*mut perry_runtime::object::ObjectHeader> {
    if !JSValue::from_bits(value.to_bits()).is_pointer() {
        return None;
    }
    let raw = perry_runtime::value::js_nanbox_get_pointer(value) as usize;
    if raw < 0x10000 || perry_runtime::buffer::is_registered_buffer(raw) {
        return None;
    }
    unsafe {
        let header = (raw as *const u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
            as *const perry_runtime::gc::GcHeader;
        if perry_runtime::gc_type_is_not_object!((*header).obj_type) {
            return None;
        }
    }
    Some(raw as *mut perry_runtime::object::ObjectHeader)
}

fn array_ptr_from_value(value: f64) -> Option<*mut perry_runtime::array::ArrayHeader> {
    if !JSValue::from_bits(value.to_bits()).is_pointer() {
        return None;
    }
    let raw = perry_runtime::value::js_nanbox_get_pointer(value) as usize;
    if raw < 0x10000 {
        return None;
    }
    unsafe {
        let header = (raw as *const u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
            as *const perry_runtime::gc::GcHeader;
        let obj_type = (*header).obj_type;
        if perry_runtime::gc_type_is_array!(obj_type)
            || obj_type == perry_runtime::gc::GC_TYPE_LAZY_ARRAY
        {
            return Some(raw as *mut perry_runtime::array::ArrayHeader);
        }
    }
    None
}

fn callback_bits_from_value(value: f64) -> Option<u64> {
    let bits = value.to_bits();
    let js_value = JSValue::from_bits(bits);
    if !js_value.is_pointer() {
        return None;
    }
    let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
    perry_runtime::closure::is_closure_ptr(ptr).then_some(bits)
}

fn listener_once(options: f64) -> bool {
    let Some(options) = object_ptr_from_value(options) else {
        return false;
    };
    perry_runtime::value::js_is_truthy(get_object_field(options, "once")) != 0
}

fn string_coerce(value: f64) -> f64 {
    let ptr = perry_runtime::builtins::js_string_coerce(value);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

unsafe extern "C" {
    fn js_run_agent_pumps() -> i32;
}

/// #10854: a worker must get event-loop turns, or an `async` `onmessage` handler
/// never resumes after its first `await` and the reply is never posted.
///
/// Turns are taken ONLY while the worker actually has queued work, and the
/// receive below stays blocking when it does not: polling would run JS
/// continuously alongside the main thread. Running JS only
/// while servicing a message is the same exposure a synchronous handler already
/// has.
///
/// This must NOT be the `AllowTimers` pump (`js_promise_run_microtasks`).
/// The timer store is one process-global lock partitioned by agent
/// (`timer/store.rs`), and `AllowTimers` drains more than the owner-filtered
/// tick below does. Whether the wider pump is safe here is untested —
/// establish that with a test before widening it.
/// The microtask/nextTick queues are `perry_thread_local!` either way, so
/// draining those is confined to this worker.
fn pump_worker_microtasks() {
    // One turn of the loop runs its timers and immediates once, as Node does:
    // an immediate that queues the next one leaves the poll, and with it this
    // worker's sockets and messages, a turn in between.
    let mut timers_ran = false;
    // Bounded so a job queue that re-arms itself cannot wedge the worker here.
    for _ in 0..4096 {
        // This worker's own events first (its child processes, ptys, fs
        // watchers and extension streams; every queue is filtered by owner
        // agent), so the jobs their listeners queue run in this same pass.
        let mut ran = unsafe { js_run_agent_pumps() };
        ran += perry_runtime::promise::microtasks::js_promise_run_microtasks_await_loop();
        // Owner-FILTERED timer tick: with this thread holding its own agent id
        // (see the spawn body), this fires only timers whose closures live in
        // this worker's arena. That is what lets `await` of a timer — or of
        // anything a timer ultimately resolves — resume inside a worker.
        if !std::mem::replace(&mut timers_ran, true) {
            ran += perry_runtime::timer::js_await_loop_tick_timers();
        }
        // This worker's native completions (#11433 tags each with its owner
        // agent, so this settles only promises in this worker's heap): a
        // fetch's response lands here once a turn of the worker's own loop
        // collects it, and nothing else ever settles it.
        ran += crate::worker_threads::async_shim::js_stdlib_process_pending();
        ran += js_worker_threads_channels_process_pending();
        if ran == 0 {
            break;
        }
    }
    // The microtask checkpoint: a rejection nothing handled is reported here.
    // In a worker it ends the worker (see `run_worker_body`).
    perry_runtime::promise::js_promise_report_unhandled_rejections();
}

fn queue_worker_threads_microtask() {
    let closure = perry_runtime::closure::js_closure_alloc(
        perry_runtime::fn_info!(worker_threads_channels_microtask, 0; with_declared(0)),
        0,
    );
    perry_runtime::builtins::js_queue_microtask(closure as i64);
    perry_runtime::event_pump::js_notify_main_thread();
}

extern "C" fn worker_threads_channels_microtask(
    _closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    js_worker_threads_channels_process_pending();
    js_undefined()
}

fn call_callback1(callback_bits: u64, this_bits: u64, arg: f64) {
    let closure = closure_ptr_from_bits(callback_bits);
    if closure.is_null() {
        return;
    }
    perry_runtime::closure::js_closure_call1(
        closure,
        perry_runtime::closure::JsThis(this_bits),
        arg,
    );
}

fn call_message_callback1(callback_bits: u64, this_bits: u64, arg: f64) {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(f64::from_bits(callback_bits));
    let target = scope.root_nanbox_f64(f64::from_bits(this_bits));
    let event = scope.root_nanbox_f64(arg);
    perry_runtime::event_target_hook_slots::with_message_event_dispatch(
        event.get_nanbox_f64(),
        target.get_nanbox_f64(),
        || {
            call_callback1(
                callback.get_nanbox_u64(),
                target.get_nanbox_u64(),
                event.get_nanbox_f64(),
            );
        },
    );
}

fn object_event_handler(target_bits: u64, name: &str) -> Option<u64> {
    if target_bits == 0 {
        return None;
    }
    let target = f64::from_bits(target_bits);
    let js = JSValue::from_bits(target.to_bits());
    if !js.is_pointer() {
        return None;
    }
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let target_h = scope.root_nanbox_f64(target);
    let obj = perry_runtime::value::js_nanbox_get_pointer(target_h.get_nanbox_f64())
        as *const perry_runtime::object::ObjectHeader;
    if obj.is_null() {
        return None;
    }
    // Most event slots are own data fields. The existing shape-aware byte
    // lookup also invokes own getters, without allocating a key string.
    if let Some(value) = unsafe {
        perry_runtime::object::own_property_get_by_bytes(
            obj,
            name.as_bytes(),
            target_h.get_nanbox_f64(),
        )
    } {
        return callback_bits_from_value(f64::from_bits(value.bits()));
    }
    // Missing own fields still need the normal prototype lookup.
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let obj = perry_runtime::value::js_nanbox_get_pointer(target_h.get_nanbox_f64())
        as *const perry_runtime::object::ObjectHeader;
    callback_bits_from_value(perry_runtime::object::js_object_get_field_by_name_f64(
        obj, key,
    ))
}

fn event_object(event_type: &str, target_bits: u64, data: Option<f64>) -> f64 {
    if let Some(data) = data {
        return perry_runtime::event_target_hook_slots::message_event(data);
    }
    let obj = perry_runtime::object::js_object_alloc(0, 6);
    let type_ptr = js_string_from_bytes(event_type.as_ptr(), event_type.len() as u32);
    let type_value = f64::from_bits(JSValue::string_ptr(type_ptr).bits());
    let target = f64::from_bits(target_bits);
    set_object_field(obj, "type", type_value);
    set_object_field(obj, "target", target);
    set_object_field(obj, "currentTarget", target);
    set_object_field(obj, "defaultPrevented", js_bool(false));
    let ctor = perry_runtime::object::js_object_alloc(0, 1);
    let name = js_string_from_bytes(b"Event".as_ptr(), 5);
    set_object_field(
        ctor,
        "name",
        f64::from_bits(JSValue::string_ptr(name).bits()),
    );
    set_object_field(obj, "constructor", object_value(ctor));
    object_value(obj)
}

/// worker_threads DataCloneError: matches Node's message for postMessage
/// rejections of marked-uncloneable / marked-untransferable values (#3159).
fn throw_data_clone_error(detail: &str) -> ! {
    throw_dom_exception("DataCloneError", detail)
}

fn throw_invalid_state_error(detail: &str) -> ! {
    throw_dom_exception("InvalidStateError", detail)
}

fn throw_dom_exception(name: &str, detail: &str) -> ! {
    let message = string_value(detail);
    let name = string_value(name);
    let err = perry_runtime::event_target_hook_slots::js_dom_exception_new(message, name);
    perry_runtime::exception::throw_open(f64::from_bits(JSValue::pointer(err as *const u8).bits()))
}

fn string_value(value: &str) -> f64 {
    f64::from_bits(
        JSValue::string_ptr(js_string_from_bytes(value.as_ptr(), value.len() as u32)).bits(),
    )
}

fn resolved_promise_value(value: f64) -> f64 {
    let promise = perry_runtime::js_promise_resolved(value);
    perry_runtime::value::js_nanbox_pointer(promise as i64)
}

fn event_name(value: f64) -> Option<String> {
    string_value_to_string(value)
}

fn push_parent_event(parent: AgentId, event: WorkerEvent) {
    {
        let mut events = PARENT_EVENTS.lock().unwrap();
        // A retired parent can never drain the event; its counts went with it.
        let Some(counts) = agent_counts(parent, false) else {
            return;
        };
        events.push_back((parent, event));
        counts.events.fetch_add(1, Ordering::AcqRel);
    }
    // Targeted and latching: the parent's own loop wakes even when it is
    // between its last drain and its park, and no other agent can consume the
    // wake. A process-global notify could be consumed by a sibling Worker's
    // wait, which stalled the parent until the idle cap.
    perry_runtime::event_pump::notify_agent_work(parent);
}

extern "C" fn worker_on(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    worker_add_listener(captured_worker_id(closure), event, callback, false, false)
}

extern "C" fn worker_once(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    worker_add_listener(captured_worker_id(closure), event, callback, true, false)
}

/// `worker.addEventListener(type, listener)` — Web-style listener registration
/// on the main-thread Worker handle. Unlike `on`, the listener receives a
/// `MessageEvent` (with `.data`) for "message" events.
extern "C" fn worker_add_event_listener(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    worker_add_listener(captured_worker_id(closure), event, callback, false, true)
}

/// `worker.removeEventListener(type, listener)`.
extern "C" fn worker_remove_event_listener(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    worker_remove_listener(captured_worker_id(closure), event, callback, true)
}

fn worker_listener_bits(callback: f64, web_event: bool) -> Option<u64> {
    if web_event {
        callback_bits_from_value(callback)
    } else {
        perry_runtime::validators::validate_function(callback, "listener");
        Some(closure_arg_bits(callback))
    }
}

fn worker_add_listener(
    worker_id: u64,
    event: f64,
    callback: f64,
    once: bool,
    web_event: bool,
) -> f64 {
    let Some(callback_bits) = worker_listener_bits(callback, web_event) else {
        return js_undefined();
    };
    ensure_worker_gc_scanner();
    let Some(event) = event_name(event) else {
        return js_undefined();
    };
    let mut workers = WORKERS.lock().unwrap();
    if let Some(worker) = workers.get_mut(&worker_id) {
        worker
            .listeners
            .entry(event)
            .or_default()
            .push(WorkerListener {
                callback_bits,
                once,
                web_event,
                fired: Arc::default(),
            });
    }
    js_undefined()
}

extern "C" fn worker_off(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    event: f64,
    callback: f64,
) -> f64 {
    worker_remove_listener(captured_worker_id(closure), event, callback, false)
}

fn worker_remove_listener(worker_id: u64, event: f64, callback: f64, web_event: bool) -> f64 {
    let Some(callback_bits) = worker_listener_bits(callback, web_event) else {
        return js_undefined();
    };
    let Some(event) = event_name(event) else {
        return js_undefined();
    };
    let mut workers = WORKERS.lock().unwrap();
    if let Some(worker) = workers.get_mut(&worker_id) {
        if let Some(listeners) = worker.listeners.get_mut(&event) {
            listeners.retain(|listener| listener.callback_bits != callback_bits);
        }
    }
    js_undefined()
}

unsafe extern "C" fn worker_post_message(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    args: *const f64,
    len: usize,
) -> f64 {
    let (value, transfer) = unsafe { perry_runtime::messaging::post_message_arguments(args, len) };
    worker_post_message_by_id(captured_worker_id(closure), value, transfer)
}

fn worker_post_message_by_id(worker_id: u64, value: f64, transfer: f64) -> f64 {
    let message = clone_message(value, transfer);
    let lease = WORKERS
        .lock()
        .unwrap()
        .get(&worker_id)
        .map(|worker| worker.data_port);
    if let Some(lease) = lease {
        perry_runtime::messaging::port_transfer::send(lease, message);
    }
    js_undefined()
}

extern "C" fn worker_terminate(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_terminate_by_id(captured_worker_id(closure))
}

extern "C" fn worker_reload(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_reload_by_id(captured_worker_id(closure))
}

fn worker_reload_by_id(worker_id: u64) -> f64 {
    let sender = WORKERS
        .lock()
        .unwrap()
        .get(&worker_id)
        .filter(|worker| worker.alive)
        .map(|worker| worker.sender.clone());
    if let Some(sender) = sender {
        let _ = sender.send(WorkerCommand::Reload);
    }
    js_undefined()
}

extern "C" fn worker_ref(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_ref_by_id(captured_worker_id(closure))
}

fn worker_ref_by_id(worker_id: u64) -> f64 {
    if let Some(worker) = WORKERS.lock().unwrap().get_mut(&worker_id) {
        let alive = worker.alive;
        worker.set_liveness(alive, true);
    }
    js_undefined()
}

extern "C" fn worker_unref(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_unref_by_id(captured_worker_id(closure))
}

fn worker_unref_by_id(worker_id: u64) -> f64 {
    if let Some(worker) = WORKERS.lock().unwrap().get_mut(&worker_id) {
        let alive = worker.alive;
        worker.set_liveness(alive, false);
    }
    js_undefined()
}

extern "C" fn worker_get_heap_statistics(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_get_heap_statistics_by_id(captured_worker_id(closure))
}

fn worker_get_heap_statistics_by_id(_worker_id: u64) -> f64 {
    resolved_promise_value(unsafe { js_v8_get_heap_statistics() })
}

extern "C" fn worker_cpu_usage(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    prior: f64,
) -> f64 {
    worker_cpu_usage_by_id(captured_worker_id(closure), prior)
}

fn worker_cpu_usage_by_id(_worker_id: u64, prior: f64) -> f64 {
    resolved_promise_value(unsafe { js_process_cpu_usage(prior) })
}

extern "C" fn worker_get_heap_snapshot(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
    options: f64,
) -> f64 {
    worker_get_heap_snapshot_by_id(captured_worker_id(closure), options)
}

fn worker_get_heap_snapshot_by_id(_worker_id: u64, _options: f64) -> f64 {
    resolved_promise_value(worker_readable_stream_object())
}

extern "C" fn worker_start_cpu_profile(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_start_cpu_profile_by_id(captured_worker_id(closure))
}

fn worker_start_cpu_profile_by_id(_worker_id: u64) -> f64 {
    resolved_promise_value(worker_profile_handle(0))
}

extern "C" fn worker_start_heap_profile(
    closure: *const ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    worker_start_heap_profile_by_id(captured_worker_id(closure))
}

fn worker_start_heap_profile_by_id(_worker_id: u64) -> f64 {
    resolved_promise_value(worker_profile_handle(1))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_worker_get_heap_statistics(receiver: i64) -> f64 {
    let worker_id = worker_id_from_receiver(receiver).unwrap_or(0);
    worker_get_heap_statistics_by_id(worker_id)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_worker_cpu_usage(receiver: i64, prior: f64) -> f64 {
    let worker_id = worker_id_from_receiver(receiver).unwrap_or(0);
    worker_cpu_usage_by_id(worker_id, prior)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_worker_get_heap_snapshot(receiver: i64, options: f64) -> f64 {
    let worker_id = worker_id_from_receiver(receiver).unwrap_or(0);
    worker_get_heap_snapshot_by_id(worker_id, options)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_worker_start_cpu_profile(receiver: i64) -> f64 {
    let worker_id = worker_id_from_receiver(receiver).unwrap_or(0);
    worker_start_cpu_profile_by_id(worker_id)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_worker_start_heap_profile(receiver: i64) -> f64 {
    let worker_id = worker_id_from_receiver(receiver).unwrap_or(0);
    worker_start_heap_profile_by_id(worker_id)
}

fn worker_terminate_by_id(worker_id: u64) -> f64 {
    let promise =
        unsafe { crate::worker_threads::async_shim::js_promise_new_for_native_resolution() };
    let promise_ptr = promise as usize;
    let resolved_now = {
        let mut workers = WORKERS.lock().unwrap();
        match workers.get_mut(&worker_id) {
            Some(worker) if !worker.alive => true,
            Some(worker) => {
                worker.terminate_promises.push(promise_ptr);
                // Running JS stops at its next loop back-edge; an idle worker
                // reads the command.
                worker.sender.termination.request();
                let _ = worker.sender.send(WorkerCommand::Terminate);
                false
            }
            None => true,
        }
    };
    if resolved_now {
        perry_runtime::js_promise_resolve(promise, js_undefined());
    }
    perry_runtime::value::js_nanbox_pointer(promise as i64)
}

/// worker_threads.markAsUntransferable(object)
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_mark_as_untransferable(value: f64) -> f64 {
    perry_runtime::clone_markers::mark_untransferable(value);
    js_undefined()
}

/// worker_threads.isMarkedAsUntransferable(object)
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_is_marked_as_untransferable(value: f64) -> f64 {
    let marked = perry_runtime::clone_markers::is_untransferable(value);
    js_bool(marked)
}

/// worker_threads.markAsUncloneable(object)
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_mark_as_uncloneable(value: f64) -> f64 {
    perry_runtime::clone_markers::mark_uncloneable(value);
    js_undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_move_message_port_to_context(port: f64, _context: f64) -> f64 {
    let Some(port_id) = port_id_from_object(port) else {
        return js_undefined();
    };
    if !MESSAGE_PORTS.with(|ports| ports.borrow().contains_key(&port_id)) {
        return js_undefined();
    }
    object_value(message_port_object(port_id))
}

/// worker_threads.receiveMessageOnPort(port)
///
/// Pops one queued message from `port`'s inbox synchronously (no event-loop
/// involvement). Returns `{ message: value }` when a message is available, or
/// `undefined` when the inbox is empty — matching Node (#3157).
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_receive_message_on_port(port: f64) -> f64 {
    let message = match perry_runtime::messaging::message_port_id(port) {
        Some(0) => perry_runtime::messaging::take_runtime_port_message(port),
        Some(id) => {
            let packet = MESSAGE_PORTS.with(|ports| {
                ports
                    .borrow_mut()
                    .get_mut(&id)
                    .filter(|state| state.object_bits == port.to_bits())
                    .map(|state| port_transport::receive(state.lease))
            });
            deserialize_received_message(packet.unwrap_or_else(|| invalid_receive_port()))
        }
        None => {
            let packet = BROADCAST_CHANNELS.with(|channels| {
                channels
                    .borrow_mut()
                    .values_mut()
                    .find(|state| state.object_bits == port.to_bits())
                    .map(|state| state.inbox.pop_front())
            });
            deserialize_received_message(packet.unwrap_or_else(|| invalid_receive_port()))
        }
    };
    let Some(message) = message else {
        return js_undefined();
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let message = scope.root_nanbox_f64(message);
    let obj = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0));
    set_object_field(obj.get_raw_mut_ptr(), "message", message.get_nanbox_f64());
    object_value(obj.get_raw_mut_ptr())
}

fn deserialize_received_message(message: Option<SerializedValue>) -> Option<f64> {
    message.map(|value| f64::from_bits(unsafe { deserialize_nanbox_on_current_thread(&value) }))
}

fn invalid_receive_port() -> ! {
    perry_runtime::fs::validate::throw_type_error_with_code(
        "The \"port\" argument must be a MessagePort instance",
        "ERR_INVALID_ARG_TYPE",
    )
}

/// Recover the intrinsic private ID without observable property access.
fn port_id_from_object(port: f64) -> Option<u64> {
    perry_runtime::messaging::message_port_id(port).filter(|id| *id != 0)
}

/// new worker_threads.MessageChannel()
///
/// Allocates two paired same-process ports and returns `{ port1, port2 }`.
/// Posting on one port delivers to the other's inbox (#3157).
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_message_channel_new() -> f64 {
    ensure_environment_data_gc_scanner();
    crate::worker_threads::async_shim::ensure_pump_registered();
    message_port::register_codec();
    let (a, b) = port_transport::pair();
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let port_values: Vec<_> = [a, b]
        .into_iter()
        .map(|lease| scope.root_nanbox_f64(message_port::new_owned_port(lease)))
        .collect();
    let obj = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0));
    set_object_prototype(
        obj.get_raw_mut_ptr(),
        constructor_prototype("MessageChannel"),
    );
    set_object_field(
        obj.get_raw_mut_ptr(),
        "port1",
        port_values[0].get_nanbox_f64(),
    );
    set_object_field(
        obj.get_raw_mut_ptr(),
        "port2",
        port_values[1].get_nanbox_f64(),
    );
    object_value(obj.get_raw_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_worker_new(entry_ptr: i64, options: f64) -> f64 {
    let options_state = WorkerOptions::from_value(options);
    worker_new_prepared(entry_ptr, options, options_state, None, false)
}

fn worker_new_prepared(
    entry_ptr: i64,
    options: f64,
    options_state: WorkerOptions,
    source: Option<String>,
    is_eval: bool,
) -> f64 {
    // Scheduling calls user code; finish owned preparation before entering it.
    let worker = worker_new_started(entry_ptr, options, options_state, source, is_eval);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let worker = scope.root_nanbox_f64(worker);
    worker_surface::queue_process_worker_event(worker.get_nanbox_f64());
    worker.get_nanbox_f64()
}

fn worker_new_started(
    entry_ptr: i64,
    options: f64,
    mut options_state: WorkerOptions,
    source: Option<String>,
    is_eval: bool,
) -> f64 {
    perry_runtime::snap_census::worker_spawn();
    ensure_worker_gc_scanner();
    ensure_worker_thread_exit_hook_registered();
    worker_pump::ensure_parent_event_retire_hook();
    crate::worker_threads::async_shim::ensure_pump_registered();

    let process_state = options_state
        .process_state
        .take()
        .expect("prepared Worker process state")
        .with_worker_argv(source, options_state.argv.take());
    let payload =
        match perry_runtime::exception::catch_thrown(|| environment_data::prepare(options)) {
            Ok(payload) => payload,
            Err(error) => {
                drop(process_state);
                drop(options_state);
                perry_runtime::exception::rethrow_caught(error)
            }
        };
    let worker_id = NEXT_WORKER_ID.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = mpsc::channel::<WorkerCommand>();
    let unreadable_startup = matches!(payload, SerializedValue::UnreadableMessage(_));
    let sender = WorkerSender::new(tx, unreadable_startup);
    let published_agent = sender.agent.clone();
    let termination = sender.termination.clone();
    let resource_scope = perry_runtime::gc::RuntimeHandleScope::new();
    let worker_obj = resource_scope.root_raw_mut_ptr(worker_object(worker_id, &options_state));
    let mut async_resources = [perry_runtime::async_hook_slots::AsyncResourceIds {
        async_id: 0,
        trigger_async_id: 0,
    }; 3];
    let mut resource_handles = Vec::with_capacity(3);
    for (index, type_name) in ["WORKER", "MESSAGEPORT", "MESSAGEPORT"]
        .into_iter()
        .enumerate()
    {
        let resource = perry_runtime::object::js_object_alloc_null_proto(0, 0);
        let resource_handle = resource_scope
            .root_nanbox_f64(perry_runtime::value::js_nanbox_pointer(resource as i64));
        async_resources[index] = perry_runtime::async_hook_slots::init_resource(
            type_name,
            resource_handle.get_nanbox_f64(),
            true,
        );
        resource_handles.push(resource_handle);
    }
    let async_resource_bits = [
        resource_handles[0].get_nanbox_f64().to_bits(),
        resource_handles[1].get_nanbox_f64().to_bits(),
        resource_handles[2].get_nanbox_f64().to_bits(),
    ];
    let (data_port, worker_port) = port_transport::pair();
    let worker_ticket = port_transport::commit(&[worker_port], None)
        .unwrap()
        .pop()
        .unwrap();
    port_transport::route_worker(data_port, worker_id);
    let mut record = WorkerRecord {
        data_port,
        owner_agent: perry_runtime::agent::current_agent(),
        sender,
        object_bits: object_value(worker_obj.get_raw_mut_ptr()).to_bits(),
        thread_name: Arc::from(options_state.thread_name.as_str()),
        resource_limits: options_state.resource_limits,
        listeners: HashMap::new(),
        alive: false,
        refed: false,
        terminate_promises: Vec::new(),
        async_resources,
        async_resource_bits,
    };
    let mut workers = WORKERS.lock().unwrap();
    record.set_liveness(true, true);
    workers.insert(worker_id, record);
    drop(workers);
    // This agent receives the Worker's events through a targeted wake, which
    // only latches for an agent holding a route slot.
    perry_runtime::event_pump::claim_agent_loop_route();

    let thread_options = options_state;
    // Captured on the creating thread: this Worker's events go to THIS agent.
    let parent_agent = perry_runtime::agent::current_agent();
    // #8546: the Worker re-runs its module bodies on its own thread, but it is
    // the SAME image as its parent (same code addresses, same class ids), so it
    // shares the parent's class tables instead of building a second copy. Its
    // entry's `js_gc_init` then finds an image already installed and keeps it.
    let class_image = perry_runtime::object::class_image::current_image_handle();
    // Same image, so the same module initializers: a runtime `require` of a
    // Deferred module (a function-local or conditional `require`) must find
    // its initializer on the worker too.
    let path_inits = perry_runtime::module_require::current_path_init_image();
    // #10399: a worker runs the module graph, so it needs the same stack
    // headroom as the blocking pool — the program's static TLS block is
    // carved from this same mapping (see `async_bridge::RUNTIME`).
    let spawned = std::thread::Builder::new()
        .stack_size(crate::common::thread_config::blocking_thread_stack_size())
        .spawn(move || {
            if unreadable_startup {
                // No parentPort will drain this inbox. Release queued transfers
                // while keeping the termination channel open.
                drop(payload);
                drop(worker_ticket);
                let _ = rx
                    .iter()
                    .find(|cmd| matches!(cmd, WorkerCommand::Terminate));
                push_parent_event(parent_agent, WorkerEvent::Exit(worker_id, 1));
                return;
            }
            perry_runtime::object::class_image::adopt_image(class_image);
            perry_runtime::module_require::adopt_path_init_image(path_inits);
            // #10854/#6185: claim this thread's own agent id BEFORE it can allocate
            // or enqueue anything. A `worker_threads` Worker gets its own arena and
            // GC, but it never claimed an agent, so `current_agent()` fell back to
            // `PRIMARY_AGENT` (see `agent.rs`: a thread with no agent of its own is
            // by definition a pump acting for the primary heap). The owner tag on
            // `TIMER_QUEUE`/`CALLBACK_TIMERS`/`INTERVAL_TIMERS` entries therefore
            // could not tell this worker's timers from the main thread's, in either
            // direction: the main thread fired timer closures living in this
            // worker's arena, and an owner-filtered tick here fired the main
            // thread's. The `perry/thread` workers in `thread.rs` have always done
            // this; the Web Worker path was simply missing it.
            //
            // turnloop adds a second consequence of the same omission: a thread
            // reporting `PRIMARY_AGENT` makes `agent_loop::net_available()`
            // true on a thread that cannot own the primary agent's loop, so
            // `fetch()` was accepted by the submit guard and refused a moment
            // later by `ensure_loop_with` — failing after acceptance instead of
            // taking the fallback path.
            let worker_agent = perry_runtime::agent::enter_worker_agent();
            // Claim before publishing: a send that sees the agent id must find
            // a route that keeps its wake until this worker's loop exists.
            perry_runtime::event_pump::claim_agent_loop_route();
            published_agent.store(worker_agent, Ordering::SeqCst);
            perry_runtime::loop_interrupt::install_current(termination);
            parent_port::install(&worker_ticket);
            CURRENT_WORKER_ID.with(|id| id.set(worker_id));
            CURRENT_PARENT_AGENT.with(|agent| agent.set(parent_agent));
            environment_data::install(payload);
            process_state.install();
            CURRENT_THREAD_NAME
                .with(|slot| *slot.borrow_mut() = thread_options.thread_name.clone());
            CURRENT_RESOURCE_LIMITS.with(|slot| slot.set(thread_options.resource_limits));
            CURRENT_WORKER_CLOSE_REQUESTED.with(|closed| closed.set(false));
            worker_surface::install_web_worker_globals();
            push_parent_event(parent_agent, WorkerEvent::Online(worker_id));
            inbox::install(rx);

            let entry: WorkerEntry = unsafe { std::mem::transmute(entry_ptr as usize) };
            let mut exit_code = 0;
            // An exception the worker leaves unhandled ends the worker, not
            // the process: it lands in `run_worker_body`.
            let controlled_exit = Cell::new(false);
            let result = catch_unwind(AssertUnwindSafe(|| {
                perry_runtime::exception::run_worker_body(|| {
                    let body = perry_runtime::exception::run_worker_body_caught(|| {
                        'reload: loop {
                            worker_error::run_entry(entry, is_eval);
                            // Let module-level continuations run, and report a
                            // module-level rejection nothing handled.
                            pump_worker_microtasks();
                            if CURRENT_WORKER_CLOSE_REQUESTED.with(Cell::get) {
                                break 'reload;
                            }
                            loop {
                                // Re-evaluate after every callback/checkpoint. A consumed
                                // once listener no longer references its MessagePort;
                                // timers and native completions still keep this agent alive.
                                if CURRENT_WORKER_CLOSE_REQUESTED.with(Cell::get)
                                    || perry_runtime::event_pump::perry_has_work() == 0
                                        && perry_runtime::timer::js_callback_timer_has_pending()
                                            == 0
                                {
                                    break 'reload;
                                }
                                let received = match inbox::try_recv() {
                                    Ok(command) => Ok(command),
                                    Err(mpsc::TryRecvError::Empty) => {
                                        // The agent's normal park observes its timers,
                                        // native work and notifications from the parent.
                                        perry_runtime::event_pump::js_wait_for_event();
                                        pump_worker_microtasks();
                                        continue;
                                    }
                                    Err(mpsc::TryRecvError::Disconnected) => {
                                        Err(std::sync::mpsc::RecvError)
                                    }
                                };
                                match received {
                                    Ok(WorkerCommand::Reload) => {
                                        MESSAGE_PORTS.with(|ports| {
                                            ports.borrow_mut().remove(&(parent_port::id()));
                                        });
                                        CURRENT_WORKER_CLOSE_REQUESTED
                                            .with(|closed| closed.set(false));
                                        worker_surface::install_web_worker_globals();
                                        continue 'reload;
                                    }
                                    Ok(WorkerCommand::DirectMessage {
                                        message,
                                        source_thread_id,
                                        ack,
                                    }) => {
                                        let result = direct_message::deliver_worker_message(
                                            &message,
                                            source_thread_id,
                                        );
                                        pump_worker_microtasks();
                                        let _ = ack.send(result);
                                    }
                                    Ok(WorkerCommand::Terminate) => {
                                        exit_code = 1;
                                        break 'reload;
                                    }
                                    Err(_) => break 'reload,
                                }
                            }
                        }
                        if exit_code == 0 {
                            perry_runtime::process::js_process_run_exit_sequence();
                            exit_code = perry_runtime::process::js_process_pending_exit_code();
                        }
                    });
                    match body {
                        Ok(()) => None,
                        Err(_) if perry_runtime::loop_interrupt::take_terminated() => {
                            controlled_exit.set(true);
                            None
                        }
                        Err(caught) => Some(worker_error_message(caught.value())),
                    }
                })
            }));
            // Keep diagnostic getters under the worker base and cooperative
            // interruption until capture has completed.
            let terminated =
                perry_runtime::loop_interrupt::take_terminated() || controlled_exit.get();
            let controlled_exit_code = perry_runtime::process::js_process_pending_exit_code();
            perry_runtime::loop_interrupt::clear_current();
            // This arena is about to go away; purge any queue entry still tagged
            // with this agent rather than leave it for a drain that can never
            // legally run it.
            perry_runtime::agent::retire_agent(worker_agent);

            let exit_code = match result {
                Ok(_) if terminated => controlled_exit_code,
                Ok(Ok(None)) => exit_code,
                Ok(Ok(Some(error))) => {
                    push_parent_event(parent_agent, WorkerEvent::Error(worker_id, error));
                    1
                }
                Ok(Err(thrown)) => {
                    let error = worker_error_message(thrown);
                    push_parent_event(parent_agent, WorkerEvent::Error(worker_id, error));
                    1
                }
                Err(_) => {
                    let error = plain_error_message(b"the worker thread panicked");
                    push_parent_event(parent_agent, WorkerEvent::Error(worker_id, error));
                    1
                }
            };
            push_parent_event(parent_agent, WorkerEvent::Exit(worker_id, exit_code));
        });
    if spawned.is_err() {
        let error = plain_error_message(b"the worker thread could not be started");
        push_parent_event(parent_agent, WorkerEvent::Error(worker_id, error));
        push_parent_event(parent_agent, WorkerEvent::Exit(worker_id, 1));
    }

    object_value(worker_obj.get_raw_mut_ptr())
}

pub use environment_data::{
    js_worker_threads_get_environment_data, js_worker_threads_set_environment_data,
};

/// Returns the worker-local value, or the process-mode environment payload.
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_get_worker_data() -> f64 {
    ensure_worker_gc_scanner();
    if let Some(bits) = CURRENT_WORKER_DATA.with(|slot| *slot.borrow()) {
        return f64::from_bits(bits);
    }
    // Process-mode workers do not receive an in-process clone payload.
    let data = std::env::var("PERRY_WORKER_DATA").unwrap_or_else(|_| "undefined".to_string());
    if data == "undefined" || data.is_empty() {
        return f64::from_bits(JSValue::null().bits());
    }
    // JSON-parse the data
    let ptr = js_string_from_bytes(data.as_ptr(), data.len() as u32);
    let bits = unsafe { js_json_parse(ptr) };
    f64::from_bits(bits)
}

/// parentPort.postMessage(data, transfer). Inside a Worker it clones `data`
/// to the parent; in a process worker it writes JSON to stdout.
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_post_message(data: f64, transfer: f64) -> f64 {
    let worker_id = CURRENT_WORKER_ID.with(|id| id.get());
    if worker_id != 0 {
        parent_port::worker_parent_port_object();
        return message_port::port_post_message(parent_port::id(), data, transfer);
    }
    let str_ptr = unsafe { js_json_stringify(data, 0) };
    let mut out = perry_runtime::agent_state::stdio::stdout().lock();
    if str_ptr.is_null() {
        let _ = writeln!(out, "undefined");
    } else {
        let content = unsafe {
            let len = (*str_ptr).byte_len as usize;
            let data_ptr = (str_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
            let slice = std::slice::from_raw_parts(data_ptr, len);
            String::from_utf8_lossy(slice).into_owned()
        };
        let _ = writeln!(out, "{}", content);
        let _ = out.flush();
    }
    js_undefined()
}

/// Legacy native entry: use the same listener state as MessagePort methods.
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_on(event_ptr: i64, callback: i64) -> f64 {
    parent_port::worker_parent_port_object();
    if CURRENT_WORKER_ID.with(Cell::get) == 0 {
        start_stdin_reader();
    }
    let port = parent_port::worker_parent_port_object();
    perry_runtime::event_target_hook_slots::add_node_style_listener(
        port,
        f64::from_bits(event_ptr as u64),
        perry_runtime::value::js_nanbox_pointer(callback),
        false,
    );
    js_undefined()
}

// `#[used]` keepalive anchors (#3157/#3159) — these `#[unsafe(no_mangle)]` entry points
// are emitted by codegen (native-table dispatch) and called only from generated
// `.o`. The auto-optimize whole-program-LLVM rebuild internalizes + dead-strips
// unreferenced `#[unsafe(no_mangle)]` symbols, so anchor them here. See
// [[project_auto_optimize_keepalive_3320]].
#[used(compiler)]
static KEEP_WT_MESSAGE_CHANNEL_NEW: extern "C" fn() -> f64 = js_worker_threads_message_channel_new;
#[used(compiler)]
static KEEP_WT_BROADCAST_NEW: extern "C" fn(f64) -> f64 = js_worker_threads_broadcast_channel_new;
#[used(compiler)]
static KEEP_WT_RECEIVE_MESSAGE_ON_PORT: extern "C" fn(f64) -> f64 =
    js_worker_threads_receive_message_on_port;
#[used(compiler)]
static KEEP_WT_MARK_AS_UNCLONEABLE: extern "C" fn(f64) -> f64 =
    js_worker_threads_mark_as_uncloneable;
#[used(compiler)]
static KEEP_WT_WORKER_NEW: extern "C" fn(i64, f64) -> f64 = js_worker_threads_worker_new;
#[used(compiler)]
static KEEP_WT_WORKER_NEW_BY_SPEC: extern "C" fn(f64, f64) -> f64 =
    js_worker_threads_worker_new_by_spec;
#[used(compiler)]
static KEEP_WT_REGISTER_ENTRY: unsafe extern "C" fn(*const u8, i64, i64) =
    js_worker_threads_register_entry;
#[used(compiler)]
static KEEP_WT_WORKER_POST_MESSAGE: extern "C" fn(i64, f64, f64) -> f64 =
    js_worker_threads_worker_post_message;
#[used(compiler)]
static KEEP_WT_WORKER_ON: extern "C" fn(i64, f64, i64) -> f64 = js_worker_threads_worker_on;
#[used(compiler)]
static KEEP_WT_WORKER_ONCE: extern "C" fn(i64, f64, i64) -> f64 = js_worker_threads_worker_once;
#[used(compiler)]
static KEEP_WT_WORKER_OFF: extern "C" fn(i64, f64, i64) -> f64 = js_worker_threads_worker_off;
#[used(compiler)]
static KEEP_WT_WORKER_ADD_EVENT_LISTENER: extern "C" fn(i64, f64, i64) -> f64 =
    worker_surface::js_worker_threads_worker_add_event_listener;
#[used(compiler)]
static KEEP_WT_WORKER_REMOVE_EVENT_LISTENER: extern "C" fn(i64, f64, i64) -> f64 =
    worker_surface::js_worker_threads_worker_remove_event_listener;
#[used(compiler)]
static KEEP_WT_WORKER_TERMINATE: extern "C" fn(i64) -> f64 = js_worker_threads_worker_terminate;
#[used(compiler)]
static KEEP_WT_WORKER_RELOAD: extern "C" fn(i64) -> f64 = js_worker_threads_worker_reload;
#[used(compiler)]
static KEEP_WT_IS_WORKER: extern "C" fn(f64) -> i32 = js_worker_threads_is_worker;
#[used(compiler)]
static KEEP_WT_WORKER_REF: extern "C" fn(i64) -> f64 = js_worker_threads_worker_ref;
#[used(compiler)]
static KEEP_WT_WORKER_UNREF: extern "C" fn(i64) -> f64 = js_worker_threads_worker_unref;
