//! node:diagnostics_channel + supporting helpers (channel registry,
//! subscribe/unsubscribe, tracing channels) + the global Node diagnostic
//! records consumed by the OBJECT_TYPE_ERROR getters.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::thread::ThreadId;

use crate::array::{js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64};
use crate::closure::{ClosureHeader, js_closure_get_capture_f64, js_closure_set_capture_f64};
use crate::object::ObjectHeader;
use crate::string::{StringHeader, js_string_from_bytes};
use crate::thread::SerializedValue;
use crate::value::{JSValue, js_nanbox_get_pointer};

use super::*;

// ----- node:diagnostics_channel thunks (#906 follow-up) -----
//
// Pino reads `require('node:diagnostics_channel').tracingChannel('pino_asJson')`
// at top-level module init in `lib/tools.js`. Without these, the codegen
// catch-all returned TAG_TRUE so `diagChan.tracingChannel(...)` threw
// `TypeError: (boolean).tracingChannel is not a function` before any of
// pino's actual logging logic ran. Two of the thunks here construct
// non-trivial return values:
//
//   - `tracingChannel(name)` returns a TracingChannel-shaped stub object
//     whose `hasSubscribers` is `false`. Pino tests that property before
//     entering the tracing branch (`lib/tools.js::asJson`):
//         if (asJsonChan.hasSubscribers === false) {
//             return _asJson.call(this, obj, msg, num, time)
//         }
//     so the fast path is taken and `traceSync` is never invoked. The
//     returned object also carries `subscribe` / `unsubscribe` / `traceSync` /
//     `tracePromise` / `traceCallback` slots set to no-op closures, just
//     in case a consumer doesn't gate on `hasSubscribers`.
//
//   - `channel(name)` mirrors the same shape with `hasSubscribers: false`
//     and a `publish` no-op — same minimal "satisfies type probe" goal.
//
// Other entries (`subscribe`, `unsubscribe`, `hasSubscribers`)
// surface as no-op thrower thunks the same way the other submodules do —
// real-tracing semantics are a follow-up under #793.

pub(crate) extern "C" fn thunk_diag_noop(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _arg: f64,
) -> f64 {
    f64::from_bits(crate::value::JSValue::undefined().bits())
}

pub(crate) const TAG_UNDEFINED: u64 = 0x7FFC_0000_0000_0001;
pub(crate) const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
pub(crate) const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

#[derive(Hash, Eq, PartialEq, Clone)]
pub(crate) enum DiagChannelKey {
    String(String),
    Symbol(u64),
}

/// The `transform` argument remembered by `bindStore(store, transform)`.
///
/// Node distinguishes three cases (#3085): an omitted/`undefined`/`null`
/// transform (the store context is just the published `data`), a callable
/// transform (its return value becomes the context), and a *non-callable,
/// non-nullish* transform value (a number, a string, …). The last case is
/// retained — during `runStores` Node attempts to call it, fails, runs the
/// callback with no store context, and reports an uncaught
/// `TypeError: transform is not a function`. Discarding it (treating it like
/// `undefined`) was the bug.
#[derive(Clone, Copy)]
pub(crate) enum StoreTransform<V = f64> {
    /// No transform: context is the published `data` value.
    None,
    /// A callable transform closure.
    Callable(V),
    /// A bound but non-callable transform value (triggers the Node TypeError).
    NonCallable,
}

/// Root a copy of a channel's stores: a transform can unbind a later store,
/// and each call can collect.
pub(super) fn hold_stores(stores: &[(f64, StoreTransform)]) -> crate::gc::PinnedValues {
    crate::gc::PinnedValues::new(stores.iter().flat_map(|&(store, transform)| {
        let callback = match transform {
            StoreTransform::Callable(callback) => Some(callback),
            StoreTransform::None | StoreTransform::NonCallable => None,
        };
        std::iter::once(store).chain(callback)
    }))
}

pub(crate) struct DiagChannelState {
    pub(crate) name: f64,
    pub(crate) obj: *mut ObjectHeader,
    pub(crate) subscribers: Vec<f64>,
    pub(crate) stores: Vec<(f64, StoreTransform)>,
}

pub(crate) struct DiagTracingState {
    pub(crate) obj: *mut ObjectHeader,
    pub(crate) events: [i64; 5],
}

/// The event-loop/main thread is the only thread that may register
/// diagnostics subscribers/stores. `perry/thread::spawn` workers are
/// temporary runtimes with independent arenas and no persistent pump after
/// their closure returns, so keeping worker-owned callbacks would leave no
/// safe thread/lifetime for later cross-thread delivery (#1798).
static DIAG_MAIN_THREAD: OnceLock<ThreadId> = OnceLock::new();

pub fn diagnostics_channel_init_main_thread() {
    let _ = DIAG_MAIN_THREAD.set(std::thread::current().id());
}

fn is_diagnostics_main_thread() -> bool {
    DIAG_MAIN_THREAD
        .get()
        .is_some_and(|main| *main == std::thread::current().id())
}

fn ensure_subscriber_owner_thread() {
    if is_diagnostics_main_thread() {
        return;
    }
    throw_type_error_no_code(
        b"node:diagnostics_channel subscribers are only supported on Perry's main thread",
    );
}

/// Cross-thread activity count keyed by channel name.
///
/// The concrete JS channel objects and subscriber closures remain
/// thread-local because they point into the allocating thread's arena. This
/// map intentionally stores only Rust-owned keys + counts, so workers can
/// observe process-global subscriber state without touching foreign JS
/// pointers.
static DIAG_GLOBAL_ACTIVE_COUNTS: LazyLock<Mutex<HashMap<DiagChannelKey, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Publish events produced by `perry/thread` workers for subscribers owned
/// by the main/event-loop thread. The payload is arena-independent; it is
/// deserialized only when the event-loop pump drains this queue.
static DIAG_PENDING_PUBLISHES: LazyLock<Mutex<Vec<PendingDiagPublish>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));
/// turnloop P0: `DIAG_PENDING_PUBLISHES.len()`, republished under its lock
/// after every mutation, so the per-turn microtask liveness check reads one
/// atomic instead of locking (and first-touch initializing) the queue.
static DIAG_PENDING_PUBLISHES_LEN: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

struct PendingDiagPublish {
    key: DiagChannelKey,
    data: SerializedValue,
    origin_thread: ThreadId,
    local_delivered: bool,
}

fn cross_thread_key(key: &DiagChannelKey) -> Option<DiagChannelKey> {
    match key {
        DiagChannelKey::String(_) => Some(key.clone()),
        // Symbols are arena/runtime objects in Perry today. Treat them as
        // thread-local until the runtime has a real cross-thread symbol table.
        DiagChannelKey::Symbol(_) => None,
    }
}

fn global_active_count(key: &DiagChannelKey) -> usize {
    let Some(key) = cross_thread_key(key) else {
        return 0;
    };
    DIAG_GLOBAL_ACTIVE_COUNTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
        .copied()
        .unwrap_or(0)
}

fn adjust_global_active_count_for_name(name: f64, delta: isize) {
    let Some(key) = channel_key(name).and_then(|k| cross_thread_key(&k)) else {
        return;
    };
    let mut counts = DIAG_GLOBAL_ACTIVE_COUNTS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = counts.entry(key.clone()).or_insert(0);
    if delta >= 0 {
        *entry = entry.saturating_add(delta as usize);
    } else {
        *entry = entry.saturating_sub(delta.unsigned_abs());
    }
    if *entry == 0 {
        counts.remove(&key);
    }
}

fn adjust_global_active_count_for_channel(id: i64, delta: isize) {
    let name = DIAG_CHANNELS.with(|m| m.borrow().get(&id).map(|c| c.name));
    if let Some(name) = name {
        adjust_global_active_count_for_name(name, delta);
    }
}

pub(crate) fn enqueue_cross_thread_publish(key: DiagChannelKey, data: f64, local_delivered: bool) {
    let Some(key) = cross_thread_key(&key) else {
        return;
    };
    let data = unsafe { crate::thread::serialize_nanbox_for_thread(data.to_bits()) };
    let origin_thread = std::thread::current().id();
    {
        let mut pending = DIAG_PENDING_PUBLISHES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        pending.push(PendingDiagPublish {
            key,
            data,
            origin_thread,
            local_delivered,
        });
        DIAG_PENDING_PUBLISHES_LEN.store(pending.len(), std::sync::atomic::Ordering::Release);
    }
    crate::event_pump::js_notify_main_thread();
}

pub fn diagnostics_channel_has_pending_publishes() -> bool {
    DIAG_PENDING_PUBLISHES_LEN.load(std::sync::atomic::Ordering::Acquire) != 0
}

/// Drain worker-originated diagnostics publishes on the current event-loop
/// thread. This must be called from a thread whose local diagnostics registry
/// owns the subscriber closures; in the normal executable this is the main
/// thread's microtask/event-loop pump.
pub fn diagnostics_channel_process_pending() -> i32 {
    let current_thread = std::thread::current().id();
    let pending = {
        let mut pending = DIAG_PENDING_PUBLISHES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        DIAG_PENDING_PUBLISHES_LEN.store(0, std::sync::atomic::Ordering::Release);
        std::mem::take(&mut *pending)
    };
    let mut delivered = 0i32;
    let mut retained = Vec::new();
    for item in pending {
        if item.local_delivered && item.origin_thread == current_thread {
            // The publishing thread already invoked its local subscribers
            // synchronously. Dropping this copy prevents a later same-thread
            // pump from delivering the event twice; any cross-thread delivery
            // remains the responsibility of another thread's pump.
            continue;
        }
        let id = DIAG_CHANNEL_BY_KEY.with(|m| m.borrow().get(&item.key).copied());
        let Some(id) = id else {
            // This thread does not own a channel object for the publish. Keep
            // the item queued so a later main/event-loop-thread drain can
            // deliver it instead of silently swallowing worker-originated
            // publishes.
            retained.push(item);
            continue;
        };
        let data = unsafe { crate::thread::deserialize_nanbox_on_current_thread(&item.data) };
        publish_channel_local(id, f64::from_bits(data));
        delivered += 1;
    }
    if !retained.is_empty() {
        let mut pending = DIAG_PENDING_PUBLISHES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        // Preserve retained items ahead of publishes that arrived while this
        // drain was running. There is no total ordering guarantee between
        // producer threads; keeping undelivered items at the front avoids
        // starving an older event that was merely observed by the wrong
        // thread first.
        retained.append(&mut *pending);
        *pending = retained;
        DIAG_PENDING_PUBLISHES_LEN.store(pending.len(), std::sync::atomic::Ordering::Release);
    }
    delivered
}

// Known follow-ups for the thread-local state below:
//
// * #1309 — a soft cap evicts the oldest *inactive* channels (no subscribers, no
//   stores) once the map crosses `DIAG_CHANNEL_SOFT_CAP`, so a long-running
//   service that mints per-request channel names stays bounded (see
//   `evict_inactive_diag_channels_if_needed`). Full weak-collection (drop a
//   channel the moment no user reference and no subscriber remain) still
//   needs a GC post-sweep hook or a weak-ref primitive.
//
// * #1310 — the JS-owning maps are `thread_local!`, but worker publishes
//   enqueue arena-independent payloads for the main/event-loop thread
//   when a string channel has more subscribers process-wide than on this thread.
pub(crate) enum UncaughtError {
    Caught(crate::exception::Caught),
    Core(crate::error::CoreError),
}

impl UncaughtError {
    pub(super) fn value(&self) -> f64 {
        match self {
            Self::Caught(error) => error.value(),
            Self::Core(error) => error.value(),
        }
    }
    pub(super) fn scan_roots(&mut self, visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
        match self {
            Self::Caught(error) => error.scan_roots(visitor),
            Self::Core(error) => error.scan_roots(visitor),
        }
    }
}

thread_local! {
    pub(crate) static DIAG_CHANNEL_BY_KEY: RefCell<HashMap<DiagChannelKey, i64>> = RefCell::new(HashMap::new());
    pub(crate) static DIAG_CHANNELS: RefCell<HashMap<i64, DiagChannelState>> = RefCell::new(HashMap::new());
    pub(crate) static DIAG_TRACES: RefCell<HashMap<i64, DiagTracingState>> = RefCell::new(HashMap::new());
    pub(crate) static DIAG_PENDING_UNCAUGHT: RefCell<Vec<(UncaughtError, Option<crate::async_context::JobDomainToken>)>> = const { RefCell::new(Vec::new()) };
    pub(crate) static DIAG_SUPPRESS_UNCAUGHT_DRAIN: RefCell<usize> = const { RefCell::new(0) };
    pub(crate) static NEXT_DIAG_ID: RefCell<i64> = const { RefCell::new(1) };
}

pub(crate) fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}
pub(crate) fn bool_value(v: bool) -> f64 {
    f64::from_bits(if v { TAG_TRUE } else { TAG_FALSE })
}

pub(crate) fn boxed_ptr<T>(p: *const T) -> f64 {
    f64::from_bits(JSValue::pointer(p as *const u8).bits())
}

pub(crate) fn decode_string_value(value: f64) -> Option<String> {
    let bits = crate::value::flat_string_bits(value.to_bits());
    if crate::value::is_short_string_bits(bits) {
        let js = crate::value::JSValue::from_bits(bits);
        let mut buf = [0u8; crate::value::SHORT_STRING_MAX_LEN];
        let len = js.short_string_to_buf(&mut buf);
        return Some(String::from_utf8_lossy(&buf[..len]).into_owned());
    }
    if !crate::value::is_heap_string_bits(bits) {
        return None;
    }
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return None;
    }
    unsafe {
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let bytes = std::slice::from_raw_parts(data, (*ptr).byte_len as usize);
        Some(String::from_utf8_lossy(bytes).into_owned())
    }
}

pub(crate) fn channel_key(name: f64) -> Option<DiagChannelKey> {
    if let Some(s) = decode_string_value(name) {
        return Some(DiagChannelKey::String(s));
    }
    let bits = name.to_bits();
    let tag = bits & 0xFFFF_0000_0000_0000;
    if tag == crate::value::POINTER_TAG && unsafe { crate::symbol::js_is_symbol(name) } != 0 {
        return Some(DiagChannelKey::Symbol(bits));
    }
    None
}

/// True when `value` is a JS Symbol. `channel(symbol)` accepts symbols, but
/// `tracingChannel(nameOrChannels)` rejects them (#3084) — Node's validator
/// only allows a string name or a channel-object map there.
fn is_symbol_value(value: f64) -> bool {
    let bits = value.to_bits();
    let tag = bits & 0xFFFF_0000_0000_0000;
    tag == crate::value::POINTER_TAG && unsafe { crate::symbol::js_is_symbol(value) } != 0
}

/// Throw the Node `ERR_INVALID_ARG_TYPE` that `tracingChannel(symbol)` raises:
/// `The "nameOrChannels" argument must be of type string or an instance of
/// TracingChannel or Object. Received type symbol (Symbol(<desc>))`.
fn throw_tracing_channel_symbol(value: f64) -> ! {
    let desc = unsafe { crate::symbol::js_symbol_description(value) };
    let inner = decode_string_value(desc).unwrap_or_default();
    let msg = format!(
        "The \"nameOrChannels\" argument must be of type string or an instance \
         of TracingChannel or Object. Received type symbol (Symbol({inner}))"
    );
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    register_error_code(s, "ERR_INVALID_ARG_TYPE");
    let err = crate::error::CoreError::type_error(s);
    crate::exception::throw_core(err)
}

pub(crate) fn diagnostics_channel_is_channel_instance_value(value: f64) -> bool {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_pointer() {
        return false;
    }
    let ptr = js_value.as_pointer::<ObjectHeader>();
    DIAG_CHANNELS.with(|channels| {
        channels
            .borrow()
            .values()
            .any(|channel| std::ptr::eq(channel.obj, ptr))
    })
}

#[derive(Default)]
pub(crate) struct ErrorDiagnostics {
    code: Option<std::borrow::Cow<'static, str>>,
    /// Node raises the error from its JavaScript layer, whose errors print
    /// `Name [CODE]: message`.
    node_internal: bool,
    syscall: Option<std::borrow::Cow<'static, str>>,
    /// A number, or `undefined` for an error Node gives an `errno` key it
    /// cannot fill (c-ares).
    errno: Option<f64>,
    path: Option<String>,
    dest: Option<String>,
    hostname: Option<String>,
}

thread_local! {
    /// Diagnostics staged by the freshly allocated message until `alloc_error`
    /// writes them onto the Error that owns them. Registration precedes
    /// construction at the runtime/stdlib call sites; `alloc_error` drains this
    /// entry before doing any GC-capable allocation, so a message relocation
    /// can never strand a pending record.
    static PENDING_ERROR_DIAGNOSTICS: RefCell<HashMap<usize, ErrorDiagnostics>> =
        RefCell::new(HashMap::new());
}

fn with_pending_error_diagnostics(
    message_ptr: *const StringHeader,
    update: impl FnOnce(&mut ErrorDiagnostics),
) {
    if message_ptr.is_null() {
        return;
    }
    PENDING_ERROR_DIAGNOSTICS.with(|m| {
        update(m.borrow_mut().entry(message_ptr as usize).or_default());
    });
}

/// Remove the construction-stage diagnostics for `message_ptr` before an
/// Error constructor reaches its first GC point.
pub(crate) fn take_pending_error_diagnostics(
    message_ptr: *const StringHeader,
) -> Option<ErrorDiagnostics> {
    if message_ptr.is_null() {
        return None;
    }
    PENDING_ERROR_DIAGNOSTICS.with(|m| m.borrow_mut().remove(&(message_ptr as usize)))
}

/// Write a staged diagnostic record onto its Error as ordinary own properties,
/// in the order Node's `uvException` installs them.
///
/// # Safety
/// `error` roots a live `ErrorHeader`.
pub(crate) unsafe fn install_error_diagnostics(
    error: &crate::gc::RuntimeHandle<'_>,
    diagnostics: Option<ErrorDiagnostics>,
) {
    let Some(diagnostics) = diagnostics else {
        return;
    };
    let put = |key: &str, value: f64| {
        error.with_mut_ptr(|error: *mut u8| set_error_user_prop(error as usize, key, value));
    };
    let put_str = |key: &str, text: &str| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let text = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        let value = scope.root_nanbox_f64(crate::value::js_nanbox_string(text as i64));
        put(key, value.get_nanbox_f64());
    };
    if let Some(errno) = diagnostics.errno {
        put("errno", errno);
    }
    if let Some(code) = diagnostics.code {
        put_str("code", &code);
        if diagnostics.node_internal {
            error.with_mut_ptr(|error| crate::error::error_mark_node_internal(error));
        }
    }
    if let Some(syscall) = diagnostics.syscall {
        put_str("syscall", &syscall);
    }
    for (key, value) in [
        ("path", &diagnostics.path),
        ("dest", &diagnostics.dest),
        ("hostname", &diagnostics.hostname),
    ] {
        if let Some(value) = value {
            put_str(key, value);
        }
    }
}

pub(crate) fn register_error_code(message_ptr: *const StringHeader, code: &'static str) {
    register_error_code_pub(message_ptr, code);
}

/// `register_error_code` for crate-external callers.
///
/// Registration must immediately precede construction of the Error that owns
/// `message_ptr`. `alloc_error` drains this construction-stage record before
/// its first GC point and writes it onto the resulting Error.
pub fn register_error_code_pub(
    message_ptr: *const StringHeader,
    code: impl Into<std::borrow::Cow<'static, str>>,
) {
    let code = code.into();
    with_pending_error_diagnostics(message_ptr, |diagnostics| {
        diagnostics.node_internal = code.starts_with("ERR_");
        diagnostics.code = Some(code);
    });
}

/// The Error's own `code` when it is one of Node's internal errors: the code
/// Node prints in an `Error [CODE]: message` header.
pub fn error_code_for_error(error_ptr: *const crate::error::ErrorHeader) -> Option<String> {
    // SAFETY: a non-null `error_ptr` names a live ErrorHeader.
    if error_ptr.is_null() || !unsafe { crate::error::error_is_node_internal(error_ptr) } {
        return None;
    }
    error_own_string(error_ptr, "code")
}

/// The Error's own string-valued property `key`.
pub fn error_own_string(error_ptr: *const crate::error::ErrorHeader, key: &str) -> Option<String> {
    crate::string::with_string_value_bytes(error_user_prop(error_ptr as usize, key)?, |bytes| {
        String::from_utf8_lossy(bytes).into_owned()
    })
}

/// Stage a Node-style `syscall` string for the Error constructed from this
/// message.
pub fn register_error_syscall(
    message_ptr: *const StringHeader,
    syscall: impl Into<std::borrow::Cow<'static, str>>,
) {
    let syscall = syscall.into();
    with_pending_error_diagnostics(message_ptr, |diagnostics| {
        diagnostics.syscall = Some(syscall)
    });
}

/// Stage a Node-style negative libuv errno for the Error constructed from this
/// message.
pub fn register_error_errno(message_ptr: *const StringHeader, errno: i32) {
    with_pending_error_diagnostics(message_ptr, |diagnostics| {
        diagnostics.errno = Some(errno as f64)
    });
}

/// Stage an `errno` key whose value is `undefined`, as on Node's c-ares errors.
pub fn register_error_errno_undefined(message_ptr: *const StringHeader) {
    with_pending_error_diagnostics(message_ptr, |diagnostics| {
        diagnostics.errno = Some(f64::from_bits(JSValue::undefined().bits()))
    });
}

/// Stage a Node-style `path` string for the Error constructed from this
/// message.
pub fn register_error_path(message_ptr: *const StringHeader, path: String) {
    with_pending_error_diagnostics(message_ptr, |diagnostics| diagnostics.path = Some(path));
}

/// Stage a Node-style `hostname` string for the Error constructed from this
/// message. Node's c-ares `dns.resolve*`/`dns.reverse` failures carry the
/// queried hostname (or address) on `err.hostname`.
pub fn register_error_hostname(message_ptr: *const StringHeader, hostname: String) {
    with_pending_error_diagnostics(message_ptr, |diagnostics| {
        diagnostics.hostname = Some(hostname)
    });
}

/// Stage a Node-style `dest` string for the Error constructed from this
/// message. Node sets `dest` on two-path fs errors (rename/copyFile/link/
/// symlink) alongside `path`.
pub fn register_error_dest(message_ptr: *const StringHeader, dest: String) {
    with_pending_error_diagnostics(message_ptr, |diagnostics| diagnostics.dest = Some(dest));
}

mod user_props;
pub use user_props::{error_user_prop, error_user_props, set_error_user_prop};

pub(crate) fn throw_invalid_arg() -> ! {
    let msg = b"The argument is invalid";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    register_error_code(s, "ERR_INVALID_ARG_TYPE");
    let err = crate::error::CoreError::type_error(s);
    crate::exception::throw_core(err)
}

pub(crate) fn throw_type_error_no_code(message: &[u8]) -> ! {
    let s = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let err = crate::error::CoreError::type_error(s);
    crate::exception::throw_core(err)
}

/// Build (but do not throw) the `TypeError: transform is not a function`
/// error that a non-callable `bindStore` transform produces during
/// `runStores`. Returned as a NaN-boxed value so it can be scheduled as an
/// uncaught exception rather than thrown synchronously (#3085).
pub(crate) fn make_transform_not_a_function_error() -> crate::error::CoreError {
    let msg = b"transform is not a function";
    let s = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);

    crate::error::CoreError::type_error(s)
}

pub(crate) fn next_diag_id() -> i64 {
    NEXT_DIAG_ID.with(|n| {
        let mut n = n.borrow_mut();
        let id = *n;
        *n += 1;
        id
    })
}

pub(crate) fn valid_closure_value(v: f64) -> bool {
    let raw = crate::value::js_nanbox_get_pointer(v) as usize;
    raw >= 0x10000 && crate::closure::is_closure_ptr(raw)
}

pub(crate) fn closure_ptr(v: f64) -> *const ClosureHeader {
    crate::value::js_nanbox_get_pointer(v) as *const ClosureHeader
}

pub(crate) fn set_field_value(obj: *mut ObjectHeader, name: &str, value: f64) {
    // The birth of the key can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let (obj, value) = (scope.root_raw_mut_ptr(obj), scope.root_nanbox_f64(value));
    let key = js_string_from_bytes(name.as_bytes().as_ptr(), name.len() as u32);
    obj.with_mut_ptr(|obj| js_object_set_field_by_name(obj, key, value.get_nanbox_f64()));
}

pub(crate) fn get_field_value(obj: *mut ObjectHeader, name: &str) -> f64 {
    // The birth of the key can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let key = js_string_from_bytes(name.as_bytes().as_ptr(), name.len() as u32);
    obj.with_mut_ptr(|obj: *mut ObjectHeader| js_object_get_field_by_name_f64(obj, key))
}

/// A method closure capturing the channel `id`; `info` records the method
/// body's declared arity.
pub(crate) fn method_closure(info: *const crate::closure::JsFunctionInfo, id: i64) -> f64 {
    let c = js_closure_alloc(info, 1);
    crate::closure::closure_set_capture_word(c, 0, id);
    boxed_ptr(c)
}

pub(crate) fn method_id(closure: *const ClosureHeader) -> i64 {
    js_closure_get_capture_ptr(closure, 0)
}

pub(crate) fn catch_js<F: FnOnce() -> f64>(f: F) -> Result<f64, crate::exception::Caught> {
    crate::exception::catch_thrown(f)
}

pub(crate) fn schedule_uncaught(err: UncaughtError) {
    let mut domain = crate::async_context::job_domain::current();
    if !crate::async_context::job_domain::prepare_enqueue(&mut domain) {
        return;
    }
    DIAG_PENDING_UNCAUGHT.with(|q| q.borrow_mut().push((err, domain)));
}

/// Report an error a job of the drain threw, before the drain's next job. A
/// guest task's error waits for the end of the drain, which hands it to the
/// task's caller.
pub(crate) fn report_job_uncaught(err: UncaughtError) {
    schedule_uncaught(err);
    if crate::async_context::job_domain::current().is_none() {
        diagnostics_channel_drain_uncaught();
    }
}

/// The end of the thread: no turn follows that could hand the errors still
/// queued to a listener, so each goes to standard error.
pub(crate) fn print_left_uncaught() {
    let left = DIAG_PENDING_UNCAUGHT.with(|queue| std::mem::take(&mut *queue.borrow_mut()));
    if left.is_empty() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let errors: crate::gc::RootedSlice<'_> = left
        .iter()
        .map(|(error, _)| scope.root_nanbox_f64(error.value()))
        .collect();
    drop(left);
    for error in errors.iter() {
        let print = || crate::exception::print_uncaught(error.get_nanbox_f64());
        if crate::exception::catch_thrown(print).is_err() {
            eprintln!("Uncaught exception");
        }
    }
}

pub(crate) fn uncaught_work_pending() -> bool {
    DIAG_PENDING_UNCAUGHT.with(|queue| {
        queue
            .borrow()
            .iter()
            .any(|(_, domain)| crate::async_context::job_domain::eligible(domain))
    })
}

pub(crate) fn discard_cancelled_uncaught() {
    DIAG_PENDING_UNCAUGHT.with(|q| {
        q.borrow_mut()
            .retain(|(_, domain)| !crate::async_context::job_domain::cancelled(domain))
    });
}

pub fn diagnostics_channel_drain_uncaught() {
    if DIAG_SUPPRESS_UNCAUGHT_DRAIN.with(|n| *n.borrow() > 0) {
        return;
    }
    if crate::async_context::job_domain::current().is_some() {
        let error = DIAG_PENDING_UNCAUGHT.with(|q| {
            let mut q = q.borrow_mut();
            let index = q
                .iter()
                .position(|(_, domain)| crate::async_context::job_domain::eligible(domain))?;
            Some(q.remove(index).0)
        });
        if let Some(error) = error {
            // A library task must fail through its C frame, never exit its host.
            match error {
                UncaughtError::Caught(error) => crate::exception::rethrow_caught(error),
                UncaughtError::Core(error) => crate::exception::throw_core(error),
            }
        }
        return;
    }
    if DIAG_PENDING_UNCAUGHT.with(|q| q.borrow().is_empty()) {
        return;
    }
    let pending: Vec<_> = DIAG_PENDING_UNCAUGHT.with(|q| {
        q.borrow_mut()
            .extract_if(.., |(_, domain)| {
                crate::async_context::job_domain::eligible(domain)
            })
            .collect()
    });
    let scope = crate::gc::RuntimeHandleScope::new();
    let errors: crate::gc::RootedSlice<'_> = pending
        .iter()
        .map(|(err, _)| scope.root_nanbox_f64(err.value()))
        .collect();
    drop(pending);
    for err in errors.iter() {
        crate::os_hook_slots::emit_process_uncaught_exception(err.get_nanbox_f64());
    }
}

pub(crate) fn suppress_uncaught_drain<F: FnOnce() -> f64>(f: F) -> f64 {
    DIAG_SUPPRESS_UNCAUGHT_DRAIN.with(|n| *n.borrow_mut() += 1);
    let result = f();
    DIAG_SUPPRESS_UNCAUGHT_DRAIN.with(|n| {
        let mut n = n.borrow_mut();
        *n = n.saturating_sub(1);
    });
    result
}

pub(crate) fn update_channel_active(id: i64) {
    // The store may collect, and the collection borrows the map to visit it.
    let channel = DIAG_CHANNELS.with(|channels| {
        channels.borrow().get(&id).map(|ch| {
            let active = !ch.subscribers.is_empty()
                || !ch.stores.is_empty()
                || channel_key(ch.name)
                    .as_ref()
                    .is_some_and(|key| global_active_count(key) > 0);
            (ch.obj, active)
        })
    });
    if let Some((obj, active)) = channel {
        set_field_value(obj, "hasSubscribers", bool_value(active));
    }
    update_all_tracing_active();
    super::diagnostics_tail::update_all_bounded_active();
}

pub(crate) fn update_all_tracing_active() {
    let active_for = |id: i64| -> bool {
        DIAG_CHANNELS.with(|channels| {
            channels
                .borrow()
                .get(&id)
                .map(|c| !c.subscribers.is_empty() || !c.stores.is_empty())
                .unwrap_or(false)
        })
    };
    // No borrow of the map is held at a store (see `update_channel_active`).
    // The objects stay in the map, which is a root.
    let traces: Vec<(*mut ObjectHeader, bool)> = DIAG_TRACES.with(|traces| {
        traces
            .borrow()
            .values()
            .map(|trace| (trace.obj, trace.events.iter().copied().any(active_for)))
            .collect()
    });
    for (obj, active) in traces {
        set_field_value(obj, "hasSubscribers", bool_value(active));
    }
}

// #1309: soft cap on the number of live diagnostics channels. Node holds
// channels weakly — a channel with no subscribers, no bound stores, and no
// user reference is collectible. Perry can't observe "no user reference"
// without GC integration, but the unbounded-growth case the issue describes
// is a long-running service minting per-request channel names that nobody
// subscribes to (`dc.channel(`req-${id}`)`). When the map crosses the cap we
// drop the oldest *inactive* channels (no subscribers, no stores) so memory
// stays bounded. The cap is generous enough that normal programs (a handful
// of stable channel names) never trigger eviction; active channels are never
// evicted, so subscribed/published flows are unaffected.
const DIAG_CHANNEL_SOFT_CAP: usize = 8192;
const DIAG_CHANNEL_EVICT_BATCH: usize = 2048;

/// Drop the oldest inactive channels when the live-channel map crosses the
/// soft cap (#1309). Eviction happens in batches so the O(n) scan amortizes
/// across many `channel(name)` calls. Ids are monotonic, so the lowest ids
/// are the oldest. An evicted name simply re-allocates a fresh channel on the
/// next `channel(name)` — correct for the unsubscribed per-request pattern;
/// a still-held channel object whose name was evicted would dispatch against
/// a dropped id (a rare divergence accepted for the leak fix).
fn evict_inactive_diag_channels_if_needed() {
    let len = DIAG_CHANNELS.with(|m| m.borrow().len());
    if len < DIAG_CHANNEL_SOFT_CAP {
        return;
    }
    let mut victims: Vec<(i64, f64)> = DIAG_CHANNELS.with(|m| {
        let m = m.borrow();
        let mut v: Vec<(i64, f64)> = m
            .iter()
            .filter(|(_, s)| s.subscribers.is_empty() && s.stores.is_empty())
            .map(|(id, s)| (*id, s.name))
            .collect();
        crate::cold_sort::sort_by_key(&mut v, |(id, _)| *id);
        v
    });
    victims.truncate(DIAG_CHANNEL_EVICT_BATCH);
    for (id, name) in victims {
        DIAG_CHANNELS.with(|m| {
            m.borrow_mut().remove(&id);
        });
        if let Some(key) = channel_key(name) {
            DIAG_CHANNEL_BY_KEY.with(|m| {
                let mut map = m.borrow_mut();
                // Only drop the name→id mapping if it still points at the
                // channel we're evicting (a re-created channel would have
                // overwritten it with a new id).
                if map.get(&key).copied() == Some(id) {
                    map.remove(&key);
                }
            });
        }
    }
}

pub(crate) fn ensure_channel(name: f64) -> i64 {
    let key = channel_key(name).unwrap_or_else(|| throw_invalid_arg());
    if let Some(id) = DIAG_CHANNEL_BY_KEY.with(|m| m.borrow().get(&key).copied()) {
        return id;
    }
    evict_inactive_diag_channels_if_needed();
    let id = next_diag_id();
    let obj = js_object_alloc(0, 11);
    let has_global_subscribers = global_active_count(&key) > 0;
    set_field_value(obj, "name", name);
    set_field_value(obj, "hasSubscribers", bool_value(has_global_subscribers));
    set_field_value(
        obj,
        "subscribe",
        method_closure(
            crate::fn_info!(#[realm(realm_decl! { "%DiagChannelSubscribe%", provider = closure, effects = { stores(arg(0) -> pool("node:diagnostics_channel:subscribers")); returns(prim(undefined)) }, births = [Date] })] export crate::node_submodules::diagnostics::diag_channel_subscribe, 1; with_declared(1)),
            id,
        ),
    );
    set_field_value(
        obj,
        "unsubscribe",
        method_closure(
            crate::fn_info!(#[realm(realm_decl! { "%DiagChannelUnsubscribe%", provider = closure, effects = { identity(arg(0)); returns(prim(bool)) } })] export crate::node_submodules::diagnostics::diag_channel_unsubscribe, 1; with_declared(1)),
            id,
        ),
    );
    set_field_value(
        obj,
        "publish",
        method_closure(
            crate::fn_info!(#[realm(realm_decl! { "%DiagChannelPublish%", provider = closure, effects = { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [arg(0), prim(str | symbol)]); returns(prim(undefined)) } })] export crate::node_submodules::diagnostics::diag_channel_publish, 1; with_declared(1)),
            id,
        ),
    );
    set_field_value(
        obj,
        "bindStore",
        method_closure(
            crate::fn_info!(#[realm(realm_decl! { "%DiagChannelBindStore%", provider = closure, effects = { open }, births = [Date] })] export crate::node_submodules::diagnostics::diag_channel_bind_store, 2; with_declared(2)),
            id,
        ),
    );
    set_field_value(
        obj,
        "unbindStore",
        method_closure(
            crate::fn_info!(#[realm(realm_decl! { "%DiagChannelUnbindStore%", provider = closure, effects = { open } })] export crate::node_submodules::diagnostics::diag_channel_unbind_store, 1; with_declared(1)),
            id,
        ),
    );
    set_field_value(obj, "runStores", run_stores_method_closure(id));
    set_field_value(
        obj,
        "withStoreScope",
        method_closure(
            crate::fn_info!(#[realm(realm_decl! { "%DiagChannelWithStoreScope%", provider = closure, effects = { open } })] export crate::node_submodules::diagnostics_tail::diag_channel_with_store_scope, 1; with_declared(1)),
            id,
        ),
    );
    DIAG_CHANNEL_BY_KEY.with(|m| {
        m.borrow_mut().insert(key, id);
    });
    DIAG_CHANNELS.with(|m| {
        m.borrow_mut().insert(
            id,
            DiagChannelState {
                name,
                obj,
                subscribers: Vec::new(),
                stores: Vec::new(),
            },
        );
    });
    ANY_SINGLETON_ALLOCATED.store(1, Ordering::Release);
    id
}

pub(crate) fn channel_obj(id: i64) -> f64 {
    DIAG_CHANNELS.with(|m| {
        m.borrow()
            .get(&id)
            .map(|c| boxed_ptr(c.obj))
            .unwrap_or_else(undefined)
    })
}

pub(crate) fn add_subscriber(id: i64, subscriber: f64) {
    ensure_subscriber_owner_thread();
    if !valid_closure_value(subscriber) {
        throw_invalid_arg();
    }
    let mut inserted = false;
    DIAG_CHANNELS.with(|m| {
        if let Some(c) = m.borrow_mut().get_mut(&id) {
            c.subscribers.push(subscriber);
            inserted = true;
        }
    });
    if inserted {
        adjust_global_active_count_for_channel(id, 1);
    }
    update_channel_active(id);
}

pub(crate) fn remove_subscriber(id: i64, subscriber: f64) -> bool {
    let removed = DIAG_CHANNELS.with(|m| {
        if let Some(c) = m.borrow_mut().get_mut(&id) {
            let bits = subscriber.to_bits();
            if let Some(pos) = c.subscribers.iter().position(|v| v.to_bits() == bits) {
                c.subscribers.remove(pos);
                return true;
            }
        }
        false
    });
    if removed {
        adjust_global_active_count_for_channel(id, -1);
        update_channel_active(id);
    }
    removed
}

// R-HELD (ii): the one loop over the subscribers pool; a realm body that
// reaches it declares a call of the pool (`perry-gc-effects held`).
crate::realm_decl! { dispatch = { pool("node:diagnostics_channel:subscribers") } }
/// Calls the subscribers of channel `id` with `data` and the channel name.
#[inline(never)]
pub(crate) fn publish_channel_local(id: i64, data: f64) {
    // Fast path: no subscribers means publish is a no-op. Avoid the
    // Vec clone entirely. `console.*` hits this path on every call when
    // nobody is subscribed to a `console.{method}` channel.
    let (name, subscribers) = DIAG_CHANNELS.with(|m| {
        let m = m.borrow();
        match m.get(&id) {
            Some(c) if !c.subscribers.is_empty() => (c.name, c.subscribers.clone()),
            Some(c) => (c.name, Vec::new()),
            None => (undefined(), Vec::new()),
        }
    });
    if subscribers.is_empty() {
        return;
    }
    // A subscriber can collect, and can unsubscribe the ones after it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let (data, name) = (scope.root_nanbox_f64(data), scope.root_nanbox_f64(name));
    let subscribers = scope.root_nanbox_f64_slice(&subscribers);
    for subscriber in subscribers.iter() {
        // Match Node's safe subscriber behavior for the happy path; exceptions
        // propagate through Perry's exception mechanism and are catchable.
        if let Err(err) = catch_js(|| {
            js_closure_call2(
                closure_ptr(subscriber.get_nanbox_f64()),
                crate::closure::plain_call_receiver(),
                data.get_nanbox_f64(),
                name.get_nanbox_f64(),
            )
        }) {
            schedule_uncaught(UncaughtError::Caught(err));
        }
    }
}

pub(crate) fn publish_channel(id: i64, data: f64) {
    let (name, local_active_count, has_local_subscribers) = DIAG_CHANNELS.with(|m| {
        let m = m.borrow();
        match m.get(&id) {
            Some(c) => (
                c.name,
                c.subscribers.len().saturating_add(c.stores.len()),
                !c.subscribers.is_empty(),
            ),
            None => (undefined(), 0, false),
        }
    });
    let scope = crate::gc::RuntimeHandleScope::new();
    let (data, name) = (scope.root_nanbox_f64(data), scope.root_nanbox_f64(name));
    if has_local_subscribers {
        publish_channel_local(id, data.get_nanbox_f64());
    }
    let Some(key) = channel_key(name.get_nanbox_f64()) else {
        return;
    };
    let data = data.get_nanbox_f64();
    if global_active_count(&key) > local_active_count {
        crate::thread_hook_slots::enqueue_cross_thread_publish(key, data, has_local_subscribers);
    }
}

// Cached channel ids for the five `console.*` diagnostics channels.
// Zero means "not yet looked up". The cache keeps the `console.log` hot path
// cheap: load the slot, miss → check by-key map, hit → check subscriber count.
// No string formatting or string allocation happens unless a subscriber
// actually exists.
//
// #11471: per-thread, like the `DIAG_CHANNEL_BY_KEY` / `DIAG_CHANNELS` tables
// the ids index (minted by the thread-local `NEXT_DIAG_ID`). As process-global
// atomics, the first thread to resolve one pinned ITS id for every thread, so
// another thread published console args to whichever of its own channels had
// that number (or to none), and kept doing so after the first thread exited.
thread_local! {
    static CONSOLE_CHANNEL_IDS: [Cell<i64>; 5] = const {
        [Cell::new(0), Cell::new(0), Cell::new(0), Cell::new(0), Cell::new(0)]
    };
}

pub(crate) fn console_channel_slot(method: &str) -> Option<(usize, &'static str)> {
    match method {
        "log" => Some((0, "console.log")),
        "info" => Some((1, "console.info")),
        "debug" => Some((2, "console.debug")),
        "error" => Some((3, "console.error")),
        "warn" => Some((4, "console.warn")),
        _ => None,
    }
}

/// Publish the argument array for Node's console diagnostics channels.
/// Called by `builtins::console` before formatting so subscribers can inspect
/// and mutate arguments, matching Node's `console.*` integration.
pub fn diagnostics_channel_publish_console(method: &str, arr: *const crate::array::ArrayHeader) {
    // Hot path: bail out before ANY allocation when no diag channels exist
    // at all. The atomic load is roughly free on x86; `Relaxed` is fine here
    // because we don't synchronize anything beyond the flag itself.
    if ANY_SINGLETON_ALLOCATED.load(Ordering::Relaxed) == 0 {
        return;
    }
    let Some((slot, key)) = console_channel_slot(method) else {
        return;
    };
    // Resolve the channel id without allocating. If nobody has subscribed
    // (or even called `dc.channel("console.<m>")`), the by-key lookup
    // misses and we return without formatting anything.
    let mut id = CONSOLE_CHANNEL_IDS.with(|ids| ids[slot].get());
    // Fast subscriber check: if the channel exists but is empty, skip. A
    // cached id whose channel was evicted (`evict_inactive_diag_channels_if_needed`)
    // reads as `None` and is resolved again: a later `dc.channel(key)` mints a
    // NEW id, which a stale cache would never see.
    let mut subscribed = if id == 0 {
        None
    } else {
        DIAG_CHANNELS.with(|m| m.borrow().get(&id).map(|c| !c.subscribers.is_empty()))
    };
    if id == 0 || subscribed.is_none() {
        let lookup = DIAG_CHANNEL_BY_KEY.with(|m| {
            m.borrow()
                .get(&DiagChannelKey::String(key.to_string()))
                .copied()
        });
        let real_id = lookup.unwrap_or(0);
        CONSOLE_CHANNEL_IDS.with(|ids| ids[slot].set(real_id));
        if real_id == 0 {
            return;
        }
        id = real_id;
        subscribed = DIAG_CHANNELS.with(|m| m.borrow().get(&id).map(|c| !c.subscribers.is_empty()));
    }
    if subscribed != Some(true) {
        return;
    }
    let arr_value = if arr.is_null() {
        undefined()
    } else {
        boxed_ptr(arr)
    };
    publish_channel(id, arr_value);
}

pub(crate) fn run_store_wrapped(
    id: i64,
    data: f64,
    fn_value: f64,
    this_arg: f64,
    args: &[f64],
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let fn_value = scope.root_nanbox_f64(fn_value);
    let this_arg = scope.root_nanbox_f64(this_arg);
    let args = scope.root_nanbox_f64_slice(args);
    publish_channel(id, data);
    call_fn_value(
        fn_value.get_nanbox_f64(),
        this_arg.get_nanbox_f64(),
        &crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args),
    )
}

pub(crate) extern "C" fn diag_channel_subscribe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    subscriber: f64,
) -> f64 {
    add_subscriber(method_id(closure), subscriber);
    undefined()
}

pub(crate) extern "C" fn diag_channel_unsubscribe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    subscriber: f64,
) -> f64 {
    bool_value(remove_subscriber(method_id(closure), subscriber))
}

pub(crate) extern "C" fn diag_channel_publish(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    data: f64,
) -> f64 {
    publish_channel(method_id(closure), data);
    undefined()
}

pub(crate) extern "C" fn diag_channel_bind_store(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    store: f64,
    transform: f64,
) -> f64 {
    ensure_subscriber_owner_thread();
    let id = method_id(closure);
    // Omitted, explicit `undefined`, and `null` are all the no-transform
    // case in current Node: the store context is the data value. Other
    // non-callables are retained so `runStores` reports the uncaught
    // `TypeError: transform is not a function` after running the callback
    // with that store unset.
    let transform =
        if transform.to_bits() == TAG_UNDEFINED || transform.to_bits() == crate::value::TAG_NULL {
            StoreTransform::None
        } else if valid_closure_value(transform) {
            StoreTransform::Callable(transform)
        } else {
            StoreTransform::NonCallable
        };
    let mut inserted = false;
    DIAG_CHANNELS.with(|m| {
        if let Some(c) = m.borrow_mut().get_mut(&id) {
            if let Some(slot) = c
                .stores
                .iter_mut()
                .find(|(s, _)| s.to_bits() == store.to_bits())
            {
                slot.1 = transform;
            } else {
                c.stores.push((store, transform));
                inserted = true;
            }
        }
    });
    if inserted {
        adjust_global_active_count_for_channel(id, 1);
    }
    update_channel_active(id);
    undefined()
}

pub(crate) extern "C" fn diag_channel_unbind_store(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    store: f64,
) -> f64 {
    let id = method_id(closure);
    let removed = DIAG_CHANNELS.with(|m| {
        if let Some(c) = m.borrow_mut().get_mut(&id)
            && let Some(pos) = c
                .stores
                .iter()
                .position(|(s, _)| s.to_bits() == store.to_bits())
        {
            c.stores.remove(pos);
            return true;
        }
        false
    });
    if removed {
        adjust_global_active_count_for_channel(id, -1);
        update_channel_active(id);
    }
    bool_value(removed)
}

pub(crate) fn call_store_run(store: f64, context: f64, next: f64) -> f64 {
    // The store is left on return and on a throw (`AsyncLocalStorage#run`).
    fn run_als(handle: i64, context: f64, next: f64) -> f64 {
        crate::async_context::push_store(handle, context);
        let result =
            catch_js(|| js_closure_call0(closure_ptr(next), crate::closure::plain_call_receiver()));
        crate::async_context::pop_store(handle);
        match result {
            Ok(v) => v,
            Err(err) => crate::exception::rethrow_caught(err),
        }
    }
    if let Some(token) = crate::async_context::token_from_storage_value(store) {
        return run_als(token, context, next);
    }
    if store.is_finite() {
        return run_als(store as i64, context, next);
    }
    let obj = crate::value::js_nanbox_get_pointer(store) as *mut ObjectHeader;
    let run = get_field_value(obj, "run");
    js_closure_call2(
        closure_ptr(run),
        crate::closure::plain_call_receiver(),
        context,
        next,
    )
}

pub(crate) extern "C" fn store_next_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let id = js_closure_get_capture_ptr(closure, 0);
    let data = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    let fn_value = f64::from_bits(js_closure_get_capture_ptr(closure, 2) as u64);
    let this_arg = f64::from_bits(js_closure_get_capture_ptr(closure, 3) as u64);
    // Capture slot 4 holds a NaN-boxed JS array of the trailing callback
    // arguments (everything after `thisArg` in `runStores`), so the full
    // `...args` list is forwarded — not just the first two (#3082).
    let cb_args = f64::from_bits(js_closure_get_capture_ptr(closure, 4) as u64);
    let args = unbox_arg_array(cb_args);
    run_store_wrapped(id, data, fn_value, this_arg, &args)
}

pub(crate) extern "C" fn store_chain_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let store = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let context = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    let next = f64::from_bits(js_closure_get_capture_ptr(closure, 2) as u64);
    call_store_run(store, context, next)
}

/// Build the `runStores` method closure. Its body is a synthetic-arguments
/// rest closure (fixed_arity 0) so the dispatcher bundles the FULL argument
/// list — `context`, `callback`, `thisArg`, and every trailing `...args` — into
/// a single JS array, regardless of how many arguments the caller passed
/// (#3082). A fixed five-argument `cast5` entrypoint would cap the forwarded callback
/// arguments at two.
pub(crate) fn run_stores_method_closure(id: i64) -> f64 {
    let c = js_closure_alloc(
        crate::fn_info!(#[realm(realm_decl! { "%DiagChannelRunStores%", provider = closure, effects = { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [arg(0), prim(str)]); escapes(arg(0)); calls(arg(1), this = arg(2), args = [rest(3)]); returns(returned(1)) } })] export crate::node_submodules::diagnostics::diag_channel_run_stores, 1; with_rest_kind(0, crate::closure::FN_REST_SYNTHETIC_ARGUMENTS)),
        1,
    );
    crate::closure::closure_set_capture_word(c, 0, id);
    boxed_ptr(c)
}

/// Build the `traceCallback` method closure. Like `runStores`, its body is a
/// synthetic-arguments closure so the FULL argument list — `fn`, `position`,
/// `context`, `thisArg`, and every trailing `...args` — is bundled into one JS
/// array, letting `traceCallback` honor `position` and forward all surrounding
/// arguments (#3086). A fixed seven-argument `cast7` entrypoint would ignore `position`
/// and drop extra arguments.
pub(crate) fn trace_callback_method_closure(id: i64) -> f64 {
    let c = js_closure_alloc(diagnostics_trace::diag_trace_callback_info(), 1);
    crate::closure::closure_set_capture_word(c, 0, id);
    boxed_ptr(c)
}

/// Build a NaN-boxed JS array value from a slice of callback arguments.
///
/// # Safety
/// Allocates on the current thread's arena; callers must ensure the runtime
/// is initialized (always true on the diagnostics_channel call path).
unsafe fn build_arg_array(values: &[f64]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = scope.root_nanbox_f64_slice(values);
    let mut arr = js_array_alloc(values.len() as u32);
    for v in &values {
        arr = js_array_push_f64(arr, v.get_nanbox_f64());
    }
    boxed_ptr(arr)
}

/// Decode a NaN-boxed JS array value into a `Vec<f64>` of its elements.
/// Returns an empty vec for null/non-array inputs.
pub(crate) fn unbox_arg_array(arr_value: f64) -> crate::gc::HeldValues {
    let arr = js_nanbox_get_pointer(arr_value) as *const crate::array::ArrayHeader;
    if arr.is_null() {
        return crate::gc::HeldValues::new();
    }
    let len = js_array_length(arr);
    let mut out = crate::gc::HeldValues::with_capacity(len as usize);
    for i in 0..len {
        out.push(js_array_get_f64(arr, i));
    }
    out
}

pub(crate) extern "C" fn diag_channel_run_stores(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    all_args: f64,
) -> f64 {
    let id = method_id(closure);
    // `all_args` is the synthetic-arguments rest array: [context, callback,
    // thisArg, ...args]. Split it back into the documented parameters and the
    // trailing callback argument list (#3082).
    let all = unbox_arg_array(all_args);
    let undef = f64::from_bits(crate::value::TAG_UNDEFINED);
    let data = all.first().copied().unwrap_or(undef);
    let fn_value = all.get(1).copied().unwrap_or(undef);
    let this_arg = all.get(2).copied().unwrap_or(undef);
    let cb_args: Vec<f64> = if all.len() > 3 {
        all[3..].to_vec()
    } else {
        Vec::new()
    };
    run_stores(id, data, fn_value, this_arg, &cb_args)
}

/// Whether channel `id` has a bound store (`bindStore`).
pub(crate) fn channel_has_stores(id: i64) -> bool {
    DIAG_CHANNELS.with(|m| m.borrow().get(&id).is_some_and(|c| !c.stores.is_empty()))
}

/// A store bound to a channel and its transform, each in a root.
type RootedStore<'scope> = (
    crate::gc::RuntimeHandle<'scope>,
    StoreTransform<crate::gc::RuntimeHandle<'scope>>,
);

pub(crate) fn root_stores(
    scope: &crate::gc::RuntimeHandleScope,
    stores: Vec<(f64, StoreTransform)>,
) -> Vec<RootedStore<'_>> {
    let root = |(store, transform)| {
        let transform = match transform {
            StoreTransform::None => StoreTransform::None,
            StoreTransform::Callable(t) => StoreTransform::Callable(scope.root_nanbox_f64(t)),
            StoreTransform::NonCallable => StoreTransform::NonCallable,
        };
        (scope.root_nanbox_f64(store), transform)
    };
    stores.into_iter().map(root).collect()
}

/// The context a store is entered with for `data`. `None` when its transform
/// threw or is no function: the error is reported and the store left out.
pub(crate) fn store_context(
    transform: &StoreTransform<crate::gc::RuntimeHandle<'_>>,
    data: &crate::gc::RuntimeHandle<'_>,
) -> Option<f64> {
    let error = match transform {
        StoreTransform::None => return Some(data.get_nanbox_f64()),
        StoreTransform::Callable(t) => match catch_js(|| {
            js_closure_call1(
                closure_ptr(t.get_nanbox_f64()),
                crate::closure::plain_call_receiver(),
                data.get_nanbox_f64(),
            )
        }) {
            Ok(context) => return Some(context),
            Err(err) => UncaughtError::Caught(err),
        },
        // Node calls the stored transform; a non-callable value throws
        // `TypeError: transform is not a function`.
        StoreTransform::NonCallable => UncaughtError::Core(make_transform_not_a_function_error()),
    };
    schedule_uncaught(error);
    None
}

/// `channel.runStores(data, fn, thisArg, ...args)` of channel `id`: enter
/// every bound store with its (transformed) context, then publish `data`
/// and call `fn` with `thisArg` and `args` inside them (Node's
/// `Channel#runStores`).
pub(crate) fn run_stores(id: i64, data: f64, fn_value: f64, this_arg: f64, cb_args: &[f64]) -> f64 {
    let stores = DIAG_CHANNELS.with(|m| {
        m.borrow()
            .get(&id)
            .map(|c| c.stores.clone())
            .unwrap_or_default()
    });
    if stores.is_empty() {
        return run_store_wrapped(id, data, fn_value, this_arg, cb_args);
    }
    // The births below and each transform can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let data = scope.root_nanbox_f64(data);
    let fn_value = scope.root_nanbox_f64(fn_value);
    let this_arg = scope.root_nanbox_f64(this_arg);
    // The list of handles is no memory a collection reads.
    let _held = hold_stores(&stores);
    let stores = root_stores(&scope, stores);
    // Re-bundle the trailing callback arguments into a JS array so the chained
    // store-`run` thunk can forward the full list (closure captures are
    // fixed-width scalar slots, so the variadic tail rides in a single array
    // handle).
    let cb_args_arr = scope.root_nanbox_f64(unsafe { build_arg_array(cb_args) });
    let next = js_closure_alloc(crate::fn_info!(store_next_thunk, 0; with_declared(0)), 5);
    crate::closure::closure_set_capture_word(next, 0, id);
    js_closure_set_capture_ptr(next, 1, data.get_nanbox_u64() as i64);
    js_closure_set_capture_ptr(next, 2, fn_value.get_nanbox_u64() as i64);
    js_closure_set_capture_ptr(next, 3, this_arg.get_nanbox_u64() as i64);
    js_closure_set_capture_ptr(next, 4, cb_args_arr.get_nanbox_u64() as i64);
    let next_value = scope.root_nanbox_f64(boxed_ptr(next));
    let context_root = scope.root_nanbox_u64(crate::value::TAG_UNDEFINED);
    for (store, transform) in stores.into_iter().rev() {
        let Some(context) = store_context(&transform, &data) else {
            continue;
        };
        context_root.set_nanbox_f64(context);
        let chain = js_closure_alloc(crate::fn_info!(store_chain_thunk, 0; with_declared(0)), 3);
        js_closure_set_capture_ptr(chain, 0, store.get_nanbox_u64() as i64);
        js_closure_set_capture_ptr(chain, 1, context_root.get_nanbox_u64() as i64);
        js_closure_set_capture_ptr(chain, 2, next_value.get_nanbox_u64() as i64);
        next_value.set_nanbox_f64(boxed_ptr(chain));
    }
    suppress_uncaught_drain(|| {
        js_closure_call0(
            closure_ptr(next_value.get_nanbox_f64()),
            crate::closure::plain_call_receiver(),
        )
    })
}

pub(crate) extern "C" fn thunk_diag_channel(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    name: f64,
) -> f64 {
    let _ = closure;
    channel_obj(ensure_channel(name))
}

pub(crate) extern "C" fn thunk_diag_subscribe(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    name: f64,
    subscriber: f64,
) -> f64 {
    let id = ensure_channel(name);
    add_subscriber(id, subscriber);
    undefined()
}

pub(crate) extern "C" fn thunk_diag_unsubscribe(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    name: f64,
    subscriber: f64,
) -> f64 {
    let id = ensure_channel(name);
    bool_value(remove_subscriber(id, subscriber))
}

pub(crate) extern "C" fn thunk_diag_has_subscribers(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    name: f64,
) -> f64 {
    let key = match channel_key(name) {
        Some(k) => k,
        None => return bool_value(false),
    };
    if global_active_count(&key) > 0 {
        return bool_value(true);
    }
    let active = DIAG_CHANNEL_BY_KEY.with(|by_key| {
        by_key
            .borrow()
            .get(&key)
            .copied()
            .and_then(|id| {
                DIAG_CHANNELS.with(|channels| {
                    channels
                        .borrow()
                        .get(&id)
                        .map(|c| !c.subscribers.is_empty() || !c.stores.is_empty())
                })
            })
            .unwrap_or(false)
    });
    bool_value(active)
}

pub(crate) extern "C" fn thunk_diag_tracing_channel(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    name_or_channels: f64,
) -> f64 {
    let id = next_diag_id();
    // `tracingChannel` accepts a string name or a channel-object map, but NOT a
    // symbol (unlike plain `channel(symbol)`). Reject symbols with Node's
    // ERR_INVALID_ARG_TYPE before the string-name branch (#3084).
    if is_symbol_value(name_or_channels) {
        throw_tracing_channel_symbol(name_or_channels);
    }
    let events = if decode_string_value(name_or_channels).is_some() {
        [
            ensure_channel(tracing_event_name(name_or_channels, "start")),
            ensure_channel(tracing_event_name(name_or_channels, "end")),
            ensure_channel(tracing_event_name(name_or_channels, "asyncStart")),
            ensure_channel(tracing_event_name(name_or_channels, "asyncEnd")),
            ensure_channel(tracing_event_name(name_or_channels, "error")),
        ]
    } else if (name_or_channels.to_bits() & crate::value::POINTER_TAG) == crate::value::POINTER_TAG
    {
        [
            channel_from_object_property(name_or_channels, "start"),
            channel_from_object_property(name_or_channels, "end"),
            channel_from_object_property(name_or_channels, "asyncStart"),
            channel_from_object_property(name_or_channels, "asyncEnd"),
            channel_from_object_property(name_or_channels, "error"),
        ]
    } else {
        throw_invalid_arg();
    };
    let obj = js_object_alloc(0, 12);
    set_field_value(obj, "start", channel_obj(events[0]));
    set_field_value(obj, "end", channel_obj(events[1]));
    set_field_value(obj, "asyncStart", channel_obj(events[2]));
    set_field_value(obj, "asyncEnd", channel_obj(events[3]));
    set_field_value(obj, "error", channel_obj(events[4]));
    set_field_value(obj, "hasSubscribers", bool_value(false));
    set_field_value(
        obj,
        "subscribe",
        method_closure(diagnostics_trace::diag_trace_subscribe_info(), id),
    );
    set_field_value(
        obj,
        "unsubscribe",
        method_closure(diagnostics_trace::diag_trace_unsubscribe_info(), id),
    );
    set_field_value(
        obj,
        "traceSync",
        method_closure(diagnostics_trace::diag_trace_sync_info(), id),
    );
    set_field_value(
        obj,
        "tracePromise",
        method_closure(diagnostics_trace::diag_trace_promise_info(), id),
    );
    set_field_value(obj, "traceCallback", trace_callback_method_closure(id));
    DIAG_TRACES.with(|m| {
        m.borrow_mut().insert(id, DiagTracingState { obj, events });
    });
    ANY_SINGLETON_ALLOCATED.store(1, Ordering::Release);
    boxed_ptr(obj)
}

// One singleton no-op closure shared by every "function" field on the
// tracingChannel / channel stubs. Kept alive for the process's lifetime
// via the same GC root scanner that protects the other submodule
// singletons (see `scan_node_submodule_singleton_roots_mut`).
thread_local! {
    pub(crate) static DIAG_NOOP_CLOSURE: RefCell<Option<*mut ClosureHeader>> = const { RefCell::new(None) };
}

#[cfg(test)]
#[path = "diagnostics_tests.rs"]
mod diagnostics_tests;

#[path = "diagnostics_trace.rs"]
mod diagnostics_trace;
pub(crate) use diagnostics_trace::{
    TracedCall, call_fn_value, channel_from_object_property, tracing_event_name,
};
