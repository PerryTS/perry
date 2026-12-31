use super::*;

use crate::value::JSValue;

pub(crate) const CP_SIGTERM: i32 = 15;

/// The signals of `os.constants.signals`. For a number with two names the first
/// is the one Node reports.
#[cfg(unix)]
const SIGNALS: &[(&str, i32)] = &[
    ("SIGHUP", libc::SIGHUP),
    ("SIGINT", libc::SIGINT),
    ("SIGQUIT", libc::SIGQUIT),
    ("SIGILL", libc::SIGILL),
    ("SIGTRAP", libc::SIGTRAP),
    ("SIGABRT", libc::SIGABRT),
    ("SIGBUS", libc::SIGBUS),
    ("SIGFPE", libc::SIGFPE),
    ("SIGKILL", libc::SIGKILL),
    ("SIGUSR1", libc::SIGUSR1),
    ("SIGSEGV", libc::SIGSEGV),
    ("SIGUSR2", libc::SIGUSR2),
    ("SIGPIPE", libc::SIGPIPE),
    ("SIGALRM", libc::SIGALRM),
    ("SIGTERM", libc::SIGTERM),
    ("SIGCHLD", libc::SIGCHLD),
    ("SIGCONT", libc::SIGCONT),
    ("SIGSTOP", libc::SIGSTOP),
    ("SIGTSTP", libc::SIGTSTP),
    ("SIGTTIN", libc::SIGTTIN),
    ("SIGTTOU", libc::SIGTTOU),
    ("SIGURG", libc::SIGURG),
    ("SIGXCPU", libc::SIGXCPU),
    ("SIGXFSZ", libc::SIGXFSZ),
    ("SIGVTALRM", libc::SIGVTALRM),
    ("SIGPROF", libc::SIGPROF),
    ("SIGWINCH", libc::SIGWINCH),
    ("SIGIO", libc::SIGIO),
    ("SIGSYS", libc::SIGSYS),
    #[cfg(target_os = "linux")]
    ("SIGSTKFLT", libc::SIGSTKFLT),
    #[cfg(target_os = "linux")]
    ("SIGPWR", libc::SIGPWR),
    #[cfg(target_os = "macos")]
    ("SIGINFO", 29),
    ("SIGIOT", libc::SIGABRT),
    #[cfg(any(target_os = "linux", target_os = "android"))]
    ("SIGPOLL", libc::SIGPOLL),
];

/// Node's names on Windows, where a number is only a token.
#[cfg(windows)]
const SIGNALS: &[(&str, i32)] = &[
    ("SIGHUP", 1),
    ("SIGINT", 2),
    ("SIGQUIT", 3),
    ("SIGILL", 4),
    ("SIGFPE", 8),
    ("SIGKILL", 9),
    ("SIGSEGV", 11),
    ("SIGTERM", CP_SIGTERM),
    ("SIGBREAK", 21),
    ("SIGABRT", 22),
];

#[cfg(not(any(unix, windows)))]
const SIGNALS: &[(&str, i32)] = &[
    ("SIGHUP", 1),
    ("SIGINT", 2),
    ("SIGABRT", 6),
    ("SIGKILL", 9),
    ("SIGSEGV", 11),
    ("SIGTERM", CP_SIGTERM),
];

pub(crate) fn cp_signal_name(sig: i32) -> &'static str {
    let signal = SIGNALS.iter().find(|(_, number)| *number == sig);
    signal.map_or("SIGTERM", |(name, _)| name)
}

/// The number of the signal `name`, in any letter case, as Node's
/// `kill()` and `killSignal` take it.
pub(crate) fn cp_signal_number(name: &str) -> Option<i32> {
    let signal = SIGNALS
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name));
    signal.map(|(_, number)| *number)
}

pub(crate) fn cp_signal_from_value(signal: f64) -> i32 {
    match requested_signal(signal) {
        // Windows ends the child whatever the signal, and Node reports these alone.
        number if cfg!(windows) && !matches!(number, 0 | 2 | 3 | 9 | CP_SIGTERM) => 9,
        number => number,
    }
}

fn requested_signal(signal: f64) -> i32 {
    let js = JSValue::from_bits(signal.to_bits());
    if js.is_undefined() || js.is_null() {
        return CP_SIGTERM;
    }
    // `kill(9)` — numeric forms must be checked BEFORE the string lookup:
    // `cp_value_to_string` routes through the unified accessor, which coerces
    // numbers to their string form ("9"), and "9" is not a signal name. An
    // int32 can also arrive NaN-boxed, which a raw `is_finite()` misses.
    if js.is_number() {
        let n = js.as_number() as i32;
        return if n == 0 { CP_SIGTERM } else { n };
    }
    if let Some(name) = cp_value_to_string(signal) {
        return cp_signal_number(&name).unwrap_or(CP_SIGTERM);
    }
    CP_SIGTERM
}

/// Strict signal predicate for argument validation. The execution helper keeps
/// its historical SIGTERM fallback, while public APIs must reject unknown,
/// fractional, and non-signal values synchronously like Node.
pub(crate) fn cp_signal_is_valid(signal: f64) -> bool {
    let js = JSValue::from_bits(signal.to_bits());
    if js.is_number() {
        let number = js.as_number();
        let n = number as i32;
        return number.is_finite()
            && number.fract() == 0.0
            && cp_signal_number(cp_signal_name(n)) == Some(n);
    }
    js.is_any_string()
        && cp_value_to_string(signal).is_some_and(|name| cp_signal_number(&name).is_some())
}

pub(crate) fn cp_throw_unknown_signal(signal: f64) -> ! {
    let message = format!(
        "Unknown signal: {}",
        crate::builtins::format_jsvalue(signal, 0)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_UNKNOWN_SIGNAL")
}

/// The signal number of `ChildProcess#kill([signal])`; throws for a signal that
/// Node does not know. `0` sends nothing: it asks whether the child is there.
pub(crate) fn cp_kill_argument(signal: f64) -> i32 {
    let js = JSValue::from_bits(signal.to_bits());
    if js.is_number() && js.as_number() == 0.0 {
        return 0;
    }
    if !js.is_undefined() && !cp_signal_is_valid(signal) {
        cp_throw_unknown_signal(signal);
    }
    cp_signal_from_value(signal)
}

pub(crate) fn cp_read_kill_signal(opts_val: f64) -> i32 {
    if cp_object_ptr(opts_val).is_none() {
        return CP_SIGTERM;
    }
    cp_signal_from_value(cp_get_field(opts_val, b"killSignal"))
}

pub(crate) fn cp_read_timeout(opts_val: f64) -> Option<std::time::Duration> {
    cp_object_ptr(opts_val)?;
    let value = cp_get_field(opts_val, b"timeout");
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        return None;
    }
    let timeout = js.to_number();
    if timeout.is_finite() && timeout > 0.0 {
        Some(std::time::Duration::from_millis(timeout as u64))
    } else {
        None
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_signal_that_windows_does_not_have_kills() {
        let _guard = crate::gc::global_side_table_test_lock();
        let sent = |name: &str| cp_signal_name(cp_kill_argument(cp_box_string(name)));
        assert_eq!(["SIGHUP", "SIGABRT", "SIGBREAK"].map(sent), ["SIGKILL"; 3]);
        let kept = ["SIGINT", "SIGQUIT", "SIGKILL", "SIGTERM"];
        assert_eq!(kept.map(sent), kept);
        assert_eq!(cp_kill_argument(0.0), 0);
    }
}
