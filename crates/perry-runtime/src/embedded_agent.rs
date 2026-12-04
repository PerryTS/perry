//! Run a compiled program as one agent of a larger host process.
//!
//! An embedder (a browser host running T3's Electron main process and backend
//! next to its page, each a separately linked Perry program) loads the
//! program's image and calls its `main` (renamed with `PERRY_ENTRY_SYMBOL`,
//! the image linked as a DLL that carries its own runtime) on a thread it
//! owns. The program behaves as a Node process would, except that ending it
//! must not end the host: `process.exit(code)` and a fatal uncaught exception
//! end this agent and return the status here instead of `ExitProcess`.
//!
//! `perry_embedded_agent_run_v1` leaves everything else that is process-wide
//! (stdio handles, environment, current directory, console control handlers)
//! the host's. `perry_embedded_agent_run_v2` gives the program its own:
//! see `crate::agent_state`.

/// The program's `main`: module init, its event loop until no work is left,
/// then the natural exit sequence; returns the exit status. "C-unwind": a JS
/// throw or `process.exit` unwinds out of it to the base trap below.
pub type EmbeddedMain = extern "C-unwind" fn() -> i32;

/// Run `entry` on the calling thread and return its exit status: the value
/// `main` returns, the code given to `process.exit`, or 1 after a fatal
/// uncaught exception / unhandled rejection (reported on stderr, as Node does).
#[unsafe(no_mangle)]
pub extern "C" fn perry_embedded_agent_run_v1(entry: EmbeddedMain) -> i32 {
    run_contained(entry)
}

/// `entry` under a worker base trap: `process.exit` (and every other
/// controlled stop) on this thread ends the agent there, as on a
/// `worker_threads` Worker, with the status left in `process.exitCode`.
fn run_contained(entry: EmbeddedMain) -> i32 {
    // A fresh `process.exitCode` for this run (the thread may have run one).
    crate::process::js_process_exit_code_set(f64::from_bits(crate::value::TAG_UNDEFINED));
    let outcome = crate::exception::run_worker_body(|| entry());
    let stopped = crate::loop_interrupt::take_terminated();
    match outcome {
        Ok(code) => code,
        Err(_) if stopped => match crate::agent_state::take_pending_exit() {
            Some(code) => code,
            None => crate::process::js_process_pending_exit_code(),
        },
        Err(thrown) => {
            crate::exception::print_uncaught(thrown);
            1
        }
    }
}

/// Run `entry` on the calling thread with its own process state (current
/// directory, environment, argv/execPath/title, standard descriptors, signal
/// delivery, fatal-exit containment) from `config`; returns its exit status
/// as [`perry_embedded_agent_run_v1`] does, plus:
/// - the code of a termination the host requested (a signal with no
///   listener: 1; the soft heap limit: 134), and
/// - 134 after `process.abort()`, 1 after a stack overflow the runtime could
///   not report as a `RangeError`.
///
/// Returns -1 without running anything when `config` is null or invalid (a
/// struct of an unknown size, a relative `cwd`, a stdio handle that cannot be
/// duplicated); the reason is printed on the host's stderr.
///
/// # Safety
/// `config` must point to a valid [`crate::agent_state::PerryAgentConfigV1`].
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_embedded_agent_run_v2(
    entry: EmbeddedMain,
    config: *const crate::agent_state::PerryAgentConfigV1,
) -> i32 {
    if config.is_null() {
        eprintln!("perry_embedded_agent_run_v2: null configuration");
        return -1;
    }
    if let Err(error) = unsafe { crate::agent_state::install(&*config) } {
        eprintln!("perry_embedded_agent_run_v2: configuration refused: {error:?}");
        return -1;
    }
    crate::agent_state::install_panic_report();
    crate::agent_state::reset_heap_limit_latch();
    let termination = crate::loop_interrupt::TerminationHandle::new();
    crate::loop_interrupt::install_current(termination.clone());
    crate::agent_state::arm_termination(termination);
    crate::agent_state::begin_program_run();
    let code = run_contained(entry);
    crate::agent_state::end_program_run();
    crate::agent_state::disarm_termination();
    crate::loop_interrupt::clear_current();
    crate::agent_state::uninstall();
    code
}

/// Deliver signal `signo` (POSIX numbering: 1 SIGHUP, 2 SIGINT, 15 SIGTERM,
/// 21 SIGBREAK, 9 SIGKILL) to the agent running in this image, from any
/// thread. With a `process.on(<signal>)` listener the listener runs on the
/// agent's loop (returns 1); without one the agent ends with exit code 1, as
/// a process the signal killed (returns 0). -1: no `run_v2` agent is running
/// or the signal is not one an agent can receive.
#[unsafe(no_mangle)]
pub extern "C" fn perry_embedded_agent_signal_v1(signo: i32) -> i32 {
    if !crate::agent_state::active() {
        return -1;
    }
    crate::os::signal::deliver_agent_signal(signo)
}

// Embedder-only symbol: anchor it against the auto-optimize dead-strip.
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_EMBEDDED_AGENT_RUN: extern "C" fn(EmbeddedMain) -> i32 = perry_embedded_agent_run_v1;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_EMBEDDED_AGENT_RUN_V2: unsafe extern "C" fn(
    EmbeddedMain,
    *const crate::agent_state::PerryAgentConfigV1,
) -> i32 = perry_embedded_agent_run_v2;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_EMBEDDED_AGENT_SIGNAL: extern "C" fn(i32) -> i32 = perry_embedded_agent_signal_v1;

#[cfg(test)]
mod tests {
    use super::perry_embedded_agent_run_v1;

    extern "C-unwind" fn exits_with_five() -> i32 {
        crate::process::js_process_exit(5.0);
        unreachable!("process.exit returned on an embedded agent")
    }

    extern "C-unwind" fn throws() -> i32 {
        crate::exception::throw_program_value(1.0);
    }

    extern "C-unwind" fn returns_three() -> i32 {
        3
    }

    /// process.exit / an uncaught throw end the embedded agent, not the
    /// (test) process, and the host thread gets the status back.
    #[test]
    fn embedded_agent_contains_exit_and_uncaught_throw() {
        let codes = std::thread::spawn(|| {
            [
                perry_embedded_agent_run_v1(returns_three),
                perry_embedded_agent_run_v1(exits_with_five),
                perry_embedded_agent_run_v1(throws),
            ]
        })
        .join()
        .expect("embedded agent thread panicked");
        assert_eq!(codes, [3, 5, 1]);
    }
}
