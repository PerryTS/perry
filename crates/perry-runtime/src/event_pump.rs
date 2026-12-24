//! Main-thread event pump wakeup primitive (issue #84).
//!
//! Replaces the old hard `js_sleep_ms(10.0)` in the generated event loop
//! and the `js_sleep_ms(1.0)` busy-wait inside `await`. The main thread
//! blocks on a `Condvar` until either:
//!
//! - a cross-thread event source (tokio worker, `std::thread::spawn`)
//!   calls `js_notify_main_thread` after pushing into a queue that the
//!   pump drains, or
//! - the next timer, interval, or registered native deadline elapses, or
//! - a 1-second safety cap elapses (heartbeat).
//!
//! Result: cross-thread async-op latency on the event loop drops from
//! ~5 ms average (half of the old 10 ms quantum) to single-digit
//! microseconds — limited only by `Condvar::wait_timeout` wake latency.
//!
//! Producer/consumer protocol:
//!   producer (any thread):  push_to_queue();  js_notify_main_thread();
//!   consumer (main thread): drain_queues();   js_wait_for_event();
//!
//! The flag is what makes a notify sent **before** the consumer enters
//! `wait_timeout` survive — if we used a bare `Condvar::wait_timeout`
//! without a flag we would lose any notify that races the lock acquire.

use std::os::raw::c_void;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicPtr, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

// turnloop P0: the primary agent parks in its own `turnloop::Loop` on exact
// `Instant` deadlines. Native targets only; wasm compiles the legacy park
// instead.
#[cfg(not(target_arch = "wasm32"))]
mod agent_loop;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod loop_hooks;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod service_errors;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod service_hooks;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use agent_loop::{component_turn_and_take, take_closed_completions};
#[cfg(test)]
pub(crate) use agent_loop::{stage_for_test, staged_for_test};
#[cfg(not(target_arch = "wasm32"))]
mod precise_wait;
#[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
mod web_loop;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) use loop_hooks::arm_timer as arm_agent_timer;
/// The wasm arm has no agent loop to arm: the legacy park recomputes its own
/// timeout from the timer store on every pass, so there is no timer handle
/// to re-arm and nothing to do here.
#[cfg(target_arch = "wasm32")]
pub(crate) fn arm_agent_timer(_at: Option<std::time::Instant>) {}
#[cfg(not(target_arch = "wasm32"))]
pub use agent_loop::LoopStats;
#[cfg(not(target_arch = "wasm32"))]
pub use loop_hooks::loop_statistics;
// turnloop P6: perry-stdlib's outbound-client counters reach the stats line
// through this, because the dependency edge runs stdlib → runtime.
#[cfg(not(target_arch = "wasm32"))]
pub use agent_loop::{register_stats_reporter, StatsReporter};
// perry#10395 step 1: hand work to the loop of an agent ANOTHER thread owns.
// The decline path — a second thread acting for an agent that already has an
// owner — is the single root cause behind 19 of the remaining tokio edges, and
// this is what those bindings convert to instead of keeping a tokio fallback.
#[cfg(not(target_arch = "wasm32"))]
pub use agent_loop::{post_to_agent, PostToAgentError};
#[cfg(not(target_arch = "wasm32"))]
pub use loop_hooks::has_route;
// P3's timer token, so P10's token-space test can name the real constant it
// must not collide with rather than restate `u64::MAX` and drift from it.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) use agent_loop::TIMER_TOKEN;

/// The wasm arm has no agent loop, so there is no stats line to add to.
/// Registration is accepted and dropped rather than `#[cfg]`-ed at every
/// call site.
#[cfg(target_arch = "wasm32")]
pub type StatsReporter = extern "C" fn();
#[cfg(target_arch = "wasm32")]
pub fn register_stats_reporter(_reporter: StatsReporter) {}
/// `PERRY_LOOP_STATS=1` wait metrics.
pub mod loop_stats;

use crate::timer::{
    js_callback_timer_next_deadline, js_interval_timer_next_deadline, js_timer_next_deadline,
};

// ============================================================================
// #1088 — Host-embedding wake callback.
//
// Hosts that drive the event loop themselves (Rust + winit, Qt, GTK4, …)
// sleep on OS primitives that don't observe Perry's internal `Condvar`. They
// register `(cb, ctx)` once via `perry_set_wake_callback`; `js_notify_main_thread`
// then invokes it on top of the existing condvar path so the host wakes
// instantly instead of polling. The callback runs on whatever thread called
// `js_notify_main_thread` (any tokio worker, any std::thread::spawn), so the
// host's implementation must be thread-safe — typical use is
// `EventLoopProxy::send_event(())` which is.
// ============================================================================

/// Host wake callback. Stored as raw pointers so the C FFI surface stays
/// trivially `unsafe extern "C"`. Either-or-both can be null; the
/// `cb` slot being null disables the wake.
static WAKE_CALLBACK: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());
static WAKE_CONTEXT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

/// Register a host wake callback. Passing `cb = NULL` clears the previous
/// registration. The `ctx` pointer is opaque to Perry — the host owns its
/// lifetime; we just hand it back on each invocation.
///
/// Thread-safety: the registration store is atomic; the callback itself is
/// invoked from `js_notify_main_thread`, which any producer thread may
/// call. Hosts must therefore use a thread-safe wake primitive (winit's
/// `EventLoopProxy`, a self-pipe, an eventfd, etc.).
///
/// # Safety
/// `cb` must remain callable for as long as it is registered. `ctx` must
/// remain valid for the same window. Pass `cb = NULL` before dropping
/// the target context to avoid use-after-free from a concurrent notify.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_set_wake_callback(
    cb: Option<unsafe extern "C" fn(*mut c_void)>,
    ctx: *mut c_void,
) {
    // Order matters: store the context first so any racing notifier that
    // observes the new cb pointer also sees a fresh ctx.
    WAKE_CONTEXT.store(ctx, Ordering::Release);
    let cb_ptr = cb.map(|f| f as *mut ()).unwrap_or(std::ptr::null_mut());
    WAKE_CALLBACK.store(cb_ptr, Ordering::Release);
}

#[inline]
fn invoke_host_wake_callback() {
    let cb_ptr = WAKE_CALLBACK.load(Ordering::Acquire);
    if cb_ptr.is_null() {
        return;
    }
    let ctx = WAKE_CONTEXT.load(Ordering::Acquire);
    // SAFETY: `cb` was registered by a host that guaranteed it remains
    // callable until cleared. We re-check non-null right above the call.
    unsafe {
        let cb: unsafe extern "C" fn(*mut c_void) = std::mem::transmute(cb_ptr);
        cb(ctx);
    }
}

/// Wake parked agent loops after a native FFI task is submitted. Its completion
/// is delivered through the normal async queue and `js_notify_main_thread`.
/// Kept for the live blocking-thread fallback in perry-stdlib's FFI bridge.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_work_submitted() {
    // PERRY_LOOP_STATS: this is a wake producer in its own right — it is the
    // ONLY way a cross-thread native submission reaches a parked turn — so it
    // stamps the wake-latency clock like `js_notify_main_thread` does. Without
    // this the histogram silently omits exactly these wakes. One relaxed load
    // when stats are off.
    #[cfg(not(target_arch = "wasm32"))]
    {
        loop_stats::note_notify();
        loop_hooks::wake();
    }
}

/// turnloop P1: run `f` against this agent's driver, creating or upgrading the
/// loop to the net profile first.
///
/// `None` means this thread has no loop — a host where loop creation failed,
/// or a second thread acting for an agent another thread already owns — and
/// the caller must keep its legacy transport.
/// That is the whole coexistence rule: a socket is either turnloop's or
/// tokio's for its entire life, never both. Since turnloop P9 a worker agent is
/// NOT in that list: it has a loop of its own.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn with_net_driver<R>(f: impl FnOnce(&mut turnloop::Loop) -> R) -> Option<R> {
    agent_loop::with_net_driver(f)
}

/// Issue the operations just submitted to this agent's driver; see
/// `agent_loop::issue_turn`. The WebAssembly transports have no driver.
pub(crate) fn issue_submitted() {
    #[cfg(not(target_arch = "wasm32"))]
    agent_loop::issue_turn();
}

/// turnloop P4: run `f` against this agent's driver for a blocking-pool
/// submission, creating the loop first.
///
/// Deliberately the **same profile** as the net path rather than a cheaper
/// pool-sized one. A profile upgrade *recreates* the loop, and a recreated
/// loop takes its `WorkPort` with it: a pool job still running on a worker
/// thread would then push its result into a closed port, which discards it,
/// and the awaiting promise would never settle. Sharing the net profile means
/// the only upgrade edge stays Wait → Net and it always runs *before* the
/// submission that needed it, so no upgrade can ever happen underneath an
/// outstanding job (`agent_loop::upgrade_profile` asserts exactly that).
/// The cost is the net profile's pooled read buffers in a process whose only
/// turnloop work is CPU-bound; that is the trade the note above buys.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn with_pool_driver<R>(f: impl FnOnce(&mut turnloop::Loop) -> R) -> Option<R> {
    with_net_driver(f)
}

/// Whether this thread owns its agent's loop and that loop still has work in
/// flight (a socket, a pool job): something only a turn here will complete.
#[cfg(not(target_arch = "wasm32"))]
pub fn agent_loop_has_outstanding_work() -> bool {
    loop_hooks::has_outstanding_work()
}

/// Wake `agent`'s loop; see `agent_loop::notify_agent`.
#[cfg(not(target_arch = "wasm32"))]
pub fn notify_agent_loop(agent: crate::agent::AgentId) {
    loop_hooks::notify_agent(agent);
}

/// Announce work queued for `agent` by another agent (a Worker's event for
/// its parent).
///
/// [`js_notify_main_thread`] is the wrong tool for that. Its loop wake is a
/// broadcast to every parked agent, and its `NOTIFIED` flag is consumed by
/// whichever agent's wait reads it first. So a sibling Worker could eat the
/// notify and leave the parent parked with the event queued until the idle
/// cap. The broadcast also woke every parked sibling for nothing. This wakes
/// the target's own loop, and the wake latches. The non-loop waiters still
/// see the notify: a host wake callback, and a condvar park in the degraded
/// mode. A target with no route falls back to the broadcast.
#[cfg(not(target_arch = "wasm32"))]
pub fn notify_agent_work(agent: crate::agent::AgentId) {
    if !loop_hooks::notify_agent(agent) {
        js_notify_main_thread();
        return;
    }
    NOTIFIED.store(true, Ordering::Release);
    loop_stats::note_notify();
    invoke_host_wake_callback();
    if WAITER_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    let mut flag = PUMP.flag.lock().unwrap();
    *flag = true;
    drop(flag);
    PUMP.cvar.notify_one();
}

/// Make the calling agent a target [`notify_agent_loop`] cannot miss, even
/// before its loop exists; see `agent_loop::claim_route_for_wakes`.
#[cfg(not(target_arch = "wasm32"))]
pub fn claim_agent_loop_route() -> bool {
    loop_hooks::claim_route()
}

// A WASI guest has exactly one agent and no loop to wake from another thread:
// the cross-agent wake entry points exist so `worker_threads` compiles, and do
// nothing (a Worker cannot be spawned there).
#[cfg(target_os = "wasi")]
pub fn notify_agent_loop(_agent: crate::agent::AgentId) {}
#[cfg(target_os = "wasi")]
pub fn notify_agent_work(_agent: crate::agent::AgentId) {}
#[cfg(target_os = "wasi")]
pub fn claim_agent_loop_route() -> bool {
    false
}

/// turnloop P4 (DESIGN §9, "`run_pending` becomes a bounded `turn`"): drive
/// this agent's loop for at most `budget_ms`, dispatching whatever completes.
///
/// The v1 `perry_ffi_run_pending` exists for a *synchronous* native API that
/// blocks the JS thread waiting for something another thread will deliver
/// (`js_ws_wait_for_message`). Under tokio that meant "drive the runtime";
/// under turnloop it means one bounded turn, because a turn is the only thing
/// that collects a pool completion. Returns immediately when this thread has
/// no loop, so the caller's legacy poll still works.
#[cfg(not(target_arch = "wasm32"))]
pub fn js_loop_turn_bounded(budget_ms: u64) {
    loop_hooks::turn_bounded(budget_ms);
}

/// One non-blocking turn of this thread's loop, for native UI hosts whose
/// run-loop pump otherwise never turns it (fetch / node:http only progress
/// on a turn).
#[cfg(not(target_arch = "wasm32"))]
#[unsafe(no_mangle)]
pub extern "C" fn js_loop_turn_nonblocking() {
    js_loop_turn_bounded(0);
}

// The generated event loop's poll phase (NXH13).
//
// libuv's poll phase runs between timers and check. While the immediate queue
// is non-empty its timeout is zero, otherwise it blocks until the next timer
// deadline; either way it dispatches every ready I/O callback, and Node runs
// the nextTick + microtask checkpoint after EACH of them. Only
// `js_event_loop_poll_phases` takes this phase, and only it asks for the
// per-callback checkpoint (`POLL_CHECKPOINT`), because every other turn of the
// loop (a native API waiting on its own completion, the `await` busy-wait)
// runs with a JS frame on the stack, where running jobs would be wrong.
crate::perry_thread_local! {
    static POLL_CHECKPOINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Take the poll phase's checkpoint request, clearing it so that a turn nested
/// inside one of the callbacks it dispatches does not inherit it. The caller
/// hands it back with [`restore_poll_checkpoint`].
pub(crate) fn take_poll_checkpoint() -> bool {
    POLL_CHECKPOINT.with(|c| c.replace(false))
}

pub(crate) fn restore_poll_checkpoint(on: bool) {
    POLL_CHECKPOINT.with(|c| c.set(on));
}

/// With `may_block`, park until the next deadline or a wake. Without it, one
/// nonblocking turn of this thread's loop: no loop is created, an idle loop with
/// no due deadline is not turned (`fast_turn`), and it is not the #1114 spin,
/// because the check phase runs next.
fn event_loop_poll(may_block: bool) {
    // A socket's EOF read behind data in an earlier poll is delivered here,
    // the poll after the check phase that ran that data's immediates: libuv
    // stops reading after a short read, so the EOF reaches Node one poll
    // later (`turnloop_net::defer_eof`).
    #[cfg(not(target_arch = "wasm32"))]
    {
        while crate::turnloop_net::deliver_due_eof() {
            crate::promise::microtasks::run_poll_callback_checkpoint();
        }
        crate::turnloop_net::poll_phase_begin();
    }
    let previous = POLL_CHECKPOINT.with(|c| c.replace(true));
    if may_block {
        js_wait_for_event();
    } else {
        #[cfg(not(target_arch = "wasm32"))]
        loop_hooks::fast();
    }
    POLL_CHECKPOINT.with(|c| c.set(previous));
}

/// The generated loop's close phase, after check: the `'close'` callbacks of
/// the handles whose close the poll phase received (libuv's
/// `uv__run_closing_handles`), each followed by its checkpoint.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_close_phase() {
    #[cfg(not(target_arch = "wasm32"))]
    agent_loop::run_close_phase();
}

/// The first half of an event-loop turn: the microtask checkpoint, the due
/// timers, then the stdlib pump. The pump delivers what the timers queued, so
/// it has to come before the poll phase: an http request made in a timer
/// callback emits 'socket' there, and the poll can bring that socket's
/// 'connect'.
///
/// With [`js_event_loop_poll_phases`] this is the whole turn, in Node's order,
/// for the generated loop and for the loop of a top-level await alike.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_due_phases() {
    crate::promise::microtasks::js_promise_run_microtasks_event_loop();
    crate::timer::js_event_loop_timers_phase();
    run_stdlib_pump();
}

/// The second half: the poll phase, which delivers the ready I/O and then the
/// native completions, the check phase and the close phase. The poll waits only
/// if `live` says that something can still end the wait and nothing is queued
/// for the check phase; Node computes a zero timeout there too.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_poll_phases(live: i32) {
    event_loop_poll(live != 0 && crate::timer::js_immediate_has_pending() == 0);
    crate::timer::js_event_loop_poll_callbacks();
    crate::timer::js_event_loop_check_phase();
    js_event_loop_close_phase();
}

/// Test-only: install an unrouted net-profile loop on this thread.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn install_net_loop_for_test() -> bool {
    agent_loop::install_unrouted_for_test(agent_loop::Profile::Net)
}

/// Test-only: one bounded turn plus completion dispatch.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn pump_net_for_test(budget: std::time::Duration) {
    agent_loop::turn_for_test(budget);
}

/// Test-only: drop this thread's loop and all P1 net state.
#[cfg(all(test, not(target_arch = "wasm32")))]
pub(crate) fn reset_net_loop_for_test() {
    agent_loop::reset_for_test();
}

/// turnloop P2: one nonblocking turn plus dispatch, for a caller that has just
/// submitted work whose completion the *next statement* depends on. See
/// `turnloop_proc::close_and_settle`.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn settle_loop_once() {
    loop_hooks::settle();
}

/// One non-blocking turn of this agent's loop plus dispatch, for a host that
/// owns the run loop itself (perry/ui on the Apple systems: `NSApp` / `UIApplication`
/// never return to the generated event loop, so `js_wait_for_event` — the only
/// other place the loop is turned — never runs). Without this, fetch, node:net
/// and node:http submit their work and no completion is ever collected: the
/// request is not even written to the socket. A no-op when this thread owns no
/// loop, so a UI program that does no native I/O pays one thread-local read.
#[unsafe(no_mangle)]
pub extern "C" fn js_loop_settle_once() {
    #[cfg(not(target_arch = "wasm32"))]
    loop_hooks::settle();
}

/// turnloop P1: whether this thread can take the turnloop net path, asked
/// without creating a loop.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn net_loop_available() -> bool {
    loop_hooks::net_available()
}

/// turnloop P9: destroy the calling *worker* agent's loop at
/// `agent::retire_agent`, settling its outstanding operations first.
///
/// Separate from [`shutdown_wait_driver`] only because that one also prints the
/// process-wide `[perry-loop-waits]` line, which belongs to the process-exit
/// funnel and must not be emitted once per Worker. The per-agent `[perry-loop]`
/// line still is — it is the only evidence a worker agent's loop ever ran.
pub fn shutdown_agent_loop() {
    #[cfg(not(target_arch = "wasm32"))]
    loop_hooks::shutdown();
}

/// Destroy the calling thread's agent loop at the process-exit funnel and, with
/// `PERRY_LOOP_STATS=1`, print its counters once (a diagnostic, not a behaviour
/// knob). Idempotent; a park after this uses the legacy path.
pub fn shutdown_wait_driver() {
    #[cfg(not(target_arch = "wasm32"))]
    {
        loop_hooks::shutdown();
        loop_stats::print_once("turnloop");
        // P1's own census. `completions=` on the line above is the driver's
        // whole turn output — net, process, JS timers and pool together — so it
        // cannot say what one request cost. This one can.
        service_hooks::net_stats();
    }
    #[cfg(target_arch = "wasm32")]
    {
        // Names the driver so a loop-stats run can prove which one it
        // measured. Only one is left on wasm now that the tokio-vs-turnloop
        // A/B arm is gone, but the line stays: `turnloop_p0_loop_stats.py`
        // parses it, and a driver named in the output is what makes a run's
        // subject checkable rather than assumed.
        static PRINTED: AtomicBool = AtomicBool::new(false);
        let driver = "legacy";
        if loop_stats::enabled() && !PRINTED.swap(true, Ordering::AcqRel) {
            eprintln!("[perry-loop] driver={driver}");
        }
        loop_stats::print_once(driver);
    }
}

struct Pump {
    /// `true` iff a producer notified since the last consumer reset.
    flag: Mutex<bool>,
    cvar: Condvar,
}

static PUMP: Pump = Pump {
    flag: Mutex::new(false),
    cvar: Condvar::new(),
};

/// Lock-free fast-path flag for `js_notify_main_thread`.
///
/// The hot path is a single-threaded async benchmark with millions of
/// promise resolutions per second, each of which must avoid the `PUMP.flag` mutex (a
/// syscall on contention, an atomic CAS even uncontended).
///
/// Protocol:
///   - `WAITER_COUNT` is incremented by the consumer just before entering
///     `cvar.wait_timeout` and decremented immediately after.
///   - `js_notify_main_thread` does a relaxed-load of `WAITER_COUNT`. If
///     it's zero (the consumer is busy draining queues, not waiting)
///     just store-true to `NOTIFIED` and return — no mutex, no syscall.
///   - When `WAITER_COUNT > 0`, fall through to the mutex+cvar path so
///     `notify_one` actually wakes the sleeping thread.
///
/// `js_wait_for_event` reads `NOTIFIED` first; if true, it consumes it
/// and returns immediately. Otherwise it takes the mutex + cvar path.
///
/// **#1114 nuance**: the NOTIFIED fast-path is **not** treated as "real
/// progress" for the spin-throttle below — every `js_promise_resolve`,
/// `js_async_step_chain`, and net/ws/http event push calls
/// `js_notify_main_thread`, so a hot async tick that does any internal
/// promise work flips NOTIFIED on every iteration. Counting those as
/// progress would mean the streak counter can never accumulate, and the
/// throttle becomes a no-op exactly when it's needed. So the fast-path
/// leaves the streak untouched (neither increments nor resets it); only
/// an actual `cvar.wait_timeout` sleep counts as progress.
static NOTIFIED: AtomicBool = AtomicBool::new(false);

crate::perry_thread_local! {
    /// #11434: a notify issued by THIS thread, for this thread's own
    /// `js_wait_for_event`. `NOTIFIED` is one process-wide flag, and every JS
    /// agent (the main thread and each `worker_threads` worker) consumes it in
    /// its own wait. A worker that queued work for itself outside its loop's
    /// turn (perry-ext-net releasing buffered socket data after a
    /// `'connection'` callback) set `NOTIFIED` and was not woken by
    /// `wake_parked_agents` (it was not parked); if the main thread's wait
    /// swapped the flag first, the worker then parked with its own events
    /// queued and never woke. A same-thread notify is kept here as well, where
    /// no other agent can consume it.
    static SELF_NOTIFIED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

static WAITER_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_NOTIFY_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_NOTIFY_DURING_DRAIN_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_NOTIFY_DRAIN_SUPPRESSED_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_WAIT_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_WAIT_FAST_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_WAIT_ZERO_COUNT: AtomicI64 = AtomicI64::new(0);
pub static PROFILE_WAIT_CONDVAR_COUNT: AtomicI64 = AtomicI64::new(0);
#[cfg(test)]
static TEST_FORCE_ZERO_BUDGET: AtomicBool = AtomicBool::new(false);

/// Idle-cap: even if every notify path were silent, the consumer
/// re-checks every second. Acts as a safety net only — the design
/// target is 0 unmatched notifies on the hot path.
const IDLE_CAP_MS: u64 = 1000;

/// #1114: adaptive spin-throttle.
///
/// The generated event loop (and the inline `await` poll loop) call
/// `js_wait_for_event` every iteration. The condvar fast paths
/// (`NOTIFIED`, or a real `wait_timeout` sleep) bound CPU to near-zero
/// in the common case. But there is a third exit — `budget_ms == 0`
/// ("a timer reads as due now") — that returns *immediately without
/// sleeping*. If anything keeps a timer/interval deadline pinned in the
/// past, or a tokio source re-arms a 0 ms-budget condition every
/// iteration, the loop spins at ~100 % CPU forever. That starves the
/// fastify request pump (it only gets one slice per loop iteration but
/// the loop never yields the core), so every HTTP route times out even
/// though TCP still accepts — exactly the #1114 wedge signature, with
/// GC `madvise` hot from the per-iteration allocation churn.
///
/// Transient `budget_ms == 0` is legitimate and must stay zero-latency
/// (a real 0 ms `setTimeout`/`setImmediate`, or a just-due timer the
/// loop body reaps within an iteration or two). So we only throttle a
/// *sustained* spin: count consecutive immediate budget-0 returns that
/// were not separated by a real condvar sleep; once the streak crosses
/// `SPIN_THROTTLE_AFTER`, sleep `SPIN_THROTTLE_SLEEP` before returning.
/// That caps a runaway loop at ~1 kHz (≤1 ms added dispatch latency —
/// well inside Node's own nested-timer clamping) while a normal program
/// never reaches the threshold. A real `cvar.wait_timeout` sleep resets
/// the streak, and so does a phase that ran an entry ([`note_phase_ran`]).
/// The NOTIFIED-fast-path return does **not** (see comment on `NOTIFIED`),
/// because hot async work flips NOTIFIED every iteration and would
/// otherwise mask a true wedge.
///
/// Escape hatch: `PERRY_SPIN_THROTTLE=0` (or `off`/`false`) restores the
/// old pure-spin behaviour for bisection, mirroring `PERRY_GEN_GC` etc.
const SPIN_THROTTLE_AFTER: u64 = 1024;
const SPIN_THROTTLE_SLEEP: Duration = Duration::from_millis(1);

fn spin_throttle_enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *crate::once_init::get_or_init(&ENABLED, || {
        !matches!(
            std::env::var("PERRY_SPIN_THROTTLE").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

thread_local! {
    /// Consecutive `budget_ms == 0` immediate returns with no intervening
    /// real wait or phase entry run. Reset to 0 on any genuine progress.
    static SPIN_STREAK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[inline]
fn spin_streak_reset() {
    SPIN_STREAK.with(|s| s.set(0));
}

/// A timer, poll or check phase took entries off its queue and ran them. The
/// deadline that gave the zero budget was consumed, so this is no wedge: a
/// chain of file reads, zlib or crypto callbacks is due on every turn and
/// never parks.
pub(crate) fn note_phase_ran(entries: i32) {
    if entries > 0 {
        spin_streak_reset();
    }
}

/// Read (without consuming) whether a producer has notified the main thread
/// since the last `js_wait_for_event` reset.
///
/// Used by the perry-stdlib wait-driver tick: it parks on the I/O reactor and
/// must end as soon as a native task queues a main-thread-visible result. The
/// tick clears stale wakes by checking THIS flag (the single source of truth)
/// rather than a stored notify permit, which can desync with `NOTIFIED` (the
/// fast-path consumes `NOTIFIED` but not the permit). The main loop clears
/// `NOTIFIED` before entering the tick, so a `true` here means a result was
/// queued *during* the tick.
#[unsafe(no_mangle)]
pub extern "C" fn js_main_thread_notified() -> i32 {
    i32::from(NOTIFIED.load(Ordering::Acquire))
}

/// Is there JS work the main thread should be running right now — a notify
/// since the last wait, or a queued microtask? The idle-time reclaim
/// (`gc/idle_reclaim.rs`) asks this between collector slices so input never
/// waits behind more than one slice. Does NOT consume the notify; the next
/// `js_wait_for_event` fast path does.
pub(crate) fn main_thread_wake_pending() -> bool {
    NOTIFIED.load(Ordering::Acquire)
        || SELF_NOTIFIED.with(std::cell::Cell::get)
        || unsafe { js_microtasks_pending() } > 0
}

/// Test-only: forget a notify left behind by an earlier test in the same
/// process. `NOTIFIED` is process-global (every promise resolution sets it),
/// and the production path consumes it in `js_wait_for_event`'s fast path
/// before any park-site work runs; a unit test that drives the park hook
/// directly needs the same clean slate.
#[cfg(test)]
pub(crate) fn clear_main_thread_notified_for_test() {
    NOTIFIED.store(false, Ordering::Release);
    SELF_NOTIFIED.with(|flag| flag.set(false));
}

/// Wake the main thread from `js_wait_for_event` (or a future call).
///
/// Safe to call from any thread, including the main thread itself.
/// Multiple notifies between consumer waits collapse to one wake — the
/// consumer drains the entire queue each pass anyway.
#[unsafe(no_mangle)]
pub extern "C" fn js_notify_main_thread() {
    if crate::promise::mt_profile_enabled() {
        PROFILE_NOTIFY_COUNT.fetch_add(1, Ordering::Relaxed);
        if crate::promise::microtasks::microtask_drain_active() {
            PROFILE_NOTIFY_DURING_DRAIN_COUNT.fetch_add(1, Ordering::Relaxed);
        }
    }
    // Mark notification visible to the consumer regardless of which
    // path it took (Release so subsequent producer side-effects are
    // visible).
    NOTIFIED.store(true, Ordering::Release);
    // #11434: and for this thread's own next wait, which no other agent's wait
    // can consume. Hot TLS (`perry_thread_local!`): this runs on every notify.
    // `try_with`: a notify during thread teardown is a no-op here rather than
    // a panic.
    let _ = SELF_NOTIFIED.try_with(|flag| flag.set(true));
    // PERRY_LOOP_STATS: stamp the notify for the wake-latency histogram before
    // any wake below can return the waiter. One relaxed load when off.
    loop_stats::note_notify();
    // #1088 — fan the wake out to the host-registered callback (if any)
    // BEFORE the WAITER_COUNT fast-path return. The host may be sleeping
    // on an OS primitive (winit's `EventLoopProxy`, an eventfd, …) that
    // Perry's condvar doesn't observe; without this hook a hot tokio
    // worker pushing fetch results would only wake the host on the next
    // OS-event tick. Registration is opt-in — `invoke_host_wake_callback`
    // is a single atomic-load when no host is listening, so callers that
    // never register pay essentially nothing.
    invoke_host_wake_callback();
    // turnloop P0: wake the primary agent's loop if it is inside a turn. One
    // atomic load otherwise; must follow the `NOTIFIED` store above.
    #[cfg(not(target_arch = "wasm32"))]
    loop_hooks::wake();
    // Hot path: no consumer is currently in `cvar.wait_timeout`, so
    // we don't need to take the mutex or signal the cvar — the next
    // call to `js_wait_for_event` will see `NOTIFIED == true` on the
    // atomic-load fast path and return immediately. This skips a
    // mutex acquire+release per call (= ~10 ns saved on uncontended
    // x86, more under load), which for 200k microtasks/await dominates
    // the per-await fixed cost.
    if WAITER_COUNT.load(Ordering::Acquire) == 0 {
        return;
    }
    // Slow path: a consumer is sleeping in `cvar.wait_timeout`. Take
    // the mutex to publish the flag under the lock (the cvar protocol
    // requires this), then signal. The mutex is contended only for the
    // brief duration the consumer holds it — uncontended in steady
    // state.
    let mut flag = PUMP.flag.lock().unwrap();
    *flag = true;
    drop(flag);
    PUMP.cvar.notify_one();
}

/// Notify after queueing promise/microtask work, unless this same thread is
/// already draining that queue to quiescence.
///
/// Cross-thread producers see a thread-local drain depth of zero and retain
/// the full wake path. Timer and rejection phases are outside the job-drain
/// scope as well, because work they queue is consumed by a later pump turn.
#[inline(always)]
pub(crate) fn js_notify_promise_progress() {
    if crate::promise::microtasks::microtask_job_drain_active() {
        if crate::promise::mt_profile_enabled() {
            PROFILE_NOTIFY_DRAIN_SUPPRESSED_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        return;
    }
    js_notify_main_thread();
}

// ============================================================================
// #1088 — Unified Event Loop FFI facade for host embedding.
//
// The internal pump surface (`js_promise_run_microtasks`, `js_run_stdlib_pump`,
// `js_microtasks_pending`, `js_*_timer_next_deadline`, the various
// `js_*_has_active_handles` shims) is correct but easy to mis-wire from a
// host: forgetting `js_run_stdlib_pump` silently hangs `fetch`; relying only
// on `js_microtasks_pending` to gate sleep ignores timers and stdlib I/O.
//
// The three functions below collapse the foot-guns into one obvious surface:
//
//   * `perry_poll()`           — drains microtasks + stdlib
//   * `perry_has_work()`       — true while anything is pending (microtasks,
//                                timers across all 3 queues, stdlib handles)
//   * `perry_next_wake_ms()`   — minimum timer/native deadline, or -1
//
// Pair with `perry_set_wake_callback` for polling-free integration.
// ============================================================================

unsafe extern "C" {
    fn js_promise_run_microtasks() -> i32;
    fn js_run_stdlib_pump();
    fn js_microtasks_pending() -> i32;
    fn js_stdlib_has_active_handles() -> i32;
}

/// Drain everything Perry is currently holding ready: microtask queue and
/// the stdlib pump (fetch / fs / ws / fastify / timers). Returns the number
/// of microtasks executed by `js_promise_run_microtasks`. The stdlib pump
/// doesn't report task counts, so the return value is a lower-bound proxy
/// for "did anything observable happen this tick".
///
/// Safe to call from the host's event-loop tick. Idempotent at zero cost
/// when there's no work — the stdlib pump trampoline bails immediately
/// when nothing is registered.
#[unsafe(no_mangle)]
pub extern "C" fn perry_poll() -> i32 {
    // SAFETY: every call site below is a Perry C FFI surface declared with
    // `extern "C"` linkage and stable across host builds; no thread-safety
    // invariants beyond what each individual function already documents.
    unsafe {
        let microtasks = js_promise_run_microtasks();
        js_run_stdlib_pump();
        microtasks
    }
}

/// The stdlib half of [`perry_poll`].
pub(crate) fn run_stdlib_pump() {
    // SAFETY: see `perry_poll`.
    unsafe { js_run_stdlib_pump() };
}

/// Returns 1 if the host should keep the event loop alive — anything
/// pending across all of Perry's internal queues. Use as the gate for
/// `ControlFlow::Wait` vs `ControlFlow::Poll` in winit, or the equivalent
/// in other event-loop frameworks.
///
/// Checks (any positive answer ⇒ has work):
///   * `js_microtasks_pending()`           — promise microtasks
///   * any of the 3 timer queues has a deadline ≥ 0
///   * `js_stdlib_has_active_handles()`    — fetch / ws / fastify / timers
#[unsafe(no_mangle)]
pub extern "C" fn perry_has_work() -> i32 {
    // SAFETY: same trampoline surface as `perry_poll`.
    let pending_microtasks = unsafe { js_microtasks_pending() };
    if pending_microtasks > 0 {
        return 1;
    }
    let has_timer = js_timer_next_deadline() >= 0.0
        || js_callback_timer_next_deadline() >= 0.0
        || js_interval_timer_next_deadline() >= 0.0;
    if has_timer {
        return 1;
    }
    if unsafe { js_stdlib_has_active_handles() } != 0 {
        return 1;
    }
    if crate::bun_ffi::callback::js_bun_ffi_has_active_threadsafe_callbacks() != 0 {
        return 1;
    }
    0
}

/// The sources beside this agent's timers that can put a deadline on the next
/// event-loop park, in milliseconds from now or -1.
/// The third slot is an optional callback rather than a hard stdlib reference,
/// so runtime-only binaries retain their existing link surface.
#[inline]
fn native_wake_sources_ms() -> [f64; 3] {
    #[cfg(target_os = "wasi")]
    let transport = crate::turnloop_net::next_wake_ms();
    #[cfg(not(target_os = "wasi"))]
    let transport = -1.0;
    // A WASI guest polls its UDP sockets (wasi_net/dgram.rs).
    #[cfg(target_os = "wasi")]
    let datagram = crate::module_hooks::dgram_next_wake_ms();
    #[cfg(not(target_os = "wasi"))]
    let datagram = -1.0;
    [
        transport,
        datagram,
        crate::stdlib_pump::stdlib_next_wake_ms(),
    ]
}

/// How long the legacy park may last from `now`: until the timer deadline
/// `timer`, a wake `native_ms` milliseconds ahead (-1: none) or the idle cap.
/// Exact, like the precise park: cut to whole milliseconds, a timer 0.9 ms
/// away reads as due and the loop spins until that millisecond is over.
fn legacy_park_budget(timer: Option<Instant>, native_ms: [f64; 3], now: Instant) -> Duration {
    let timer = timer.map(|at| at.saturating_duration_since(now));
    let native = native_ms
        .into_iter()
        .filter_map(|ms| Duration::try_from_secs_f64(ms / 1000.0).ok());
    native
        .chain(timer)
        .fold(Duration::from_millis(IDLE_CAP_MS), Duration::min)
}

/// What is left of a park of `budget` that has to end at `until`, read at `now`
/// after the idle reclaim: the hook counts whole milliseconds, and the time it
/// took comes off the part below 1 ms too.
fn park_left(budget: Duration, until: Instant, now: Instant) -> Duration {
    budget.min(until.saturating_duration_since(now))
}

/// Returns the closest pending wake-up across all timer queues and registered
/// stdlib one-shots, in milliseconds from now. Returns -1.0 when no deadline is
/// scheduled — the host can then sleep indefinitely (or until an OS event / a
/// wake callback fires).
///
/// NaN is *not* returned — keeps the return shape printable and avoids
/// surprising hosts that compare with `<`.
#[unsafe(no_mangle)]
pub extern "C" fn perry_next_wake_ms() -> f64 {
    let mut best: f64 = -1.0;
    let timers = js_timer_next_deadline();
    for d in native_wake_sources_ms().into_iter().chain([timers]) {
        if d < 0.0 {
            continue;
        }
        if best < 0.0 || d < best {
            best = d;
        }
    }
    best
}

/// Host-driven event loop (the watchOS and visionOS SwiftUI shells). When set, the
/// generated entry's event-drain loop exits after its initial microtask
/// flush instead of parking: the host shell owns the run loop and ticks the
/// timers, and `perry_main_init` must return so SwiftUI can render the app.
/// Set by the backend's `app_run()` — i.e. only when the user program
/// actually built a perry/ui App on a Swift-shell platform.
static EVENT_LOOP_HOST_DRIVEN: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub extern "C" fn js_set_event_loop_host_driven(v: i32) {
    EVENT_LOOP_HOST_DRIVEN.store(v != 0, Ordering::Relaxed);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_host_driven() -> i32 {
    EVENT_LOOP_HOST_DRIVEN.load(Ordering::Relaxed) as i32
}

/// Block until the next scheduled timer/native deadline fires, a notify
/// arrives, or the 1-second idle cap elapses — whichever is earliest. Returns
/// immediately if a notify arrived since the last call (the flag is cleared on
/// return). Replaces the old `js_sleep_ms` in the generated event loop and
/// `await` busy-wait.
#[unsafe(no_mangle)]
pub extern "C" fn js_wait_for_event() {
    // `PERRY_GC_CENSUS`: one relaxed atomic load; services a pending SIGUSR2
    // census request on the main thread before parking.
    crate::gc::census_poll_signal();
    if crate::promise::mt_profile_enabled() {
        PROFILE_WAIT_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    // FAST PATH: a notify was already issued since the last wait. The
    // hot async/await steady-state hits this every iteration.
    //
    // #1114: we deliberately do **not** reset the spin streak here.
    // `js_notify_main_thread` is called from inside every promise
    // resolution and every async-step chain, so a tight JobLoop tick
    // that does any internal async work flips NOTIFIED on essentially
    // every iteration of the event loop — resetting the streak here
    // means the throttle can never accumulate enough consecutive
    // budget==0 returns to fire, and the wedge it's meant to catch
    // (timer deadline pinned in the past + hot notifies) silently
    // pegs a core. Only `cvar.wait_timeout` actually sleeping counts
    // as "progress" for streak-reset purposes.
    // FAST PATH: there is pending JS work — a notify since the last wait, OR
    // queued microtasks. Either way we must run that JS, not park for the budget.
    // Drive turnloop briefly so pending JS work cannot starve native I/O.
    // #1114: do NOT reset the spin streak on this path.
    let self_notified = SELF_NOTIFIED.with(|flag| flag.replace(false));
    let was_notified = NOTIFIED.swap(false, Ordering::Acquire) || self_notified;
    if was_notified || unsafe { js_microtasks_pending() } > 0 {
        if crate::promise::mt_profile_enabled() {
            PROFILE_WAIT_FAST_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(not(target_arch = "wasm32"))]
        loop_hooks::fast();
        return;
    }

    // turnloop P0/P9: every JS agent parks on exact `Instant` deadlines in its
    // own loop. A second thread acting for an agent another thread already owns
    // (a host pump thread) falls through to the legacy park.
    #[cfg(not(target_arch = "wasm32"))]
    if loop_hooks::park() {
        return;
    }

    // turnloop P3: a queued `setImmediate`, or a native completion callback
    // awaiting its poll phase, must run on the very next turn — Node computes a
    // zero poll timeout while its immediate queue is non-empty. The precise park
    // above says the same thing for an agent with a loop; this covers the
    // threads that take the legacy park (a second thread acting for an agent
    // another thread owns). It goes through the shared zero-budget
    // return, so the #1114 throttle still bounds a caller that never runs the
    // phase that would drain the queue.
    if crate::timer::js_immediate_has_pending() != 0 {
        zero_budget_return();
        return;
    }

    let now = Instant::now();
    let mut budget = legacy_park_budget(
        crate::timer::next_timer_deadline(),
        native_wake_sources_ms(),
        now,
    );
    #[cfg(test)]
    if TEST_FORCE_ZERO_BUDGET.load(Ordering::Acquire) {
        budget = Duration::ZERO;
    }

    if budget.is_zero() {
        zero_budget_return();
        return;
    }
    // About to park: nothing notified, no microtask queued, no timer due. That
    // is the runtime's definition of idle, and idle time is the collector's to
    // use first — finishing a budgeted cycle the pacer left open, or starting
    // the idle-time old-gen reclaim if one is owed (`gc/idle_reclaim.rs`). The
    // hook steps in wake-checked slices; when it did work or a wake arrived
    // the timer budget computed above is stale, so go back around the loop
    // rather than parking on it. Otherwise park for whatever it left. Below
    // 1 ms there is no room for a slice.
    if budget >= Duration::from_millis(1) {
        let until = now + budget;
        let whole_ms = budget.as_millis() as u64;
        budget -= Duration::from_millis(whole_ms);
        match crate::gc::idle_reclaim_park_hook(whole_ms) {
            crate::gc::ParkVerdict::Resume => return,
            crate::gc::ParkVerdict::Park(left_ms) => budget += Duration::from_millis(left_ms),
        }
        budget = park_left(budget, until, Instant::now());
    }
    // Large freed blocks nothing has reused for a while go back to the host
    // now, not on every free (`wasm_discard.rs`).
    #[cfg(wasm_discard)]
    crate::wasm_discard::idle();
    // A WASI guest has no helper threads: it parks in one host poll that wakes
    // on socket readiness (TCP and UDP), stdin and, on preview 1, host signals
    // (`wasi_net::park`); the timed condvar park is left for when there is
    // nothing to wait on.
    #[cfg(target_os = "wasi")]
    if crate::turnloop_net::park(budget) {
        spin_streak_reset();
        return;
    }
    // Threads without an agent loop use the original condvar park (#84).
    condvar_park(budget);
}

/// The "a deadline is due now" return shared by the legacy and precise parks.
///
/// #1114: with exact `Instant` deadlines this branch does not fire for a deadline that is
/// merely sub-millisecond away. It still fires, legitimately and transiently, when a
/// timer is due. A *sustained* run of it needs a deadline source that reports a
/// due deadline its pump never consumes (the original #1114 wedge: a deadline
/// pinned in the past). The deadline and the expiry are the same heap root, and the
/// timers phase pops exactly the entries that root names. The throttle stays as the safety
/// net for the remaining sources (the stdlib provider, a host-registered
/// driver), not as a latency
/// mechanism.
fn zero_budget_return() {
    if crate::promise::mt_profile_enabled() {
        PROFILE_WAIT_ZERO_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    // A timer reads as due now — don't block. Transient hits stay
    // zero-latency; only a *sustained* budget-0 spin (the #1114
    // wedge) gets throttled so it can't peg a core and starve the
    // request pump. See `SPIN_THROTTLE_AFTER`.
    let mut throttled = false;
    if spin_throttle_enabled() {
        let streak = SPIN_STREAK.with(|s| {
            let n = s.get().saturating_add(1);
            s.set(n);
            n
        });
        if streak > SPIN_THROTTLE_AFTER {
            throttled = true;
            std::thread::sleep(SPIN_THROTTLE_SLEEP);
        }
    }
    loop_stats::note_zero_budget(throttled);
    // Even a due-timer loop must drive native I/O. This does not reset the
    // spin streak: only a real park or a phase that ran an entry does.
    #[cfg(not(target_arch = "wasm32"))]
    loop_hooks::fast();
}

/// The condvar park (#84) for `budget`, shared by the legacy path and the
/// precise path's turn-failure fallback.
fn condvar_park(budget: Duration) {
    // Slow path: take the cvar mutex and sleep on it. Mark ourselves
    // as a waiter first so concurrent notifiers go through the
    // mutex+cvar path (they won't see our wait if we registered after
    // they checked WAITER_COUNT and we'd miss the wake). The
    // mutex-protected `flag` covers the lost-wakeup window.
    WAITER_COUNT.fetch_add(1, Ordering::Release);
    if crate::promise::mt_profile_enabled() {
        PROFILE_WAIT_CONDVAR_COUNT.fetch_add(1, Ordering::Relaxed);
    }
    let mut flag = PUMP.flag.lock().unwrap();
    // Re-check NOTIFIED under the lock — a producer may have set it
    // between our atomic-load above and the WAITER_COUNT increment.
    // This is equivalent to the fast-path return at the top of the
    // function (just under the mutex), so — like the fast path — it
    // does **not** reset the spin streak. #1114.
    if NOTIFIED.swap(false, Ordering::Acquire) || *flag {
        *flag = false;
        WAITER_COUNT.fetch_sub(1, Ordering::Release);
        return;
    }
    let started = loop_stats::begin_wait(loop_stats::WaitKind::Condvar);
    let (mut new_flag, _) = PUMP.cvar.wait_timeout(flag, budget).unwrap();
    loop_stats::end_wait(loop_stats::WaitKind::Condvar, started);
    *new_flag = false;
    WAITER_COUNT.fetch_sub(1, Ordering::Release);
    NOTIFIED.store(false, Ordering::Release);
    // We actually slept on the cvar (even if the timeout was short or a
    // spurious wakeup fired) — that's the one path that yielded the
    // core, so it's the only one allowed to reset the streak.
    spin_streak_reset();
}

crate::perry_thread_local! {
    static HOST_KEEPS_THREAD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Called by a UI host before it runs `main()` on a thread that keeps running
/// JavaScript afterwards (the Android UI thread: `main()` returns to the
/// looper and every widget callback runs there). The generated exit epilogue
/// then leaves the thread's event loop and per-thread allocations alone
/// instead of tearing them down as if the process were exiting.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_keeps_thread_after_main() {
    HOST_KEEPS_THREAD.with(|keep| keep.set(true));
}

/// Whether [`perry_host_keeps_thread_after_main`] was called on this thread.
pub(crate) fn host_keeps_thread_after_main() -> bool {
    HOST_KEEPS_THREAD.with(std::cell::Cell::get)
}

/// Exit like Node does when top-level module evaluation is still pending but
/// the event loop has no refed work left to drive it.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_unsettled_top_level_await_exit() {
    const MESSAGE: &[u8] = b"Warning: Detected unsettled top-level await\n";
    // An embedded agent ends with Node's status 13; its host lives on.
    if crate::agent_state::active() {
        crate::agent_state::stdio::write_stderr_line("Warning: Detected unsettled top-level await");
        crate::agent_state::end_agent_here(13);
    }
    shutdown_wait_driver();

    #[cfg(unix)]
    unsafe {
        libc::write(
            libc::STDERR_FILENO,
            MESSAGE.as_ptr() as *const _,
            MESSAGE.len(),
        );
        libc::_exit(13);
    }

    #[cfg(windows)]
    {
        eprint!("{}", std::str::from_utf8(MESSAGE).unwrap_or(""));
        unsafe extern "system" {
            fn ExitProcess(uExitCode: u32);
        }
        unsafe {
            ExitProcess(13);
        }
    }

    #[cfg(not(any(unix, windows)))]
    {
        eprint!("{}", std::str::from_utf8(MESSAGE).unwrap_or(""));
        std::process::exit(13);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex as StdMutex};
    use std::thread;
    use std::time::Instant;

    /// Serializes tests that mutate the global timer queues so a
    /// transiently-due timer from one can't change another's wait
    /// budget. (`js_wait_for_event`'s budget is computed from global
    /// timer state — there is no per-thread injection point.)
    ///
    /// It also serializes every test that needs the PRIMARY agent's route
    /// (the process-wide wake route one thread at a time may hold): the loop
    /// tests here, `agent_loop`'s, and the child-process lifecycle fixtures all
    /// claim it, so a test that holds it while waiting starves the others. Take
    /// it through [`serial`], which tolerates poisoning so one failing test
    /// does not fail every test queued behind it.
    pub(in crate::event_pump) static SERIAL: StdMutex<()> = StdMutex::new(());

    /// Take [`SERIAL`], recovering from poisoning.
    pub(crate) fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// A promise settled while promise jobs are already draining must not
    /// leave a redundant event-loop wake behind. The active runner consumes
    /// the propagated job before returning; outside that scope the same
    /// helper must still publish a wake.
    #[test]
    fn promise_progress_notify_is_suppressed_during_job_drain() {
        let _g = serial();

        NOTIFIED.store(false, Ordering::Release);
        js_notify_promise_progress();
        assert!(NOTIFIED.swap(false, Ordering::Acquire));

        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        let mut observed_clean_drain = false;
        for _ in 0..32 {
            let promise = crate::promise::js_promise_new();
            crate::promise::js_promise_then(promise, std::ptr::null(), std::ptr::null());
            crate::promise::js_promise_resolve(promise, undefined);

            // Consume the required outside-drain notify, then run only the
            // promise-job phase so unrelated global timers cannot wake us.
            NOTIFIED.store(false, Ordering::Release);
            crate::promise::microtasks::js_promise_run_microtasks_checkpoint();
            if !NOTIFIED.load(Ordering::Acquire) {
                observed_clean_drain = true;
                break;
            }
            // A parallel runtime test may use the process-global notifier;
            // retry until we observe an uncontended drain.
            NOTIFIED.store(false, Ordering::Release);
        }

        assert!(
            observed_clean_drain,
            "promise propagation repeatedly left an event-loop wake behind"
        );
    }

    struct ForcedZeroBudgetGuard;

    impl ForcedZeroBudgetGuard {
        fn new() -> Self {
            TEST_FORCE_ZERO_BUDGET.store(true, Ordering::Release);
            Self
        }
    }

    impl Drop for ForcedZeroBudgetGuard {
        fn drop(&mut self) {
            TEST_FORCE_ZERO_BUDGET.store(false, Ordering::Release);
        }
    }

    /// Spec: wait returns within microseconds of a notify, well below the
    /// idle cap (1 s).
    #[test]
    fn notify_wakes_within_5ms() {
        let _g = serial();
        // Consume any prior pending notify so this test starts clean.
        js_wait_for_event();

        let woken_at = Arc::new(AtomicU64::new(0));
        let woken_at_clone = woken_at.clone();
        let consumer = thread::spawn(move || {
            let start = Instant::now();
            js_wait_for_event();
            woken_at_clone.store(start.elapsed().as_micros() as u64, Ordering::Relaxed);
        });

        // Give consumer time to enter wait_timeout.
        thread::sleep(Duration::from_millis(10));
        js_notify_main_thread();
        consumer.join().unwrap();

        let elapsed_us = woken_at.load(Ordering::Relaxed);
        // Consumer slept ~10 ms before notify, then woke up. Total elapsed
        // since consumer start should be ~10 ms + tiny wake latency.
        // #1444: a broken notify path blocks until the 1 s idle cap, so any
        // sub-cap return confirms the notify works. The old 50 ms bound
        // measured wake *latency* and false-failed when an overloaded runner
        // oversleeps the 10 ms producer sleep or delays the consumer wake;
        // 500 ms is robust and still an order of magnitude under the 1 s
        // lost-notify floor.
        assert!(
            elapsed_us < 500_000,
            "wake took {} us — notify path broken",
            elapsed_us
        );
    }

    /// Spec: a notify sent BEFORE the consumer waits is not lost.
    #[test]
    fn notify_before_wait_is_preserved() {
        let _g = serial();
        // Drain.
        js_wait_for_event();

        js_notify_main_thread();
        let start = Instant::now();
        js_wait_for_event(); // should return immediately
        let elapsed = start.elapsed();
        // #1444: a preserved notify returns essentially instantly; a *lost*
        // notify (the bug) blocks for the whole `IDLE_CAP_MS` (1 s) budget
        // since no timer is queued. The original `< 5 ms` bound asserted
        // wake *latency*, not the spec, and false-failed on overloaded CI
        // runners where scheduler preemption between `Instant::now()` and the
        // return alone exceeds 5 ms. Assert well under the 1 s lost-notify
        // floor instead — `IDLE_CAP_MS / 2` keeps a 500 ms margin in both
        // directions and stays deterministic under load.
        assert!(
            elapsed < Duration::from_millis(IDLE_CAP_MS / 2),
            "wait blocked despite prior notify: {:?}",
            elapsed
        );
    }

    /// Spec: wait does eventually return even with no notify (idle cap).
    /// Smoke-only — full IDLE_CAP_MS would be too slow for unit tests.
    ///
    /// `js_wait_for_event`'s budget is derived from the **process-global**
    /// timer queue, and it returns early when the **process-global**
    /// `NOTIFIED` flag is set. The `SERIAL` lock only serializes the other
    /// event_pump tests — it does not stop a parallel (non-event_pump) test
    /// from calling `js_notify_main_thread` or scheduling a sooner timer
    /// mid-wait, either of which wakes our wait before the 50ms budget and
    /// made this assertion flaky under load. So we don't assert a single
    /// timed wait blocks ~50ms; instead we re-arm and re-measure until we
    /// observe one clean, uninterrupted window (the common case is the first
    /// attempt). Each attempt clears the stale notify, drains any past-due
    /// timers polluting the budget, and reaps its own timer afterward.
    #[test]
    fn wait_returns_when_timer_due() {
        crate::test_isolation::in_own_process(|| {
            let _g = serial();
            let mut last_elapsed = Duration::ZERO;
            let mut blocked_for_timer = false;
            for _ in 0..40 {
                // Drain any already-expired timer (left by a parallel test or a
                // prior attempt) so it can't pin the budget at 0, and consume any
                // stale notify so the wait blocks on our timer rather than a
                // leftover flag.
                crate::timer::js_timer_tick();
                NOTIFIED.store(false, Ordering::Release);
                // Schedule a timer 50ms out so wait_for_event uses 50ms as budget.
                crate::timer::js_set_timeout(50.0);
                // js_set_timeout / the drain above can flip NOTIFIED via promise
                // resolution; clear it once more immediately before the wait.
                NOTIFIED.store(false, Ordering::Release);
                let start = Instant::now();
                js_wait_for_event();
                last_elapsed = start.elapsed();
                // Reap our 50ms timer so it can't leak a due deadline into the
                // next attempt or a later serialized test.
                std::thread::sleep(Duration::from_millis(60));
                crate::timer::js_timer_tick();
                // #1444: the lower bound (≥40ms) is the real spec — the wait
                // *blocked* for the ~50ms timer budget rather than spinning or
                // returning instantly. The upper bound only guards against a wait
                // that never returns; the old 500ms cap false-failed on
                // overloaded runners where a 50ms `wait_timeout` oversleeps well
                // past 500ms (the 1016s-vs-451s slow-runner signature in #1444),
                // so every attempt landed "too late" and the retry loop exhausted.
                // 5s tolerates that oversleep while still catching a truly stuck
                // wait.
                if (Duration::from_millis(40)..Duration::from_secs(5)).contains(&last_elapsed) {
                    blocked_for_timer = true;
                    break;
                }
                // Woken early (concurrent notify / sooner parallel timer) or
                // absurdly late (>5s stall) — retry for a clean window.
            }
            assert!(
                blocked_for_timer,
                "wait never blocked for the ~50ms timer budget across retries; last: {:?}",
                last_elapsed
            );
        });
    }

    /// #1114 spec: a *transient* budget-0 return stays zero-latency, but
    /// a *sustained* budget-0 spin is throttled so it can't peg a core.
    ///
    /// `NOTIFIED` is process-global, so any parallel test calling
    /// `js_notify_main_thread` resets this thread's streak. We can't
    /// prevent that across test binaries, so the throttle check is a
    /// retry-until-clean *single-call* measurement: a working 1 ms
    /// throttle yields ≥1 attempt with a ≥700 µs budget-0 return; a
    /// broken (or disabled) throttle can NEVER produce one, regardless
    /// of resets. That makes it deterministic, not flaky.
    #[test]
    fn sustained_budget_zero_spin_is_throttled() {
        let _g = serial();
        assert!(
            spin_throttle_enabled(),
            "throttle must be on by default for this test"
        );

        // Force the event-pump budget to zero without depending on the
        // process-global timer queue. Other runtime tests may clear that
        // queue in parallel, turning this warm-up into 1,025 idle-cap waits.
        let _budget = ForcedZeroBudgetGuard::new();

        // Transient zero-latency: a single budget-0 call with a fresh
        // streak returns effectively immediately. (A racing notify only
        // makes this return *faster* via the fast path — never slower —
        // so this upper bound is robust.)
        NOTIFIED.swap(false, Ordering::Acquire);
        spin_streak_reset();
        let t0 = Instant::now();
        js_wait_for_event();
        // #1444: a fresh streak does not throttle, so this returns without the
        // throttle's ~1ms sleep. The bound only needs to sit below the sleep's
        // order of magnitude scaled for an overloaded runner — 5ms preemption
        // alone tripped it under CI load; 200ms is robust and still catches an
        // erroneously-throttled transient call.
        assert!(
            t0.elapsed() < Duration::from_millis(200),
            "transient budget-0 must stay zero-latency, took {:?}",
            t0.elapsed()
        );

        // Sustained spin is throttled: push past the threshold, then
        // measure ONE call. If a parallel notify reset the streak mid
        // warm-up the measured call is cheap — retry. A genuinely
        // working throttle produces a ≥700 µs call within a few clean
        // attempts; a broken one never does.
        let mut throttled = Duration::ZERO;
        for _ in 0..8 {
            NOTIFIED.swap(false, Ordering::Acquire);
            spin_streak_reset();
            for _ in 0..=SPIN_THROTTLE_AFTER {
                js_wait_for_event();
            }
            let t = Instant::now();
            js_wait_for_event();
            let d = t.elapsed();
            if d > throttled {
                throttled = d;
            }
            if throttled >= Duration::from_micros(700) {
                break;
            }
        }
        assert!(
            throttled >= Duration::from_micros(700),
            "sustained budget-0 spin not throttled: best post-threshold \
             call was {:?} (a working 1ms throttle yields ≥700µs)",
            throttled
        );
        // #1444: guards against a throttle that sleeps grossly too long (the
        // configured delay is ~1ms). The old 1s cap could false-fail when an
        // overloaded runner adds hundreds of ms of scheduler latency on top of
        // the 1ms sleep; 5s still catches a seconds-scale over-sleep bug.
        assert!(
            throttled < Duration::from_secs(5),
            "throttle over-slept on a single call: {:?}",
            throttled
        );

        // A pending notify still returns immediately via the fast path
        // — the sub-µs async hot path is preserved when there's actual
        // work to drain — but the streak intentionally persists across
        // it so an interleaved notify-then-budget==0 wedge can't mask
        // itself (see `notified_interleave_does_not_mask_wedge` below).
        js_notify_main_thread();
        let t2 = Instant::now();
        js_wait_for_event(); // consumes NOTIFIED, returns immediately
                             // #1444: 5ms was scheduler-preemption-tight under CI load; 200ms is
                             // robust and still well below any budget-blocking behavior.
        assert!(
            t2.elapsed() < Duration::from_millis(200),
            "notify fast-path was not zero-latency: {:?}",
            t2.elapsed()
        );

        NOTIFIED.swap(false, Ordering::Acquire);
    }

    /// A callback that is due on every turn is work, not a wedge: running it
    /// clears the streak. A phase that finds nothing to run does not.
    #[test]
    fn a_phase_that_ran_an_entry_clears_the_spin_streak() {
        extern "C" fn noop(
            _closure: *const crate::closure::ClosureHeader,
            _this: crate::closure::JsThis,
        ) -> f64 {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
        let _g = serial();
        let _gc = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        while crate::timer::js_callback_timer_tick() > 0 {}
        SPIN_STREAK.with(|s| s.set(5_000));
        assert_eq!(crate::timer::js_callback_timer_tick(), 0);
        assert_eq!(SPIN_STREAK.with(|s| s.get()), 5_000);
        let callback = crate::closure::js_closure_alloc(crate::fn_info!(noop, 0), 0);
        crate::timer::schedule_native_turn(callback as i64, "FSREQCALLBACK");
        assert_eq!(crate::timer::js_callback_timer_tick(), 1);
        assert_eq!(SPIN_STREAK.with(|s| s.get()), 0);
    }

    /// A deadline less than a millisecond away is waited for, not read as due.
    #[test]
    fn the_legacy_park_waits_for_the_exact_deadline() {
        let none = [-1.0; 3];
        let us = Duration::from_micros;
        let now = Instant::now();
        let at = |micros| Some(now + us(micros));
        assert_eq!(legacy_park_budget(at(900), none, now), us(900));
        assert_eq!(legacy_park_budget(at(1_600), none, now), us(1_600));
        assert_eq!(
            legacy_park_budget(at(900), [-1.0, -1.0, 0.25], now),
            us(250)
        );
        assert_eq!(legacy_park_budget(at(900), [-1.0, 0.0, 5.0], now), us(0));
        assert_eq!(legacy_park_budget(Some(now), none, now + us(5)), us(0));
        let cap = Duration::from_millis(IDLE_CAP_MS);
        assert_eq!(legacy_park_budget(None, none, now), cap);
        assert_eq!(legacy_park_budget(at(9_000_000), none, now), cap);
    }

    /// A park after the idle reclaim ends at the deadline. For a timer 1.9 ms
    /// away the hook gives back whole milliseconds, and 0.9 ms are added.
    #[test]
    fn a_park_after_idle_reclaim_ends_at_the_deadline() {
        let us = Duration::from_micros;
        let now = Instant::now();
        let until = now + us(1_900);
        // The hook did nothing: the whole wait is left.
        assert_eq!(park_left(us(1_900), until, now), us(1_900));
        // It took 1.5 ms and gave 0 ms back: 0.4 ms are left, not 0.9 ms.
        assert_eq!(park_left(us(900), until, now + us(1_500)), us(400));
        // It ran past the deadline: no wait at all.
        assert_eq!(park_left(us(900), until, now + us(2_000)), us(0));
        // The hook's own answer stays the upper bound.
        assert_eq!(park_left(us(900), until, now), us(900));
    }

    /// #1114 regression: the JobLoop-shape wedge interleaves
    /// `js_notify_main_thread` (from promise resolutions / async-step
    /// chains during a busy tick) with `budget_ms == 0` returns (from
    /// a timer/interval deadline that doesn't advance). The original
    /// throttle reset the streak on every notify fast-path hit, so the
    /// budget-0 counter could never accumulate to the threshold and
    /// the throttle was structurally bypassed — CPU pegged at 99 % and
    /// every HTTP route timed out.
    ///
    /// This test alternates notify + budget-0 calls past the threshold
    /// and asserts that the throttle still fires. With the bug, no
    /// single post-threshold call ever takes more than a few µs (the
    /// notify path keeps resetting). With the fix, at least one of the
    /// budget-0 calls after the warm-up sleeps for the throttle delay.
    #[test]
    fn notified_interleave_does_not_mask_wedge() {
        let _g = serial();
        assert!(
            spin_throttle_enabled(),
            "throttle must be on by default for this test"
        );

        // Force the same budget-0 shape as a perpetually-due timer while
        // staying isolated from parallel tests that mutate the timer queue.
        let _budget = ForcedZeroBudgetGuard::new();

        let mut throttled = Duration::ZERO;
        // Retry loop guards against a parallel test pushing a notify
        // through in the gap between our notify and our wait — a
        // working throttle yields a ≥700 µs call within a few attempts,
        // a broken one never does (the streak never accumulates).
        for _ in 0..8 {
            NOTIFIED.swap(false, Ordering::Acquire);
            spin_streak_reset();
            // Warm-up: alternate notify and wait past the threshold.
            // Under the original code each notify reset the streak so
            // the threshold was never crossed; under the fix the
            // budget-0 streak accumulates uninterrupted.
            for _ in 0..=SPIN_THROTTLE_AFTER {
                js_notify_main_thread();
                js_wait_for_event(); // notify fast-path
                js_wait_for_event(); // budget==0 path
            }
            // One more notify+wait pair, then a measured budget-0 wait.
            js_notify_main_thread();
            js_wait_for_event();
            let t = Instant::now();
            js_wait_for_event(); // measured budget==0 wait
            let d = t.elapsed();
            if d > throttled {
                throttled = d;
            }
            if throttled >= Duration::from_micros(700) {
                break;
            }
        }

        assert!(
            throttled >= Duration::from_micros(700),
            "notify-interleaved budget-0 spin was not throttled: best \
             post-threshold call {:?} — the throttle is bypassed by \
             the notify fast-path, exactly the #1114 wedge",
            throttled
        );

        NOTIFIED.swap(false, Ordering::Acquire);
    }
}
