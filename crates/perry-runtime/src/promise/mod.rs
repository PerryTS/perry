//! Promise implementation for async/await support
//!
//! This is a simplified Promise implementation for the Perry runtime.
//! It supports basic resolve/reject and then/catch chaining.
//!
//! This module is split into topical sub-modules; see siblings for the
//! per-area implementation. `mod.rs` owns the shared infrastructure
//! (instrumentation counters, thread-local task queue, async-context
//! plumbing, Promise/Task/InlineTrap types) and re-exports the public
//! API surface.

use std::cell::RefCell;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering};

use crate::async_context::{
    AsyncContextSnapshot, capture_context, restore_context, scan_snapshot_roots_mut,
};

mod all_slot;
pub(crate) mod api_hooks;
pub mod assimilate;
pub mod async_step;
mod await_reaction;
pub mod checked_dispatch;
pub mod combinators;
mod job_queue;
use job_queue::EnqueuePromiseJob;
pub(crate) use job_queue::discard_cancelled_guest_jobs;
pub(crate) use job_queue::eligible_guest_jobs_pending;
#[cfg(test)]
mod cross_thread_pin_tests;
pub(crate) mod host_calls;
#[cfg(feature = "native-host-jobs")]
mod host_jobs;
#[cfg(feature = "native-host-rejections")]
mod host_rejections;
#[cfg(all(test, feature = "native-host-rejections"))]
mod host_rejections_creation_tests;
#[cfg(test)]
mod iter_result_number_tests;
pub mod microtasks;
#[cfg(feature = "native-host-jobs")]
pub use host_jobs::{
    perry_discard_pending_promise_jobs_v1, perry_enqueue_host_microtask_v1,
    perry_install_host_job_exception_reporter_v1, perry_promise_resolve_value_v1,
};
#[cfg(feature = "native-host-rejections")]
pub use host_rejections::{
    HostPromiseTrackerV1, perry_install_promise_tracker_v1, perry_promise_has_handler_v1,
    perry_remove_promise_tracker_v1,
};
pub mod native_async;
pub(crate) mod operation_owner;
mod owned_state;
pub mod reactions;
pub mod rejection;
#[cfg(test)]
mod rejection_gc_tests;
#[cfg(test)]
mod rejection_loop_tests;
#[cfg(test)]
mod resolving_function_kind_tests;
pub mod scanners;
#[cfg(test)]
mod settle_hook_gc_tests;
mod settled_step;
#[cfg(all(test, perry_gc_instruments))]
mod snap_pending_job_tests;
#[cfg(all(test, perry_gc_instruments))]
mod snap_pending_queue_tests;
pub use settled_step::js_async_step_resume_now;
pub mod spec_combinators;
pub(crate) mod step_completion;
pub mod subclass;
pub mod then;
pub(crate) mod then_probe;

// ─── Explicit named re-exports ────────────────────────────────────
// The full pre-split public surface. Anything new that needs to be
// FFI-visible MUST be added here so the linker still sees it.

pub use async_step::{
    js_array_from_async, js_async_first_call, js_async_step_chain, js_async_step_done,
    js_get_current_step_closure, js_promise_resolved, js_promise_resolved_catching,
    js_promise_resolved_then, scan_async_step_thunk_cache, scan_async_step_thunk_cache_mut,
};
pub use checked_dispatch::{
    js_promise_catch_checked, js_promise_closure_arg, js_promise_finally_checked,
    js_promise_then_checked,
};
pub use combinators::{
    js_assimilate_thenable, js_await_any_promise, js_is_promise, js_promise_all,
    js_promise_all_settled, js_promise_any, js_promise_new_with_executor, js_promise_race,
    js_promise_rejected, js_promise_schedule_resolve, js_promise_try, js_value_is_promise,
};
pub use microtasks::{
    js_promise_run_before_exit_checkpoint, js_promise_run_microtasks,
    js_promise_run_microtasks_await_loop, js_promise_run_microtasks_event_loop,
};
pub use native_async::{
    NativeAsyncCompletion, PERRY_NATIVE_ASYNC_ALREADY_COMPLETED,
    PERRY_NATIVE_ASYNC_CLEANUP_ON_CANCEL, PERRY_NATIVE_ASYNC_CLEANUP_ON_REJECT,
    PERRY_NATIVE_ASYNC_CLEANUP_ON_SUCCESS, PERRY_NATIVE_ASYNC_INVALID, PERRY_NATIVE_ASYNC_OK,
    PERRY_NATIVE_ASYNC_THREAD_MAIN, PERRY_NATIVE_ASYNC_WRONG_THREAD,
    js_native_async_completion_attach_handle, js_native_async_completion_cancel,
    js_native_async_completion_new, js_native_async_completion_promise,
    js_native_async_completion_reject_bits, js_native_async_completion_reject_promise_bits,
    js_native_async_completion_reject_string, js_native_async_completion_resolve_bits,
    js_native_async_completion_resolve_promise_bits, js_native_async_drop_promise_token,
    js_native_async_has_active, js_native_async_process_pending, native_async_promise_has_token,
    scan_native_async_completion_roots_mut,
};
pub(crate) use reactions::js_promise_attach_settle_listener;
pub(crate) use rejection::mark_rejection_handled;
pub use rejection::{
    js_promise_mark_internally_handled, js_promise_report_unhandled_rejections,
    scan_unhandled_rejection_roots_mut,
};
pub use scanners::{js_promise_with_resolvers, scan_promise_roots, scan_promise_roots_mut};
pub(crate) use scanners::{new_promise_root_scan_state, scan_promise_roots_mut_step};
pub use spec_combinators::{
    js_promise_all_settled_spec, js_promise_all_spec, js_promise_any_spec, js_promise_race_spec,
    js_promise_reject_spec, js_promise_resolve_spec, js_promise_try_spec,
    js_promise_with_resolvers_spec,
};
pub use subclass::js_promise_subclass_init;
pub(crate) use subclass::{own_backing_promise, subclass_backing_promise};
pub(crate) use then::js_promise_bound_method;
pub(crate) use then::{
    box_promise_ptr, js_promise_attach_handlers, promise_has_own_constructor,
    promise_has_own_property, promise_proto_method, promise_prototype_catch_thunk,
    promise_prototype_finally_thunk, promise_prototype_then_thunk,
};
pub use then::{
    js_promise_catch, js_promise_finally, js_promise_new, js_promise_new_cross_thread,
    js_promise_reason, js_promise_reject, js_promise_resolve, js_promise_resolve_with_promise,
    js_promise_result, js_promise_state, js_promise_then, js_promise_value,
};

#[cfg(test)]
pub(crate) use scanners::{
    test_clear_promise_scanner_roots, test_current_microtask_value,
    test_seed_async_step_thunk_cache, test_seed_promise_context, test_seed_promise_scanner_roots,
    test_store_with_resolvers_result_fields,
};

// Cached `PERRY_MT_PROFILE` flag, populated once at process start.
// All instrumentation counter increments check this first — when
// profiling is OFF (the common case) each bump compiles down to a
// relaxed atomic load + conditional branch (~1 ns) instead of a
// relaxed atomic add (~4-5 ns on Apple Silicon). For a kernel that
// runs 200k microtasks with ~3 counter bumps each, that's ~600k
// avoided fetch_add ops ≈ 2-3 ms saved per run.
pub(crate) static MT_PROFILE_ENABLED: AtomicBool = AtomicBool::new(false);

#[inline(always)]
pub(crate) fn mt_profile_enabled() -> bool {
    cfg!(perry_diagnostics) && MT_PROFILE_ENABLED.load(Ordering::Relaxed)
}

/// Bump an instrumentation counter only when profiling is enabled.
/// This compiles to a relaxed load + conditional jump instead of an
/// atomic RMW on the hot path. See `MT_PROFILE_ENABLED` for the
/// rationale.
#[inline(always)]
pub(crate) fn bump(counter: &AtomicU64) {
    if mt_profile_enabled() {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Return true iff `value`'s NaN-box tag indicates it cannot possibly
/// be a Promise pointer or a thenable object — i.e. a number,
/// undefined, null, true, false, or a non-pointer-tagged f64. The
/// async-to-generator transform emits `Promise.resolve(x).then(...)`
/// per `await`; in the common case `x` is one of these primitives.
/// Skipping the `is_promise` + `assimilate_thenable` probes for them
/// removes ~600 ns of work from every await steady-state iteration.
#[inline(always)]
pub(crate) fn is_definitely_primitive(value: f64) -> bool {
    // Only references (heap objects and native ids — Proxy, Web Fetch,
    // streams) can be promises or thenable objects. Strings, bigints,
    // int32s, bool/null/undefined and raw f64 numbers are all primitives in
    // spec terms.
    !crate::value::is_reference_bits(value.to_bits())
}

// Instrumentation counters (set PERRY_MT_PROFILE=1 to print at exit).
pub static MT_RUN_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_DRAIN_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_EMPTY_DRAIN_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_THENABLE_PROBE_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_PROMISE_NEW_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_PROMISE_THEN_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_PROMISE_RESOLVED_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_INNER_PROMISE_UNWRAP_COUNT: AtomicU64 = AtomicU64::new(0);
pub static MT_TIME_NS_QUEUE: AtomicU64 = AtomicU64::new(0);
pub static MT_TIME_NS_CALLBACK: AtomicU64 = AtomicU64::new(0);
pub static MT_TIME_NS_RESOLVE: AtomicU64 = AtomicU64::new(0);
pub static MT_FAST_PATH_HIT: AtomicU64 = AtomicU64::new(0);
pub static MT_FAST_PATH_MISS: AtomicU64 = AtomicU64::new(0);
/// Counter: per-await `js_async_step_chain` invocations that reused
/// the in-flight `next` Promise (via INLINE_TRAP_NEXT) and so skipped
/// the Promise allocation that the equivalent `js_promise_then`
/// (or fresh `js_promise_new`) call would have done.
pub static MT_STEP_CHAIN_REUSE_HIT: AtomicU64 = AtomicU64::new(0);
pub static MT_STEP_CHAIN_REUSE_MISS: AtomicU64 = AtomicU64::new(0);
/// Counter: per-async-fn `js_async_step_done` invocations that reused
/// the in-flight `next` Promise (via INLINE_TRAP_NEXT) and so skipped
/// the `js_promise_resolved` allocation the equivalent
/// `Promise.resolve(value)` would have done.
pub static MT_STEP_DONE_REUSE_HIT: AtomicU64 = AtomicU64::new(0);
pub static MT_STEP_DONE_REUSE_MISS: AtomicU64 = AtomicU64::new(0);

type ForeignPromiseAdapterFn = extern "C" fn(f64) -> f64;

static FOREIGN_PROMISE_ADAPTER_FN: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

/// Register an adapter for Promise-like values owned by another runtime.
/// perry-jsruntime uses this to turn a V8 `JS_HANDLE_TAG` Promise into a
/// native pending `Promise` before native await / Promise combinators inspect
/// the value.
#[unsafe(no_mangle)]
pub extern "C" fn js_register_foreign_promise_adapter(f: ForeignPromiseAdapterFn) {
    FOREIGN_PROMISE_ADAPTER_FN.store(f as *mut (), Ordering::Release);
}

pub(crate) fn adapt_foreign_promise_value(value: f64) -> f64 {
    let bits = value.to_bits();
    if (bits & crate::value::TAG_MASK) != crate::value::JS_HANDLE_TAG {
        return value;
    }

    let f = FOREIGN_PROMISE_ADAPTER_FN.load(Ordering::Acquire);
    if f.is_null() {
        return value;
    }

    unsafe {
        // NOT-A-JS-BODY: a native Rust helper registered by another crate.
        let func: ForeignPromiseAdapterFn = std::mem::transmute(f);
        func(value)
    }
}

extern "C" fn mt_profile_atexit() {
    if std::env::var_os("PERRY_MT_PROFILE").is_none() {
        return;
    }
    eprintln!(
        "[mt-profile] empty_drains={}",
        MT_EMPTY_DRAIN_COUNT.load(Ordering::Relaxed)
    );
    eprintln!(
        "[mt-profile] runs={} resolved={} then={} new={} unwrap={} thenable_probe={} thenable_fast={}",
        MT_RUN_COUNT.load(Ordering::Relaxed),
        MT_PROMISE_RESOLVED_COUNT.load(Ordering::Relaxed),
        MT_PROMISE_THEN_COUNT.load(Ordering::Relaxed),
        MT_PROMISE_NEW_COUNT.load(Ordering::Relaxed),
        MT_INNER_PROMISE_UNWRAP_COUNT.load(Ordering::Relaxed),
        MT_THENABLE_PROBE_COUNT.load(Ordering::Relaxed),
        // #7910: a run where the `Get(resolution, "then")` fast negative never
        // fired measured nothing about it — this counter is what tells an A/B
        // its subject was live.
        then_probe::MT_THENABLE_FAST_NEGATIVE.load(Ordering::Relaxed),
    );
    eprintln!(
        "[mt-profile] drains={} timer_reg={{promise:{},callback:{},interval:{}}} timer_tick={{promise:{},callback:{},interval:{}}} timer_fired={{promise:{},callback:{},interval:{}}}",
        MT_DRAIN_COUNT.load(Ordering::Relaxed),
        crate::timer::PROFILE_PROMISE_TIMER_REGISTRATIONS.load(Ordering::Relaxed),
        crate::timer::PROFILE_CALLBACK_TIMER_REGISTRATIONS.load(Ordering::Relaxed),
        crate::timer::PROFILE_INTERVAL_TIMER_REGISTRATIONS.load(Ordering::Relaxed),
        crate::timer::PROFILE_PROMISE_TIMER_TICKS.load(Ordering::Relaxed),
        crate::timer::PROFILE_CALLBACK_TIMER_TICKS.load(Ordering::Relaxed),
        crate::timer::PROFILE_INTERVAL_TIMER_TICKS.load(Ordering::Relaxed),
        crate::timer::PROFILE_PROMISE_TIMERS_FIRED.load(Ordering::Relaxed),
        crate::timer::PROFILE_CALLBACK_TIMERS_FIRED.load(Ordering::Relaxed),
        crate::timer::PROFILE_INTERVAL_TIMERS_FIRED.load(Ordering::Relaxed),
    );
    eprintln!(
        "[mt-profile] event_notify={{sent:{},during_drain:{},drain_suppressed:{}}} event_wait={{total:{},fast:{},zero:{},condvar:{}}}",
        crate::event_pump::PROFILE_NOTIFY_COUNT.load(Ordering::Relaxed),
        crate::event_pump::PROFILE_NOTIFY_DURING_DRAIN_COUNT.load(Ordering::Relaxed),
        crate::event_pump::PROFILE_NOTIFY_DRAIN_SUPPRESSED_COUNT.load(Ordering::Relaxed),
        crate::event_pump::PROFILE_WAIT_COUNT.load(Ordering::Relaxed),
        crate::event_pump::PROFILE_WAIT_FAST_COUNT.load(Ordering::Relaxed),
        crate::event_pump::PROFILE_WAIT_ZERO_COUNT.load(Ordering::Relaxed),
        crate::event_pump::PROFILE_WAIT_CONDVAR_COUNT.load(Ordering::Relaxed),
    );
    let q = MT_TIME_NS_QUEUE.load(Ordering::Relaxed);
    let cb = MT_TIME_NS_CALLBACK.load(Ordering::Relaxed);
    let rs = MT_TIME_NS_RESOLVE.load(Ordering::Relaxed);
    eprintln!(
        "[mt-profile] time(ms): queue={:.1} callback={:.1} resolve={:.1}",
        q as f64 / 1e6,
        cb as f64 / 1e6,
        rs as f64 / 1e6,
    );
    eprintln!(
        "[mt-profile] fast_path: hit={} miss={}",
        MT_FAST_PATH_HIT.load(Ordering::Relaxed),
        MT_FAST_PATH_MISS.load(Ordering::Relaxed),
    );
    // #7910: bucketed reasons the `Get(resolution, "then")` fast negative was
    // or was not taken. A flat A/B with `fast=0` here says the change never
    // ran; a shifted bucket says which gate stopped it.
    eprintln!(
        "[mt-profile] then_probe: {}",
        then_probe::outcome_histogram()
    );
    eprintln!(
        "[mt-profile] closure: alloc={} cap_singleton_hit={} cap_singleton_miss={}",
        crate::closure::CLOSURE_ALLOC_COUNT.load(Ordering::Relaxed),
        crate::closure::CLOSURE_CAP_SINGLETON_HIT.load(Ordering::Relaxed),
        crate::closure::CLOSURE_CAP_SINGLETON_MISS.load(Ordering::Relaxed),
    );
    eprintln!(
        "[mt-profile] step_chain_reuse: hit={} miss={}",
        MT_STEP_CHAIN_REUSE_HIT.load(Ordering::Relaxed),
        MT_STEP_CHAIN_REUSE_MISS.load(Ordering::Relaxed),
    );
    eprintln!(
        "[mt-profile] step_done_reuse: hit={} miss={}",
        MT_STEP_DONE_REUSE_HIT.load(Ordering::Relaxed),
        MT_STEP_DONE_REUSE_MISS.load(Ordering::Relaxed),
    );
}

static MT_PROFILE_REG: std::sync::Once = std::sync::Once::new();
pub(crate) fn mt_profile_register() {
    MT_PROFILE_REG.call_once(|| {
        // Read PERRY_MT_PROFILE once and cache it. All `bump(&COUNTER)`
        // call sites read MT_PROFILE_ENABLED via a relaxed atomic load;
        // when unset (the common case) the counter increment is skipped
        // entirely. The atexit hook is only registered when profiling
        // is enabled — otherwise the printer would emit a zero report
        // at every process exit.
        let enabled = cfg!(perry_diagnostics) && std::env::var_os("PERRY_MT_PROFILE").is_some();
        MT_PROFILE_ENABLED.store(enabled, Ordering::Relaxed);
        if enabled {
            unsafe {
                unsafe extern "C" {
                    fn atexit(cb: extern "C" fn()) -> i32;
                }
                atexit(mt_profile_atexit);
            }
        }
    });
}

// ─── Iter-result scratch slot (async-step driver fast path) ───────
//
// `await x` rewrites to a generator state machine whose `next()`
// closure used to allocate `{value, done}` per call (one alloc per
// await, plus two PropertyGet linear scans by the async-step driver
// that immediately consumes both fields). On a 200k-await benchmark
// that's 200k object allocs purely as a 2-field carrier between
// generator and step driver.
//
// We replace the alloc with a thread-local pair: the state machine
// writes (value, done) via `js_iter_result_set` and returns `undefined`;
// the step driver reads them back via `js_iter_result_get_value` /
// `js_iter_result_get_done`. The slot is overwritten on every
// `next()` call — safe because the async-step driver synchronously
// consumes both fields immediately after the call returns, with no
// intervening generator activity.
//
// The transform only emits these helpers for `was_plain_async`
// generators (async functions rewritten via async→generator). User-
// visible generators (`function*`) still allocate real `{value, done}`
// objects so `for...of` and external consumers see the spec shape.
/// The iter-result transport is ONE thread-local record: every set/get pays a
/// single TLS address computation. `kind` says how `value`/`value_i32` read.
pub(crate) struct IterResultCell {
    value: std::cell::Cell<f64>,
    value_i32: std::cell::Cell<i32>,
    kind: std::cell::Cell<u8>,
    done: std::cell::Cell<bool>,
}

const ITER_KIND_VALUE: u8 = 0;
const ITER_KIND_RAW_F64: u8 = 1;
const ITER_KIND_RAW_I32: u8 = 2;
const ITER_KIND_RAW_I1: u8 = 3;

crate::perry_thread_local! {
    static ITER_RESULT: IterResultCell = const {
        IterResultCell {
            value: std::cell::Cell::new(0.0),
            value_i32: std::cell::Cell::new(0),
            kind: std::cell::Cell::new(ITER_KIND_VALUE),
            done: std::cell::Cell::new(false),
        }
    };
}

pub static MT_ITER_RESULT_SET_COUNT: AtomicU64 = AtomicU64::new(0);

/// Write the iter-result scratch slot. Returns `undefined` so callers
/// can `return js_iter_result_set(v, d)` from the generator's `next()`
/// state-machine without a separate trailing `return undefined`.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_set(value: f64, done: i32) -> f64 {
    bump(&MT_ITER_RESULT_SET_COUNT);
    ITER_RESULT.with(|c| {
        c.value.set(value);
        c.done.set(done != 0);
        c.kind.set(ITER_KIND_VALUE);
    });
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Write a raw numeric iter-result payload. The value half is not a JSValue
/// root and must not be scanned by GC while the side flag is set.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_set_f64(value: f64, done: i32) -> f64 {
    bump(&MT_ITER_RESULT_SET_COUNT);
    ITER_RESULT.with(|c| {
        c.value.set(value);
        c.done.set(done != 0);
        c.kind.set(ITER_KIND_RAW_F64);
    });
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Write a raw signed-Int32 iter-result payload. The value half is not a
/// JSValue root and must not be scanned by GC while the side flag is set.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_set_i32(value: i32, done: i32) -> f64 {
    bump(&MT_ITER_RESULT_SET_COUNT);
    ITER_RESULT.with(|c| {
        c.value_i32.set(value);
        c.done.set(done != 0);
        c.kind.set(ITER_KIND_RAW_I32);
    });
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Write a raw boolean iter-result payload. The value half is not a JSValue
/// root and must not be scanned by GC while the side flag is set.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_set_i1(value: i32, done: i32) -> f64 {
    bump(&MT_ITER_RESULT_SET_COUNT);
    ITER_RESULT.with(|c| {
        c.value_i32.set((value != 0) as i32);
        c.done.set(done != 0);
        c.kind.set(ITER_KIND_RAW_I1);
    });
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Read the value half of the iter-result scratch slot.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_get_value() -> f64 {
    ITER_RESULT.with(|c| match c.kind.get() {
        // Publish raw Int32 results in canonical f64 number form. Constructor
        // identity is independent of either numeric representation.
        ITER_KIND_RAW_I32 => c.value_i32.get() as f64,
        ITER_KIND_RAW_I1 => {
            f64::from_bits(crate::value::JSValue::bool(c.value_i32.get() != 0).bits())
        }
        _ => c.value.get(),
    })
}

/// Read the value half for numeric consumers. Raw-f64 writes return directly;
/// generic JSValue writes are coerced using ordinary JS number coercion.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_get_value_f64() -> f64 {
    let (kind, value, value_i32) =
        ITER_RESULT.with(|c| (c.kind.get(), c.value.get(), c.value_i32.get()));
    match kind {
        ITER_KIND_RAW_F64 => value,
        ITER_KIND_RAW_I32 => value_i32 as f64,
        _ => crate::builtins::js_number_coerce(js_iter_result_get_value()),
    }
}

/// Read the value half for signed-Int32 consumers. Raw-i32 writes return
/// directly; generic JSValue and other raw primitive writes use JS ToInt32.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_get_value_i32() -> i32 {
    let (kind, value, value_i32) =
        ITER_RESULT.with(|c| (c.kind.get(), c.value.get(), c.value_i32.get()));
    let number = match kind {
        ITER_KIND_RAW_I32 | ITER_KIND_RAW_I1 => return value_i32,
        ITER_KIND_RAW_F64 => value,
        _ => crate::builtins::js_number_coerce(js_iter_result_get_value()),
    };
    if !number.is_finite() {
        0
    } else {
        (number as i64) as i32
    }
}

/// Read the value half for boolean consumers. Raw-i1 writes return directly;
/// generic JSValue and other raw primitive writes use ordinary JS truthiness.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_get_value_i1() -> i32 {
    let (kind, value_i32) = ITER_RESULT.with(|c| (c.kind.get(), c.value_i32.get()));
    if kind == ITER_KIND_RAW_I1 {
        return (value_i32 != 0) as i32;
    }
    crate::value::js_is_truthy(js_iter_result_get_value())
}

/// Read the done half as a NaN-boxed bool (TAG_TRUE / TAG_FALSE) so it
/// can flow into any control-flow / property context without a
/// separate conversion.
#[unsafe(no_mangle)]
pub extern "C" fn js_iter_result_get_done() -> f64 {
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    let d = ITER_RESULT.with(|c| c.done.get());
    f64::from_bits(if d { TAG_TRUE } else { TAG_FALSE })
}

/// GC root scanner. The value half can hold pointer NaN-box values
/// (Promise pointers, object pointers from awaited values); register
/// this with the GC so they survive a collection that lands between
/// `js_iter_result_set` and the next `js_iter_result_get_value`.
pub fn scan_iter_result_root(mark: &mut dyn FnMut(f64)) {
    let mut visitor = crate::gc::RuntimeRootVisitor::for_copy(mark);
    scan_iter_result_root_mut(&mut visitor);
}

pub fn scan_iter_result_root_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    ITER_RESULT.with(|c| {
        if c.kind.get() == ITER_KIND_VALUE {
            visitor.visit_cell_f64_slot(&c.value);
        }
    });
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_SET: extern "C" fn(f64, i32) -> f64 = js_iter_result_set;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_SET_F64: extern "C" fn(f64, i32) -> f64 = js_iter_result_set_f64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_SET_I32: extern "C" fn(i32, i32) -> f64 = js_iter_result_set_i32;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_SET_I1: extern "C" fn(i32, i32) -> f64 = js_iter_result_set_i1;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_GET_VALUE: extern "C" fn() -> f64 = js_iter_result_get_value;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_GET_VALUE_F64: extern "C" fn() -> f64 = js_iter_result_get_value_f64;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_GET_VALUE_I32: extern "C" fn() -> i32 = js_iter_result_get_value_i32;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_GET_VALUE_I1: extern "C" fn() -> i32 = js_iter_result_get_value_i1;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_ITER_RESULT_GET_DONE: extern "C" fn() -> f64 = js_iter_result_get_done;

/// Promise state
#[repr(u8)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PromiseState {
    Pending = 0,
    Fulfilled = 1,
    Rejected = 2,
}

/// Closure pointer type for promise handlers (closures, not raw function pointers)
pub type ClosurePtr = *const crate::closure::ClosureHeader;

/// Claim an internal promise's producer completion if it is still available.
/// A previous producer can still own the slot across a writer lock change.
///
/// # Safety
/// Both pointers must be live. The closure must accept the settlement value
/// and a fulfillment flag and be safe to run during settlement.
pub unsafe fn try_attach_step_completion(promise: *mut Promise, completion: ClosurePtr) -> bool {
    if (*promise).state != PromiseState::Pending || (*promise).reason.to_bits() != 0 {
        return false;
    }
    step_completion::attach_step_completion(promise, completion);
    true
}

/// The runtime marked this promise handled on the user's behalf (Node's
/// `markPromiseAsHandled`, `js_promise_mark_internally_handled`): its rejection
/// is never reported as unhandled.
pub(crate) const MARK_HANDLED: u8 = 1;
/// An instance of a class that extends `Promise` holds this promise.
pub(crate) const MARK_OF_INSTANCE: u8 = 2;

/// A Promise represents an eventual completion (or failure) of an async operation
#[repr(C)]
pub struct Promise {
    /// Current state of the promise
    pub(crate) state: PromiseState,
    /// #9552 — non-zero while this promise holds the cross-thread pin taken by
    /// `js_promise_new_cross_thread`. Lives in the padding after `state`, so no
    /// other field moves. Cleared, and the pin released, by the settlement
    /// paths (`js_promise_resolve` / `js_promise_reject`) and by
    /// `remove_token_from_registry` for a token dropped without settling.
    pub(crate) native_pinned: u8,
    /// [`MARK_HANDLED`] and [`MARK_OF_INSTANCE`]. They are bits on the promise
    /// itself, so they move with the promise when a collection relocates it.
    pub(crate) marks: u8,
    /// What the manifest declares of a native `promise<T>` result while it is
    /// pending, or 0: that its rejection is an `Error` (every build), and in
    /// verify-facts builds the payload kind (VFPROM1). Its settlement
    /// checks the value (`wpfacts_check::native_promise_settles`); every other
    /// promise pays one load of this byte, on `state`'s cache line. Byte 3,
    /// below the ShapeId word.
    pub(crate) vf_payload: u8,
    /// RULE 3 (single-path object model): the four bytes between
    /// `vf_payload` and `value` are struct padding, and payload `+4` — the
    /// word the emitted read path loads as a ShapeId — falls inside them.
    /// Neither `gc_malloc` nor the arena zeroes reused memory and Rust does
    /// not guarantee writing implicit padding, so a Promise born at a dead
    /// shaped object's address inherited that object's LIVE ShapeId there.
    /// Naming the padding makes `ptr::write(p, Promise::new())` zero it.
    pub(crate) _shape_word_pad: [u8; 4],
    /// The resolved value (if fulfilled). During rejection settlement this
    /// carries the producer completion until it is called and cleared.
    pub(crate) value: f64,
    /// The rejection reason (if rejected). While pending, this unused word
    /// may hold the single internal step completion as a traced JSValue.
    /// Fulfillment calls and clears it after scheduling public reactions.
    pub(crate) reason: f64,
    /// Closure to run when fulfilled (null if none)
    pub(crate) on_fulfilled: ClosurePtr,
    /// Closure to run when rejected (null if none)
    pub(crate) on_rejected: ClosurePtr,
    /// Next promise in the chain (for .then())
    pub(crate) next: *mut Promise,
    /// Stable async_hooks asyncId for this Promise. IDs are reserved even
    /// before hooks are enabled so a later reaction can still point at its
    /// pre-created parent.
    pub(crate) async_id: u64,
    /// async_hooks triggerAsyncId captured at Promise creation.
    pub(crate) trigger_async_id: u64,
    /// #6759 phase 1 (header unification): per-object metadata record, or
    /// null. All preceding fields keep their established offsets.
    ///
    /// Every Promise is written through [`Promise::new`], so initialising it
    /// there covers all allocation paths — which matters because neither
    /// `gc_malloc` nor the arena zeroes reused memory.
    ///
    /// Traced and rewritten by the `GcRewriteDescriptorKind::Promise` arm,
    /// which `trace_heap_rewrite_slots` drives, so the edge is marked as well
    /// as rewritten (#6812).
    pub(crate) meta: *mut crate::object::ObjectMeta,
    /// Traced edge to this Promise’s nonmoving context snapshot holder.
    pub(crate) callback_context: *mut crate::async_context::AsyncSnapshotHolder,
}

impl Promise {
    /// A context was captured for this promise's reactions: the one in
    /// `callback_context`, or the empty one while that is null, which needs no
    /// holder. The flag is the first byte of `_shape_word_pad`; 0 and 1 are no
    /// ShapeId.
    #[inline]
    pub(crate) fn context_captured(&self) -> bool {
        self._shape_word_pad[0] != 0
    }

    #[inline]
    pub(crate) fn set_context_captured(&mut self, captured: bool) {
        self._shape_word_pad[0] = u8::from(captured);
    }

    pub(crate) fn new() -> Self {
        Promise {
            state: PromiseState::Pending,
            native_pinned: 0,
            marks: 0,
            vf_payload: 0,
            _shape_word_pad: [0; 4],
            value: 0.0,
            reason: 0.0,
            on_fulfilled: ptr::null(),
            on_rejected: ptr::null(),
            next: ptr::null_mut(),
            async_id: 0,
            trigger_async_id: 0,
            meta: ptr::null_mut(),
            callback_context: ptr::null_mut(),
        }
    }
}

/// One entry in the microtask queue. Two shapes:
///
/// `Promise(p, value, is_fulfilled)` — the legacy shape: we'll dispatch
/// to `(*p).on_fulfilled` or `on_rejected` depending on the bool, then
/// resolve `(*p).next` with the callback's return value.
///
/// `Inline(cb, value, next, is_fulfilled)` — the fast-path shape used
/// by `js_promise_resolved_then` when the awaited value is a primitive.
/// We've skipped allocating a source promise; the callback is carried
/// inline. Dispatch is identical from here: invoke `cb(value)` (or
/// `cb_rej(value)` — only one is non-null per entry), propagate the
/// result to `next`. Saves one Promise allocation per `await` of a
/// primitive value, which is the steady-state pattern for the async-to-
/// generator transform.
pub(crate) enum Task {
    /// Opaque host context: managed captures are rooted by Blink, never decoded as Perry words.
    #[cfg(feature = "native-host-jobs")]
    Host(std::rc::Rc<host_jobs::HostJob>),
    Promise(*mut Promise, f64, bool, AsyncContextSnapshot),
    PromiseAll(
        combinators::PromiseAllState,
        f64,
        bool,
        AsyncContextSnapshot,
    ),
    Inline(ClosurePtr, f64, *mut Promise, bool, AsyncContextSnapshot),
    /// `queueMicrotask(callback)` jobs share the same FIFO queue as Promise
    /// reactions. `process.nextTick` stays in the separate higher-priority
    /// queue owned by `builtins::globals`.
    Microtask {
        callback: ClosurePtr,
        context: AsyncContextSnapshot,
        /// Owns the job's async state (a state token, a bare serial, or 0).
        async_id: u64,
        trigger_async_id: u64,
        /// The job's `executionAsyncResource()`, or undefined to read it from
        /// the state.
        resource: f64,
    },
    /// Direct dispatch to a 2-arg async-step closure. Equivalent to
    /// `Inline(then_v_arrow, value, next, true)` where `then_v_arrow`
    /// is a wrapper that calls `step(value, is_error)` — but skips the
    /// then_v_arrow alloc + dispatch by carrying `step_closure` and
    /// the `is_error` flag directly. Saves one closure allocation
    /// per await on the steady-state primitive-await path. The final field is
    /// an owning reference to malloc-side activation metadata, not a GC root;
    /// dispatch must release it exactly once (including `longjmp` recovery).
    AsyncStep(
        ClosurePtr,
        f64,
        *mut Promise,
        bool,
        AsyncContextSnapshot,
        *mut crate::r#box::AsyncBoxActivation,
        u64,
        u64,
    ),
    /// NewPromiseResolveThenableJob(outer, inner, %Promise.prototype.then%)
    /// for a native `inner`, or a subclass instance, whose `then` is the
    /// intrinsic (27.2.2.2): the job names both promises.
    /// `inner` is the boxed promise; the ids are the job's async resource.
    Adopt {
        inner: f64,
        outer: *mut Promise,
        context: AsyncContextSnapshot,
        async_id: u64,
        trigger_async_id: u64,
    },
}

// Global task queue for pending promise callbacks. Must be FIFO per
// ECMAScript microtask semantics: `Promise.resolve(1).then(...)` and
// `Promise.resolve(2).then(...)` registered in source order must run
// their continuations in source order (1 first, then 2). Using a
// `Vec` with `.pop()` produces LIFO ordering, breaking every test
// that prints inside multiple parallel promise chains.
crate::perry_thread_local! {
pub(crate) static TASK_QUEUE: RefCell<std::collections::VecDeque<Task>>
        = const { RefCell::new(std::collections::VecDeque::new()) };

    pub(crate) static MICROTASK_PREV_CONTEXTS: RefCell<Vec<AsyncContextSnapshot>>
        = const { RefCell::new(Vec::new()) };

    /// Packed `(trap_next, current_step)` for the currently-dispatching
    /// inline-style microtask. Single TLS cell so the hot-path readers
    /// (`js_async_step_chain` / `js_async_step_done`) and writers
    /// (runner's `Task::Inline` / `Task::AsyncStep` arms) issue ONE
    /// `.with()` call instead of two. Each `.with()` on x86_64/aarch64
    /// macOS is ~10 ns through `__tls_get_addr` / mrs reads.
    ///
    /// **Throw-trap routing.** If the callback throws and unwinds
    /// through the runner's outer `setjmp`, the trap reads `trap_next`
    /// to know which `next` Promise to reject with the exception.
    ///
    /// **Async-step Promise reuse.** When the callback is an
    /// async-step body and it calls `js_async_step_chain`, the chain
    /// helper reuses `trap_next` instead of allocating a fresh Promise
    /// per await — gated by `current_step` matching the step closure
    /// passed in (proves the call came from the SAME async function
    /// activation, not a NESTED one whose own `next` shouldn't be
    /// collapsed onto its parent's).
    pub(crate) static INLINE_TRAP: std::cell::Cell<InlineTrap>
        = const { std::cell::Cell::new(InlineTrap { trap_next: std::ptr::null_mut(), current_step: 0, box_activation: std::ptr::null_mut() }) };

    /// Explicitly-owned running activation references. This is a stack rather
    /// than a single slot because microtask drains are re-entrant. The normal
    /// tail pops one entry; a `longjmp` trap drains only entries pushed since
    /// that runner's entry depth, compensating for destructors/tails skipped by
    /// the non-local jump without touching an enclosing activation.
    pub(crate) static ASYNC_BOX_EXECUTION_REFS: std::cell::RefCell<Vec<*mut crate::r#box::AsyncBoxActivation>> =
        const { std::cell::RefCell::new(Vec::new()) };

}

/// SNAPK2b census: the promise jobs queued and not yet run (None while the
/// queue is being changed). Its only reader is the linux-x86_64 census runner.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn snap_pending_jobs() -> Option<usize> {
    TASK_QUEUE.with(|q| q.try_borrow().ok().map(|q| q.len()))
}

/// SNAPK3c census: one queued job as the census names it, read from the job
/// itself: its kind, its callback's code address (`JsFunctionInfo::code`; 0
/// for a reaction with no callback, which only settles its `next`) and the
/// init that queued it (`AsyncContextSnapshot::snap_init`, set at enqueue).
/// Non-test readers exist only in the linux-x86_64 census runner; the others
/// are the `cfg(all(test, perry_gc_instruments))` unit tests elsewhere.
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapPendingJob {
    pub kind: &'static str,
    pub code: usize,
    pub owner: u32,
}

/// SNAPK3c census: the queued jobs in queue order (None while the queue is
/// being changed).
/// Non-test readers exist only in the linux-x86_64 census runner; the others
/// are the `cfg(all(test, perry_gc_instruments))` unit tests elsewhere.
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
pub(crate) fn snap_pending_job_list() -> Option<Vec<SnapPendingJob>> {
    TASK_QUEUE.with(|q| {
        q.try_borrow()
            .ok()
            .map(|q| q.iter().map(snap_pending_job).collect())
    })
}

/// SNAPK3c/K4 census: a callback's code address (`JsFunctionInfo::code`), 0
/// for no callback.
/// Non-test readers exist only in the linux-x86_64 census runner; the others
/// are the `cfg(all(test, perry_gc_instruments))` unit tests elsewhere.
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
pub(crate) fn snap_closure_code(callback: ClosurePtr) -> usize {
    // A queued callback can be a Proxy, which has no code.
    crate::closure::closure_info(callback).map_or(0, |info| info.code as usize)
}

/// SNAPK4 census: the scheduled resolutions in queue order, one
/// `(owner, code)` per entry: the init that queued it and 0 (a resolution runs
/// no callback; it settles its promise). None while the queue is borrowed.
/// Non-test readers exist only in the linux-x86_64 census runner; the others
/// are the `cfg(all(test, perry_gc_instruments))` unit tests elsewhere.
#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
pub(crate) fn snap_scheduled_resolves() -> Option<Vec<(u32, usize)>> {
    combinators::SCHEDULED_RESOLVES.with(|q| {
        q.try_borrow()
            .ok()
            .map(|q| q.iter().map(|r| (r.2, 0)).collect())
    })
}

#[cfg(all(
    perry_gc_instruments,
    any(test, all(target_os = "linux", target_arch = "x86_64"))
))]
fn snap_pending_job(task: &Task) -> SnapPendingJob {
    let code = snap_closure_code;
    let (kind, callback, owner) = match task {
        #[cfg(feature = "native-host-jobs")]
        Task::Host(_) => ("host", ptr::null(), 0),
        Task::Promise(promise, _, is_fulfilled, context) => {
            let callback = if promise.is_null() {
                ptr::null()
            } else if *is_fulfilled {
                unsafe { (**promise).on_fulfilled }
            } else {
                unsafe { (**promise).on_rejected }
            };
            ("promise", callback, context.snap_init)
        }
        Task::PromiseAll(_, _, _, context) => ("all", ptr::null(), context.snap_init),
        Task::Inline(callback, _, _, _, context) => ("inline", *callback, context.snap_init),
        Task::AsyncStep(callback, _, _, _, context, ..) => ("step", *callback, context.snap_init),
        Task::Microtask {
            callback, context, ..
        } => ("microtask", *callback, context.snap_init),
        Task::Adopt { context, .. } => ("adopt", ptr::null(), context.snap_init),
    };
    SnapPendingJob {
        kind,
        code: code(callback),
        owner,
    }
}

pub(crate) fn enqueue_queue_microtask(callback: i64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback_handle =
        scope.root_raw_const_ptr(callback as *const crate::closure::ClosureHeader);
    let mut context = capture_context();
    let context_roots = crate::async_context::root_snapshot(&scope, &context);
    let resource = f64::from_bits(crate::value::TAG_HOLE);
    let (ids, callback) = callback_handle.across_const::<crate::closure::ClosureHeader, _>(|| {
        crate::async_hook_slots::init_scheduled_resource("Microtask", resource, None)
    });
    // The queue entry owns the job's state; keep it reachable until queued.
    let _state = crate::async_hook_slots::resource_state::get(ids.async_id)
        .map(|state| scope.root_raw_mut_ptr(state));
    crate::async_context::refresh_snapshot_from_roots(&mut context, &context_roots);
    TASK_QUEUE.with(|q| {
        q.borrow_mut().enqueue_promise_job(Task::Microtask {
            callback: callback as ClosurePtr,
            context,
            async_id: ids.async_id,
            trigger_async_id: ids.trigger_async_id,
            resource,
        });
    });
    crate::event_pump::js_notify_promise_progress();
}

pub(crate) fn set_promise_callback_context(promise: *mut Promise) {
    if promise.is_null() {
        return;
    }
    let snapshot = capture_context();
    set_promise_context_snapshot(promise, snapshot);
}

pub(crate) fn set_promise_context_snapshot(promise: *mut Promise, snapshot: AsyncContextSnapshot) {
    if promise.is_null() {
        return;
    }
    let _no_move = crate::gc::GcSuppressScope::new();
    clear_promise_context(promise);
    unsafe {
        (*promise).set_context_captured(true);
        if !snapshot.is_empty() {
            crate::gc::satb_pre_store_ptr(std::ptr::addr_of!((*promise).callback_context));
            (*promise).callback_context = crate::async_context::alloc_snapshot_holder(snapshot);
            crate::gc::runtime_write_barrier_resolved_slot(
                promise as usize,
                std::ptr::addr_of_mut!((*promise).callback_context) as usize,
                (*promise).callback_context as u64,
            );
        }
    }
}

pub(crate) fn context_for_promise(promise: *mut Promise) -> AsyncContextSnapshot {
    if promise.is_null() {
        return capture_context();
    }
    unsafe {
        if !(*promise).callback_context.is_null() {
            (*(*promise).callback_context).snapshot.clone()
        } else if (*promise).context_captured() {
            AsyncContextSnapshot::default()
        } else {
            capture_context()
        }
    }
}

pub(crate) fn clear_promise_context(promise: *mut Promise) {
    if promise.is_null() {
        return;
    }
    unsafe {
        // SATB: the snapshot holder leaves the promise; log it first.
        crate::gc::satb_pre_store_ptr(std::ptr::addr_of!((*promise).callback_context));
        (*promise).callback_context = ptr::null_mut();
        (*promise).set_context_captured(false);
    }
}

/// Does the finalize hook of this dead promise have anything to do? Without an
/// async resource state and a callback context it has not.
#[inline]
pub(crate) unsafe fn owes_finalize(promise: *const Promise) -> bool {
    !(*promise).callback_context.is_null()
        || ((*promise).async_id != 0
            && crate::async_hook_slots::resource_state::is_state((*promise).async_id))
}

/// Detach the owned callback context when a swept Promise is finalized.
/// Reaction and combinator children die through ordinary owner reachability.
pub(crate) fn clear_promise_context_for_gc(promise: *mut Promise) {
    clear_promise_context(promise);
}

pub(crate) fn enter_microtask_context(snapshot: AsyncContextSnapshot) {
    #[cfg(perry_gc_instruments)]
    crate::snap_census::job_enter(snapshot.snap_init);
    let previous = crate::async_context::enter_owned_context(snapshot);
    MICROTASK_PREV_CONTEXTS.with(|stack| stack.borrow_mut().push(previous));
}

pub(crate) fn restore_microtask_context() {
    MICROTASK_PREV_CONTEXTS.with(|stack| {
        if let Some(previous) = stack.borrow_mut().pop() {
            restore_context(previous);
            crate::snap_census::job_exit();
        }
    });
}

pub(crate) fn restore_all_microtask_contexts() {
    MICROTASK_PREV_CONTEXTS.with(|stack| {
        let mut stack = stack.borrow_mut();
        while let Some(previous) = stack.pop() {
            restore_context(previous);
            crate::snap_census::job_exit();
        }
    });
}

/// Packed thread-local state for the inline-microtask trap. See
/// `INLINE_TRAP` for the lifecycle and gating discussion.
#[derive(Copy, Clone)]
pub(crate) struct InlineTrap {
    pub trap_next: *mut Promise,
    pub current_step: usize,
    /// Stable malloc-side reachability token for the currently executing
    /// plain-async activation. Unlike `current_step`, this address is not in
    /// the moving GC heap.
    pub box_activation: *mut crate::r#box::AsyncBoxActivation,
}

impl InlineTrap {
    #[inline(always)]
    pub(crate) const fn empty() -> Self {
        InlineTrap {
            trap_next: std::ptr::null_mut(),
            current_step: 0,
            box_activation: std::ptr::null_mut(),
        }
    }
}

#[inline]
pub(crate) fn current_async_box_activation() -> *mut crate::r#box::AsyncBoxActivation {
    INLINE_TRAP.with(|trap| trap.get().box_activation)
}

#[inline]
pub(crate) fn push_async_box_execution_ref(activation: *mut crate::r#box::AsyncBoxActivation) {
    ASYNC_BOX_EXECUTION_REFS.with(|refs| refs.borrow_mut().push(activation));
}

#[inline]
pub(crate) fn pop_async_box_execution_ref(expected: *mut crate::r#box::AsyncBoxActivation) {
    ASYNC_BOX_EXECUTION_REFS.with(|refs| {
        let actual = refs.borrow_mut().pop().unwrap_or(std::ptr::null_mut());
        debug_assert_eq!(actual, expected);
    });
}

pub(crate) fn async_box_execution_ref_depth() -> usize {
    ASYNC_BOX_EXECUTION_REFS.with(|refs| refs.borrow().len())
}

pub(crate) fn unwind_async_box_execution_refs(depth: usize) {
    ASYNC_BOX_EXECUTION_REFS.with(|refs| {
        let mut refs = refs.borrow_mut();
        debug_assert!(depth <= refs.len());
        for activation in refs.drain(depth..) {
            crate::r#box::release_async_box_activation(activation);
        }
    });
}

/// Returns 1 iff the current thread's microtask queue has at least one
/// pending entry, 0 otherwise. Used by the codegen-emitted event-loop
/// active-handle check (#591) so the loop doesn't exit while a chained
/// `.then(...)` callback is waiting in the queue. Without this, an
/// `await` driven by perry-stdlib's `js_stdlib_process_pending`
/// resolution path could push a continuation to TASK_QUEUE in the
/// SAME body iteration that flips the active-handle counter to zero;
/// the next header check would then exit before the next body's
/// microtask drain runs.
#[unsafe(no_mangle)]
pub extern "C" fn js_microtasks_pending() -> i32 {
    #[cfg(feature = "native-host-jobs")]
    if host_jobs::active() {
        return TASK_QUEUE.with(|q| i32::from(!q.borrow().is_empty()));
    }
    if crate::thread_hook_slots::diagnostics_channel_has_pending_publishes() {
        return 1;
    }
    if crate::thread_hook_slots::js_thread_has_pending() != 0 {
        return 1;
    }
    // A held checkpoint still owes its rejection reports.
    if crate::builtins::queued_microtasks_pending() || microtasks::checkpoint_held() {
        return 1;
    }
    // Undelivered FinalizationRegistry cleanup jobs from an automatic GC
    // cycle: keep the loop alive one more turn so the pump's
    // `drain_pending_finalization_jobs` converts them into tick callbacks.
    if crate::weakref::pending_finalization_jobs_count() > 0 {
        return 1;
    }
    TASK_QUEUE.with(|q| if q.borrow().is_empty() { 0 } else { 1 })
}

/// #9552 — what a raw promise address handed back by native code names.
#[derive(Debug, PartialEq, Eq)]
pub enum NativePromiseAddr {
    /// A null hand-off (a caller that never minted a promise).
    Null,
    /// A live promise.
    Live(*mut Promise),
    /// Not a tracked heap object at all (freed and unmapped, or never one).
    NotAHeapObject,
    /// A heap object of another type: the promise was freed and its slot
    /// reused. The payload is the occupant's `obj_type`.
    WrongType(u8),
}

/// Classify `addr` without dereferencing anything the heap does not vouch
/// for. Pure, so the abort policy in [`native_promise_from_raw`] is testable.
pub fn classify_native_promise_addr(addr: usize) -> NativePromiseAddr {
    if addr == 0 {
        return NativePromiseAddr::Null;
    }
    match unsafe { crate::value::addr_class::try_read_gc_header(addr) } {
        None => NativePromiseAddr::NotAHeapObject,
        Some(header) if header.obj_type == crate::gc::GC_TYPE_PROMISE => {
            NativePromiseAddr::Live(addr as *mut Promise)
        }
        Some(header) => NativePromiseAddr::WrongType(header.obj_type),
    }
}

/// The trust boundary for a promise address that left the runtime as a bare
/// `usize` (a worker future, a pending-result queue, a native async token) and
/// is now coming back to be settled (#9552).
///
/// A stale address here is a use-after-free in the making: `js_promise_resolve`
/// would write a state byte and a value into whatever the allocator has since
/// put in the slot, and the corruption surfaces cycles later in an unrelated
/// object (the #9552 report was a RegExp header read as a promise's `next`).
/// Aborting at the boundary names the site and the occupant instead. This runs
/// once per native completion — never per `await` — so it is not on any hot
/// path.
pub fn native_promise_from_raw(addr: usize, site: &str) -> *mut Promise {
    match classify_native_promise_addr(addr) {
        NativePromiseAddr::Null => ptr::null_mut(),
        NativePromiseAddr::Live(promise) => promise,
        NativePromiseAddr::NotAHeapObject => {
            eprintln!(
                "[perry] FATAL (#9552): {site} handed back promise address {addr:#x}, which is \
                 not a tracked heap object — the promise was freed while native code still \
                 held its address. It was not rooted across its in-flight window."
            );
            std::process::abort()
        }
        NativePromiseAddr::WrongType(obj_type) => {
            eprintln!(
                "[perry] FATAL (#9552): {site} handed back promise address {addr:#x}, but the \
                 object there now has obj_type={obj_type} — the promise was freed while native \
                 code still held its address and the slot was reused."
            );
            std::process::abort()
        }
    }
}
