//! Exception handling runtime for Perry.
//!
//! One transport on native targets (#7302, ehfree slices 2b and 1): every
//! handler is a landing pad that the personality finds, and nothing is
//! recorded when a handler is entered.
//!
//! * **Generated `try`/`catch`**: the frame's `landingpad` receives control
//!   (see `crate::eh`). Entering and leaving the protected region costs
//!   nothing: there is no handler stack and no savepoint.
//! * **Runtime traps** ([`trap`], behind [`catch_js_throw`],
//!   [`js_call_catching`], the drains and [`js_trap_call`]): runtime helpers
//!   that drive user JS from a Rust-owned context run it through the
//!   checked-in shim `ffi/perry_trap.ll`, an `invoke` of the body under a
//!   catch-all pad with Perry's personality — the same shape as a generated
//!   `try`.
//!
//! Every pad (generated or shim) first calls [`js_eh_pad_enter`] with its own
//! stack pointer, which pops the managed-stack entries of the frames the throw
//! abandoned (`marks`: each entry carries the address of the frame that owns
//! it). `js_throw` stores the value and raises (the single-phase walker, then
//! `_Unwind_RaiseException`, or `RaiseException` on Windows). When no handler
//! exists the raise returns `_URC_END_OF_STACK` without unwinding (Windows:
//! the unhandled-exception filter runs with the stack intact), and the
//! uncaught path runs on the intact stack.
//!
//! WASI uses standard wasm exception pads and frame-owned depth checkpoints.
//! Generated handlers and the runtime catch shim restore every managed prefix
//! before JS resumes. An outer command handler reports uncaught exceptions.

#[cfg(any(target_os = "wasi", all(test, not(windows))))]
pub(crate) mod wasm;

pub(crate) mod marks;
pub use marks::{caller_frame_mark, frame_mark};
mod native_call;
pub(crate) use native_call::catch_native_callback;
pub(crate) mod throw_leaf;
use throw_leaf::ThrowKind;
pub use throw_leaf::{
    Caught, CoreError, RootedCaught, rethrow_caught, throw_core, throw_open, throw_program_value,
};

struct ExceptionState {
    current_exception: f64,
    has_exception: bool,
    in_finally: bool,
    /// Set by [`hand_to_worker_base`] while its raise is in flight; the
    /// worker base trap clears it when it lands.
    #[cfg(not(target_os = "wasi"))]
    to_worker_base: bool,
    /// Debug builds: [`js_eh_pad_enter`] is running. A throw from inside it
    /// would land on half-restored stacks.
    #[cfg(debug_assertions)]
    in_pad_enter: bool,
}

impl ExceptionState {
    fn new() -> Self {
        Self {
            current_exception: 0.0,
            has_exception: false,
            in_finally: false,
            #[cfg(not(target_os = "wasi"))]
            to_worker_base: false,
            #[cfg(debug_assertions)]
            in_pad_enter: false,
        }
    }
}

crate::perry_thread_local! {
    static EXCEPTION_STATE: std::cell::UnsafeCell<ExceptionState> =
        std::cell::UnsafeCell::new(ExceptionState::new());
}

#[inline]
fn with_exception_state<R>(f: impl FnOnce(*mut ExceptionState) -> R) -> R {
    EXCEPTION_STATE.with(|c| f(c.get()))
}

// ---------------------------------------------------------------------------
// The landing pad's restore.
// ---------------------------------------------------------------------------

crate::cteval!(pure);
/// The first call of every landing pad, generated or the trap shim's:
/// `js_eh_pad_enter(llvm.stacksave(), handle_height)`. Pops, on every managed
/// stack, the entries pushed by frames the throw abandoned — those whose mark
/// lies below `sp`, the catching frame's stack pointer — and truncates the
/// runtime-handle stack to `handle_height`, the value the catching frame read
/// with [`js_eh_handle_height`] when it entered its handler scope (see
/// `marks`). Idempotent; runs no JS and allocates nothing.
///
/// A pad entered means the throw was caught, so the `throw_not_callable`
/// circuit breaker (#2780) resets here: valid JS that throws and catches a
/// non-callable many times must not trip the abort meant for runaway
/// *uncaught* throw loops.
#[unsafe(no_mangle)]
pub extern "C" fn js_eh_pad_enter(sp: *const u8, handle_height: u64) {
    #[cfg(debug_assertions)]
    with_exception_state(|s| unsafe { (*s).in_pad_enter = true });
    crate::closure::reset_throw_not_callable_counter();
    #[cfg(test)]
    if crate::native_payload::callback_sabotage("pad_enter") {
        #[cfg(debug_assertions)]
        with_exception_state(|s| unsafe { (*s).in_pad_enter = false });
        return;
    }
    marks::unwind_managed_stacks(sp as usize, handle_height as usize);
    #[cfg(debug_assertions)]
    with_exception_state(|s| unsafe { (*s).in_pad_enter = false });
}

crate::cteval!(pure);
/// The runtime-handle stack's height, read where a generated handler scope is
/// entered and in the trap shim before its `invoke`; the scope's pads pass it
/// back to [`js_eh_pad_enter`] (see `marks`). `u64` on
/// every target so the generated declaration has one shape.
#[unsafe(no_mangle)]
pub extern "C" fn js_eh_handle_height() -> u64 {
    crate::gc::runtime_handle_stack_len() as u64
}

pub type TrapBody = unsafe extern "C-unwind" fn(*mut core::ffi::c_void);

// Declared `extern "C"` (nounwind) on purpose: the shim never unwinds out —
// its pad catches every Perry throw. A `"C-unwind"` foreign declaration would
// give each call an unwind edge; rustc then plants a terminate pad on it in
// the panic=abort runtime, and that function's LSDA (rust_eh_personality,
// listing only the shim call) makes every OTHER call site in it a terminate
// site, so a throw passing through such a frame failed phase 1 with
// `_URC_FATAL_PHASE1_ERROR` (language/promise/promise-all-fast-arm, run_combinator).
unsafe extern "C" {
    /// The landing-pad shim (`src/ffi/perry_trap.ll`, compiled by build.rs):
    /// `invoke body(ctx)` under a catch-all pad with Perry's personality,
    /// whose first call is [`js_eh_pad_enter`]. Returns 0 when `body`
    /// returned and 1 when a JS throw landed in the pad. Nothing is ever
    /// returned into twice, so Rust callers need no setjmp discipline (#9305).
    fn perry_trap_call(body: TrapBody, ctx: *mut core::ffi::c_void) -> core::ffi::c_int;
    /// The same shim for the worker base trap ([`run_worker_body`]); its pad
    /// returns 2. The personality accepts only this frame while
    /// [`hand_to_worker_base`] carries an exception to the base.
    fn perry_trap_call_base(body: TrapBody, ctx: *mut core::ffi::c_void) -> core::ffi::c_int;
}

/// Function start of the worker base shim, for the personality's handoff
/// check (`crate::eh`, `crate::eh_windows`).
#[cfg(not(target_os = "wasi"))]
pub(crate) fn worker_base_shim_addr() -> usize {
    perry_trap_call_base as *const () as usize
}

/// True while [`hand_to_worker_base`] carries an exception to the worker's
/// base trap: the personality then refuses every handler but that one.
#[cfg(not(target_os = "wasi"))]
pub(crate) fn worker_base_handoff_pending() -> bool {
    with_exception_state(|s| unsafe { (*s).to_worker_base })
}

/// Run `body(ctx)` under a runtime trap. `true`: `body` returned. `false`: a
/// JS throw landed; the value is in the TLS exception slot, and every managed
/// stack is back where it was when the trap was entered.
///
/// Shadow-stack targets (and the runtime's own tests) also keep the shadow
/// frame depth here: compiled frames push shadow frames, and a shadow frame
/// is restored by the frame that holds its handle — for a trap, this frame.
///
/// The pad disarms the inherited-accessor receiver. A trap entered inside an
/// armed prototype read goes on with that read, so it gets its receiver back.
/// One copy: `trap_with` is compiled into every caller of [`trap`].
#[inline(never)]
unsafe fn trap_raw<const BASE: bool>(body: TrapBody, ctx: *mut core::ffi::c_void) -> bool {
    if crate::object::field_get_set::accessor_receiver_override_armed() {
        return trap_in_armed_read::<BASE>(body, ctx);
    }
    trap_shim::<BASE>(body, ctx)
}

#[cold]
#[inline(never)]
unsafe fn trap_in_armed_read<const BASE: bool>(
    body: TrapBody,
    ctx: *mut core::ffi::c_void,
) -> bool {
    use crate::object::field_get_set::{
        accessor_receiver_override_begin as begin, accessor_receiver_override_take as take,
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let armed = take().map(|receiver| {
        begin(receiver);
        scope.root_nanbox_f64(receiver)
    });
    let returned = trap_shim::<BASE>(body, ctx);
    if let (false, Some(receiver)) = (returned, armed) {
        begin(receiver.get_nanbox_f64());
    }
    returned
}

#[inline(never)]
unsafe fn trap_shim<const BASE: bool>(body: TrapBody, ctx: *mut core::ffi::c_void) -> bool {
    #[cfg(not(target_os = "wasi"))]
    {
        #[cfg(any(test, not(perry_native_stack_maps)))]
        let shadow = crate::gc::frame_root_savepoint();
        let rc = if BASE {
            perry_trap_call_base(body, ctx)
        } else {
            perry_trap_call(body, ctx)
        };
        #[cfg(any(test, not(perry_native_stack_maps)))]
        if rc != 0 {
            crate::gc::frame_root_restore(shadow);
        }
        rc == 0
    }
    #[cfg(target_os = "wasi")]
    {
        perry_trap_call(body, ctx) == 0
    }
}

/// Run `f` under a runtime trap.
///
/// `Some(r)`: `f` completed normally. `None`: a JS throw landed while `f` (or
/// JS it called into) was running. The thrown value is left in the TLS
/// exception slot (`js_get_exception`), not yet cleared.
///
/// A landing abandons the frames between the throw point and the shim
/// without running their cleanups (the runtime is panic=abort); the shim's
/// pad restores the runtime's own state ([`js_eh_pad_enter`]).
pub fn trap<R>(f: impl FnOnce() -> R) -> Option<R> {
    trap_with::<false, R, _>(f)
}

/// Run a callback fired from the event loop (a timer, frame, watcher or
/// child-process event) the way Node does: a throw out of `f` is raised as
/// `process` `'uncaughtException'` and the loop goes on. The uncaught path
/// runs under the next `trap`, so a throw out of that listener lands here
/// again; that throw ends the process (exit 7), so the loop runs at most twice.
pub(crate) fn with_uncaught_trap<F: FnOnce()>(f: F) {
    with_uncaught_trap_and(f, || ());
}

/// [`with_uncaught_trap`], with `left` run once `f` has returned or thrown and
/// before a listener hears of the throw. `left` runs no JS, but it may collect
/// (a `GcSuppressScope` runs an owed collection when it ends), so what it holds
/// is rooted.
pub(crate) fn with_uncaught_trap_and<F: FnOnce(), L: FnOnce()>(f: F, left: L) {
    let mut f = Some(f);
    let mut left = Some(left);
    loop {
        let completed = trap(|| {
            if let Some(f) = f.take() {
                f();
            } else {
                let exc = js_get_exception();
                js_clear_exception();
                crate::os_hook_slots::emit_process_uncaught_exception(exc);
            }
        });
        if let Some(left) = left.take() {
            left();
        }
        if completed.is_some() {
            break;
        }
    }
}

/// Evaluate the program's modules, for a program that reports their error and
/// goes on (codegen's `evaluates_under_trap`). A throw out of them abandons the
/// evaluation. When a listener takes it `main` goes on to the event loop, as
/// Node does; otherwise the process ends. A CommonJS entry reports at once, an
/// ES module entry through promise jobs (`async_module::report_entry_error`).
///
/// # Safety
/// `evaluate` is codegen's `ptrtoint` of an `extern "C-unwind" fn()`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_run_entry(evaluate: i64, esm: i32) {
    let evaluate: extern "C-unwind" fn() =
        unsafe { std::mem::transmute::<usize, _>(evaluate as usize) };
    if esm == 0 {
        with_uncaught_trap(evaluate);
    } else if trap(evaluate).is_none() {
        let error = js_get_exception();
        js_clear_exception();
        // A dependency that throws ends the evaluation before the entry marks
        // the checkpoint; the jobs it queued still run before its ticks.
        crate::promise::microtasks::js_mark_entry_module_esm();
        crate::async_module::report_entry_error(error, 4);
    }
}

fn trap_with<const BASE: bool, R, F: FnOnce() -> R>(f: F) -> Option<R> {
    struct Ctx<F, R> {
        f: Option<F>,
        ret: Option<R>,
    }
    unsafe extern "C-unwind" fn invoke<F: FnOnce() -> R, R>(raw: *mut core::ffi::c_void) {
        // SAFETY: `raw` is the `&mut Ctx` passed below, alive for the whole
        // shim call; the shim invokes us exactly once.
        let ctx = unsafe { &mut *(raw as *mut Ctx<F, R>) };
        let f = ctx.f.take().expect("trap shim invoked body twice");
        ctx.ret = Some(f());
    }
    let mut ctx: Ctx<F, R> = Ctx {
        f: Some(f),
        ret: None,
    };
    // SAFETY: the shim's frame stays alive while `f` runs; `ctx` outlives it.
    let returned = unsafe {
        trap_raw::<BASE>(
            invoke::<F, R>,
            &mut ctx as *mut Ctx<F, R> as *mut core::ffi::c_void,
        )
    };
    if returned {
        Some(
            ctx.ret
                .take()
                .expect("trap shim returned without a body result"),
        )
    } else {
        None
    }
}

/// C entry for runtime traps in other crates (perry-ext-http; they declare it
/// plain `extern "C"`, see `perry_trap_call`): run `body(ctx)` under a trap.
/// Returns 0 when `body` returned and 1 when a JS throw landed; the thrown
/// value is then in the exception slot (`js_get_exception`), not yet cleared.
///
/// # Safety
/// `body` must be safe to call with `ctx`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_trap_call(body: TrapBody, ctx: *mut core::ffi::c_void) -> i32 {
    i32::from(!trap_raw::<false>(body, ctx))
}

/// Take and clear the pending exception after a trap landed.
#[inline]
fn take_exception() -> f64 {
    let err = js_get_exception();
    js_clear_exception();
    err
}

/// Run `f` under a trap. `Ok(value)` on a normal return; `Err(exception_bits)`
/// — with the TLS exception slot cleared — if `f` threw.
pub fn catch_js_throw<R>(f: impl FnOnce() -> R) -> Result<R, f64> {
    catch_thrown(f).map_err(|caught| caught.value())
}

/// Run `f` under a trap. `Ok(value)` on a normal return; `Err(caught)` —
/// with the TLS exception slot cleared — if `f` threw. The typed form of
/// [`catch_js_throw`]: one of the two funnels that make a [`Caught`].
pub fn catch_thrown<R>(f: impl FnOnce() -> R) -> Result<R, Caught> {
    match trap(f) {
        Some(r) => Ok(r),
        None => Err(Caught::mint(take_exception())),
    }
}

/// Run `f` with `flag` set, and give `flag` its former value back when `f`
/// returns or throws. A drop guard would not do: a throw runs no Rust drop.
pub(crate) fn with_flag_set<R>(flag: &std::cell::Cell<bool>, f: impl FnOnce() -> R) -> R {
    let former = flag.replace(true);
    let result = catch_thrown(f);
    flag.set(former);
    result.unwrap_or_else(|caught| rethrow_caught(caught))
}

/// The pending exception (as [`js_get_exception`], without clearing it) as
/// a [`Caught`]: the other funnel that makes one.
pub fn pending_exception() -> Caught {
    Caught::mint(js_get_exception())
}

crate::perry_thread_local! {
    /// True while this thread's body runs under [`run_worker_body`]'s base
    /// trap.
    static IN_WORKER_BASE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Run a worker thread's whole body under one base trap. Everything the
/// worker leaves unhandled lands here: a throw no `try` catches, an uncaught
/// exception no `uncaughtException` listener takes (from a timer or a
/// listener), and an unhandled rejection. `Err(value)` is that exception. The
/// caller ends the worker; the process keeps running, as in Node.
pub fn run_worker_body<R>(f: impl FnOnce() -> R) -> Result<R, f64> {
    run_worker_body_caught(f).map_err(|caught| caught.value())
}

/// The typed worker base retains exception provenance when an execution
/// phase observes the value before handing it to an outer worker base.
pub fn run_worker_body_caught<R>(f: impl FnOnce() -> R) -> Result<R, Caught> {
    let outer = IN_WORKER_BASE.with(|d| d.replace(true));
    let outcome = trap_with::<true, R, _>(f);
    IN_WORKER_BASE.with(|d| d.set(outer));
    // A handoff ends here, at the base pad.
    #[cfg(not(target_os = "wasi"))]
    with_exception_state(|s| unsafe { (*s).to_worker_base = false });
    match outcome {
        Some(r) => Ok(r),
        None => {
            let caught = pending_exception();
            js_clear_exception();
            Err(caught)
        }
    }
}

/// On a worker thread, hand an uncaught exception to the worker's base trap
/// (see [`run_worker_body`]); this does not return. On any other thread it
/// returns and the caller ends the process.
/// Whether this thread runs its JS under a worker base trap
/// ([`run_worker_body`]): a `worker_threads` Worker or an embedded agent.
pub(crate) fn in_worker_base() -> bool {
    IN_WORKER_BASE.with(std::cell::Cell::get)
}

pub(crate) fn hand_to_worker_base(value: f64) {
    if !IN_WORKER_BASE.with(std::cell::Cell::get) {
        return;
    }
    #[cfg(not(target_os = "wasi"))]
    {
        // Like `js_throw`, but straight to the base trap: the handlers between
        // here and there belong to drains (microtasks, timers, rejection
        // listeners) that would report the exception again or swallow it, or
        // to JS `try`s that must not see it. The flag makes the personality
        // refuse every pad but the base shim's (`perry_trap_call_base`), whose
        // pad restores the managed stacks like any other.
        with_exception_state(|s| unsafe {
            crate::gc::runtime_store_root_nanbox_f64_raw_slot(
                &raw mut (*s).current_exception,
                value,
            );
            (*s).has_exception = true;
            (*s).in_finally = false;
            (*s).to_worker_base = true;
        });
        // The single-phase transport applies the personality's handoff rule
        // (only the base shim's pad), so it carries this throw too; it falls
        // back to the system unwinder exactly as `js_throw` does.
        crate::eh::try_fast_transport();
        let reason = crate::eh::raise_perry_exception();
        eprintln!("perry: FATAL: worker base handoff found no base trap (reason={reason})");
        std::process::abort();
    }
}

/// An 'uncaughtException' listener threw `value`: Node does not report it to
/// the listeners again; it prints it and exits with 7, without `exit`
/// listeners. A worker's base trap takes it like any uncaught exception.
pub(crate) fn exit_on_uncaught_listener_throw(value: f64) -> ! {
    hand_to_worker_base(value);
    print_uncaught(value);
    crate::process::exit_without_exit_listeners(7)
}

/// Run one callback of a host event: a signal, a datagram, a message of a
/// Worker. An error it throws is an uncaught exception, as Node reports one
/// out of a callback of its event loop, and `None` is returned; the caller goes
/// on with its next event.
///
/// A throw skips the frames `callback` entered, so it holds the call and no
/// Rust value that owns memory.
pub fn run_host_callback<R>(callback: impl FnOnce() -> R) -> Option<R> {
    let result = trap(callback);
    if result.is_none() {
        let error = js_get_exception();
        js_clear_exception();
        crate::os_hook_slots::emit_process_uncaught_exception(error);
    }
    result
}

/// End this thread's JS for an uncaught exception: a worker's base trap
/// takes it, and anywhere else the process ends as [`exit_uncaught`] ends it.
pub(crate) fn exit_on_uncaught(value: f64) -> ! {
    hand_to_worker_base(value);
    exit_uncaught(value)
}

/// The end for an error that an async hook threw: Node prints it first and then
/// calls `process.exit(1)`, so the `exit` listeners run after the report.
pub(crate) fn exit_on_hook_error(value: f64) -> ! {
    hand_to_worker_base(value);
    print_uncaught(value);
    crate::process::exit_after_current_thread_collection_teardown(1)
}

/// Invoke `f` — which may call into user JS and `js_throw` — inside a trap,
/// catching any JS exception. Returns `Ok(value)` on a normal return, or
/// `Err(exception_bits)` if `f` threw. The catch is the trap shim's landing
/// pad (see [`trap`]), whose frame stays alive while `f` runs, so the throw
/// unwinds only up to there — NOT past the Rust caller's frame.
///
/// Runtime helpers that drive user JS from a Rust-owned microtask/timer
/// context (e.g. a Web Streams `pull` callback) use this so a throwing
/// callback errors the relevant object per spec instead of unwinding past
/// their frames — skipping cleanup and corrupting state. Mirrors
/// `combinators::combinator_catch_js`.
pub fn js_call_catching(f: impl FnOnce() -> f64) -> Result<f64, f64> {
    catch_js_throw(f)
}

/// The uncaught path, on an intact stack: Node's `exit` listeners run first
/// (with code 1, BEFORE the report, #9403 — verified against node 26.5.1
/// with the two streams separated), then the report, then exit with the
/// status the listeners may have rewritten via `process.exitCode`.
///
/// The process ends the way `process.exit()` and an unhandled rejection end
/// it: no `atexit` handlers and no C++ static destructors. Those run while
/// the program's other threads still run (audio, rendering, a VM's JIT
/// threads on Android). An Android app logged a SIGSEGV after the report in
/// 2 of 3 runs; that the handlers cause it is suspected, not confirmed.
fn exit_uncaught(value: f64) -> ! {
    let status = crate::process::run_fatal_exit_sequence(1);
    print_uncaught(value);
    emit_uncaught_backtrace();
    crate::fs::perform_parked_at_exit();
    if crate::agent_state::active() {
        crate::agent_state::end_agent_here(status);
        crate::agent_state::terminate_agent(
            status,
            crate::agent_state::PERRY_AGENT_FATAL_RUNTIME,
            "uncaught exception off the agent's thread",
        );
    }
    // `exit` flushed these on its way out: Rust's buffered stdout (a
    // `process.stdout.write` tail with no newline) and C stdio (a native
    // library's `printf`). Flush them here so only the handlers are skipped.
    {
        use std::io::Write;
        let _ = crate::agent_state::stdio::stdout().flush();
        let _ = crate::agent_state::stdio::stderr().flush();
    }
    #[cfg(unix)]
    unsafe {
        libc::fflush(std::ptr::null_mut());
    }
    crate::process::exit_after_current_thread_collection_teardown(status)
}

/// `PERRY_TRACE_THROW=1`: report every thrown value and the native call chain
/// at `js_throw` time, before any transport, so an error that is swallowed,
/// rethrown, or reaches the uncaught path is visible at its origin. Parsed by
/// value and read once; with the knob off a throw pays one cached load.
fn trace_throw_enabled() -> bool {
    static TRACE_THROW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *crate::once_init::get_or_init(&TRACE_THROW, || {
        matches!(
            std::env::var("PERRY_TRACE_THROW").ok().as_deref(),
            Some("1") | Some("on") | Some("true")
        )
    })
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn trace_throw(value: f64, kind: ThrowKind) {
    eprintln!("[trace-throw] thrown value:");
    print_uncaught(value);
    let mut ips = [0usize; crate::error::MAX_CAPTURED_FRAMES];
    let n = crate::error::capture_ips(&mut ips);
    eprintln!(
        "[trace-throw] throw site ({}), innermost first: {}",
        kind.label(),
        crate::error::describe_chain(&ips[..n], n)
    );
}

crate::cteval!(pure);
/// Throw an exception with the given value
///
/// `C-unwind` is required for the landingpad transport: when the fast walker
/// declines (notably across separately loaded provider/app images), the system
/// unwinder must be allowed to leave this Rust ABI boundary and reach the
/// generated frame's handler. Plain `extern "C"` installs an aborting guard at
/// the function boundary and turns a catchable JS throw into
/// `panic_cannot_unwind` before the landing pad can run.
///
/// This is the entry point of compiled code (a program `throw` statement).
/// Runtime Rust code throws through the typed leaves instead
/// ([`throw_core`], [`rethrow_caught`], [`throw_program_value`],
/// [`throw_open`]).
#[unsafe(no_mangle)]
extern "C-unwind" fn js_throw(value: f64) -> ! {
    raise_thrown(value, ThrowKind::Compiled)
}

/// Exercise the compiled-code throw entry in runtime unit fixtures.
#[cfg(test)]
pub(crate) fn test_throw(value: f64) -> ! {
    js_throw(value)
}

crate::cteval!(pure);
/// A `throw` whose handler is a scope of the throwing function itself: the
/// generated code makes the value pending here, restores the managed stacks
/// (`js_eh_pad_enter`, as the scope's landing pad does) and branches to the
/// block that pad continues at. No frame is abandoned, so nothing is
/// transported; everything else a throw does happens exactly as in
/// [`raise_thrown`].
#[unsafe(no_mangle)]
pub extern "C" fn js_throw_local(value: f64) {
    set_thrown(value, ThrowKind::Compiled);
}

/// Make `value` the pending exception of this thread: the part of a throw
/// that does not depend on where its handler is.
#[inline]
fn set_thrown(value: f64, kind: ThrowKind) {
    // The throws premise of the generated GC-effects table: a collection never
    // unwinds. Throw path only (see `forbid_throw_in_collection`).
    crate::gc::allocation_pacing::forbid_throw_in_collection();
    with_exception_state(|s| unsafe {
        #[cfg(debug_assertions)]
        if (*s).in_pad_enter {
            eprintln!("perry: FATAL: js_throw while a landing pad restores the managed stacks");
            std::process::abort();
        }
        crate::gc::runtime_store_root_nanbox_f64_raw_slot(&raw mut (*s).current_exception, value);
        (*s).has_exception = true;
        if (*s).in_finally {
            eprintln!("Cannot throw during finally block");
            std::process::abort();
        }
    });
    if trace_throw_enabled() {
        trace_throw(value, kind);
    }
}

/// The one raise behind `js_throw` and the four typed leaves: store the
/// value and transport it to the handler.
#[inline(never)]
fn raise_thrown(value: f64, kind: ThrowKind) -> ! {
    set_thrown(value, kind);
    #[cfg(target_os = "wasi")]
    crate::eh::raise_wasm_exception();
    #[cfg(not(target_os = "wasi"))]
    {
        // First throw of the process: prove the unwinder can step runtime
        // frames. A runtime built without forced unwind tables would end
        // every cross-helper throw's search early, and that must not read as
        // an uncaught exception. Windows needs no check — MSVC x64 unwind
        // tables are mandatory for all functions.
        #[cfg(not(windows))]
        crate::eh::verify_unwind_tables_once();
        #[cfg(windows)]
        crate::eh::install_uncaught_filter_once();
        // Single-phase transport (every native target): walk to the handler
        // frame and install its register context directly. Never returns on
        // success. Declines (no handler, undecodable frame, disabled, or
        // verification mode) fall through to the two-phase raise below.
        crate::eh::try_fast_transport();
        let reason = crate::eh::raise_perry_exception();
        // Itanium: phase 1 found no pad anywhere, and the raise returned
        // without unwinding. The stack is intact, so exit listeners and the
        // backtrace behave as before. Classified by the personality's
        // verdicts, not by `reason`: some libgcc builds return garbage from
        // `_Unwind_RaiseException` (see `eh::raise_found_no_handler`).
        // (Windows reaches its uncaught path in the unhandled-exception
        // filter, before RaiseException returns.)
        #[cfg(not(windows))]
        if crate::eh::raise_found_no_handler() {
            crate::eh::diagnose_end_of_stack(reason);
            exit_uncaught(value)
        }
        eprintln!(
            "perry: FATAL: exception transport failed (reason={reason}). The runtime or an \
             intermediate object was built without unwind tables, or an unwinder returned \
             a throw it had accepted."
        );
        print_uncaught(value);
        emit_uncaught_backtrace();
        std::process::abort();
    }
}

/// The Windows uncaught path: the unhandled-exception filter
/// (`crate::eh_windows`) calls this for a Perry throw no frame accepted,
/// with the stack still intact.
#[cfg(windows)]
pub(crate) fn exit_uncaught_pending() -> ! {
    exit_uncaught(js_get_exception())
}

/// Get the current exception value
#[unsafe(no_mangle)]
pub extern "C" fn js_get_exception() -> f64 {
    with_exception_state(|s| unsafe { (*s).current_exception })
}

/// Check if there's an active exception
#[unsafe(no_mangle)]
pub extern "C" fn js_has_exception() -> i32 {
    with_exception_state(|s| unsafe { if (*s).has_exception { 1 } else { 0 } })
}

/// Clear the current exception
#[unsafe(no_mangle)]
pub extern "C" fn js_clear_exception() {
    with_exception_state(|s| unsafe {
        (*s).has_exception = false;
        crate::gc::runtime_store_root_nanbox_f64_raw_slot(&raw mut (*s).current_exception, 0.0);
    });
}

crate::cteval!(pure);
/// A `catch` clause's entry: take the pending exception and clear it.
/// Lexical handlers require no registration to pop.
#[unsafe(no_mangle)]
pub extern "C" fn js_catch_enter() -> f64 {
    take_exception()
}

/// Read a StringHeader into an owned Rust String (empty on null/garbage).
pub(crate) unsafe fn string_header_to_string(ptr: *const crate::string::StringHeader) -> String {
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return String::new();
    }
    let len = (*ptr).byte_len as usize;
    // Guard against corrupt lengths — StringHeader lengths above ~1GB
    // indicate a stale/bogus pointer (e.g. misread via a wrong tag).
    if len > 1 << 30 {
        return String::new();
    }
    let bytes_ptr = (ptr as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
    std::str::from_utf8(std::slice::from_raw_parts(bytes_ptr, len))
        .unwrap_or("?")
        .to_string()
}

/// Emit a symbolicated native backtrace for an UNCAUGHT throw, behind
/// `PERRY_UNCAUGHT_BACKTRACE=1` (#7803 tooling).
///
/// # Why this exists
///
/// A #7154-class rooting bug surfaces as an uncaught `TypeError` in a function
/// that is nowhere near the code that lost the value, and the JS-level `stack`
/// this path already prints reads `at <anonymous>` — one frame, no name. The
/// native stack, in contrast, names every compiled JS frame: `--debug-symbols`
/// keeps 1726 `_perry_fn_*` / `_perry_closure_*` symbols in the corpus binary,
/// so `backtrace_symbols_fd` resolves the whole chain through `dladdr`.
///
/// The obvious alternative — run the failing binary under a debugger and break
/// on the throw helper — was tried first for #7803 and is NOT equivalent: the
/// failure is intermittent, and under `lldb` the same seeds that fail natively
/// pass. An instrument that only works when the bug does not reproduce is not
/// an instrument. This one runs in the ordinary process, so it observes the
/// run that actually fails.
///
/// Off by default and read once per uncaught throw, i.e. at most once per
/// process, on a path that is already about to `exit(1)`.
///
/// Parsed by VALUE, not by presence: `PERRY_GC_DIAG` was `var_os(..).is_some()`
/// for long enough that `PERRY_GC_DIAG=0` ENABLED diagnostics and silently
/// collapsed one arm of an A/B (ZOD-NOTES §3, fixed in #7993). A new knob does
/// not get to repeat that.
fn emit_uncaught_backtrace() {
    // glibc-only pair; musl has no `backtrace`, so this block must not be
    // selected there (E0425 at release time on the musl leg).
    #[cfg(all(
        unix,
        any(target_os = "macos", all(target_os = "linux", target_env = "gnu"))
    ))]
    {
        let on = cfg!(perry_diagnostics)
            && matches!(
                std::env::var("PERRY_UNCAUGHT_BACKTRACE").ok().as_deref(),
                Some("1") | Some("on") | Some("true")
            );
        if !on {
            return;
        }
        const MAX_FRAMES: usize = 96;
        let mut frames = [std::ptr::null_mut::<libc::c_void>(); MAX_FRAMES];
        eprintln!("--- native backtrace at the uncaught throw ---");
        // SAFETY: `backtrace` / `backtrace_symbols_fd` are the async-signal-safe
        // pair — `_fd` writes to the descriptor directly and does not allocate.
        // Same call shape as `arena::quarantine::emit_native_backtrace`.
        unsafe {
            let n = libc::backtrace(frames.as_mut_ptr(), MAX_FRAMES as libc::c_int);
            if n > 0 {
                libc::backtrace_symbols_fd(frames.as_ptr(), n, 2);
            }
        }
        eprintln!("--- end native backtrace ---");
    }
}

/// Render the line `print_uncaught` emits for a native `ErrorHeader`.
///
/// Extracted so the ORDER of the reads is testable, which is the whole point
/// of this function existing (#9486). Node formats an uncaught throw as
/// `<Name>: <message>` followed by the frames and no `Uncaught exception:`
/// prefix (#616), and `Error.stack` already starts with that head, so the
/// stack IS the report; the head is rebuilt only when there is no stack.
///
/// # Every read off `eh` happens BEFORE the stack is materialised
///
/// `js_error_get_stack` allocates: the string is built on first read, not at
/// construction. That allocation is a GC point, and an evacuating scavenge
/// moves the error out from under `eh`, a plain Rust local, so afterwards it
/// names from-space. The stack already carries Node's `Name [CODE]: message`
/// head for an internal error.
pub(crate) unsafe fn uncaught_native_error_report(eh: *mut crate::error::ErrorHeader) -> String {
    let name_str = string_header_to_string((*eh).name);
    let msg_str = string_header_to_string((*eh).message);
    // Nothing may read `eh` past this line.
    let stack_str = string_header_to_string(crate::error::js_error_get_stack(eh));

    let name_display = if name_str.is_empty() {
        "Error"
    } else {
        &name_str
    };
    if !stack_str.is_empty() {
        stack_str
    } else if msg_str.is_empty() {
        name_display.to_string()
    } else {
        format!("{name_display}: {msg_str}")
    }
}

/// The text of a thrown object's `message` or `stack`.
fn uncaught_member_text(value: f64) -> String {
    let text = crate::value::js_jsvalue_to_string(crate::builtins::key_as_text(value));
    unsafe { string_header_to_string(text) }
}

/// Best-effort display of a thrown value for uncaught-exception reporting.
/// Matches Node semantics roughly: Errors print `name: message` + stack,
/// regular objects probe for `.message`/`.stack`, everything else goes
/// through the generic `js_jsvalue_to_string` (which handles strings,
/// numbers, booleans, arrays, user `[Symbol.toPrimitive]`, etc.).
pub(crate) fn print_uncaught(value: f64) {
    use crate::object_value_doors::object_door;
    if let Some(print) = object_door!(PRINT_UNCAUGHT, print_uncaught_value) {
        print(value);
    }
}

/// The body of [`print_uncaught`].
pub(crate) fn print_uncaught_value(value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(crate::builtins::key_as_text(value));
    let bits = value.get_nanbox_u64();
    let top16 = bits >> 48;

    if top16 == 0x7FFD {
        let ptr = (bits & 0x0000_FFFF_FFFF_FFFF) as usize;
        if ptr >= 0x10000 {
            // #8113: both discriminators come from the GC header / ShapeId
            // descriptor now. Offset 0 is `class_id`, so the old raw
            // `*(ptr as *const u32)` read would classify the second class a
            // program declares (`class_id == 2 == OBJECT_TYPE_ERROR`) as an
            // Error and print `name`/`message`/`stack` out of its field slots.
            if unsafe { crate::error::ptr_is_native_error(ptr) } {
                crate::agent_eprintln!("{}", unsafe {
                    uncaught_native_error_report(ptr as *mut crate::error::ErrorHeader)
                });
                return;
            }
            if unsafe {
                crate::object::object_is_regular(ptr as *const crate::object::ObjectHeader)
            } {
                // Probe for `.message` and `.stack` properties the way
                // Node does for thrown non-Error objects. Users commonly
                // throw custom error shapes like `{ message, stack }` or
                // user-class instances that carry those fields.
                let member = |key: &[u8]| {
                    let key = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
                    let object = (value.get_nanbox_u64() & 0x0000_FFFF_FFFF_FFFF) as usize;
                    scope.root_nanbox_f64(crate::object::js_object_get_field_by_name_f64(
                        object as *const crate::object::ObjectHeader,
                        key,
                    ))
                };
                let msg_val = member(b"message");
                let stack_val = member(b"stack");
                let msg_str = uncaught_member_text(msg_val.get_nanbox_f64());
                if !msg_str.is_empty() && msg_str != "undefined" {
                    crate::agent_eprintln!("Uncaught exception: {}", msg_str);
                } else {
                    let obj_str_ptr = crate::value::js_jsvalue_to_string(value.get_nanbox_f64());
                    let obj_str = unsafe { string_header_to_string(obj_str_ptr) };
                    if obj_str.is_empty() || obj_str == "[object Object]" {
                        crate::agent_eprintln!(
                            "Uncaught exception: [object] (bits=0x{:016X})",
                            bits
                        );
                    } else {
                        crate::agent_eprintln!("Uncaught exception: {}", obj_str);
                    }
                }
                let stack_str = uncaught_member_text(stack_val.get_nanbox_f64());
                if !stack_str.is_empty() && stack_str != "undefined" {
                    crate::agent_eprintln!("{}", stack_str);
                }
                return;
            }
            // Fall through to generic stringify for arrays, promises,
            // bigints, maps, etc. — js_jsvalue_to_string handles them all.
        }
    }

    let s_ptr = crate::value::js_jsvalue_to_string(value.get_nanbox_f64());
    let s = unsafe { string_header_to_string(s_ptr) };
    if s.is_empty() {
        crate::agent_eprintln!("Uncaught exception: (bits=0x{:016X})", bits);
    } else {
        crate::agent_eprintln!("Uncaught exception: {}", s);
    }
}

/// GC root scanner: mark the current exception value
pub fn scan_exception_roots(mark: &mut dyn FnMut(f64)) {
    let mut visitor = crate::gc::RuntimeRootVisitor::for_copy(mark);
    scan_exception_roots_mut(&mut visitor);
}

pub fn scan_exception_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    with_exception_state(|s| unsafe {
        if (*s).has_exception {
            visitor.visit_nanbox_f64_raw_slot(&raw mut (*s).current_exception);
        }
    });
}

#[cfg(test)]
pub(crate) fn test_set_exception(value: f64) {
    with_exception_state(|s| unsafe {
        crate::gc::runtime_store_root_nanbox_f64_raw_slot(&raw mut (*s).current_exception, value);
        (*s).has_exception = true;
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gc::{
        RuntimeHandleScope, js_shadow_frame_pop, js_shadow_frame_push, js_shadow_slot_set,
        shadow_stack_depth,
    };

    /// A trap restores the shadow stack it was entered with: the frames
    /// pushed by the abandoned callees are dropped before any later GC scans
    /// roots (#1830). All assertions are relative to the entry state, so
    /// this is robust under `--test-threads=1` (shared TLS).
    #[test]
    fn a_trap_landing_restores_shadow_stack_across_unwound_frames() {
        let base_depth = shadow_stack_depth();
        let run_frame = js_shadow_frame_push(1);
        js_shadow_slot_set(0, 0x7FFD_0000_0000_0001);
        let depth_at_try = shadow_stack_depth();
        let r: Result<(), f64> = catch_js_throw(|| {
            let _f1 = js_shadow_frame_push(1);
            js_shadow_slot_set(0, 0x7FFD_0000_0000_00A1);
            let _f2 = js_shadow_frame_push(2);
            js_shadow_slot_set(0, 0x7FFD_0000_0000_00B1);
            assert_eq!(shadow_stack_depth(), depth_at_try + 2);
            test_throw(1.0)
        });
        assert_eq!(r, Err(1.0));
        assert_eq!(
            shadow_stack_depth(),
            depth_at_try,
            "the landing dropped the orphaned callee frames"
        );
        js_shadow_frame_pop(run_frame);
        assert_eq!(shadow_stack_depth(), base_depth);
    }

    /// The pad's restore rolls the runtime handle stack back to the scopes
    /// that are still live: the trap frame's own scope keeps its handle, the
    /// abandoned frames' handles are gone.
    // Real handle scopes exist only where the collector does not scan the stack.
    #[cfg(target_arch = "wasm32")]
    #[test]
    fn a_pad_restores_runtime_handles_across_unwound_frames() {
        #[inline(never)]
        fn abandoned() -> ! {
            let scope = RuntimeHandleScope::new();
            let _orphaned = scope.root_nanbox_f64(f64::from_bits(0x7FFD_0000_0000_00A1));
            std::mem::forget(scope);
            test_throw(3.0)
        }
        let base_handles = RuntimeHandleScope::active_len_for_tests();
        let scope = RuntimeHandleScope::new();
        let _live = scope.root_nanbox_f64(f64::from_bits(0x7FFD_0000_0000_00B1));
        let r: Result<(), f64> = catch_js_throw(|| abandoned());
        assert_eq!(r, Err(3.0));
        assert_eq!(RuntimeHandleScope::active_len_for_tests(), base_handles + 1);
        drop(scope);
        assert_eq!(RuntimeHandleScope::active_len_for_tests(), base_handles);
    }

    /// PR #10564 review finding: a bare save/call/restore pair — no RAII
    /// guard — around a call that throws (the Temporal/Intl subclass
    /// `super()` bridges). The restore statement textually follows the call,
    /// so no transport ever reaches it once the call throws; the sites root the
    /// previous value as a new.target save and the pad restores it.
    #[test]
    fn a_bare_save_call_restore_site_is_made_exception_safe_by_the_pad() {
        let base_nt = crate::object::js_new_target_get().to_bits();
        let outcome: Result<(), f64> = catch_js_throw(|| {
            let inner: Result<(), f64> = catch_js_throw(|| {
                let scope = crate::gc::RuntimeHandleScope::new();
                let _save = scope.root_new_target_save(crate::object::js_new_target_set(22.0));
                test_throw(99.0)
            });
            assert_eq!(inner, Err(99.0));
            assert_eq!(
                crate::object::js_new_target_get().to_bits(),
                base_nt,
                "the pad of the trap around the bare site must have restored new.target"
            );
        });
        assert_eq!(outcome, Ok(()));
        assert_eq!(crate::object::js_new_target_get().to_bits(), base_nt);
    }

    /// The trap transport round-trips a throw: a real `js_throw` raises from
    /// inside the protected body and lands in the shim's pad (setjmp
    /// trampoline on WASI); the Rust caller observes a single-return call and
    /// `None`, and can trap again at once.
    #[test]
    fn trap_catches_a_real_throw_and_traps_again() {
        assert_eq!(trap(|| 7), Some(7));
        let landed = trap(|| -> i32 { test_throw(42.0) });
        assert!(landed.is_none(), "throw must land in the trap");
        assert_eq!(js_get_exception(), 42.0);
        js_clear_exception();
        assert_eq!(trap(|| 8), Some(8));
    }

    /// `with_flag_set`: the flag has its former value after a return and
    /// after a throw, and the throw goes on.
    #[test]
    fn a_flag_is_reset_when_the_body_throws() {
        let flag = std::cell::Cell::new(false);
        assert!(with_flag_set(&flag, || flag.get()));
        assert!(!flag.get());
        let thrown: Result<(), f64> = catch_js_throw(|| with_flag_set(&flag, || test_throw(7.5)));
        assert_eq!(thrown, Err(7.5));
        assert!(!flag.get());
    }

    /// `catch_js_throw`: Err with the TLS exception cleared.
    #[test]
    fn catch_js_throw_err_clears_exception() {
        assert_eq!(catch_js_throw(|| 3usize), Ok(3));
        let r: Result<usize, f64> = catch_js_throw(|| test_throw(7.5));
        assert_eq!(r, Err(7.5));
        assert_eq!(js_has_exception(), 0);
        assert_eq!(catch_js_throw(|| 1u8), Ok(1));
    }

    /// Nested traps land innermost first; the outer trap still works after
    /// the inner one returned.
    #[test]
    fn nested_trampoline_arms_unwind_innermost_first() {
        let outcome = catch_js_throw(|| {
            let inner: Result<u8, f64> = catch_js_throw(|| test_throw(1.0));
            assert_eq!(inner, Err(1.0));
            test_throw(2.0)
        });
        assert_eq!(outcome, Err(2.0));
    }

    /// A throw from deep inside a trap's body (hundreds of Rust frames, each
    /// holding a list of handles) lands in that trap's pad, and the pad rolls
    /// the handle stack back to the trap's entry.
    #[test]
    fn a_throw_at_depth_lands_in_the_trap_pad() {
        #[inline(never)]
        fn descend(n: usize, scope: &RuntimeHandleScope) -> usize {
            // A list of handles has an entry on the handle stack on every target.
            let _h = scope.root_nanbox_f64_slice(&[n as f64]);
            if n == 0 {
                test_throw(13.0)
            }
            std::hint::black_box(descend(n - 1, scope)) + 1
        }
        let base_handles = RuntimeHandleScope::active_len_for_tests();
        let r = catch_js_throw(|| {
            let scope = RuntimeHandleScope::new();
            descend(400, &scope)
        });
        assert_eq!(r, Err(13.0));
        assert_eq!(RuntimeHandleScope::active_len_for_tests(), base_handles);
    }

    /// The C entry other crates use: 0 when the body returns, 1 with the
    /// exception left in the slot when it throws.
    #[test]
    fn js_trap_call_reports_both_outcomes() {
        unsafe extern "C-unwind" fn ok(ctx: *mut core::ffi::c_void) {
            *ctx.cast::<i32>() = 9;
        }
        unsafe extern "C-unwind" fn throws(_ctx: *mut core::ffi::c_void) {
            test_throw(6.5)
        }
        let mut out = 0i32;
        assert_eq!(unsafe { js_trap_call(ok, (&raw mut out).cast()) }, 0);
        assert_eq!(out, 9);
        assert_eq!(unsafe { js_trap_call(throws, std::ptr::null_mut()) }, 1);
        assert_eq!(js_get_exception(), 6.5);
        js_clear_exception();
    }

    /// `hand_to_worker_base` passes every handler between the throw and the
    /// worker's base trap, runtime traps included, and lands at the base.
    #[test]
    #[cfg(not(target_os = "wasi"))]
    fn worker_base_handoff_skips_inner_traps() {
        let mut inner_landed = false;
        let r = run_worker_body(|| {
            let inner = catch_js_throw(|| {
                let deeper: Result<u8, f64> = catch_js_throw(|| {
                    hand_to_worker_base(21.0);
                    0
                });
                // Never reached: the handoff skips this trap's pad.
                inner_landed = deeper.is_err();
                0u8
            });
            inner_landed |= inner.is_err();
            1u8
        });
        assert_eq!(r, Err(21.0));
        assert!(!inner_landed);
        assert!(!worker_base_handoff_pending());
        // An ordinary throw afterwards lands in the innermost trap again.
        assert_eq!(catch_js_throw(|| -> u8 { test_throw(2.0) }), Err(2.0));
    }

    /// The owned walker recognizes the shim as a Perry handler, so a
    /// throw into a runtime trap takes the single-phase transport instead of
    /// falling back (or worse, skipping the shim for an outer pad).
    #[test]
    #[cfg(any(
        all(target_arch = "aarch64", target_os = "macos"),
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "windows", target_arch = "x86_64")
    ))]
    fn the_fast_walker_carries_a_throw_into_a_trap() {
        #[cfg(target_os = "windows")]
        use crate::eh as transport;
        #[cfg(not(target_os = "windows"))]
        use crate::eh_walker as transport;
        use std::sync::atomic::Ordering::Relaxed;
        // Warm the walker's caches and images once.
        let _ = catch_js_throw(|| -> u8 { test_throw(0.0) });
        let fast = transport::FAST_TRANSPORTS.load(Relaxed);
        let falls = transport::FALLBACKS.load(Relaxed);
        assert_eq!(catch_js_throw(|| -> u8 { test_throw(1.0) }), Err(1.0));
        if std::env::var_os("PERRY_EH_WALKER").is_none() {
            assert_eq!(transport::FALLBACKS.load(Relaxed), falls);
            assert!(transport::FAST_TRANSPORTS.load(Relaxed) > fast);
        }
    }

    /// #9486: the extracted uncaught report carries the `ERR_*` code and the
    /// frames, in the shape `print_uncaught` emits.
    ///
    /// This function exists as a separate item so the ORDER of its reads is
    /// reviewable: `js_error_get_stack` allocates now, so every read off the
    /// raw `eh` has to happen before it. That ordering is held by the
    /// function's structure and its doc comment, NOT by this test — the
    /// harness can force a collection at a point of its own choosing
    /// (`gc_collect_minor`) but cannot schedule one inside
    /// `js_string_from_bytes`, and a test that cannot create the racing
    /// collection cannot assert the race is handled.
    ///
    /// What this does pin is the report itself: the code branch, the frame
    /// tail, and the `<Name> [<code>]: <message>` head.
    #[test]
    fn the_uncaught_report_carries_the_error_code_and_the_frames() {
        unsafe {
            let msg = crate::string::js_string_from_bytes(b"boom".as_ptr(), 4);
            crate::node_submodules::register_error_code_pub(msg, "ERR_TEST_9486");
            let err = crate::error::js_error_new_with_message(msg);

            let report = uncaught_native_error_report(err);

            let (head, frames) = report
                .split_once('\n')
                .unwrap_or_else(|| panic!("the report must carry frames; got {report:?}"));
            assert_eq!(
                head, "Error [ERR_TEST_9486]: boom",
                "node's head for a coded error is `<Name> [<code>]: <message>`"
            );
            assert!(
                frames.contains("    at "),
                "the frame tail must survive the code branch; got {frames:?}"
            );
        }
    }
}

#[cfg(test)]
mod catch_enter_tests {
    use super::*;

    /// `js_catch_enter` answers the pending exception and clears it.
    #[test]
    fn catch_enter_takes_and_clears_the_exception() {
        test_set_exception(42.5);
        assert_eq!(js_has_exception(), 1);
        assert_eq!(js_catch_enter(), 42.5);
        assert_eq!(
            js_has_exception(),
            0,
            "the catch entry clears the exception"
        );
        assert_eq!(js_get_exception(), 0.0);
    }
}

#[cfg(test)]
pub(crate) fn test_caught(value: f64) -> Caught {
    // Capturing a fixture leaves another scanner's seeded pending slot intact.
    let scope = crate::gc::RuntimeHandleScope::new();
    let (previous, had_exception) =
        with_exception_state(|s| unsafe { ((*s).current_exception, (*s).has_exception) });
    let previous = scope.root_nanbox_f64(previous);
    let caught = catch_thrown(|| throw_program_value(value)).unwrap_err();
    with_exception_state(|s| unsafe {
        crate::gc::runtime_store_root_nanbox_f64_raw_slot(
            &raw mut (*s).current_exception,
            previous.get_nanbox_f64(),
        );
        (*s).has_exception = had_exception;
    });
    caught
}

#[cfg(test)]
mod typed_worker_base_tests {
    use super::*;

    #[test]
    fn typed_worker_base_rethrows_to_the_outer_base() {
        let result = run_worker_body::<()>(|| {
            let caught = run_worker_body_caught(|| -> () { test_throw(42.0) }).unwrap_err();
            rethrow_caught(caught);
        });
        assert_eq!(result, Err(42.0));
    }
}
