//! Async `exec`/`execFile` — run off the main thread, call back on a later
//! tick (#4912).
//!
//! Split out of `reactor.rs` only to keep that file under the repository's
//! 2000-line cap (`scripts/check/check_file_size.sh`); same subject as before, just
//! its own file (mirrors how `stdin.rs` / `streams.rs` were split out).

use super::*;

// ============================================================================
// Async `exec` / `execFile` — run off the main thread, call back on a later
// tick (#4912).
// ============================================================================

/// Launch `command` (already shaped as `sh -c <cmd>` for `exec` or `file
/// args…` for `execFile`, with `cwd`/`env` applied) without blocking the main
/// thread, capturing stdout/stderr (unix: the pipe sockets' `'data'`). When the child
/// exits, the pump fires `cb_val(err, stdout, stderr)` on a later event-loop
/// tick. A spawn failure (e.g. `ENOENT`) is reported the same way, deferred to
/// the next tick. `abort_signal` ends the child as it does for `spawn`. Returns
/// the ChildProcess, with or without a callback.
pub(in crate::child_process) fn cp_exec_async(
    command: Command,
    cmd_str: String,
    public_spawnfile: Option<String>,
    cb_val: f64,
    run_options: CpRunOptions,
    mode: CpOutput,
    abort_signal: Option<f64>,
) -> f64 {
    // The program actually launched (`sh` for exec, the file for execFile) —
    // Node's spawn-failure error keys `syscall`/`path`/message off this, not
    // off the display command string.
    let file = {
        let program = command.get_program().to_string_lossy();
        #[cfg(unix)]
        if program == "sh" {
            "/bin/sh".to_string()
        } else {
            program.into_owned()
        }
        #[cfg(not(unix))]
        program.into_owned()
    };

    let timeout = run_options.timeout();
    let kill_signal = run_options.kill_signal();
    let methods: [(&str, CpFn); 11] = [
        ("on", crate::fn_info!(cp_method_on, 2; with_declared(2))),
        ("once", crate::fn_info!(cp_method_on, 2; with_declared(2))),
        (
            "addListener",
            crate::fn_info!(cp_method_on, 2; with_declared(2)),
        ),
        (
            "prependListener",
            crate::fn_info!(cp_method_on, 2; with_declared(2)),
        ),
        (
            "removeListener",
            crate::fn_info!(cp_method_remove_listener, 2; with_declared(2)),
        ),
        (
            "off",
            crate::fn_info!(cp_method_remove_listener, 2; with_declared(2)),
        ),
        (
            "removeAllListeners",
            crate::fn_info!(cp_method_remove_all_listeners, 1; with_declared(1)),
        ),
        ("emit", crate::fn_info!(cp_method_emit, 2; with_declared(2))),
        ("kill", crate::fn_info!(cp_method_kill, 1; with_declared(1))),
        ("ref", crate::fn_info!(cp_method_ref, 0; with_declared(0))),
        (
            "unref",
            crate::fn_info!(cp_method_unref, 0; with_declared(0)),
        ),
    ];
    // The ChildProcess, its methods, keys and `spawnfile` allocate: the
    // callback and the ChildProcess are rooted, and the pending record takes
    // the callback's current value after the last allocation here.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb = scope.root_nanbox_f64(cb_val);
    let abort_signal = abort_signal.map(|signal| scope.root_nanbox_f64(signal));
    let cp = scope
        .root_nanbox_f64(cp_box_ptr(
            cp_build_object(&methods, CP_SHAPE_ID + methods.len() as u32) as *const u8,
        ));
    cp_set_field(cp.get_nanbox_f64(), b"exitCode", TAG_NULL_F64);
    cp_set_field(cp.get_nanbox_f64(), b"signalCode", TAG_NULL_F64);
    cp_set_field(cp.get_nanbox_f64(), b"killed", TAG_FALSE_F64);
    cp_set_field(cp.get_nanbox_f64(), b"connected", TAG_FALSE_F64);
    // `cp_command_for_program` may resolve a bare executable against PATH to
    // keep macOS on `posix_spawn`, but Node exposes the caller's original
    // `execFile` spelling through `ChildProcess.spawnfile`. Keep the resolved
    // path above for launch-error metadata and publish the explicit spelling
    // when that API supplied one. `exec` continues to expose its real shell.
    let spawnfile = cp_box_string(public_spawnfile.as_deref().unwrap_or(&file));
    cp_set_field(cp.get_nanbox_f64(), b"spawnfile", spawnfile);

    let encoding = cp_exec_encoding(&mode);
    let exec = Box::new(CpExecPending {
        cb_bits: cb.get_nanbox_u64(),
        stdout: CpExecOutput::new(encoding),
        stderr: CpExecOutput::new(encoding),
        run_options,
        encoding,
        cmd: cmd_str,
        file,
        exceeded: None,
        timed_out: false,
        settled: false,
    });
    cp_exec_launch(
        cp.get_nanbox_f64(),
        command,
        exec,
        timeout,
        kill_signal,
        abort_signal.map(|signal| signal.get_nanbox_f64()),
    )
}

/// What an exec child's stdout or stderr has delivered so far.
pub(super) struct CpExecOutput {
    /// The chunks: strings (as WTF-8) when `text`, else Buffers.
    bytes: Vec<u8>,
    text: bool,
    /// UTF-16 length of the collected text.
    units: usize,
    /// The length `maxBuffer` limits.
    counted: usize,
    /// The start of a character whose end is in a later chunk.
    #[cfg(not(unix))]
    decoder: crate::utf8_stream_decoder::Utf8StreamDecoder,
}

impl CpExecOutput {
    fn new(encoding: Option<&str>) -> Self {
        Self {
            bytes: Vec::new(),
            text: encoding.is_some(),
            units: 0,
            counted: 0,
            #[cfg(not(unix))]
            decoder: crate::utf8_stream_decoder::Utf8StreamDecoder::new(),
        }
    }

    /// The callback's `stdout`/`stderr`.
    fn into_value(self) -> Result<f64, crate::buffer::StringTooLong> {
        if !self.text {
            return Ok(cp_make_buffer(&self.bytes));
        }
        if self.units > crate::string::MAX_STRING_LENGTH {
            return Err(crate::buffer::StringTooLong);
        }
        let text =
            crate::string::js_string_from_wtf8_bytes(self.bytes.as_ptr(), self.bytes.len() as u32);
        Ok(crate::value::js_nanbox_string(text as i64))
    }
}

/// The encoding `execFile` gives to its child's stdout and stderr. `None`
/// leaves them Buffers, as Node does for `"buffer"` and for an unknown name.
fn cp_exec_encoding(mode: &CpOutput) -> Option<&'static str> {
    let CpOutput::Text(name) = mode else {
        return None;
    };
    Some(match name.to_ascii_lowercase().as_str() {
        "utf8" | "utf-8" => "utf8",
        "hex" => "hex",
        "base64" => "base64",
        "base64url" => "base64url",
        "latin1" | "binary" => "latin1",
        "ascii" => "ascii",
        "utf16le" | "utf-16le" | "ucs2" | "ucs-2" => "utf16le",
        _ => return None,
    })
}

/// Unix: Node's `execFile` is a `spawn` with the default stdio (three pipes,
/// so `stdin`/`stdout`/`stderr` are sockets); the callback buffers what the
/// stdout/stderr sockets read and fires on `'close'`.
#[cfg(unix)]
fn cp_exec_launch(
    cp: f64,
    mut command: Command,
    mut exec: Box<CpExecPending>,
    timeout: Option<Duration>,
    kill_signal: i32,
    abort_signal: Option<f64>,
) -> f64 {
    // The sockets, the registration (async-hooks `init` is user code) and the
    // listeners allocate: the ChildProcess, the callback and the abort signal
    // stay rooted until the live-child record (a root of its own) holds them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let cb = scope.root_nanbox_u64(exec.cb_bits);
    let abort_signal = abort_signal.map(|signal| scope.root_nanbox_f64(signal));
    let encoding = exec.encoding;
    let kinds = [CpStdio::Pipe, CpStdio::Pipe, CpStdio::Pipe];
    let launch = cp_apply_live_stdio(&mut command, &kinds)
        .map_err(|error| (error, Vec::new()))
        .and_then(|pipes| match command.spawn() {
            Ok(child) => Ok((child, pipes)),
            Err(error) => Err((error, pipes)),
        });
    match launch {
        Ok((child, parents)) => {
            let sockets = cp_attach_pipe_sockets(&scope, cp.get_nanbox_f64(), &kinds, parents);
            let handle = cp_register_live_child(
                cp.get_nanbox_f64(),
                sockets.slot(1),
                sockets.slot(2),
                sockets.slot(0),
                sockets.readable.len() as u32,
                child,
                None,
                false,
                timeout,
                kill_signal,
            );
            // The reactor only runs on a later pump, so the pending callback is
            // in place before any event of this child is handled.
            exec.cb_bits = cb.get_nanbox_u64();
            if let Some(lc) = cp_live_lock().as_mut().and_then(|map| map.get_mut(&handle)) {
                lc.exec = Some(exec);
            }
            if let Some(encoding) = encoding {
                cp_set_output_encoding(cp.get_nanbox_f64(), encoding);
            }
            cp_watch_exec_output(handle, &sockets);
            cp_watch_pipe_closes(handle, &sockets);
            cp_install_exec_abort_signal(
                handle,
                abort_signal.map(|signal| signal.get_nanbox_f64()),
            );
            cp.get_nanbox_f64()
        }
        Err((error, pipes)) => {
            cp_attach_failed_pipe_sockets(cp.get_nanbox_f64(), &kinds, pipes, false);
            if let Some(encoding) = encoding {
                cp_set_output_encoding(cp.get_nanbox_f64(), encoding);
            }
            exec.cb_bits = cb.get_nanbox_u64();
            cp_exec_spawn_failed(cp.get_nanbox_f64(), exec, &error)
        }
    }
}

/// Elsewhere stdout/stderr are read on background reader threads and stdin is
/// not fed.
#[cfg(not(unix))]
fn cp_exec_launch(
    cp: f64,
    mut command: Command,
    mut exec: Box<CpExecPending>,
    timeout: Option<Duration>,
    kill_signal: i32,
    abort_signal: Option<f64>,
) -> f64 {
    // exec/execFile capture stdout+stderr and never feed stdin.
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    // Building the streams and naming their encoding allocates: what is used
    // after it is read back from the roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let cb = scope.root_nanbox_u64(exec.cb_bits);
    let abort_signal = abort_signal.map(|signal| scope.root_nanbox_f64(signal));
    let [stdout_obj, stderr_obj] = [(); 2].map(|()| scope.root_nanbox_f64(cp_build_readable()));
    if let Some(encoding) = exec.encoding {
        for stream in [&stdout_obj, &stderr_obj] {
            let encoding = cp_box_string(encoding);
            cp_set_field(stream.get_nanbox_f64(), b"__cpEncoding", encoding);
        }
    }
    let mut stdio = crate::array::js_array_alloc(3);
    // Three slots fit, so the pushes do not grow the array.
    for value in [
        TAG_NULL_F64,
        stdout_obj.get_nanbox_f64(),
        stderr_obj.get_nanbox_f64(),
    ] {
        stdio = crate::array::js_array_push_f64(stdio, value);
    }
    let stdio = scope.root_nanbox_f64(cp_box_ptr(stdio as *const u8));
    let stdin = scope.root_nanbox_f64(TAG_NULL_F64);
    for (key, value) in [
        (&b"stdout"[..], &stdout_obj),
        (b"stderr", &stderr_obj),
        (b"stdin", &stdin),
        (b"stdio", &stdio),
    ] {
        cp_set_field(cp.get_nanbox_f64(), key, value.get_nanbox_f64());
    }

    #[cfg(not(windows))]
    let launch =
        crate::agent_state::spawn::refuse_unclaimed_self(&command.get_program().to_string_lossy())
            .and_then(|()| command.spawn());
    #[cfg(windows)]
    let launch = super::super::windows_child::spawn(
        &mut command,
        &[CpStdio::Ignore, CpStdio::Pipe, CpStdio::Pipe],
        exec.run_options.argv0.as_deref(),
        exec.run_options.clear_environment,
        exec.run_options.detached,
    );
    match launch {
        Ok(mut child) => {
            let pid = child.id();
            // Duplicate the process handle BEFORE `child` moves to the waiter
            // thread — the kill paths act on it instead of the recyclable pid.
            #[cfg(windows)]
            let win_proc_handle = cp_win_dup_proc_handle(&child);
            let stdout_pipe = child.stdout.take();
            let stderr_pipe = child.stderr.take();
            let stdout_open = stdout_pipe.is_some();
            let stderr_open = stderr_pipe.is_some();
            let handle = CP_NEXT_LIVE_ID.fetch_add(1, Ordering::SeqCst);
            cp_set_field(cp.get_nanbox_f64(), b"pid", pid as f64);
            for object in [&cp, &stdout_obj, &stderr_obj] {
                cp_set_field(object.get_nanbox_f64(), b"__cpHandle", handle as f64);
            }
            let closes_needed = 1 + stdout_open as u32 + stderr_open as u32;
            cp_set_field(cp.get_nanbox_f64(), b"_closesNeeded", closes_needed as f64);
            cp_set_field(cp.get_nanbox_f64(), b"_closesGot", 0.0);

            let (process_ids, pipe_ids) = cp_init_async_resources(
                cp.get_nanbox_f64(),
                None,
                stdout_obj.get_nanbox_f64(),
                stderr_obj.get_nanbox_f64(),
            );

            exec.cb_bits = cb.get_nanbox_u64();
            {
                register_thread_exit_release();
                let mut guard = cp_live_lock();
                let map = guard.get_or_insert_with(HashMap::new);
                map.insert(
                    handle,
                    LiveChild {
                        owner: crate::agent::current_agent(),
                        cp_bits: cp.get_nanbox_u64(),
                        process_ids,
                        pipe_ids,
                        pipe_bits: [
                            TAG_NULL_F64.to_bits(),
                            stdout_obj.get_nanbox_u64(),
                            stderr_obj.get_nanbox_u64(),
                        ],
                        pid: pid as i32,
                        stdin: None,
                        stdout_open,
                        stderr_open,
                        stdout_eof_pending: false,
                        extra_open: Vec::new(),
                        loop_streams: Vec::new(),
                        spawned: false,
                        exited: None,
                        exit_emitted: false,
                        closes_needed,
                        closes_got: 0,
                        closed: false,
                        refed: true,
                        ipc_send: None,
                        ipc_advanced: false,
                        abort_signal_bits: 0,
                        abort_listener_bits: 0,
                        abort_kill_signal: libc_sigterm(),
                        #[cfg(windows)]
                        win_kill_signal: None,
                        #[cfg(windows)]
                        win_proc_handle,
                        exec: Some(exec),
                    },
                );
            }
            crate::stdlib_pump::register_runtime_pump(0, cp_reactor_pump_extern);
            CP_LIVE_COUNT.fetch_add(1, Ordering::SeqCst);
            CP_REFED_COUNT.fetch_add(1, Ordering::SeqCst);

            if let Some(o) = stdout_pipe {
                cp_spawn_reader(handle, cp_pipe_from_child_stdout(o), 1);
            }
            if let Some(e) = stderr_pipe {
                cp_spawn_reader(handle, cp_pipe_from_child_stderr(e), 2);
            }
            let waiter: CpWaiter = Box::new(move || match child.wait() {
                Ok(status) => (status.code(), None),
                Err(_) => (Some(-1), None),
            });
            cp_spawn_waiter(
                handle,
                waiter,
                timeout.map(|timeout| (timeout, kill_signal)),
            );
            cp_install_exec_abort_signal(
                handle,
                abort_signal.map(|signal| signal.get_nanbox_f64()),
            );
            crate::event_pump::js_notify_main_thread();
            cp.get_nanbox_f64()
        }
        Err(error) => {
            exec.cb_bits = cb.get_nanbox_u64();
            cp_exec_spawn_failed(cp.get_nanbox_f64(), exec, &error)
        }
    }
}

/// Node hands `execFile`'s `signal` to `spawn`, but not its `killSignal`: an
/// abort always sends SIGTERM.
fn cp_install_exec_abort_signal(handle: u64, signal: Option<f64>) {
    cp_install_abort_signal(handle, signal, cp_undefined());
}

/// Could not spawn at all (ENOENT, EACCES…). Build the same callback error
/// the sync path produced and fire it on a later tick, then the child's
/// `'error'` and `'close'`.
fn cp_exec_spawn_failed(cp: f64, exec: Box<CpExecPending>, error: &std::io::Error) -> f64 {
    // The callback arguments allocate: the ChildProcess and the callback are
    // rooted across them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let cb = scope.root_nanbox_u64(exec.cb_bits);
    let run = CpRun {
        stdout: Vec::new(),
        stderr: Vec::new(),
        stdout_piped: true,
        stderr_piped: true,
        code: None,
        signal: None,
        pid: None,
        spawn_error: Some((super::super::cp_io_error_code(error), error.to_string())),
        run_error: None,
    };
    let has_cb = !crate::fs::extract_closure_ptr(cb.get_nanbox_f64()).is_null();
    // Node adds the command to the error only for a callback.
    let err = scope.root_nanbox_f64(if has_cb {
        super::super::cp_exec_callback_error(&run, "", &exec.cmd, &exec.file)
    } else {
        let code = super::super::cp_io_error_code(error);
        let syscall = format!("spawn {}", exec.file);
        let message = format!("{syscall} {code}");
        super::super::cp_make_launch_error(&message, code, &syscall, &exec.file, None)
    });
    // Empty output always boxes.
    let [out, errout] = [exec.stdout, exec.stderr].map(|output| {
        let value = output.into_value();
        scope.root_nanbox_f64(value.unwrap_or(TAG_NULL_F64))
    });
    cp_set_field(cp.get_nanbox_f64(), b"__cpError", err.get_nanbox_f64());
    let errno = super::super::cp_errno_number(super::super::cp_io_error_code(error));
    let exit_code = js_closure_alloc(
        crate::fn_info!(cp_exec_failed_exit_code, 0; with_declared(0)),
        2,
    );
    js_closure_set_capture_ptr(exit_code, 0, cp.get_nanbox_u64() as i64);
    js_closure_set_capture_ptr(exit_code, 1, errno.to_bits() as i64);
    crate::builtins::js_queue_next_tick(exit_code as i64);
    cp_defer_exec_callback(
        cb.get_nanbox_f64(),
        err.get_nanbox_f64(),
        out.get_nanbox_f64(),
        errout.get_nanbox_f64(),
    );
    let events = js_closure_alloc(
        crate::fn_info!(super::super::failed_spawn::emit_exec_error_then_close, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_ptr(events, 0, cp.get_nanbox_u64() as i64);
    crate::timer::schedule_native_immediate(events as i64, &[], "PIPEWRAP");
    cp.get_nanbox_f64()
}

/// `exitCode` of a child that did not start is null until the next tick, and
/// set before the callback and the events. Slots: the ChildProcess, the errno.
extern "C" fn cp_exec_failed_exit_code(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let errno = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    cp_set_field(cp_this(this, closure), b"exitCode", errno);
    cp_undefined()
}

/// Run `f` on an exec child's record while its callback is still to come.
/// `f` runs under the registry's lock, which a collection takes too: it must
/// not allocate.
fn with_pending_exec<R>(handle: u64, f: impl FnOnce(&mut CpExecPending) -> R) -> Option<R> {
    let mut guard = cp_live_lock();
    let exec = guard.as_mut()?.get_mut(&handle)?.exec.as_mut()?;
    (!exec.settled).then(|| f(exec))
}

/// The chunk an exec child's stdout/stderr hands to its `'data'` listeners for
/// the bytes read: a string once the stream has an encoding. `None` when there
/// is nothing to hand on: every byte waits for the rest of its character, or
/// an abort has ended the output. `end` hands on what still waits.
#[cfg(not(unix))]
fn cp_exec_decode(handle: u64, stream: f64, stderr: bool, bytes: &[u8], end: bool) -> Option<f64> {
    use crate::utf8_stream_decoder::Grouping;
    // `setEncoding` keeps the name as the program wrote it (`"UTF-8"`).
    let encoding = cp_value_to_string(cp_get_field(stream, b"__cpEncoding"))
        .and_then(|name| cp_exec_encoding(&CpOutput::Text(name)));
    let grouping = match encoding {
        Some("utf8") => Some(Grouping::Utf8),
        Some("utf16le") => Some(Grouping::Utf16Le),
        Some("base64" | "base64url") => Some(Grouping::Base64),
        _ => None,
    };
    let ready = with_pending_exec(handle, |exec| match grouping {
        Some(grouping) if end => exec.output(stderr).decoder.take_all(bytes, grouping),
        Some(grouping) => exec.output(stderr).decoder.take_complete(bytes, grouping),
        None => bytes.into(),
    })?;
    if ready.is_empty() {
        return None;
    }
    let Some(encoding) = encoding else {
        return Some(cp_make_buffer(&ready));
    };
    let name = cp_box_string(encoding);
    let tag = crate::buffer::js_encoding_tag_from_value(name);
    let text = crate::buffer::decode_bytes_to_string(&ready, tag)
        .unwrap_or_else(|_| crate::string::throw_string_too_long());
    Some(crate::value::js_nanbox_string(text as i64))
}

/// Give the bytes read from an exec child's stdout/stderr to the callback's
/// output and to the stream's `'data'` listeners. `end` flushes the decoder.
#[cfg(not(unix))]
pub(super) fn cp_exec_data(handle: u64, stream: f64, fd: usize, bytes: &[u8], end: bool) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    cp_loop_turn(|| {
        let stderr = fd == 2;
        let Some(chunk) = cp_exec_decode(handle, stream.get_nanbox_f64(), stderr, bytes, end)
        else {
            return;
        };
        let chunk = scope.root_nanbox_f64(chunk);
        cp_exec_collect(handle, stderr, chunk.get_nanbox_f64());
        cp_emit(stream.get_nanbox_f64(), "data", &[chunk.get_nanbox_f64()]);
    });
}

#[cfg(not(unix))]
pub(super) fn cp_is_exec(handle: u64) -> bool {
    let guard = cp_live_lock();
    let child = guard.as_ref().and_then(|map| map.get(&handle));
    child.is_some_and(|child| child.exec.is_some())
}

/// `execFile`'s own `'data'` listener: collect one chunk of stdout or stderr
/// for the callback. The chunk that passes `maxBuffer` is cut there and the
/// child is killed; later output is not collected. As in Node, `maxBuffer`
/// limits the bytes the text stands for, and the cut counts the chunk's own
/// units (characters of a string).
pub(super) fn cp_exec_collect(handle: u64, stderr: bool, chunk: f64) {
    let Some((encoding, max, counted, false)) = with_pending_exec(handle, |exec| {
        let exceeded = exec.exceeded.is_some();
        let max = exec.run_options.max_buffer;
        (exec.encoding, max, exec.output(stderr).counted, exceeded)
    }) else {
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let chunk = scope.root_nanbox_f64(chunk);
    let is_text = JSValue::from_bits(chunk.get_nanbox_u64()).is_any_string();
    let encoded_len = encoding.map(|encoding| {
        let encoding = cp_box_string(encoding);
        crate::buffer::js_buffer_byte_length_value(chunk.get_nanbox_f64(), encoding) as usize
    });
    let mut bytes = Vec::new();
    let mut units = 0;
    let len;
    let limit = max - counted;
    if is_text {
        let mut text = crate::value::js_get_string_pointer_unified(chunk.get_nanbox_f64())
            as *const crate::string::StringHeader;
        // SAFETY: a live string; `js_string_slice` returns another one.
        unsafe {
            len = encoded_len.unwrap_or((*text).utf16_len as usize);
            if len > limit {
                text = crate::string::js_string_slice(text, 0, limit.min(i32::MAX as usize) as i32);
            }
            units = (*text).utf16_len as usize;
            let data = (text as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
            bytes.extend_from_slice(std::slice::from_raw_parts(data, (*text).byte_len as usize));
        }
    } else {
        crate::node_stream::chunk_bytes(chunk.get_nanbox_f64(), &mut bytes);
        len = bytes.len();
        bytes.truncate(limit);
    }
    let kill = with_pending_exec(handle, |exec| {
        let output = exec.output(stderr);
        output.bytes.extend_from_slice(&bytes);
        output.text |= is_text;
        output.units += units;
        output.counted += len;
        (len > limit).then(|| {
            exec.exceeded = Some(if stderr { "stderr" } else { "stdout" });
            exec.run_options.kill_signal()
        })
    });
    if let Some(Some(signal)) = kill {
        cp_live_kill_signal(handle, signal);
    }
}

/// An abort killed the child. For `exec`/`execFile` this is Node's own
/// `'error'` listener: it destroys stdout and stderr and gives the error to the
/// callback, which is not called again when the child closes. Returns what the
/// child's other `'error'` listeners get: the same error, or what the callback
/// threw.
pub(super) fn cp_abort_child(handle: u64, cp: f64) -> f64 {
    let taken = with_pending_exec(handle, |exec| {
        exec.settled = true;
        let text = exec.encoding;
        (
            std::mem::replace(&mut exec.cb_bits, TAG_UNDEFINED_BITS),
            std::mem::replace(&mut exec.stdout, CpExecOutput::new(text)),
            std::mem::replace(&mut exec.stderr, CpExecOutput::new(text)),
            std::mem::take(&mut exec.cmd),
        )
    });
    let Some((cb_bits, stdout, stderr, cmd)) = taken else {
        return cp_abort_error(None);
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let cp = scope.root_nanbox_f64(cp);
    let cb = scope.root_nanbox_u64(cb_bits);
    #[cfg(unix)]
    for stream in [&b"stdout"[..], b"stderr"] {
        cp_destroy_pipe(cp.get_nanbox_f64(), stream);
    }
    #[cfg(not(unix))]
    let _ = cp;
    let has_cb = !crate::fs::extract_closure_ptr(cb.get_nanbox_f64()).is_null();
    // Node names the command on the error just before it calls the callback.
    let error = scope.root_nanbox_f64(cp_abort_error(has_cb.then_some(cmd.as_str())));
    if !has_cb {
        return error.get_nanbox_f64();
    }
    let outputs = [stdout, stderr].map(|output| {
        let value = output.into_value();
        value.map(|value| scope.root_nanbox_f64(value))
    });
    let called = crate::exception::catch_js_throw(|| {
        let [Ok(stdout), Ok(stderr)] = &outputs else {
            crate::string::throw_invalid_string_length()
        };
        cp_call_exec_callback(
            cb.get_nanbox_f64(),
            error.get_nanbox_f64(),
            stdout.get_nanbox_f64(),
            stderr.get_nanbox_f64(),
        );
    });
    match called {
        Ok(()) => error.get_nanbox_f64(),
        Err(thrown) => thrown,
    }
}

fn cp_call_exec_callback(cb: f64, err: f64, stdout: f64, stderr: f64) {
    let cb = crate::fs::extract_closure_ptr(cb);
    if !cb.is_null() {
        crate::closure::js_closure_call3(
            cb,
            crate::closure::plain_call_receiver(),
            err,
            stdout,
            stderr,
        );
    }
}

/// Build the `CpRun` for a finished exec child and fire its callback. Output
/// too long to decode throws node's uncaught `RangeError: Invalid string
/// length` (its join of the decoded chunks), after the captured output is
/// released.
pub(super) fn cp_exec_fire_close(
    exec: Box<CpExecPending>,
    code: Option<i32>,
    signal: Option<i32>,
    pid: i32,
) {
    if exec.settled {
        return;
    }
    // The record left the live table (no longer scanned) and the arguments
    // allocate and may collect: the callback is rooted across them.
    let scope = crate::gc::RuntimeHandleScope::new();
    let cb = scope.root_nanbox_u64(exec.cb_bits);
    let Ok((err, out, errout)) = cp_exec_close_args(*exec, code, signal, pid) else {
        crate::string::throw_invalid_string_length()
    };
    cp_call_exec_callback(cb.get_nanbox_f64(), err, out, errout);
}

/// The `(err, stdout, stderr)` of a finished exec child; consumes its record.
fn cp_exec_close_args(
    exec: CpExecPending,
    code: Option<i32>,
    signal: Option<i32>,
    pid: i32,
) -> Result<(f64, f64, f64), crate::buffer::StringTooLong> {
    let run_error = if exec.exceeded.is_some() {
        Some(CpRunError::MaxBuffer)
    } else if exec.timed_out {
        Some(CpRunError::Timeout)
    } else {
        None
    };
    // A timeout maps to Node's `(code: null, signal: killSignal)` shape.
    let (code, signal) = if exec.timed_out {
        (None, Some(exec.run_options.kill_signal()))
    } else {
        (code, signal)
    };
    let mut run = CpRun {
        stdout: Vec::new(),
        stderr: Vec::new(),
        stdout_piped: true,
        stderr_piped: true,
        code,
        signal,
        pid: Some(pid as u32),
        spawn_error: None,
        run_error,
    };
    if !run.success() {
        // The error's message quotes stderr as the callback gets it.
        run.stderr.clone_from(&exec.stderr.bytes);
    }
    // Each output and the error allocate and may collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdout = scope.root_nanbox_f64(exec.stdout.into_value()?);
    let stderr = scope.root_nanbox_f64(exec.stderr.into_value()?);
    let err = if run.success() {
        TAG_NULL_F64
    } else {
        let exceeded = exec.exceeded.unwrap_or_default();
        super::super::cp_exec_callback_error(&run, exceeded, &exec.cmd, &exec.file)
    };
    Ok((err, stdout.get_nanbox_f64(), stderr.get_nanbox_f64()))
}

/// Schedule a deferred `cb(err, stdout, stderr)` on the next `setImmediate`
/// macrotask — used for the empty-command and spawn-failure exec paths, which have no live child to ride the reactor close. The boxed
/// values are kept reachable by the immediate closure's captures.
pub(in crate::child_process) fn cp_defer_exec_callback(
    cb_val: f64,
    err: f64,
    stdout: f64,
    stderr: f64,
) {
    // The closure allocates and may collect: the four values are rooted across
    // it and captured from the roots.
    let scope = crate::gc::RuntimeHandleScope::new();
    let values = [cb_val, err, stdout, stderr].map(|value| scope.root_nanbox_f64(value));
    let deferred = js_closure_alloc(crate::fn_info!(cp_exec_cb_thunk, 0; with_declared(0)), 4);
    for (slot, value) in values.iter().enumerate() {
        js_closure_set_capture_ptr(deferred, slot as u32, value.get_nanbox_u64() as i64);
    }
    crate::timer::schedule_native_immediate(deferred as i64, &[], "PIPEWRAP");
}

/// The deferred-callback thunk: slots 0..4 capture `cb`, `err`, `stdout`,
/// `stderr`. Takes no JS args.
pub(super) extern "C" fn cp_exec_cb_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let cb = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let err = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    let out = f64::from_bits(js_closure_get_capture_ptr(closure, 2) as u64);
    let errout = f64::from_bits(js_closure_get_capture_ptr(closure, 3) as u64);
    let cbptr = crate::fs::extract_closure_ptr(cb);
    if !cbptr.is_null() {
        crate::closure::js_closure_call3(
            cbptr,
            crate::closure::plain_call_receiver(),
            err,
            out,
            errout,
        );
    }
    cp_undefined()
}
