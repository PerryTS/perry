//! The one progress line of a compile, for a person at a terminal.
//!
//! While the line is on, everything the process and its children print goes
//! through one pipe (`screen`), whose reader is the only writer of the
//! terminal: it prints whole lines above the progress line and leaves out the
//! notes the line replaces. Without a line nothing is redirected.
#![cfg_attr(not(any(unix, windows)), allow(dead_code))]

use super::terminal_progress::ProgressBar;
use crate::OutputFormat;
use perry_codegen::JobProgress;
use std::path::Path;
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

/// Codegen's own progress lines; a user who sets it wants those lines.
const LINES: &str = "PERRY_CODEGEN_PROGRESS";

struct Line {
    progress: Mutex<Progress>,
    bar: ProgressBar,
}

static LINE: Mutex<Option<Arc<Line>>> = Mutex::new(None);

fn line() -> Option<Arc<Line>> {
    LINE.lock().unwrap().clone()
}

pub fn active() -> bool {
    line().is_some()
}

/// Whether what the compile writes to stderr ends on a terminal: also when the
/// line has put a pipe before it.
pub fn stderr_is_terminal() -> bool {
    active() || std::io::IsTerminal::is_terminal(&std::io::stderr())
}

/// Ends the line when the compile returns.
pub struct Shown {
    #[cfg(any(unix, windows))]
    _screen: screen::Screen,
}

impl Drop for Shown {
    fn drop(&mut self) {
        LINE.lock().unwrap().take();
    }
}

/// Shows the line for the compile that starts now, unless its output is for a
/// program, a file or a reader who asked for more or for less.
pub fn show(format: OutputFormat, quiet: bool, verbose: u8) -> Option<Shown> {
    // Read once: the first compile of a `perry dev` session sets it.
    static ASKED: OnceLock<bool> = OnceLock::new();
    let asked = *ASKED.get_or_init(|| std::env::var_os(LINES).is_some());
    let dumb = std::env::var_os("TERM").is_some_and(|term| term == "dumb");
    if quiet || verbose > 0 || asked || dumb || !matches!(format, OutputFormat::Text) || active() {
        return None;
    }
    #[cfg(any(unix, windows))]
    {
        let (screen, term) = screen::Screen::open()?;
        let line = Arc::new(Line {
            progress: Mutex::default(),
            bar: ProgressBar::compile(term),
        });
        let screen = screen.start(line.clone())?;
        *LINE.lock().unwrap() = Some(line);
        tell(Event::Files(0));
        Some(Shown { _screen: screen })
    }
    #[cfg(not(any(unix, windows)))]
    None
}

/// Prints what the compile wrote and takes the line away: before the process
/// ends in a way that runs no destructor.
pub fn give_back() {
    #[cfg(any(unix, windows))]
    screen::give_back();
}

/// [`std::process::exit`] during a compile.
pub fn exit(code: i32) -> ! {
    give_back();
    std::process::exit(code)
}

/// Turns codegen's progress lines off while the line shows what they say; asks
/// for one line per phase for `-v` in a terminal, and for all lines in a log.
pub fn choose_codegen_lines(format: OutputFormat, verbose: u8) {
    let value = match (active(), format) {
        (true, _) | (_, OutputFormat::Json) => "0",
        (false, OutputFormat::Text) if verbose == 1 && stderr_is_terminal() => "phases",
        (false, OutputFormat::Text) => "1",
    };
    if active() || std::env::var_os(LINES).is_none() {
        // SAFETY: set before the compile starts the threads that read it.
        unsafe { std::env::set_var(LINES, value) };
    }
}

/// The line after the result of a long compile that names the fast mode.
/// `debug`: this compile was one already.
pub fn fast_mode_hint(
    took: Duration,
    input: &Path,
    debug: bool,
    format: OutputFormat,
    quiet: bool,
    verbose: u8,
    terminal: bool,
) -> Option<String> {
    let person = terminal && !quiet && verbose < 2 && matches!(format, OutputFormat::Text);
    (person && !debug && took > Duration::from_secs(30)).then(|| {
        format!(
            "This took {} s. `perry compile {} --debug` builds much faster and gives a slower program.",
            took.as_secs(),
            input.display()
        )
    })
}

pub fn tell(event: Event) {
    let Some(line) = line() else { return };
    let mut progress = line.progress.lock().unwrap();
    progress.apply(event);
    line.bar.set_step(progress.step(), progress.percent());
}

/// Runs the codegen job of module `index` of [`Event::Modules`].
pub fn module_job<R>(index: usize, job: impl FnOnce() -> R) -> R {
    if !active() {
        return job();
    }
    let sink = Rc::new(move |progress| tell(Event::Job(index, progress)));
    let result = perry_codegen::with_job_progress(sink, job);
    tell(Event::JobDone(index));
    result
}

/// What a compile has done.
pub enum Event {
    /// So many source files are read. How many there are is known at the end.
    Files(usize),
    /// Every file is read: the program has so many functions and methods, and
    /// is analysed as a whole or not.
    Program {
        callables: usize,
        analysed: bool,
    },
    /// The solver of the analysis did so many steps; how many it needs is not
    /// known before it ends.
    Analysis {
        steps: u64,
        solved: bool,
    },
    /// The analysis is over; the code of these modules follows. A module's
    /// number is its size, in any unit.
    Modules(Vec<u64>),
    Job(usize, JobProgress),
    JobDone(usize),
    Linking,
}

/// The parts of a compile's time, summing to 100.
struct Shares {
    read: f64,
    analyse: f64,
    lower: f64,
    optimize: f64,
}

impl Shares {
    /// Means of measured compiles of some seconds, with 100 functions, and
    /// the shares of a bundle with 2,800; between them by the logarithm of the
    /// size. The analysis grows faster than the program, the link hardly
    /// grows. The same size can differ much: the analysis was 5% of one
    /// program and 80% of another.
    fn of(callables: usize, analysed: bool) -> Self {
        let size = ((callables.max(1) as f64 / 100.0).ln() / 28f64.ln()).clamp(0.0, 1.0);
        let between = |small: f64, large: f64| small + (large - small) * size;
        let read = between(22.0, 7.0);
        let analyse = if analysed { between(25.0, 47.0) } else { 1.0 };
        let lower = between(13.0, 14.0);
        let optimize = 30.0;
        let link = between(10.0, 2.0);
        let all = (read + analyse + lower + optimize + link) / 100.0;
        Self {
            read: read / all,
            analyse: analyse / all,
            lower: lower / all,
            optimize: optimize / all,
        }
    }
}

#[derive(Default)]
struct Job {
    /// The part of the program's code this module is, from 0 to 1.
    size: f64,
    lowered: f64,
    done: usize,
    units: usize,
    finished: bool,
}

impl Job {
    fn percent(&self, shares: &Shares) -> f64 {
        let optimized = match (self.finished, self.units) {
            (true, _) => 1.0,
            (_, 0) => 0.0,
            (_, units) => self.done as f64 / units as f64,
        };
        self.size * (shares.lower * self.lowered + shares.optimize * optimized)
    }
}

#[derive(Default)]
enum Step {
    #[default]
    Reading,
    Analysing,
    FinishingAnalysis,
    Generating,
    Linking,
}

/// How far a compile is: a function of its events alone.
#[derive(Default)]
struct Progress {
    step: Step,
    files: usize,
    /// Of the analysis.
    steps: u64,
    /// Unknown until every file is read.
    shares: Option<Shares>,
    jobs: Vec<Job>,
    /// Sums over `jobs`.
    generated: f64,
    lowered: usize,
    finished: usize,
    done: usize,
    units: usize,
    shown: u8,
}

impl Progress {
    fn apply(&mut self, event: Event) {
        match event {
            Event::Files(files) => self.files = self.files.max(files),
            Event::Program {
                callables,
                analysed,
            } => {
                self.shares = Some(Shares::of(callables, analysed));
                self.step = Step::Analysing;
            }
            Event::Analysis { steps, solved } => {
                self.steps = self.steps.max(steps);
                if solved {
                    self.step = Step::FinishingAnalysis;
                }
            }
            Event::Modules(sizes) => {
                let all: f64 = sizes.iter().map(|size| *size as f64).sum::<f64>().max(1.0);
                self.jobs = sizes
                    .iter()
                    .map(|size| Job {
                        size: *size as f64 / all,
                        ..Job::default()
                    })
                    .collect();
                (self.generated, self.lowered, self.finished) = (0.0, 0, 0);
                (self.done, self.units) = (0, 0);
                self.step = Step::Generating;
            }
            Event::Job(index, progress) => self.job(index, |job| match progress {
                JobProgress::Lowered(part) => job.lowered = part,
                JobProgress::Units { done, total } => {
                    job.lowered = 1.0;
                    (job.done, job.units) = (done, total);
                }
            }),
            Event::JobDone(index) => self.job(index, |job| {
                job.lowered = 1.0;
                job.done = job.units;
                job.finished = true;
            }),
            Event::Linking => self.step = Step::Linking,
        }
        if let Some(percent) = self.reached() {
            self.shown = self.shown.max(percent.clamp(0.0, 99.0) as u8);
        }
    }

    fn job(&mut self, index: usize, change: impl FnOnce(&mut Job)) {
        let (Some(job), Some(shares)) = (self.jobs.get_mut(index), &self.shares) else {
            return;
        };
        let before = (
            job.percent(shares),
            job.lowered >= 1.0,
            job.done,
            job.units,
            job.finished,
        );
        change(job);
        self.generated += job.percent(shares) - before.0;
        self.lowered += usize::from(job.lowered >= 1.0) - usize::from(before.1);
        self.done = self.done + job.done - before.2;
        self.units = self.units + job.units - before.3;
        self.finished += usize::from(job.finished) - usize::from(before.4);
    }

    fn reached(&self) -> Option<f64> {
        let shares = self.shares.as_ref()?;
        let analysed = shares.read + shares.analyse;
        Some(match self.step {
            Step::Reading => 0.0,
            Step::Analysing | Step::FinishingAnalysis => shares.read,
            Step::Generating => analysed + self.generated,
            Step::Linking => analysed + shares.lower + shares.optimize,
        })
    }

    fn percent(&self) -> Option<u8> {
        self.shares.as_ref().map(|_| self.shown)
    }

    fn step(&self) -> String {
        match self.step {
            Step::Reading if self.files > 1 => format!("reading files {}", self.files),
            Step::Reading => "reading files".into(),
            Step::Analysing if self.steps > 0 => {
                // Three digits at most: the bar fits in 80 columns.
                let decimals = usize::from(self.steps < 99_950_000);
                format!(
                    "analysing, {:.decimals$} million steps",
                    self.steps as f64 / 1e6
                )
            }
            Step::Analysing => "analysing the program".into(),
            Step::FinishingAnalysis => "finishing the analysis".into(),
            Step::Generating if self.lowered == self.jobs.len() && self.units > 1 => {
                format!("optimizing {}/{}", self.done, self.units)
            }
            Step::Generating if self.lowered == self.jobs.len() => "optimizing".into(),
            Step::Generating if self.jobs.len() > 1 => {
                format!(
                    "generating code {}/{} files",
                    self.finished,
                    self.jobs.len()
                )
            }
            Step::Generating => "generating code".into(),
            Step::Linking => "linking".into(),
        }
    }
}

/// Whether `line` goes above the progress line: the notes the line replaces
/// do not.
fn is_kept(line: &[u8]) -> bool {
    let step = [
        &b"Collecting modules..."[..],
        b"Generating code...",
        b"Linking (",
        b"[perry] codegen: ",
        b"perry: dynamic reach: ",
        b"perry: in-process LLVM backend active",
    ];
    let text = String::from_utf8_lossy(line);
    !(step.iter().any(|note| line.starts_with(note))
        || (text.starts_with("Found ") && text.contains(" module(s): ")))
}

/// Written to the pipe after the last output, to end its reader: children may
/// keep the pipe open.
const END: &[u8] = b"\0perry: end of output\0";

/// How long a line without its end waits: then it is a question or the last
/// word of a tool.
const QUIET: Duration = Duration::from_millis(200);

/// What a pipe gives.
enum Got {
    Output,
    /// Nothing came for [`QUIET`].
    Nothing,
    End,
}

/// Prints what `next` appends to its buffer above the line, until [`END`].
/// `next` waits without a limit unless it is told that a line is pending.
fn copy(line: &Line, mut next: impl FnMut(&mut Vec<u8>, bool) -> Got) {
    let mut pending: Vec<u8> = Vec::new();
    // The start of the pending line is already on the screen.
    let mut open = false;
    loop {
        let waiting = !pending.is_empty();
        match next(&mut pending, waiting) {
            Got::Output => {}
            Got::Nothing => {
                line.bar.print(&pending);
                pending.clear();
                open = true;
                continue;
            }
            Got::End => break,
        }
        let end = pending.windows(END.len()).position(|part| part == END);
        if let Some(end) = end {
            pending.truncate(end);
        }
        let mut start = 0;
        while let Some(length) = pending[start..].iter().position(|byte| *byte == b'\n') {
            let text = &pending[start..=start + length];
            if std::mem::take(&mut open) || is_kept(text) {
                line.bar.print(text);
            }
            start += length + 1;
        }
        pending.drain(..start);
        if end.is_some() {
            break;
        }
    }
    line.bar.print(&pending);
}

#[cfg(windows)]
#[path = "compile_line/windows.rs"]
mod screen;

#[cfg(unix)]
mod screen {
    //! The terminal of a compile that shows its line.

    use super::{END, Got, Line, QUIET, copy};
    use crate::terminal_progress::Terminal;
    use std::cell::UnsafeCell;
    use std::fs::File;
    use std::io::{IsTerminal, PipeReader, PipeWriter, Read, Write};
    use std::mem::MaybeUninit;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::sync::Arc;
    use std::sync::Once;
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
    use std::thread::JoinHandle;

    /// Signals that end the process. A fault comes back when the handler
    /// returns, to the handler that knows its address; the others are raised
    /// again.
    const FAULTS: [libc::c_int; 4] = [libc::SIGSEGV, libc::SIGBUS, libc::SIGILL, libc::SIGTRAP];
    const ENDS: [libc::c_int; 5] = [
        libc::SIGABRT,
        libc::SIGINT,
        libc::SIGTERM,
        libc::SIGHUP,
        libc::SIGQUIT,
    ];

    /// What a signal handler needs to give the terminal back.
    static REDIRECTED: AtomicBool = AtomicBool::new(false);
    static READER_DONE: AtomicBool = AtomicBool::new(true);
    static TERMINAL: AtomicI32 = AtomicI32::new(-1);
    static STDOUT: AtomicI32 = AtomicI32::new(-1);
    static PIPE: AtomicI32 = AtomicI32::new(-1);

    struct Actions(UnsafeCell<[MaybeUninit<libc::sigaction>; 9]>);
    // SAFETY: written by `Screen::start` before the handler that reads it is
    // installed; one screen is open at a time.
    unsafe impl Sync for Actions {}
    static BEFORE: Actions = Actions(UnsafeCell::new([const { MaybeUninit::uninit() }; 9]));

    fn signals() -> impl Iterator<Item = (usize, libc::c_int)> {
        FAULTS.into_iter().chain(ENDS).enumerate()
    }

    pub(super) struct Opened {
        terminal: OwnedFd,
        stdout: Option<OwnedFd>,
        reader: PipeReader,
        writer: PipeWriter,
    }

    /// Stdout and stderr of the process, on a pipe until this is dropped.
    pub(super) struct Screen {
        reader: Option<JoinHandle<()>>,
        _fds: (OwnedFd, Option<OwnedFd>, PipeWriter),
    }

    fn duplicate(fd: RawFd) -> Option<OwnedFd> {
        // SAFETY: a new descriptor that nothing else owns.
        unsafe {
            let new = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
            (new >= 0).then(|| OwnedFd::from_raw_fd(new))
        }
    }

    impl Screen {
        /// `None` when stderr is no terminal.
        pub(super) fn open() -> Option<(Opened, Terminal)> {
            if !std::io::stderr().is_terminal() {
                return None;
            }
            let terminal = duplicate(libc::STDERR_FILENO)?;
            let stdout = match std::io::stdout().is_terminal() {
                true => Some(duplicate(libc::STDOUT_FILENO)?),
                false => None,
            };
            let (reader, writer) = std::io::pipe().ok()?;
            let file = || terminal.try_clone().ok().map(File::from);
            let term = console::Term::read_write_pair(file()?, file()?);
            let opened = Opened {
                terminal,
                stdout,
                reader,
                writer,
            };
            Some((opened, term.into()))
        }
    }

    impl Opened {
        pub(super) fn start(self, line: Arc<Line>) -> Option<Screen> {
            let _ = std::io::stdout().flush();
            TERMINAL.store(self.terminal.as_raw_fd(), Ordering::SeqCst);
            let stdout = self.stdout.as_ref().map_or(-1, AsRawFd::as_raw_fd);
            STDOUT.store(stdout, Ordering::SeqCst);
            PIPE.store(self.writer.as_raw_fd(), Ordering::SeqCst);
            READER_DONE.store(false, Ordering::SeqCst);
            let input = self.reader;
            let reader = std::thread::Builder::new()
                .name("perry-screen".into())
                .spawn(move || {
                    read(input, &line);
                    line.bar.finish_and_clear();
                    READER_DONE.store(true, Ordering::SeqCst);
                })
                .ok()?;
            // `process::exit` runs no destructor.
            static AT_EXIT: Once = Once::new();
            // SAFETY: the descriptors are open until the screen is dropped,
            // and the handlers call async-signal-safe functions.
            unsafe {
                AT_EXIT.call_once(|| {
                    libc::atexit(give_back);
                });
                libc::dup2(self.writer.as_raw_fd(), libc::STDERR_FILENO);
                if stdout >= 0 {
                    libc::dup2(self.writer.as_raw_fd(), libc::STDOUT_FILENO);
                }
                REDIRECTED.store(true, Ordering::SeqCst);
                install();
            }
            Some(Screen {
                reader: Some(reader),
                _fds: (self.terminal, self.stdout, self.writer),
            })
        }
    }

    impl Drop for Screen {
        fn drop(&mut self) {
            let Some(reader) = self.reader.take() else {
                return;
            };
            let _ = std::io::stdout().flush();
            end_output();
            let _ = reader.join();
            // SAFETY: puts back what `install` replaced.
            unsafe {
                for (i, signal) in signals() {
                    let before = (*BEFORE.0.get())[i].as_ptr();
                    libc::sigaction(signal, before, std::ptr::null_mut());
                }
            }
        }
    }

    unsafe fn install() {
        // SAFETY: plain sigaction calls over storage of this module.
        unsafe {
            for (i, signal) in signals() {
                let before = (*BEFORE.0.get())[i].as_mut_ptr();
                libc::sigaction(signal, std::ptr::null(), before);
                // `nohup`: the signal does not end this process.
                if (*before).sa_sigaction == libc::SIG_IGN {
                    continue;
                }
                let mut action: libc::sigaction = std::mem::zeroed();
                let handler: extern "C" fn(libc::c_int) = on_signal;
                action.sa_sigaction = handler as libc::sighandler_t;
                action.sa_flags = libc::SA_ONSTACK;
                libc::sigemptyset(&mut action.sa_mask);
                libc::sigaction(signal, &action, std::ptr::null_mut());
            }
        }
    }

    extern "C" fn on_signal(signal: libc::c_int) {
        give_back();
        // SAFETY: async-signal-safe calls; the action was stored before this
        // handler was installed.
        unsafe {
            for (i, known) in signals() {
                if known == signal {
                    let before = (*BEFORE.0.get())[i].as_ptr();
                    libc::sigaction(signal, before, std::ptr::null_mut());
                }
            }
            if !FAULTS.contains(&signal) {
                libc::raise(signal);
            }
        }
    }

    /// Points the process at the terminal again and tells the reader that
    /// nothing follows.
    fn end_output() {
        if !REDIRECTED.swap(false, Ordering::SeqCst) {
            return;
        }
        // SAFETY: async-signal-safe calls on descriptors that are open while
        // `REDIRECTED` is set.
        unsafe {
            libc::dup2(TERMINAL.load(Ordering::SeqCst), libc::STDERR_FILENO);
            let stdout = STDOUT.load(Ordering::SeqCst);
            if stdout >= 0 {
                libc::dup2(stdout, libc::STDOUT_FILENO);
            }
            libc::write(PIPE.load(Ordering::SeqCst), END.as_ptr().cast(), END.len());
        }
    }

    /// For a process that ends here: waits until the terminal has everything
    /// that was printed and no progress line.
    pub(super) extern "C" fn give_back() {
        end_output();
        for _ in 0..100 {
            if READER_DONE.load(Ordering::SeqCst) {
                return;
            }
            let pause = libc::timespec {
                tv_sec: 0,
                tv_nsec: 10_000_000,
            };
            // SAFETY: async-signal-safe.
            unsafe { libc::nanosleep(&pause, std::ptr::null_mut()) };
        }
        // The signal stopped a thread the reader waits for.
        let clear = b"\r\x1b[2K";
        // SAFETY: async-signal-safe.
        unsafe { libc::write(libc::STDERR_FILENO, clear.as_ptr().cast(), clear.len()) };
    }

    pub(super) fn read(mut input: PipeReader, line: &Line) {
        let mut buffer = vec![0; 1 << 16];
        copy(line, |pending, waiting| {
            loop {
                let mut ready = libc::pollfd {
                    fd: input.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let timeout = if waiting {
                    QUIET.as_millis() as i32
                } else {
                    -1
                };
                // SAFETY: one valid pollfd.
                if unsafe { libc::poll(&mut ready, 1, timeout) } == 0 {
                    return Got::Nothing;
                }
                return match input.read(&mut buffer) {
                    Ok(0) => Got::End,
                    Ok(n) => {
                        pending.extend_from_slice(&buffer[..n]);
                        Got::Output
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                    Err(_) => Got::End,
                };
            }
        });
    }
}

#[cfg(all(test, any(unix, windows)))]
mod screen_tests {
    use super::*;
    use crate::terminal_progress::Terminal;
    use std::io::{Read, Write};

    #[test]
    fn output_stays_whole_above_the_line_and_the_line_goes_away() {
        let mut file = tempfile::tempfile().unwrap();
        let line = Line {
            progress: Mutex::new(Progress::default()),
            bar: ProgressBar::compile(Terminal {
                out: Box::new(file.try_clone().unwrap()),
                width: Box::new(|| 80),
            }),
        };
        let (input, mut output) = std::io::pipe().unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                screen::read(input, &line);
                line.bar.finish_and_clear();
            });
            output
                .write_all(b"Collecting modules...\nerror: a\n")
                .unwrap();
            line.progress.lock().unwrap().apply(Event::Files(2));
            line.bar.set_step("reading files 2".into(), None);
            std::thread::sleep(Duration::from_millis(1700));
            output.write_all(b"go on? ").unwrap();
            std::thread::sleep(Duration::from_millis(700));
            output.write_all(b"yes\nlast").unwrap();
            output.write_all(END).unwrap();
        });
        std::io::Seek::rewind(&mut file).unwrap();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        let clear = "\r\x1b[2K";
        // A question keeps the line away until it is answered.
        let (before, after) = text.split_once("go on? yes\n").expect(&text);
        assert!(before.starts_with(&format!(
            "error: a\n{clear}Compiling  reading files 2  0:01"
        )));
        assert!(before.ends_with(clear), "{text:?}");
        assert!(after.ends_with(&format!("{clear}last")), "{text:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn units(done: usize, total: usize) -> JobProgress {
        JobProgress::Units { done, total }
    }

    /// The percentages after each event, which must never fall or reach 100.
    fn percents(progress: &mut Progress, events: Vec<Event>) -> Vec<Option<u8>> {
        let mut last = progress.percent();
        events
            .into_iter()
            .map(|event| {
                progress.apply(event);
                let now = progress.percent();
                assert!(now >= last && now < Some(100), "{last:?} then {now:?}");
                last = now;
                now
            })
            .collect()
    }

    #[test]
    fn a_percentage_waits_for_the_size_of_the_program() {
        let mut progress = Progress::default();
        assert_eq!(
            percents(&mut progress, vec![Event::Files(3), Event::Files(1)]),
            [None, None]
        );
        assert_eq!(progress.step(), "reading files 3");
        let program = Event::Program {
            callables: 2800,
            analysed: true,
        };
        assert!(percents(&mut progress, vec![program])[0].is_some());
    }

    #[test]
    fn the_percentage_rises_with_the_work_and_ends_below_100() {
        for (callables, analysed) in [(1, true), (300, false), (300, true), (100_000, true)] {
            let mut progress = Progress::default();
            let mut events = vec![
                Event::Program {
                    callables,
                    analysed,
                },
                Event::Modules(vec![900, 100, 0]),
                Event::Job(1, JobProgress::Lowered(0.5)),
                // Taken from the cache.
                Event::JobDone(2),
                Event::Job(0, JobProgress::Lowered(0.7)),
                Event::Job(0, units(0, 4)),
                // The real count of units differs from the plan.
                Event::Job(0, units(1, 9)),
                // A failed job ends without its units.
                Event::JobDone(1),
            ];
            events.extend((2..=9).map(|done| Event::Job(0, units(done, 9))));
            events.extend([Event::JobDone(0), Event::Linking]);
            let seen = percents(&mut progress, events);
            let distinct: std::collections::HashSet<_> = seen.iter().collect();
            assert!(distinct.len() > 8, "{seen:?}");
            // Linking follows the last module without a jump.
            let [.., before, after] = seen[..] else {
                panic!()
            };
            assert!(after.unwrap() - before.unwrap() <= 1, "{seen:?}");
        }
    }

    #[test]
    fn the_analysis_shows_its_steps_and_no_percentage_of_them() {
        let mut p = Progress::default();
        p.apply(Event::Program {
            callables: 2800,
            analysed: true,
        });
        let percent = p.percent();
        assert_eq!(p.step(), "analysing the program");
        let analysis = |steps, solved| Event::Analysis { steps, solved };
        p.apply(analysis(52_340_000, false));
        assert_eq!(p.step(), "analysing, 52.3 million steps");
        p.apply(analysis(152_340_000, false));
        assert_eq!(p.step(), "analysing, 152 million steps");
        // A second pass starts to count again.
        p.apply(analysis(0, false));
        assert_eq!(p.step(), "analysing, 152 million steps");
        p.apply(analysis(278_400_000, true));
        assert_eq!(p.step(), "finishing the analysis");
        assert_eq!(p.percent(), percent);
        p.apply(Event::Modules(vec![1]));
        assert_eq!(p.step(), "generating code");
    }

    #[test]
    fn a_step_is_named_with_its_count() {
        let mut progress = Progress::default();
        let mut step = |event| {
            progress.apply(event);
            progress.step()
        };
        step(Event::Program {
            callables: 10,
            analysed: true,
        });
        assert_eq!(
            step(Event::Modules(vec![5, 5])),
            "generating code 0/2 files"
        );
        assert_eq!(step(Event::JobDone(0)), "generating code 1/2 files");
        assert_eq!(step(Event::Job(1, units(0, 15))), "optimizing 0/15");
        assert_eq!(step(Event::Job(1, units(9, 15))), "optimizing 9/15");
        assert_eq!(step(Event::Modules(vec![5])), "generating code");
        assert_eq!(step(Event::Job(0, units(0, 1))), "optimizing");
        assert_eq!(step(Event::Linking), "linking");
    }

    #[test]
    fn the_line_replaces_step_notes_and_nothing_else() {
        let kept = |text: &str| -> String {
            text.split_inclusive('\n')
                .filter(|line| is_kept(line.as_bytes()))
                .collect()
        };
        let error = "error: a\n  {\n  }\n  {\n  }\n";
        assert_eq!(kept(&error.repeat(2)), error.repeat(2));
        assert_eq!(
            kept("Collecting modules...\nFound 1 module(s): 1 native\n"),
            ""
        );
        assert_eq!(kept("Wrote executable: a\n"), "Wrote executable: a\n");
    }

    #[test]
    fn a_long_compile_at_a_terminal_names_the_fast_mode() {
        let hint = |secs, debug, format, quiet, verbose, terminal| {
            let took = Duration::from_secs(secs);
            let input = Path::new("app.ts");
            fast_mode_hint(took, input, debug, format, quiet, verbose, terminal)
        };
        let text = OutputFormat::Text;
        assert_eq!(
            hint(82, false, text, false, 0, true).unwrap(),
            "This took 82 s. `perry compile app.ts --debug` builds much faster and gives a slower program."
        );
        assert!(hint(31, false, text, false, 1, true).is_some());
        assert!(hint(30, false, text, false, 0, true).is_none());
        assert!(hint(82, true, text, false, 0, true).is_none());
        assert!(hint(82, false, OutputFormat::Json, false, 0, true).is_none());
        assert!(hint(82, false, text, true, 0, true).is_none());
        assert!(hint(82, false, text, false, 2, true).is_none());
        assert!(hint(82, false, text, false, 0, false).is_none());
    }

    #[test]
    fn a_quiet_a_verbose_and_a_json_compile_show_nothing() {
        assert!(show(OutputFormat::Text, true, 0).is_none());
        assert!(show(OutputFormat::Text, false, 1).is_none());
        assert!(show(OutputFormat::Json, false, 0).is_none());
    }
}
