//! The microtask runner — `js_promise_run_microtasks` — and the
//! result-propagation helper it uses. See `super` for the task queue
//! and Promise state types.

use super::*;

#[derive(Clone, Copy)]
struct MicrotaskRunDepths {
    pump: u32,
    jobs: u32,
    held: bool,
}

impl MicrotaskRunDepths {
    const IDLE: Self = Self {
        pump: 0,
        jobs: 0,
        held: false,
    };
}

/// The frame of a dispatched job while it runs: the words of its popped
/// `Task` that the dispatch still needs after a call that can collect.
///
/// `RUNNING_JOBS` holds one per running job, innermost last: a drain started
/// inside a job (the `await` busy-wait, a hook) pushes its own job above it
/// and pops it before control returns, so the dispatching arm's frame is
/// always the last one. The stack is a scanned root, so the arm holds no
/// handle scope and saves no TLS cells: it re-reads its words from the frame
/// after every call that can collect (`job`). The frames are also what the
/// throw landing reads: the frame above the runner's base is the job that
/// threw.
#[derive(Clone, Copy)]
pub(super) struct RunningJob {
    /// The reacting promise of a `Task::Promise` job (its `next` is
    /// rejected when the callback throws); null for the other kinds.
    pub(super) promise: *mut Promise,
    /// The callback (or async step) while it is invoked; null once it has
    /// returned and for a propagation job.
    pub(super) callback: ClosurePtr,
    /// The argument, then the callback's result (a `Task::Microtask`'s
    /// resource).
    pub(super) value: f64,
    /// The capability promise the job settles.
    pub(super) next: *mut Promise,
    /// The job's async resource token (scanned like the queued entry's).
    pub(super) token: u64,
    /// `INLINE_TRAP` as the job found it; restored when it ends or throws.
    pub(super) saved_trap: InlineTrap,
    /// Whether the job switched the async context (`enter_job_context`).
    pub(super) entered_context: bool,
}

/// Per-runner boundaries, kept in TLS (see `RUNNER_BASES`).
#[derive(Clone, Copy)]
struct RunnerBase {
    /// `ASYNC_BOX_EXECUTION_REFS` depth when the runner began.
    box_refs: u32,
    /// `RUNNING_JOBS` depth when the runner began.
    jobs: u32,
}

crate::perry_thread_local! {
    /// The frames of the running jobs, innermost last (see `RunningJob`).
    pub(super) static RUNNING_JOBS: RefCell<Vec<RunningJob>> =
        const { RefCell::new(Vec::new()) };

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
    /// `held`: a nextTick callback threw, which ended its checkpoint. The jobs
    /// left wait for the checkpoint after the next callback, or for the end of
    /// the check phase: Node leaves `processTicksAndRejections` and queues an
    /// immediate to come back to it.
    static MICROTASK_RUN_DEPTH: std::cell::Cell<MicrotaskRunDepths> = const {
        std::cell::Cell::new(MicrotaskRunDepths::IDLE)
    };

    /// One-shot: the entry module is ESM and its evaluation checkpoint has
    /// not happened yet. Consumed by the first `run_microtasks` drain, which
    /// then finishes promise/queueMicrotask jobs before the nextTick queue
    /// (Node runs ESM evaluation as a job inside a microtask checkpoint, so
    /// ticks queued at top level wait for the checkpoint to finish; #788).
    static ESM_EVAL_CHECKPOINT_PENDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// How many `process.nextTick` jobs of this thread ended in a throw.
    static TICK_THROWS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };

    /// Saved `ASYNC_BOX_EXECUTION_REFS` and `RUNNING_JOBS` depths for nested
    /// microtask runners.
    /// This state must not live in a Rust stack local: `longjmp` re-enters the
    /// runner at `setjmp`, and optimized Linux builds may have reused that
    /// local's stack slot while the protected callback was running (#8937).
    /// Keeping the boundary out of the jumped-over frame also preserves the
    /// distinct owner boundary of each re-entrant runner.
    static RUNNER_BASES: std::cell::RefCell<Vec<RunnerBase>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The thread-locals a job dispatch touches, resolved once per entry to
/// `pump_protected` rather than on every access of every job. A thread-local's
/// address is fixed for the life of its thread; these never leave the drain's
/// frame, and a landing re-enters `pump_protected`, which resolves them again
/// (no Rust local survives a landing, #8937).
#[derive(Clone, Copy)]
struct PumpTls {
    frames: *const RefCell<Vec<RunningJob>>,
    trap: *const std::cell::Cell<InlineTrap>,
    box_refs: *const RefCell<Vec<*mut crate::r#box::AsyncBoxActivation>>,
    queue: *const RefCell<std::collections::VecDeque<Task>>,
    active: crate::async_context::ActiveContextCell,
}

/// The words of the dispatching frame a job reads back after its callback.
#[derive(Clone, Copy)]
struct FrameWords {
    promise: *mut Promise,
    value: f64,
    next: *mut Promise,
    saved_trap: InlineTrap,
}

impl PumpTls {
    #[inline(always)]
    fn resolve() -> Self {
        PumpTls {
            frames: RUNNING_JOBS.with(|c| c as *const _),
            trap: INLINE_TRAP.with(|c| c as *const _),
            box_refs: ASYNC_BOX_EXECUTION_REFS.with(|c| c as *const _),
            queue: TASK_QUEUE.with(|c| c as *const _),
            active: crate::async_context::ActiveContextCell::resolve(),
        }
    }

    #[inline(always)]
    fn frames(&self) -> &RefCell<Vec<RunningJob>> {
        // SAFETY: this thread's RUNNING_JOBS (see the type).
        unsafe { &*self.frames }
    }

    #[inline(always)]
    fn trap(&self) -> &std::cell::Cell<InlineTrap> {
        // SAFETY: this thread's INLINE_TRAP (see the type).
        unsafe { &*self.trap }
    }

    #[inline(always)]
    fn queue(&self) -> &RefCell<std::collections::VecDeque<Task>> {
        // SAFETY: this thread's TASK_QUEUE (see the type).
        unsafe { &*self.queue }
    }

    #[inline(always)]
    fn push_box_ref(&self, activation: *mut crate::r#box::AsyncBoxActivation) {
        // SAFETY: this thread's ASYNC_BOX_EXECUTION_REFS (see the type).
        unsafe { (*self.box_refs).borrow_mut().push(activation) };
    }

    #[inline(always)]
    fn pop_box_ref(&self, expected: *mut crate::r#box::AsyncBoxActivation) {
        // SAFETY: as `push_box_ref`.
        let actual = unsafe { (*self.box_refs).borrow_mut().pop() }.unwrap_or(std::ptr::null_mut());
        debug_assert_eq!(actual, expected);
    }

    /// Push the frame of a job just popped from `TASK_QUEUE`. Nothing between
    /// the pop and this push can collect.
    #[inline(always)]
    fn begin_job(
        &self,
        promise: *mut Promise,
        callback: ClosurePtr,
        value: f64,
        next: *mut Promise,
        token: u64,
    ) {
        let saved_trap = self.trap().get();
        self.frames().borrow_mut().push(RunningJob {
            promise,
            callback,
            value,
            next,
            token,
            saved_trap,
            entered_context: false,
        });
    }

    /// The dispatching arm's frame (the innermost one). Never held across a call.
    #[inline(always)]
    fn job<R>(&self, f: impl FnOnce(&mut RunningJob) -> R) -> R {
        f(self
            .frames()
            .borrow_mut()
            .last_mut()
            .expect("running job frame"))
    }

    /// Read the frame back after a call that could collect: the callback's
    /// result goes into it (rooted there across what follows), and the words
    /// the tail needs come out in the same access. `done` nulls the callback
    /// (the job is no longer invoking it).
    #[inline(always)]
    fn settle_frame(&self, result: f64, done: bool) -> FrameWords {
        self.job(|j| {
            j.value = result;
            if done {
                j.callback = std::ptr::null();
            }
            FrameWords {
                promise: j.promise,
                value: j.value,
                next: j.next,
                saved_trap: j.saved_trap,
            }
        })
    }

    /// The frame's words as they are now (after a further call that could collect).
    #[inline(always)]
    fn reread_frame(&self, done: bool) -> FrameWords {
        self.job(|j| {
            if done {
                j.callback = std::ptr::null();
            }
            FrameWords {
                promise: j.promise,
                value: j.value,
                next: j.next,
                saved_trap: j.saved_trap,
            }
        })
    }

    #[inline(always)]
    fn end_job(&self) {
        self.frames().borrow_mut().pop();
    }

    /// HostEnqueuePromiseJob runs a job in its captured context. When neither
    /// the job's snapshot nor the active context has entries, entering would
    /// replace an empty context with an empty one (the job domain is kept
    /// either way), so the job runs in the active context as it is.
    /// Returns whether the job switched contexts (also kept in its frame for
    /// the throw landing); a plain word the dispatch keeps across its calls.
    #[inline(always)]
    fn enter_job_context(&self, snapshot: AsyncContextSnapshot) -> bool {
        if self.active.job_runs_here(&snapshot) {
            #[cfg(perry_gc_instruments)]
            crate::snap_census::job_enter(snapshot.snap_init);
            return false;
        }
        self.enter_switched_context(snapshot);
        true
    }

    #[inline(never)]
    fn enter_switched_context(&self, snapshot: AsyncContextSnapshot) {
        enter_microtask_context(snapshot);
        self.job(|j| j.entered_context = true);
    }

    /// The tail of `enter_job_context`: restore the context the job replaced,
    /// or, when it ran in the active one, drop the entries it left there (an
    /// `enterWith` inside the job), which is what restoring the empty context
    /// did.
    #[inline(always)]
    fn exit_job_context(&self, entered_context: bool) {
        if entered_context {
            restore_microtask_context();
        } else {
            self.active.clear_entries_left_by_job();
            crate::snap_census::job_exit();
        }
    }
}

/// async_hooks `before` for a reaction job. The ids are 0 exactly when no
/// async hook tracks promises (`reaction_ids`), and the hook does nothing for
/// id 0, so the slot is not called then.
#[inline(always)]
fn before_reaction(async_id: u64, trigger_async_id: u64) {
    if async_id != 0 {
        crate::async_hook_slots::before_promise(async_id, trigger_async_id);
    }
}

/// async_hooks `after` for a reaction job (see `before_reaction`).
#[inline(always)]
fn after_reaction(async_id: u64) {
    if async_id != 0 {
        crate::async_hook_slots::after_promise(async_id);
    }
}

/// `bump` with the drain's profile flag, read once per drain.
#[inline(always)]
fn count(prof: bool, counter: &AtomicU64) {
    if prof {
        counter.fetch_add(1, Ordering::Relaxed);
    }
}

/// Whether a promise/queueMicrotask/async-step callback is executing on this
/// thread (a re-entrant drain started inside one defers the tick drain).
#[inline]
fn callback_job_running() -> bool {
    RUNNING_JOBS.with(|jobs| jobs.borrow().iter().any(|j| !j.callback.is_null()))
}

/// The callback the innermost running job is invoking (null when none).
#[inline]
pub(super) fn running_job_callback() -> ClosurePtr {
    RUNNING_JOBS.with(|jobs| {
        jobs.borrow()
            .last()
            .map_or(std::ptr::null(), |j| j.callback)
    })
}

/// GC: visit every word of every running job's frame.
pub(super) fn scan_running_jobs_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    RUNNING_JOBS.with(|jobs| {
        for j in jobs.borrow_mut().iter_mut() {
            visitor.visit_raw_mut_ptr_slot(&mut j.promise);
            visitor.visit_raw_const_ptr_slot(&mut j.callback);
            visitor.visit_nanbox_f64_slot(&mut j.value);
            visitor.visit_raw_mut_ptr_slot(&mut j.next);
            crate::async_hook_slots::resource_state::scan_token(&mut j.token, visitor);
            visitor.visit_raw_mut_ptr_slot(&mut j.saved_trap.trap_next);
            visitor.visit_usize_slot(&mut j.saved_trap.current_step);
        }
    });
}

#[cfg(test)]
pub(super) fn test_set_running_jobs(frames: &[(*mut Promise, ClosurePtr, f64, *mut Promise)]) {
    RUNNING_JOBS.with(|jobs| {
        let mut jobs = jobs.borrow_mut();
        jobs.clear();
        for &(promise, callback, value, next) in frames {
            jobs.push(RunningJob {
                promise,
                callback,
                value,
                next,
                token: 0,
                saved_trap: InlineTrap::empty(),
                entered_context: false,
            });
        }
    });
}

#[cfg(test)]
pub(super) fn test_running_job(index: usize) -> Option<(usize, usize, u64, usize)> {
    RUNNING_JOBS.with(|jobs| {
        jobs.borrow().get(index).map(|j| {
            (
                j.promise as usize,
                j.callback as usize,
                j.value.to_bits(),
                j.next as usize,
            )
        })
    })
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
#[unsafe(no_mangle)]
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

#[unsafe(no_mangle)]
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
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_run_microtasks_event_loop() -> i32 {
    // An embedded agent's host-requested termination (a signal with no
    // listener, the soft heap limit) lands at the next event-loop turn even
    // in a program whose loops carry no interrupt polls.
    if crate::agent_state::active() {
        crate::loop_interrupt::js_loop_interrupt();
    }
    // `nodeTiming.loopStart` stops being the "not started" sentinel at the
    // first event-loop turn. The pump stamps it directly, so it does not depend on
    // which phase runs first.
    crate::perf_hook_slots::note_event_loop_start();
    run_microtasks(MicrotaskDrainMode::EventLoop)
}

/// The entry's checkpoint after beforeExit. Finish ticks, promise jobs, and
/// rejection reporting before deciding whether the listener created another
/// event-loop turn. Leave timers and foreign completions for that turn.
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_run_before_exit_checkpoint() -> i32 {
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active() {
        return run_microtasks(MicrotaskDrainMode::NativeHost);
    }
    let mut ran = 0;
    loop {
        ran += run_microtasks(MicrotaskDrainMode::BeforeExit);
        // A rejection listener can queue more jobs after the ordinary job
        // drain. Finish those here too; microtasks alone must not re-emit
        // beforeExit as if a new timer/I/O turn had occurred.
        // The jobs behind a thrown tick wait for that turn.
        if checkpoint_held()
            || !super::job_queue::eligible_task_pending()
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

/// [`run_poll_callback_checkpoint`] for a native library's callback. Returns 1
/// when one of the ticks threw, which node's `MakeCallback` reports to its
/// caller. No timer runs here, so none of its ticks is counted.
#[unsafe(no_mangle)]
pub extern "C" fn js_run_native_callback_checkpoint() -> i32 {
    let before = TICK_THROWS.with(|count| count.get());
    run_poll_callback_checkpoint();
    i32::from(TICK_THROWS.with(|count| count.get()) != before)
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_RUN_NATIVE_CALLBACK_CHECKPOINT: extern "C" fn() -> i32 =
    js_run_native_callback_checkpoint;

// The entry event loop is generated code, so nothing in the Rust runtime
// references this symbol — anchor it like the other codegen-only hooks so the
// auto-optimize internalize+dead-strip pass can't drop it (#4876).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROMISE_RUN_MICROTASKS_EVENT_LOOP: extern "C" fn() -> i32 =
    js_promise_run_microtasks_event_loop;

/// Drain jobs in a nested loop whose timer phases run separately.
#[unsafe(no_mangle)]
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
pub fn run_poll_callback_checkpoint() {
    if empty::poll_checkpoint_has_work() {
        run_microtasks(MicrotaskDrainMode::PollCallback);
    }
}

/// Whether a thrown nextTick callback held its checkpoint.
pub(crate) fn checkpoint_held() -> bool {
    MICROTASK_RUN_DEPTH.with(|depth| depth.get().held)
}

fn hold_checkpoint(held: bool) {
    MICROTASK_RUN_DEPTH.with(|depth| {
        let current = depth.get();
        depth.set(MicrotaskRunDepths { held, ..current });
    });
}

/// The end of the check phase: the checkpoint a thrown nextTick callback held.
pub(crate) fn run_held_checkpoint() {
    if checkpoint_held() {
        hold_checkpoint(false);
        run_poll_callback_checkpoint();
    }
}

/// Guest errors must leave the runner reusable before the C frame catches them.
/// The ordinary pump has throw-capable cleanup phases outside its job trap.
/// Save only native counters here; the existing landing pad restores JS scopes.
#[inline(never)]
pub(crate) fn guest_task_checkpoint() -> i32 {
    debug_assert!(crate::async_context::job_domain::current().is_some());
    let depths = MICROTASK_RUN_DEPTH.with(std::cell::Cell::get);
    let bases = RUNNER_BASES.with(|bases| bases.borrow().len());
    let jobs = RUNNING_JOBS.with(|jobs| jobs.borrow().len());
    let refs = async_box_execution_ref_depth();
    match crate::exception::catch_thrown(|| run_microtasks(MicrotaskDrainMode::MicrotasksOnly)) {
        Ok(count) => count,
        Err(error) => {
            let scope = crate::gc::RuntimeHandleScope::new();
            let error = error.root(&scope);
            unwind_async_box_execution_refs(refs);
            RUNNER_BASES.with(|stack| stack.borrow_mut().truncate(bases));
            RUNNING_JOBS.with(|frames| frames.borrow_mut().truncate(jobs));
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
#[unsafe(no_mangle)]
pub extern "C" fn js_promise_run_promise_jobs() -> i32 {
    run_microtasks(MicrotaskDrainMode::PromiseJobsOnly)
}

#[derive(Copy, Clone)]
enum MicrotaskDrainMode {
    #[cfg(feature = "native-host-jobs")]
    NativeHost,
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
    /// Both `await` and the UI pump drive timers once via `js_await_loop_tick_timers`.
    AwaitLoop,
}

/// NaN-box a possibly-null promise pointer so it can be parked in a
/// `RuntimeHandleScope` (#7497). NaN-boxed rather than `root_raw_*_ptr` because
/// reading a raw handle back needs `get_raw_*_ptr`, which
/// `scripts/check/raw_handle_debt.py` counts; the NaN-boxed round trip is free and is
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
fn rooted_promise(h: &crate::gc::RuntimeHandle<'_>) -> *mut Promise {
    let v = h.get_nanbox_f64();
    if v.to_bits() == crate::value::TAG_UNDEFINED {
        std::ptr::null_mut()
    } else {
        crate::value::js_nanbox_get_pointer(v) as *mut Promise
    }
}

fn native_mode(mode: MicrotaskDrainMode) -> bool {
    #[cfg(feature = "native-host-jobs")]
    {
        matches!(mode, MicrotaskDrainMode::NativeHost)
    }
    #[cfg(not(feature = "native-host-jobs"))]
    {
        let _ = mode;
        false
    }
}

/// A host checkpoint is already draining this thread's FIFO.
#[cfg(feature = "native-host-jobs")]
pub(super) fn native_checkpoint_active() -> bool {
    microtask_drain_active()
}

/// HTML "is running microtasks" for the host's checkpoint bookkeeping.
#[cfg(feature = "native-host-jobs")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_is_running_microtasks_v1() -> bool {
    microtask_job_drain_active()
}

fn run_microtasks(mode: MicrotaskDrainMode) -> i32 {
    let guest_task = crate::async_context::job_domain::current().is_some();
    #[cfg(feature = "native-host-jobs")]
    let mode = if super::host_jobs::active() {
        if native_checkpoint_active() {
            return 0;
        }
        MicrotaskDrainMode::NativeHost
    } else {
        mode
    };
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
        MICROTASK_RUN_DEPTH.with(|depth| {
            depth.set(MicrotaskRunDepths {
                pump: 1,
                ..MicrotaskRunDepths::IDLE
            })
        });
        // The ordinary callback-timer phase stamps this even with no timers.
        // Keep nodeTiming.loopStart/eventLoopUtilization observable on beforeExit.
        if matches!(mode, MicrotaskDrainMode::EventLoop) {
            crate::perf_hook_slots::note_event_loop_start();
        }
        finish_gc_boundary();
        MICROTASK_RUN_DEPTH.with(|depth| depth.set(MicrotaskRunDepths::IDLE));
        bump(&MT_EMPTY_DRAIN_COUNT);
        return 0;
    }
    let async_box_ref_depth = u32::try_from(async_box_execution_ref_depth())
        .expect("microtask execution-ref depth overflow");
    let running_jobs = u32::try_from(RUNNING_JOBS.with(|jobs| jobs.borrow().len()))
        .expect("running job depth overflow");
    RUNNER_BASES.with(|bases| {
        bases.borrow_mut().push(RunnerBase {
            box_refs: async_box_ref_depth,
            jobs: running_jobs,
        })
    });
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

    if !native_mode(mode) {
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
    if native_mode(mode) {
        // The host owns collection policy. This validates the mutator phase only.
        crate::gc::gc_runtime_safepoint_poll();
    } else {
        crate::node_submodules::diagnostics_channel_drain_uncaught();

        if !poll_callback {
            finish_gc_boundary();
        }
    }

    RUNNER_BASES.with(|bases| {
        let base = bases
            .borrow_mut()
            .pop()
            .expect("microtask execution-ref boundary");
        debug_assert_eq!(async_box_execution_ref_depth(), base.box_refs as usize);
        debug_assert_eq!(
            RUNNING_JOBS.with(|jobs| jobs.borrow().len()),
            base.jobs as usize
        );
    });

    MICROTASK_RUN_DEPTH.with(|depth| {
        let mut current = depth.get();
        current.pump = current.pump.saturating_sub(1);
        depth.set(current);
    });

    ran
}

#[cfg(feature = "native-host-jobs")]
mod termination;
#[cfg(feature = "native-host-jobs")]
pub use termination::abandon_drains_after_termination;

mod empty;
#[cfg(test)]
mod job_error_tests;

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

    // A pump can run below a suspended App or await call. Live values
    // across those calls have rewritable roots even at the outermost drain.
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
    // A promise or queueMicrotask job threw: the drain goes on inside the
    // microtask queue, ahead of any tick.
    let mut resumes_jobs = false;
    if landed {
        // A job that threw while running in the active context (see
        // `enter_job_context`) left any `enterWith` entries there. Drop them
        // BEFORE the entered contexts unwind, so that when an enclosing job
        // did switch contexts its saved one is what the unwinding restores.
        let left_active = RUNNER_BASES.with(|bases| {
            let base = bases
                .borrow()
                .last()
                .expect("microtask execution-ref boundary")
                .jobs as usize;
            RUNNING_JOBS.with(|jobs| {
                jobs.borrow()
                    .get(base..)
                    .is_some_and(|frames| frames.iter().any(|frame| !frame.entered_context))
            })
        });
        if left_active {
            crate::async_context::clear_entries_left_by_job();
            crate::snap_census::job_exit();
        }
        restore_all_microtask_contexts();
        let in_tick = crate::builtins::restore_queued_microtask_contexts();
        // A microtask's callback threw and unwound here. Read the
        // exception, clear it, and reject the `next` promise of the
        // microtask that was running. The caller runs this recovery under
        // the next trap of the drain.
        let exc = crate::exception::pending_exception();
        crate::exception::js_clear_exception();
        let unwound_trap = INLINE_TRAP.with(|c| c.get());
        // `longjmp` bypasses Rust destructors and normal dispatch tails. Drain
        // exactly the activation references acquired since THIS (possibly
        // re-entrant) runner began; an enclosing activation is below the saved
        // depth and must remain owned when this runner returns.
        // Re-read the boundary from TLS after the non-local jump. A Rust local
        // held across a landing is not stable (#8937) — this function's frame
        // was abandoned by the longjmp; only TLS and memory behind `ran` are.
        let base = RUNNER_BASES.with(|bases| {
            *bases
                .borrow()
                .last()
                .expect("microtask execution-ref boundary")
        });
        // The frame above this runner's base is the job that threw; its
        // dispatch tail was jumped over. Put back the trap it found.
        let thrower = RUNNING_JOBS.with(|jobs| {
            let mut jobs = jobs.borrow_mut();
            let thrower = jobs.get(base.jobs as usize).copied();
            jobs.truncate(base.jobs as usize);
            thrower
        });
        resumes_jobs = thrower.is_some();
        if in_tick && thrower.is_none() {
            TICK_THROWS.with(|count| count.set(count.get().wrapping_add(1)));
        }
        INLINE_TRAP.with(|c| c.set(thrower.map_or(InlineTrap::empty(), |t| t.saved_trap)));
        unwind_async_box_execution_refs(base.box_refs as usize);
        let cur = thrower.map_or(std::ptr::null_mut(), |t| t.promise);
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
                if native_mode(mode) {
                    #[cfg(feature = "native-host-jobs")]
                    super::host_jobs::report_exception(
                        thrower.map_or(std::ptr::null(), |t| t.callback),
                        exc.value(),
                    );
                } else {
                    let ends_checkpoint = in_tick
                        && thrower.is_none()
                        && !reentrant
                        && crate::async_context::job_domain::current().is_none()
                        && matches!(
                            mode,
                            MicrotaskDrainMode::EventLoop
                                | MicrotaskDrainMode::BeforeExit
                                | MicrotaskDrainMode::MicrotasksOnly
                                | MicrotaskDrainMode::PollCallback
                        );
                    hold_checkpoint(ends_checkpoint);
                    crate::node_submodules::diagnostics::report_job_uncaught(
                        crate::node_submodules::diagnostics::UncaughtError::Caught(exc),
                    );
                }
                *ran += 1;
            }
        }
    }

    // Only the event loop's own checkpoint waits for the callback that releases
    // a held one; every other checkpoint follows a callback or has no event
    // loop to wait for.
    let mut held = checkpoint_held();
    if held && !landed && !matches!(mode, MicrotaskDrainMode::EventLoop) {
        hold_checkpoint(false);
        held = false;
    }

    // Cached profile flag — set once by mt_profile_register() above.
    // Reading the env var directly here was ~30 ns per microtask drain;
    // the atomic load is ~1 ns.
    let prof = mt_profile_enabled();
    let tls = PumpTls::resolve();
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
    //     by the same job. A running job frame has a callback exactly
    //     while a promise/queueMicrotask/async-step callback is executing;
    //     timer and nextTick callbacks don't set it, so their re-entries
    //     keep the macrotask-boundary ticks-first ordering.
    let ticks_allowed = !native_mode(mode) && !matches!(mode, MicrotaskDrainMode::PromiseJobsOnly);
    let mid_promise_job = callback_job_running();
    let esm_checkpoint = ticks_allowed && consume_esm_eval_checkpoint();
    if esm_checkpoint {
        crate::async_hook_slots::init_esm_evaluation_promise();
    }
    let mut esm_defer_tick_drain = if ticks_allowed {
        esm_checkpoint || resumes_jobs || (reentrant && mid_promise_job)
    } else {
        // PromiseJobsOnly never drains ticks; leave the one-shot ESM flag
        // for the first real checkpoint to consume.
        false
    };
    loop {
        if held {
            break;
        }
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
            let task = super::job_queue::pop_task(tls.queue());
            if let Some(t) = t0 {
                MT_TIME_NS_QUEUE.fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }

            match task {
                None => break,
                #[cfg(feature = "native-host-jobs")]
                Some(Task::Host(job)) => {
                    // C++ owns and traces captures; run must catch language exceptions locally.
                    job.run();
                    *ran += 1;
                }
                Some(Task::Promise(promise, value, is_fulfilled, task_context)) => {
                    count(prof, &MT_RUN_COUNT);
                    // The job's words move into its frame (a scanned root)
                    // before anything can collect; every read below that
                    // follows a call that can collect goes through the frame.
                    // `next` is the capability fixed when `.then()` ran.
                    let (callback, next) = unsafe {
                        let callback = if is_fulfilled {
                            (*promise).on_fulfilled
                        } else {
                            (*promise).on_rejected
                        };
                        (callback, (*promise).next)
                    };
                    // A Promise reaction executes as the child Promise
                    // returned by `.then()`, not as its parent. The parent
                    // owns the callback slot in Perry, but Node exposes the
                    // child's id/resource to before/after and
                    // executionAsyncResource(). Capture those child ids as
                    // plain values before user code can move the heap.
                    let (async_id, trigger_async_id) = if next.is_null() {
                        (0, 0)
                    } else {
                        unsafe { reaction_ids((*next).async_id, (*next).trigger_async_id) }
                    };
                    tls.begin_job(promise, callback, value, next, 0);
                    // Entering the job's context cannot collect: the words
                    // above stay valid until the first hook or call.
                    let entered = tls.enter_job_context(task_context);

                    // No callback registered → propagate the value/reason
                    // to the next promise without invoking anything.
                    if callback.is_null() {
                        before_reaction(async_id, trigger_async_id);
                        let w = tls.reread_frame(false);
                        if !w.next.is_null() {
                            if is_fulfilled {
                                js_promise_resolve(w.next, w.value);
                            } else {
                                js_promise_reject(w.next, w.value);
                            }
                        }
                        after_reaction(async_id);
                        let w = tls.reread_frame(false);
                        clear_promise_context(w.promise);
                        tls.exit_job_context(entered);
                        tls.end_job();
                        *ran += 1;
                        continue;
                    }

                    let t1 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    // Hooks only when one observes this job: the async-hook ids
                    // are 0 when none tracks promises, and v8 promise hooks
                    // have their one active word. Hooks can run JS, so the
                    // words are re-read from the frame after them.
                    let (callback, value) = if async_id != 0 || crate::v8::promise_hooks_active() {
                        before_reaction(async_id, trigger_async_id);
                        crate::v8::promise_hook_before(tls.job(|j| j.promise));
                        tls.job(|j| (j.callback, j.value))
                    } else {
                        (callback, value)
                    };
                    let result = crate::promise::host_calls::call1(
                        callback,
                        crate::closure::plain_call_receiver(),
                        value,
                    );
                    // The result is rooted in the frame across `after()`
                    // (which can run JS when hooks are active).
                    let mut w = tls.settle_frame(result, false);
                    if async_id != 0 || crate::v8::promise_hooks_active() {
                        crate::v8::promise_hook_after(w.promise);
                        after_reaction(async_id);
                        w = tls.reread_frame(false);
                    }
                    if let Some(t) = t1 {
                        MT_TIME_NS_CALLBACK
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }

                    let t2 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    if !w.next.is_null() {
                        propagate_callback_result(w.value, w.next);
                        // Propagation can collect: the promise word is re-read.
                        w = tls.reread_frame(false);
                    }
                    clear_promise_context(w.promise);
                    if let Some(t) = t2 {
                        MT_TIME_NS_RESOLVE
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    tls.exit_job_context(entered);
                    tls.end_job();
                    *ran += 1;
                }
                Some(Task::PromiseAll(mut state, value, is_fulfilled, task_context)) => {
                    count(prof, &MT_RUN_COUNT);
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
                    count(prof, &MT_RUN_COUNT);
                    // The frame roots the job from the pop on (see the
                    // Task::Promise arm).
                    let (async_id, trigger_async_id) = if next.is_null() {
                        (0, 0)
                    } else {
                        unsafe { reaction_ids((*next).async_id, (*next).trigger_async_id) }
                    };
                    tls.begin_job(std::ptr::null_mut(), callback, value, next, 0);
                    let entered = tls.enter_job_context(task_context);
                    before_reaction(async_id, trigger_async_id);
                    // Inline tasks are produced by `js_promise_resolved_then`
                    // (the `Promise.resolve(<primitive>).then(cb_f, cb_e)`
                    // fast path). We've already skipped allocating the
                    // source promise — now dispatch directly: invoke the
                    // stored callback, propagate the result to `next`.
                    if callback.is_null() {
                        let w = tls.reread_frame(false);
                        if !w.next.is_null() {
                            if is_fulfilled {
                                js_promise_resolve(w.next, w.value);
                            } else {
                                js_promise_reject(w.next, w.value);
                            }
                        }
                        after_reaction(async_id);
                        tls.exit_job_context(entered);
                        tls.end_job();
                        *ran += 1;
                        continue;
                    }
                    // The async `before` above ran only for a non-zero id.
                    let (callback, value, next) = if async_id != 0 {
                        tls.job(|j| (j.callback, j.value, j.next))
                    } else {
                        (callback, value, next)
                    };

                    // A throw from the callback lands with INLINE_TRAP naming
                    // `next`, which the landing rejects. The frame keeps the
                    // trap this job found (Issue #748: an enclosing
                    // `js_async_first_call` when the runner is re-entered from
                    // a non-transformed async closure's busy-wait).
                    tls.trap().set(InlineTrap {
                        trap_next: next,
                        current_step: 0,
                        box_activation: std::ptr::null_mut(),
                    });

                    let t1 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    let (callback, value) = if crate::v8::promise_hooks_active() {
                        crate::v8::promise_hook_before(next);
                        tls.job(|j| (j.callback, j.value))
                    } else {
                        (callback, value)
                    };
                    let result = crate::promise::host_calls::call1(
                        callback,
                        crate::closure::plain_call_receiver(),
                        value,
                    );
                    let observed_after = async_id != 0 || crate::v8::promise_hooks_active();
                    let mut w = tls.settle_frame(result, !observed_after);
                    if observed_after {
                        crate::v8::promise_hook_after(w.next);
                        after_reaction(async_id);
                        w = tls.reread_frame(true);
                    }
                    if let Some(t) = t1 {
                        MT_TIME_NS_CALLBACK
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    tls.trap().set(w.saved_trap);

                    let t2 = if prof {
                        Some(std::time::Instant::now())
                    } else {
                        None
                    };
                    if !w.next.is_null() {
                        propagate_callback_result(w.value, w.next);
                    }
                    if let Some(t) = t2 {
                        MT_TIME_NS_RESOLVE
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    tls.exit_job_context(entered);
                    tls.end_job();
                    *ran += 1;
                }
                Some(Task::Microtask {
                    callback,
                    context,
                    async_id,
                    trigger_async_id,
                    resource,
                }) => {
                    count(prof, &MT_RUN_COUNT);
                    // The frame roots the job from the pop on (see the
                    // Task::Promise arm); its token owns the job's async state
                    // until the destroy, as the queued entry's did.
                    tls.begin_job(
                        std::ptr::null_mut(),
                        callback,
                        resource,
                        std::ptr::null_mut(),
                        async_id,
                    );
                    let entered = tls.enter_job_context(context);
                    crate::async_hook_slots::before_scheduled(async_id, trigger_async_id, resource);
                    // `before` can run JS: the callback is read from the frame.
                    crate::promise::host_calls::call0(
                        tls.job(|j| j.callback),
                        crate::closure::plain_call_receiver(),
                    );
                    crate::async_hook_slots::after(async_id);
                    crate::async_hook_slots::destroy_scheduled(async_id);
                    tls.exit_job_context(entered);
                    tls.end_job();
                    *ran += 1;
                }
                Some(Task::Adopt {
                    inner,
                    outer,
                    context,
                    async_id,
                    trigger_async_id,
                }) => {
                    count(prof, &MT_RUN_COUNT);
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
                    super::assimilate::run_native_adoption_job(&outer_handle, &inner_handle);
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
                    // The frame roots the job from the pop on (see the
                    // Task::Promise arm), the token as the queued entry's.
                    tls.begin_job(
                        std::ptr::null_mut(),
                        step_closure,
                        value,
                        next,
                        step_async_id,
                    );
                    let (step_async_id, step_trigger_id) =
                        reaction_ids(step_async_id, step_trigger_id);
                    count(prof, &MT_RUN_COUNT);
                    // The popped Task's activation reference transfers to the
                    // running-reference stack until one of this arm's tails (or
                    // the setjmp recovery path) releases it.
                    if !box_activation.is_null() {
                        tls.push_box_ref(box_activation);
                    }
                    let entered = tls.enter_job_context(task_context);
                    // Direct dispatch of the async-step closure. Skips the
                    // then_v_arrow / then_e_arrow wrapper that would
                    // otherwise be invoked as the on_fulfilled / on_rejected
                    // callback — the wrapper just calls
                    // `__step(value, is_error)` which is exactly what we do
                    // here with two fewer indirections (closure alloc +
                    // closure call).
                    if step_closure.is_null() {
                        before_reaction(step_async_id, step_trigger_id);
                        let w = tls.reread_frame(false);
                        if !w.next.is_null() {
                            if is_error {
                                js_promise_reject(w.next, w.value);
                            } else {
                                js_promise_resolve(w.next, w.value);
                            }
                        }
                        after_reaction(step_async_id);
                        tls.exit_job_context(entered);
                        tls.end_job();
                        if !box_activation.is_null() {
                            tls.pop_box_ref(box_activation);
                        }
                        crate::r#box::release_async_box_activation(box_activation);
                        *ran += 1;
                        continue;
                    }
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
                    // `current_step` gates the `js_async_step_chain` /
                    // `js_async_step_done` reuse path: nested async-fn calls
                    // pass a DIFFERENT step closure → fail the gate → alloc
                    // their own next, so their settlement can't collapse onto
                    // the parent's.
                    //
                    // Issue #748: the frame keeps the INLINE_TRAP this job
                    // found and the tail restores it. The microtask runner
                    // can be called RE-ENTRANTLY from inside an outer
                    // async-step body — specifically when a non-transformed
                    // async closure's `await` busy-waits on
                    // `js_promise_run_microtasks()`. The outer body
                    // (e.g. a top-level async function's state machine
                    // closure) was entered via `js_async_first_call` which
                    // set INLINE_TRAP to `{trap_next: null, current_step:
                    // outer_step}`. Clearing it to empty after the inner
                    // dispatch would leak back to the outer body —
                    // `Expr::CurrentStepClosure` (lowered to
                    // `js_get_current_step_closure`) would return NULL after
                    // control returns from the busy-wait, and the outer's
                    // `AsyncStepChain` would queue a Task::AsyncStep with
                    // step=NULL, which only propagates the value to `next`
                    // without ever running the outer body's state-1 code.
                    // Nothing since the pop could collect: the popped words
                    // are the frame's.
                    tls.trap().set(InlineTrap {
                        trap_next: next,
                        current_step: step_closure as usize,
                        box_activation,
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
                    // arm above. Hooks run only when one observes the job (see
                    // the Task::Promise arm); they can run JS, so the words are
                    // then re-read from the frame.
                    let (step_closure, value) =
                        if step_async_id != 0 || crate::v8::promise_hooks_active() {
                            before_reaction(step_async_id, step_trigger_id);
                            crate::v8::promise_hook_before(tls.job(|j| j.next));
                            tls.job(|j| (j.callback, j.value))
                        } else {
                            (step_closure, value)
                        };
                    let result = call_async_step_direct(step_closure, value, is_error_bits);
                    let observed_after = step_async_id != 0 || crate::v8::promise_hooks_active();
                    let mut w = tls.settle_frame(result, !observed_after);
                    if let Some(t) = t1 {
                        MT_TIME_NS_CALLBACK
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    tls.trap().set(w.saved_trap);
                    if observed_after {
                        // #789: pair the `before()` above — fires the after
                        // hook and pops the execution-id stack using the
                        // captured id.
                        crate::v8::promise_hook_after(w.next);
                        after_reaction(step_async_id);
                        w = tls.reread_frame(true);
                    }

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
                    // here. `next` is a Promise, so a result naming it is
                    // that promise: the pointer comparison is the test.
                    if !w.next.is_null() {
                        let bits = w.value.to_bits();
                        let result_is_self_chain = (bits & crate::value::TAG_MASK)
                            == crate::value::POINTER_TAG
                            && (bits & crate::value::POINTER_MASK) as usize == w.next as usize;
                        if !result_is_self_chain {
                            // A step's catch wrapper is an abrupt completion,
                            // not a returned promise to adopt. Match the thunk
                            // runner's direct rejection forwarding.
                            super::async_step::forward_swallowed_rejection(w.value, w.next);
                            // Forwarding can resume a queued generator and
                            // collect: re-read both from the frame.
                            let w = tls.reread_frame(false);
                            propagate_callback_result(w.value, w.next);
                        }
                    }
                    if let Some(t) = t2 {
                        MT_TIME_NS_RESOLVE
                            .fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
                    }
                    tls.exit_job_context(entered);
                    tls.end_job();
                    if !box_activation.is_null() {
                        tls.pop_box_ref(box_activation);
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
        && !held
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
        && matches!(mode, MicrotaskDrainMode::AllowTimers)
        && !reentrant;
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
    #[cfg(feature = "native-host-jobs")]
    if super::host_jobs::active() {
        return crate::promise::host_calls::call2(
            step_closure,
            crate::closure::plain_call_receiver(),
            value,
            is_error_bits,
        );
    }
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
