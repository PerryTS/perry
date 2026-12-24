use super::*;

use std::process::Command;

use sync_run::{
    cp_read_async_run_options, cp_read_spawn_sync_run_options, cp_read_sync_stdio_run_options,
    cp_run_to_completion,
};

use crate::buffer::StringTooLong;
use crate::closure::{
    js_closure_alloc, js_closure_get_capture_ptr, js_closure_set_capture_ptr, ClosureHeader,
};
use crate::object::ObjectHeader;
use crate::string::StringHeader;
use crate::value::JSValue;

// `execSync(command, options)`: rule R-SPAWN (reactor.rs); options are arg 1.
crate::realm_decl! { "node:child_process.execSync", effects = { coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(values(arg(1))); coerce(values(arg(1)), ShallowInspect); path(field(arg(1), cwd)); coerce(field(arg(1), env), OwnKeys); coerce(values(field(arg(1), env)), ToPrimitive); coerce(values(proto(field(arg(1), env))), ToPrimitive); stores(prim(str) -> field(field(arg(1), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(1), env), NODE_OPTIONS)); reads(field(elems(field(arg(1), stdio)), fd), field(elems(field(arg(1), stdio)), _handle)); reads(field(field(arg(1), signal), aborted), field(field(arg(1), signal), reason)); calls(field(field(arg(1), signal), addEventListener), this = field(arg(1), signal), args = [prim(str), unknown, fresh(Object.prototype)]); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | unknown); stores(fresh); returns(prim(str) | fresh(Buffer.prototype) | prim(null)) } }
/// `child_process.execSync(command[, options])` — run through the shell and
/// return stdout (a Buffer by default, a string with an `encoding` option).
/// On a non-zero exit (or spawn failure) Node throws an Error carrying
/// `status`/`signal`/`pid`/`output`/`stdout`/`stderr`/`cmd`, so this diverges
/// via `js_throw` rather than returning. Returns a NaN-boxed value. #1937/#1938.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_exec_sync(cmd_ptr: *const StringHeader, options: f64) -> f64 {
    cp_sync_settle(exec_sync(cmd_ptr, options))
}

/// The body of [`js_child_process_exec_sync`]; what it throws is returned so
/// the captured output is released first.
fn exec_sync(cmd_ptr: *const StringHeader, options: f64) -> Result<f64, CpSyncThrow> {
    cp_require_process_support();
    // The command is copied out before anything else: an inline command
    // arrives in a `js_ffi_arg_ptr` scratch header, which the next strips on
    // this thread reuse, and every option Get below can run a getter.
    let cmd_str = unsafe { cp_read_command(cmd_ptr) };
    // `options` is the operand's JS value (an inline string has no address).
    let opts_val = cp_options_value(options);
    // `encoding` and every later option is a Get that can run a getter and
    // collect: the options are read back from their root.
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    let mode = cp_read_output_mode(opts_val, false);

    let Some(cmd_str) = cmd_str else {
        return Ok(cp_box_output(b"", &mode));
    };
    validate::cp_validate_no_null_bytes("command", &cmd_str);

    // Execute the command using the shell, honoring `cwd`/`env` options.
    let mut command = options::cp_shell_command(&cmd_str, opts.get_nanbox_f64());
    cp_apply_options(&mut command, opts.get_nanbox_f64());

    let run_options = cp_read_sync_stdio_run_options(opts.get_nanbox_f64());
    let run = cp_run_to_completion(command, &run_options);
    cp_sync_result(&run, &cmd_str, &mode)
}

/// The bytes of the command string `cmd_ptr` names, or `None` for a null
/// pointer (no command).
///
/// # Safety
/// `cmd_ptr` is null or a live `StringHeader` (a heap string or a
/// `js_ffi_arg_ptr` scratch header).
unsafe fn cp_read_command(cmd_ptr: *const StringHeader) -> Option<String> {
    if cmd_ptr.is_null() {
        return None;
    }
    Some(unsafe { cp_read_string_header(cmd_ptr as i64) })
}

/// Box a finished sync run's output and settle it: stdout, or the failure
/// error. Node decodes both streams first, so either one too long to be a
/// string throws `ERR_STRING_TOO_LONG` whatever the exit status.
fn cp_sync_result(run: &sync_run::CpRun, cmd: &str, mode: &CpOutput) -> Result<f64, CpSyncThrow> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdout_box = scope.root_nanbox_f64(cp_box_run_output(&run.stdout, run.stdout_piped, mode)?);
    let stderr_box = scope.root_nanbox_f64(cp_box_run_output(&run.stderr, run.stderr_piped, mode)?);
    if run.success() {
        return Ok(stdout_box.get_nanbox_f64());
    }
    Err(CpSyncThrow::Error(cp_sync_error(
        run,
        cmd,
        stdout_box.get_nanbox_f64(),
        stderr_box.get_nanbox_f64(),
    )))
}

// `spawnSync`: rule R-SPAWN (reactor.rs, above js_child_process_spawn_streams).
crate::realm_decl! { "node:child_process.spawnSync", effects = { coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(arg(1)); coerce(elems(arg(1)), ToPrimitive); coerce(arg(1), ShallowInspect); reads(values(arg(1))); coerce(values(arg(1)), ShallowInspect); path(field(arg(1), cwd)); coerce(field(arg(1), env), OwnKeys); coerce(values(field(arg(1), env)), ToPrimitive); coerce(values(proto(field(arg(1), env))), ToPrimitive); stores(prim(str) -> field(field(arg(1), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(1), env), NODE_OPTIONS)); reads(field(elems(field(arg(1), stdio)), fd), field(elems(field(arg(1), stdio)), _handle)); reads(field(field(arg(1), signal), aborted), field(field(arg(1), signal), reason)); calls(field(field(arg(1), signal), addEventListener), this = field(arg(1), signal), args = [prim(str), unknown, fresh(Object.prototype)]); reads(values(arg(2))); coerce(values(arg(2)), ShallowInspect); path(field(arg(2), cwd)); coerce(field(arg(2), env), OwnKeys); coerce(values(field(arg(2), env)), ToPrimitive); coerce(values(proto(field(arg(2), env))), ToPrimitive); stores(prim(str) -> field(field(arg(2), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(2), env), NODE_OPTIONS)); reads(field(elems(field(arg(2), stdio)), fd), field(elems(field(arg(2), stdio)), _handle)); reads(field(field(arg(2), signal), aborted), field(field(arg(2), signal), reason)); calls(field(field(arg(2), signal), addEventListener), this = field(arg(2), signal), args = [prim(str), unknown, fresh(Object.prototype)]); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype)); stores(fresh); returns(fresh(Object.prototype, fields = {error: unknown | prim(undefined), status: prim(num | null), signal: prim(str | null), output: fresh(Array.prototype, elems = [prim(null) | prim(str) | fresh(Buffer.prototype)]) | prim(null), pid: prim(num), stdout: prim(str) | fresh(Buffer.prototype) | prim(null | undefined), stderr: prim(str) | fresh(Buffer.prototype) | prim(null | undefined)})) } }
/// `child_process.spawnSync(command[, args][, options])` — run the file
/// directly and return the full Node result object: `status`, `signal`,
/// `output` (`[null, stdout, stderr]`), `pid`, `stdout`, `stderr`, and
/// `error` (first, only on spawn failure). `stdout`/`stderr` are Buffers by default
/// (strings with an `encoding` option). #1936/#1937.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_spawn_sync(
    cmd_ptr: *const StringHeader,
    args: f64,
    options: f64,
) -> *mut ObjectHeader {
    cp_sync_settle(spawn_sync(cmd_ptr, args, options))
}

/// The body of [`js_child_process_spawn_sync`]; an output too long to decode
/// is returned so the captured output is released before the throw.
fn spawn_sync(
    cmd_ptr: *const StringHeader,
    args: f64,
    options: f64,
) -> Result<*mut ObjectHeader, CpSyncThrow> {
    cp_require_process_support();
    if cmd_ptr.is_null() {
        return Ok(std::ptr::null_mut());
    }

    let cmd_str = unsafe {
        let cmd_len = (*cmd_ptr).byte_len as usize;
        let cmd_data = (cmd_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        String::from_utf8_lossy(std::slice::from_raw_parts(cmd_data, cmd_len)).into_owned()
    };
    validate::cp_validate_no_null_bytes("file", &cmd_str);
    // Every argument and every option is a Get that can run a getter and
    // collect: the options are read back from their root, and the arguments
    // are copied out before the first option, as node's
    // `normalizeSpawnArguments` does.
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(cp_options_from_args(args, options));
    let arg_strs = cp_args_from_value(validate::cp_validate_args(args));
    let mode = cp_read_output_mode(opts.get_nanbox_f64(), false);

    // Build command (run the file directly — spawnSync does not use a shell
    // unless `shell` is set).
    let command = cp_build_command(&cmd_str, &arg_strs, opts.get_nanbox_f64());
    let run_options = cp_read_spawn_sync_run_options(opts.get_nanbox_f64());
    let run = cp_run_to_completion(command, &run_options);

    let spawn_failed_before_pid = run.spawn_error.is_some() && run.pid.is_none();
    // The result is a `SPAWN_SYNC_RESULT` record: node's order is
    // error,status,signal,output,pid,stdout,stderr, and `error` is present
    // only on a spawn failure. Its slot keeps the hole otherwise, so the key
    // is absent (`object::key_view`). The builder roots every value cell
    // across the allocations below.
    use crate::object::runtime_layouts::spawn_sync_slot as slot;
    crate::object::runtime_layouts::runtime_record!(result, SPAWN_SYNC_RESULT);
    let set = |s: u32, value: f64| result.set(s, JSValue::from_bits(value.to_bits()));
    set(slot::ERROR, f64::from_bits(crate::value::TAG_HOLE));
    let stdout_box = if spawn_failed_before_pid {
        cp_undefined()
    } else if !run.stdout_piped {
        TAG_NULL_F64
    } else {
        cp_try_box_output(&run.stdout, &mode)?
    };
    set(slot::STDOUT, stdout_box);
    let stderr_box = if spawn_failed_before_pid {
        cp_undefined()
    } else if !run.stderr_piped {
        TAG_NULL_F64
    } else {
        cp_try_box_output(&run.stderr, &mode)?
    };
    set(slot::STDERR, stderr_box);
    let output = if spawn_failed_before_pid {
        TAG_NULL_F64
    } else {
        let stdout_box = f64::from_bits(result.get(slot::STDOUT).bits());
        let stderr_box = f64::from_bits(result.get(slot::STDERR).bits());
        cp_output_array(stdout_box, stderr_box)
    };
    set(slot::OUTPUT, output);
    let status = match run.code {
        Some(c) => c as f64,
        None => TAG_NULL_F64,
    };
    set(slot::STATUS, status);
    let signal = match run.signal {
        Some(s) => cp_box_string(cp_signal_name(s)),
        None => TAG_NULL_F64,
    };
    set(slot::SIGNAL, signal);
    let pid = match run.pid {
        Some(p) => p as f64,
        None if spawn_failed_before_pid => 0.0,
        None => TAG_NULL_F64,
    };
    set(slot::PID, pid);

    if let Some((code, msg)) = &run.spawn_error {
        let syscall = format!("spawnSync {cmd_str}");
        let err = cp_make_error(
            msg,
            &[
                ("code", CpErrField::Str(code)),
                ("errno", CpErrField::Value(cp_errno_number(code))),
                ("syscall", CpErrField::Str(&syscall)),
                ("path", CpErrField::Str(&cmd_str)),
            ],
        );
        set(slot::ERROR, err);
    } else if let Some(run_error) = run.run_error {
        let code = run_error.code();
        let syscall = format!("spawnSync {cmd_str}");
        let message = format!("{syscall} {code}");
        let err = cp_make_error(
            &message,
            &[
                ("code", CpErrField::Str(code)),
                ("errno", CpErrField::Value(cp_errno_number(code))),
                ("syscall", CpErrField::Str(&syscall)),
            ],
        );
        set(slot::ERROR, err);
    }
    Ok(result.finish())
}

/// Dead FFI symbol kept so the dispatch table stays link-complete; it returns null.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_spawn(
    _cmd_ptr: *const StringHeader,
    _args_ptr: *const crate::array::ArrayHeader,
    _options_ptr: *const ObjectHeader,
) -> *mut ObjectHeader {
    cp_require_process_support();
    // DEAD/LEGACY path: user-level `child_process.spawn(...)` does not route here. It lowers
    // to `Expr::ChildProcessSpawn` (crates/perry-codegen/src/expr/child_proc.rs), which builds
    // a real streaming ChildProcess (stdin/stdout/stderr Readable streams, pid,
    // kill(), spawn/exit/close/error events) — issue #1780. This FFI symbol is retained only
    // so the dispatch table stays link-complete; it is not reachable from emitted code.
    std::ptr::null_mut()
}

// `exec(command, options, callback)`: rule R-SPAWN (reactor.rs); the callback sits in arg 1 or 2.
crate::realm_decl! { "node:child_process.exec", effects = { coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(values(arg(1))); coerce(values(arg(1)), ShallowInspect); path(field(arg(1), cwd)); coerce(field(arg(1), env), OwnKeys); coerce(values(field(arg(1), env)), ToPrimitive); coerce(values(proto(field(arg(1), env))), ToPrimitive); stores(prim(str) -> field(field(arg(1), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(1), env), NODE_OPTIONS)); reads(field(elems(field(arg(1), stdio)), fd), field(elems(field(arg(1), stdio)), _handle)); reads(field(field(arg(1), signal), aborted), field(field(arg(1), signal), reason)); calls(field(field(arg(1), signal), addEventListener), this = field(arg(1), signal), args = [prim(str), unknown, fresh(Object.prototype)]); calls(arg(1), this = prim(undefined), args = [prim(null) | unknown, prim(str) | fresh(Buffer.prototype), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null) | unknown, prim(str) | fresh(Buffer.prototype), prim(str) | fresh(Buffer.prototype)], throws = host); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | runtime_error); stores(fresh); returns(unknown) } }
/// `child_process.exec(command[, options], callback)`.
///
/// In Node this runs on the libuv threadpool and fires the callback on a
/// later tick. Perry has no subprocess streaming / event-loop integration for
/// child_process yet (full `spawn` with piped stdout/stderr + EventEmitter is
/// still unimplemented — see #1780), but the dominant
/// `exec(cmd, (err, stdout, stderr) => …)` shape only needs the *buffered*
/// result. Run the command synchronously through the shell (like `execSync`)
/// and invoke the callback immediately with `(err, stdout, stderr)` — the same
/// immediate-callback model the async fs wrappers use. `exec` defaults to utf8
/// encoding, so stdout/stderr are passed as strings.
///
/// `arg1`/`arg2` carry `(options, callback)`. The callback can sit in either
/// slot — `exec(cmd, cb)` puts it in `arg1`, `exec(cmd, options, cb)` in
/// `arg2` — so it's located the same way the fs callbacks disambiguate. With
/// no callback we preserve the legacy behavior of returning the stdout string.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_exec(cmd_ptr: *const StringHeader, arg1: f64, arg2: f64) -> f64 {
    cp_require_process_support();
    use crate::fs::extract_closure_ptr;
    // Copied out first, as in `exec_sync`: the option Gets below can run a
    // getter.
    let cmd_str = unsafe { cp_read_command(cmd_ptr) };
    // The callback is whichever argument is a closure; prefer the later slot.
    // Keep the NaN-boxed value too — the async path (#4912) GC-roots it while
    // the call is deferred to the reactor.
    let (cb, cb_val) = {
        let c2 = extract_closure_ptr(arg2);
        if !c2.is_null() {
            (c2, arg2)
        } else {
            (extract_closure_ptr(arg1), arg1)
        }
    };

    // `exec` defaults to utf8 (callback stdout/stderr are strings); the options
    // sit in the `arg1` slot, so the encoding is read from there. When `arg1`
    // is the callback the lookup no-ops and the default applies.
    let mode = cp_read_output_mode(arg1, true);
    let abort_signal = cp_read_abort_signal(arg1);

    let Some(cmd_str) = cmd_str else {
        let empty = cp_box_output(b"", &mode);
        if cb.is_null() {
            return empty;
        }
        // Node fires `exec`'s callback on a later tick, never synchronously.
        reactor::cp_defer_exec_callback(cb_val, TAG_NULL_F64, empty, cp_box_output(b"", &mode));
        return f64::from_bits(TAG_UNDEFINED_BITS);
    };
    validate::cp_validate_no_null_bytes("command", &cmd_str);

    if abort_signal.is_some_and(cp_abort_signal_is_aborted) {
        let stdout_box = cp_box_output(b"", &mode);
        if cb.is_null() {
            return stdout_box;
        }
        let stderr_box = cp_box_output(b"", &mode);
        reactor::cp_defer_exec_callback(
            cb_val,
            cp_abort_error(Some(&cmd_str)),
            stdout_box,
            stderr_box,
        );
        return f64::from_bits(TAG_UNDEFINED_BITS);
    }

    // `exec` always runs through the shell. The options object sits in the
    // `arg1` slot (`exec(cmd, options, cb)`); when `arg1` is the callback
    // (`exec(cmd, cb)`) it's a closure, so `cp_apply_options` no-ops. `cwd`/
    // `env` from the options are applied here.
    let mut command = options::cp_shell_command(&cmd_str, arg1);
    cp_apply_options(&mut command, arg1);
    let run_options = cp_read_async_run_options(arg1);

    if cb.is_null() {
        // Legacy no-callback shape — run synchronously and return stdout
        // (Buffer or string per `encoding`). Node returns a ChildProcess here;
        // Perry keeps the historical buffered-stdout return for this form.
        return cp_exec_buffered_stdout(command, run_options, mode).unwrap_or_else(
            |StringTooLong| {
                drop(cmd_str);
                crate::string::throw_invalid_string_length()
            },
        );
    }

    // With a callback, run asynchronously: off the main thread, with the
    // callback fired on a later event-loop tick (#4912).
    reactor::cp_exec_async(command, cmd_str, None, cb_val, run_options, mode)
}

/// The legacy no-callback `exec` / `execFile` form: run to completion and box
/// stdout. Consumes the run's inputs so an over-long text releases the
/// captured output before the caller throws `exec`'s `RangeError: Invalid
/// string length` (node's join of the decoded chunks).
fn cp_exec_buffered_stdout(
    command: Command,
    run_options: sync_run::CpRunOptions,
    mode: CpOutput,
) -> Result<f64, crate::buffer::StringTooLong> {
    let run = cp_run_to_completion(command, &run_options);
    let (stdout_bytes, _) = cp_exec_callback_output_bytes(&run, &run_options);
    cp_try_box_output(stdout_bytes, &mode)
}

/// The `args`, `options` and `callback` of an `execFile` call, each of which may
/// be left out, as Node's `normalizeExecFileArgs` reads them: a function ends
/// the list, and an object that is no array is the options.
fn exec_file_arguments(args: f64, opts: f64, cb: f64) -> (f64, f64, f64) {
    let is_function = |value| !crate::fs::extract_closure_ptr(value).is_null();
    let undefined = cp_undefined();
    let (args, opts, cb) = if is_function(args) {
        (undefined, undefined, args)
    } else if cp_array_ptr(args).is_none() && cp_object_ptr(args).is_some() {
        (undefined, args, opts)
    } else {
        (args, opts, cb)
    };
    if is_function(opts) {
        (args, undefined, opts)
    } else {
        (args, opts, cb)
    }
}

// `execFile(file, args, options, callback)`: rule R-SPAWN (reactor.rs); the callback sits in arg 1, 2 or 3.
crate::realm_decl! { "node:child_process.execFile", effects = { coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(arg(1)); coerce(elems(arg(1)), ToPrimitive); coerce(arg(1), ShallowInspect); reads(values(arg(1))); coerce(values(arg(1)), ShallowInspect); path(field(arg(1), cwd)); coerce(field(arg(1), env), OwnKeys); coerce(values(field(arg(1), env)), ToPrimitive); coerce(values(proto(field(arg(1), env))), ToPrimitive); stores(prim(str) -> field(field(arg(1), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(1), env), NODE_OPTIONS)); reads(field(elems(field(arg(1), stdio)), fd), field(elems(field(arg(1), stdio)), _handle)); reads(field(field(arg(1), signal), aborted), field(field(arg(1), signal), reason)); calls(field(field(arg(1), signal), addEventListener), this = field(arg(1), signal), args = [prim(str), unknown, fresh(Object.prototype)]); reads(values(arg(2))); coerce(values(arg(2)), ShallowInspect); path(field(arg(2), cwd)); coerce(field(arg(2), env), OwnKeys); coerce(values(field(arg(2), env)), ToPrimitive); coerce(values(proto(field(arg(2), env))), ToPrimitive); stores(prim(str) -> field(field(arg(2), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(2), env), NODE_OPTIONS)); reads(field(elems(field(arg(2), stdio)), fd), field(elems(field(arg(2), stdio)), _handle)); reads(field(field(arg(2), signal), aborted), field(field(arg(2), signal), reason)); calls(field(field(arg(2), signal), addEventListener), this = field(arg(2), signal), args = [prim(str), unknown, fresh(Object.prototype)]); calls(arg(1), this = prim(undefined), args = [prim(null) | unknown, prim(str) | fresh(Buffer.prototype), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(2), this = prim(undefined), args = [prim(null) | unknown, prim(str) | fresh(Buffer.prototype), prim(str) | fresh(Buffer.prototype)], throws = host); calls(arg(3), this = prim(undefined), args = [prim(null) | unknown, prim(str) | fresh(Buffer.prototype), prim(str) | fresh(Buffer.prototype)], throws = host); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | runtime_error); stores(fresh); returns(unknown) } }
/// `child_process.execFile(file[, args][, options][, callback])` — like `exec`
/// but runs `file` directly (no shell). The callback fires with
/// `(err, stdout, stderr)`; with no callback the stdout (Buffer/string per
/// `encoding`) is returned. On failure the error carries
/// `code`/`signal`/`killed`/`cmd`.
/// #1780/#1935/#1937.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_exec_file(
    file_ptr: i64,
    args_val: f64,
    opts_val: f64,
    cb_val: f64,
) -> f64 {
    cp_require_process_support();
    let (args_val, opts_val, cb_val) = exec_file_arguments(args_val, opts_val, cb_val);
    // Every argument and option read is a Get that can run a getter and
    // collect: the operands and the callback are rooted here and read back
    // from their roots at each use, as `exec_file_sync` does.
    let scope = crate::gc::RuntimeHandleScope::new();
    let args = scope.root_nanbox_f64(args_val);
    let opts = scope.root_nanbox_f64(opts_val);
    let cb = scope.root_nanbox_f64(cb_val);
    let callback = JSValue::from_bits(cb.get_nanbox_u64());
    let has_cb = !callback.is_undefined() && !callback.is_null();

    let file_str = unsafe { cp_read_string_header(file_ptr) };
    validate::cp_validate_no_null_bytes("file", &file_str);
    args.set_nanbox_f64(validate::cp_validate_args(args.get_nanbox_f64()));
    validate::cp_validate_exec_file_options(opts.get_nanbox_f64());
    if has_cb {
        crate::fs::validate::validate_function("callback", cb.get_nanbox_f64());
    }
    let arg_strs = cp_args_from_value(args.get_nanbox_f64());
    // execFile defaults to utf8 (callback stdout/stderr are strings).
    let mode = cp_read_output_mode(opts.get_nanbox_f64(), true);
    let abort_signal = cp_read_abort_signal(opts.get_nanbox_f64());

    if abort_signal.is_some_and(cp_abort_signal_is_aborted) {
        let stdout_box = scope.root_nanbox_f64(cp_box_output(b"", &mode));
        if !has_cb {
            return stdout_box.get_nanbox_f64();
        }
        let stderr_box = scope.root_nanbox_f64(cp_box_output(b"", &mode));
        let err = cp_abort_error(Some(&cp_file_cmd_display(&file_str, &arg_strs)));
        reactor::cp_defer_exec_callback(
            cb.get_nanbox_f64(),
            err,
            stdout_box.get_nanbox_f64(),
            stderr_box.get_nanbox_f64(),
        );
        return f64::from_bits(TAG_UNDEFINED_BITS);
    }

    let mut command = cp_command_for_program(&file_str, opts.get_nanbox_f64());
    command.args(&arg_strs);
    cp_apply_options(&mut command, opts.get_nanbox_f64());
    let run_options = cp_read_async_run_options(opts.get_nanbox_f64());

    if !has_cb {
        // Legacy no-callback shape — run synchronously, return stdout.
        return cp_exec_buffered_stdout(command, run_options, mode).unwrap_or_else(
            |StringTooLong| {
                drop((file_str, arg_strs));
                crate::string::throw_invalid_string_length()
            },
        );
    }

    // With a callback, run asynchronously: off the main thread, callback on a
    // later event-loop tick (#4912). `cp_exec_async` roots the callback
    // until the live-child record holds it.
    reactor::cp_exec_async(
        command,
        cp_file_cmd_display(&file_str, &arg_strs),
        Some(file_str),
        cb.get_nanbox_f64(),
        run_options,
        mode,
    )
}

// `execFileSync(file, args, options)`: rule R-SPAWN (reactor.rs).
crate::realm_decl! { "node:child_process.execFileSync", effects = { coerce(arg(0), ToPrimitive); coerce(arg(0), ShallowInspect); reads(arg(1)); coerce(elems(arg(1)), ToPrimitive); coerce(arg(1), ShallowInspect); reads(values(arg(1))); coerce(values(arg(1)), ShallowInspect); path(field(arg(1), cwd)); coerce(field(arg(1), env), OwnKeys); coerce(values(field(arg(1), env)), ToPrimitive); coerce(values(proto(field(arg(1), env))), ToPrimitive); stores(prim(str) -> field(field(arg(1), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(1), env), NODE_OPTIONS)); reads(field(elems(field(arg(1), stdio)), fd), field(elems(field(arg(1), stdio)), _handle)); reads(field(field(arg(1), signal), aborted), field(field(arg(1), signal), reason)); calls(field(field(arg(1), signal), addEventListener), this = field(arg(1), signal), args = [prim(str), unknown, fresh(Object.prototype)]); reads(values(arg(2))); coerce(values(arg(2)), ShallowInspect); path(field(arg(2), cwd)); coerce(field(arg(2), env), OwnKeys); coerce(values(field(arg(2), env)), ToPrimitive); coerce(values(proto(field(arg(2), env))), ToPrimitive); stores(prim(str) -> field(field(arg(2), env), NODE_V8_COVERAGE)); stores(prim(str) -> field(field(arg(2), env), NODE_OPTIONS)); reads(field(elems(field(arg(2), stdio)), fd), field(elems(field(arg(2), stdio)), _handle)); reads(field(field(arg(2), signal), aborted), field(field(arg(2), signal), reason)); calls(field(field(arg(2), signal), addEventListener), this = field(arg(2), signal), args = [prim(str), unknown, fresh(Object.prototype)]); throws(fresh(TypeError.prototype) | fresh(RangeError.prototype) | unknown); stores(fresh); returns(prim(str) | fresh(Buffer.prototype) | prim(null)) } }
/// `child_process.execFileSync(file[, args][, options])` — runs `file`
/// directly (no shell) and returns its stdout (Buffer by default, string with
/// an `encoding` option). Throws on a non-zero exit / spawn failure, carrying
/// the same shape as `execSync`. Returns a NaN-boxed value. #1780/#1937/#1938.
#[unsafe(no_mangle)]
pub extern "C" fn js_child_process_exec_file_sync(
    file_ptr: i64,
    args_val: f64,
    opts_val: f64,
) -> f64 {
    cp_sync_settle(exec_file_sync(file_ptr, args_val, opts_val))
}

/// The body of [`js_child_process_exec_file_sync`]; what it throws is
/// returned so the captured output is released first.
fn exec_file_sync(file_ptr: i64, args_val: f64, opts_val: f64) -> Result<f64, CpSyncThrow> {
    cp_require_process_support();
    let file_str = unsafe { cp_read_string_header(file_ptr) };
    validate::cp_validate_no_null_bytes("file", &file_str);
    let (args_val, opts_val, _) = exec_file_arguments(args_val, opts_val, cp_undefined());
    // Arguments first, then the option Gets; see `spawn_sync`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    let arg_strs = cp_args_from_value(validate::cp_validate_args(args_val));
    validate::cp_validate_exec_file_options(opts.get_nanbox_f64());
    let mode = cp_read_output_mode(opts.get_nanbox_f64(), false);
    if file_str.is_empty() {
        return Ok(cp_box_output(b"", &mode));
    }
    let mut command = cp_command_for_program(&file_str, opts.get_nanbox_f64());
    command.args(&arg_strs);
    cp_apply_argv0(&mut command, opts.get_nanbox_f64());
    cp_apply_options(&mut command, opts.get_nanbox_f64());
    let run_options = cp_read_sync_stdio_run_options(opts.get_nanbox_f64());
    let run = cp_run_to_completion(command, &run_options);
    cp_sync_result(&run, &cp_file_cmd_display(&file_str, &arg_strs), &mode)
}

// ============================================================================
// util.promisify(child_process.exec / execFile) — #1857
// ============================================================================
//
// Node attaches a custom `util.promisify` hook to exec/execFile so the
// promisified form resolves to `{ stdout, stderr }` (not just stdout). The
// `("util","promisify")` dispatch arm detects the bound exec/execFile export
// and routes here; we return a wrapper closure that runs the command (Perry's
// synchronous model) and yields an already-resolved Promise of
// `{ stdout, stderr }` (or a rejected Promise on failure).

/// Settle the pending promise captured in slot 0 from an exec/execFile
/// callback's `(err, stdout, stderr)`. On success → resolve `{ stdout, stderr
/// }` (Node's custom-promisify shape); on failure → attach `stdout`/`stderr` to
/// the error and reject with it. Arity 3. #4912/#1857.
extern "C" fn cp_promise_settle_cb(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    err: f64,
    stdout: f64,
    stderr: f64,
) -> f64 {
    let promise_val = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let promise =
        (promise_val.to_bits() & crate::value::POINTER_MASK) as *mut crate::promise::Promise;
    if promise.is_null() {
        return f64::from_bits(TAG_UNDEFINED_BITS);
    }
    if JSValue::from_bits(err.to_bits()).is_null() {
        let obj = unsafe { make_two_field_object("stdout", stdout, "stderr", stderr) };
        crate::promise::js_promise_resolve(promise, cp_box_ptr(obj as *const u8));
    } else {
        // Node's promisify(exec) rejects with the same Error the callback got,
        // with `stdout`/`stderr` attached.
        cp_set_field(err, b"stdout", stdout);
        cp_set_field(err, b"stderr", stderr);
        crate::promise::js_promise_reject(promise, err);
    }
    f64::from_bits(TAG_UNDEFINED_BITS)
}

/// Create the pending promise + a settle closure that fulfils it, then run
/// `command` through the async exec reactor (#4912). Returns the NaN-boxed
/// pending promise. The settle closure (and through it the promise) is kept
/// alive by the reactor's exec-callback GC root.
fn cp_promisified_run(
    command: Command,
    cmd_str: String,
    public_spawnfile: Option<String>,
    opts: f64,
) -> f64 {
    let run_options = cp_read_async_run_options(opts);
    // promisify(exec)/promisify(execFile) yield string stdout/stderr (utf8).
    let mode = cp_read_output_mode(opts, true);
    let promise = crate::promise::js_promise_new();

    let cb = js_closure_alloc(
        crate::fn_info!(cp_promise_settle_cb, 3; with_declared(3)),
        1,
    );
    js_closure_set_capture_ptr(cb, 0, cp_box_ptr(promise as *const u8).to_bits() as i64);
    let cb_val = crate::value::js_nanbox_pointer(cb as i64);
    let child = reactor::cp_exec_async(
        command,
        cmd_str,
        public_spawnfile,
        cb_val,
        run_options,
        mode,
    );
    crate::object::exotic_expando::value_store(
        crate::object::exotic_expando::ExoticKind::Promise,
        promise as usize,
        "child",
        child.to_bits(),
    );
    crate::value::js_nanbox_pointer(promise as i64)
}

extern "C" fn cp_promisified_exec(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    cmd_val: f64,
    opts: f64,
) -> f64 {
    validate::cp_validate_command(cmd_val, "command");
    let cmd = cp_value_to_string(cmd_val).unwrap_or_default();
    let mut command = options::cp_shell_command(&cmd, opts);
    cp_apply_options(&mut command, opts);
    cp_promisified_run(command, cmd, None, opts)
}

extern "C" fn cp_promisified_exec_file(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    file_val: f64,
    args_val: f64,
    opts_val: f64,
) -> f64 {
    validate::cp_validate_command(file_val, "file");
    let (args_val, opts_val, _) = exec_file_arguments(args_val, opts_val, cp_undefined());
    // The argument reads can run a getter and collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    let file = cp_value_to_string(file_val).unwrap_or_default();
    let arg_strs = cp_args_from_value(validate::cp_validate_args(args_val));
    validate::cp_validate_exec_file_options(opts.get_nanbox_f64());
    let mut command = cp_command_for_program(&file, opts.get_nanbox_f64());
    command.args(&arg_strs);
    cp_apply_options(&mut command, opts.get_nanbox_f64());
    cp_promisified_run(
        command,
        cp_file_cmd_display(&file, &arg_strs),
        Some(file),
        opts.get_nanbox_f64(),
    )
}

/// Build the wrapper function returned by `util.promisify(child_process.exec)`
/// / `promisify(execFile)` — `method` is `"exec"` or `"execFile"`. Node's
/// custom-promisify hook resolves these to `{ stdout, stderr }`, which the
/// general `util.promisify` path (resolving the single first-result value)
/// can't reproduce; `util_promisify::js_util_promisify` detects the bound
/// export and delegates here. #1857.
pub(crate) fn make_promisified_child_process(method: &str) -> f64 {
    let func = if method == "execFile" {
        crate::fn_info!(cp_promisified_exec_file, 3; with_declared(3), with_length(2))
    } else {
        crate::fn_info!(cp_promisified_exec, 2; with_declared(2))
    };
    let closure = js_closure_alloc(func, 0);
    crate::value::js_nanbox_pointer(closure as i64)
}
