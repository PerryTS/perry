//! Async bridge: settles Perry Promises from native work, on the thread that
//! owns the JS heap.
//!
//! Native work — a turnloop pool job or a plain OS thread — never builds a
//! JSValue. It queues either finished bits (`queue_promise_resolution`) or a
//! converter (`queue_deferred_resolution`), and `js_stdlib_process_pending`
//! settles the promise on the main thread.
//!
//! IMPORTANT: perry-runtime uses thread-local arenas for memory allocation.
//! This means JSValue objects created on worker threads will be allocated
//! from a different arena than the main thread, causing memory corruption.
//!
//! To avoid this, async operations should:
//! 1. NOT create JSValue objects (arrays, strings, objects) off the main thread
//! 2. Store raw Rust data and use deferred conversion callbacks
//! 3. The conversion callbacks run on the main thread during js_stdlib_process_pending
//!
//! # One queue, many agents (#11433)
//!
//! "The main thread" above means *the agent that owns the promise*. Since
//! turnloop P9 a `node:worker_threads` Worker (and a `perry/thread` worker) is
//! an agent with its own heap, its own loop, and its own call to
//! `js_stdlib_process_pending` from its await loop. The two queues below are
//! process-global, so every entry carries the [`AgentId`] it belongs to and a
//! pump settles only its own agent's entries, leaving the rest for their
//! owner — the model `perry_runtime::agent` already applies to timers and
//! thread results. Before this, whichever agent pumped first took everything:
//! the primary agent settled a Worker's `fetch` promise (running the Worker's
//! continuation on the main thread, against the main heap) and the Worker
//! settled the primary agent's, which is how
//! `node-suite/worker_threads/turnloop-p9-worker-agent-net` printed `immediate 000undefined`,
//! lost messages, and threw `Invalid response handle` about half the time.
//!
//! The owner is the agent current at *enqueue* time. A producer that queues
//! from a thread with no agent of its own — a pool job, a fallback OS thread —
//! would read as the primary agent there, so the spawn helpers capture the
//! submitting agent and re-assert it around the job with
//! [`ResolutionOwnerScope`].
//!
//! # No tokio
//!
//! This is the only async bridge perry-stdlib has. Turnloop P8 lane L split
//! the tokio current-thread runtime out of this module into a sibling
//! `tokio_bridge` behind an `async-runtime` feature; the final tokio lane
//! deleted both, together with the `perry_ffi_spawn_async` /
//! `_with_reactor` C ABI that was their last user. Every program links no
//! tokio: CPU work goes to turnloop's pool (`pool_for_promise_deferred`),
//! I/O to the owning agent's turnloop loop.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use std::sync::LazyLock as Lazy;

use perry_runtime::agent::{AgentId, current_agent};

/// Issue #859: pin a Promise so the GC can't sweep it while a pool
/// job or native thread is computing its eventual resolution.
///
/// Without pinning, the await chain has no path back to the Promise:
/// `P.next = N` is a forward edge, and after the user code yields, all
/// JS-side roots reach only `N`. The native job holds `promise_ptr`
/// as `usize`, invisible to the GC. So `js_promise_new()` in a native
/// binding + a pool submission opens a window where `P` is
/// unreachable; if GC fires during that window, `P` is swept, and
/// when the worker finally calls `js_promise_resolve(P, ...)` it
/// dereferences freed (and possibly OS-reclaimed) memory → SIGBUS.
///
/// Pin/unpin must run on the main thread. The bit is set here (right
/// before crossing the worker boundary) and cleared in
/// [`js_stdlib_process_pending`] after the queued resolution drains.
///
/// # Safety
/// `promise_ptr` must point to a live Promise allocated by
/// `js_promise_new()` — i.e. an `8-byte GcHeader`-prefixed allocation
/// in the GC arena. Callers in `spawn_for_promise[_deferred]` satisfy
/// this trivially; direct callers of [`queue_promise_resolution`] /
/// [`queue_deferred_resolution`] (fetch, zlib, etc.) must also pin
/// before handing the pointer to a worker future.
#[inline]
pub unsafe fn pin_promise_for_native_resolution(promise_ptr: usize) {
    if promise_ptr == 0 {
        return;
    }
    let header = (promise_ptr as *mut u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
        as *mut perry_runtime::gc::GcHeader;
    // `js_promise_new()` allocates in the arena (Eden) unless promise hooks are
    // active, so this pin DOES arm the copying minor's young-pin latch (#7645).
    perry_runtime::gc::pin_object(header);
}

/// Inverse of [`pin_promise_for_native_resolution`]; called from
/// `js_stdlib_process_pending` immediately before the queued
/// resolve/reject so the next GC cycle can reclaim the (now-settled)
/// promise on its normal schedule.
#[inline]
unsafe fn unpin_promise_after_native_resolution(promise_ptr: usize) {
    if promise_ptr == 0 {
        return;
    }
    let header = (promise_ptr as *mut u8).sub(perry_runtime::gc::GC_HEADER_SIZE)
        as *mut perry_runtime::gc::GcHeader;
    perry_runtime::gc::unpin_object(header);
}

/// Release the native async completion token a promise minted through
/// `perry_ffi_promise_new` still owns (#9356).
///
/// `perry_ffi_promise_new` allocates through `js_native_async_completion_new`,
/// which registers a token keyed by the promise address so the token API can
/// settle it later. perry-ffi's `JsPromise::resolve_with` / `reject_with` and
/// the legacy `resolve_*` shims do not go through the token API — they queue
/// straight into the stdlib pump and settle the promise here — so nothing ever
/// removed the token. Every native call (each mysql2 query, every bcrypt hash,
/// …) leaked one registry entry: the settled promise stayed rooted and was
/// rewritten on every minor collection, and `js_native_async_has_active`
/// reported work forever. Dropping the token here mirrors the cleanup
/// `js_native_async_process_pending` performs for token-API settlements; it
/// is a no-op for promises that never had a token.
fn release_native_async_token(promise: *mut perry_runtime::Promise) {
    perry_runtime::promise::js_native_async_drop_promise_token(promise);
}

/// Allocate a fresh Promise for cross-thread resolution. Convenience wrapper
/// for direct callers of [`queue_promise_resolution`] /
/// [`queue_deferred_resolution`] — modules that bypass
/// `spawn_for_promise[_deferred]` because their own future setup is custom.
///
/// #9552: the pin is taken by `js_promise_new_cross_thread` itself and
/// released when the promise settles, so this is now exactly that
/// constructor. Callers that reach for the bare constructor get the same
/// guarantee; this name survives for the modules that spell the intent.
///
/// # Safety
/// Same as `js_promise_new()`.
#[inline]
pub unsafe fn js_promise_new_for_native_resolution() -> *mut perry_runtime::Promise {
    ensure_gc_scanner_registered();
    perry_runtime::js_promise_new_cross_thread()
}

/// Count of in-flight `perry_ffi_spawn_blocking` tasks
/// dispatched by external native bindings (perry-ext-argon2 /
/// -bcrypt / etc. via perry-ffi). Each spawn `fetch_add(1)`s before
/// the closure runs; the closure-trampoline `fetch_sub(1)`s after it
/// returns. `js_stdlib_has_active_handles` returns 1 while this
/// counter is nonzero so the runtime's event loop keeps draining
/// PENDING_RESOLUTIONS / PENDING_DEFERRED until the closure has
/// queued its result.
///
/// Issue #591: without this counter, `await argon2.hash(pw)` returns
/// a Promise whose resolution is queued from a worker thread AFTER
/// `main()` returns. The runtime saw zero active handles (no WS,
/// net, readline) and exited before the resolution drained, so the
/// `.then` / `await` never fired and the program ran past the await
/// returning undefined.
pub static EXT_BLOCKING_TASKS_INFLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Owns exactly one `EXT_BLOCKING_TASKS_INFLIGHT` increment, released on drop.
///
/// Create it BEFORE spawning and move it into the task: the decrement then runs
/// on completion, on error, when the task panics (the job is dropped while
/// unwinding) and when the task is dropped before it runs (pool
/// shutdown). The hand-written `fetch_add` / `fetch_sub` pairs it replaces
/// leaked an increment on the last two paths, which pinned the event loop alive
/// forever. Drop also notifies the main thread so the loop re-evaluates its
/// keep-alive predicate.
pub(crate) struct InflightGuard(());

impl InflightGuard {
    pub(crate) fn new() -> Self {
        EXT_BLOCKING_TASKS_INFLIGHT.fetch_add(1, Ordering::AcqRel);
        Self(())
    }
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let previous = EXT_BLOCKING_TASKS_INFLIGHT.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(previous > 0, "EXT_BLOCKING_TASKS_INFLIGHT underflow");
        perry_runtime::event_pump::js_notify_main_thread();
    }
}

pub use super::thread_config::blocking_thread_stack_size;

/// Pending promise resolutions
static PENDING_RESOLUTIONS: Lazy<Mutex<VecDeque<PendingResolution>>> =
    Lazy::new(|| Mutex::new(VecDeque::new()));

/// Pending deferred resolutions - these store raw data and a conversion function
/// that runs on the main thread to create JSValues safely
static PENDING_DEFERRED: Lazy<Mutex<Vec<DeferredResolution>>> =
    Lazy::new(|| Mutex::new(Vec::new()));

/// turnloop P0: the two queues' lengths, republished under their locks after
/// every push and drain, so `js_stdlib_has_active_handles` — asked on every
/// event-loop turn — reads two atomics instead of taking both queue locks.
static PENDING_RESOLUTIONS_LEN: AtomicUsize = AtomicUsize::new(0);
static PENDING_DEFERRED_LEN: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static GC_SCANNER_REGISTERED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The agent a job running on this (agent-less) thread settles promises
    /// for. Set only by [`ResolutionOwnerScope`].
    static RESOLUTION_OWNER: std::cell::Cell<Option<AgentId>> = const { std::cell::Cell::new(None) };
}

/// The agent a resolution queued from this thread belongs to: the
/// [`ResolutionOwnerScope`] in force, or the calling agent. Also what a spawn
/// helper captures as the owner of the job it is about to hand off.
pub(crate) fn resolution_owner() -> AgentId {
    RESOLUTION_OWNER
        .with(std::cell::Cell::get)
        .unwrap_or_else(current_agent)
}

/// While alive, resolutions queued on this thread belong to `agent`.
///
/// For native work that runs OFF the agent that created its promise (a
/// turnloop pool job, a fallback OS thread): capture [`current_agent`] where
/// the promise is created, and enter the scope around the job. Without it the
/// job's thread reads as the primary agent, and a Worker's promise would be
/// settled by the main thread.
pub(crate) struct ResolutionOwnerScope {
    previous: Option<AgentId>,
}

impl ResolutionOwnerScope {
    pub(crate) fn enter(agent: AgentId) -> Self {
        let previous = RESOLUTION_OWNER.with(|slot| slot.replace(Some(agent)));
        Self { previous }
    }
}

impl Drop for ResolutionOwnerScope {
    fn drop(&mut self) {
        RESOLUTION_OWNER.with(|slot| slot.set(self.previous));
    }
}

/// `perry_runtime::agent::retire_agent` hook: the agent's heap is going away,
/// so nothing can ever settle its queued promises. Drop them (their promise
/// addresses would dangle), and republish the lengths so the survivors'
/// keep-alive predicate stops counting them.
fn purge_agent_resolutions(agent: AgentId) {
    {
        let mut pending = PENDING_RESOLUTIONS.lock().unwrap();
        pending.retain(|resolution| resolution.owner != agent);
        PENDING_RESOLUTIONS_LEN.store(pending.len(), Ordering::Release);
    }
    // Converters are dropped outside the lock: a boxed closure's captures may
    // run arbitrary Drop code.
    let dropped: Vec<DeferredResolution> = {
        let mut pending = PENDING_DEFERRED.lock().unwrap();
        let (dead, live): (Vec<_>, Vec<_>) = std::mem::take(&mut *pending)
            .into_iter()
            .partition(|resolution| resolution.owner == agent);
        *pending = live;
        PENDING_DEFERRED_LEN.store(pending.len(), Ordering::Release);
        dead
    };
    drop(dropped);
}

fn ensure_retire_hook_registered() {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| perry_runtime::agent::register_retire_hook(purge_agent_resolutions));
}

pub(crate) fn ensure_gc_scanner_registered() {
    GC_SCANNER_REGISTERED.with(|registered| {
        if registered.get() {
            return;
        }
        perry_runtime::gc::gc_register_mutable_root_scanner_named(
            "stdlib:async_bridge",
            scan_pending_native_async_resolution_roots_mut,
        );
        ensure_retire_hook_registered();
        registered.set(true);
    });
}

/// A pending promise resolution (for simple values that don't need conversion)
struct PendingResolution {
    /// The agent whose heap `promise_ptr` (and any heap `result_bits`) is in.
    owner: AgentId,
    /// Pointer to the Promise object (as usize for Send)
    promise_ptr: usize,
    /// True if resolved successfully, false if rejected
    is_success: bool,
    /// The result value (as u64 bits for JSValue)
    result_bits: u64,
    /// AbortSignal address until delivery, or zero for an unconditional result.
    abort_key: usize,
}

/// A deferred promise resolution with a conversion callback
/// The converter function runs on the main thread to safely create JSValues
struct DeferredResolution {
    /// The agent whose heap `promise_ptr` is in, and on which `converter` runs.
    owner: AgentId,
    /// Pointer to the Promise object (as usize for Send)
    promise_ptr: usize,
    /// True if resolved successfully, false if rejected
    is_success: bool,
    /// Boxed converter function that creates the JSValue on the main thread
    /// Returns the JSValue bits
    converter: Box<dyn FnOnce() -> u64 + Send>,
}

/// Mutable GC scanner for native async completions waiting in stdlib's
/// pump. Promise pointers are raw heap pointers; simple result bits may be
/// NaN-boxed heap values. A collection runs on the agent whose heap it
/// collects, so it visits only that agent's entries: another agent's promise
/// is in another heap, which this collector must neither mark nor rewrite.
pub fn scan_pending_native_async_resolution_roots_mut(
    visitor: &mut perry_runtime::gc::RuntimeRootVisitor<'_>,
) {
    let agent = current_agent();
    {
        let mut pending = PENDING_RESOLUTIONS.lock().unwrap();
        for resolution in pending.iter_mut().filter(|r| r.owner == agent) {
            visitor.visit_usize_slot(&mut resolution.promise_ptr);
            visitor.visit_nanbox_u64_slot(&mut resolution.result_bits);
            visitor.visit_usize_slot(&mut resolution.abort_key);
        }
    }
    {
        let mut pending = PENDING_DEFERRED.lock().unwrap();
        for resolution in pending.iter_mut().filter(|r| r.owner == agent) {
            visitor.visit_usize_slot(&mut resolution.promise_ptr);
        }
    }
}

/// Queue bits already valid on the owning agent. Workers that need to
/// allocate a JS value must use `queue_deferred_resolution` instead.
pub fn queue_promise_resolution(promise_ptr: usize, is_success: bool, result_bits: u64) {
    queue_promise_resolution_with_abort(promise_ptr, is_success, result_bits, None);
}

/// An abort replaces the queued result in place, preserving delivery order.
#[cfg(any(feature = "web-fetch", test))]
pub(crate) fn abort_pending_resolutions(signal: usize, reason_bits: u64) {
    if signal == 0 {
        return;
    }
    let agent = current_agent();
    for entry in PENDING_RESOLUTIONS.lock().unwrap().iter_mut() {
        if entry.owner == agent && entry.abort_key == signal {
            entry.abort_key = 0;
            entry.is_success = false;
            entry.result_bits = reason_bits;
        }
    }
}

pub(crate) fn queue_promise_resolution_with_abort(
    promise_ptr: usize,
    is_success: bool,
    result_bits: u64,
    abort_key: Option<usize>,
) {
    ensure_gc_scanner_registered();
    // The await busy-pump only drains PENDING_RESOLUTIONS via the registered
    // STDLIB_PUMP_FN. Callers that queue a resolution *without* a preceding
    // `spawn` (e.g. `js_fetch_with_options`'s early "Invalid URL" reject when
    // `fetch()` is handed a non-string first arg such as a `Request` object)
    // would otherwise leave the pump unregistered: `js_stdlib_has_active_handles`
    // reports the pending entry so the awaiter keeps waiting, but nothing ever
    // drains it → the awaited Promise stays pending forever (deadlock). Register
    // the pump here so every queued resolution is guaranteed to be processed.
    ensure_pump_registered();
    {
        let mut pending = PENDING_RESOLUTIONS.lock().unwrap();
        pending.push_back(PendingResolution {
            owner: resolution_owner(),
            promise_ptr,
            is_success,
            result_bits,
            abort_key: abort_key.unwrap_or_default(),
        });
        PENDING_RESOLUTIONS_LEN.store(pending.len(), Ordering::Release);
    }
    // Issue #84: wake the main-thread event loop / await busy-wait the
    // instant we enqueue, instead of waiting up to ~10 ms for the next
    // poll. Drop the queue lock first so the consumer doesn't briefly
    // block re-acquiring it. Covers all queue_promise_resolution callers
    // — fetch, ioredis, bcrypt, zlib, spawn_for_promise, etc.
    perry_runtime::event_pump::js_notify_main_thread();
}

/// Queue a deferred promise resolution with a conversion callback
/// The converter function will run on the main thread to safely create JSValues
/// using the main thread's arena allocator.
pub fn queue_deferred_resolution<F>(promise_ptr: usize, is_success: bool, converter: F)
where
    F: FnOnce() -> u64 + Send + 'static,
{
    ensure_gc_scanner_registered();
    // Same pump-registration guarantee as `queue_promise_resolution` (above):
    // a deferred resolution queued without a preceding `spawn` must still be
    // drained by the await busy-pump.
    ensure_pump_registered();
    {
        let mut pending = PENDING_DEFERRED.lock().unwrap();
        pending.push(DeferredResolution {
            owner: resolution_owner(),
            promise_ptr,
            is_success,
            converter: Box::new(converter),
        });
        PENDING_DEFERRED_LEN.store(pending.len(), Ordering::Release);
    }
    // Issue #84: same as queue_promise_resolution — wake the main thread
    // immediately so the awaiter doesn't pay the old hard-sleep latency.
    perry_runtime::event_pump::js_notify_main_thread();
}

/// Register js_stdlib_process_pending with perry-runtime's pump so that
/// perry-ui-macos can call it without a hard link dependency on perry-stdlib.
///
/// Public because non-await modules that nonetheless need the event loop
/// to keep ticking — readline (#347), and any future TUI-shaped module
/// that uses thread-local pending queues without ever calling
/// `spawn_for_promise` — must register the pump explicitly the first time
/// they're touched. Otherwise the runtime exits immediately when `main`
/// returns and the close/line callbacks never fire.
pub fn ensure_pump_registered() {
    use std::sync::Once;
    static REGISTER: Once = Once::new();
    REGISTER.call_once(|| {
        unsafe extern "C" {
            fn js_register_stdlib_pump(f: extern "C" fn() -> i32);
            fn js_register_stdlib_has_active(f: extern "C" fn() -> i32);
            fn js_register_stdlib_next_wake(f: extern "C" fn() -> f64);
            fn js_stdlib_init_dispatch();
        }
        ensure_gc_scanner_registered();
        // No wait-driver is installed: the primary agent parks in its own
        // turnloop loop, which `js_notify_main_thread` wakes.
        unsafe {
            js_register_stdlib_pump(js_stdlib_process_pending);
            js_register_stdlib_has_active(js_stdlib_has_active_handles);
            js_register_stdlib_next_wake(crate::readline::js_readline_next_wake_ms);
            // Wire up the runtime-level HANDLE_METHOD_DISPATCH so that
            // generic `jsObject.method(args)` calls on stdlib handle types
            // (net.Socket, Fastify, ioredis) fall back to the right FFI
            // even when codegen lost static type info — e.g. accessing the
            // socket through a struct field (`state.sock.write(...)`).
            // Until this was hooked in, HANDLE_METHOD_DISPATCH stayed None
            // and those calls silently returned undefined.
            js_stdlib_init_dispatch();
        }
    });
}

/// Take this agent's oldest queued resolution.
fn take_next_resolution(agent: AgentId) -> Option<PendingResolution> {
    let mut pending = PENDING_RESOLUTIONS.lock().unwrap();
    let index = pending.iter().position(|entry| entry.owner == agent)?;
    let resolution = pending.remove(index);
    PENDING_RESOLUTIONS_LEN.store(pending.len(), Ordering::Release);
    resolution
}

/// Settle one promise. The settle calls run JS hooks and can collect, so the
/// caller must keep whatever it still needs in handles or in a scanned queue.
fn settle_from_handles(
    promise: &perry_runtime::gc::RuntimeHandle<'_>,
    result: &perry_runtime::gc::RuntimeHandle<'_>,
    is_success: bool,
) {
    // Issue #859: unpin BEFORE settling so the just-settled promise can be
    // reclaimed by the next GC. The handle keeps it alive through the call.
    let promise_ptr = promise.get_raw_mut_ptr::<perry_runtime::Promise>();
    unsafe { unpin_promise_after_native_resolution(promise_ptr as usize) };
    release_native_async_token(promise_ptr);
    let settle = if is_success {
        perry_runtime::js_promise_resolve
    } else {
        perry_runtime::js_promise_reject
    };
    settle(
        promise.get_raw_mut_ptr(),
        f64::from_bits(result.get_nanbox_u64()),
    );
}

/// Process all pending promise resolutions
///
/// This should be called from the main event loop to process async completions.
/// Returns the number of resolutions processed.
#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_process_pending() -> i32 {
    let mut count = 0i32;

    // Only this agent's entries (#11433): another agent's promise lives in
    // another heap and must be settled — and its converter run — there.
    let agent = current_agent();

    #[cfg(all(target_os = "wasi", feature = "turnloop-http-client"))]
    crate::turnloop_client::web::pump();

    // Process simple resolutions first, one at a time. Settling runs JS (the
    // async_hooks promiseResolve hook, the v8 settled hook), which can collect
    // or abort a waiting fetch. An entry therefore stays in the queue, where
    // the scanner and an abort both reach it, until its own turn. Entries
    // queued by that JS wait for the next pump.
    let due = PENDING_RESOLUTIONS
        .lock()
        .unwrap()
        .iter()
        .filter(|resolution| resolution.owner == agent)
        .count();
    for _ in 0..due {
        let Some(resolution) = take_next_resolution(agent) else {
            break; // settled by a nested pump
        };
        count += 1;
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        // #9552: the address spent its in-flight window as a bare usize in a
        // worker future; verify it still names a promise before touching it.
        let promise = scope.root_raw_mut_ptr(perry_runtime::promise::native_promise_from_raw(
            resolution.promise_ptr,
            "stdlib pump",
        ));
        let result = scope.root_nanbox_u64(resolution.result_bits);
        settle_from_handles(&promise, &result, resolution.is_success);
    }

    // Process deferred resolutions - these run converter functions on the main thread
    let deferred_resolutions: Vec<DeferredResolution> = {
        let mut pending = PENDING_DEFERRED.lock().unwrap();
        let (mine, theirs): (Vec<_>, Vec<_>) = std::mem::take(&mut *pending)
            .into_iter()
            .partition(|resolution| resolution.owner == agent);
        *pending = theirs;
        count += mine.len() as i32;
        PENDING_DEFERRED_LEN.store(pending.len(), Ordering::Release);
        mine
    };

    // Converters allocate and settling runs JS, so root every promise of the
    // batch before the first one: none is in the scanned queue any more.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let promises: perry_runtime::gc::RootedSlice<'_> = deferred_resolutions
        .iter()
        .map(|resolution| {
            scope.root_raw_mut_ptr(perry_runtime::promise::native_promise_from_raw(
                resolution.promise_ptr,
                "stdlib pump",
            ))
        })
        .collect();
    for (resolution, promise) in deferred_resolutions.into_iter().zip(&promises) {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        // Run the converter on the main thread to create JSValues safely
        let result = scope.root_nanbox_u64((resolution.converter)());
        settle_from_handles(promise, &result, resolution.is_success);
    }

    // WebSocket and raw TCP socket events are pumped by perry-ext-ws /
    // perry-ext-net, which register their own pumps with the runtime (the
    // bundled copies that drained here were deleted in tokio lane L4).

    if let Some(pump) = PUMP_TLS.get() {
        count += unsafe { pump() };
    }

    // Process pending worker_threads messages (stdin reader)
    count += crate::worker_threads::js_worker_threads_process_pending();

    // Drain same-process MessageChannel port inboxes (#3157) — dispatch queued
    // `port.postMessage(v)` payloads to `port.on('message', cb)` listeners and
    // fire `close` events for closed ports.
    count += crate::worker_threads::js_worker_threads_channels_process_pending();

    // Process pending readline lines (#347 Phase 1) — drains the stdin
    // reader's queue and dispatches to question/line/close callbacks.
    count += crate::readline::js_readline_process_pending();

    count
}

/// Whether a queued resolution belongs to the calling agent. Asked only when
/// the length mirrors are non-zero. Another agent's entry keeps THAT agent
/// alive; counting it here would hold this one open (and spin its wait, since
/// it can never drain the entry) until the owner gets round to it.
fn has_own_pending_resolution() -> bool {
    let agent = current_agent();
    PENDING_RESOLUTIONS
        .lock()
        .unwrap()
        .iter()
        .any(|resolution| resolution.owner == agent)
        || PENDING_DEFERRED
            .lock()
            .unwrap()
            .iter()
            .any(|resolution| resolution.owner == agent)
}

// ---- optional-feature pump contributions (see `super::feature_hooks`) ----
//
// The pump and the has-active gate are always live, so they reach the optional
// subsystems only through these slots; see `common::dispatch` for the scheme.
use super::feature_hooks::Hook;

/// An async pump contribution: returns how many completions it drained.
type PumpArm = unsafe fn() -> i32;
/// An active-handle contribution: `true` keeps the event loop alive.
type ActiveArm = fn() -> bool;

static PUMP_TLS: Hook<PumpArm> = Hook::empty();
static ACTIVE_TURNLOOP_HTTP: Hook<ActiveArm> = Hook::empty();
static ACTIVE_TLS: Hook<ActiveArm> = Hook::empty();

#[cfg(all(
    feature = "tls-runtime",
    not(target_os = "ios"),
    not(target_os = "android")
))]
pub(crate) fn install_tls_pump() {
    unsafe fn pump() -> i32 {
        crate::tls::js_tls_process_pending()
    }
    fn active() -> bool {
        crate::tls::js_tls_has_active_handles() != 0
    }
    PUMP_TLS.set(pump);
    ACTIVE_TLS.set(active);
}

#[cfg(feature = "turnloop-http-client")]
pub(crate) fn install_turnloop_http_client_active() {
    ACTIVE_TURNLOOP_HTTP.set(crate::turnloop_client::has_pending_requests);
}

/// Returns 1 if the stdlib has active event sources that need the event
/// loop to keep running (active WS servers, pending events, etc.).
/// Registered with perry-runtime via js_register_stdlib_has_active()
/// so the runtime's trampoline calls this when perry-stdlib is linked.
pub extern "C" fn js_stdlib_has_active_handles() -> i32 {
    #[cfg(all(target_os = "wasi", feature = "turnloop-http-client"))]
    if crate::turnloop_client::web::has_pending() {
        return 1;
    }
    // External wrapper crates (perry-ext-argon2, -bcrypt, …) dispatch
    // their CPU-bound work through `perry_ffi_spawn_blocking`. Until
    // the closure has run + queued its result, the awaiter's Promise
    // is pending but invisible to the rest of the gate (no entry in
    // PENDING_RESOLUTIONS yet). Issue #591.
    if EXT_BLOCKING_TASKS_INFLIGHT.load(Ordering::Acquire) != 0 {
        return 1;
    }
    // Check for pending stdlib resolutions (turnloop P0: O(1) length mirrors).
    if (PENDING_RESOLUTIONS_LEN.load(Ordering::Acquire) != 0
        || PENDING_DEFERRED_LEN.load(Ordering::Acquire) != 0)
        && has_own_pending_resolution()
    {
        return 1;
    }
    // turnloop P6: an outbound request the client engine accepted is work the
    // process owes an answer for, and it holds NO `InflightGuard` on purpose.
    // The guard also feeds `native_work_inflight`, which makes the park choose
    // the legacy tokio tick over a turnloop turn (P4's note 2) — so a fetch
    // that took the turnloop path would have driven tokio to wait for work
    // tokio was not carrying. A separate predicate is the whole point.
    if ACTIVE_TURNLOOP_HTTP.get().is_some_and(|active| active()) {
        return 1;
    }
    // Active WebSocket / raw TCP handles keep the loop alive through the
    // keepalive contributors perry-ext-ws / perry-ext-net register with the
    // runtime (the bundled copies checked here were deleted in tokio lane L4).
    if ACTIVE_TLS.get().is_some_and(|active| active()) {
        return 1;
    }
    // readline (#347 Phase 1) — keep the loop alive while a stdin
    // reader is started and EOF hasn't been observed, so `rl.on('line')`
    // / `rl.question()` programs don't exit before the user types.
    if crate::readline::js_readline_has_active() != 0 {
        return 1;
    }
    // #9399: the sibling registry. `process.stdin.on(...)` reached as an OBJECT
    // method — an alias, a parameter, or a field like claude-code's
    // `this._stdin.on("data", this._ondata)` — lands in perry-runtime's own
    // stdin listener lists, not readline's, and nothing here reported them. The
    // loop then exited 0 while the pipe was still open and the request unread.
    if perry_runtime::os::stdin_listeners_keep_loop_alive() {
        return 1;
    }
    if crate::worker_threads::js_worker_threads_channels_has_pending() != 0 {
        return 1;
    }
    if crate::worker_threads::js_worker_threads_has_pending() != 0 {
        return 1;
    }
    0
}

/// turnloop P4: run `work` on turnloop's shared blocking pool and settle
/// `promise_ptr` from its result, on the thread that owns the JS heap.
///
/// This is the retired tokio `spawn_for_promise_deferred`'s contract with the
/// tokio runtime taken out of the middle. The two halves are the same as before — owned Rust
/// data on the worker, JSValue construction on the main thread — but now the
/// split is a trait bound rather than a convention: `work` is `Send` and
/// returns `Result<T, String>`, and `converter` runs inside the completion
/// dispatch on the submitting thread.
///
/// Returns **false** when the pool refused the job, in which case the work has
/// already run inline on the calling thread and the promise is already
/// settled. A refusal happens on a thread with no event loop (a
/// `worker_threads` agent) or under pool backpressure, and it is visible:
/// `refused=` on the `PERRY_LOOP_STATS` line counts exactly those jobs.
///
/// # Safety
/// `promise_ptr` must point to a live Perry Promise, as for
/// [`spawn_for_promise_deferred`].
pub unsafe fn pool_for_promise_deferred<T, W, C>(
    promise_ptr: *mut u8,
    work: W,
    converter: C,
) -> bool
where
    T: Send + 'static,
    W: FnOnce() -> Result<T, String> + Send + 'static,
    // `Send` because the deferred-resolution queue is process-global and its
    // entries are `Send`; the closure still only ever RUNS on the main thread.
    C: FnOnce(T) -> u64 + Send + 'static,
{
    ensure_pump_registered();
    ensure_gc_scanner_registered();
    let ptr = promise_ptr as usize;
    // Issue #859, unchanged: the job holds the promise only as an address,
    // which no root scanner visits, so it is pinned across the crossing. The
    // pin is a flag bit and `js_promise_new_cross_thread` has already set it;
    // taking it again is idempotent and the single settlement releases it.
    pin_promise_for_native_resolution(ptr);
    perry_runtime::turnloop_pool::submit_or_run_inline(work, move |delivery| {
        use perry_runtime::turnloop_pool::Delivery;
        match delivery {
            Delivery::Done(Ok(data)) => {
                queue_deferred_resolution(ptr, true, move || converter(data));
            }
            Delivery::Done(Err(message)) => queue_rejection_string(ptr, message),
            // A cancelled or panicking job still owes the awaiter an answer;
            // leaving the promise pending is the one outcome a caller cannot
            // recover from (DESIGN D4).
            Delivery::Cancelled => {
                queue_rejection_string(ptr, "operation was cancelled".to_string())
            }
            Delivery::Failed(_) => {
                queue_rejection_string(ptr, "native operation failed".to_string())
            }
        }
    })
}

/// Reject `promise` with a JS string built on the main thread.
///
/// `queue_deferred_resolution`'s converter runs on the main thread, which is
/// the only place `js_string_from_bytes` is legal; every rejection path that
/// carries a message goes through here so none of them can forget.
pub(super) fn queue_rejection_string(promise: usize, message: String) {
    queue_deferred_resolution(promise, false, move || {
        let str_ptr = perry_runtime::js_string_from_bytes(message.as_ptr(), message.len() as u32);
        perry_runtime::JSValue::string_ptr(str_ptr).bits()
    });
}

/// Reject `promise_ptr` with `message` on the next pump.
///
/// For an argument error found before any work started: the promise is pinned
/// across the window and settles in `js_stdlib_process_pending`.
///
/// # Safety
/// `promise_ptr` must point to a live Perry Promise.
pub unsafe fn reject_promise_later(promise_ptr: *mut u8, message: String) {
    ensure_pump_registered();
    ensure_gc_scanner_registered();
    let ptr = promise_ptr as usize;
    pin_promise_for_native_resolution(ptr);
    queue_rejection_string(ptr, message);
}

/// Serializes the unit tests that populate or drain `PENDING_RESOLUTIONS` /
/// `PENDING_DEFERRED` (#11417). Both queues are process-global and every pump
/// drains all of them, so a concurrent test's `clear_pending()` or pump takes
/// entries another test just queued — the resolution then settles (or is
/// scanned) on the wrong thread, or not at all.
///
/// The same holds for every OTHER queue [`js_stdlib_process_pending`] drains:
/// a pump in one of these tests also consumes the process-global TLS event
/// queue, so the TLS tests that snapshot that queue take this lock too
/// (#11472 — a concurrent pump ate a `listening` event).
#[cfg(test)]
static PENDING_QUEUE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
pub(crate) fn pending_queue_test_lock() -> std::sync::MutexGuard<'static, ()> {
    PENDING_QUEUE_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Take the queues for this test and start it from empty.
    fn own_pending_queues() -> std::sync::MutexGuard<'static, ()> {
        let guard = pending_queue_test_lock();
        crate::test_runtime::initialize();
        clear_pending();
        guard
    }

    fn clear_pending() {
        let mut resolutions = PENDING_RESOLUTIONS.lock().unwrap();
        resolutions.clear();
        PENDING_RESOLUTIONS_LEN.store(0, Ordering::Release);
        drop(resolutions);
        let mut deferred = PENDING_DEFERRED.lock().unwrap();
        deferred.clear();
        PENDING_DEFERRED_LEN.store(0, Ordering::Release);
    }

    #[test]
    fn stdlib_pump_releases_the_native_async_token_of_a_deferred_resolution() {
        let _queues = own_pending_queues();
        // perry-ffi's `JsPromise::new()` mints the promise through this shim,
        // which registers a native async token keyed by the promise address.
        let promise = crate::perry_ffi_async::perry_ffi_promise_new();
        assert!(!promise.is_null());
        assert!(perry_runtime::promise::native_async_promise_has_token(
            promise
        ));
        // `JsPromise::resolve_with` settles through the deferred queue, never
        // through the token API — the pump must drop the token itself or it
        // leaks one registry entry per native call (#9356).
        queue_deferred_resolution(promise as usize, true, || 7.0f64.to_bits());
        assert!(js_stdlib_process_pending() >= 1);
        assert_eq!(perry_runtime::promise::js_promise_state(promise), 1);
        assert_eq!(perry_runtime::promise::js_promise_value(promise), 7.0);
        assert!(!perry_runtime::promise::native_async_promise_has_token(
            promise
        ));
    }

    /// lane L: an argument error found before any work starts rejects through
    /// the tokio-free queue — pinned across the window, settled by the pump
    /// with the message as a JS string — instead of a spawned tokio task.
    #[test]
    fn reject_promise_later_rejects_with_the_message_on_the_next_pump() {
        let _queues = own_pending_queues();
        let promise = perry_runtime::js_promise_new_cross_thread();
        unsafe { reject_promise_later(promise as *mut u8, "Invalid password".to_string()) };
        assert_eq!(
            perry_runtime::promise::js_promise_state(promise),
            0,
            "nothing settles before the pump runs"
        );
        assert!(js_stdlib_process_pending() >= 1);
        assert_eq!(perry_runtime::promise::js_promise_state(promise), 2);
        let reason = perry_runtime::promise::js_promise_reason(promise);
        let ptr = perry_runtime::value::js_get_string_pointer_unified(reason)
            as *const perry_runtime::StringHeader;
        assert!(!ptr.is_null(), "the rejection reason is a JS string");
        let text = unsafe { crate::common::string_from_header_lossy(ptr) };
        assert_eq!(text.as_deref(), Some("Invalid password"));
    }

    /// #11433: a resolution queued by another agent (a Worker) is neither
    /// settled, nor scanned, nor counted as keep-alive work by this agent's
    /// pump, and is purged when its agent retires. The fake addresses are never
    /// dereferenced — which is the point: before the owner tag, this pump would
    /// have "settled" a promise living in the Worker's heap.
    #[test]
    fn a_pump_leaves_another_agents_resolutions_for_their_owner() {
        let _queues = own_pending_queues();
        let foreign = std::thread::spawn(perry_runtime::agent::enter_worker_agent)
            .join()
            .unwrap();
        assert_ne!(foreign, current_agent());
        let foreign_promise = 0x2345_5000usize;
        let foreign_deferred = 0x2345_6000usize;
        {
            let _scope = ResolutionOwnerScope::enter(foreign);
            queue_promise_resolution(foreign_promise, true, TAG_UNDEFINED_BITS);
            queue_deferred_resolution(foreign_deferred, true, || {
                panic!("another agent's converter must never run here")
            });
        }
        assert_eq!(js_stdlib_process_pending_resolutions_only(), 0);
        assert_eq!(PENDING_RESOLUTIONS.lock().unwrap().len(), 1);
        assert_eq!(PENDING_DEFERRED.lock().unwrap().len(), 1);
        assert!(!has_own_pending_resolution());

        let mut emitted = Vec::new();
        {
            let mut mark = |value: f64| emitted.push(value.to_bits());
            let mut visitor = perry_runtime::gc::RuntimeRootVisitor::for_copy(&mut mark);
            scan_pending_native_async_resolution_roots_mut(&mut visitor);
        }
        assert!(
            emitted.is_empty(),
            "this agent's collector visited another heap's promise: {emitted:x?}"
        );

        purge_agent_resolutions(foreign);
        assert!(PENDING_RESOLUTIONS.lock().unwrap().is_empty());
        assert!(PENDING_DEFERRED.lock().unwrap().is_empty());
        assert_eq!(PENDING_RESOLUTIONS_LEN.load(Ordering::Acquire), 0);
        assert_eq!(PENDING_DEFERRED_LEN.load(Ordering::Acquire), 0);
    }

    const TAG_UNDEFINED_BITS: u64 = 0x7FFC_0000_0000_0001;

    /// The resolution half of the pump, without the unrelated subsystems
    /// (`worker_threads`, readline, …) whose own queues it also drains.
    fn js_stdlib_process_pending_resolutions_only() -> i32 {
        let before =
            PENDING_RESOLUTIONS.lock().unwrap().len() + PENDING_DEFERRED.lock().unwrap().len();
        js_stdlib_process_pending();
        let after =
            PENDING_RESOLUTIONS.lock().unwrap().len() + PENDING_DEFERRED.lock().unwrap().len();
        (before - after) as i32
    }

    static EXTENSION_PUMP_RUNS: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn extension_pump() -> i32 {
        EXTENSION_PUMP_RUNS.fetch_add(1, Ordering::AcqRel);
        0
    }

    extern "C" fn extension_idle() -> i32 {
        0
    }

    unsafe extern "C" {
        fn js_run_stdlib_pump();
    }

    const PUMP_CHILD_ENV: &str = "PERRY_STDLIB_AUX_PUMP_CHILD";

    /// The stdlib bridge settles its queue from the host pump whether or not
    /// an extension is linked; an extension pump registered with the runtime
    /// runs on the same tick without the bridge naming it. Aux pumps cannot be
    /// unregistered, so the body runs in a re-executed child: it starts with
    /// no extension pump and leaves none behind for other tests.
    #[test]
    fn host_pump_drives_the_bridge_with_and_without_a_registered_extension_pump() {
        if std::env::var_os(PUMP_CHILD_ENV).is_none() {
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "common::async_bridge::tests::host_pump_drives_the_bridge_with_and_without_a_registered_extension_pump",
                    "--test-threads=1",
                    "--nocapture",
                ])
                .env(PUMP_CHILD_ENV, "1")
                .status()
                .expect("re-run the test binary");
            assert!(status.success(), "host pump child failed: {status}");
            return;
        }
        let _queues = own_pending_queues();
        ensure_pump_registered();

        let before_extension = crate::perry_ffi_async::perry_ffi_promise_new();
        queue_deferred_resolution(before_extension as usize, true, || 1.0f64.to_bits());
        unsafe { js_run_stdlib_pump() };
        assert_eq!(
            perry_runtime::promise::js_promise_state(before_extension),
            1
        );
        assert_eq!(
            perry_runtime::promise::js_promise_value(before_extension),
            1.0
        );
        assert_eq!(EXTENSION_PUMP_RUNS.load(Ordering::Acquire), 0);

        perry_ffi::register_aux_event_pump(extension_pump, extension_idle);
        let with_extension = crate::perry_ffi_async::perry_ffi_promise_new();
        queue_deferred_resolution(with_extension as usize, true, || 2.0f64.to_bits());
        unsafe { js_run_stdlib_pump() };
        assert_eq!(perry_runtime::promise::js_promise_state(with_extension), 1);
        assert_eq!(
            perry_runtime::promise::js_promise_value(with_extension),
            2.0
        );
        assert!(EXTENSION_PUMP_RUNS.load(Ordering::Acquire) >= 1);
    }

    #[test]
    fn abort_replaces_only_the_owning_agents_pending_results_once() {
        let _queues = own_pending_queues();
        let signal = 0x1234_8000;
        let foreign = std::thread::spawn(perry_runtime::agent::enter_worker_agent)
            .join()
            .unwrap();
        {
            let _scope = ResolutionOwnerScope::enter(foreign);
            queue_promise_resolution_with_abort(1, true, 10, Some(signal));
        }
        queue_promise_resolution_with_abort(2, true, 20, Some(signal));
        queue_promise_resolution(3, true, 30);
        queue_promise_resolution_with_abort(4, false, 40, Some(signal));
        abort_pending_resolutions(signal, 50);
        abort_pending_resolutions(signal, 60);
        let results: Vec<_> = PENDING_RESOLUTIONS
            .lock()
            .unwrap()
            .iter()
            .map(|r| (r.promise_ptr, r.is_success, r.result_bits, r.abort_key))
            .collect();
        clear_pending();
        assert_eq!(
            results,
            [
                (1, true, 10, signal),
                (2, false, 50, 0),
                (3, true, 30, 0),
                (4, false, 50, 0),
            ]
        );
    }

    const HOOK_CHILD_ENV: &str = "PERRY_STDLIB_SETTLE_HOOK_CHILD";

    /// Async hooks are process-wide, so a test that installs one runs in a
    /// re-executed child. True in the child.
    fn in_hook_child(test: &str) -> bool {
        if std::env::var_os(HOOK_CHILD_ENV).is_some() {
            return true;
        }
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("common::async_bridge::tests::{test}"),
                "--test-threads=1",
                "--nocapture",
            ])
            .env(HOOK_CHILD_ENV, "1")
            .status()
            .expect("re-run the test binary");
        assert!(status.success(), "{test} child failed: {status}");
        false
    }

    thread_local! {
        static ON_FIRST_SETTLE: std::cell::Cell<Option<fn()>> = const { std::cell::Cell::new(None) };
    }

    extern "C" fn promise_resolve_hook(
        _closure: *const perry_runtime::closure::ClosureHeader,
        _this: perry_runtime::closure::JsThis,
        _async_id: f64,
    ) -> f64 {
        if let Some(run) = ON_FIRST_SETTLE.take() {
            run();
        }
        f64::from_bits(perry_runtime::JSValue::undefined().bits())
    }

    /// Run `run` from the async_hooks promiseResolve hook of the next promise
    /// that settles.
    fn arm_promise_resolve_hook(scope: &perry_runtime::gc::RuntimeHandleScope, run: fn()) {
        unsafe extern "C" {
            fn js_nm_install_async_hooks();
        }
        unsafe { js_nm_install_async_hooks() };
        let options = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0));
        let callback = perry_runtime::closure::js_closure_alloc(
            perry_runtime::fn_info!(promise_resolve_hook, 1; with_declared(1)),
            0,
        );
        let callback =
            scope.root_nanbox_f64(perry_runtime::value::js_nanbox_pointer(callback as i64));
        let name = b"promiseResolve";
        let key = scope.root_string_ptr(perry_runtime::js_string_from_bytes(
            name.as_ptr(),
            name.len() as u32,
        ));
        perry_runtime::object::js_object_set_field_by_name(
            options.get_raw_mut_ptr(),
            key.get_raw_const_ptr(),
            callback.get_nanbox_f64(),
        );
        let hook = perry_runtime::async_hooks::js_async_hooks_create_hook(
            perry_runtime::value::js_nanbox_pointer(
                options.get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64,
            ),
        );
        let hook = scope.root_nanbox_f64(hook);
        perry_runtime::async_hooks::js_async_hook_enable(
            perry_runtime::value::js_nanbox_get_pointer(hook.get_nanbox_f64()),
        );
        ON_FIRST_SETTLE.set(Some(run));
    }

    fn collections_poison() {
        perry_runtime::gc::testing::poison();
        perry_runtime::gc::js_gc_write_barriers_emitted(1);
    }

    /// A waiting result survives a collection, and is
    /// still in the scanned queue while the pump settles an earlier one. No
    /// collection runs inside a hook, so the hook looks at the queue instead.
    #[test]
    fn waiting_results_are_roots_while_an_earlier_one_settles() {
        if !in_hook_child("waiting_results_are_roots_while_an_earlier_one_settles") {
            return;
        }
        static REST_QUEUED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        let _queues = own_pending_queues();
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        arm_promise_resolve_hook(&scope, || {
            REST_QUEUED.store(
                PENDING_RESOLUTIONS.lock().unwrap().len() == 2,
                Ordering::Release,
            );
        });
        collections_poison();
        let promises: perry_runtime::gc::RootedSlice<'_> = (0..3)
            .map(|_| scope.root_raw_mut_ptr(perry_runtime::js_promise_new_cross_thread()))
            .collect();
        let results: perry_runtime::gc::RootedSlice<'_> = (0..3)
            .map(|_| scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0)))
            .collect();
        let address = |i: usize| results[i].get_raw_mut_ptr::<perry_runtime::ObjectHeader>() as i64;
        for (i, promise) in promises.iter().enumerate() {
            queue_promise_resolution(
                promise.get_raw_mut_ptr::<perry_runtime::Promise>() as usize,
                i != 1,
                perry_runtime::value::js_nanbox_pointer(address(i)).to_bits(),
            );
        }
        let before = [address(1), address(2)];
        perry_runtime::gc::testing::rooted_only(perry_runtime::gc::gc_collect_minor);
        let boxed = [address(1), address(2)]
            .map(|ptr| perry_runtime::value::js_nanbox_pointer(ptr).to_bits());
        assert!(
            perry_runtime::gc::testing::kept([address(1), address(2)], before),
            "the collection must reach the waiting results"
        );
        assert_eq!(js_stdlib_process_pending(), 3);
        assert!(ON_FIRST_SETTLE.get().is_none(), "the hook must have run");
        assert!(
            REST_QUEUED.load(Ordering::Acquire),
            "a waiting result must stay in the scanned queue while an earlier one settles"
        );
        let settled = |i: usize| promises[i].get_raw_mut_ptr::<perry_runtime::Promise>();
        assert_eq!(
            [
                perry_runtime::promise::js_promise_reason(settled(1)).to_bits(),
                perry_runtime::promise::js_promise_value(settled(2)).to_bits(),
            ],
            boxed,
            "a waiting result must follow its object"
        );
    }

    /// The converter of one deferred result can collect; the promises of the
    /// rest of the batch must follow.
    #[test]
    fn waiting_deferred_promises_are_roots_while_an_earlier_one_converts() {
        if !in_hook_child("waiting_deferred_promises_are_roots_while_an_earlier_one_converts") {
            return;
        }
        let _queues = own_pending_queues();
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        collections_poison();
        // Unpinned: only the queue holds it.
        let second = scope.root_raw_mut_ptr(perry_runtime::js_promise_new());
        let first = scope.root_raw_mut_ptr(perry_runtime::js_promise_new_cross_thread());
        let address =
            |promise: &perry_runtime::gc::RuntimeHandle<'_>| -> *mut perry_runtime::Promise {
                promise.get_raw_mut_ptr()
            };
        queue_deferred_resolution(address(&first) as usize, true, || {
            perry_runtime::gc::testing::rooted_only(perry_runtime::gc::gc_collect_minor);
            1.0f64.to_bits()
        });
        queue_deferred_resolution(address(&second) as usize, true, || 2.0f64.to_bits());
        let before = address(&second);
        assert_eq!(js_stdlib_process_pending(), 2);
        assert!(
            perry_runtime::gc::testing::kept(address(&second), before),
            "the converter's collection must reach the waiting promise"
        );
        assert_eq!(
            perry_runtime::promise::js_promise_value(address(&second)),
            2.0
        );
    }

    /// An abort from the hook of an earlier settlement still replaces a result
    /// that waits in the same pump (node).
    #[test]
    fn an_abort_during_a_settlement_replaces_a_waiting_result() {
        if !in_hook_child("an_abort_during_a_settlement_replaces_a_waiting_result") {
            return;
        }
        const SIGNAL: usize = 0x1234_8000;
        let _queues = own_pending_queues();
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        arm_promise_resolve_hook(&scope, || {
            abort_pending_resolutions(SIGNAL, 50.0f64.to_bits())
        });
        let promises: perry_runtime::gc::RootedSlice<'_> = (0..2)
            .map(|_| scope.root_raw_mut_ptr(perry_runtime::js_promise_new_cross_thread()))
            .collect();
        let promise = |i: usize| promises[i].get_raw_mut_ptr::<perry_runtime::Promise>();
        queue_promise_resolution(promise(0) as usize, true, 1.0f64.to_bits());
        queue_promise_resolution_with_abort(
            promise(1) as usize,
            true,
            2.0f64.to_bits(),
            Some(SIGNAL),
        );
        assert_eq!(js_stdlib_process_pending(), 2);
        assert_eq!(perry_runtime::promise::js_promise_value(promise(0)), 1.0);
        assert_eq!(perry_runtime::promise::js_promise_state(promise(1)), 2);
        assert_eq!(perry_runtime::promise::js_promise_reason(promise(1)), 50.0);
    }

    #[test]
    fn async_bridge_pending_resolution_scanner_emits_promise_and_result_roots() {
        let _queues = own_pending_queues();
        let promise_ptr = 0x1234_5000usize;
        let deferred_promise_ptr = 0x1234_6000usize;
        let result_bits = 0x7FFD_0000_1234_7000u64;
        PENDING_RESOLUTIONS
            .lock()
            .unwrap()
            .push_back(PendingResolution {
                owner: current_agent(),
                promise_ptr,
                is_success: true,
                result_bits,
                abort_key: 0x1234_8000,
            });
        PENDING_DEFERRED.lock().unwrap().push(DeferredResolution {
            owner: current_agent(),
            promise_ptr: deferred_promise_ptr,
            is_success: true,
            converter: Box::new(|| 0),
        });

        let mut emitted = Vec::new();
        {
            let mut mark = |value: f64| emitted.push(value.to_bits());
            let mut visitor = perry_runtime::gc::RuntimeRootVisitor::for_copy(&mut mark);
            scan_pending_native_async_resolution_roots_mut(&mut visitor);
        }

        assert!(emitted.contains(&(0x7FFD_0000_0000_0000 | promise_ptr as u64)));
        assert!(emitted.contains(&result_bits));
        assert!(emitted.contains(&0x7FFD_0000_1234_8000));
        assert!(emitted.contains(&(0x7FFD_0000_0000_0000 | deferred_promise_ptr as u64)));
        clear_pending();
    }
}
