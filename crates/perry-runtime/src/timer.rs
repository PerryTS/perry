//! Timer support for `setTimeout` / `setInterval` / `setImmediate`.
//!
//! One store per JS agent (`timer/store.rs`) holds the timers: a slab plus two
//! `(deadline, seq)` min-heaps and a FIFO check queue.
//!
//! - Insert, cancel and expiry are O(log n), and the earliest deadline is the heap root.
//! - Partitioning by agent is the owner filter: `owns(owner)` is exactly
//!   `owner == current_agent()` (`agent.rs`), so selecting the calling agent's partition
//!   answers the same question structurally. Android's split (TypeScript on the
//!   `perry-native` thread, the pump on the UI thread) works because both resolve to
//!   `PRIMARY_AGENT`.
//! - The phases (`timer/phases.rs`) pop one entry at a time, so a `clearTimeout` from
//!   inside a sibling's callback cancels its target, which is what Node does (measured
//!   against 26.5.1).
//! - A cancelled entry leaves the heap immediately (DESIGN D6); there is no `cleared` flag.
//!
//! The store is process-global and `Mutex`-protected rather than
//! thread-local, because a pump thread acting for an agent must reach that
//! agent's timers (the Android case above).
//!
//! Phase ownership: this module schedules and cancels; `timer/phases.rs` runs
//! the timers and check phases in Node's order.

mod async_lifecycle;
mod mock;
mod phases;
use crate::timer::store::Due;
pub use phases::timers_phase_has_run;
mod store;
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) use store::snap_pending_timers;

use crate::promise::{Promise, js_promise_new};
use async_lifecycle::enqueue_destroy_ids;
use mock::{
    mock_clear_immediate, mock_clear_interval, mock_clear_timeout, schedule_mock_abort_timeout,
    schedule_mock_callback_timer, schedule_mock_interval_timer,
};
use std::any::Any;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};
use store::{Class, Entry};

pub use mock::{
    MOCK_TIMERS_ALL_APIS, MOCK_TIMERS_API_ABORT_SIGNAL_TIMEOUT, MOCK_TIMERS_API_DATE,
    MOCK_TIMERS_API_SET_IMMEDIATE, MOCK_TIMERS_API_SET_INTERVAL, MOCK_TIMERS_API_SET_TIMEOUT,
    js_mock_timers_date_now, js_mock_timers_enable, js_mock_timers_real_now_ms,
    js_mock_timers_reset, js_mock_timers_run_all, js_mock_timers_set_time, js_mock_timers_tick,
};

unsafe extern "C" {
    fn js_stdlib_has_active_handles() -> i32;
}

static START_TIME: Mutex<Option<Instant>> = Mutex::new(None);

// Opt-in event-path counters printed with `PERRY_MT_PROFILE=1`. Keeping these
// beside the store makes registrations, phase runs, and firings independently
// visible instead of asking a sampling profiler to catch sub-microsecond work.
pub static PROFILE_PROMISE_TIMER_REGISTRATIONS: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_CALLBACK_TIMER_REGISTRATIONS: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_INTERVAL_TIMER_REGISTRATIONS: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_PROMISE_TIMER_TICKS: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_CALLBACK_TIMER_TICKS: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_INTERVAL_TIMER_TICKS: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_PROMISE_TIMERS_FIRED: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_CALLBACK_TIMERS_FIRED: AtomicU64 = AtomicU64::new(0);
pub static PROFILE_INTERVAL_TIMERS_FIRED: AtomicU64 = AtomicU64::new(0);

/// Initialize the timer system (called once at startup). Returns the timer
/// origin (the program start this clock counts from).
fn ensure_initialized() -> Instant {
    let mut st = START_TIME.lock().unwrap();
    *st.get_or_insert_with(Instant::now)
}

/// libuv's loop clock: `uv_now`, whole milliseconds since the timer origin,
/// read fresh (`uv_update_time`) and floored.
///
/// Node starts a timer at `getLibuvNow()` and runs it when that clock, read at
/// the timers phase, is at least `start + delay` — both whole milliseconds. Two
/// `setTimeout(f, 1)` scheduled in the same millisecond therefore share one
/// deadline and fire in the same timers phase, back to back with only their
/// checkpoints between, never with a check phase between them. Perry kept the
/// exact `Instant` of each call, so the second deadline sat microseconds after
/// the first and a phase whose clock read fell between them split the pair.
/// Deadlines and the phase clock are both taken on this grid (NXH13).
pub(crate) fn loop_now(origin: Instant) -> Instant {
    let now = Instant::now();
    let ms = now.saturating_duration_since(origin).as_millis() as u64;
    origin + Duration::from_millis(ms)
}

/// Get current time in milliseconds since program start
#[unsafe(no_mangle)]
pub extern "C" fn js_timer_now() -> f64 {
    ensure_initialized();
    let st = START_TIME.lock().unwrap();
    st.map(|start| start.elapsed().as_millis() as f64)
        .unwrap_or(0.0)
}

// ── Scheduling ──────────────────────────────────────────────────────────────

/// Schedule a timer that resolves a promise after delay_ms milliseconds
/// Returns the promise that will be resolved
#[unsafe(no_mangle)]
pub extern "C" fn js_set_timeout(delay_ms: f64) -> *mut Promise {
    schedule_promise_timer(delay_ms, 0.0, true)
}

/// Schedule a timer with a specific resolve value
#[unsafe(no_mangle)]
pub extern "C" fn js_set_timeout_value(delay_ms: f64, value: f64) -> *mut Promise {
    schedule_promise_timer(delay_ms, value, true)
}

/// Schedule a promise timer with explicit event-loop liveness.
#[unsafe(no_mangle)]
pub extern "C" fn js_set_timeout_value_ref(
    delay_ms: f64,
    value: f64,
    has_ref: i32,
) -> *mut Promise {
    schedule_promise_timer(delay_ms, value, has_ref != 0)
}

fn schedule_promise_timer(delay_ms: f64, value: f64, has_ref: bool) -> *mut Promise {
    crate::promise::bump(&PROFILE_PROMISE_TIMER_REGISTRATIONS);
    let origin = ensure_initialized();

    let promise = js_promise_new();
    let deadline = loop_now(origin) + Duration::from_millis(normalize_timer_delay(delay_ms));
    store::with_current(|timers| {
        timers.insert_timer(Entry::promise(deadline, promise, value, has_ref));
    });
    sync_loop_timer();
    promise
}

/// Whether anything other than this agent's own timers keeps its loop alive.
fn other_event_sources_keep_loop_alive() -> bool {
    unsafe { js_stdlib_has_active_handles() != 0 }
}

/// Whether an unref'd timer may still contribute a wake deadline: it does while
/// something else keeps the loop running, and never on its own.
fn should_run_unref_promise_timers() -> bool {
    store::has_refed_timers() || store::has_refed_check() || other_event_sources_keep_loop_alive()
}

// ── The legacy per-class tick entries ───────────────────────────────────────
//
// All timers sit in one deadline-ordered heap, so "run the promise timers", "run the
// callback timers" and "run the intervals" are not separable: an interval and a timeout
// that are both due must interleave by deadline (Node walks one ordered structure; measured).
// These three exported symbols therefore all drive the same timers phase — the first call in a
// round does the work and the others find nothing due, which is exactly what a host
// that calls all three in sequence already expected.

/// Run the timers phase: every due promise timer, `setTimeout` and
/// `setInterval` callback, in deadline order.
#[unsafe(no_mangle)]
pub extern "C" fn js_timer_tick() -> i32 {
    crate::promise::bump(&PROFILE_PROMISE_TIMER_TICKS);
    phases::run_timers_phase()
}

/// The generated event loop's timers phase.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_timers_phase() -> i32 {
    crate::promise::bump(&PROFILE_PROMISE_TIMER_TICKS);
    phases::run_timers_phase()
}

/// The callback half of the generated event loop's poll phase: the native
/// completion callbacks (`fs`, `dns`, `crypto`), which run after the I/O pump
/// and before the check phase.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_poll_callbacks() -> i32 {
    phases::run_poll_callbacks()
}

/// The generated event loop's check phase (`setImmediate`), which runs AFTER
/// the poll phase.
#[unsafe(no_mangle)]
pub extern "C" fn js_event_loop_check_phase() -> i32 {
    crate::promise::bump(&PROFILE_CALLBACK_TIMER_TICKS);
    phases::run_check_phase()
}

/// Timers phase, then the poll callbacks, then the check phase — the whole
/// iteration's callback work, for a host that has no phases of its own.
#[unsafe(no_mangle)]
pub extern "C" fn js_callback_timer_tick() -> i32 {
    crate::promise::bump(&PROFILE_CALLBACK_TIMER_TICKS);
    phases::run_timers_phase() + phases::run_poll_callbacks() + phases::run_check_phase()
}

/// Legacy interval entry into the shared timers phase.
#[unsafe(no_mangle)]
pub extern "C" fn js_interval_timer_tick() -> i32 {
    crate::promise::bump(&PROFILE_INTERVAL_TIMER_TICKS);
    phases::run_timers_phase()
}

/// Compatibility entry used by generated startup drains.
#[unsafe(no_mangle)]
pub extern "C" fn js_timer_tick_if_refed() -> i32 {
    js_timer_tick()
}

/// One turn of a nested loop (`await` or the UI host). The enclosing callback
/// yields here. Its timer has already left the heap or been rearmed, so the
/// nested phases can run while ordinary drains inside callbacks stay guarded.
/// The enclosing timers phase, if there is one, goes on afterwards.
#[unsafe(no_mangle)]
pub extern "C" fn js_await_loop_tick_timers() -> i32 {
    let saved = TIMER_CALLBACK_DISPATCH_DEPTH.with(|depth| {
        let v = depth.get();
        depth.set(0);
        v
    });
    let outer = (saved > 0).then(|| store::with_current(|timers| timers.phase_state()));
    let fired =
        phases::run_timers_phase() + phases::run_poll_callbacks() + phases::run_check_phase();
    if let Some(outer) = outer {
        store::with_current(|timers| timers.restore_phase(outer));
    }
    TIMER_CALLBACK_DISPATCH_DEPTH.with(|depth| {
        depth.set(depth.get().saturating_add(saved));
    });
    fired
}

// ── Liveness and deadlines ──────────────────────────────────────────────────

/// Does a ref'd timers-phase entry keep this agent's event loop alive?
#[unsafe(no_mangle)]
pub extern "C" fn js_timer_has_pending() -> i32 {
    i32::from(store::has_refed_timers())
}

/// Does a ref'd check-phase entry keep this agent's event loop alive?
#[unsafe(no_mangle)]
pub extern "C" fn js_callback_timer_has_pending() -> i32 {
    i32::from(store::has_refed_check())
}

/// Same question as `js_timer_has_pending`; the generated loop's liveness
/// disjunction still asks all three.
#[unsafe(no_mangle)]
pub extern "C" fn js_interval_timer_has_pending() -> i32 {
    i32::from(store::has_refed_timers())
}

/// Is there anything in the check queue at all, ref'd or not?
///
/// The event loop must not park while this is true: Node computes a zero poll
/// timeout whenever the immediate queue is non-empty, so an immediate queued by
/// a check callback runs on the very next turn instead of after a park.
#[unsafe(no_mangle)]
pub extern "C" fn js_immediate_has_pending() -> i32 {
    // A parked EOF or a queued socket close is check-phase work too: a parked
    // EOF is delivered when the next check phase ends, a queued close when the
    // check phase in progress (or the next one) ends, so the loop must not
    // park ahead of either.
    #[cfg(not(target_arch = "wasm32"))]
    if crate::turnloop_net::eof_parked() || crate::turnloop_net::close_ready() {
        return 1;
    }
    // So is a checkpoint a thrown nextTick callback held: the check phase ends it.
    i32::from(store::check_pending() || crate::promise::microtasks::checkpoint_held())
}

/// Whether timers' own check-phase work is queued, socket work left out.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn immediate_queued() -> bool {
    store::check_pending()
}

/// The earliest deadline this agent must wake for, as an exact `Instant`.
///
/// turnloop P0 made this the precise park's input (no millisecond truncation);
/// P3 made it the heap root instead of a scan of three queues.
pub(crate) fn next_timer_deadline() -> Option<Instant> {
    let (refed, unrefed) = store::with_current_existing(|timers| timers.deadline_candidates())?;
    match (refed, unrefed) {
        // No unref'd timer: the question below never arises. This is the hot
        // path — the deadline is recomputed on every schedule and cancel so the
        // loop's armed timer stays in step, and `should_run_unref_*` reaches
        // into stdlib.
        (refed, None) => refed,
        (Some(refed), Some(unrefed)) if unrefed >= refed => Some(refed),
        (refed, Some(unrefed)) => {
            if should_run_unref_promise_timers() {
                Some(unrefed)
            } else {
                refed
            }
        }
    }
}

/// The legacy C deadline shape: whole milliseconds until the next deadline
/// (0 when due), or -1 when there is none. Kept for embedders; both parks read
/// the `Instant` directly.
fn whole_ms_until(at: Option<Instant>, now: Instant) -> f64 {
    match at {
        None => -1.0,
        Some(at) if at <= now => 0.0,
        Some(at) => (at - now).as_millis() as f64,
    }
}

/// Get the time until the next timer fires (in ms), or -1 if none.
#[unsafe(no_mangle)]
pub extern "C" fn js_timer_next_deadline() -> f64 {
    // The clock is read only when there is a deadline to measure against.
    match next_timer_deadline() {
        None => -1.0,
        at => whole_ms_until(at, Instant::now()),
    }
}

/// Same value as `js_timer_next_deadline`; kept so `js_wait_for_event` and
/// embedders that ask per class keep resolving.
#[unsafe(no_mangle)]
pub extern "C" fn js_callback_timer_next_deadline() -> f64 {
    js_timer_next_deadline()
}

/// Same value as `js_timer_next_deadline`.
#[unsafe(no_mangle)]
pub extern "C" fn js_interval_timer_next_deadline() -> f64 {
    js_timer_next_deadline()
}

/// Any entry at all, including unref'd ones and check-phase work: the "is a
/// timer phase worth running" predicate.
pub(crate) fn timer_phase_work_pending() -> bool {
    store::any_pending()
}

/// Drop every timer owned by `agent`, called from `crate::agent::retire_agent`
/// when a `perry/thread` worker exits.
///
/// A timer scheduled inside a worker can never legally fire: the worker has no
/// event loop of its own and no other agent may run its callback — the closure
/// lives in the worker's arena, which is unmapped at exit. Dropping the
/// partition is the honest end state, not a loss of work.
pub(crate) fn purge_agent_timers(agent: crate::agent::AgentId) {
    store::purge_agent(agent);
}

/// Drop queued timers and immediates that point into an exiting thread's
/// arena (`arena::thread_exit`).
pub(crate) fn release_timers_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    store::release_entries_in_freed_ranges(freed);
}

/// Sleep for the specified number of milliseconds.
/// This is a blocking sleep - use sparingly
#[unsafe(no_mangle)]
pub extern "C" fn js_sleep_ms(ms: f64) {
    if ms > 0.0 {
        std::thread::sleep(Duration::from_millis(ms as u64));
    }
}

/// Re-arm this agent's turnloop timer at the store's earliest deadline.
///
/// turnloop P3: the loop owns a single timer handle whose expiry is a real
/// `OpResult::Timer` completion, so a park that ends at a JS timer deadline is
/// a turnloop completion rather than a timeout Perry computed for itself
/// (DESIGN §9). It is deliberately `set_ref(false)`: Perry's own keep-alive
/// counters decide whether the loop stays alive, and an armed deadline must
/// never by itself answer `Loop::alive()`.
fn sync_loop_timer() {
    crate::event_pump::arm_agent_timer(next_timer_deadline());
}

/// Re-arm after the agent loop was rebuilt underneath the store (a P1 profile
/// upgrade discards the old loop and its timer handle with it).
pub(crate) fn resync_loop_timer() {
    sync_loop_timer();
}

// ── Handle kinds, ref state and the dispatch guard ──────────────────────────

/// Whether a timer handle came from `setTimeout`/`setInterval` or
/// `setImmediate`. Only the `hasRef()`/constructor registries need the
/// distinction now; the store's `Class` carries it for scheduling.
#[derive(Clone, Copy, Eq, PartialEq)]
enum CallbackTimerKind {
    Timeout,
    Immediate,
}

/// What the callback of a scheduled entry runs with as `this`.
#[derive(Clone, Copy)]
enum Receiver {
    /// The `Timeout` / `Immediate` object a JS timer builder returns.
    Handle(CallbackTimerKind),
    /// An object: node passes its request object (`RandomBytesJob`,
    /// `ReadFileContext`, `QueryReqWrap`).
    Job,
    Undefined,
}

// Shared id counter across callback timers AND intervals so a handle id is
// globally unique. Node treats Timeout/Interval as the same internal Timer
// type, so `clearTimeout(intervalHandle)` and `clearInterval(timeoutHandle)`
// are tolerated.
static NEXT_TIMER_ID: Mutex<i64> = Mutex::new(1);

mod gc_scan;
mod handle_object;
mod kept_start;
mod ref_states;
#[cfg(test)] // #7680: not re-exported; reach via `crate::timer::test_shared_queues::`
pub(crate) mod test_shared_queues;

pub use gc_scan::scan_timer_roots_mut;
pub(crate) use gc_scan::{new_timer_root_scan_state, scan_timer_roots_mut_step};
pub use ref_states::is_known_timer_id;
use ref_states::register_scheduled_timer;

pub(crate) use handle_object::{scan_timer_prototype_roots_mut, try_timer_method_fast_dispatch};
// `crate::timer::`-qualified only from unit tests (`timer/tests_inline.rs`,
// `gc/tests/handle_bound_method_name.rs`, `timer/ref_states.rs`'s test module);
// an unconditional `pub(crate) use` would be an unused import in a lib build
// and `-D warnings` would reject it.
use handle_object::{timer_handle_id, timer_object};
// #9202: `timer_handle_parts` is the ONE brand-checked decoder from a JS timer
// handle to its registry id, and `process.ref`/`process.unref`
// (`process/env_misc.rs`) need it in a lib build too, and a second copy of the decode
// would drift from this one.
// Unconditional is safe: that consumer exists in every cfg, so this is never an
// unused import. `TIMEOUT_CLASS_ID` still has no lib-build consumer and stays
// test-gated.
#[cfg(test)]
pub(crate) use handle_object::TIMEOUT_CLASS_ID;
pub(crate) use handle_object::timer_handle_parts;
#[cfg(test)]
pub(crate) use handle_object::timer_prototypes_for_tests;

static WARNED_NEGATIVE_TIMER_DELAY: AtomicBool = AtomicBool::new(false);
static WARNED_NAN_TIMER_DELAY: AtomicBool = AtomicBool::new(false);

thread_local! {
    static TIMER_CALLBACK_DISPATCH_DEPTH: std::cell::Cell<u32> =
        const { std::cell::Cell::new(0) };
}

fn in_timer_callback_dispatch() -> bool {
    TIMER_CALLBACK_DISPATCH_DEPTH.with(|depth| depth.get() > 0)
}

fn enter_timer_callback_dispatch() {
    TIMER_CALLBACK_DISPATCH_DEPTH.with(|depth| {
        depth.set(depth.get().saturating_add(1));
    });
}

fn leave_timer_callback_dispatch() {
    TIMER_CALLBACK_DISPATCH_DEPTH.with(|depth| {
        depth.set(depth.get().saturating_sub(1));
    });
}

fn timer_handle_value(id: i64) -> f64 {
    // A timer id is a word of unknown kind: the id band boxes as HANDLE_TAG.
    crate::value::js_nanbox_pointer(id)
}

/// Call the callback of a `mock.timers` entry: node applies it to undefined.
fn call_mock_timer_callback(
    callback: i64,
    args: &[f64],
    context: &crate::async_context::AsyncContextSnapshot,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback_handle =
        scope.root_raw_const_ptr(callback as *const crate::closure::ClosureHeader);
    let arg_handles = scope.root_nanbox_f64_slice(args);
    let previous = crate::async_context::enter_context(context);
    let mut previous = previous;
    let previous_roots = crate::async_context::root_snapshot(&scope, &previous);
    let a = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles);
    let cb = callback_handle.get_raw_const_ptr::<crate::closure::ClosureHeader>();
    crate::exception::with_uncaught_trap(|| unsafe {
        crate::closure::js_closure_call_array(
            cb as i64,
            crate::closure::JsThis::from_f64(f64::from_bits(crate::value::TAG_UNDEFINED)),
            a.as_ptr(),
            a.len() as i64,
        );
    });
    crate::async_context::refresh_snapshot_from_roots(&mut previous, &previous_roots);
    crate::async_context::restore_context(previous);
}

fn next_timer_id() -> i64 {
    let mut next = NEXT_TIMER_ID.lock().unwrap();
    let current = *next;
    *next += 1;
    if crate::hot_diag::receiver_repr_on() {
        crate::hot_diag::receiver_repr_note_constructed(crate::hot_diag::ReceiverReprFamily::Timer);
    }
    current
}

/// Call one timer callback with its arguments, under the uncaught-exception
/// trap and with the timer handle installed as `this`. `scope` already roots
/// nothing of this entry's: both the closure and the arguments are rooted here,
/// and re-read immediately before the call, because installing the receiver is
/// itself a collecting boundary. Without a `js_handle` the callback gets the
/// boxed id for a request object ([`Receiver::Job`]), else undefined.
fn call_timer_callback_entry(
    scope: &crate::gc::RuntimeHandleScope,
    id: i64,
    callback: &crate::gc::RuntimeHandle<'_>,
    args: &[crate::gc::RuntimeHandle<'_>],
    js_handle: &crate::gc::RuntimeHandle<'_>,
    job_receiver: bool,
) {
    let receiver = {
        let handle = js_handle.get_nanbox_f64();
        if job_receiver {
            timer_handle_value(id)
        } else {
            handle
        }
    };
    let this_handle = scope.root_nanbox_f64(receiver);
    crate::exception::with_uncaught_trap(|| {
        let a = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(args);
        unsafe {
            crate::closure::js_closure_call_array(
                crate::value::js_nanbox_get_pointer(callback.get_nanbox_f64()),
                crate::closure::JsThis::from_f64(this_handle.get_nanbox_f64()),
                a.as_ptr(),
                a.len() as i64,
            );
        }
    });
}

fn timer_delay_text(delay_ms: f64) -> String {
    if delay_ms.is_infinite() && delay_ms.is_sign_positive() {
        "Infinity".to_string()
    } else if delay_ms.is_infinite() && delay_ms.is_sign_negative() {
        "-Infinity".to_string()
    } else {
        delay_ms.to_string()
    }
}

fn timer_warning_string(s: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(crate::value::JSValue::string_ptr(ptr).bits())
}

fn emit_timer_delay_warning(kind: &str, message: String) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let message_handle = scope.root_nanbox_f64(timer_warning_string(&message));
    let kind_handle = scope.root_nanbox_f64(timer_warning_string(kind));
    crate::process::js_process_emit_warning(
        message_handle.get_nanbox_f64(),
        kind_handle.get_nanbox_f64(),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
}

fn coerce_timer_delay(delay_value: f64) -> f64 {
    let value = crate::value::JSValue::from_bits(delay_value.to_bits());
    if value.is_undefined() {
        1.0
    } else {
        crate::builtins::js_number_coerce(delay_value)
    }
}

fn normalize_timer_delay(delay_value: f64) -> u64 {
    const TIMEOUT_MAX: f64 = 2_147_483_647.0;
    let delay_ms = coerce_timer_delay(delay_value);
    if delay_ms > TIMEOUT_MAX {
        emit_timer_delay_warning(
            "TimeoutOverflowWarning",
            format!(
                "{} does not fit into a 32-bit signed integer.\nTimeout duration was set to 1.",
                timer_delay_text(delay_ms)
            ),
        );
        1
    } else if delay_ms < 0.0 {
        if !WARNED_NEGATIVE_TIMER_DELAY.swap(true, Ordering::AcqRel) {
            emit_timer_delay_warning(
                "TimeoutNegativeWarning",
                format!(
                    "{} is a negative number.\nTimeout duration was set to 1.",
                    timer_delay_text(delay_ms)
                ),
            );
        }
        1
    } else if delay_ms.is_nan() {
        if !WARNED_NAN_TIMER_DELAY.swap(true, Ordering::AcqRel) {
            emit_timer_delay_warning(
                "TimeoutNaNWarning",
                "NaN is not a number.\nTimeout duration was set to 1.".to_string(),
            );
        }
        1
    } else if delay_ms < 1.0 {
        // node's `Timeout`: `if (!(after >= 1 && after <= TIMEOUT_MAX)) after
        // = 1`. A `setTimeout(f, 0)` is a 1 ms timer, so one scheduled from a
        // close callback waits for the clock to move and runs after the next
        // check phase's immediates, not in the very next timers phase.
        1
    } else {
        delay_ms as u64
    }
}

/// `ref()`/`unref()` on a timer handle: record the state for `hasRef()` and
/// apply it to the queued entry, which moves it between the ref'd and unref'd
/// heaps (and therefore changes the agent's keep-alive count).
fn set_timer_ref_state(id: i64, has_ref: bool) {
    record_timer_ref_state(id, has_ref);
    store::with_current(|timers| timers.set_ref(id, has_ref));
    sync_loop_timer();
}

/// Record `id`'s ref state in the `hasRef()` registry only. For callers that
/// hold a timer lock or have already set the queued entry's `refed` directly.
fn record_timer_ref_state(id: i64, has_ref: bool) {
    // #10447: was `insert_bounded`, which evicted the oldest ids by insertion
    // order whether or not they were still scheduled — so 65,536 later timers
    // silently undid a live timer's `unref()` and dropped the id out of
    // `is_known_timer_id`, which is what makes `.hasRef()`/`.ref()`/`.unref()`
    // stop dispatching. `set_timer_ref_state` bounds the registry the same way
    // but only ever evicts RETIRED ids; a scheduled id is pinned.
    //
    // The keep-alive half of #10447 never reached this branch — P3 reads
    // `store::has_refed_timers()`, not this registry — but the handle-method
    // half did, and this is the fix for it.
    ref_states::set_timer_ref_state(id, has_ref);
}

// #340/#341: `timer_constructor_value` stood here. It fabricated a fresh
// `{ name: "Timeout" }` object on EVERY `t.constructor` read, because a small
// registry id has no prototype to carry one. The handle is an ordinary object
// now and its prototype owns a real `constructor`, so that read is an ordinary
// property lookup and the per-read allocation is gone with it.

#[unsafe(no_mangle)]
pub extern "C" fn js_timer_has_ref(timer_id: i64) -> i32 {
    // Node's `Timeout.hasRef()` returns the current ref state, which is
    // `true` by default and stays `true` after `clearTimeout` unless the
    // user explicitly called `.unref()` on the handle.
    // #10447: the registry's own accessor, which keeps Node's "an id we do not
    // hold reads as ref'd" default in one place instead of restating it here.
    ref_states::timer_has_ref_state(timer_id) as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn js_timer_ref(timer_id: i64) {
    set_timer_ref_state(timer_id, true);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_timer_unref(timer_id: i64) {
    set_timer_ref_state(timer_id, false);
}

/// Reschedule a Timeout using its original delay, matching Node's
/// `Timeout.refresh()` semantics. For intervals, resets the next-deadline
/// cursor to one full interval from now. The handle's ref state is left alone —
/// Node's `refresh()` re-inserts the timer and never re-refs it.
///
/// This finds a timer in the store: armed, or running its callback or the
/// microtasks of it. `kept_start::refresh` is for the timers that fired before.
#[unsafe(no_mangle)]
pub extern "C" fn js_timer_refresh(timer_id: i64) {
    if let Some(js_handle) = store::with_current(|timers| timers.take_over(timer_id)) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let ids = crate::async_hook_slots::init_scheduled_resource("Timeout", js_handle, None);
        // Nothing but this scope holds the new state until `renew`.
        if let Some(state) = crate::async_hook_slots::resource_state::get(ids.async_id) {
            scope.root_raw_mut_ptr(state);
        }
        let context = crate::async_context::capture_context();
        store::with_current(|timers| timers.renew(timer_id, context, ids));
    }
    let now = loop_now(ensure_initialized());
    if store::with_current(|timers| timers.refresh(timer_id, now)) {
        sync_loop_timer();
    }
}

/// Issue #2013 — validate the first argument of `setTimeout`/`setInterval`
/// /`setImmediate` so a non-callable value throws Node's
/// `TypeError [ERR_INVALID_ARG_TYPE]` shape instead of segfaulting on
/// the downstream pointer-deref of the unboxed handle. `value` is the
/// caller's NaN-boxed JS value (codegen passes the full f64 before the
/// `unbox_to_i64` that the existing FFIs require). `fn_name` is the
/// JS function name reported in the error message
/// (`"setTimeout"` / `"setInterval"` / `"setImmediate"`).
///
/// Returns the raw closure pointer (extracted via `unbox_to_i64`) for
/// the callable case so the codegen can pass it straight to the
/// scheduling entry without a second unbox.
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_timer_validate_callback(value: f64, fn_name_idx: i32) -> i64 {
    const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;
    const POINTER_MASK: u64 = 0x0000_FFFF_FFFF_FFFF;
    let bits = value.to_bits();
    if (bits & !POINTER_MASK) == POINTER_TAG {
        let callback = crate::closure::extract_closure_ptr(value);
        if !callback.is_null() {
            return callback as i64;
        }
    }
    // Promise executor resolve/reject callbacks are passed through this runtime
    // as raw closure pointer bits rather than NaN-boxed pointers. They are still
    // callable JS functions, so accept them after proving the candidate is a
    // Perry-managed closure. Do not call `is_closure_ptr` on arbitrary JS bits:
    // short strings and doubles can otherwise look pointer-ish enough to
    // segfault during validation.
    if let Some(ptr) = raw_closure_pointer(bits) {
        return ptr as i64;
    }
    // 0 = setTimeout, 1 = setInterval, 2 = setImmediate, anything
    // else falls back to the generic "callback" wording.
    let fn_name: &str = match fn_name_idx {
        0 => "setTimeout",
        1 => "setInterval",
        2 => "setImmediate",
        _ => "timer",
    };
    let message = format!(
        "The \"callback\" argument must be of type function. Received {}",
        crate::fs::validate::describe_received(value)
    );
    // `setTimeout` / `setInterval` / `setImmediate` all surface the
    // bad-callback case as ERR_INVALID_ARG_TYPE — the message body
    // varies a touch but the code does not.
    let _ = fn_name;
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn raw_closure_pointer(bits: u64) -> Option<usize> {
    const RAW_PTR_MAX: u64 = 0x0000_FFFF_FFFF_FFFF;
    if !(0x10000..=RAW_PTR_MAX).contains(&bits) || bits & 0x7 != 0 {
        return None;
    }
    let ptr = bits as usize;
    // #7531: band, not magnitude floor (0x1008 admitted every handle band).
    if !crate::value::addr_class::is_plausible_heap_addr(ptr) {
        return None;
    }
    let header_addr = ptr - crate::gc::GC_HEADER_SIZE;
    let header = header_addr as *const crate::gc::GcHeader;
    let tracked_malloc = crate::gc::gc_malloc_header_is_tracked(header);
    let arena_payload = !matches!(
        crate::arena::classify_heap_space(ptr),
        crate::arena::HeapSpace::Unknown
    );
    let arena_header = !matches!(
        crate::arena::classify_heap_space(header_addr),
        crate::arena::HeapSpace::Unknown
    );
    if !tracked_malloc && !(arena_payload && arena_header) {
        return None;
    }
    unsafe {
        if (*header).obj_type != crate::gc::GC_TYPE_CLOSURE {
            return None;
        }
        let size = (*header).size as usize;
        if size < crate::gc::GC_HEADER_SIZE || size as u64 > (1u64 << 34) {
            return None;
        }
        let is_arena = (*header).gc_flags & crate::gc::GC_FLAG_ARENA != 0;
        if tracked_malloc == is_arena {
            return None;
        }
    }
    crate::closure::is_closure_ptr(ptr).then_some(ptr)
}
#[unsafe(no_mangle)]
pub extern "C" fn js_set_timeout_callback(callback: i64, delay_ms: f64) -> i64 {
    schedule_js_timer(
        callback,
        delay_ms,
        Vec::new(),
        "Timeout",
        Class::Timeout,
        CallbackTimerKind::Timeout,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_set_immediate_callback(callback: i64) -> i64 {
    crate::effect!(host_write, timer);
    schedule_js_timer(
        callback,
        0.0,
        Vec::new(),
        "Immediate",
        Class::Immediate,
        CallbackTimerKind::Immediate,
    )
}

fn schedule_callback_timer(
    callback: i64,
    delay_ms: f64,
    args: Vec<f64>,
    type_name: &str,
    class: Class,
    trigger_async_id: Option<u64>,
) -> i64 {
    schedule_callback_timer_inner(
        callback,
        normalize_timer_delay(delay_ms),
        args,
        type_name,
        class,
        trigger_async_id,
        Receiver::Undefined,
    )
    .0
}

/// A JS-visible `setTimeout` / `setInterval` / `setImmediate`: schedules the
/// timer and returns its handle object. The handle is built BEFORE the
/// async_hooks `init` fires and is the `resource` that hook receives, so
/// `init(id, "Timeout", trigger, resource)`'s `resource === setTimeout(...)`,
/// as in Node (#11583).
///
/// Only these timers can belong to `mock.timers`, which replaces the functions
/// a program calls. A built-in module's own timers and completions stay real.
fn schedule_js_timer(
    callback: i64,
    delay_ms: f64,
    args: Vec<f64>,
    type_name: &str,
    class: Class,
    kind: CallbackTimerKind,
) -> i64 {
    let delay_ms = normalize_timer_delay(delay_ms);
    let mocked = if class == Class::Interval {
        schedule_mock_interval_timer(callback, delay_ms, args.clone())
    } else {
        schedule_mock_callback_timer(callback, delay_ms, args.clone(), kind)
    };
    if let Some(id) = mocked {
        return timer_object(id, kind);
    }
    let receiver = Receiver::Handle(kind);
    schedule_callback_timer_inner(callback, delay_ms, args, type_name, class, None, receiver).1
}

/// `delay_ms` is already normalized: whole milliseconds, as node's `Timeout`
/// clamps a JS delay ([`normalize_timer_delay`]), or the exact delay of a
/// runtime-owned turn ([`schedule_native_turn`]).
fn schedule_callback_timer_inner(
    callback: i64,
    delay_ms: u64,
    args: Vec<f64>,
    type_name: &str,
    class: Class,
    trigger_async_id: Option<u64>,
    receiver: Receiver,
) -> (i64, i64) {
    crate::promise::bump(if class == Class::Interval {
        &PROFILE_INTERVAL_TIMER_REGISTRATIONS
    } else {
        &PROFILE_CALLBACK_TIMER_REGISTRATIONS
    });
    queue_callback_timer(
        callback,
        delay_ms,
        args,
        type_name,
        class,
        trigger_async_id,
        receiver,
    )
}

/// The uncounted part of [`schedule_callback_timer_inner`].
fn queue_callback_timer(
    callback: i64,
    delay_ms: u64,
    args: Vec<f64>,
    type_name: &str,
    class: Class,
    trigger_async_id: Option<u64>,
    receiver: Receiver,
) -> (i64, i64) {
    let js_handle = match receiver {
        Receiver::Handle(kind) => Some(kind),
        Receiver::Job | Receiver::Undefined => None,
    };
    let origin = ensure_initialized();

    let scope = crate::gc::RuntimeHandleScope::new();
    let callback_handle =
        scope.root_raw_const_ptr(callback as *const crate::closure::ClosureHeader);
    let arg_handles = scope.root_nanbox_f64_slice(&args);
    // Only a timer has a start time: Node's `insert` reads the loop clock
    // (`getLibuvNow`, which updates libuv's time) once per timer, and an
    // Immediate has none. A check- or poll-phase entry runs in queue order and
    // nothing reads its deadline (the heap and `refresh` are timer-only), so it
    // carries the timer origin and scheduling it reads no clock.
    let deadline = if class.is_timer() {
        loop_now(origin) + Duration::from_millis(delay_ms)
    } else {
        origin
    };

    let id = next_timer_id();
    // #10447: registering PINS this id in the handle registry — it marks the id
    // scheduled, so it cannot be evicted while queued. The returned guard is
    // handed to the queue entry below and retires the id when that entry is
    // dropped. This replaces `record_timer_handle_kind`, whose own table had the
    // same evicting cap plus an O(n) `min()` scan per insert. (#340/#341 took
    // the KIND out of this registry — the handle object carries it now.)
    let scheduled = register_scheduled_timer(id);
    // The JS handle object, when there is one, is the async_hooks resource.
    let handle = js_handle
        .map(|kind| timer_object(id, kind))
        .filter(|&obj| obj != 0)
        .map(|obj| scope.root_nanbox_f64(crate::value::js_nanbox_pointer(obj)));
    let resource = || match &handle {
        Some(handle) => handle.get_nanbox_f64(),
        None => timer_handle_value(id),
    };

    let mut context = crate::async_context::capture_context();
    let context_roots = crate::async_context::root_snapshot(&scope, &context);
    let (ids, callback) = callback_handle.across_const::<crate::closure::ClosureHeader, _>(|| {
        crate::async_hook_slots::init_scheduled_resource(type_name, resource(), trigger_async_id)
    });
    // The queue entry owns the timer's state; keep it reachable until queued.
    if let Some(state) = crate::async_hook_slots::resource_state::get(ids.async_id) {
        scope.root_raw_mut_ptr(state);
    }
    crate::async_context::refresh_snapshot_from_roots(&mut context, &context_roots);

    // Re-read after `init_resource*`, which can move it.
    let js_handle_value = handle
        .as_ref()
        .map_or(f64::from_bits(crate::value::TAG_UNDEFINED), |h| {
            h.get_nanbox_f64()
        });
    let mut entry = Entry::callback(
        Due {
            id,
            class,
            deadline,
            delay_ms,
        },
        callback as i64,
        js_handle_value,
        crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&arg_handles),
        context,
        ids,
        Some(scheduled),
    );
    entry.job_receiver = matches!(receiver, Receiver::Job);
    store::with_current(|timers| {
        match class {
            c if c.is_timer() => timers.insert_timer(entry),
            Class::Pending => timers.insert_pending(entry),
            _ => timers.insert_check(entry),
        };
    });
    record_timer_ref_state(id, true);
    sync_loop_timer();

    let handle = handle.map_or(0, |handle| {
        crate::value::js_nanbox_get_pointer(handle.get_nanbox_f64())
    });
    (id, handle)
}

/// JS-style setTimeout that takes a callback function, delay, and a buffer
/// of trailing arguments (`setTimeout(resolve, delay, res)`; refs #665).
#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_set_timeout_callback_args(
    callback: i64,
    delay_ms: f64,
    args_ptr: *const f64,
    n_args: i32,
) -> i64 {
    schedule_js_timer(
        callback,
        delay_ms,
        args_from_raw(args_ptr, n_args),
        "Timeout",
        Class::Timeout,
        CallbackTimerKind::Timeout,
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_set_immediate_callback_args(
    callback: i64,
    args_ptr: *const f64,
    n_args: i32,
) -> i64 {
    crate::effect!(host_write, timer);
    schedule_js_timer(
        callback,
        0.0,
        args_from_raw(args_ptr, n_args),
        "Immediate",
        Class::Immediate,
        CallbackTimerKind::Immediate,
    )
}

/// Copy a codegen-supplied trailing-argument buffer; the caller may free it as
/// soon as the scheduling entry returns.
unsafe fn args_from_raw(args_ptr: *const f64, n_args: i32) -> Vec<f64> {
    if args_ptr.is_null() || n_args <= 0 {
        Vec::new()
    } else {
        std::slice::from_raw_parts(args_ptr, n_args as usize).to_vec()
    }
}

/// Schedule a native Node-style completion callback as its own async-hooks
/// provider. Native stdlib operations use the ordinary check queue for deferred
/// delivery, but must expose their actual provider name (for example
/// `PBKDF2REQUEST`) and execute with that provider's async id/resource rather
/// than masquerading as an `Immediate`. The callback runs with `this`
/// undefined; [`schedule_native_job_callback`] is for the others.
pub fn schedule_native_callback(callback: i64, args: &[f64], provider_type: &'static str) -> i64 {
    schedule_callback_timer(
        callback,
        0.0,
        args.to_vec(),
        provider_type,
        Class::Pending,
        None,
    )
}

/// [`schedule_native_callback`] for an API whose callback node calls on its
/// request object: `this` is an object.
pub fn schedule_native_job_callback(
    callback: i64,
    args: &[f64],
    provider_type: &'static str,
) -> i64 {
    let args = args.to_vec();
    schedule_native_provider(callback, args, provider_type, None, Receiver::Job)
}

fn schedule_native_provider(
    callback: i64,
    args: Vec<f64>,
    provider_type: &'static str,
    trigger_async_id: Option<u64>,
    receiver: Receiver,
) -> i64 {
    schedule_callback_timer_inner(
        callback,
        normalize_timer_delay(0.0),
        args,
        provider_type,
        Class::Pending,
        trigger_async_id,
        receiver,
    )
    .0
}

/// Internal runtime scheduling never goes through a JS-visible builder. The
/// `js_set_*_callback` entry points build the `Timeout` / `Immediate` handle a
/// program holds; a runtime-owned job (a zlib one-shot completion, an fs turn,
/// a deferred emit) has no JS holder, so it schedules here: the same loop
/// phase and keep-alive as the JS builder of that phase, its own async_hooks
/// provider type, and no handle object. The async_hooks `resource` it hands
/// `init` is the boxed timer id. Returns the timer id (`js_timer_unref` and
/// `clearTimeout` take it).
pub fn schedule_native_immediate(callback: i64, args: &[f64], provider_type: &'static str) -> i64 {
    schedule_callback_timer(
        callback,
        0.0,
        args.to_vec(),
        provider_type,
        Class::Immediate,
        None,
    )
}

/// A runtime-owned job that runs in the very next timers phase: an fs request
/// Perry performs on the next loop turn (`FSREQCALLBACK` / `FSREQPROMISE`).
/// It is not a node `Timeout`, so it takes no delay and node's 1 ms floor
/// for `setTimeout(f, 0)` does not apply to it.
pub fn schedule_native_turn(callback: i64, provider_type: &'static str) -> i64 {
    schedule_callback_timer_inner(
        callback,
        0,
        Vec::new(),
        provider_type,
        Class::Timeout,
        None,
        Receiver::Undefined,
    )
    .0
}

/// Remove the queued native turns whose closure runs `body`, in the order they
/// were scheduled, and return their closures; those turns never run. Nothing
/// allocates between the removal and the return, so a caller roots the closures
/// before its next allocation.
pub(crate) fn take_native_turns(body: *const u8) -> Vec<i64> {
    store::with_current(|timers| {
        timers.take_where(|entry| {
            entry.callback != 0
                && crate::closure::js_closure_get_func(entry.callback as *const _) == body
        })
    })
    .into_iter()
    .map(|entry| entry.callback)
    .collect()
}

/// The timers-phase sibling of [`schedule_native_immediate`]: an internal
/// node `Timeout` (an abort-signal or socket timeout), so its delay is
/// normalized as `setTimeout`'s is.
pub fn schedule_native_timeout(callback: i64, delay_ms: f64, provider_type: &'static str) -> i64 {
    schedule_callback_timer(
        callback,
        delay_ms,
        Vec::new(),
        provider_type,
        Class::Timeout,
        None,
    )
}

/// The timer of `AbortSignal.timeout`, an API that `mock.timers` replaces under
/// its own name.
pub(crate) fn schedule_abort_timeout(callback: i64, delay_ms: f64) -> i64 {
    // Once: each call of it can emit a warning.
    let delay_ms = normalize_timer_delay(delay_ms);
    schedule_mock_abort_timeout(callback, delay_ms)
        .unwrap_or_else(|| schedule_native_timeout(callback, delay_ms as f64, "Timeout"))
}

/// The timer of a `node:timers/promises` function: a node `Timeout` of `delay`
/// milliseconds, or an `Immediate` for `None`. `mock.timers` replaces the
/// callback forms and leaves this one real.
pub(crate) fn schedule_promise_callback_timer(callback: i64, delay: Option<f64>) -> i64 {
    let (delay_ms, type_name, class) = match delay {
        Some(ms) => (normalize_timer_delay(ms), "Timeout", Class::Timeout),
        None => (0, "Immediate", Class::Immediate),
    };
    schedule_callback_timer_inner(
        callback,
        delay_ms,
        Vec::new(),
        type_name,
        class,
        None,
        Receiver::Undefined,
    )
    .0
}

/// [`schedule_native_timeout`] for extension crates (an http client request
/// timeout: node arms the socket's internal `Timeout`). Returns the timer id.
#[unsafe(no_mangle)]
pub extern "C" fn js_perry_schedule_native_timeout(callback: i64, delay_ms: f64) -> i64 {
    schedule_native_timeout(callback, delay_ms, "Timeout")
}

/// Schedule the final callback in a provider chain while emitting the eager
/// native preparation stages ahead of it. Node's `fs.readFile` is implemented
/// as four chained FSREQCALLBACK operations (open, stat, read, close); Perry
/// performs those syscalls eagerly, but the observable hook graph must retain
/// the same four-resource ancestry. `on_request`: node calls the callback on its
/// `ReadFileContext`, so `this` is an object; else it is undefined.
pub fn schedule_native_callback_chain(
    callback: i64,
    args: &[f64],
    provider_type: &'static str,
    resource_count: usize,
    on_request: bool,
) -> i64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_raw_const_ptr(callback as *const crate::closure::ClosureHeader);
    let args = scope.root_nanbox_f64_slice(args);
    let mut trigger = crate::async_hook_slots::execution_async_id_u64();
    for _ in 1..resource_count {
        let resource = crate::object::js_object_alloc_null_proto(0, 0);
        let ids = crate::async_hook_slots::init_resource_with_trigger(
            provider_type,
            crate::value::js_nanbox_pointer(resource as i64),
            true,
            trigger,
        );
        crate::async_hook_slots::before(ids.async_id, ids.trigger_async_id);
        crate::async_hook_slots::after(ids.async_id);
        crate::async_hook_slots::destroy(ids.async_id);
        trigger = ids.async_id;
    }
    let args: Vec<f64> = args.iter().map(|arg| arg.get_nanbox_f64()).collect();
    callback.with_const_ptr(|callback: *const crate::closure::ClosureHeader| {
        schedule_native_provider(
            callback as i64,
            args,
            provider_type,
            Some(trigger),
            if on_request {
                Receiver::Job
            } else {
                Receiver::Undefined
            },
        )
    })
}

/// Runtime-owned intervals use the cancellation ID, not a JS handle pointer.
/// Keep scheduling, context capture and rooting identical to public intervals.
pub(crate) fn schedule_interval_callback(callback: i64, interval_ms: f64) -> i64 {
    schedule_callback_timer(
        callback,
        interval_ms,
        Vec::new(),
        "Timeout",
        Class::Interval,
        None,
    )
}

/// JS-style setInterval that takes a callback function and interval.
#[unsafe(no_mangle)]
pub extern "C" fn setInterval(callback: i64, interval_ms: f64) -> i64 {
    // node names an interval handle `Timeout` too, and `clearTimeout` /
    // `clearInterval` are interchangeable on it.
    schedule_js_timer(
        callback,
        interval_ms,
        Vec::new(),
        "Timeout",
        Class::Interval,
        CallbackTimerKind::Timeout,
    )
}

#[unsafe(no_mangle)]
pub(crate) unsafe extern "C" fn js_set_interval_callback_args(
    callback: i64,
    interval_ms: f64,
    args_ptr: *const f64,
    n_args: i32,
) -> i64 {
    schedule_js_timer(
        callback,
        interval_ms,
        args_from_raw(args_ptr, n_args),
        "Timeout",
        Class::Interval,
        CallbackTimerKind::Timeout,
    )
}

/// How many `setTimeout`/`setInterval` handles this agent has outstanding —
/// `process.getActiveResourcesInfo()`.
pub fn active_timeout_resource_count() -> usize {
    store::with_current_existing(|timers| timers.timeout_resource_count()).unwrap_or(0)
        + mock::mock_timeout_resource_count()
}

// ── Cancellation ────────────────────────────────────────────────────────────

/// Remove a queued entry and queue its async-hooks `destroy`.
fn clear_entry(timer_id: i64, accept: fn(Class) -> bool) {
    let async_id = store::with_current(|timers| {
        timers
            .remove_by_id(timer_id, accept)
            .map(|entry| entry.async_id)
    });
    enqueue_destroy_ids([async_id, None]);
    sync_loop_timer();
}

/// Clear a Timeout by ID. Also clears intervals so Node's interchangeable
/// `clearTimeout(intervalHandle)` shape works. Immediate handles are distinct
/// and are only canceled by `clearImmediate`.
#[unsafe(no_mangle)]
pub extern "C" fn clearTimeout(timer_id: i64) {
    mock_clear_timeout(timer_id);
    clear_entry(timer_id, |class| {
        matches!(class, Class::Timeout | Class::Interval)
    });
}

/// Clear an interval timer by ID. Also clears Timeout callback timers so
/// Node's interchangeable `clearInterval(timeoutHandle)` shape works.
#[unsafe(no_mangle)]
pub extern "C" fn clearInterval(interval_id: i64) {
    mock_clear_interval(interval_id);
    clear_entry(interval_id, |class| {
        matches!(class, Class::Timeout | Class::Interval)
    });
}

/// Clear an Immediate by ID. Timeout/Interval handles are distinct and are not
/// canceled by `clearImmediate`.
#[unsafe(no_mangle)]
pub extern "C" fn clearImmediate(timer_id: i64) {
    mock_clear_immediate(timer_id);
    // A native completion callback shares the `Immediate` handle kind, so an
    // explicit `clearImmediate` of one keeps working exactly as it did when the
    // two shared a queue.
    clear_entry(timer_id, |class| {
        matches!(class, Class::Immediate | Class::Pending)
    });
}

/// Resolve a `clearTimeout`/`clearInterval` argument to a timer id. Accepts
/// both the Timeout/Immediate handle (POINTER_TAG, lower 48 bits = id) and the
/// primitive numeric id (`+timeout`), so `clearTimeout(+t)` works (#1213).
/// Returns `None` for nullish/other values (a no-op clear, matching Node).
fn arg_to_timer_id(arg: f64) -> Option<i64> {
    // #340/#341: the handle is an ordinary object carrying its id, so resolve
    // that first. The raw-id arms below stay for `clearTimeout(+t)` (#1213) and
    // for any value minted before this family migrated.
    if let Some(id) = timer_handle_id(arg) {
        return Some(id);
    }
    let v = crate::value::JSValue::from_bits(arg.to_bits());
    if v.is_number() {
        let n = v.as_number();
        n.is_finite().then_some(n as i64)
    } else if let Some(s) = crate::node_submodules::diagnostics::decode_string_value(arg) {
        if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse::<i64>().ok()
        } else {
            None
        }
    } else if v.is_pointer() {
        Some((arg.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64)
    } else {
        None
    }
}

/// `clearTimeout(handleOrId)` — accepts the handle or its numeric id (#1213).
#[unsafe(no_mangle)]
pub extern "C" fn js_clear_timeout_value(arg: f64) {
    kept_start::take(arg);
    if let Some(id) = arg_to_timer_id(arg) {
        clearTimeout(id);
    }
}

/// `clearInterval(handleOrId)` — accepts the handle or its numeric id (#1213).
#[unsafe(no_mangle)]
pub extern "C" fn js_clear_interval_value(arg: f64) {
    kept_start::take(arg);
    if let Some(id) = arg_to_timer_id(arg) {
        clearInterval(id);
    }
}

/// `clearImmediate(handleOrId)` — accepts the Immediate handle or primitive id.
#[unsafe(no_mangle)]
pub extern "C" fn js_clear_immediate_value(arg: f64) {
    if let Some(id) = arg_to_timer_id(arg) {
        clearImmediate(id);
    }
}

/// GC root scanner: mark all values reachable from this agent's timer store.
pub fn scan_timer_roots(mark: &mut dyn FnMut(f64)) {
    let mut visitor = crate::gc::RuntimeRootVisitor::for_copy(mark);
    scan_timer_roots_mut(&mut visitor);
}

/// `PERRY_GC_CENSUS`: the agent timer store.
pub(crate) fn timer_tables_census() -> Vec<crate::gc::census::SideTableRow> {
    // The handle registry is a bounded side table in its own right (#10447):
    // it outlives the queue entries, since a retired id stays queryable until
    // evicted. Leaving it out would under-report what timers retain.
    let mut rows = store::census_rows();
    rows.push(ref_states::ref_states_census());
    rows
}

#[path = "timer/tests_inline.rs"]
#[cfg(test)]
mod tests_inline;
// Helpers other modules reach as `crate::timer::…`; the extraction above
// moved their definitions, so re-export them at the original path.
#[cfg(test)]
pub(crate) use tests_inline::*;
