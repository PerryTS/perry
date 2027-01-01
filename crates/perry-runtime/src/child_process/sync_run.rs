#[cfg(windows)]
use super::windows_child::Child;
use std::io::{Read, Write};
#[cfg(not(windows))]
use std::process::Child;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::value::JSValue;

use super::{
    CP_SIGTERM, CpExit, CpStdio, cp_decode_status, cp_get_field, cp_io_error_code, cp_object_ptr,
    cp_read_kill_signal, cp_read_stdio, cp_refusal_reason, cp_stdio_slots, cp_value_to_bytes,
};

const CP_DEFAULT_MAX_BUFFER: usize = 1024 * 1024;

/// Options that affect buffered sync execution after the `Command` is built.
pub(crate) struct CpRunOptions {
    input: Option<Arc<Vec<u8>>>,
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
        options.input = Some(Arc::new(input));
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
    /// The child closed its stdin before it read all of `input`. Unlike the
    /// others, it does not end the call.
    Input,
}

impl CpRunError {
    pub(super) fn code(self) -> &'static str {
        match self {
            Self::MaxBuffer => "ENOBUFS",
            Self::Timeout => "ETIMEDOUT",
            // libuv's names for a closed pipe.
            Self::Input if cfg!(windows) => "EOF",
            Self::Input => "EPIPE",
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
    let mut standard = Ok(());
    for fd in 0..3 {
        let stdio = match options.stdio[fd] {
            CpStdio::Pipe if fd > 0 || stdin_piped => Stdio::piped(),
            CpStdio::Pipe | CpStdio::Ignore => Stdio::null(),
            CpStdio::Inherit => Stdio::inherit(),
            CpStdio::Fd(source) => super::cp_stdio_from_fd(source).unwrap_or_else(|error| {
                standard = Err(error);
                Stdio::null()
            }),
        };
        match fd {
            0 => command.stdin(stdio),
            1 => command.stdout(stdio),
            _ => command.stderr(stdio),
        };
    }
    #[cfg(unix)]
    let extra =
        standard.and_then(|()| super::options::cp_apply_extra_stdio(&mut command, &options.stdio));
    #[cfg(not(any(unix, windows)))]
    let extra = standard.map(|()| Vec::<(usize, super::options::CpParentPipe)>::new());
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
        standard
            .and_then(|()| {
                super::windows_child::spawn(
                    &mut command,
                    &stdio,
                    options.argv0.as_deref(),
                    options.clear_environment,
                    options.detached,
                )
            })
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
            let stdin = child.stdin.take();
            let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
            let run = Arc::new(SyncRun::new(child, options));
            // Before the pipes that can end the call: the child may fill one first.
            if let (Some(input), Some(mut stdin)) = (&options.input, stdin) {
                let input = input.clone();
                run.spawn_pipe_thread(move |run| {
                    let closed = std::io::ErrorKind::BrokenPipe;
                    if stdin.write_all(&input).is_err_and(|e| e.kind() == closed) {
                        run.lock().input_refused = true;
                    }
                });
            }
            if let Some(stdout) = stdout {
                run.read_pipe(1, stdout);
            }
            if let Some(stderr) = stderr {
                run.read_pipe(2, stderr);
            }
            for (slot, pipe) in extra {
                run.read_pipe(slot, std::fs::File::from(pipe));
            }

            match run.wait(options.timeout) {
                Ok((status, mut ended)) => {
                    let mut outputs = std::mem::take(&mut ended.outputs).into_iter().skip(1);
                    let stdout = outputs.next().unwrap_or_default();
                    let stderr = outputs.next().unwrap_or_default();
                    let extra = (options.stdio[3..].iter().zip(outputs))
                        .map(|(kind, output)| (*kind == CpStdio::Pipe).then_some(output))
                        .collect();
                    let refused = ended.input_refused.then_some(CpRunError::Input);
                    let run_error = ended.run_error.or(refused);
                    let CpExit { code, signal } = cp_decode_status(&status);
                    // Windows has no signals: the child this process ended left
                    // with a plain exit code.
                    let (code, signal) = if cfg!(windows) && ended.terminated {
                        (None, Some(options.kill_signal))
                    } else {
                        (code, signal)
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

/// A running synchronous call, shared with the threads of its pipes.
struct SyncRun {
    state: Mutex<SyncState>,
    /// A pipe thread is done, or the call ended.
    changed: Condvar,
    max_buffer: usize,
    kill_signal: i32,
}

struct SyncState {
    child: Child,
    /// `Some` once the child is reaped: its id is then free for another process.
    /// The lock is held to reap and to signal, so a signal never goes to that one.
    status: Option<ExitStatus>,
    /// Why this process ended the call. Node then closes the pipes, since a
    /// process the child started may hold them open, so nothing more is read
    /// or waited for but the exit of the child.
    run_error: Option<CpRunError>,
    /// The child was running when the call ended, and was told to end.
    terminated: bool,
    /// What was read from each slot.
    outputs: Vec<Vec<u8>>,
    /// Of all slots: Node compares the sum with `maxBuffer`.
    output_len: usize,
    open_pipes: usize,
    /// See [`CpRunError::Input`].
    input_refused: bool,
}

impl SyncState {
    /// End the call. The first reason stays.
    fn end(&mut self, error: CpRunError, kill_signal: i32) {
        if self.run_error.is_some() {
            return;
        }
        self.run_error = Some(error);
        if self.status.is_none() {
            self.terminated = cp_terminate_child(&mut self.child, kill_signal);
        }
    }
}

impl SyncRun {
    fn new(child: Child, options: &CpRunOptions) -> Self {
        Self {
            state: Mutex::new(SyncState {
                child,
                status: None,
                run_error: None,
                terminated: false,
                outputs: vec![Vec::new(); options.stdio.len()],
                output_len: 0,
                open_pipes: 0,
                input_refused: false,
            }),
            changed: Condvar::new(),
            max_buffer: options.max_buffer,
            kill_signal: options.kill_signal,
        }
    }

    fn lock(&self) -> MutexGuard<'_, SyncState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Run `work`, which owns one of the pipes, on a thread the call waits for.
    fn spawn_pipe_thread(self: &Arc<Self>, work: impl FnOnce(&Self) + Send + 'static) {
        self.lock().open_pipes += 1;
        let run = self.clone();
        std::thread::spawn(move || {
            work(&run);
            run.lock().open_pipes -= 1;
            run.changed.notify_all();
        });
    }

    fn read_pipe(self: &Arc<Self>, slot: usize, mut pipe: impl Read + Send + 'static) {
        self.spawn_pipe_thread(move |run| {
            let mut chunk = [0_u8; 8192];
            while let Ok(read @ 1..) = pipe.read(&mut chunk) {
                let mut state = run.lock();
                if state.run_error.is_some() {
                    break;
                }
                state.outputs[slot].extend_from_slice(&chunk[..read]);
                state.output_len += read;
                if run.max_buffer > 0 && state.output_len > run.max_buffer {
                    // Here and not in the waiting thread, whose polling leaves a
                    // fast child enough time to exit first.
                    state.end(CpRunError::MaxBuffer, run.kill_signal);
                    break;
                }
            }
        });
    }

    /// Wait for the child to exit and its pipes to end, or for the call to be ended.
    fn wait(
        &self,
        timeout: Option<Duration>,
    ) -> std::io::Result<(ExitStatus, MutexGuard<'_, SyncState>)> {
        let deadline = timeout.map(|timeout| Instant::now() + timeout);
        let mut state = self.lock();
        loop {
            if state.status.is_none() {
                state.status = state.child.try_wait()?;
            }
            if let Some(status) = state.status
                && (state.run_error.is_some() || state.open_pipes == 0)
            {
                return Ok((status, state));
            }
            let left = deadline.map(|deadline| deadline.saturating_duration_since(Instant::now()));
            if state.run_error.is_none() && left == Some(Duration::ZERO) {
                state.end(CpRunError::Timeout, self.kill_signal);
                continue;
            }
            // Only the exit has to be polled; `changed` tells the rest.
            let pause = match state.status {
                None => Duration::from_millis(1),
                Some(_) => left.unwrap_or(Duration::from_secs(3600)),
            };
            state = self
                .changed
                .wait_timeout(state, pause)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
    }
}

/// Whether the running `child` was told to end.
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

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A process left behind crosses `maxBuffer` after the child was reaped: the
    /// call ends, with no signal to an id that may be another process by then.
    #[test]
    fn a_reaped_child_is_not_signalled() {
        let mut child = Command::new("/bin/sh")
            .args(["-c", "(sleep 0.5; printf 0123456789; sleep 5) & exit 5"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let options = CpRunOptions {
            max_buffer: 4,
            ..Default::default()
        };
        let run = Arc::new(SyncRun::new(child, &options));
        run.read_pipe(1, stdout);
        let begun = Instant::now();
        let (status, state) = run.wait(None).unwrap();
        assert!(begun.elapsed() < Duration::from_secs(4));
        assert_eq!(status.code(), Some(5));
        assert!(state.run_error == Some(CpRunError::MaxBuffer));
        assert!(!state.terminated);
        assert_eq!(state.outputs[1], b"0123456789");
    }
}
