//! Core `process.*` runtime surface that isn't part of `node:module`,
//! `process.report`, `process.permission`, or the finalization registry:
//! exit/abort, uncaught-exception capture callbacks, `process.env`
//! get/set/remove, CPU/memory/resource usage, `emitWarning`, `exitCode`,
//! `title`, `umask`, `chdir`, `execve`, `loadEnvFile`, the ref/unref timer
//! shims, and the small stub entry points. Split out of the `process` trunk.

use super::*;
use crate::closure::{
    ClosureHeader, js_closure_alloc, js_closure_get_capture_f64, js_closure_set_capture_f64,
};
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::JSValue;
#[cfg(windows)]
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

/// `process.ref(t)` / `process.unref(t)` for a `Timeout`/`Immediate` handle.
///
/// The JS-visible timer handle is an ordinary object carrying its registry id in
/// `ObjectMeta.native_state` (#340/#341), not a POINTER_TAG-boxed small integer, so the id
/// comes from `timer_handle_parts`, the branded accessor.
fn timer_handle_id(value: f64) -> Option<i64> {
    crate::timer::timer_handle_parts(value).map(|(id, _)| id)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_ref(value: f64) -> f64 {
    if let Some(id) = timer_handle_id(value) {
        crate::timer::set_handle_ref(value, id, true);
    }
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_unref(value: f64) -> f64 {
    if let Some(id) = timer_handle_id(value) {
        crate::timer::set_handle_ref(value, id, false);
    }
    undefined_value()
}

/// The closure of a capture callback, or Node's `ERR_INVALID_ARG_TYPE`.
fn uncaught_capture_callback(value: f64, expected: &str) -> *const ClosureHeader {
    let callback = crate::os::os_process_emitter::listener_lookup_ptr(value.to_bits() as i64);
    if callback.is_null() && !is_function_value(value) {
        let message = format!(
            "The \"fn\" argument must be of type {expected}. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
    }
    callback
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_has_uncaught_exception_capture_callback() -> f64 {
    bool_value(crate::os::os_process_emitter::has_uncaught_capture())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_set_uncaught_exception_capture_callback(callback: f64) -> f64 {
    if JSValue::from_bits(callback.to_bits()).is_null() {
        crate::os::os_process_emitter::set_uncaught_capture(std::ptr::null());
        return undefined_value();
    }
    let callback = uncaught_capture_callback(callback, "function or null");
    if crate::os::os_process_emitter::has_uncaught_capture() {
        crate::fs::validate::throw_error_with_code(
            "`process.setupUncaughtExceptionCapture()` was called while a capture callback was already active",
            "ERR_UNCAUGHT_EXCEPTION_CAPTURE_ALREADY_SET",
        );
    }
    crate::os::os_process_emitter::set_uncaught_capture(callback);
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_add_uncaught_exception_capture_callback(callback: f64) -> f64 {
    let callback = uncaught_capture_callback(callback, "function");
    crate::os::os_process_emitter::add_uncaught_capture(callback);
    undefined_value()
}

/// Exit the calling Worker, or the process when called on the main thread.
/// process.exit(code?: number | string | null) -> never
/// Uses libc::_exit() to bypass cleanup handlers that can cause SIGILL
/// during async event loop drain and V8 isolate destruction.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_exit(code: f64) {
    crate::effect!(host_write, exit);
    // #3041 — match Node's `parseAndValidateExitCode`:
    //   * `undefined` / `null`  → exit with the stored `process.exitCode`
    //     (0 when it was never set / was reset to nullish — #6666).
    //   * number                → must be a finite integer, else
    //     RangeError [ERR_OUT_OF_RANGE] ("It must be an integer").
    //   * string                → coerced with `Number()`; empty string or
    //     a non-numeric string (`Number()` → NaN) throws
    //     TypeError [ERR_INVALID_ARG_TYPE], otherwise it is validated as a
    //     number (so `"2.5"` → RangeError, `"2"` → exit 2).
    //   * anything else (boolean/object/array) → TypeError.
    //
    // `validate_exit_code` returns `None` *only* for nullish input, so a bare
    // `process.exit()` falls back to `process.exitCode` while an explicit arg
    // (`process.exit(0)`) overrides it — matching Node (#6666).
    // Node's `process.exit(code)` assigns `process.exitCode = code` when an
    // argument was supplied, then runs the shared exit sequence; a bare
    // `process.exit()` leaves the stored code alone. `validate_exit_code`
    // returns `None` for exactly the nullish (no-argument) case.
    let published = validate_exit_code(code);
    let exit_code = run_process_exit_sequence(published);
    crate::fs::perform_parked_at_exit();
    crate::loop_interrupt::exit_current_worker();
    // Node's `reallyExit` ends the process without `FreeEnvironment`: no
    // Node-API cleanup hooks or finalizers run here. An addon finalizer may
    // join a thread that only ends with the process.
    super::finalization::run_process_finalization_exit_callbacks();
    crate::node_submodules::flush_trace_events_output();
    crate::gc::release_collection_side_allocations();
    terminate_without_atexit(exit_code)
}

/// Node's shared process-exit sequence (`handleProcessExit` in
/// `lib/internal/process/per_thread.js`), run by EVERY path that terminates
/// this process: the generated natural-exit epilogue, `process.exit()`, and
/// the fatal uncaught-exception / unhandled-rejection paths.
///
/// 1. `publish` — `Some(code)` for the paths where Node assigns the status to
///    `process.exitCode` before emitting (an explicit `process.exit(3)`, and
///    the fatal paths, which force `1` even over an already-set code). `None`
///    for the paths that leave it alone: natural drain and bare
///    `process.exit()`, where a listener reading `process.exitCode` must still
///    see `undefined` if the program never set one.
/// 2. Emit the one-shot `exit` event with the resolved code as its single
///    argument. The argument is snapshotted here, so a listener that
///    reassigns `process.exitCode` does not change what LATER listeners are
///    passed.
/// 3. Return the — possibly reassigned — `process.exitCode` as the real
///    status. Node lets an `exit` listener change the status this way on every
///    path, including the fatal ones (a listener setting `9` turns both
///    `process.exit(3)` and an uncaught throw into status 9).
///
/// Only SYNCHRONOUS work inside a listener is honoured; see
/// `crate::os_hook_slots::js_process_emit_exit` for why that needs no suppression.
pub(crate) fn run_process_exit_sequence(publish: Option<i32>) -> i32 {
    if let Some(code) = publish {
        PROCESS_EXIT_CODE.with(|c| c.set(JSValue::number(code as f64).bits()));
    }
    let code = js_process_pending_exit_code();
    crate::os_hook_slots::js_process_emit_exit(code as f64);
    if crate::gc::gc_log_enabled()
        && let Some(report) = crate::object_value_doors::object_door!(
            REPORT_SHAPES,
            crate::object::shapes::report_dynamic_rows
        )
    {
        report("exit");
    }
    js_process_pending_exit_code()
}

/// The exit sequence of an uncaught error, which leaves with `code` unless an
/// `exit` listener sets another; clearing `process.exitCode` sets none. An error
/// an `exit` listener throws here is dropped, as Node does. When the uncaught
/// error came from an `exit` listener, the exit under way keeps the status it
/// has.
pub(crate) fn run_fatal_exit_sequence(code: i32) -> i32 {
    if !crate::os_hook_slots::process_exit_event_emitted()
        && crate::exception::trap(|| run_process_exit_sequence(Some(code))).is_none()
    {
        crate::exception::js_clear_exception();
    }
    pending_exit_code_or(code)
}

/// `process.exitCode`, or `code` when it is nullish.
fn pending_exit_code_or(code: i32) -> i32 {
    let set = JSValue::from_bits(js_process_exit_code_get().to_bits());
    if set.is_undefined() || set.is_null() {
        code
    } else {
        js_process_pending_exit_code()
    }
}

/// The natural-drain form of `run_process_exit_sequence`, called from the
/// generated event-loop epilogue after `beforeExit` and its microtask drain.
/// The epilogue re-reads `js_process_pending_exit_code` for its `ret`, so the
/// resolved status is returned there rather than here.
///
/// It emits `exit` even when a `process.exit()` already did: that call ended in
/// an error of a listener the program caught. An error a listener throws here
/// is an uncaught exception, and the listeners after it are not called. When it
/// is taken, the exit goes on without the epilogue: no promise job runs any
/// more, and clearing `process.exitCode` keeps the status `exit` was given.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_run_exit_sequence() {
    use crate::object_value_doors::object_door;
    if let Some(run) = object_door!(EXIT_SEQUENCE, run_exit_sequence_with_listeners) {
        run();
    }
}

/// The body of [`js_process_run_exit_sequence`]: without a function value there
/// is no `exit` listener.
pub(crate) fn run_exit_sequence_with_listeners() {
    crate::mimalloc_os_tag::keep_allocator_through_exit();
    crate::os_hook_slots::rearm_process_exit_event();
    let code = js_process_pending_exit_code();
    let mut finished = false;
    crate::exception::with_uncaught_trap(|| {
        let _ = run_process_exit_sequence(None);
        finished = true;
    });
    if finished {
        return;
    }
    js_process_exit_code_set(f64::from(pending_exit_code_or(code)));
    // A worker ends in its own epilogue, which runs no job; an embedded agent
    // shares the worker base but has the generated one.
    if crate::exception::in_worker_base() && !crate::agent_state::active() {
        return;
    }
    super::finalization::js_process_run_finalization_exit();
    crate::node_submodules::flush_trace_events_output();
    exit_without_exit_listeners(js_process_pending_exit_code());
}

// Codegen-only symbol — anchor it against the auto-optimize whole-program
// dead-strip (#4876), like `js_process_pending_exit_code` below.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROCESS_RUN_EXIT_SEQUENCE: extern "C" fn() = js_process_run_exit_sequence;

/// `_exit` of Windows. `ExitProcess` ends the other threads and then runs
/// destructors, which wait forever for a lock or an answer that such a thread
/// owed.
#[cfg(windows)]
pub(crate) fn end_process_now(exit_code: i32) -> ! {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    // SAFETY: the pseudo handle of this process is always valid.
    unsafe { TerminateProcess(GetCurrentProcess(), exit_code as u32) };
    std::process::abort()
}

/// Terminate without running process-wide cleanup after thread-local GC state
/// has been torn down.
fn terminate_without_atexit(exit_code: i32) -> ! {
    // An embedded agent ends, never its host (only an exit off the agent's
    // own thread gets this far; it is reported and aborts).
    if crate::agent_state::active() {
        crate::agent_state::end_agent_here(exit_code);
        crate::agent_state::terminate_agent(
            exit_code,
            crate::agent_state::PERRY_AGENT_FATAL_RUNTIME,
            &format!("process exit ({exit_code}) requested off the agent's thread"),
        );
    }
    #[cfg(any(unix, windows))]
    crate::source_read_count::report_before_immediate_exit();
    crate::object::layout_desc::family_diag_report_before_immediate_exit();
    // Use _exit() instead of std::process::exit() to avoid SIGILL during cleanup.
    // std::process::exit() runs atexit handlers and C++ destructors which can trigger
    // illegal instructions when exception handler state (jmp_buf), GC roots, or
    // V8 isolate state is invalid.
    #[cfg(unix)]
    unsafe {
        libc::_exit(exit_code);
    }
    #[cfg(windows)]
    end_process_now(exit_code);
    #[cfg(not(any(unix, windows)))]
    std::process::exit(exit_code);
}

/// Terminate with `code` without running Node's `exit` listeners: Node's
/// fatal path for an 'uncaughtException' listener that throws (exit code 7)
/// skips them.
pub(crate) fn exit_without_exit_listeners(code: i32) -> ! {
    crate::fs::perform_parked_at_exit();
    crate::gc::release_collection_side_allocations();
    terminate_without_atexit(code)
}

/// Terminate after releasing current-thread collection storage.
///
/// This is used by fatal paths that have already completed their reporting
/// callbacks and would otherwise bypass the generated executable epilogue.
pub(crate) fn exit_after_current_thread_collection_teardown(code: i32) -> ! {
    // #9403: these are real process exits, so Node's `exit` listeners must run
    // here too — an uncaught exception or an unhandled rejection fires them
    // with code 1. The emit is one-shot, so a listener that itself calls
    // `process.exit()` (or throws) re-enters harmlessly, and a caller that
    // already ran the sequence pays nothing.
    let code = run_fatal_exit_sequence(code);
    crate::fs::perform_parked_at_exit();
    crate::gc::release_collection_side_allocations();
    terminate_without_atexit(code)
}

/// Validate + coerce a `process.exit(code)` argument the way Node's
/// `parseAndValidateExitCode` does, returning the truncated 32-bit exit
/// status (Node wraps the integer into the platform's 0-255 byte; an
/// `i32` cast reproduces that for the `_exit()` call). Returns `None` for
/// nullish input (caller falls back to the prior `process.exitCode`, 0).
/// Diverges via `js_throw` for invalid values.
fn validate_exit_code(code: f64) -> Option<i32> {
    let jv = JSValue::from_bits(code.to_bits());
    if jv.is_undefined() || jv.is_null() {
        return None;
    }
    // Resolve `code` to a JS number. Strings are coerced with `Number()`
    // (trim + hex/binary/octal/exponent), with empty-string and
    // NaN-producing strings rejected as TypeError; everything that is not
    // already a number is a TypeError too.
    let n = if crate::fs::validate::is_numeric(jv) {
        jv.as_number()
    } else if jv.is_any_string() {
        match coerce_exit_code_string(code) {
            Some(num) => num,
            None => throw_exit_code_type_error(code),
        }
    } else {
        throw_exit_code_type_error(code);
    };
    // Now validate as a number: must be a finite integer.
    if !n.is_finite() || n.fract() != 0.0 {
        throw_exit_code_range_error(n);
    }
    Some(n as i32)
}

/// `Number(string)` for `process.exit("…")`. Returns `None` for the empty
/// string or any string `Number()` maps to `NaN` (Node throws TypeError
/// for those rather than RangeError).
fn coerce_exit_code_string(code: f64) -> Option<f64> {
    let ptr = crate::value::js_get_string_pointer_unified(code) as *const StringHeader;
    if ptr.is_null() {
        return None;
    }
    let s = unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    };
    // Node's `Number("")` is 0, but `process.exit("")` throws TypeError;
    // reject the empty string explicitly.
    if s.is_empty() {
        return None;
    }
    let n = js_number_coerce_string(&s);
    if n.is_nan() { None } else { Some(n) }
}

/// JS `Number(s)` semantics for an exit-code string: trim ASCII
/// whitespace, then parse decimal/hex/binary/octal/exponent. A
/// whitespace-only string is 0 (mirrors `Number("  ")`). Returns `NaN`
/// for anything that doesn't fully parse.
fn js_number_coerce_string(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_ascii_whitespace());
    if t.is_empty() {
        return 0.0;
    }
    let lower = t.to_ascii_lowercase();
    let radix = |body: &str, base: u32| -> f64 {
        i64::from_str_radix(body, base)
            .map(|v| v as f64)
            .unwrap_or(f64::NAN)
    };
    if let Some(body) = lower.strip_prefix("0x") {
        return radix(body, 16);
    }
    if let Some(body) = lower.strip_prefix("0o") {
        return radix(body, 8);
    }
    if let Some(body) = lower.strip_prefix("0b") {
        return radix(body, 2);
    }
    match t {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        // Reject Rust-accepted forms JS `Number()` does not (underscores,
        // `inf`, `nan`, leading/trailing dots are fine in JS though).
        _ if t.bytes().any(|b| b == b'_') => f64::NAN,
        _ => t.parse::<f64>().unwrap_or(f64::NAN),
    }
}

fn throw_exit_code_type_error(code: f64) -> ! {
    let message = format!(
        "The \"code\" argument must be of type number. Received {}",
        crate::fs::validate::describe_received(code)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_exit_code_range_error(n: f64) -> ! {
    let message = format!(
        "The value of \"code\" is out of range. It must be an integer. Received {}",
        crate::fs::validate::format_received_number(n)
    );
    crate::fs::validate::throw_range_error_with_code(&message)
}

/// process.abort() -> never. Raises SIGABRT (no clean shutdown). Matches
/// Node's behavior — atexit handlers and other shutdown logic are skipped.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_process_abort() {
    crate::process::worker_restrictions::ensure_worker_operation_allowed("abort");
    if crate::agent_state::active() {
        crate::agent_state::report_fatal(
            crate::agent_state::PERRY_AGENT_FATAL_ABORT,
            "process.abort() called",
        );
        crate::agent_state::end_agent_here(134);
    }
    #[cfg(unix)]
    unsafe {
        libc::abort();
    }
    #[cfg(not(unix))]
    std::process::abort();
}

/// process.getActiveResourcesInfo() -> string[]. Node returns names of
/// libuv handles currently keeping the loop alive (TLSWrap, Timeout,
/// TCPSERVERWRAP, ...). Perry reports its active timeout/interval handles as
/// "Timeout", matching the resource name Node uses for both timer families.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_active_resources_info() -> f64 {
    let timeout_count = crate::timer::active_timeout_resource_count();
    let mut arr = crate::array::js_array_alloc(timeout_count as u32);
    for _ in 0..timeout_count {
        let s = js_string_from_bytes(b"Timeout".as_ptr(), "Timeout".len() as u32);
        arr = crate::array::js_array_push(arr, JSValue::string_ptr(s));
    }
    f64::from_bits(JSValue::pointer(arr as *const u8).bits())
}

fn empty_array_value() -> f64 {
    let arr = crate::array::js_array_alloc_with_length(0);
    f64::from_bits(JSValue::array_ptr(arr).bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_binding(_name: f64) -> f64 {
    empty_object_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_linked_binding(_name: f64) -> f64 {
    empty_object_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_dlopen(module: f64, filename: f64, flags: f64) -> f64 {
    if let Some(exports) = crate::node_api_host::hooks::dlopen(module, filename, flags) {
        return exports;
    }
    crate::fs::validate::throw_error_with_code(
        "this executable was compiled without an approved Node-API addon manifest",
        "ERR_DLOPEN_FAILED",
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_raw_debug() -> f64 {
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_debug_process() -> f64 {
    crate::process::worker_restrictions::ensure_worker_operation_allowed("_debugProcess");
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_debug_end() -> f64 {
    crate::process::worker_restrictions::ensure_worker_operation_allowed("_debugEnd");
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_start_profiler_idle_notifier() -> f64 {
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_stop_profiler_idle_notifier() -> f64 {
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_really_exit() -> f64 {
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_fatal_exception(_err: f64, _from_promise: f64) -> f64 {
    bool_value(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_tick_callback() -> f64 {
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_get_active_handles() -> f64 {
    empty_array_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_get_active_requests() -> f64 {
    empty_array_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_open_stdin() -> f64 {
    undefined_value()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_process_internal_kill() -> f64 {
    undefined_value()
}

/// process.cpuUsage(prior?) -> { user, system } µs.
/// Reads CPU time consumed by the process via getrusage(RUSAGE_SELF) on
/// unix. With a `prior` object, returns the diff from that sample.
/// Non-unix targets return `{ user: 0, system: 0 }`.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_cpu_usage(prior: f64) -> f64 {
    // #3040 — validate the previous-value object and its user/system
    // fields like Node. `undefined`/`null` fall through to a baseline read;
    // anything else must be a non-array object whose `user`/`system` fields
    // are finite non-negative numbers, else TypeError [ERR_INVALID_ARG_TYPE]
    // (wrong shape / non-number field) or RangeError [ERR_INVALID_ARG_VALUE]
    // (negative / NaN / Infinity field value).
    let (mut user_us, mut system_us) = read_process_cpu_micros();
    if let Some((prev_user, prev_system)) = validate_cpu_usage_prior(prior) {
        user_us = (user_us - prev_user).max(0.0);
        system_us = (system_us - prev_system).max(0.0);
    }
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_Q436_0);
    obj.set(0, JSValue::from_bits((user_us).to_bits()));
    obj.set(1, JSValue::from_bits((system_us).to_bits()));
    f64::from_bits(JSValue::pointer(obj.finish() as *const u8).bits())
}

const MAX_SAFE_INTEGER_F64: f64 = 9_007_199_254_740_991.0;

fn validate_cpu_usage_prior(value: f64) -> Option<(f64, f64)> {
    if crate::value::js_is_truthy(value) == 0 {
        return None;
    }

    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() || is_array_value(jv) {
        throw_cpu_prior_invalid_type(value);
    }

    let obj_ptr = jv.as_pointer::<u8>() as *mut crate::object::ObjectHeader;
    if obj_ptr.is_null() {
        throw_cpu_prior_invalid_type(value);
    }

    Some((
        validate_cpu_usage_field(obj_ptr, "user"),
        validate_cpu_usage_field(obj_ptr, "system"),
    ))
}

fn validate_cpu_usage_field(obj: *mut crate::object::ObjectHeader, name: &'static str) -> f64 {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let value = crate::object::js_object_get_field_by_name_f64(obj, key);
    let jv = JSValue::from_bits(value.to_bits());
    if !crate::fs::validate::is_numeric(jv) {
        let message = format!(
            "The \"prevValue.{name}\" property must be of type number. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }

    let n = numeric_value(jv);
    if !previous_cpu_value_is_valid(n) {
        let message = format!(
            "The property 'prevValue.{name}' is invalid. Received {}",
            format_node_number(n)
        );
        crate::fs::validate::throw_range_error_named(&message, "ERR_INVALID_ARG_VALUE");
    }
    n
}

fn previous_cpu_value_is_valid(value: f64) -> bool {
    value.is_finite() && (0.0..=MAX_SAFE_INTEGER_F64).contains(&value)
}

fn throw_cpu_prior_invalid_type(value: f64) -> ! {
    let message = format!(
        "The \"prevValue\" argument must be of type object. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn numeric_value(jv: JSValue) -> f64 {
    jv.as_number()
}

fn format_node_number(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{}", value as i64)
    } else {
        format!("{}", value)
    }
}

fn string_value(s: &str) -> f64 {
    let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn warning_value_to_string(v: f64) -> String {
    if JSValue::from_bits(v.to_bits()).is_undefined() {
        return String::new();
    }
    let ptr = crate::value::js_jsvalue_to_string(v);
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let header = &*ptr;
        let len = header.byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

/// Validate the optional `type` positional of `process.emitWarning` (#3662).
///
/// Node only type-checks `type` when it is supplied as a non-object value:
/// `undefined`/`null`, a string, an object (the `{ type, code, detail }`
/// overload), or a function (custom error ctor) are all accepted. A non-string
/// *primitive* (number/boolean/bigint/symbol) throws
/// `TypeError [ERR_INVALID_ARG_TYPE]` with the `"type"` argument message.
fn validate_emit_warning_type(type_name: f64) {
    let jv = JSValue::from_bits(type_name.to_bits());
    if jv.is_undefined() || jv.is_null() || jv.is_any_string() || jv.is_pointer() {
        return;
    }
    let received = crate::fs::validate::describe_received(type_name);
    let message = format!("The \"type\" argument must be of type string. Received {received}");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

fn object_from_value(value: f64) -> Option<*mut crate::object::ObjectHeader> {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let ptr = jv.as_pointer::<u8>() as *mut u8;
    if ptr.is_null() || !crate::object::is_valid_obj_ptr(ptr as *const u8) {
        return None;
    }
    Some(ptr as *mut crate::object::ObjectHeader)
}

fn object_field(obj_handle: &crate::gc::RuntimeHandle<'_>, name: &str) -> f64 {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_get_field_by_name_f64(
        obj_handle.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        key,
    )
}

fn object_string_field(obj_handle: &crate::gc::RuntimeHandle<'_>, name: &str) -> Option<String> {
    let value = object_field(obj_handle, name);
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        None
    } else {
        Some(warning_value_to_string(value))
    }
}

fn set_error_string_prop(error: *mut crate::error::ErrorHeader, name: &str, value: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error_handle = scope.root_raw_mut_ptr(error);
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let key_handle = scope.root_string_ptr(key);
    let value_handle = scope.root_nanbox_f64(string_value(value));
    crate::object::js_object_set_field_by_name(
        error_handle.get_raw_mut_ptr::<crate::object::ObjectHeader>(),
        key_handle.get_raw_const_ptr::<StringHeader>() as *mut StringHeader,
        value_handle.get_nanbox_f64(),
    );
}

static WARNED_PROCESS_WARNING_TRACE_HINT: AtomicBool = AtomicBool::new(false);

extern "C" fn process_warning_callback(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    use std::io::Write;

    if closure.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let warning_handle = scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let line = warning_value_to_string(js_closure_get_capture_f64(closure, 1));
    let detail = warning_value_to_string(js_closure_get_capture_f64(closure, 2));
    let hint = warning_value_to_string(js_closure_get_capture_f64(closure, 3));

    let mut stderr = crate::agent_state::stdio::stderr().lock();
    let _ = writeln!(stderr, "{line}");
    if !detail.is_empty() {
        let _ = writeln!(stderr, "{detail}");
    }
    if !hint.is_empty() {
        let _ = writeln!(stderr, "{hint}");
    }
    // The listeners can write to stderr themselves.
    drop(stderr);

    crate::os_hook_slots::emit_process_event("warning", &[warning_handle.get_nanbox_f64()]);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `text` is what node's reporter prints of the warning: `warning.toString()`.
pub(crate) fn schedule_warning(warning: f64, label: &str, code: &str, text: &str, detail: &str) {
    let pid = crate::os::current_process_id();
    let line = if code.is_empty() {
        format!("(node:{pid}) {text}")
    } else {
        format!("(node:{pid}) [{code}] {text}")
    };
    let hint_flag = if label == "DeprecationWarning" {
        "--trace-deprecation"
    } else {
        "--trace-warnings"
    };
    let hint = if !WARNED_PROCESS_WARNING_TRACE_HINT.swap(true, Ordering::AcqRel) {
        format!("(Use `node {hint_flag} ...` to show where the warning was created)")
    } else {
        String::new()
    };

    let scope = crate::gc::RuntimeHandleScope::new();
    let warning_handle = scope.root_nanbox_f64(warning);
    let line_handle = scope.root_nanbox_f64(string_value(&line));
    let detail_handle = scope.root_nanbox_f64(string_value(detail));
    let hint_handle = scope.root_nanbox_f64(string_value(&hint));

    let callback = js_closure_alloc(crate::fn_info!(process_warning_callback, 0), 4);
    if callback.is_null() {
        return;
    }
    let callback_handle = scope.root_raw_mut_ptr(callback);
    js_closure_set_capture_f64(
        callback_handle.get_raw_mut_ptr(),
        0,
        warning_handle.get_nanbox_f64(),
    );
    js_closure_set_capture_f64(
        callback_handle.get_raw_mut_ptr(),
        1,
        line_handle.get_nanbox_f64(),
    );
    js_closure_set_capture_f64(
        callback_handle.get_raw_mut_ptr(),
        2,
        detail_handle.get_nanbox_f64(),
    );
    js_closure_set_capture_f64(
        callback_handle.get_raw_mut_ptr(),
        3,
        hint_handle.get_nanbox_f64(),
    );
    crate::builtins::js_queue_next_tick(callback_handle.get_raw_const_ptr::<ClosureHeader>() as i64);
}

// The one declaration of what a call does, for the direct call
// (`Expr::ProcessEmitWarning`) and for a call of the member's value alike:
// - an Error's `name`, `code`, `detail` and `message` are read and
//   converted to strings (the error itself when its message is empty), so
//   are the options' `type`, `code` and `detail` and the positional `type`
//   and `code`; a warning that is neither a string nor an Error is shown in
//   the ERR_INVALID_ARG_TYPE message;
// - the warning object joins what the host emits on the process object
//   (`[[ProcessEvent]]`): each `warning` listener gets that very object and
//   may read it, write it and keep it. The Error a string warning makes is
//   the runtime's own; no one but the listeners holds it;
// - `ctor` is not read; nothing is returned.
crate::realm_decl! { "node:process.emitWarning", effects = { reads(field(arg(0), name), field(arg(0), code), field(arg(0), detail), field(arg(0), message)); coerce(field(arg(0), name), ToPrimitive); coerce(field(arg(0), code), ToPrimitive); coerce(field(arg(0), detail), ToPrimitive); coerce(field(arg(0), message), ToPrimitive); coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(field(arg(1), type), field(arg(1), code), field(arg(1), detail)); coerce(field(arg(1), type), ToPrimitive); coerce(field(arg(1), code), ToPrimitive); coerce(field(arg(1), detail), ToPrimitive); coerce(arg(1), ToPrimitive); coerce(arg(2), ToPrimitive); bind(namespace("node:process")); stores(arg(0) -> islot(local(0), ProcessEvent)); returns(prim(undefined)) } }

/// process.emitWarning(warning[, type, code, ctor]) -> undefined.
///
/// The direct-call lowering still passes the first three JS values here. The
/// runtime parses the modern options-object overload, creates an Error-like
/// warning object, and queues the warning job so stderr/event delivery happens
/// after the current synchronous frame.
///
/// An `Error` warning is not re-built: node's `emitWarning` validates `type`
/// and `code` and then ignores both, and the default reporter titles the
/// warning from the error's own `name`, adds `[code]` / `detail` from the
/// error's own fields, and emits the very same object to `warning` listeners.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_emit_warning(warning: f64, type_name: f64, code: f64) {
    // #3662 — Node validates the optional `type` (when supplied as a non-object
    // positional) and then the `warning` argument before building the warning,
    // throwing `TypeError [ERR_INVALID_ARG_TYPE]`. The object overload (where
    // `type_name` carries `{ type, code, detail }`) is exempt, as is the
    // function (custom ctor) form — both are valid Node usages.
    validate_emit_warning_type(type_name);
    let warning_jv = JSValue::from_bits(warning.to_bits());
    let warning_is_string = warning_jv.is_any_string();
    let scope = crate::gc::RuntimeHandleScope::new();
    let warning_root = scope.root_nanbox_f64(warning);
    // node: `typeof warning === 'string'`, else `warning instanceof Error`.
    let warning_is_error = !warning_is_string && crate::error::is_error_instance(warning);
    let warning = warning_root.get_nanbox_f64();
    if !warning_is_string && !warning_is_error {
        let received = crate::fs::validate::describe_received(warning);
        let message = format!(
            "The \"warning\" argument must be of type string or an instance of Error. Received {received}"
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }

    if warning_is_error {
        // SAFETY: the validity test above proved this is the pointer of a live
        // object; rooting it keeps it live across the reads below.
        let warning_handle =
            scope
                .root_raw_mut_ptr(crate::value::js_nanbox_get_pointer(warning)
                    as *mut crate::object::ObjectHeader);
        let label = object_string_field(&warning_handle, "name")
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "Warning".to_string());
        // node's reporter: `if (warning.code)` adds `[code]` (a DOMException's
        // code 0 adds nothing), `typeof warning.detail === 'string'` the detail.
        let code_value = object_field(&warning_handle, "code");
        let raw_code = if crate::value::js_is_truthy(code_value) != 0 {
            warning_value_to_string(code_value)
        } else {
            String::new()
        };
        let detail_value = object_field(&warning_handle, "detail");
        let detail = if JSValue::from_bits(detail_value.to_bits()).is_string() {
            warning_value_to_string(detail_value)
        } else {
            String::new()
        };
        // node prints `warning.toString()`: `Error.prototype.toString` gives
        // the name alone for an empty message and the message alone for an
        // empty name.
        let text = warning_value_to_string(warning_root.get_nanbox_f64());
        schedule_warning(
            warning_root.get_nanbox_f64(),
            &label,
            &raw_code,
            &text,
            &detail,
        );
        return;
    }

    let msg = warning_value_to_string(warning);

    let (raw_type, raw_code, detail) = if let Some(options) = object_from_value(type_name) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let options_handle = scope.root_raw_mut_ptr(options);
        (
            object_string_field(&options_handle, "type").unwrap_or_default(),
            object_string_field(&options_handle, "code").unwrap_or_default(),
            object_string_field(&options_handle, "detail").unwrap_or_default(),
        )
    } else {
        (
            warning_value_to_string(type_name),
            warning_value_to_string(code),
            String::new(),
        )
    };
    let label = if raw_type.is_empty() {
        "Warning".to_string()
    } else {
        raw_type
    };

    let message_ptr = js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let warning_error = crate::error::js_error_new_with_message(message_ptr);
    let scope = crate::gc::RuntimeHandleScope::new();
    let warning_handle = scope.root_raw_mut_ptr(warning_error);
    set_error_string_prop(
        warning_handle.get_raw_mut_ptr::<crate::error::ErrorHeader>(),
        "name",
        &label,
    );
    if !raw_code.is_empty() {
        set_error_string_prop(
            warning_handle.get_raw_mut_ptr::<crate::error::ErrorHeader>(),
            "code",
            &raw_code,
        );
    }
    if !detail.is_empty() {
        set_error_string_prop(
            warning_handle.get_raw_mut_ptr::<crate::error::ErrorHeader>(),
            "detail",
            &detail,
        );
    }
    let warning_value = crate::value::js_nanbox_pointer(
        warning_handle.get_raw_const_ptr::<crate::error::ErrorHeader>() as i64,
    );
    schedule_warning(
        warning_value,
        &label,
        &raw_code,
        &format!("{label}: {msg}"),
        &detail,
    );
}

// process.availableMemory() -> number. Free system memory available to
// the process in bytes. Delegates to `js_os_freemem`'s host-statistics
// path on macOS/iOS, sysinfo on Linux, GlobalMemoryStatusEx on Windows.
// `process.availableMemory` (dispatch ("process", "availableMemory")): reads the host memory statistics;
// no argument and no `this` is read, nothing is thrown.
crate::realm_decl! { "node:process.availableMemory", effects = { returns(prim(num)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_process_available_memory() -> f64 {
    crate::os::js_os_freemem()
}

// process.constrainedMemory() -> number. The memory limit imposed by the
// OS (cgroups v2 on Linux containers), in bytes. Returns 0 when no
// effective limit applies — Node also returns 0 in that case. macOS and
// Windows have no per-process equivalent we read here, so they always
// return 0.
// `process.constrainedMemory` (dispatch ("process", "constrainedMemory")): reads the cgroup limit files;
// no argument and no `this` is read, nothing is thrown.
crate::realm_decl! { "node:process.constrainedMemory", effects = { returns(prim(num)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_process_constrained_memory() -> f64 {
    #[cfg(target_os = "linux")]
    {
        // cgroups v2 reports the memory limit as a decimal number in
        // bytes, or the literal string "max" for "no limit". Older
        // cgroups v1 expose memory.limit_in_bytes — we try both.
        for path in [
            "/sys/fs/cgroup/memory.max",
            "/sys/fs/cgroup/memory/memory.limit_in_bytes",
        ] {
            if let Ok(s) = std::fs::read_to_string(path) {
                let s = s.trim();
                if s == "max" {
                    return 0.0;
                }
                if let Ok(v) = s.parse::<u64>() {
                    // Kernel returns u64::MAX (or close to it) to mean
                    // "unlimited" in cgroups v1; treat anything near that
                    // ceiling as unconstrained.
                    if v < (u64::MAX / 2) {
                        return v as f64;
                    }
                    return 0.0;
                }
            }
        }
        0.0
    }
    #[cfg(not(target_os = "linux"))]
    {
        0.0
    }
}

/// Get an environment variable by name (takes JS string pointer)
/// Returns a string pointer, or null (0) if not found
#[unsafe(no_mangle)]
pub extern "C" fn js_getenv(name_ptr: *const StringHeader) -> *mut StringHeader {
    // Reads the env: the census records a cell or a guard member
    // (`snap_census::env_var`, design §2.10), not a host read.
    unsafe {
        let name = match env_name_from_header(name_ptr) {
            Some(name) => name,
            None => return std::ptr::null_mut(),
        };

        match super::environment::get(&name) {
            Some(value) => {
                // Create a JS string from the value
                let bytes = value.as_bytes();
                let s = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
                crate::snap_census::env_var(&name, Some(&value), s as usize);
                s
            }
            None => {
                crate::snap_census::env_var(&name, None, 0);
                std::ptr::null_mut() // Not found, return null
            }
        }
    }
}

/// Get an environment variable, returning a fully NaN-boxed JS value.
///
/// Unlike `js_getenv` (which returns a raw `*mut StringHeader`, 0 when
/// unset), this returns an f64 NaN-boxed value the call site can use
/// directly. An unset var yields `undefined` — matching Node, where
/// `process.env.UNSET` is `undefined` — so `process.env.X ?? default`
/// applies the default. Tagging the null pointer as a STRING_TAG value
/// instead (the old fast-path behavior) produced a value that read as
/// `typeof "string"` yet stringified to `null` and was non-nullish, so
/// `??` silently swallowed the fallback (#1312).
///
/// A var that IS set to the empty string still returns `""` (a valid,
/// non-null string), which is falsy but not nullish — also matching
/// Node, so `??` won't clobber a legitimately empty value.
#[unsafe(no_mangle)]
pub extern "C" fn js_getenv_value(name_ptr: *const StringHeader) -> f64 {
    // SAFETY: a compiled read passes a live string.
    unsafe { super::env_cache::value(name_ptr, getenv_value) }
}

fn getenv_value(name_ptr: *const StringHeader) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name = scope.root_string_ptr(name_ptr);
    match replaced_env() {
        Some(env) => crate::value::js_dyn_index_get(env, boxed_name(&name)),
        None => name.with_const_ptr(environment_value),
    }
}

fn environment_value(name_ptr: *const StringHeader) -> f64 {
    // The env read is `js_getenv`'s (`snap_census::env_var`).
    let ptr = js_getenv(name_ptr);
    let val = if ptr.is_null() {
        JSValue::undefined()
    } else {
        JSValue::string_ptr(ptr)
    };
    f64::from_bits(val.bits())
}

// ─── #1350: process.exitCode (default undefined + set/get) ────────────────────
//
// Node lets user code stash an exit code that `process.exit()` (no arg)
// will use as the final code. Reads start `undefined`; writes coerce
// the value to a number-like and stash it. We back this with a single
// thread-local cell holding the NaN-boxed bits, default-initialised to
// `JSValue::undefined()`'s bit pattern.

thread_local! {
    static PROCESS_EXIT_CODE: std::cell::Cell<u64> =
        std::cell::Cell::new(crate::value::JSValue::undefined().bits());
}

/// `process.exitCode` value-read. Returns the last value assigned, or
/// `undefined` if nothing has been set.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_exit_code_get() -> f64 {
    let bits = PROCESS_EXIT_CODE.with(|c| c.get());
    f64::from_bits(bits)
}

/// `process.exitCode = v`. Node validates + coerces the value *at
/// assignment time* (`process.set [as exitCode]` → `parseAndValidateExitCode`,
/// verified against node v26): a nullish value clears the code, a string is
/// `Number()`-coerced, and a non-integer / NaN-string / wrong-type value
/// throws synchronously (RangeError [ERR_OUT_OF_RANGE] or
/// TypeError [ERR_INVALID_ARG_TYPE]). The *stored* value is the coerced
/// integer, so `process.exitCode = "2"` reads back as the number `2`. We
/// reuse the same `validate_exit_code` the `process.exit(code)` path uses
/// (#1350 / #6666).
///
/// Returns `value` (the *original* RHS) so the call site uses it as the
/// assignment-expression result: JS yields the assigned value *before* the
/// setter's coercion, so `(process.exitCode = "2") === "2"`. That also keeps
/// the codegen path uniform with other `js_*` runtime helpers that return
/// f64 — see `lower_call/extern_func.rs:330` for the direct-call path.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_exit_code_set(value: f64) -> f64 {
    match validate_exit_code(value) {
        Some(code) => store_exit_code(code),
        // Nullish (`process.exitCode = null` / `undefined`) resets to the
        // unset state, so natural exit falls back to 0.
        None => PROCESS_EXIT_CODE.with(|c| c.set(JSValue::undefined().bits())),
    }
    value
}

/// Store an already validated `process.exitCode`.
pub(crate) fn store_exit_code(code: i32) {
    PROCESS_EXIT_CODE.with(|c| c.set(JSValue::number(code as f64).bits()));
}

/// Resolve the process's final exit status from the stored `process.exitCode`.
///
/// Used on **natural** termination — the event loop drained and generated
/// `main` returned with no explicit `process.exit()` call — and as the
/// fallback for a bare `process.exit()` (#6666). The cell holds either
/// `undefined` (never set / reset → 0) or an already-validated integer (the
/// setter coerced it), so no re-validation is needed here. Truncating to
/// `i32` mirrors what `_exit()` does with the value; the OS then reduces it
/// to the 0-255 wait-status byte, matching Node's modulo-256 (e.g.
/// `process.exitCode = 257` → status 1, `= -1` → 255).
#[unsafe(no_mangle)]
pub extern "C" fn js_process_pending_exit_code() -> i32 {
    let jv = JSValue::from_bits(PROCESS_EXIT_CODE.with(|c| c.get()));
    if jv.is_undefined() || jv.is_null() {
        return 0;
    }
    jv.as_number() as i32
}

// The natural-exit epilogue emits a call to `js_process_pending_exit_code`
// unconditionally into generated `_main`, but the only other caller inside the
// runtime is `js_process_exit`'s nullish fallback. Anchor the symbol so the
// auto-optimize whole-program dead-strip cannot drop it (same guard the
// unhandled-rejection reporter uses, #4876).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_PROCESS_PENDING_EXIT_CODE: extern "C" fn() -> i32 = js_process_pending_exit_code;

/// Set an environment variable. Backs `process.env.X = v` (#1344).
///
/// Reads use the current agent's native backing. Coerce once, then mirror
/// only the changed field so retained aliases observe local writes without
/// rebuilding unrelated environment strings.
///
/// On unset (calling code routes `delete process.env.X` here too if
/// it lowers the delete to `process.env.X = undefined` — the empty
/// SAFE-EMPTY-STRING vs unset distinction is handled by
/// `js_removeenv` below, which the delete path can call directly).
#[unsafe(no_mangle)]
pub extern "C" fn js_setenv(name_ptr: *const StringHeader, value: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name = scope.root_string_ptr(name_ptr);
    let value = scope.root_nanbox_f64(value);
    match replaced_env() {
        Some(env) => {
            let name = boxed_name(&name);
            crate::value::js_dyn_index_set_strict(env, name, value.get_nanbox_f64(), 1);
        }
        None => name.with_const_ptr(|name| set_environment(name, value.get_nanbox_f64())),
    }
}

/// [`js_setenv`] for the environment, whatever `process.env` names.
pub(crate) fn set_environment(name_ptr: *const StringHeader, value: f64) {
    crate::effect!(host_write, env);
    use crate::value::js_jsvalue_to_string;
    unsafe {
        if crate::symbol::js_is_symbol(value) != 0 {
            refuse_env_symbol();
        }
        let name = match env_name_from_header(name_ptr) {
            Some(name) => name,
            None => return,
        };
        if !env_name_is_settable(&name) {
            return;
        }

        // Coerce value to string. js_jsvalue_to_string handles
        // numbers/booleans/null/undefined and returns a *mut StringHeader.
        let value_str_hdr = js_jsvalue_to_string(value);
        if value_str_hdr.is_null() {
            // Defensive: null shouldn't happen for non-undefined inputs,
            // but if it does we silently no-op rather than crash. The
            // `= undefined` case is intentionally rare in practice.
            return;
        }

        let scope = crate::gc::RuntimeHandleScope::new();
        let mut rooted_value = scope.root_string_ptr(value_str_hdr);

        // Read the string bytes back into a Rust &str directly off the
        // StringHeader payload — same layout as `js_getenv` uses for the
        // name above.
        let v_len = (*value_str_hdr).byte_len as usize;
        let v_data = (value_str_hdr as *const u8).add(std::mem::size_of::<StringHeader>());
        let v_bytes = std::slice::from_raw_parts(v_data, v_len);
        let v_str = match std::str::from_utf8(v_bytes) {
            Ok(s) => s,
            Err(_) => return,
        };
        // The process environment holds C strings, so node keeps the text
        // before a NUL.
        let before_nul = match super::environment::current() {
            super::environment::Environment::Os => v_str.split_once('\0'),
            _ => None,
        }
        .map(|(kept, _)| kept.to_owned());
        let v_str = before_nul.as_deref().unwrap_or(v_str);
        // Windows treats names case-insensitively but preserves one spelling
        // in the environment block. Keep the materialized object's first-seen
        // spelling instead of appending an enumerable alias such as both
        // `Path` and `PATH`.
        let cache_name = env_cache_name_for_set(&name);
        super::environment::set(&name, v_str);
        if let Some(kept) = &before_nul {
            rooted_value =
                scope.root_string_ptr(js_string_from_bytes(kept.as_ptr(), kept.len() as u32));
        }
        let cached = CACHED_ENV.with(|c| c.get());
        if cached != 0.0 {
            let object = scope.root_nanbox_f64(cached);
            let key = scope.root_string_ptr(js_string_from_bytes(
                cache_name.as_ptr(),
                cache_name.len() as u32,
            ));
            with_env_cache_mutation(|| {
                key.with_const_ptr(|key| {
                    // A definition: no inherited setter runs, as in node.
                    rooted_value.with_const_ptr::<StringHeader, _>(|value| {
                        crate::object::object_ops::define_property_force_store_value(
                            crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                                as *mut crate::ObjectHeader,
                            key,
                            crate::value::js_nanbox_string(value as i64),
                        )
                    })
                });
            });
        }
    }
}

// #1344: `js_setenv` / `js_removeenv` are emitted by codegen for
// `process.env.X = v` and `delete process.env.X`, but nothing in the Rust
// crate graph references them. The default `.a` staticlib keeps `#[unsafe(no_mangle)]`
// exports via staticlib-export semantics, but the auto-optimize build round-
// trips the runtime through whole-program LLVM bitcode and is free to
// internalize + dead-strip an unreferenced symbol — leaving the codegen call
// dangling (`Undefined symbols: _js_setenv` at final link, which is exactly
// how #1344's acceptance test still failed on main). The `#[used]` statics
// below pin a retained reference edge so both survive every link mode. See
// the same pattern in `value/dyn_index.rs`.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_SETENV: extern "C" fn(*const StringHeader, f64) = js_setenv;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_REMOVEENV: extern "C" fn(*const StringHeader) = js_removeenv;
// #3120: codegen emits `js_module_find_package_json` only from generated `.o`,
// so pin a retained reference edge for the auto-optimize whole-program build.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_FIND_PACKAGE_JSON: extern "C" fn(f64, f64, f64) -> f64 =
    js_module_find_package_json;
// node:module helper-state APIs are codegen-emitted from generated `.o`, so pin
// retained reference edges for the auto-optimize whole-program build.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_ENABLE_COMPILE_CACHE: extern "C" fn(f64) -> f64 =
    js_module_enable_compile_cache;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_FLUSH_COMPILE_CACHE: extern "C" fn() -> f64 = js_module_flush_compile_cache;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_GET_COMPILE_CACHE_DIR: extern "C" fn() -> f64 =
    js_module_get_compile_cache_dir;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_GET_SOURCE_MAPS_SUPPORT: extern "C" fn() -> f64 =
    js_module_get_source_maps_support;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_SET_SOURCE_MAPS_SUPPORT: extern "C" fn(f64, f64) -> f64 =
    js_module_set_source_maps_support;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_STRIP_TYPESCRIPT_TYPES: extern "C" fn(f64, f64) -> f64 =
    js_module_strip_typescript_types;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_REGISTER: extern "C" fn(f64, f64, f64) -> f64 = js_module_register;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_REGISTER_HOOKS: extern "C" fn(f64) -> f64 = js_module_register_hooks;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_DYNAMIC_IMPORT_APPLY_HOOKS: extern "C" fn(f64) -> f64 =
    js_module_dynamic_import_apply_hooks;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_MODULE_NEW: extern "C" fn(f64, f64) -> f64 = js_module_module_new;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_FIND_PATH: extern "C" fn(f64, f64, f64) -> f64 = js_module_find_path;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_INIT_PATHS: extern "C" fn() -> f64 = js_module_init_paths;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_LOAD: extern "C" fn(f64, f64, f64) -> f64 = js_module_load;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_NODE_MODULE_PATHS: extern "C" fn(f64) -> f64 = js_module_node_module_paths;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_PRELOAD_MODULES: extern "C" fn(f64) -> f64 = js_module_preload_modules;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_RESOLVE_FILENAME: extern "C" fn(f64, f64, f64, f64) -> f64 =
    js_module_resolve_filename;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_MODULE_RESOLVE_LOOKUP_PATHS: extern "C" fn(f64, f64) -> f64 =
    js_module_resolve_lookup_paths;

/// Unset an environment variable. Backs `delete process.env.X` (#1344).
#[unsafe(no_mangle)]
pub extern "C" fn js_removeenv(name_ptr: *const StringHeader) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let name = scope.root_string_ptr(name_ptr);
    match replaced_env() {
        Some(env) => {
            crate::object::delete_dynamic_value(env, boxed_name(&name));
        }
        None => name.with_const_ptr(remove_from_environment),
    }
}

fn remove_from_environment(name_ptr: *const StringHeader) {
    crate::effect!(host_write, env);
    unsafe {
        let name = match env_name_from_header(name_ptr) {
            Some(name) => name,
            None => return,
        };
        if !env_name_is_settable(&name) {
            return;
        }
        let cache_name = env_cache_name_for_remove(&name);
        super::environment::remove(&name);
        let cached = CACHED_ENV.with(|c| c.get());
        if cached != 0.0 {
            let scope = crate::gc::RuntimeHandleScope::new();
            let object = scope.root_nanbox_f64(cached);
            let key = scope.root_string_ptr(js_string_from_bytes(
                cache_name.as_ptr(),
                cache_name.len() as u32,
            ));
            with_env_cache_mutation(|| {
                key.with_const_ptr(|key| {
                    crate::object::js_object_delete_field(
                        crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                            as *mut crate::ObjectHeader,
                        key,
                    )
                })
            });
        }
    }
}

/// `process.env` as a materialized JS object.
///
/// Built empty and lazily: taking the object reads no variable. The rooted
/// cache preserves object identity; every enumeration fills the field mirror
/// from the current agent's effective environment (`refresh_process_env`),
/// which also observes mutations made by agents sharing the native backing.
///
/// Returns an f64 NaN-boxed POINTER_TAG value so the codegen can hand
/// it straight to subsequent PropertyGet dispatch.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_env() -> f64 {
    replaced_env().unwrap_or_else(environment_object)
}

/// Reads the property `env` of `process` once the program wrote it. A slot, so
/// that a program without the object `process` does not link its module tables.
static REPLACED_ENV_READ: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// The program assigned, defined or deleted `process.env`. `read` answers
/// `None` on a thread that did not.
pub(crate) fn note_env_replaced(read: fn() -> Option<f64>) {
    REPLACED_ENV_READ.store(std::hint::black_box(read as *mut ()), Ordering::Release);
    super::env_cache::note_replaced();
}

/// What `process.env` names on this thread, when that is not [`environment_object`].
pub(crate) fn replaced_env() -> Option<f64> {
    let read = REPLACED_ENV_READ.load(Ordering::Acquire);
    if read.is_null() {
        return None;
    }
    // SAFETY: only `note_env_replaced` stores here, and it stores this type.
    let read: fn() -> Option<f64> = unsafe { std::mem::transmute(read) };
    read()
}

fn boxed_name(name: &crate::gc::RuntimeHandle<'_>) -> f64 {
    name.with_const_ptr::<StringHeader, _>(|name| crate::value::js_nanbox_string(name as i64))
}

/// The object over the environment that `process.env` names at the start.
pub(crate) fn environment_object() -> f64 {
    // SNAP census: the env object and the IPC probe are the runtime's own
    // population (init 0); the program taking the object is
    // `snap_census::env_object`, not a host read (design §2.10.3).
    #[cfg(perry_gc_instruments)]
    {
        let boxed = {
            let _census = crate::snap_census::runtime_scope();
            js_process_env_impl()
        };
        crate::snap_census::env_object(boxed);
        return boxed;
    }
    #[cfg(not(perry_gc_instruments))]
    js_process_env_impl()
}

thread_local! {
    /// The materialized `process.env` object.
    ///
    /// **This is a GC root, and must stay one (#7231).** The object is
    /// `js_object_alloc`'d in the NURSERY by `js_process_env_impl`, and this
    /// cell is the only reference to it: `process.env` is not a field on the
    /// `process` object, it is a `js_process_env()` call that returns the
    /// cache. Before `scan_process_env_cache_roots_mut` existed the first
    /// minor collection swept or evacuated it, and every later
    /// `process.env.X = v` wrote through a dangling pointer into abandoned
    /// memory — so `Object.keys(process.env)` / spread / `for…in` after any
    /// collection saw a stale key set, and under an evacuating minor the write
    /// landed in whatever object was recycled into those bytes.
    ///
    /// Not a stale-register defect: the cache goes wrong at collection #0 and
    /// stays wrong, which is why its reproducer is 10/10 rather than
    /// intermittent (#7226).
    static CACHED_ENV: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
    /// Prevent the cached object's internal mirror update from re-entering the
    /// `process.env` object hooks and calling `set_var` / `remove_var` again.
    static ENV_CACHE_MUTATION: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Root + rewrite the cached `process.env` object.
///
/// Mirrors `scan_process_finalization_roots_mut`, the sibling
/// materialize-once cache that was already registered — the omission this
/// closes is that the two idioms are identical and only one of them was a
/// root.
pub(crate) fn scan_process_env_cache_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    CACHED_ENV.with(|cell| {
        let mut value = cell.get();
        if value != 0.0 && visitor.visit_nanbox_f64_slot(&mut value) {
            cell.set(value);
        }
    });
    super::env_cache::scan_roots_mut(visitor);
}

#[cfg(windows)]
thread_local! {
    /// Folded Windows name -> first spelling exposed through Object.keys().
    static ENV_KEY_CASING: std::cell::RefCell<HashMap<String, String>> =
        std::cell::RefCell::new(HashMap::new());
}

unsafe fn env_name_from_header(name_ptr: *const StringHeader) -> Option<String> {
    if name_ptr.is_null() || (name_ptr as usize) < 0x1000 {
        return None;
    }
    let len = unsafe { (*name_ptr).byte_len as usize };
    let data_ptr = unsafe { (name_ptr as *const u8).add(std::mem::size_of::<StringHeader>()) };
    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data_ptr, len) })
        .ok()
        .map(str::to_owned)
}

fn with_env_cache_mutation<R>(f: impl FnOnce() -> R) -> R {
    ENV_CACHE_MUTATION.with(|active| crate::exception::with_flag_set(active, f))
}

fn env_cache_mutation_active() -> bool {
    ENV_CACHE_MUTATION.with(|active| active.get())
}

#[cfg(any(windows, test))]
fn windows_env_key_identity(name: &str) -> String {
    name.to_uppercase()
}

#[cfg(windows)]
fn existing_windows_env_name(name: &str) -> Option<String> {
    let identity = windows_env_key_identity(name);
    super::environment::current()
        .entries()
        .into_iter()
        .find(|(candidate, _)| windows_env_key_identity(candidate) == identity)
        .map(|(candidate, _)| candidate)
}

#[cfg(windows)]
fn env_cache_name_for_set(name: &str) -> String {
    if !matches!(
        super::environment::current(),
        super::environment::Environment::Os
    ) {
        return name.to_string();
    }
    let identity = windows_env_key_identity(name);
    ENV_KEY_CASING.with(|casing| {
        let mut casing = casing.borrow_mut();
        if let Some(existing) = casing.get(&identity) {
            return existing.clone();
        }
        let display = existing_windows_env_name(name).unwrap_or_else(|| name.to_string());
        casing.insert(identity, display.clone());
        display
    })
}

#[cfg(not(windows))]
fn env_cache_name_for_set(name: &str) -> String {
    name.to_string()
}

#[cfg(windows)]
fn env_cache_name_for_remove(name: &str) -> String {
    if !matches!(
        super::environment::current(),
        super::environment::Environment::Os
    ) {
        return name.to_string();
    }
    let identity = windows_env_key_identity(name);
    ENV_KEY_CASING.with(|casing| {
        casing
            .borrow_mut()
            .remove(&identity)
            .or_else(|| existing_windows_env_name(name))
            .unwrap_or_else(|| name.to_string())
    })
}

#[cfg(not(windows))]
fn env_cache_name_for_remove(name: &str) -> String {
    name.to_string()
}

/// Node's `process.env` refuses to be made less than extensible.
pub(crate) fn refuse_env_integrity(value: f64, message: &str) {
    if is_process_env_ptr(value.to_bits() as usize) {
        crate::collection_iter::throw_type_error(message);
    }
}

/// A variable's name and its value are strings: a Symbol converts to none.
pub(crate) fn refuse_env_symbol() -> ! {
    crate::collection_iter::throw_type_error("Cannot convert a Symbol value to a string")
}

/// Is `value` the live `process.env` object? Writes to it must reach the real
/// environment (`js_setenv`), not just the cached field bag: `process.env.X`
/// READS lower to `js_getenv`, so a field-only store is invisible.
/// `Object.assign(process.env, parsed)` is how `@next/env` loads `.env` files —
/// under Perry the keys landed in the object and every read still returned
/// `undefined`, so a Next.js standalone server saw NONE of its `.env` config
/// (myairank: `process.env.DATABASE_URL` undefined ⇒ mysql2 connected with an
/// empty user/database and the MySQL handshake timed out).
pub fn is_process_env_object(value: f64) -> bool {
    let cached = CACHED_ENV.with(|c| c.get());
    cached != 0.0 && cached.to_bits() == value.to_bits()
}

/// True when `addr` is the heap address of the cached `process.env` object.
///
/// The pointer form of [`is_process_env_object`], for call sites that have
/// already unboxed the target (`Object.assign`'s write funnel).
/// Sticky: has a `process.env` object ever been materialised in this process?
/// See [`is_process_env_ptr`].
static ANY_PROCESS_ENV_OBJECT: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub fn is_process_env_ptr(addr: usize) -> bool {
    // Asked once per dynamic property read, from `native_get::try_data_get_bytes`.
    // Reading `CACHED_ENV` is a thread-local access — `_tlv_get_addr` was 14.1%
    // of an `o[k]` loop with half of it from here — and in a program that never
    // materialises `process.env` the answer is always `false`. The latch is set
    // the moment such an object is created, so the TLS is touched only once one
    // exists. Monotone and never cleared: a stale `true` costs the old TLS read,
    // never a wrong answer. `AtomicBool` holds no heap pointer, so not a GC root.
    if !ANY_PROCESS_ENV_OBJECT.load(std::sync::atomic::Ordering::Acquire) {
        return false;
    }
    let cached = CACHED_ENV.with(|c| c.get());
    if cached == 0.0 {
        return false;
    }
    let addr = if (addr as u64) >> 48 == 0x7FFD {
        addr & crate::value::POINTER_MASK as usize
    } else {
        addr
    };
    let is_env = crate::value::js_nanbox_get_pointer(cached) as usize == addr;
    debug_assert!(
        !is_env || unsafe { crate::object::proto_validity::object_is_exotic_read_receiver(addr) },
        "the process.env object without OBJECT_META_FLAG_EXOTIC_READ_RECEIVER: \
         it was published without the registration that sets it"
    );
    is_env
}

/// Intercept a generic property read on an aliased `process.env` object.
///
/// Direct `process.env.KEY` reads are lowered to `js_getenv_value`, but reads
/// through `const env = process.env` use the ordinary object getter. Routing
/// both through the effective backing preserves private Worker state.
pub(crate) fn process_env_get_field(
    obj: *const crate::ObjectHeader,
    key: *const StringHeader,
) -> Option<JSValue> {
    if !is_process_env_ptr(obj as usize) {
        return None;
    }
    let value = js_getenv(key);
    if value.is_null() {
        // Remove a stale mirror slot before declining to the prototype path.
        // Deleting this ordinary field runs no JS or GC allocation.
        if unsafe { crate::object::own_data_field_by_name(obj, key) }.is_some() {
            with_env_cache_mutation(|| crate::object::js_object_delete_field(obj.cast_mut(), key));
        }
        None
    } else {
        Some(JSValue::string_ptr(value))
    }
}

/// Intercept a generic property write on an aliased `process.env` object.
pub(crate) fn process_env_set_field(
    obj: *mut crate::ObjectHeader,
    key: *const StringHeader,
    value: f64,
) -> bool {
    if env_cache_mutation_active() || !is_process_env_ptr(obj as usize) {
        return false;
    }
    set_environment(key, value);
    true
}

/// Does a store on `addr` belong to [`process_env_set_field`]? `false` for the
/// mirror's own writes.
pub(crate) fn process_env_takes_store(addr: usize) -> bool {
    is_process_env_ptr(addr) && !env_cache_mutation_active()
}

/// Intercept a generic property delete on an aliased `process.env` object.
pub(crate) fn process_env_delete_field(
    obj: *mut crate::ObjectHeader,
    key: *const StringHeader,
) -> Option<i32> {
    if env_cache_mutation_active() || !is_process_env_ptr(obj as usize) {
        return None;
    }
    remove_from_environment(key);
    Some(1)
}

/// Presence comes from the effective backing, not stale mirror slots.
pub(crate) fn process_env_has_field(
    obj: *const crate::ObjectHeader,
    key: *const StringHeader,
) -> Option<bool> {
    if !is_process_env_ptr(obj as usize) {
        return None;
    }
    let name = unsafe { env_name_from_header(key) };
    #[cfg(perry_gc_instruments)]
    if let Some(name) = &name {
        crate::snap_census::env_has(name, super::environment::contains(name));
    }
    Some(name.is_some_and(|name| super::environment::contains(&name)))
}

/// `std::env::set_var` PANICS — and, being called from an `extern "C"` frame,
/// aborts the process — when the name is empty, contains `=`, or contains a NUL
/// byte. `Object.assign(process.env, parsed)` feeds it arbitrary object keys, so
/// a single malformed key in a `.env` file would take the whole server down.
/// Node accepts such an assignment silently, so skip these names rather than
/// crash.
fn env_name_is_settable(name: &str) -> bool {
    !name.is_empty() && !name.contains('=') && !name.contains('\0')
}

/// Refresh only the current agent's cached mirror. Native strings are copied
/// before any allocation; neither the backing lock nor a TLS borrow spans GC.
#[inline]
pub(crate) fn refresh_process_env(value: f64) -> f64 {
    if env_cache_mutation_active() || !is_process_env_object(value) {
        return value;
    }
    refresh_process_env_object(value)
}

/// [`refresh_process_env`] of the `process.env` object itself.
#[inline(never)]
fn refresh_process_env_object(value: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(value);
    let vars: Vec<_> = super::environment::current()
        .entries()
        .into_iter()
        .map(|(name, value)| (env_cache_name_for_set(&name), value))
        .collect();
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    if crate::snap_census::runner_on_for_inputs() {
        crate::snap_census::record_input_value("env_block", &vars);
    }
    let names: std::collections::HashSet<_> = vars.iter().map(|(name, _)| name.as_str()).collect();
    with_env_cache_mutation(|| {
        let keys = scope.root_raw_mut_ptr(crate::object::js_object_keys(
            crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                as *const crate::ObjectHeader,
        ));
        let len = keys.with_const_ptr::<crate::array::ArrayHeader, _>(|array| {
            crate::array::js_array_length(array)
        });
        let mut reorder = len as usize != vars.len();
        for index in 0..len {
            let key = keys.with_const_ptr::<crate::array::ArrayHeader, _>(|keys| {
                crate::array::js_array_get_f64(keys, index)
            });
            let key = scope.root_nanbox_f64(key);
            let name = crate::validators::received::read_js_string_pub(key.get_nanbox_f64());
            reorder |= vars
                .get(index as usize)
                .is_none_or(|(native, _)| native != &name);
            if !names.contains(name.as_str()) {
                let key = scope.root_string_ptr(crate::value::js_get_string_pointer_unified(
                    key.get_nanbox_f64(),
                ) as *const StringHeader);
                key.with_const_ptr(|key| {
                    crate::object::js_object_delete_field(
                        crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                            as *mut crate::ObjectHeader,
                        key,
                    )
                });
            }
        }
        for (name, value) in &vars {
            let stored = unsafe {
                crate::object::js_object_record_get_by_bytes(
                    crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                        as *const crate::ObjectHeader,
                    name.as_ptr(),
                    name.len(),
                )
            };
            let unchanged =
                unsafe { crate::string::js_string_key_matches_bytes(stored, value.as_bytes()) };
            if unchanged && !reorder {
                continue;
            }
            // A native delete/reinsert can change order without changing the
            // mirror's membership. Retain its actual string across rebuilding.
            let stored = unchanged.then(|| scope.root_nanbox_f64(f64::from_bits(stored.bits())));
            let key = scope.root_string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32));
            let val = stored.map_or_else(
                || {
                    crate::value::js_nanbox_string(js_string_from_bytes(
                        value.as_ptr(),
                        value.len() as u32,
                    ) as i64)
                },
                |stored| stored.get_nanbox_f64(),
            );
            let val = scope.root_nanbox_f64(val);
            key.with_const_ptr(|key| unsafe {
                let obj = crate::value::js_nanbox_get_pointer(object.get_nanbox_f64())
                    as *mut crate::ObjectHeader;
                if reorder {
                    crate::object::js_object_delete_field(obj, key);
                }
                // The mirror owns native data fields. Writing one must not
                // invoke an inherited JavaScript setter.
                crate::object::object_ops::define_property_force_store_value(
                    obj,
                    key,
                    val.get_nanbox_f64(),
                );
            });
        }
    });
    object.get_nanbox_f64()
}

fn js_process_env_impl() -> f64 {
    super::ipc_hooks::ensure_initialized();
    let cached = CACHED_ENV.with(|c| c.get());
    if cached != 0.0 {
        return cached;
    }
    let census_mark = crate::snap_census::env_storage_begin();
    let obj = crate::realm_decl! { birth crate::object::js_object_alloc(0, crate::object::INLINE_SLOT_FLOOR as u32); realm { process.env, kind = exotic, members = { }, values = string; } };
    crate::snap_census::env_storage_end(census_mark, obj as usize);
    let boxed = f64::from_bits(JSValue::pointer(obj as *const u8).bits());
    unsafe { crate::object::proto_validity::mark_exotic_read_receiver(obj as usize) };
    CACHED_ENV.with(|c| c.set(boxed));
    ANY_PROCESS_ENV_OBJECT.store(true, std::sync::atomic::Ordering::Release);
    // Node's `process.env` is an interceptor object: getting it reads no
    // variable. Host data enters only through the observing funnels (by-name
    // reads, and `refresh_process_env` at enumeration).
    boxed
}

/// process.threadCpuUsage(prior?) -> object { user, system } in microseconds.
/// CPU time consumed by the current thread. Uses CLOCK_THREAD_CPUTIME_ID
/// (available on macOS 10.12+ and Linux). Platforms without the clock get
/// 0.0 for both fields.
#[unsafe(no_mangle)]
pub extern "C" fn js_process_thread_cpu_usage(prior: f64) -> f64 {
    let (mut user_us, mut system_us) = read_thread_cpu_micros();
    if let Some((prev_user, prev_system)) = validate_cpu_usage_prior(prior) {
        user_us -= prev_user;
        system_us -= prev_system;
    }

    crate::object::runtime_layouts::runtime_record!(obj, RECORD_Q436_0);
    obj.set(0, JSValue::from_bits((user_us).to_bits()));
    obj.set(1, JSValue::from_bits((system_us).to_bits()));
    f64::from_bits(JSValue::pointer(obj.finish() as *const u8).bits())
}

// `process.memoryUsage` (dispatch ("process", "memoryUsage")): a fresh
// object of five numbers (RECORD_Q439_0, prototype Object.prototype) from
// the host and heap statistics; no argument and no `this` is read, nothing
// is thrown.
crate::realm_decl! { "process.memoryUsage", effects = { returns(fresh(Object.prototype, fields = {rss: prim(num), heapTotal: prim(num), heapUsed: prim(num), external: prim(num), arrayBuffers: prim(num)})) } }
/// process.memoryUsage() -> object { rss, heapTotal, heapUsed, external, arrayBuffers }
/// Returns memory usage information matching Node.js API
#[unsafe(no_mangle)]
pub extern "C" fn js_process_memory_usage() -> f64 {
    let mut heap_used: u64 = 0;
    let mut heap_total: u64 = 0;
    crate::arena::js_arena_stats(&mut heap_used, &mut heap_total);

    let rss = get_rss_bytes();

    // Counters kept at the birth and release of native storage: no heap walk.
    let (external, array_buffers) = crate::gc::memory_usage_external();

    // Allocate object with 5 fields
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_Q439_0);

    // Set fields by name to match Node.js API

    obj.set(0, JSValue::from_bits((rss as f64).to_bits()));
    obj.set(1, JSValue::from_bits((heap_total as f64).to_bits()));
    obj.set(2, JSValue::from_bits((heap_used as f64).to_bits()));
    obj.set(3, JSValue::from_bits((external as f64).to_bits()));
    obj.set(4, JSValue::from_bits((array_buffers as f64).to_bits()));

    // Return as NaN-boxed pointer (convert bits to f64)
    f64::from_bits(JSValue::pointer(obj.finish() as *const u8).bits())
}

/// The function that `process.memoryUsage` carries as `rss`.
pub(crate) fn memory_usage_rss_info() -> *const crate::closure::JsFunctionInfo {
    crate::fn_info!(#[realm(process.memoryUsage.rss)] export crate::process::env_misc::process_memory_usage_rss, 0; with_name("rss"), with_declared(0))
}

/// `process.memoryUsage.rss()`.
extern "C" fn process_memory_usage_rss(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    get_rss_bytes() as f64
}

/// Read a JS string (heap `StringHeader` or inline SSO) into a Rust `String`.
pub(super) fn read_js_string_lossy(value: f64) -> String {
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const StringHeader;
    if ptr.is_null() {
        return String::new();
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
    }
}

// Codegen emits these two entry points only from generated `.o` (see the
// process native table). Pin retained-reference edges so the auto-optimize
// whole-program build doesn't internalize + dead-strip them. Same rationale
// as KEEP_JS_SETENV above.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_PROCESS_SOURCE_MAPS_ENABLED: extern "C" fn() -> f64 = js_process_source_maps_enabled;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_PROCESS_SET_SOURCE_MAPS_ENABLED: extern "C" fn(f64) -> f64 =
    js_process_set_source_maps_enabled;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_PROCESS_REF: extern "C" fn(f64) -> f64 = js_process_ref;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_PROCESS_UNREF: extern "C" fn(f64) -> f64 = js_process_unref;

#[cfg(test)]
mod env_object_tests {
    use super::*;

    const TEST_KEY: &str = "PERRY_ENV_ALIAS_RUNTIME_TEST_6622";

    #[test]
    fn windows_key_identity_is_case_insensitive() {
        assert_eq!(windows_env_key_identity("Path"), "PATH");
        assert_eq!(
            windows_env_key_identity("perry_Mixed_Case"),
            windows_env_key_identity("PERRY_mIXED_cASE")
        );
    }

    #[test]
    fn env_cache_mutation_flag_is_set_inside_and_restored_after_return() {
        assert!(!env_cache_mutation_active());
        let inner = with_env_cache_mutation(|| {
            let nested = with_env_cache_mutation(env_cache_mutation_active);
            assert!(
                env_cache_mutation_active(),
                "nesting restores the outer state"
            );
            nested
        });
        assert!(inner);
        assert!(!env_cache_mutation_active());
    }

    #[test]
    fn aliased_env_object_routes_get_set_has_and_delete_to_the_os() {
        unsafe { std::env::remove_var(TEST_KEY) };

        let env = js_process_env();
        let obj = crate::value::js_nanbox_get_pointer(env) as *mut crate::ObjectHeader;
        assert!(!obj.is_null());

        let set_key = js_string_from_bytes(TEST_KEY.as_ptr(), TEST_KEY.len() as u32);
        let value = "through-alias";
        let value_ptr = js_string_from_bytes(value.as_ptr(), value.len() as u32);
        let value_boxed = f64::from_bits(JSValue::string_ptr(value_ptr).bits());
        crate::object::js_object_set_field_by_name(obj, set_key, value_boxed);

        let lookup_name = if cfg!(windows) {
            TEST_KEY.to_ascii_lowercase()
        } else {
            TEST_KEY.to_string()
        };
        let lookup_key = js_string_from_bytes(lookup_name.as_ptr(), lookup_name.len() as u32);
        let got = crate::object::js_object_get_field_by_name(obj, lookup_key);
        assert_eq!(read_js_string_lossy(f64::from_bits(got.bits())), value);

        let key_boxed = f64::from_bits(JSValue::string_ptr(lookup_key).bits());
        assert_ne!(
            crate::value::js_is_truthy(crate::object::js_object_has_property(env, key_boxed)),
            0
        );
        assert_ne!(
            crate::value::js_is_truthy(crate::object::js_object_has_own(env, key_boxed)),
            0
        );

        assert_eq!(crate::object::js_object_delete_field(obj, lookup_key), 1);
        assert!(std::env::var_os(TEST_KEY).is_none());
        let got = crate::object::js_object_get_field_by_name(obj, set_key);
        assert!(got.is_undefined());
    }
}

#[cfg(test)]
mod process_ref_unref_tests {
    use super::*;

    /// #9202: `process.unref(t)` / `process.ref(t)` must reach the timer
    /// registry through the SAME brand-checked decode the `Timeout.prototype`
    /// thunks use (`crate::timer::timer_handle_parts`).
    ///
    /// Decoding the id as a `POINTER_TAG`-boxed small integer (low 48 bits) would yield the
    /// handle's heap address, since `setTimeout` returns an ordinary `GC_TYPE_OBJECT` with the
    /// id in `ObjectMeta.native_state`; `is_known_timer_id` would answer false and both entry
    /// points would do nothing: `process.unref(timeout)` would leave `timeout.hasRef()` true.
    #[test]
    fn ref_and_unref_reach_the_timer_registry() {
        let _serial = crate::gc::global_side_table_test_lock();
        crate::gc::ensure_gc_initialized();
        let handle =
            crate::value::js_nanbox_pointer(crate::timer::js_set_timeout_callback(0, 50_000.0));
        let (id, _) = crate::timer::timer_handle_parts(handle).expect("branded handle");
        assert_eq!(
            crate::timer::js_timer_has_ref(id),
            1,
            "fixture must start proven: a new timer is ref'd"
        );

        js_process_unref(handle);
        assert_eq!(
            crate::timer::js_timer_has_ref(id),
            0,
            "process.unref() must clear the registry's ref state"
        );

        js_process_ref(handle);
        assert_eq!(
            crate::timer::js_timer_has_ref(id),
            1,
            "process.ref() must set it back"
        );

        // A non-handle argument stays the documented no-op (node returns
        // `undefined` and touches nothing).
        assert!(js_process_unref(1.0).to_bits() == crate::value::TAG_UNDEFINED);
        assert!(js_process_ref(std::f64::consts::PI).to_bits() == crate::value::TAG_UNDEFINED);

        crate::timer::clearTimeout(id);
    }
}

#[cfg(test)]
#[path = "warning_tests.rs"]
mod warning_tests;
