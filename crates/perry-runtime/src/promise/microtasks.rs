//! The microtask runner — `js_promise_run_microtasks` — and the
//! result-propagation helper it uses. See `super` for the task queue
//! and Promise state types.

use super::*;

#[derive(Clone, Copy)]
struct MicrotaskRunDepths {
    pump: u32,
    jobs: u32,
}

crate::perry_thread_local! {
    /// Promise currently being dispatched by the microtask runner after its
    /// task has been popped from TASK_QUEUE. While user callbacks run this is
    /// the mutable root that lets copied-minor rewrite the promise pointer
    /// before the runner reads `.next` for settlement or exception routing.
    pub(super) static CURRENT_MICROTASK_PROMISE: std::cell::Cell<*mut Promise>
        = const { std::cell::Cell::new(std::ptr::null_mut()) };

    /// Active callback/value/next tuple for a popped microtask. Task queue
    /// entries stop being roots as soon as they are popped, but callback
    /// dispatch can run arbitrary JS and GC before the runner settles `next`.
    pub(super) static CURRENT_MICROTASK_CALLBACK: std::cell::Cell<ClosurePtr>
        = const { std::cell::Cell::new(std::ptr::null()) };
    pub(super) static CURRENT_MICROTASK_VALUE: std::cell::Cell<f64>
        = const { std::cell::Cell::new(0.0) };
    pub(super) static CURRENT_MICROTASK_NEXT: std::cell::Cell<*mut Promise>
        = const { std::cell::Cell::new(std::ptr::null_mut()) };

    /// Nesting depths for `js_promise_run_microtasks` on this thread.
    ///
    /// Await lowering can re-enter the microtask runner from inside a
    /// microtask or timer callback. Re-entrant drains may run promise jobs,
    /// but they must not recursively enter the timer queues: timers are
    /// macrotasks, and running them from a nested microtask checkpoint can
    /// build an unbounded stack of exception traps.
    /// `pump` covers the whole checkpoint. `jobs` covers only the part that is
    /// about to drain (or is actively draining) promise/queueMicrotask jobs;
    /// it deliberately ends before rejection processing and timer phases, as
    /// work queued there needs to wake an immediately-following event-loop
    /// wait. Keep both counters in this already-audited TLS holder.
    static MICROTASK_RUN_DEPTH: std::cell::Cell<MicrotaskRunDepths> = const {
        std::cell::Cell::new(MicrotaskRunDepths { pump: 0, jobs: 0 })
    };

    /// One-shot: the entry module is ESM and its evaluation checkpoint has
    /// not happened yet. Consumed by the first `run_microtasks` drain, which
    /// then finishes promise/queueMicrotask jobs before the nextTick queue
    /// (Node runs ESM evaluation as a job inside a microtask checkpoint, so
    /// ticks queued at top level wait for the checkpoint to finish; #788).
    static ESM_EVAL_CHECKPOINT_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// Saved `ASYNC_BOX_EXECUTION_REFS` depths for nested microtask runners.
    /// This state must not live in a Rust stack local: `longjmp` re-enters the
    /// runner at `setjmp`, and optimized Linux builds may have reused that
    /// local's stack slot while the protected callback was running (#8937).
    /// Keeping the boundary out of the jumped-over frame also preserves the
    /// distinct owner boundary of each re-entrant runner.
    static ASYNC_BOX_EXECUTION_REF_BASES: std::cell::RefCell<Vec<u32>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// Whether this thread is already executing a microtask pump, including its
/// rejection and timer phases. Used by the event-path profiler.
#[inline(always)]
pub(crate) fn microtask_drain_active() -> bool {
    MICROTASK_RUN_DEPTH.with(|depth| depth.get().pump != 0)
}

/// Whether a same-thread promise job enqueue will be consumed by the active
/// drain before it can return to the event loop.
///
/// Producers on other threads observe their own depth (zero) and still take
/// the normal cross-thread wake path. The timer/rejection tail also observes
/// zero so work queued there wakes the next event-loop wait.
#[inline(always)]
pub(crate) fn microtask_job_drain_active() -> bool {
    MICROTASK_RUN_DEPTH.with(|depth| depth.get().jobs != 0)
}

/// Called once from the compiled entry (before top-level statements) when the
/// entry module uses import/export syntax — i.e. Node would load it as ESM.
#[no_mangle]
pub extern "C" fn js_mark_entry_module_esm() {
    ESM_EVAL_CHECKPOINT_PENDING.with(|c| c.set(true));
}

fn consume_esm_eval_checkpoint() -> bool {
    ESM_EVAL_CHECKPOINT_PENDING.with(|c| c.replace(false))
}

/// The ids a promise reaction job runs under. Node tracks a promise only
/// while a promise hook observes it, so an unobserved reaction enters no
/// promise scope and runs in the enclosing execution context (its before and
/// after both see id 0).
#[inline]
fn reaction_ids(async_id: u64, trigger_async_id: u64) -> (u64, u64) {
    if crate::async_hook_slots::promise_hooks_active() {
        (async_id, trigger_async_id)
    } else {
        (0, 0)
    }
}

#[no_mangle]
pub extern "C" fn js_promise_run_microtasks() -> i32 {
    run_microtasks(MicrotaskDrainMode::AllowTimers)
}

/// The compiled entry's event-loop pump (#6077). Identical to
/// `js_promise_run_microtasks`, plus the unhandled-rejection checkpoint —
/// Node's `processPromiseRejections` — which runs after the microtask/nextTick
/// drain and BEFORE the timer queues get a turn.
///
/// Only `codegen::entry`'s event loop emits this call, and that is deliberate:
/// it is the one pump whose caller has a fully unwound JS stack, so "this
/// rejection still has no handler" really means "no handler was attached this
/// turn". The runtime's other AllowTimers pumps — the busy-wait loops behind
/// `for await` over a stream, `fs.cp`, `perry_poll` — drain microtasks with a
/// suspended JS frame on the stack, where a `.catch` two lines further down the
/// same synchronous stretch has simply not run yet.
#[no_mangle]
pub extern "C" fn js_promise_run_microtasks_event_loop() -> i32 {
    // `nodeTiming.loopStart` stops being the "not started" sentinel at the
    // first event-loop turn. The callback-timer tick used to stamp it, which
    // this pump reached through its timer phase; turnloop P3 moved that phase
    // into the generated loop, so the pump stamps it directly rather than
    // depending on which phase happens to run first.
    crate::perf_hook_slots::note_event_loop_start();
    run_microtasks(MicrotaskDrainMode::EventLoop)
}

/// The entry's checkpoint after beforeExit. Finish ticks, promise jobs, and
/// rejection reporting before deciding whether the listener created another
/// event-loop turn. Leave timers and foreign completions for that turn.
#[no_mangle]
pub extern "C" fn js_promise_run_before_exit_checkpoint() -> i32 {
    let mut ran = 0;
    loop {
        ran += run_microtasks(MicrotaskDrainMode::BeforeExit);
        // A rejection listener can queue more jobs after the ordinary job
        // drain. Finish those here too; microtasks alone must not re-emit
        // beforeExit as if a new timer/I/O turn had occurred.
        if !super::job_queue::eligible_task_pending()
            && !crate::builtins::queued_microtasks_pending()
        {
            return ran;
        }
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_RUN_BEFORE_EXIT_CHECKPOINT: extern "C" fn() -> i32 =
    js_promise_run_before_exit_checkpoint;

// The entry event loop is generated code, so nothing in the Rust runtime
// references this symbol — anchor it like the other codegen-only hooks so the
// auto-optimize internalize+dead-strip pass can't drop it (#4876).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_RUN_MICROTASKS_EVENT_LOOP: extern "C" fn() -> i32 =
    js_promise_run_microtasks_event_loop;

/// Drain entry for the codegen `await` busy-wait loop: like
/// `js_promise_run_microtasks`, but drains microtasks/nextTicks even when
/// reentrant. Timers are driven separately by `js_await_loop_tick_timers`,
/// which the codegen await loop calls right after this — see
/// `MicrotaskDrainMode::AwaitLoop`.
#[no_mangle]
pub extern "C" fn js_promise_run_microtasks_await_loop() -> i32 {
    run_microtasks(MicrotaskDrainMode::AwaitLoop)
}

/// Complete one native callback before the next callback is delivered.
pub fn js_promise_run_microtasks_checkpoint() -> i32 {
    run_microtasks(MicrotaskDrainMode::MicrotasksOnly)
}

/// The checkpoint after one I/O callback of the generated loop's poll phase
/// (node's `processTicksAndRejections` after a `MakeCallback`): the ticks,
/// the microtasks and the rejection report, when one of them is queued, and
/// nothing otherwise (`empty::poll_checkpoint_has_work`). See
/// `MicrotaskDrainMode::PollCallback`.
pub(crate) fn run_poll_callback_checkpoint() {
    if empty::poll_checkpoint_has_work() {
        run_microtasks(MicrotaskDrainMode::PollCallback);
    }
}

/// Guest errors must leave the runner reusable before the C frame catches them.
/// The ordinary pump has throw-capable cleanup phases outside its job trap.
/// Save only native counters here; the existing landing pad restores JS scopes.
#[inline(never)]
pub(crate) fn guest_task_checkpoint() -> i32 {
    debug_assert!(crate::async_context::job_domain::current().is_some());
    let depths = MICROTASK_RUN_DEPTH.with(std::cell::Cell::get);
    let bases = ASYNC_BOX_EXECUTION_REF_BASES.with(|bases| bases.borrow().len());
    let refs = async_box_execution_ref_depth();
    match crate::exception::catch_thrown(|| run_microtasks(MicrotaskDrainMode::MicrotasksOnly)) {
        Ok(count) => count,
        Err(error) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let error = error.root(&scope);
            unwind_async_box_execution_refs(refs);
            ASYNC_BOX_EXECUTION_REF_BASES.with(|stack| stack.borrow_mut().truncate(bases));
            MICROTASK_RUN_DEPTH.with(|depth| depth.set(depths));
            crate::exception::rethrow_caught(error.caught());
        }
    }
}

/// Drain pending promise/queueMicrotask jobs WITHOUT giving the nextTick
/// queue a turn. Used by the await lowering's `drain_once` block: an `await`
/// of an already-settled promise must let earlier-queued microtasks run
/// before execution continues, but ticks queued in the same synchronous
/// stretch wait for the next real tick boundary (event-loop / entry flush) —
/// Node runs them only after the microtask checkpoint completes (#788).
#[no_mangle]
pub extern "C" fn js_promise_run_promise_jobs() -> i32 {
    run_microtasks(MicrotaskDrainMode::PromiseJobsOnly)
}

#[derive(Copy, Clone)]
enum MicrotaskDrainMode {
    AllowTimers,
    /// `AllowTimers` + the unhandled-rejection checkpoint between the microtask
    /// drain and the timer queues (#6077). Reserved for the compiled entry's
    /// event loop — see `js_promise_run_microtasks_event_loop`.
    EventLoop,
    /// Entry-only tick/promise/rejection checkpoint after beforeExit; foreign
    /// callbacks and timers stay pending for the next event-loop iteration.
    BeforeExit,
    MicrotasksOnly,
    /// The checkpoint after one I/O callback of the generated loop's poll
    /// phase (`run_poll_callback_checkpoint`): ticks, microtasks and the
    /// unhandled-rejection report, as node's `processTicksAndRejections`
    /// after each callback. The foreign queues (threadsafe callbacks, native
    /// async settlements, thread results, GC destroy and finalization jobs)
    /// and the GC boundary stay with the iteration's own checkpoint
    /// (`EventLoop`), which runs right after this poll's check phase: they are
    /// callbacks and work of their own, not part of this callback's
    /// checkpoint.
    PollCallback,
    /// Promise/queueMicrotask jobs only — no nextTick drain, no timers.
    PromiseJobsOnly,
    /// The synchronous `await` busy-wait loop (codegen `Expr::Await`
    /// lowering). Drains microtasks/nextTicks (even when reentrant) but does
    /// NOT fire timers itself: the codegen await loop calls
    /// `js_await_loop_tick_timers` — the guard-suspending timer path — on the
    /// same iteration, so it is the single timer owner. That path is what lets
    /// a busy-wait await entered from inside a timer/microtask (every HTTP
    /// request handler) still see a `setImmediate`-scheduled resolution
    /// (Next.js's React server renderer schedules its render/flush that way;
    /// #5437).
    AwaitLoop,
}

/// NaN-box a possibly-null promise / closure pointer so it can be parked in a
/// `RuntimeHandleScope` (#7497). NaN-boxed rather than `root_raw_*_ptr` because
/// reading a raw handle back needs `get_raw_*_ptr`, which
/// `scripts/raw_handle_debt.py` counts; the NaN-boxed round trip is free and is
/// the RE-READ these sites exist for.
#[inline]
fn boxed_promise(p: *mut Promise) -> f64 {
    if p.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::value::js_nanbox_pointer(p as i64)
    }
}

#[inline]
fn boxed_closure(c: ClosurePtr) -> f64 {
    if c.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::value::js_nanbox_pointer(c as i64)
    }
}

#[inline]
fn rooted_promise(h: &crate::gc::RuntimeHandle<'_>) -> *mut Promise {
    let v = h.get_nanbox_f64();
    if v.to_bits() == crate::value::TAG_UNDEFINED {
        std::ptr::null_mut()
    } else {
        crate::value::js_nanbox_get_pointer(v) as *mut Promise
    }
}

#[inline]
fn rooted_closure(h: &crate::gc::RuntimeHandle<'_>) -> ClosurePtr {
    let v = h.get_nanbox_f64();
    if v.to_bits() == crate::value::TAG_UNDEFINED {
        std::ptr::null()
    } else {
        crate::value::js_nanbox_get_pointer(v) as ClosurePtr
    }
}

fn run_microtasks(mode: MicrotaskDrainMode) -> i32 {
    let guest_task = crate::async_context::job_domain::current().is_some();
    mt_profile_register();
    bump(&MT_DRAIN_COUNT);
    if matches!(
        mode,
        MicrotaskDrainMode::EventLoop
            | MicrotaskDrainMode::BeforeExit
            | MicrotaskDrainMode::PromiseJobsOnly
    ) && empty::can_skip_callback_phases()
    {
        // No callback can run in this checkpoint, so no exception trap or
        // async execution-reference stack is needed. The GC/box boundary is
        // still required: synchronous allocation can leave collection work
        // pending even though every callback queue is empty.
        MICROTASK_RUN_DEPTH.with(|depth| depth.set(MicrotaskRunDepths { pump: 1, jobs: 0 }));
        // The ordinary callback-timer phase stamps this even with no timers.
        // Keep nodeTiming.loopStart/eventLoopUtilization observable on beforeExit.
        if matches!(mode, MicrotaskDrainMode::EventLoop) {
            crate::perf_hook_slots::note_event_loop_start();
        }
        finish_gc_boundary();
        MICROTASK_RUN_DEPTH.with(|depth| depth.set(MicrotaskRunDepths { pump: 0, jobs: 0 }));
        bump(&MT_EMPTY_DRAIN_COUNT);
        return 0;
    }
    let async_box_ref_depth = u32::try_from(async_box_execution_ref_depth())
        .expect("microtask execution-ref depth overflow");
    ASYNC_BOX_EXECUTION_REF_BASES.with(|bases| bases.borrow_mut().push(async_box_ref_depth));
    let reentrant = MICROTASK_RUN_DEPTH.with(|depth| {
        let mut current = depth.get();
        let reentrant = current.pump > 0;
        current.pump = current.pump.saturating_add(1);
        current.jobs = current.jobs.saturating_add(1);
        depth.set(current);
        reentrant
    });
    let mut ran = 0;
    let poll_callback = matches!(mode, MicrotaskDrainMode::PollCallback);
    let foreign = !guest_task && !poll_callback && !matches!(mode, MicrotaskDrainMode::BeforeExit);

    if foreign {
        ran += crate::bun_ffi::callback::drain_threadsafe_callbacks();
    }

    if !poll_callback {
        ran += crate::async_hook_slots::drain_gc_destroy_queue();

        // FinalizationRegistry cleanup jobs recorded by any collection cycle
        // (automatic or explicit `gc()`). This
        // converts each job into a nextTick callback invocation, which the tick
        // drain later in this same pump runs — matching the spec's "cleanup
        // callbacks run as their own jobs" timing.
        ran += crate::weakref::drain_pending_finalization_jobs();
    }

    // Native async tokens settle only through the main-thread handoff path.
    if foreign {
        ran += super::native_async::js_native_async_process_pending();
    }

    // Process any scheduled resolutions (simulates async completions)
    if !guest_task {
        ran += super::combinators::process_scheduled_resolves();
    }

    // Process diagnostics_channel publishes queued by perry/thread workers.
    if foreign {
        ran += crate::thread_hook_slots::diagnostics_channel_process_pending();

        // Process pending thread results (from perry/thread spawn)
        ran += crate::thread_hook_slots::js_thread_process_pending();
    }

    // Then process the task queue.
    //
    // ── Exception trap: ONE handler entry for the WHOLE loop body, not
    // one per microtask. A `throw` from a callback must be re-routed to
    // reject the chained `next` promise; the single outer trap captures it
    // (`js_throw` lands in the innermost handler; if no user try is in
    // scope, this one is it). When the throw lands, we read the current
    // promise context out of a thread-local set just before invoking the
    // callback, reject its `next`, and continue the loop.
    //
    // The body runs under the trap shim (`exception::trap`, a landing pad),
    // one `trap` per caught throw; the recovery itself runs inside the NEXT
    // protected invocation, so a throw out of the rejection plumbing (promise
    // hooks can run JS) still lands in a live trap.
    let mut landed = false;
    loop {
        let completed =
            crate::exception::trap(|| pump_protected(mode, reentrant, landed, &mut ran));
        if completed.is_some() {
            break;
        }
        // A JS throw landed in the trap's pad. Nothing between here and the
        // next `trap` above can throw (this assignment is all there is).
        // `landed` stays true for the rest of the drain: every re-entry
        // recovers before draining further.
        landed = true;
    }
    crate::node_submodules::diagnostics_channel_drain_uncaught();

    if !poll_callback {
        finish_gc_boundary();
    }

    ASYNC_BOX_EXECUTION_REF_BASES.with(|bases| {
        let base = bases
            .borrow_mut()
            .pop()
            .expect("microtask execution-ref boundary");
        debug_assert_eq!(async_box_execution_ref_depth(), base as usize);
    });

    MICROTASK_RUN_DEPTH.with(|depth| {
        let mut current = depth.get();
        current.pump = current.pump.saturating_sub(1);
        depth.set(current);
    });

    ran
}

mod empty;

#[cfg(test)]
pub(crate) fn empty_checkpoint_eligible_for_test() -> bool {
    empty::can_skip_callback_phases()
}

fn finish_gc_boundary() {
    let outermost = MICROTASK_RUN_DEPTH.with(|depth| depth.get().pump) == 1;
    let _burst_boundary = outermost.then(crate::gc::allocation_pacing::BurstBoundaryGuard::enter);
    if !(crate::gc::gc_moving_safepoint_enabled() && outermost) {
        crate::gc::gc_runtime_safepoint_poll();
        return;
    }
    // Give an owed full the precise path before the ordinary poll can start
    // a nursery-only budgeted cycle that we would immediately have to drain.
    let owed = crate::gc::allocation_pacing::burst_boundary();
    if owed {
        crate::gc::gc_safepoint_moving_minor();
    }
    let nothing_due = crate::gc::gc_boundary_safepoint_poll();

    // Phase 1 of the moving-GC project (see project_gc_one_great_moving_gc): at
    // the OUTERMOST microtask-pump boundary the JS stack has fully unwound, so
    // there are no live register temporaries and the copying (moving) minor runs
    // with precise, rewritable roots — no forced conservative scan. Run it when
    // nursery pressure is due so programs that yield to the event loop get
    // compacting, O(survivors) young collection instead of the non-moving
    // alloc-point fallback.
    //
    // Each question is asked once per boundary. When no full was owed and the
    // poll found nothing due without stepping a cycle, nothing has run since
    // either answer was derived (no mutator code; the poll wrote no collector
    // state), so both still hold: the burst question is not asked again and
    // the moving minor takes the ladder's "nothing due" as given. Otherwise a
    // full or a budgeted step may have moved the debt and the occupancy the
    // two questions read, and both are asked afresh.
    if !owed && nothing_due {
        crate::gc::gc_safepoint_moving_minor_nothing_due();
        return;
    }
    crate::gc::allocation_pacing::burst_boundary();
    crate::gc::gc_safepoint_moving_minor();
}

/// The microtask trap's protected region (#9305): the recovery for a
/// just-landed throw (`landed`), the tick/task drain loop, the
/// jobs-quiescent decrement, rejection processing, and the timer phases.
/// Runs ONLY under the drain's trap (`exception::trap`): a JS throw that
/// reaches the runner's trap unwinds out of this function into the trap
/// shim's landing pad, abandoning this frame — state that must
/// survive a landing lives behind `ran`'s reference or in TLS, never in
/// a local.
fn pump_protected(mode: MicrotaskDrainMode, reentrant: bool, landed: bool, ran: &mut i32) {
    if landed {
        restore_all_microtask_contexts();
        crate::builtins::restore_queued_microtask_contexts();
        // A microtask's callback threw and unwound here. Read the
        // exception, clear it, and reject the `next` promise of the
        // microtask that was running. The caller runs this recovery under
        // the next trap of the drain.
        let exc = crate::exception::pending_exception();
        crate::exception::js_clear_exception();
        let cur = CURRENT_MICROTASK_PROMISE.with(|c| c.replace(std::ptr::null_mut()));
        CURRENT_MICROTASK_CALLBACK.with(|c| c.set(std::ptr::null()));
        CURRENT_MICROTASK_VALUE.with(|c| c.set(0.0));
        CURRENT_MICROTASK_NEXT.with(|c| c.set(std::ptr::null_mut()));
        let unwound_trap = INLINE_TRAP.with(|c| c.replace(InlineTrap::empty()));
        // `longjmp` bypasses Rust destructors and normal dispatch tails. Drain
        // exactly the activation references acquired since THIS (possibly
        // re-entrant) runner began; an enclosing activation is below the saved
        // depth and must remain owned when this runner returns.
        // Re-read the boundary from TLS after the non-local jump. A Rust local
        // held across a landing is not stable (#8937) — this function's frame
        // was abandoned by the longjmp; only TLS and memory behind `ran` are.
        let async_box_ref_depth = ASYNC_BOX_EXECUTION_REF_BASES.with(|bases| {
            *bases
                .borrow()
                .last()
                .expect("microtask execution-ref boundary")
        }) as usize;
        unwind_async_box_execution_refs(async_box_ref_depth);
        if !cur.is_null() {
            unsafe {
                if !(*cur).next.is_null() {
                    js_promise_reject((*cur).next, exc.value());
                }
            }
            *ran += 1;
        } else {
            if !unwound_trap.trap_next.is_null() {
                js_promise_reject(unwound_trap.trap_next, exc.value());
                *ran += 1;
            } else {
                crate::node_submodules::diagnostics::schedule_uncaught(
                    crate::node_submodules::diagnostics::UncaughtError::Caught(exc),
                );
                *ran += 1;
            }
        }
    }

    // Cached profile flag — set once by mt_profile_register() above.
    // Reading the env var directly here was ~30 ns per microtask drain;
    // the atomic load is ~1 ns.
    let prof = mt_profile_enabled();
    // Node gives the nextTick queue its turn only at "tick boundaries":
    // after a macrotask callback (timer/immediate — ticks first there, see
    // the timer pump) or once the V8 microtask queue is exhausted. Two cases
    // where this drain is entered MID-checkpoint and must therefore finish
    // promise/queueMicrotask jobs before the first tick drain (#788):
    //
    //  1. ESM module evaluation — it runs as a job inside a checkpoint, so
    //     ticks queued at top level wait for the queue to finish. One-shot
    //     flag set by the compiled entry when the module uses import/export.
    //  2. Re-entrant drains from inside a running promise job (the `await`
    //     pump): ticks queued by the job must not overtake microtasks queued
    //     by the same job. `CURRENT_MICROTASK_CALLBACK` is non-null exactly
    //     while a promise/queueMicrotask/async-step callback is executing;
    //     timer and nextTick callbacks don't set it, so their re-entries
    //     keep the macrotask-boundary ticks-first ordering.
    let ticks_allowed = !matches!(mode, MicrotaskDrainMode::PromiseJobsOnly);
    let mid_promise_job = CURRENT_MICROTASK_CALLBACK.with(|c| !c.get().is_null());
    let esm_checkpoint = ticks_allowed && consume_esm_eval_checkpoint();
    if esm_checkpoint {
        crate::async_hook_slots::init_esm_evaluation_promise();
    }
    let mut esm_defer_tick_drain = if ticks_allowed {
        esm_checkpoint || (reentrant && mid_promise_job)
    } else {
        // PromiseJobsOnly never drains ticks; leave the one-shot ESM flag
        // for the first real checkpoint to consume.
        false
    };
    loop {
        let ran_before_checkpoint = *ran;

        // Node runs process.nextTick jobs before regular microtasks, while
        // queueMicrotask jobs share FIFO order with Promise reactions.
        if ticks_allowed && !esm_defer_tick_drain {
            *ran += crate::builtins::drain_queued_microtasks_count();
        }

        loop {
            let t0 = if prof {
                Some(std::time::Instant::now())
            } else {
                None
            };
            let task = super::job_queue::pop_task();
            if let Some(t) = t0 {
                MT_TIME_NS_QUEUE.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }

            match task {
                None => break,
                Some(Task::Promise(promise, value, is_fulfilled, task_context)) => {
                    bump(&MT_RUN_COUNT);
                    // #7497: root BEFORE `enter_microtask_context` — a popped
                    // Task is no longer a scanned root and that call allocates.
                    let task_scope = crate::gc::RuntimeHandleScope::new();
                    let task_promise_handle = task_scope.root_nanbox_f64(boxed_promise(promise));
                    let task_value_handle = task_scope.root_nanbox_f64(value);
                    enter_microtask_context(task_context);
                    let promise = rooted_promise(&task_promise_handle);
                    let value = task_value_handle.get_nanbox_f64();
                    unsafe {
                        let callback = if is_fulfilled {
                            (*promise).on_fulfilled
                        } else {
                            (*promise).on_rejected
                        };

                        // No callback registered → propagate the value/reason
                        // to the next promise without invoking anything.
                        if callback.is_null() {
                            let (async_id, trigger_async_id) = if (*promise).next.is_null() {
                                (0, 0)
                            } else {
                                reaction_ids(
                                    (*(*promise).next).async_id,
                                    (*(*promise).next).trigger_async_id,
                                )
                            };
                            CURRENT_MICROTASK_PROMISE.with(|c| c.set(promise));
                            CURRENT_MICROTASK_VALUE.with(|c| c.set(value));
                            CURRENT_MICROTASK_NEXT.with(|c| c.set((*promise).next));
                            crate::async_hook_slots::before_promise(async_id, trigger_async_id);
                            let promise = rooted_promise(&task_promise_handle);
                            let value = task_value_handle.get_nanbox_f64();
                            let next = (*promise).next;
                            if !next.is_null() {
                                if is_fulfilled {
                                    js_promise_resolve(next, value);
                                } else {
                                    js_promise_reject(next, value);
                                }
                            }
                            crate::async_hook_slots::after_promise(async_id);
                            let promise =
                                CURRENT_MICROTASK_PROMISE.with(|c| c.replace(std::ptr::null_mut()));
                            CURRENT_MICROTASK_VALUE.with(|c| c.set(0.0));
                            CURRENT_MICROTASK_NEXT.with(|c| c.set(std::ptr::null_mut()));
                            clear_promise_context(promise);
                            restore_microtask_context();
                            *ran += 1;
                            continue;
                        }

                        // Record the running promise so the trap (above)
                        // can reject its `next` if the callback throws.
                        //
                        // #1663: the callback can re-entrantly drain the
                        // microtask queue — a non-transformed async closure's
                        // `await` busy-waits on `js_promise_run_microtasks`, and
                        // each nested `Task::Promise` dispatch overwrites these
                        // same TLS cells (and clears them on exit). Reloading
                        // `promise` / `next` from the cells after the callback
                        // would then observe a stale or NULL pointer; the very
                        // next line dereferences `(*promise).async_id` (offset
                        // 0x30) and segfaults. Root our promise + next in a
                        // handle scope so we reload the GC-updated pointers from
                        // there, and save/restore the previous cell values so a
                        // nested drain leaves the enclosing arm — and its
                        // exception-trap routing — intact. This mirrors the
                        // INLINE_TRAP save/restore in the Inline/AsyncStep arms.
                        //
                        // #7497: `callback` and `value` need the same treatment.
                        // `callback` was read out of `(*promise).on_fulfilled`
                        // above and then carried in a register across
                        // `async_hooks::before` and `v8::promise_hook_before`,
                        // both of which can allocate — and the very next
                        // instruction after them loads `func_ptr` out of it.
                        // The `CURRENT_MICROTASK_CALLBACK` cell IS a scanned
                        // root, so the collector rewrites the CELL and leaves
                        // this copy naming from-space.
                        // `PERRY_GC_PROTECT_FROMSPACE=1` faults exactly there,
                        // on a 112-byte `GC_TYPE_CLOSURE`.
                        let scope = crate::gc::RuntimeHandleScope::new();
                        let promise_handle = scope.root_raw_mut_ptr(promise);
                        let next_handle = scope.root_raw_mut_ptr((*promise).next);
                        let callback_handle = scope.root_nanbox_f64(boxed_closure(callback));
                        let value_handle = scope.root_nanbox_f64(value);
                        let prev_promise = CURRENT_MICROTASK_PROMISE.with(|c| c.get());
                        let prev_callback = CURRENT_MICROTASK_CALLBACK.with(|c| c.get());
                        let prev_value = CURRENT_MICROTASK_VALUE.with(|c| c.get());
                        let prev_next = CURRENT_MICROTASK_NEXT.with(|c| c.get());
                        let prev_promise_handle = scope.root_raw_mut_ptr(prev_promise);
                        let prev_next_handle = scope.root_raw_mut_ptr(prev_next);

                        CURRENT_MICROTASK_PROMISE.with(|c| c.set(promise));
                        CURRENT_MICROTASK_CALLBACK.with(|c| c.set(callback));
                        CURRENT_MICROTASK_VALUE.with(|c| c.set(value));
                        CURRENT_MICROTASK_NEXT.with(|c| c.set((*promise).next));

                        let t1 = if prof {
                            Some(std::time::Instant::now())
                        } else {
                            None
                        };
                        // A Promise reaction executes as the child Promise
                        // returned by `.then()`, not as its parent. The parent
                        // owns the callback slot in Perry, but Node exposes the
                        // child's id/resource to before/after and
                        // executionAsyncResource(). Capture those child ids as
                        // plain values before user code can move the heap.
                        let (async_id, trigger_async_id) = if (*promise).next.is_null() {
                            (0, 0)
                        } else {
                            reaction_ids(
                                (*(*promise).next).async_id,
                                (*(*promise).next).trigger_async_id,
                            )
                        };
                        crate::async_hook_slots::before_promise(async_id, trigger_async_id);
                        let promise = promise_handle.get_raw_mut_ptr::<Promise>();
                        crate::v8::promise_hook_before(promise);
                        // #7497: re-read BOTH from their handles — the two calls
                        // above allocate.
                        let result = crate::closure::js_closure_call1(
                            rooted_closure(&callback_handle),
                            crate::closure::plain_call_receiver(),
                            value_handle.get_nanbox_f64(),
                        );
                        // Keep the callback result rooted across `after()` (which
                        // can run JS when async_hooks are active) via the value
                        // cell, then reload promise/next from our handles — never
                        // the TLS cells, which a re-entrant drain may have nulled.
                        // The reload goes through the out-of-line `get_raw_mut_ptr`
                        // (#1663) so it re-resolves the handle stack after the
                        // callback instead of reading a stale cached slot address.
                        CURRENT_MICROTASK_VALUE.with(|c| c.set(result));
                        let promise = promise_handle.get_raw_mut_ptr::<Promise>();
                        let next = next_handle.get_raw_mut_ptr::<Promise>();
                        crate::v8::promise_hook_after(promise);
                        crate::async_hook_slots::after_promise(async_id);
                        if let Some(t) = t1 {
                            MT_TIME_NS_CALLBACK
                                .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                        }

                        let t2 = if prof {
                            Some(std::time::Instant::now())
                        } else {
                            None
                        };
                        if !next.is_null() {
                            let result = CURRENT_MICROTASK_VALUE.with(|c| c.get());
                            propagate_callback_result(result, next);
                        }
                        clear_promise_context(promise);
                        if let Some(t) = t2 {
                            MT_TIME_NS_RESOLVE
                                .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                        }

                        // Restore the previous CURRENT_MICROTASK_* cells so an
                        // enclosing (re-entrant) dispatch resumes with its own
                        // promise/next/value for settlement and trap routing,
                        // instead of the NULLs this arm would otherwise leave.
                        prev_promise_handle.with_mut_ptr(|p: *mut Promise| {
                            CURRENT_MICROTASK_PROMISE.with(|c| c.set(p))
                        });
                        CURRENT_MICROTASK_CALLBACK.with(|c| c.set(prev_callback));
                        CURRENT_MICROTASK_VALUE.with(|c| c.set(prev_value));
                        prev_next_handle.with_mut_ptr(|p: *mut Promise| {
                            CURRENT_MICROTASK_NEXT.with(|c| c.set(p))
                        });
                    }
                    restore_microtask_context();
                    *ran += 1;
                }
                Some(Task::PromiseAll(mut state, value, is_fulfilled, task_context)) => {
                    bump(&MT_RUN_COUNT);
                    // #7497: root BEFORE `enter_microtask_context` — see the
                    // Task::AsyncStep arm. The combinator state carries three
                    // heap pointers plus the settlement value.
                    let task_scope = crate::gc::RuntimeHandleScope::new();
                    let result_h = task_scope.root_nanbox_f64(boxed_promise(state.result_promise));
                    let results_h = task_scope
                        .root_nanbox_f64(crate::value::js_nanbox_pointer(state.results_arr as i64));
                    let state_arr_h = task_scope
                        .root_nanbox_f64(crate::value::js_nanbox_pointer(state.state_arr as i64));
                    let value_h = task_scope.root_nanbox_f64(value);
                    enter_microtask_context(task_context);
                    state.result_promise = rooted_promise(&result_h);
                    state.results_arr =
                        crate::value::js_nanbox_get_pointer(results_h.get_nanbox_f64())
                            as *mut crate::array::ArrayHeader;
                    state.state_arr =
                        crate::value::js_nanbox_get_pointer(state_arr_h.get_nanbox_f64())
                            as *mut crate::array::ArrayHeader;
                    let value = value_h.get_nanbox_f64();
                    combinators::promise_all_settle(state, value, is_fulfilled);
                    restore_microtask_context();
                    *ran += 1;
                }
                Some(Task::Inline(callback, value, next, is_fulfilled, task_context)) => {
                    bump(&MT_RUN_COUNT);
                    // #7497: root BEFORE `enter_microtask_context` — see the
                    // Task::AsyncStep arm.
                    let trap_scope = crate::gc::RuntimeHandleScope::new();
                    let callback_handle = trap_scope.root_nanbox_f64(boxed_closure(callback));
                    let value_handle = trap_scope.root_nanbox_f64(value);
                    let next_handle = trap_scope.root_nanbox_f64(boxed_promise(next));
                    enter_microtask_context(task_context);
                    let callback = rooted_closure(&callback_handle);
                    let value = value_handle.get_nanbox_f64();
                    let next = rooted_promise(&next_handle);
                    let (async_id, trigger_async_id) = if next.is_null() {
                        (0, 0)
                    } else {
                        unsafe { reaction_ids((*next).async_id, (*next).trigger_async_id) }
                    };
                    crate::async_hook_slots::before_promise(async_id, trigger_async_id);
                    // Inline tasks are produced by `js_promise_resolved_then`
                    // (the `Promise.resolve(<primitive>).then(cb_f, cb_e)`
                    // fast path). We've already skipped allocating the
                    // source promise — now dispatch directly: invoke the
                    // stored callback, propagate the result to `next`.
                    if callback.is_null() {
                        let next = rooted_promise(&next_handle);
                        let value = value_handle.get_nanbox_f64();
                        if !next.is_null() {
                            if is_fulfilled {
                                js_promise_resolve(next, value);
                            } else {
                                js_promise_reject(next, value);
                            }
                        }
                        crate::async_hook_slots::after_promise(async_id);
                        restore_microtask_context();
                        *ran += 1;
                        continue;
                    }

                    // For exception unwinding, mirror the Promise variant:
                    // store a fake `cur` whose `.next` is what we want to
                    // reject if the callback throws. Allocate a minimal
                    // stub on the GC heap so the trap path still finds a
                    // valid `*mut Promise`. This is rarely hit (only on
                    // user-throw inside the inline callback) and we can
                    // afford the alloc on the slow path.
                    //
                    // Issue #748: same save/restore reasoning as the
                    // Task::AsyncStep arm below — preserve any outer
                    // INLINE_TRAP (set by an enclosing `js_async_first_call`)
                    // when the runner is invoked re-entrantly from inside
                    // a non-transformed async closure's busy-wait.
                    let prev_trap = INLINE_TRAP.with(|c| c.get());
                    let prev_trap_next_handle = trap_scope.root_raw_mut_ptr(prev_trap.trap_next);
                    let prev_trap_step_handle = trap_scope.root_raw_const_ptr(
                        prev_trap.current_step as *const crate::closure::ClosureHeader,
                    );
                    CURRENT_MICROTASK_CALLBACK.with(|c| c.set(callback));
                    CURRENT_MICROTASK_VALUE.with(|c| c.set(value));
                    CURRENT_MICROTASK_NEXT.with(|c| c.set(next));
                    INLINE_TRAP.with(|c| {
                        c.set(InlineTrap {
                            trap_next: next,
                            current_step: 0,
                            box_activation: std::ptr::null_mut(),
                        })
                    });

                    let t1 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    crate::v8::promise_hook_before(rooted_promise(&next_handle));
                    let callback = rooted_closure(&callback_handle);
                    let result = crate::closure::js_closure_call1(
                        callback,
                        crate::closure::plain_call_receiver(),
                        value_handle.get_nanbox_f64(),
                    );
                    CURRENT_MICROTASK_VALUE.with(|c| c.set(result));
                    let next_for_after = CURRENT_MICROTASK_NEXT.with(|c| c.get());
                    crate::v8::promise_hook_after(next_for_after);
                    crate::async_hook_slots::after_promise(async_id);
                    if let Some(t) = t1 {
                        MT_TIME_NS_CALLBACK
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }

                    INLINE_TRAP.with(|c| {
                        c.set(InlineTrap {
                            trap_next: prev_trap_next_handle.get_raw_mut_ptr::<Promise>(),
                            current_step: prev_trap_step_handle
                                .get_raw_const_ptr::<crate::closure::ClosureHeader>()
                                as usize,
                            box_activation: prev_trap.box_activation,
                        })
                    });
                    CURRENT_MICROTASK_CALLBACK.with(|c| c.set(std::ptr::null()));

                    let t2 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    let next = CURRENT_MICROTASK_NEXT.with(|c| c.replace(std::ptr::null_mut()));
                    if !next.is_null() {
                        let result = CURRENT_MICROTASK_VALUE.with(|c| c.replace(0.0));
                        propagate_callback_result(result, next);
                    } else {
                        CURRENT_MICROTASK_VALUE.with(|c| c.set(0.0));
                    }
                    if let Some(t) = t2 {
                        MT_TIME_NS_RESOLVE
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    restore_microtask_context();
                    *ran += 1;
                }
                Some(Task::Microtask {
                    callback,
                    context,
                    async_id,
                    trigger_async_id,
                    resource,
                }) => {
                    bump(&MT_RUN_COUNT);
                    // #7497: root BEFORE `enter_microtask_context` — see the
                    // Task::AsyncStep arm. The popped entry no longer owns the
                    // job's state: this scope does until its destroy.
                    let scope = crate::gc::RuntimeHandleScope::new();
                    if let Some(state) = crate::async_hook_slots::resource_state::get(async_id) {
                        scope.root_raw_mut_ptr(state);
                    }
                    let resource_handle = scope.root_nanbox_f64(resource);
                    let callback_handle = scope.root_nanbox_f64(boxed_closure(callback));
                    enter_microtask_context(context);
                    let callback = rooted_closure(&callback_handle);
                    let prev_promise = CURRENT_MICROTASK_PROMISE.with(|c| c.get());
                    let prev_callback = CURRENT_MICROTASK_CALLBACK.with(|c| c.get());
                    let prev_value = CURRENT_MICROTASK_VALUE.with(|c| c.get());
                    let prev_next = CURRENT_MICROTASK_NEXT.with(|c| c.get());
                    let prev_promise_handle = scope.root_raw_mut_ptr(prev_promise);
                    let prev_next_handle = scope.root_raw_mut_ptr(prev_next);
                    CURRENT_MICROTASK_PROMISE.with(|c| c.set(std::ptr::null_mut()));
                    CURRENT_MICROTASK_CALLBACK.with(|c| c.set(callback));
                    CURRENT_MICROTASK_VALUE.with(|c| c.set(0.0));
                    CURRENT_MICROTASK_NEXT.with(|c| c.set(std::ptr::null_mut()));
                    crate::async_hook_slots::before_scheduled(
                        async_id,
                        trigger_async_id,
                        resource_handle.get_nanbox_f64(),
                    );
                    crate::closure::js_closure_call0(
                        rooted_closure(&callback_handle),
                        crate::closure::plain_call_receiver(),
                    );
                    crate::async_hook_slots::after(async_id);
                    crate::async_hook_slots::destroy_scheduled(async_id);
                    CURRENT_MICROTASK_PROMISE
                        .with(|c| c.set(prev_promise_handle.get_raw_mut_ptr::<Promise>()));
                    CURRENT_MICROTASK_CALLBACK.with(|c| c.set(prev_callback));
                    CURRENT_MICROTASK_VALUE.with(|c| c.set(prev_value));
                    CURRENT_MICROTASK_NEXT
                        .with(|c| c.set(prev_next_handle.get_raw_mut_ptr::<Promise>()));
                    restore_microtask_context();
                    *ran += 1;
                }
                Some(Task::Adopt {
                    inner,
                    outer,
                    context,
                    async_id,
                    trigger_async_id,
                }) => {
                    bump(&MT_RUN_COUNT);
                    // NewPromiseResolveThenableJob with the intrinsic `then`:
                    // no closure, no resolving functions. Root both promises
                    // before the context switch and the hooks, which can
                    // collect; the popped entry is no longer a scanned root.
                    let scope = crate::gc::RuntimeHandleScope::new();
                    if let Some(state) = crate::async_hook_slots::resource_state::get(async_id) {
                        scope.root_raw_mut_ptr(state);
                    }
                    let outer_handle = scope.root_raw_mut_ptr(outer);
                    let inner_handle = scope.root_nanbox_f64(inner);
                    enter_microtask_context(context);
                    crate::async_hook_slots::before_scheduled(
                        async_id,
                        trigger_async_id,
                        f64::from_bits(crate::value::TAG_UNDEFINED),
                    );
                    super::assimilate::run_native_adoption_job(
                        outer_handle.get_raw_mut_ptr::<Promise>(),
                        crate::value::js_nanbox_get_pointer(inner_handle.get_nanbox_f64())
                            as *mut Promise,
                    );
                    crate::async_hook_slots::after(async_id);
                    crate::async_hook_slots::destroy_scheduled(async_id);
                    restore_microtask_context();
                    *ran += 1;
                }
                Some(Task::AsyncStep(
                    step_closure,
                    value,
                    next,
                    is_error,
                    task_context,
                    box_activation,
                    step_async_id,
                    step_trigger_id,
                )) => {
                    let (step_async_id, step_trigger_id) =
                        reaction_ids(step_async_id, step_trigger_id);
                    bump(&MT_RUN_COUNT);
                    // The popped Task's activation reference transfers to the
                    // running-reference stack until one of this arm's tails (or
                    // the setjmp recovery path) releases it.
                    if !box_activation.is_null() {
                        push_async_box_execution_ref(box_activation);
                    }
                    // #7497: ROOT BEFORE `enter_microtask_context`. A Task stops
                    // being a scanned root the instant it is popped off
                    // TASK_QUEUE, and everything between the pop and the
                    // dispatch — the context switch, the async-hook bookkeeping,
                    // the promise hooks — can allocate. Rooting inside the arm
                    // but AFTER those calls preserves an address that is already
                    // stale, which is what the first attempt at this fix did:
                    // the instrument still faulted at `call_async_step_direct`'s
                    // `(*step_closure).code()`, on a value re-read from a
                    // handle that had been seeded too late.
                    let trap_scope = crate::gc::RuntimeHandleScope::new();
                    let step_handle = trap_scope.root_nanbox_f64(boxed_closure(step_closure));
                    let value_handle = trap_scope.root_nanbox_f64(value);
                    let next_handle = trap_scope.root_nanbox_f64(boxed_promise(next));
                    enter_microtask_context(task_context);
                    let step_closure = rooted_closure(&step_handle);
                    let value = value_handle.get_nanbox_f64();
                    let next = rooted_promise(&next_handle);
                    // Direct dispatch of the async-step closure. Skips the
                    // then_v_arrow / then_e_arrow wrapper that would
                    // otherwise be invoked as the on_fulfilled / on_rejected
                    // callback — the wrapper just calls
                    // `__step(value, is_error)` which is exactly what we do
                    // here with two fewer indirections (closure alloc +
                    // closure call).
                    if step_closure.is_null() {
                        crate::async_hook_slots::before_promise(step_async_id, step_trigger_id);
                        let next = rooted_promise(&next_handle);
                        let value = value_handle.get_nanbox_f64();
                        if !next.is_null() {
                            if is_error {
                                js_promise_reject(next, value);
                            } else {
                                js_promise_resolve(next, value);
                            }
                        }
                        crate::async_hook_slots::after_promise(step_async_id);
                        restore_microtask_context();
                        if !box_activation.is_null() {
                            pop_async_box_execution_ref(box_activation);
                        }
                        crate::r#box::release_async_box_activation(box_activation);
                        *ran += 1;
                        continue;
                    }
                    CURRENT_MICROTASK_CALLBACK.with(|c| c.set(step_closure));
                    CURRENT_MICROTASK_VALUE.with(|c| c.set(value));
                    CURRENT_MICROTASK_NEXT.with(|c| c.set(next));
                    // Rejected awaits can make arbitrary forward progress: a catch
                    // may immediately await another rejection (#11449). Counting
                    // consecutive error resumptions cannot detect a stuck state
                    // machine and must not reject a valid async activation.
                    if !is_error {
                        // Issue #922: a non-error step dispatched, signalling
                        // forward progress through the user's async state
                        // machine. Reset the throw_not_callable counter so a
                        // legitimate later throw-in-a-loop doesn't trip the
                        // circuit breaker just because the program threw
                        // 100_000 cumulative times across the whole run.
                        crate::closure::reset_throw_not_callable_counter();
                    }
                    // Stash both trap_next + current_step in a single TLS
                    // write so the hot path doesn't pay two `.with()` calls
                    // per microtask. `current_step` gates the
                    // `js_async_step_chain` / `js_async_step_done` reuse
                    // path: nested async-fn calls pass a DIFFERENT step
                    // closure → fail the gate → alloc their own next, so
                    // their settlement can't collapse onto the parent's.
                    //
                    // Issue #748: save the previous INLINE_TRAP value and
                    // restore it after step dispatch. The microtask runner
                    // can be called RE-ENTRANTLY from inside an outer
                    // async-step body — specifically when a non-transformed
                    // async closure's `await` busy-waits on
                    // `js_promise_run_microtasks()`. The outer body
                    // (e.g. a top-level async function's state machine
                    // closure) was entered via `js_async_first_call` which
                    // set INLINE_TRAP to `{trap_next: null, current_step:
                    // outer_step}`. Without save/restore, clearing to empty
                    // after the inner Task::AsyncStep dispatch would leak
                    // back to the outer body — `Expr::CurrentStepClosure`
                    // (lowered to `js_get_current_step_closure`) returns
                    // NULL after control returns from the busy-wait, and
                    // the outer's `AsyncStepChain` queues a Task::AsyncStep
                    // with step=NULL. That task hits the null-step short
                    // circuit (line 1316) which only propagates the value
                    // to `next` without ever calling the outer step body's
                    // state-1 code — symptom: the outer body's post-await
                    // statements never execute and the returned Promise
                    // settles with the awaited value rather than the
                    // explicit return expression.
                    let prev_trap = INLINE_TRAP.with(|c| c.get());
                    let prev_trap_next_handle = trap_scope.root_raw_mut_ptr(prev_trap.trap_next);
                    let prev_trap_step_handle = trap_scope.root_raw_const_ptr(
                        prev_trap.current_step as *const crate::closure::ClosureHeader,
                    );
                    // #7497: seed the trap from the HANDLES, not from the locals.
                    // Re-read after the two handle pushes; a stale `next` stored
                    // into the trap is what `js_async_step_done` later settles
                    // and RETURNS as the async function's own result promise.
                    let next = rooted_promise(&next_handle);
                    let step_closure = rooted_closure(&step_handle);
                    INLINE_TRAP.with(|c| {
                        c.set(InlineTrap {
                            trap_next: next,
                            current_step: step_closure as usize,
                            box_activation,
                        })
                    });

                    let t1 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    let is_error_bits = if is_error {
                        f64::from_bits(0x7FFC_0000_0000_0004) // TAG_TRUE
                    } else {
                        f64::from_bits(0x7FFC_0000_0000_0003) // TAG_FALSE
                    };
                    // #789: bracket the await continuation with async_hooks
                    // before/after so `executionAsyncId()` reflects the async
                    // function's resource id during its resumed body and the
                    // before/after hooks fire — mirroring the `Task::Promise`
                    // arm above. Capture the result promise's ids as plain
                    // values BEFORE the callback (a re-entrant drain can move
                    // `next` via GC, #1663) and feed the same id to `after()`.
                    // `before`/`after` early-return on id 0, so this is a no-op
                    // when async_hooks are inactive.
                    crate::async_hook_slots::before_promise(step_async_id, step_trigger_id);
                    let next = rooted_promise(&next_handle);
                    crate::v8::promise_hook_before(next);
                    // #7497: re-read both across the two calls above.
                    let result = call_async_step_direct(
                        rooted_closure(&step_handle),
                        value_handle.get_nanbox_f64(),
                        is_error_bits,
                    );
                    CURRENT_MICROTASK_VALUE.with(|c| c.set(result));
                    if let Some(t) = t1 {
                        MT_TIME_NS_CALLBACK
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }

                    INLINE_TRAP.with(|c| {
                        c.set(InlineTrap {
                            trap_next: prev_trap_next_handle.get_raw_mut_ptr::<Promise>(),
                            current_step: prev_trap_step_handle
                                .get_raw_const_ptr::<crate::closure::ClosureHeader>()
                                as usize,
                            box_activation: prev_trap.box_activation,
                        })
                    });
                    // #789: pair the `before()` above — fires the after hook and
                    // pops the execution-id stack using the captured id.
                    let next_for_after = CURRENT_MICROTASK_NEXT.with(|c| c.get());
                    crate::v8::promise_hook_after(next_for_after);
                    crate::async_hook_slots::after_promise(step_async_id);
                    CURRENT_MICROTASK_CALLBACK.with(|c| c.set(std::ptr::null()));

                    let t2 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    // Self-chain marker: when `js_async_step_chain` reused
                    // our `next` Promise (the steady-state primitive-await
                    // path), the result is the same Promise pointer. The
                    // next iteration's `Task::AsyncStep` is already on the
                    // queue carrying the same `next`; nothing to propagate
                    // here.
                    let next = CURRENT_MICROTASK_NEXT.with(|c| c.replace(std::ptr::null_mut()));
                    if !next.is_null() {
                        let result = CURRENT_MICROTASK_VALUE.with(|c| c.replace(0.0));
                        let result_is_self_chain = if js_value_is_promise(result) != 0 {
                            crate::value::js_nanbox_get_pointer(result) as *mut Promise == next
                        } else {
                            false
                        };
                        if !result_is_self_chain {
                            // A step's catch wrapper is an abrupt completion,
                            // not a returned promise to adopt. Match the thunk
                            // runner's direct rejection forwarding.
                            let result_handle = trap_scope.root_nanbox_f64(result);
                            super::async_step::forward_swallowed_rejection(result, next);
                            // Forwarding can resume a queued generator and
                            // collect: recover both values from their roots.
                            propagate_callback_result(
                                result_handle.get_nanbox_f64(),
                                rooted_promise(&next_handle),
                            );
                        }
                    } else {
                        CURRENT_MICROTASK_VALUE.with(|c| c.set(0.0));
                    }
                    if let Some(t) = t2 {
                        MT_TIME_NS_RESOLVE
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    restore_microtask_context();
                    if !box_activation.is_null() {
                        pop_async_box_execution_ref(box_activation);
                    }
                    crate::r#box::release_async_box_activation(box_activation);
                    *ran += 1;
                }
            }
        }

        // ESM first checkpoint: the promise/queueMicrotask queue has fully
        // drained (inner loop above); NOW the nextTick queue gets its first
        // turn, still ahead of any timer. Subsequent iterations use the
        // normal ticks-first ordering.
        if esm_defer_tick_drain {
            esm_defer_tick_drain = false;
            *ran += crate::builtins::drain_queued_microtasks_count();
        }

        if *ran == ran_before_checkpoint {
            break;
        }
    }

    // Promise/queueMicrotask jobs are quiescent. Notifications after this
    // point (rejection processing or timer callbacks) must remain observable:
    // the generated event loop may wait before its next drain.
    MICROTASK_RUN_DEPTH.with(|depth| {
        let mut current = depth.get();
        current.jobs = current.jobs.saturating_sub(1);
        depth.set(current);
    });

    // #6077: the microtask checkpoint is over — the queue drained to empty.
    // This is where Node decides whether a rejection went unhandled
    // (`processTicksAndRejections` → `processPromiseRejections`), BEFORE the
    // macrotask queues run: a `setTimeout(0)` scheduled ahead of the rejection
    // still fires after the `unhandledRejection` handler, and a `.catch`
    // attached from a timer callback is too late to suppress the report.
    // Only the codegen event-loop pump qualifies (see the doc comment on
    // `js_promise_run_microtasks_event_loop`); a nested drain is not a
    // checkpoint boundary.
    if matches!(
        mode,
        MicrotaskDrainMode::EventLoop
            | MicrotaskDrainMode::BeforeExit
            | MicrotaskDrainMode::PollCallback
    ) && !reentrant
    {
        super::rejection::process_rejections();
    }

    // Timers run after already-queued promise/queueMicrotask jobs, matching
    // Node's turn ordering (`Promise.resolve().then(...)` before
    // `setTimeout(..., 0)`). Timer callbacks may enqueue more microtasks;
    // those drain on the next pump iteration before newly due timers.
    //
    // turnloop P3: `EventLoop` — the compiled entry's pump — no longer fires
    // them. That pump is one step of an iteration whose phases the generated
    // loop now emits in Node's order (timers → poll → check), so firing timers
    // from inside the microtask checkpoint would put the check phase back
    // before the poll phase. Every OTHER caller is a busy-wait pump with no
    // phases of its own (`for await` over a stream, `fs.cp`, `perry_poll`), and
    // for those "run whatever is due" is still the right approximation.
    let fire_timers = crate::async_context::job_domain::current().is_none()
        && match mode {
            MicrotaskDrainMode::AllowTimers => !reentrant,
            // #5437 (CodeRabbit): the codegen `await` loop calls this drain and then
            // `js_await_loop_tick_timers` (the guard-suspending timer path) on the
            // very same iteration — the two are always emitted as a pair and this is
            // the mode's only caller. Firing timers here too advanced them twice per
            // await tick (a timer/immediate that schedules another could run in the
            // same iteration before settlement is observed). Drain microtasks only;
            // `js_await_loop_tick_timers` is the single timer owner for this path.
            MicrotaskDrainMode::AwaitLoop => false,
            _ => false,
        };
    if fire_timers {
        *ran += crate::timer::js_event_loop_timers_phase();
        *ran += crate::builtins::drain_queued_microtasks_count();
        *ran += crate::timer::js_event_loop_poll_callbacks();
        *ran += crate::timer::js_event_loop_check_phase();
    }
}

#[inline(always)]
fn call_async_step_direct(
    step_closure: *const crate::closure::ClosureHeader,
    value: f64,
    is_error_bits: f64,
) -> f64 {
    // Task::AsyncStep is only enqueued by Perry's async/await lowering.
    // Its closure is the compiler-generated two-argument state-machine
    // step (`__step(value, is_error)`), never a bound method/rest wrapper.
    // Dispatching through `js_closure_call2` would re-run the generic
    // closure strategy lookup for every await continuation; direct-call
    // the stored function pointer instead.
    unsafe {
        let func_ptr = (*step_closure).code();
        crate::closure::body_call::js_body_call!(
            func_ptr,
            step_closure,
            crate::closure::plain_call_receiver(),
            value,
            is_error_bits
        )
    }
}

/// Common tail of a microtask: take the value the callback returned
/// and feed it into `next`. If the callback returned a Promise, the
/// chained promise must ADOPT that promise's eventual state per
/// ECMAScript spec (Issue #256) — store-and-resolve breaks deep
/// generator-state-machine chains.
#[inline]
fn propagate_callback_result(result: f64, next: *mut Promise) {
    if next.is_null() {
        return;
    }
    // The result-capability's [[Resolve]] is the Promise Resolve Function
    // (27.2.1.3.2). Two spec steps the old direct-store path skipped:
    //
    //   step 6 — SameValue(resolution, promise): a reaction that returns its own
    //     chained promise is a cycle → reject `next` with a TypeError.
    //   steps 8-12 — Get(resolution, "then") and, if callable, assimilate the
    //     thenable (running its `then` as a job) rather than fulfilling with the
    //     thenable object verbatim. A throwing `then` getter rejects `next`.
    //
    // `promise_resolve_assimilating` performs steps 8-12 (and keeps the native-
    // promise fast adopt path, so the steady-state async case is unchanged).
    let bits = result.to_bits();
    if (bits & crate::value::TAG_MASK) == crate::value::POINTER_TAG {
        let ptr = (bits & crate::value::POINTER_MASK) as usize;
        if ptr == next as usize {
            // #5437: `result == next` is only a genuine chaining cycle when
            // `next` is still PENDING (`p = x.then(() => p)`). In the async-step
            // steady state, `js_async_step_done` already resolved this result
            // promise before the thunk returned it, so `next` is already
            // fulfilled and re-resolving it with itself is a harmless no-op,
            // NOT a cycle. Only reject when still pending.
            if unsafe { (*next).state } != PromiseState::Pending {
                return;
            }
            let msg = b"Chaining cycle detected for promise #<Promise>";
            let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
            let err_ptr = crate::error::js_typeerror_new(s);
            let err = f64::from_bits(crate::value::JSValue::pointer(err_ptr as *const u8).bits());
            js_promise_reject(next, err);
            return;
        }
    }
    crate::promise::assimilate::promise_resolve_assimilating(next, result);
}
