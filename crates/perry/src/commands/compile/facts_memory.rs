//! The memory limit and the time limit of the whole-program analysis.
//!
//! The analysis of most programs needs far less memory than the computer has.
//! Of a few it needs more than there is, and then the computer swaps or the
//! system ends the compiler. So past [`limit`] (half of the memory this
//! process can get, or the limit of code generation where that is less) a
//! thread sets the flag the analysis reads
//! (`FactsConfig::stop`), and the program is compiled without the analysis:
//! correct, and slower.
//!
//! `--facts-memory <GB|unlimited>` or [`VARIABLE`] set another limit.
//!
//! The same thread stops an analysis that runs past [`time_limit`], so that no
//! build waits for it without an end.

use super::host_memory;
use crate::compile_line::{self, Event};
use perry_wpfacts::Progress;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

pub(super) const VARIABLE: &str = "PERRY_FACTS_MAX_MEMORY";

/// The part of the memory the compiler may hold while it analyses.
const SHARE: u64 = 2;

/// The time limit in seconds (0 = none).
pub(super) const TIME_VARIABLE: &str = "PERRY_FACTS_BUDGET_SECS";

const DEFAULT_SECS: u64 = 30 * 60;

const GIB: f64 = (1u64 << 30) as f64;

/// Between two looks at the memory. An analysis can take half a gigabyte more
/// in a second; a look takes microseconds.
const LOOK: Duration = Duration::from_millis(100);

/// Between two lines that say that the analysis still runs.
const STILL: Duration = Duration::from_secs(10);

/// An analysis that runs this long is not a usual one: most end in seconds.
const LONG: Duration = Duration::from_secs(60);

/// The step of a limit taken from the memory that is free now, so that the
/// next build has the same one and finds what an earlier build learnt.
const STEP: u64 = 256 << 20;

/// The analysis was asked to stop. The next one takes it back.
static STOP: AtomicBool = AtomicBool::new(false);

/// When it was asked, and what the process held then.
static STOPPED_AT: Mutex<Option<(Instant, u64)>> = Mutex::new(None);

/// The analysis was asked to stop because its time was up.
static TIMED_OUT: AtomicBool = AtomicBool::new(false);

/// This build was told that it has no analysis ([`leave_out`]).
static LEFT_OUT: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Limit {
    pub(super) bytes: u64,
    /// The memory this process can get, where the system says it.
    of: Option<u64>,
    /// What code generation may hold is the limit, not a share of `of`.
    codegen: bool,
}

/// Gigabytes as bytes; `unlimited` and 0 are 0.
pub(super) fn parse(value: &str) -> Option<u64> {
    let value = value.trim();
    if value.eq_ignore_ascii_case("unlimited") {
        return Some(0);
    }
    let gb = value.parse::<f64>().ok()?;
    let bytes = gb * GIB;
    (gb >= 0.0 && bytes <= u64::MAX as f64).then_some(bytes as u64)
}

/// `None`: no limit.
pub(super) fn limit() -> Option<Limit> {
    let set = std::env::var(VARIABLE).ok().and_then(|v| parse(&v));
    let held = host_memory::resident().unwrap_or(0);
    let codegen = perry_codegen::workers::process_memory_limit(held);
    limit_of(set, host_memory::available(), codegen)
}

/// `codegen`: what the process may hold while it generates code. A sixteenth
/// of it is left for what the analysis takes between two looks.
fn limit_of(set: Option<u64>, of: Option<u64>, codegen: Option<u64>) -> Option<Limit> {
    let half = of.map(|all| all / SHARE);
    let codegen = codegen.map(|limit| (limit / 16 * 15 / STEP).max(1) * STEP);
    match (set, codegen) {
        (None, Some(bytes)) if half.is_none_or(|half| bytes < half) => Some(Limit {
            bytes,
            of,
            codegen: true,
        }),
        _ => {
            let bytes = set.or(half)?;
            (bytes != 0).then_some(Limit {
                bytes,
                of,
                codegen: false,
            })
        }
    }
}

/// The time the analysis may take, all of its passes together. `None`: no
/// limit.
pub(super) fn time_limit() -> Option<Duration> {
    time_limit_of(super::program_facts::env_count(TIME_VARIABLE))
}

fn time_limit_of(set: Option<u64>) -> Option<Duration> {
    let secs = set.unwrap_or(DEFAULT_SECS);
    (secs != 0).then(|| Duration::from_secs(secs))
}

/// The last analysis was stopped at its time limit.
pub(super) fn timed_out() -> bool {
    TIMED_OUT.load(Ordering::Relaxed)
}

/// The flag of `FactsConfig::stop`.
pub(super) fn flag() -> &'static AtomicBool {
    &STOP
}

static PROGRESS: Progress = Progress {
    steps: AtomicU64::new(0),
    solved: AtomicBool::new(false),
};

/// `FactsConfig::progress`.
pub(super) fn progress() -> &'static Progress {
    &PROGRESS
}

fn show_progress() {
    compile_line::tell(Event::Analysis {
        steps: PROGRESS.steps.load(Ordering::Relaxed),
        solved: PROGRESS.solved.load(Ordering::Relaxed),
    });
}

/// The last analysis was stopped here.
pub(super) fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Looks at the memory while the analysis runs, until it is dropped.
pub(super) struct Watch {
    thread: Option<(mpsc::Sender<()>, std::thread::JoinHandle<()>)>,
}

impl Watch {
    /// `before`: how long an earlier part of the analysis took.
    pub(super) fn start(before: Duration) -> Watch {
        let tell = std::io::IsTerminal::is_terminal(&std::io::stderr())
            || std::env::var("PERRY_CODEGEN_PROGRESS").is_ok_and(|v| v != "0");
        *STOPPED_AT.lock().unwrap() = None;
        PROGRESS.steps.store(0, Ordering::Relaxed);
        PROGRESS.solved.store(false, Ordering::Relaxed);
        TIMED_OUT.store(false, Ordering::Relaxed);
        Self::with(
            limit(),
            time_limit(),
            before,
            tell,
            host_memory::resident,
            &STOP,
        )
    }

    fn with(
        limit: Option<Limit>,
        time: Option<Duration>,
        before: Duration,
        tell: bool,
        held: impl Fn() -> Option<u64> + Send + 'static,
        stop: &'static AtomicBool,
    ) -> Watch {
        stop.store(false, Ordering::Relaxed);
        let over = move || {
            let (limit, held) = (limit?, held()?);
            (held > limit.bytes).then_some(held)
        };
        let ask = move |held: u64| {
            *STOPPED_AT.lock().unwrap() = Some((Instant::now(), held));
            stop.store(true, Ordering::Relaxed);
        };
        // The first look is here: the outcome of an analysis that starts past
        // the limit does not depend on a thread.
        if let Some(held) = over() {
            ask(held);
            return Watch { thread: None };
        }
        if limit.is_none() && time.is_none() && !tell && !compile_line::active() {
            return Watch { thread: None };
        }
        let started = Instant::now();
        let (end, ended) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new()
            .name("facts-memory".into())
            .spawn(move || {
                let mut told = before.as_secs() / STILL.as_secs();
                let mut looks = 0u32;
                let mut warned = false;
                while let Err(mpsc::RecvTimeoutError::Timeout) = ended.recv_timeout(LOOK) {
                    if let Some(held) = over() {
                        ask(held);
                        return;
                    }
                    if time.is_some_and(|time| before + started.elapsed() >= time) {
                        TIMED_OUT.store(true, Ordering::Relaxed);
                        ask(host_memory::resident().unwrap_or(0));
                        return;
                    }
                    looks += 1;
                    if looks % 3 == 0 {
                        show_progress();
                    }
                    let ran = before + started.elapsed();
                    let steps = ran.as_secs() / STILL.as_secs();
                    if tell && steps > told {
                        told = steps;
                        eprintln!("{}", still(ran.as_secs(), host_memory::resident()));
                    }
                    // The progress line says that it runs, not what to do.
                    if compile_line::active()
                        && ran >= LONG
                        && !std::mem::replace(&mut warned, true)
                    {
                        eprintln!("{}", long(ran.as_secs(), host_memory::resident()));
                    }
                }
            });
        // Without a thread the analysis runs without a limit, as it did.
        Watch {
            thread: thread.ok().map(|thread| (end, thread)),
        }
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((end, thread)) = self.thread.take() {
            drop(end);
            let _ = thread.join();
            show_progress();
        }
    }
}

/// `n` bytes in gigabytes: `8`, `7.7`, `0.25`.
fn gb(bytes: u64) -> String {
    let gb = bytes as f64 / GIB;
    let text = if gb < 1.0 {
        format!("{gb:.2}")
    } else {
        format!("{gb:.1}")
    };
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn still(secs: u64, held: Option<u64>) -> String {
    let held = held.map_or(String::new(), |held| format!(", {} GB", gb(held)));
    format!("perry: still analysing the program, {secs} s{held}; --facts off builds without it")
}

fn long(secs: u64, held: Option<u64>) -> String {
    let held = held.map_or(String::new(), |held| format!(" and {} GB", gb(held)));
    format!(
        "The analysis of this program takes very long: {secs} s{held} so far. \
         To build without it, press Ctrl-C and add --facts off; the program is then slower."
    )
}

/// The build goes on without the analysis; the text for the user.
pub(super) fn leave_out(limit: Limit, earlier: bool) -> String {
    LEFT_OUT.store(true, Ordering::Relaxed);
    message(limit, earlier)
}

/// The build goes on without the analysis, whose time was up.
pub(super) fn leave_out_late() -> String {
    LEFT_OUT.store(true, Ordering::Relaxed);
    late_message(time_limit().unwrap_or_default())
}

fn late_message(limit: Duration) -> String {
    let secs = limit.as_secs();
    let limit = match secs {
        60.. if secs % 60 == 0 => format!("{} min", secs / 60),
        _ => format!("{secs} s"),
    };
    format!(
        "warning: perry stopped the whole-program analysis: it took more than {limit}. The program is complete and correct, but runs slower.\n  \
         To let the analysis finish, give it more time: {TIME_VARIABLE}=<seconds> (0 = unlimited). \
         To save its time, skip it: --facts off."
    )
}

/// Whether the analysis this build just asked for was left out here.
pub(super) fn take_left_out() -> bool {
    LEFT_OUT.swap(false, Ordering::Relaxed)
}

/// What the user is told: once per build, now stopped or (`earlier`) skipped
/// because an earlier build of the same program was stopped.
fn message(limit: Limit, earlier: bool) -> String {
    let of = match limit.of {
        _ if limit.codegen => {
            ", which is what PERRY_CODEGEN_MEMORY_MB or the free memory leaves it".to_string()
        }
        Some(all) => format!(" of the {} GB this build can use", gb(all)),
        None => String::new(),
    };
    let needed = format!("more than {} GB of memory{of}", gb(limit.bytes));
    let what = if earlier {
        format!(
            "skipped the whole-program analysis: in an earlier build of this program it needed {needed}"
        )
    } else {
        format!("stopped the whole-program analysis: it needed {needed}")
    };
    format!(
        "warning: perry {what}. The program is complete and correct, but runs slower.\n  \
         To let the analysis finish, give it more memory: --facts-memory <GB> (or unlimited). \
         To save its time, skip it: --facts off."
    )
}

/// After a stopped analysis: give its memory back before code generation.
pub(super) fn give_back(report: bool) {
    let ended = Instant::now();
    let before = host_memory::resident();
    host_memory::return_freed();
    if let Some((at, held)) = (*STOPPED_AT.lock().unwrap()).filter(|_| report) {
        let mb = |bytes: Option<u64>| bytes.unwrap_or(0) >> 20;
        eprintln!(
            "perry: wpfacts: memory stop at {} MB; the analysis ended {} ms later ({} MB held, {} MB after giving back)",
            held >> 20,
            ended.saturating_duration_since(at).as_millis(),
            mb(before),
            mb(host_memory::resident()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    const G: u64 = 1 << 30;

    #[test]
    fn the_limit_is_half_of_the_memory_or_the_one_set() {
        let half = limit_of(None, Some(16 * G), None).unwrap();
        assert_eq!(half.bytes, 8 * G);
        assert_eq!(
            limit_of(parse("12"), Some(16 * G), Some(G)).unwrap().bytes,
            12 * G
        );
        assert_eq!(limit_of(parse("1.5"), None, None).unwrap().bytes, 3 * G / 2);
        assert_eq!(limit_of(parse("unlimited"), Some(16 * G), Some(G)), None);
        assert_eq!(limit_of(parse("0"), Some(16 * G), None), None);
        assert_eq!(limit_of(None, None, None), None);
        for bad in ["", "much", "-1", "NaN", "inf"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_long_analysis_says_how_to_build_without_it() {
        assert_eq!(
            long(61, Some(7 * G)),
            "The analysis of this program takes very long: 61 s and 7 GB so far. \
             To build without it, press Ctrl-C and add --facts off; the program is then slower."
        );
    }

    #[test]
    fn less_memory_for_code_generation_is_the_limit() {
        // 2,700 MB, less a sixteenth, in steps of 256 MB.
        let limit = limit_of(None, Some(48 * G), Some(2700 << 20)).unwrap();
        assert_eq!(limit.bytes, 2304 << 20);
        assert!(message(limit, false).contains(
            "more than 2.2 GB of memory, which is what PERRY_CODEGEN_MEMORY_MB or the free memory leaves it. The program"
        ));
        assert_eq!(limit_of(None, None, Some(1)).unwrap().bytes, STEP);
        let half = limit_of(None, Some(4 * G), Some(3 * G)).unwrap();
        assert_eq!(half.bytes, 2 * G);
    }

    fn flag() -> &'static AtomicBool {
        Box::leak(Box::new(AtomicBool::new(true)))
    }

    #[test]
    fn past_the_limit_the_flag_is_set_and_within_it_is_not() {
        let limit = limit_of(Some(10), None, None);
        // At the first look: no thread.
        let stop = flag();
        let watch = Watch::with(limit, None, Duration::ZERO, false, || Some(11), stop);
        assert!(watch.thread.is_none() && stop.load(Ordering::Relaxed));
        // Later: the thread sees it.
        static HELD: AtomicU64 = AtomicU64::new(10);
        let stop = flag();
        let held = || Some(HELD.load(Ordering::Relaxed));
        let watch = Watch::with(limit, None, Duration::ZERO, false, held, stop);
        assert!(watch.thread.is_some() && !stop.load(Ordering::Relaxed));
        HELD.store(11, Ordering::Relaxed);
        let since = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            assert!(since.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(watch);
    }

    #[test]
    fn without_a_limit_nobody_watches() {
        let stop = flag();
        let watch = Watch::with(None, None, Duration::ZERO, false, || Some(u64::MAX), stop);
        assert!(watch.thread.is_none() && !stop.load(Ordering::Relaxed));
    }

    #[test]
    fn past_the_time_the_flag_is_set() {
        assert_eq!(time_limit_of(None), Some(Duration::from_secs(1800)));
        assert_eq!(time_limit_of(Some(0)), None);
        let stop = flag();
        let time = Some(Duration::from_secs(60));
        // An earlier part of the analysis took the time.
        let watch = Watch::with(None, time, Duration::from_secs(61), false, || None, stop);
        let since = Instant::now();
        while !stop.load(Ordering::Relaxed) {
            assert!(since.elapsed() < Duration::from_secs(30));
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(watch);
        assert!(late_message(Duration::from_secs(1800)).contains("more than 30 min"));
    }

    #[test]
    fn the_messages_are_plain() {
        let limit = limit_of(None, Some(16 * G), None).unwrap();
        for earlier in [false, true] {
            let m = message(limit, earlier);
            assert_eq!(m.lines().count(), 2, "{m}");
            for want in [
                "more than 8 GB of memory of the 16 GB",
                "complete and correct, but runs slower",
                "--facts-memory",
                "--facts off",
            ] {
                assert!(m.contains(want), "{want:?} missing in\n{m}");
            }
            for jargon in ["fixpoint", "points-to", "wpfacts", "solve", "unit"] {
                assert!(!m.contains(jargon), "jargon {jargon:?} in\n{m}");
            }
        }
        assert_eq!(gb(G / 4), "0.25");
        assert_eq!(gb(10 * G), "10");
        assert!(still(20, Some(3 * G)).contains("20 s, 3 GB; --facts off"));
    }
}
