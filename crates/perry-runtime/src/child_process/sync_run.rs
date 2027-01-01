#[cfg(windows)]
use super::windows_child::Child;
use std::io::{Read, Write};
#[cfg(not(windows))]
use std::process::Child;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::value::JSValue;

use super::{
    CP_SIGTERM, CpExit, CpStdio, cp_decode_status, cp_get_field, cp_io_error_code, cp_object_ptr,
    cp_read_kill_signal, cp_read_stdio, cp_refusal_reason, cp_stdio_slots, cp_value_to_bytes,
};

const CP_DEFAULT_MAX_BUFFER: usize = 1024 * 1024;

/// Options that affect buffered sync execution after the `Command` is built.
pub(crate) struct CpRunOptions {
    input: Option<Vec<u8>>,
    timeout: Option<Duration>,
    kill_signal: i32,
    pub(super) max_buffer: usize,
    /// At least three slots.
    stdio: Vec<CpStdio>,
    #[cfg(windows)]
    pub(super) argv0: Option<String>,
    #[cfg(windows)]
    pub(super) clear_environment: bool,
    #[cfg(windows)]
    pub(super) detached: bool,
}

impl CpRunOptions {
    /// Signal used to terminate the child on `timeout` / `maxBuffer` overrun.
    /// Needed by the async exec reactor (#4912) to kill on a maxBuffer breach.
    pub(super) fn kill_signal(&self) -> i32 {
        self.kill_signal
    }

    /// The `timeout` limit, if any — the async exec reactor (#4912) arms a
    /// timeout thread with it.
    pub(super) fn timeout(&self) -> Option<Duration> {
        self.timeout
    }
}

impl Default for CpRunOptions {
    fn default() -> Self {
        Self {
            input: None,
            timeout: None,
            kill_signal: CP_SIGTERM,
            max_buffer: CP_DEFAULT_MAX_BUFFER,
            stdio: vec![CpStdio::Pipe; 3],
            #[cfg(windows)]
            argv0: None,
            #[cfg(windows)]
            clear_environment: false,
            #[cfg(windows)]
            detached: false,
        }
    }
}

fn cp_read_option_number(opts_val: f64, key: &[u8]) -> Option<f64> {
    cp_object_ptr(opts_val)?;
    let value = cp_get_field(opts_val, key);
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_undefined() || js_value.is_null() {
        return None;
    }
    let n = js_value.to_number();
    if n.is_finite() { Some(n) } else { None }
}

fn cp_is_input_byte_value(value: f64) -> bool {
    if crate::validators::is_key(value) {
        return false;
    }
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_any_string() {
        return true;
    }
    if !js_value.is_pointer() {
        return false;
    }

    let raw = (value.to_bits() & crate::value::POINTER_MASK) as usize;
    if raw < 0x10000 {
        return false;
    }
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw).is_some() {
        return true;
    }
    crate::buffer::is_registered_buffer(raw) && !crate::buffer::is_any_array_buffer(raw)
}

fn cp_read_input_bytes(value: f64) -> Option<Vec<u8>> {
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_undefined() || js_value.is_null() {
        return None;
    }
    if cp_is_input_byte_value(value) {
        return Some(cp_value_to_bytes(value));
    }

    let message = format!(
        "The \"options.stdio[0]\" property must be of type string or an instance of Buffer, TypedArray, or DataView. Received {}",
        crate::fs::validate::describe_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

/// Read sync-only buffered options. `input` follows Node's byte-value
/// validation; non-finite numeric limits are ignored so legacy callers keep the
/// previous behavior.
pub(super) fn cp_read_run_options(opts_val: f64) -> CpRunOptions {
    let mut options = CpRunOptions::default();
    if cp_object_ptr(opts_val).is_none() {
        return options;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    if let Some(input) = cp_read_input_bytes(cp_get_field(opts_val, b"input")) {
        options.input = Some(input);
    }

    cp_read_timing_and_buffer_options(opts.get_nanbox_f64(), &mut options);
    options
}

/// Read spawnSync options, including the stdio capture policy used to shape
/// `stdout`/`stderr`/`output`.
pub(super) fn cp_read_spawn_sync_run_options(opts_val: f64) -> CpRunOptions {
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    let mut options = cp_read_run_options(opts_val);
    let slots = cp_stdio_slots(opts.get_nanbox_f64());
    options.stdio = cp_read_stdio(opts.get_nanbox_f64(), slots);
    options
}

/// Read sync exec options, including explicit stdio policies that affect
/// return and thrown-error output slots.
pub(super) fn cp_read_sync_stdio_run_options(opts_val: f64) -> CpRunOptions {
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    let mut options = cp_read_run_options(opts_val);
    let slots = cp_stdio_slots(opts.get_nanbox_f64());
    options.stdio = cp_read_stdio(opts.get_nanbox_f64(), slots);
    options
}

/// Read async buffered limits. Unlike the sync helpers, async `exec` and
/// `execFile` do not have a documented `input` option, so only timing and
/// buffer limits are consumed here.
pub(super) fn cp_read_async_run_options(opts_val: f64) -> CpRunOptions {
    let mut options = CpRunOptions::default();
    if cp_object_ptr(opts_val).is_none() {
        return options;
    }
    cp_read_timing_and_buffer_options(opts_val, &mut options);
    // Node's buffered exec/execFile APIs do not forward argv0 to spawn.
    #[cfg(windows)]
    {
        options.argv0 = None;
    }
    options
}

/// Each read is a Get that can run a getter and collect: the options object is
/// read back from its root for every one.
fn cp_read_timing_and_buffer_options(opts_val: f64, options: &mut CpRunOptions) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts_val);
    options.kill_signal = cp_read_kill_signal(opts.get_nanbox_f64());
    #[cfg(windows)]
    {
        options.argv0 = super::options::cp_read_argv0(opts.get_nanbox_f64());
        options.clear_environment =
            cp_object_ptr(cp_get_field(opts.get_nanbox_f64(), b"env")).is_some();
        options.detached =
            cp_get_field(opts.get_nanbox_f64(), b"detached").to_bits() == crate::value::TAG_TRUE;
    }

    if let Some(timeout) = cp_read_option_number(opts.get_nanbox_f64(), b"timeout")
        && timeout > 0.0
    {
        options.timeout = Some(Duration::from_millis(timeout as u64));
    }

    let max_buffer =
        JSValue::from_bits(cp_get_field(opts.get_nanbox_f64(), b"maxBuffer").to_bits());
    if !max_buffer.is_undefined() && !max_buffer.is_null() {
        let max_buffer = max_buffer.to_number();
        if max_buffer == f64::INFINITY {
            options.max_buffer = usize::MAX;
        } else if max_buffer.is_finite() && max_buffer >= 0.0 {
            options.max_buffer = max_buffer.min(usize::MAX as f64) as usize;
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum CpRunError {
    MaxBuffer,
    Timeout,
}

impl CpRunError {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::MaxBuffer => "ENOBUFS",
            Self::Timeout => "ETIMEDOUT",
        }
    }
}

/// Outcome of running a child to completion (buffered).
pub(crate) struct CpRun {
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
    pub(super) stdout_piped: bool,
    pub(super) stderr_piped: bool,
    /// What was read from each slot above stderr; `None` for one without a pipe.
    pub(super) extra: Vec<Option<Vec<u8>>>,
    pub(super) code: Option<i32>,
    pub(super) signal: Option<i32>,
    pub(super) pid: Option<u32>,
    /// `Some((code, reason))` when the child could not be spawned at all. Only a
    /// spawn an embedding host refused has a reason beside its code.
    pub(super) spawn_error: Option<(&'static str, Option<String>)>,
    /// `Some` for deterministic buffered execution failures after spawn.
    pub(super) run_error: Option<CpRunError>,
}

impl CpRun {
    pub(super) fn success(&self) -> bool {
        self.spawn_error.is_none() && self.run_error.is_none() && self.code == Some(0)
    }

    /// The code, the syscall and the message of the `error` Node makes for a run of
    /// `file` that did not start or that we ended.
    pub(super) fn error_text(&self, file: &str) -> Option<(&'static str, String, String)> {
        let (code, reason) = match (&self.spawn_error, self.run_error) {
            (Some((code, reason)), _) => (*code, reason.as_deref()),
            (None, Some(run_error)) => (run_error.code(), None),
            (None, None) => return None,
        };
        let syscall = format!("spawnSync {file}");
        let message = match reason {
            Some(reason) => format!("{syscall} {code}: {reason}"),
            None => format!("{syscall} {code}"),
        };
        Some((code, syscall, message))
    }
}

/// Spawn `command`, run it to completion, and capture the configured stdio.
/// Piped stdin without input is closed so children that read stdin see EOF
/// instead of blocking. Used by synchronous + buffered-callback entry points.
pub(super) fn cp_run_to_completion(mut command: Command, options: &CpRunOptions) -> CpRun {
    let stdin_piped = matches!(options.stdio[0], CpStdio::Pipe) && options.input.is_some();
    let stdout_piped = matches!(options.stdio[1], CpStdio::Pipe);
    let stderr_piped = matches!(options.stdio[2], CpStdio::Pipe);
    command.stdin(match options.stdio[0] {
        CpStdio::Pipe if options.input.is_some() => Stdio::piped(),
        CpStdio::Pipe | CpStdio::Ignore => Stdio::null(),
        CpStdio::Inherit => Stdio::inherit(),
        CpStdio::Fd(fd) => super::cp_stdio_from_fd(fd),
    });
    command.stdout(match options.stdio[1] {
        CpStdio::Pipe => Stdio::piped(),
        CpStdio::Ignore => Stdio::null(),
        CpStdio::Inherit => Stdio::inherit(),
        CpStdio::Fd(fd) => super::cp_stdio_from_fd(fd),
    });
    command.stderr(match options.stdio[2] {
        CpStdio::Pipe => Stdio::piped(),
        CpStdio::Ignore => Stdio::null(),
        CpStdio::Inherit => Stdio::inherit(),
        CpStdio::Fd(fd) => super::cp_stdio_from_fd(fd),
    });
    #[cfg(unix)]
    let extra = super::options::cp_apply_extra_stdio(&mut command, &options.stdio);
    #[cfg(not(any(unix, windows)))]
    let extra = Ok(Vec::<(usize, super::options::CpParentPipe)>::new());
    #[cfg(not(windows))]
    let launch = extra.and_then(|extra| {
        let program = command.get_program().to_string_lossy();
        crate::agent_state::spawn::refuse_unclaimed_self(&program)?;
        let child = super::default_signals::spawn(&mut command)?;
        Ok((child, extra))
    });
    #[cfg(windows)]
    let launch = {
        let mut stdio = options.stdio.clone();
        if !stdin_piped && matches!(stdio[0], CpStdio::Pipe) {
            stdio[0] = CpStdio::Ignore;
        }
        super::windows_child::spawn(
            &mut command,
            &stdio,
            options.argv0.as_deref(),
            options.clear_environment,
            options.detached,
        )
        .map(|mut child| {
            let extra = std::mem::take(&mut child.extra);
            (child, extra)
        })
    };
    // It holds the child's ends of the extra pipes, which would never end.
    drop(command);
    match launch {
        Ok((mut child, extra)) => {
            let pid = child.id();
            let (limit_tx, limit_rx) = mpsc::channel();
            let ended = Arc::new(AtomicBool::new(false));
            let on_limit = cp_limit_action(&child, options, limit_tx, &ended);
            let stdout_reader =
                cp_read_piped_output(child.stdout.take(), options, on_limit.clone(), &ended);
            let stderr_reader =
                cp_read_piped_output(child.stderr.take(), options, on_limit.clone(), &ended);
            let mut extra_readers: Vec<_> = options.stdio[3..].iter().map(|_| None).collect();
            for (fd, pipe) in extra {
                let pipe = std::fs::File::from(pipe);
                extra_readers[fd - 3] =
                    cp_read_piped_output(Some(pipe), options, on_limit.clone(), &ended);
            }
            drop(on_limit);
            if stdin_piped
                && let (Some(input), Some(mut stdin)) = (&options.input, child.stdin.take())
            {
                let _ = stdin.write_all(input);
            }
            drop(child.stdin.take());

            let mut run_error = None;
            match cp_wait_for_buffered_child(&mut child, options, &limit_rx, &mut run_error, &ended)
            {
                Ok(status) => {
                    let stdout = cp_join_piped_output(stdout_reader, &ended);
                    let stderr = cp_join_piped_output(stderr_reader, &ended);
                    let extra: Vec<_> = extra_readers
                        .into_iter()
                        .map(|reader| {
                            reader.map(|reader| cp_join_piped_output(Some(reader), &ended))
                        })
                        .collect();
                    let CpExit { code, signal } = cp_decode_status(&status);
                    if run_error.is_none()
                        && options.max_buffer > 0
                        && ((stdout_piped && stdout.len() > options.max_buffer)
                            || (stderr_piped && stderr.len() > options.max_buffer)
                            || extra
                                .iter()
                                .flatten()
                                .any(|out| out.len() > options.max_buffer))
                    {
                        run_error = Some(CpRunError::MaxBuffer);
                    }
                    let (code, signal) = match run_error {
                        Some(CpRunError::Timeout) => (None, Some(options.kill_signal)),
                        // Windows has no signals: the child this process ended
                        // left with a plain exit code.
                        Some(CpRunError::MaxBuffer)
                            if cfg!(windows) && ended.load(Ordering::Acquire) =>
                        {
                            (None, Some(options.kill_signal))
                        }
                        _ => (code, signal),
                    };
                    CpRun {
                        stdout,
                        stderr,
                        stdout_piped,
                        stderr_piped,
                        extra,
                        code,
                        signal,
                        pid: Some(pid),
                        spawn_error: None,
                        run_error,
                    }
                }
                Err(e) => CpRun {
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    stdout_piped,
                    stderr_piped,
                    extra: Vec::new(),
                    code: None,
                    signal: None,
                    pid: Some(pid),
                    spawn_error: Some((cp_io_error_code(&e), cp_refusal_reason(&e))),
                    run_error: None,
                },
            }
        }
        Err(e) => CpRun {
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_piped,
            stderr_piped,
            extra: Vec::new(),
            code: None,
            signal: None,
            pid: None,
            spawn_error: Some((cp_io_error_code(&e), cp_refusal_reason(&e))),
            run_error: None,
        },
    }
}

/// What a reader does at the read that crosses `maxBuffer`: end the child and
/// tell the waiting thread. Going through that thread's polling loop leaves a
/// fast child enough time to exit first. `ended` says the child is ended.
fn cp_limit_action(
    _child: &Child,
    _options: &CpRunOptions,
    limit_tx: Sender<()>,
    _ended: &Arc<AtomicBool>,
) -> Arc<dyn Fn() + Send + Sync> {
    #[cfg(unix)]
    let end = {
        let (pid, kill_signal) = (_child.id() as i32, _options.kill_signal);
        // SAFETY: a plain signal to the child.
        move || unsafe {
            let _ = libc::kill(pid, kill_signal);
        }
    };
    #[cfg(windows)]
    let end = {
        use std::os::windows::io::{AsRawHandle, BorrowedHandle};
        // SAFETY: the child owns its live process handle.
        let process = unsafe { BorrowedHandle::borrow_raw(_child.as_raw_handle()) }
            .try_clone_to_owned()
            .ok();
        let ended = _ended.clone();
        move || {
            // First: a process the child started may be writing.
            ended.store(true, Ordering::Release);
            // SAFETY: the duplicate stays open as long as this closure.
            if !process.as_ref().is_some_and(|process| unsafe {
                super::windows_child::TerminateProcess(process.as_raw_handle().cast(), 1) != 0
            }) {
                ended.store(false, Ordering::Release);
            }
        }
    };
    #[cfg(not(any(unix, windows)))]
    let end = || {};
    Arc::new(move || {
        end();
        let _ = limit_tx.send(());
    })
}

/// The bytes a thread reads from one of the child's pipes. Node closes the
/// pipes of a child it ends, since a process the child started may hold them
/// open: once `ended` is set nothing more is read or waited for.
struct PipedOutput {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: JoinHandle<()>,
}

fn cp_read_piped_output<R: Read + Send + 'static>(
    reader: Option<R>,
    options: &CpRunOptions,
    on_limit: Arc<dyn Fn() + Send + Sync>,
    ended: &Arc<AtomicBool>,
) -> Option<PipedOutput> {
    let max_buffer = options.max_buffer;
    let ended = ended.clone();
    reader.map(|mut reader| {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let output = bytes.clone();
        let reader = std::thread::spawn(move || {
            let mut chunk = [0_u8; 8192];
            let mut reported_limit = false;
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(_) if ended.load(Ordering::Acquire) => break,
                    Ok(read) => {
                        let mut output = output.lock().unwrap_or_else(|e| e.into_inner());
                        output.extend_from_slice(&chunk[..read]);
                        if !reported_limit && max_buffer > 0 && output.len() > max_buffer {
                            on_limit();
                            reported_limit = true;
                        }
                    }
                }
            }
        });
        PipedOutput { bytes, reader }
    })
}

fn cp_join_piped_output(output: Option<PipedOutput>, ended: &AtomicBool) -> Vec<u8> {
    let Some(PipedOutput { bytes, reader }) = output else {
        return Vec::new();
    };
    if !ended.load(Ordering::Acquire) {
        let _ = reader.join();
    }
    std::mem::take(&mut *bytes.lock().unwrap_or_else(|e| e.into_inner()))
}

fn cp_wait_for_buffered_child(
    child: &mut Child,
    options: &CpRunOptions,
    limit_rx: &mpsc::Receiver<()>,
    run_error: &mut Option<CpRunError>,
    ended: &AtomicBool,
) -> std::io::Result<ExitStatus> {
    let deadline = options.timeout.map(|timeout| Instant::now() + timeout);
    loop {
        if run_error.is_none() && limit_rx.try_recv().is_ok() {
            *run_error = Some(CpRunError::MaxBuffer);
            // A short child can exit between filling the pipe and this
            // notification. Preserve that real exit status, as Node does,
            // and terminate only a child that is still running.
            if let Some(status) = child.try_wait()? {
                return Ok(status);
            }
            if cp_terminate_child(child, options.kill_signal) {
                ended.store(true, Ordering::Release);
            }
        }

        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if run_error.is_none()
                    && deadline.is_some_and(|deadline| Instant::now() >= deadline)
                {
                    *run_error = Some(CpRunError::Timeout);
                    if cp_terminate_child(child, options.kill_signal) {
                        ended.store(true, Ordering::Release);
                    }
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => return Err(error),
        }
    }
}

fn cp_terminate_child(child: &mut Child, _kill_signal: i32) -> bool {
    #[cfg(unix)]
    // SAFETY: a plain signal to a child that is not reaped yet.
    unsafe {
        libc::kill(child.id() as i32, _kill_signal) == 0
    }
    #[cfg(not(unix))]
    {
        child.kill().is_ok()
    }
}
