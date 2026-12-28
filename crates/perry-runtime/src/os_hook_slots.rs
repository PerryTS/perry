//! Installer-selected process streams, listeners and signal polling.
use crate::array::ArrayHeader;
use crate::feature_hooks::Hook;
static ADD_INTERNAL_PROCESS_LISTENER: Hook<fn(&str, *const crate::closure::ClosureHeader) -> ()> =
    Hook::empty();
pub(crate) fn add_internal_process_listener(
    event: &str,
    callback: *const crate::closure::ClosureHeader,
) -> () {
    ADD_INTERNAL_PROCESS_LISTENER
        .get()
        .map_or_else(|| (), |run| run(event, callback))
}
static PROCESS_EXIT_EVENT_EMITTED: Hook<fn() -> bool> = Hook::empty();
crate::perry_thread_local! {
    /// The exit sequence ran on this thread in a program with no process
    /// installer: there is no listener storage to consult, but the thread is
    /// still the one ending the process.
    static EXIT_SEQUENCE_RAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
pub(crate) fn process_exit_event_emitted() -> bool {
    // Teardown observes the selected install; it must not bootstrap Rust fixtures.
    PROCESS_EXIT_EVENT_EMITTED
        .peek()
        .map_or_else(|| EXIT_SEQUENCE_RAN.with(|ran| ran.get()), |run| run())
}
static REARM_PROCESS_EXIT_EVENT: Hook<fn()> = Hook::empty();
pub(crate) fn rearm_process_exit_event() {
    if let Some(rearm) = REARM_PROCESS_EXIT_EVENT.get() {
        rearm();
    }
}
static EMIT_PROCESS_EVENT: Hook<fn(&str, &[f64], bool) -> Option<bool>> = Hook::empty();
pub(crate) fn emit_process_event(event: &str, args: &[f64]) -> bool {
    EMIT_PROCESS_EVENT
        .get()
        .is_some_and(|run| run(event, args, false) == Some(true))
}
/// Emit an event of the process itself: a listener's throw is uncaught.
#[inline(never)] // Named in scripts/gc_call_effects/seeds.txt.
pub(crate) fn host_emit_process_event(event: &str, args: &[f64]) {
    if let Some(run) = EMIT_PROCESS_EVENT.get() {
        run(event, args, true);
    }
}
/// Where an uncaught error comes from, which decides the origin the program sees.
#[derive(Clone, Copy)]
pub(crate) enum UncaughtSource {
    Throw,
    Rejection,
    /// The evaluation of an ES module entry.
    EsmEntry,
}
static TAKE_UNCAUGHT_EXCEPTION: Hook<fn(f64, UncaughtSource) -> bool> = Hook::empty();
/// See `os_process_emitter::take_uncaught_exception`.
pub(crate) fn take_uncaught_exception(error: f64, source: UncaughtSource) -> bool {
    TAKE_UNCAUGHT_EXCEPTION
        .get()
        .is_some_and(|run| run(error, source))
}
/// Report an uncaught `error`, and end the process when nothing takes it.
pub(crate) fn emit_process_uncaught_exception(error: f64) {
    report_uncaught(error, UncaughtSource::Throw)
}
/// [`emit_process_uncaught_exception`] for an error of the ES module entry.
pub(crate) fn emit_esm_entry_error(error: f64) {
    report_uncaught(error, UncaughtSource::EsmEntry)
}
fn report_uncaught(error: f64, source: UncaughtSource) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    if !take_uncaught_exception(error.get_nanbox_f64(), source) {
        crate::exception::exit_on_uncaught(error.get_nanbox_f64());
    }
}
static UNHANDLED_REJECTION_ERROR: Hook<fn(f64) -> f64> = Hook::empty();
/// See `os_process_emitter::unhandled_rejection_error`. A program without
/// process listeners has nobody to show the error to.
pub(crate) fn unhandled_rejection_error(reason: f64) -> f64 {
    UNHANDLED_REJECTION_ERROR
        .get()
        .map_or_else(|| reason, |run| run(reason))
}
static ENABLE_PROCESS_STDIN_KEYPRESS_EVENTS: Hook<fn(i64) -> ()> = Hook::empty();
pub(crate) fn enable_process_stdin_keypress_events(callback: i64) -> () {
    ENABLE_PROCESS_STDIN_KEYPRESS_EVENTS
        .get()
        .map_or_else(|| (), |run| run(callback))
}
static IS_PROCESS_STDIN_HANDLE: Hook<fn(i64) -> bool> = Hook::empty();
pub(crate) fn is_process_stdin_handle(handle: i64) -> bool {
    IS_PROCESS_STDIN_HANDLE
        .get()
        .map_or_else(|| false, |run| run(handle))
}
static IS_PROCESS_OUTPUT_STREAM: Hook<fn(f64) -> bool> = Hook::empty();
/// `value` is `process.stdout` or `process.stderr`.
pub(crate) fn is_process_output_stream(value: f64) -> bool {
    IS_PROCESS_OUTPUT_STREAM.get().is_some_and(|run| run(value))
}
static JS_PROCESS_ADD_LISTENER: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_add_listener(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_ADD_LISTENER.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_EMIT: Hook<extern "C" fn(i64, *const ArrayHeader) -> f64> = Hook::empty();
pub(crate) fn js_process_emit(event_bits: i64, args: *const ArrayHeader) -> f64 {
    JS_PROCESS_EMIT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, args),
    )
}
static JS_PROCESS_EMIT_EXIT: Hook<extern "C" fn(f64) -> ()> = Hook::empty();
pub(crate) fn js_process_emit_exit(code: f64) -> () {
    JS_PROCESS_EMIT_EXIT.get().map_or_else(
        || EXIT_SEQUENCE_RAN.with(|ran| ran.set(true)),
        |run| run(code),
    )
}
static JS_PROCESS_EVENT_NAMES: Hook<extern "C" fn() -> *mut ArrayHeader> = Hook::empty();
pub(crate) fn js_process_event_names() -> *mut ArrayHeader {
    JS_PROCESS_EVENT_NAMES
        .get()
        .map_or_else(|| std::ptr::null_mut(), |run| run())
}
static JS_PROCESS_GET_MAX_LISTENERS: Hook<extern "C" fn() -> f64> = Hook::empty();
pub(crate) fn js_process_get_max_listeners() -> f64 {
    JS_PROCESS_GET_MAX_LISTENERS
        .get()
        .map_or_else(|| f64::from_bits(crate::value::TAG_UNDEFINED), |run| run())
}
static JS_PROCESS_KILL: Hook<extern "C" fn(f64, f64) -> f64> = Hook::empty();
pub(crate) fn js_process_kill(pid: f64, signal: f64) -> f64 {
    JS_PROCESS_KILL.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(pid, signal),
    )
}
static JS_PROCESS_LISTENER_COUNT: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_listener_count(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_LISTENER_COUNT.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_LISTENERS: Hook<extern "C" fn(i64) -> *mut ArrayHeader> = Hook::empty();
pub(crate) fn js_process_listeners(event_bits: i64) -> *mut ArrayHeader {
    JS_PROCESS_LISTENERS
        .get()
        .map_or_else(|| std::ptr::null_mut(), |run| run(event_bits))
}
static JS_PROCESS_OFF: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_off(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_OFF.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_ON: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_on(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_ON.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_ONCE: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_once(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_ONCE.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_PREPEND_LISTENER: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_prepend_listener(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_PREPEND_LISTENER.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_PREPEND_ONCE_LISTENER: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_prepend_once_listener(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_PREPEND_ONCE_LISTENER.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_RAW_LISTENERS: Hook<extern "C" fn(i64) -> *mut ArrayHeader> = Hook::empty();
pub(crate) fn js_process_raw_listeners(event_bits: i64) -> *mut ArrayHeader {
    JS_PROCESS_RAW_LISTENERS
        .get()
        .map_or_else(|| std::ptr::null_mut(), |run| run(event_bits))
}
static JS_PROCESS_REMOVE_ALL_LISTENERS: Hook<extern "C" fn(i64) -> f64> = Hook::empty();
pub(crate) fn js_process_remove_all_listeners(event_bits: i64) -> f64 {
    JS_PROCESS_REMOVE_ALL_LISTENERS.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits),
    )
}
static JS_PROCESS_REMOVE_LISTENER: Hook<extern "C" fn(i64, i64) -> f64> = Hook::empty();
pub(crate) fn js_process_remove_listener(event_bits: i64, listener_bits: i64) -> f64 {
    JS_PROCESS_REMOVE_LISTENER.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(event_bits, listener_bits),
    )
}
static JS_PROCESS_SET_MAX_LISTENERS: Hook<extern "C" fn(f64) -> f64> = Hook::empty();
pub(crate) fn js_process_set_max_listeners(value: f64) -> f64 {
    JS_PROCESS_SET_MAX_LISTENERS.get().map_or_else(
        || f64::from_bits(crate::value::TAG_UNDEFINED),
        |run| run(value),
    )
}
static JS_PROCESS_SIGNAL_DRAIN: Hook<extern "C" fn() -> i32> = Hook::empty();
pub(crate) fn js_process_signal_drain() -> i32 {
    JS_PROCESS_SIGNAL_DRAIN.get().map_or_else(|| 0, |run| run())
}
static JS_PROCESS_SIGNAL_HAS_ACTIVE: Hook<extern "C" fn() -> i32> = Hook::empty();
pub(crate) fn js_process_signal_has_active() -> i32 {
    JS_PROCESS_SIGNAL_HAS_ACTIVE
        .get()
        .map_or_else(|| 0, |run| run())
}
/// K-B1 R-STDIO-VALUE-REACH: a stdio stream read with no `process-stdio`
/// install. The compiler links the install whenever the program can hold a
/// stdio stream as a value, so reaching here means its reach scan missed a
/// site: abort with the reason, never answer a silent `undefined`.
#[cold]
fn stdio_unreached(what: &str) -> f64 {
    eprintln!(
        "perry: {what} reached without stdio reach (the process-stdio install is not \
         linked): compiler bug in the K-B1 stdio reach scan"
    );
    std::process::abort()
}
/// `process.stderr` when the `process-stdio` install is linked; `None` when
/// the program cannot hold it (no stream exists, nothing can have replaced
/// its `write`, so the caller writes fd 2 itself).
pub(crate) fn js_process_stderr_if_linked() -> Option<f64> {
    JS_PROCESS_STDERR.get().map(|run| run())
}
static JS_PROCESS_STDERR: Hook<extern "C" fn() -> f64> = Hook::empty();
/// `process.stderr` as a stream object (filled by the `process-stdio`
/// install). Empty = [`stdio_unreached`].
pub(crate) fn js_process_stderr() -> f64 {
    JS_PROCESS_STDERR
        .get()
        .map_or_else(|| stdio_unreached("process.stderr"), |run| run())
}
static JS_PROCESS_STDIN: Hook<extern "C" fn() -> f64> = Hook::empty();
/// `process.stdin` as a stream object (filled by the `process-stdio`
/// install). Empty = [`stdio_unreached`].
pub(crate) fn js_process_stdin() -> f64 {
    JS_PROCESS_STDIN
        .get()
        .map_or_else(|| stdio_unreached("process.stdin"), |run| run())
}
static JS_PROCESS_STDOUT: Hook<extern "C" fn() -> f64> = Hook::empty();
/// `process.stdout` as a stream object (filled by the `process-stdio`
/// install). Empty = [`stdio_unreached`].
pub(crate) fn js_process_stdout() -> f64 {
    JS_PROCESS_STDOUT
        .get()
        .map_or_else(|| stdio_unreached("process.stdout"), |run| run())
}
static JS_UTIL_CONVERT_PROCESS_SIGNAL_TO_EXIT_CODE: Hook<extern "C" fn(f64) -> f64> = Hook::empty();
pub(crate) fn js_util_convert_process_signal_to_exit_code(signal_code: f64) -> f64 {
    JS_UTIL_CONVERT_PROCESS_SIGNAL_TO_EXIT_CODE
        .get()
        .map_or_else(
            || f64::from_bits(crate::value::TAG_UNDEFINED),
            |run| run(signal_code),
        )
}
#[cfg(all(unix, not(target_arch = "wasm32")))]
static ON_SIGNAL_COMPLETION: Hook<fn(i32, crate::turnloop_proc::StreamEvent) -> ()> = Hook::empty();
#[cfg(all(unix, not(target_arch = "wasm32")))]
pub(crate) fn on_signal_completion(signum: i32, event: crate::turnloop_proc::StreamEvent) -> () {
    ON_SIGNAL_COMPLETION
        .get()
        .map_or_else(|| (), |run| run(signum, event))
}
static PROCESS_STDIN_NEEDS_PUMP: Hook<fn() -> bool> = Hook::empty();
pub(crate) fn process_stdin_needs_pump() -> bool {
    PROCESS_STDIN_NEEDS_PUMP
        .get()
        .map_or_else(|| false, |run| run())
}
static PUMP_PROCESS_STDIN: Hook<fn() -> ()> = Hook::empty();
pub(crate) fn pump_process_stdin() -> () {
    PUMP_PROCESS_STDIN.get().map_or_else(|| (), |run| run())
}
static REFRESH_TTY_STREAM_SIZES: Hook<fn() -> ()> = Hook::empty();
pub(crate) fn refresh_tty_stream_sizes() -> () {
    REFRESH_TTY_STREAM_SIZES
        .get()
        .map_or_else(|| (), |run| run())
}
static REMOVE_INTERNAL_PROCESS_LISTENER: Hook<
    fn(&str, *const crate::closure::ClosureHeader) -> (),
> = Hook::empty();
pub(crate) fn remove_internal_process_listener(
    event: &str,
    callback: *const crate::closure::ClosureHeader,
) -> () {
    REMOVE_INTERNAL_PROCESS_LISTENER
        .get()
        .map_or_else(|| (), |run| run(event, callback))
}
#[cfg(unix)]
static SIGNALS_ON_TURNLOOP: Hook<fn() -> usize> = Hook::empty();
pub(crate) fn signals_on_turnloop() -> usize {
    #[cfg(unix)]
    {
        SIGNALS_ON_TURNLOOP.get().map_or_else(|| 0, |run| run())
    }
    #[cfg(not(unix))]
    {
        // The non-Unix implementation is a constant-zero leaf. Call it
        // directly: optimized COFF archives need not retain its own symbol,
        // so it cannot be the named target of an indirect GC-effects rule.
        crate::os::signal::signals_on_turnloop()
    }
}
static STDIN_LISTENERS_KEEP_LOOP_ALIVE: Hook<fn() -> bool> = Hook::empty();
pub(crate) fn stdin_listeners_keep_loop_alive() -> bool {
    STDIN_LISTENERS_KEEP_LOOP_ALIVE
        .get()
        .map_or_else(|| false, |run| run())
}
#[cfg(test)]
static STDIN_PUSH_BYTES: Hook<fn(&[u8]) -> ()> = Hook::empty();
#[cfg(test)]
pub(crate) fn stdin_push_bytes(bytes: &[u8]) -> () {
    STDIN_PUSH_BYTES.get().map_or_else(|| (), |run| run(bytes))
}
static REGISTER_ROOTS: Hook<fn()> = Hook::empty();
pub(crate) fn register_installed_roots() {
    if let Some(register) = REGISTER_ROOTS.peek() {
        register();
    }
}
fn register_roots() {
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "process_emitter",
        crate::os::process_emitter_root_scanner,
    );
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::os::process_emitter_root_scanner",
        crate::os::process_emitter_root_scanner,
    );
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::os::scan_process_event_listener_roots_mut",
        crate::os::scan_process_event_listener_roots_mut,
    );
    crate::gc::gc_register_mutable_root_scanner_named_once(
        "crate::os::scan_process_stream_singleton_roots_mut",
        crate::os::scan_process_stream_singleton_roots_mut,
    );
}

pub(crate) fn install() {
    crate::perry_install_once!({
        crate::os::os_process_emitter::install_exit_tls_resolver();
        PROCESS_EXIT_EVENT_EMITTED.set(crate::os::os_process_emitter::process_exit_event_emitted);
        REARM_PROCESS_EXIT_EVENT.set(crate::os::os_process_emitter::rearm_process_exit_event);
        crate::os::os_process_emitter::install_process_signal_sync();
        ADD_INTERNAL_PROCESS_LISTENER
            .set(crate::os::os_process_emitter::add_internal_process_listener);
        EMIT_PROCESS_EVENT.set(crate::os::os_process_emitter::emit_process_event_from);
        TAKE_UNCAUGHT_EXCEPTION.set(crate::os::os_process_emitter::take_uncaught_exception);
        UNHANDLED_REJECTION_ERROR.set(crate::os::os_process_emitter::unhandled_rejection_error);
        JS_PROCESS_ADD_LISTENER.set(crate::os::os_process_emitter::js_process_add_listener);
        JS_PROCESS_EMIT.set(crate::os::os_process_emitter::js_process_emit);
        JS_PROCESS_EMIT_EXIT.set(crate::os::os_process_emitter::js_process_emit_exit);
        JS_PROCESS_EVENT_NAMES.set(crate::os::os_process_emitter::js_process_event_names);
        JS_PROCESS_GET_MAX_LISTENERS
            .set(crate::os::os_process_emitter::js_process_get_max_listeners);
        JS_PROCESS_KILL.set(crate::os::signal::js_process_kill);
        JS_PROCESS_LISTENER_COUNT.set(crate::os::os_process_emitter::js_process_listener_count);
        JS_PROCESS_LISTENERS.set(crate::os::os_process_emitter::js_process_listeners);
        JS_PROCESS_OFF.set(crate::os::os_process_emitter::js_process_off);
        JS_PROCESS_ON.set(crate::os::os_process_emitter::js_process_on);
        JS_PROCESS_ONCE.set(crate::os::os_process_emitter::js_process_once);
        JS_PROCESS_PREPEND_LISTENER.set(crate::os::os_process_emitter::js_process_prepend_listener);
        JS_PROCESS_PREPEND_ONCE_LISTENER
            .set(crate::os::os_process_emitter::js_process_prepend_once_listener);
        JS_PROCESS_RAW_LISTENERS.set(crate::os::os_process_emitter::js_process_raw_listeners);
        JS_PROCESS_REMOVE_ALL_LISTENERS
            .set(crate::os::os_process_emitter::js_process_remove_all_listeners);
        JS_PROCESS_REMOVE_LISTENER.set(crate::os::os_process_emitter::js_process_remove_listener);
        JS_PROCESS_SET_MAX_LISTENERS
            .set(crate::os::os_process_emitter::js_process_set_max_listeners);
        JS_PROCESS_SIGNAL_DRAIN.set(crate::os::os_process_emitter::js_process_signal_drain);
        JS_PROCESS_SIGNAL_HAS_ACTIVE
            .set(crate::os::os_process_emitter::js_process_signal_has_active);
        JS_UTIL_CONVERT_PROCESS_SIGNAL_TO_EXIT_CODE
            .set(crate::os::signal::js_util_convert_process_signal_to_exit_code);
        #[cfg(all(unix, not(target_arch = "wasm32")))]
        ON_SIGNAL_COMPLETION.set(crate::os::signal::on_signal_completion);
        REMOVE_INTERNAL_PROCESS_LISTENER
            .set(crate::os::os_process_emitter::remove_internal_process_listener);
        #[cfg(unix)]
        SIGNALS_ON_TURNLOOP.set(crate::os::signal::signals_on_turnloop);
        REGISTER_ROOTS.set(register_roots);
    });
    register_installed_roots();
}

/// K-B1 R-STDIO-VALUE-REACH: the stdio stream objects (`process.stdout`,
/// `process.stderr`, `process.stdin`: the legacy Stream family, EventEmitter,
/// the tty prototypes) and the stdin pump / listener plumbing. perry installs
/// it only for a program that can hold a stdio stream as a value; every other
/// program writes `process.stdout.write(...)` to fd 1 directly
/// (`js_process_stdout_write_unborn`) and links none of the stream code.
pub(crate) fn install_stdio() {
    crate::perry_install_once!({
        ENABLE_PROCESS_STDIN_KEYPRESS_EVENTS.set(crate::os::enable_process_stdin_keypress_events);
        IS_PROCESS_STDIN_HANDLE.set(crate::os::is_process_stdin_handle);
        IS_PROCESS_OUTPUT_STREAM.set(crate::os::is_process_output_stream);
        JS_PROCESS_STDERR.set(crate::os::js_process_stderr);
        JS_PROCESS_STDIN.set(crate::os::js_process_stdin);
        JS_PROCESS_STDOUT.set(crate::os::js_process_stdout);
        PROCESS_STDIN_NEEDS_PUMP.set(crate::os::process_stdin_needs_pump);
        PUMP_PROCESS_STDIN.set(crate::os::pump_process_stdin);
        REFRESH_TTY_STREAM_SIZES.set(crate::os::refresh_tty_stream_sizes);
        STDIN_LISTENERS_KEEP_LOOP_ALIVE.set(crate::os::stdin_listeners_keep_loop_alive);
        #[cfg(test)]
        STDIN_PUSH_BYTES.set(crate::os::stdin_push_bytes);
    });
}

/// `js_process_emit_before_exit` with the pending `process.exitCode` as the
/// argument — the form the generated epilogue calls.
///
/// Node passes the code the process is *about* to exit with, not a constant:
/// `process.exitCode = 5` with a `beforeExit` listener prints `5` there. The
/// epilogue used to pass a literal `0`, so every `beforeExit` listener in a
/// program that had set an exit code saw the wrong number (#9403).
#[unsafe(no_mangle)]
pub extern "C" fn js_process_emit_before_exit_pending() {
    if let Some(drained) = LOOP_DRAINED.peek() {
        drained();
    }
    let code = crate::process::js_process_pending_exit_code();
    host_emit_process_event("beforeExit", &[code as f64]);
}

/// Runs each time the event loop drains, before `beforeExit` (`--mcp-server`).
static LOOP_DRAINED: Hook<fn()> = Hook::empty();
pub(crate) fn install_loop_drained(drained: fn()) {
    LOOP_DRAINED.set(drained);
}

type TlsResolver = fn(u32) -> Result<*mut u8, crate::tls_hot::AccessError>;
static EXIT_TLS_RESOLVER: Hook<TlsResolver> = Hook::empty();
pub(crate) fn resolve_process_exit_guard(idx: u32) -> Result<*mut u8, crate::tls_hot::AccessError> {
    EXIT_TLS_RESOLVER
        .get()
        .expect("process installer must precede exit listener storage")(idx)
}
pub(crate) fn install_exit_resolver(resolve: TlsResolver) {
    EXIT_TLS_RESOLVER.set(resolve);
}
