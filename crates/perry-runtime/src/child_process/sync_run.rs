#[cfg(windows)]
use super::windows_child::Child;
use std::io::{Read, Write};
#[cfg(not(windows))]
use std::process::Child;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::value::JSValue;

use super::{
    cp_decode_status, cp_get_field, cp_io_error_code, cp_object_ptr, cp_read_kill_signal,
    cp_read_stdio, cp_stdio_slots, cp_value_to_bytes, CpExit, CpStdio, CP_SIGTERM,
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
    if n.is_finite() {
        Some(n)
    } else {
        None
    }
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

    if let Some(timeout) = cp_read_option_number(opts.get_nanbox_f64(), b"timeout") {
        if timeout > 0.0 {
            options.timeout = Some(Duration::from_millis(timeout as u64));
        }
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
    pub(super) code: Option<i32>,
    pub(super) signal: Option<i32>,
    pub(super) pid: Option<u32>,
    /// `Some((code, message))` when the child could not be spawned at all.
    pub(super) spawn_error: Option<(&'static str, String)>,
    /// `Some` for deterministic buffered execution failures after spawn.
    pub(super) run_error: Option<CpRunError>,
}

impl CpRun {
    pub(super) fn success(&self) -> bool {
        self.spawn_error.is_none() && self.run_error.is_none() && self.code == Some(0)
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
    let extra = {
        // shortcut: the child gets no descriptor for a pipe slot; connect it
        // when `output` has more than three slots.
        let unread = |kind: &CpStdio| match kind {
            CpStdio::Pipe => CpStdio::Ignore,
            kind => *kind,
        };
        let stdio: Vec<_> = options.stdio.iter().map(unread).collect();
        super::options::cp_apply_extra_stdio(&mut command, &stdio).map(drop)
    };
    #[cfg(not(any(unix, windows)))]
    let extra = Ok(());
    #[cfg(not(windows))]
    let launch = extra
        .and_then(|()| {
            let program = command.get_program().to_string_lossy();
            crate::agent_state::spawn::refuse_unclaimed_self(&program)
        })
        .and_then(|()| command.spawn());
    #[cfg(windows)]
    let launch = {
        let mut stdio = options.stdio[..3].to_vec();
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
    };
    match launch {
        Ok(mut child) => {
            let pid = child.id();
            let (limit_tx, limit_rx) = mpsc::channel();
            let stdout_reader =
                cp_read_piped_output(child.stdout.take(), options, pid, limit_tx.clone());
            let stderr_reader = cp_read_piped_output(child.stderr.take(), options, pid, limit_tx);
            if stdin_piped {
                if let (Some(input), Some(mut stdin)) = (&options.input, child.stdin.take()) {
                    let _ = stdin.write_all(input);
                }
            }
            drop(child.stdin.take());

            let mut run_error = None;
            match cp_wait_for_buffered_child(&mut child, options, &limit_rx, &mut run_error) {
                Ok(status) => {
                    let stdout = cp_join_piped_output(stdout_reader);
                    let stderr = cp_join_piped_output(stderr_reader);
                    let CpExit { code, signal } = cp_decode_status(&status);
                    if run_error.is_none()
                        && options.max_buffer > 0
                        && ((stdout_piped && stdout.len() > options.max_buffer)
                            || (stderr_piped && stderr.len() > options.max_buffer))
                    {
                        run_error = Some(CpRunError::MaxBuffer);
                    }
                    let (code, signal) = match run_error {
                        Some(CpRunError::Timeout) => (None, Some(options.kill_signal)),
                        _ => (code, signal),
                    };
                    CpRun {
                        stdout,
                        stderr,
                        stdout_piped,
                        stderr_piped,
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
                    code: None,
                    signal: None,
                    pid: Some(pid),
                    spawn_error: Some((cp_io_error_code(&e), e.to_string())),
                    run_error: None,
                },
            }
        }
        Err(e) => CpRun {
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_piped,
            stderr_piped,
            code: None,
            signal: None,
            pid: None,
            spawn_error: Some((cp_io_error_code(&e), e.to_string())),
            run_error: None,
        },
    }
}

fn cp_read_piped_output<R: Read + Send + 'static>(
    reader: Option<R>,
    options: &CpRunOptions,
    _pid: u32,
    limit_tx: Sender<()>,
) -> Option<JoinHandle<Vec<u8>>> {
    let max_buffer = options.max_buffer;
    #[cfg(unix)]
    let kill_signal = options.kill_signal;
    reader.map(|mut reader| {
        std::thread::spawn(move || {
            let mut output = Vec::new();
            let mut chunk = [0_u8; 8192];
            let mut reported_limit = false;
            loop {
                match reader.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        output.extend_from_slice(&chunk[..read]);
                        if !reported_limit && max_buffer > 0 && output.len() > max_buffer {
                            // Signal at the read that crosses the limit. Going
                            // through the parent's polling loop here leaves a
                            // fast child enough time to exit before the signal.
                            #[cfg(unix)]
                            unsafe {
                                let _ = libc::kill(_pid as i32, kill_signal);
                            }
                            let _ = limit_tx.send(());
                            reported_limit = true;
                        }
                    }
                }
            }
            output
        })
    })
}

fn cp_join_piped_output(reader: Option<JoinHandle<Vec<u8>>>) -> Vec<u8> {
    reader
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default()
}

fn cp_wait_for_buffered_child(
    child: &mut Child,
    options: &CpRunOptions,
    limit_rx: &mpsc::Receiver<()>,
    run_error: &mut Option<CpRunError>,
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
            cp_terminate_child(child, options.kill_signal);
        }

        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) => {
                if run_error.is_none()
                    && deadline.is_some_and(|deadline| Instant::now() >= deadline)
                {
                    *run_error = Some(CpRunError::Timeout);
                    cp_terminate_child(child, options.kill_signal);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            Err(error) => return Err(error),
        }
    }
}

fn cp_terminate_child(child: &mut Child, _kill_signal: i32) {
    #[cfg(unix)]
    unsafe {
        let _ = libc::kill(child.id() as i32, _kill_signal);
    }
    #[cfg(not(unix))]
    {
        let _ = child.kill();
    }
}
