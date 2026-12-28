//! Per-module codegen progress reporting and the shared heartbeat thread.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex, Once, PoisonError};
use std::time::{Duration, Instant};

/// How far the module job on this thread is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum JobProgress {
    /// The share of the module's lowering that is done, from 0 to 1.
    Lowered(f64),
    /// LLVM units with an object, of those the module is split into.
    Units { done: usize, total: usize },
}

type JobSink = Rc<dyn Fn(JobProgress)>;

thread_local! {
    static JOB: RefCell<Option<JobSink>> = const { RefCell::new(None) };
}

/// Runs `job`, one module's codegen, telling `sink` how far it is.
pub fn with_job_progress<R>(sink: JobSink, job: impl FnOnce() -> R) -> R {
    struct Restore(Option<JobSink>);
    impl Drop for Restore {
        fn drop(&mut self) {
            JOB.set(self.0.take());
        }
    }
    let _restore = Restore(JOB.replace(Some(sink)));
    job()
}

pub(crate) fn report_job(progress: JobProgress) {
    let sink = JOB.with_borrow(Clone::clone);
    if let Some(sink) = sink {
        sink(progress);
    }
}

/// Whether each phase says one line, when it ends: the view of `perry -v` in a
/// terminal.
pub fn phase_lines() -> bool {
    std::env::var("PERRY_CODEGEN_PROGRESS").is_ok_and(|mode| mode == "phases")
}

pub(crate) struct CompileProgress {
    enabled: bool,
    phase_lines: bool,
    started: Instant,
    last_checkpoint: Cell<Instant>,
    /// What the heartbeat says of this module, when progress is on.
    running: Option<Arc<Running>>,
    module: String,
    stage: &'static str,
}

/// A module in a codegen stage right now.
struct Running {
    module: String,
    stage: &'static str,
    started: Instant,
    at: Mutex<Phase>,
}

#[derive(Clone)]
struct Phase {
    number: u8,
    since: Instant,
    /// How far a phase of many items is.
    done: String,
}

impl Phase {
    fn new(number: u8) -> Self {
        Self {
            number,
            since: Instant::now(),
            done: String::new(),
        }
    }

    fn name(&self) -> &'static str {
        match self.number {
            0 => "lowering HIR",
            1 => "finalizing generated IR",
            2 => "partitioning/freezing/LLVM codegen",
            3 => "releasing generated IR",
            _ => "LLVM optimization and object emission",
        }
    }
}

impl Running {
    fn at(&self) -> std::sync::MutexGuard<'_, Phase> {
        self.at.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Every module in a codegen stage right now, for the one heartbeat thread.
/// A stage that runs long names itself even when its module is too small for
/// detailed progress: a births pre-pass once ran for an hour with no output.
static IN_FLIGHT: Mutex<Vec<Arc<Running>>> = Mutex::new(Vec::new());
static HEARTBEAT: Once = Once::new();

thread_local! {
    /// The module this thread generates code for.
    static HERE: RefCell<Option<Arc<Running>>> = const { RefCell::new(None) };
}

/// How far the running phase of this thread's module is, for the heartbeat.
pub(crate) fn note(done: impl FnOnce() -> String) {
    HERE.with_borrow(|here| {
        if let Some(here) = here {
            here.at().done = done();
        }
    });
}

const HEARTBEAT_EVERY: Duration = Duration::from_secs(30);
const PHASE_HEARTBEAT_EVERY: Duration = Duration::from_secs(10);

fn start_heartbeat(phase_lines: bool) {
    HEARTBEAT.call_once(|| {
        let every = match phase_lines {
            true => PHASE_HEARTBEAT_EVERY,
            false => HEARTBEAT_EVERY,
        };
        let spawned = std::thread::Builder::new()
            .name("perry-progress".into())
            .spawn(move || {
                loop {
                    std::thread::sleep(every);
                    let in_flight = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
                    for running in in_flight.iter() {
                        if let Some(line) = heartbeat(running, phase_lines) {
                            eprintln!("{line}");
                        }
                    }
                }
            });
        // Progress is diagnostic: a compile without a heartbeat still compiles.
        drop(spawned);
    });
}

fn heartbeat(running: &Running, phase_lines: bool) -> Option<String> {
    let Running { module, stage, .. } = running;
    let at = running.at().clone();
    let name = at.name();
    if phase_lines {
        let elapsed = at.since.elapsed();
        let done = match at.done.as_str() {
            "" => name,
            done => done,
        };
        return (elapsed >= PHASE_HEARTBEAT_EVERY).then(|| {
            format!(
                "[perry] codegen: {module}: {stage}: {done}, {:.0} s so far",
                elapsed.as_secs_f64()
            )
        });
    }
    let elapsed = running.started.elapsed();
    (elapsed >= HEARTBEAT_EVERY).then(|| {
        format!(
            "[perry] codegen: {module}: {stage}: {name}, elapsed {:.1} min",
            elapsed.as_secs_f64() / 60.0
        )
    })
}

impl CompileProgress {
    /// Whether this module reports every step (diagnostic summaries follow it).
    pub(super) fn detailed(&self) -> bool {
        self.enabled && !self.phase_lines
    }

    pub(super) fn new(module: &str, callables: usize, births: bool) -> Self {
        let progress_mode = std::env::var("PERRY_CODEGEN_PROGRESS").unwrap_or_default();
        let phase_lines = progress_mode == "phases";
        let on = matches!(progress_mode.as_str(), "1" | "all" | "phases");
        // Avoid three status lines for every tiny module in dependency-heavy
        // projects. Long modules get automatic reporting; `=all` is the
        // diagnostic override when per-module detail is wanted regardless.
        // The heartbeat covers every module whenever progress is on. The
        // births pre-pass runs the first phases of the lowering: where each
        // says one line, the whole pre-pass says one.
        let enabled =
            progress_mode == "all" || (on && callables >= 1_000 && !(phase_lines && births));
        let stage = if births {
            "births pre-pass"
        } else {
            "lowering"
        };
        let started = Instant::now();
        if enabled {
            eprintln!("[perry] codegen: {stage} {module} ({callables} callables)");
        }
        let running = on.then(|| {
            start_heartbeat(phase_lines);
            let running = Arc::new(Running {
                module: module.to_string(),
                stage,
                started,
                at: Mutex::new(Phase::new(0)),
            });
            HERE.set(Some(running.clone()));
            let mut in_flight = IN_FLIGHT.lock().unwrap_or_else(PoisonError::into_inner);
            in_flight.push(running.clone());
            running
        });
        Self {
            enabled,
            phase_lines,
            started,
            last_checkpoint: Cell::new(started),
            running,
            module: module.to_string(),
            stage,
        }
    }

    pub(super) fn phase(&self, phase: u8, label: &str) {
        let before = self
            .running
            .as_ref()
            .map(|running| std::mem::replace(&mut *running.at(), Phase::new(phase)));
        if self.phase_lines {
            // The checkpoints name the parts of phase 0.
            if let Some(before) = before.filter(|before| ![0, phase].contains(&before.number)) {
                self.ended(before.name());
            }
        } else if self.enabled {
            eprintln!(
                "[perry] codegen: {}: {} ({:.1}s elapsed)",
                self.module,
                label,
                self.started.elapsed().as_secs_f64()
            );
        }
    }

    /// Report a completed lowering subphase. Large generated bundles can spend
    /// minutes before LLVM sees any IR, so a coarse heartbeat is not enough to
    /// distinguish useful progress from a stuck compiler. Keeping the lap time
    /// here also makes the output directly usable as a lightweight profile.
    pub(crate) fn checkpoint(&self, label: &str) {
        if let Some(running) = &self.running {
            let mut at = running.at();
            *at = Phase::new(at.number);
        }
        self.ended(label);
    }

    fn ended(&self, label: &str) {
        let now = Instant::now();
        let previous = self.last_checkpoint.replace(now);
        if self.enabled {
            eprintln!(
                "[perry] codegen: {}: {} in {:.1}s ({:.1}s total)",
                self.module,
                label,
                now.duration_since(previous).as_secs_f64(),
                now.duration_since(self.started).as_secs_f64()
            );
        }
    }

    /// `share`: the part of the module's lowering, from 0 to 1, that these
    /// items are.
    pub(crate) fn items(
        &self,
        label: &str,
        share: std::ops::Range<f64>,
        done: usize,
        total: usize,
        started: Instant,
    ) {
        if total == 0 {
            return;
        }
        let part = done as f64 / total as f64;
        report_job(JobProgress::Lowered(
            share.start + (share.end - share.start) * part,
        ));
        note(|| format!("{label} {done}/{total}"));
        if !self.detailed() {
            return;
        }
        let elapsed = started.elapsed().as_secs_f64();
        let eta = if done == 0 {
            0.0
        } else {
            elapsed * (total.saturating_sub(done)) as f64 / done as f64
        };
        eprintln!(
            "[perry] codegen: {}: {} {}/{} ({:.0}%; {:.1}s elapsed; ETA ~{:.1}s)",
            self.module,
            label,
            done,
            total,
            done as f64 * 100.0 / total as f64,
            elapsed,
            eta
        );
    }
}

impl Drop for CompileProgress {
    fn drop(&mut self) {
        if let Some(running) = self.running.take() {
            HERE.set(None);
            IN_FLIGHT
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .retain(|other| !Arc::ptr_eq(other, &running));
        }
        if self.enabled {
            eprintln!(
                "[perry] codegen: {}: {} finished in {:.1}s",
                self.module,
                self.stage,
                self.started.elapsed().as_secs_f64()
            );
        }
    }
}
