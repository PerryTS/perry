//! The program's standard descriptors.
//!
//! A stock program uses the process's stdin/stdout/stderr. An embedded agent
//! uses the handles its host passed for descriptors `0..N` (duplicated at
//! install, so the host keeps its own): `console.*`, `process.stdout/stderr`,
//! the uncaught-exception report and `fs` calls on descriptors 0..N all go
//! there, and `isTTY` is false for them. Descriptors 0-2 the host left out are
//! the null device (stdin reads EOF at once).

use std::fs::File;
use std::io::{self, Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, RwLock};

/// The duplicated host handles, by descriptor.
pub struct AgentStdio {
    fds: Vec<Option<File>>,
}

#[cfg(windows)]
fn duplicate(raw: isize) -> io::Result<File> {
    use std::os::windows::io::{BorrowedHandle, OwnedHandle, RawHandle};
    // SAFETY: the host guarantees `raw` is an open handle for the duration of
    // the install call; the clone is ours.
    let borrowed = unsafe { BorrowedHandle::borrow_raw(raw as RawHandle) };
    let owned: OwnedHandle = borrowed.try_clone_to_owned()?;
    Ok(File::from(owned))
}

#[cfg(unix)]
fn duplicate(raw: isize) -> io::Result<File> {
    use std::os::fd::{BorrowedFd, OwnedFd};
    // SAFETY: the host guarantees `raw` is an open descriptor for the
    // duration of the install call; the clone is ours.
    let borrowed = unsafe { BorrowedFd::borrow_raw(raw as i32) };
    let owned: OwnedFd = borrowed.try_clone_to_owned()?;
    Ok(File::from(owned))
}

#[cfg(not(any(windows, unix)))]
fn duplicate(_raw: isize) -> io::Result<File> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

fn null_device(readable: bool) -> io::Result<File> {
    let path = if cfg!(windows) { "NUL" } else { "/dev/null" };
    std::fs::OpenOptions::new()
        .read(readable)
        .write(!readable)
        .open(path)
}

#[cfg(windows)]
fn host_std(fd: usize) -> Option<isize> {
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE};
    let which = if fd == 1 {
        STD_OUTPUT_HANDLE
    } else {
        STD_ERROR_HANDLE
    };
    let handle = unsafe { GetStdHandle(which) } as isize;
    (handle != 0 && handle != -1).then_some(handle)
}

#[cfg(not(windows))]
fn host_std(fd: usize) -> Option<isize> {
    Some(fd as isize)
}

impl AgentStdio {
    /// `handles`: the host's handles for descriptors 0..N, or `None` for the
    /// default (null stdin, the host's stdout/stderr).
    pub fn from_host(handles: Option<&[isize]>) -> io::Result<Self> {
        let count = handles.map_or(3, |h| h.len().max(3));
        let mut fds = Vec::with_capacity(count);
        for fd in 0..count {
            let raw = match handles {
                Some(h) => h.get(fd).copied().filter(|&r| r != 0 && r != -1),
                None if fd == 0 => None,
                None => host_std(fd),
            };
            let file = match raw {
                Some(raw) => Some(duplicate(raw)?),
                None if fd <= 2 => Some(null_device(fd == 0)?),
                None => None,
            };
            fds.push(file);
        }
        Ok(AgentStdio { fds })
    }
}

static ACTIVE: AtomicBool = AtomicBool::new(false);
static FDS: RwLock<Vec<Option<File>>> = RwLock::new(Vec::new());
/// Writers for fds 1 and 2: one lock per stream so a line is never
/// interleaved with another write to the same stream.
static STDOUT: Mutex<Option<File>> = Mutex::new(None);
static STDERR: Mutex<Option<File>> = Mutex::new(None);
static STDIN: Mutex<Option<File>> = Mutex::new(None);

pub(super) fn install(stdio: AgentStdio) {
    let clone = |fd: usize| {
        stdio
            .fds
            .get(fd)
            .and_then(|f| f.as_ref())
            .and_then(|f| f.try_clone().ok())
    };
    *STDIN.lock().unwrap_or_else(|e| e.into_inner()) = clone(0);
    *STDOUT.lock().unwrap_or_else(|e| e.into_inner()) = clone(1);
    *STDERR.lock().unwrap_or_else(|e| e.into_inner()) = clone(2);
    *FDS.write().unwrap_or_else(|e| e.into_inner()) = stdio.fds;
    ACTIVE.store(true, Ordering::Release);
}

pub(super) fn uninstall() {
    ACTIVE.store(false, Ordering::Release);
    FDS.write().unwrap_or_else(|e| e.into_inner()).clear();
    *STDIN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *STDOUT.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *STDERR.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// Whether descriptors come from an embedding host.
#[inline]
pub fn is_agent() -> bool {
    ACTIVE.load(Ordering::Acquire)
}

/// The descriptors a thread's `fs` descriptor table starts with, each its
/// own duplicate: `None` for a stock program (the caller seeds the process's).
pub(crate) fn registry_seed() -> Option<Vec<(i32, File)>> {
    if !is_agent() {
        return None;
    }
    let fds = FDS.read().unwrap_or_else(|e| e.into_inner());
    Some(
        fds.iter()
            .enumerate()
            .filter_map(|(fd, f)| Some((fd as i32, f.as_ref()?.try_clone().ok()?)))
            .collect(),
    )
}

/// The OS handle behind descriptor `fd` of an embedded agent (borrowed;
/// valid while the agent's configuration is installed).
#[cfg(windows)]
pub(crate) fn raw_handle(fd: i32) -> Option<std::os::windows::io::RawHandle> {
    use std::os::windows::io::AsRawHandle;
    let fds = FDS.read().unwrap_or_else(|e| e.into_inner());
    fds.get(usize::try_from(fd).ok()?)?
        .as_ref()
        .map(|f| f.as_raw_handle())
}

/// A duplicate of descriptor `fd` (child-process `inherit`).
pub(crate) fn clone_fd(fd: i32) -> Option<File> {
    let fds = FDS.read().unwrap_or_else(|e| e.into_inner());
    fds.get(usize::try_from(fd).ok()?)?
        .as_ref()?
        .try_clone()
        .ok()
}

/// A duplicate of the program's stdin (0), stdout (1) or stderr (2): the
/// agent's descriptor in an embedded agent, the process's otherwise. `None`
/// for any other descriptor.
pub(crate) fn clone_std_fd(fd: i32) -> Option<File> {
    if !(0..=2).contains(&fd) {
        return None;
    }
    if is_agent() {
        return clone_fd(fd);
    }
    clone_process_std_fd(fd)
}

#[cfg(unix)]
fn clone_process_std_fd(fd: i32) -> Option<File> {
    use std::os::fd::AsFd;
    let owned = match fd {
        0 => io::stdin().as_fd().try_clone_to_owned(),
        1 => io::stdout().as_fd().try_clone_to_owned(),
        _ => io::stderr().as_fd().try_clone_to_owned(),
    };
    owned.ok().map(File::from)
}

#[cfg(windows)]
fn clone_process_std_fd(fd: i32) -> Option<File> {
    use std::os::windows::io::AsHandle;
    let owned = match fd {
        0 => io::stdin().as_handle().try_clone_to_owned(),
        1 => io::stdout().as_handle().try_clone_to_owned(),
        _ => io::stderr().as_handle().try_clone_to_owned(),
    };
    owned.ok().map(File::from)
}

#[cfg(not(any(unix, windows)))]
fn clone_process_std_fd(_fd: i32) -> Option<File> {
    None
}

/// A standard output stream: the process's or the agent's.
pub enum StdStream {
    Out,
    Err,
}

/// `std::io::stdout()` for program output.
pub fn stdout() -> StdStream {
    StdStream::Out
}

/// `std::io::stderr()` for program output.
pub fn stderr() -> StdStream {
    StdStream::Err
}

/// A locked standard stream.
pub enum StdLock {
    Out(io::StdoutLock<'static>),
    Err(io::StderrLock<'static>),
    Agent(MutexGuard<'static, Option<File>>),
}

impl StdStream {
    pub fn lock(&self) -> StdLock {
        match (self, is_agent()) {
            (StdStream::Out, false) => StdLock::Out(io::stdout().lock()),
            (StdStream::Err, false) => StdLock::Err(io::stderr().lock()),
            (StdStream::Out, true) => {
                StdLock::Agent(STDOUT.lock().unwrap_or_else(|e| e.into_inner()))
            }
            (StdStream::Err, true) => {
                StdLock::Agent(STDERR.lock().unwrap_or_else(|e| e.into_inner()))
            }
        }
    }

    /// `isatty`: never for an agent's descriptors.
    pub fn is_terminal(&self) -> bool {
        use std::io::IsTerminal;
        match (self, is_agent()) {
            (_, true) => false,
            (StdStream::Out, false) => io::stdout().is_terminal(),
            (StdStream::Err, false) => io::stderr().is_terminal(),
        }
    }
}

impl Write for StdLock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        match self {
            StdLock::Out(l) => l.write(buf),
            StdLock::Err(l) => l.write(buf),
            StdLock::Agent(g) => match g.as_mut() {
                Some(f) => f.write(buf),
                None => Ok(buf.len()),
            },
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            StdLock::Out(l) => l.flush(),
            StdLock::Err(l) => l.flush(),
            StdLock::Agent(g) => g.as_mut().map_or(Ok(()), |f| f.flush()),
        }
    }
}

impl Write for StdStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.lock().write(buf)
    }

    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        self.lock().write_all(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.lock().flush()
    }

    fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> io::Result<()> {
        self.lock().write_fmt(args)
    }
}

/// One whole line on the program's stderr (a report: uncaught exception,
/// warning, fatal error). Errors are ignored, as Node's console does.
pub fn write_stderr_line(line: &str) {
    let mut lock = stderr().lock();
    let _ = lock.write_all(line.as_bytes());
    if !line.ends_with('\n') {
        let _ = lock.write_all(b"\n");
    }
    let _ = lock.flush();
}

/// `eprintln!` for program-visible reports: the agent's stderr in an
/// embedded agent, the process's otherwise.
#[macro_export]
macro_rules! agent_eprintln {
    ($($arg:tt)*) => {
        $crate::agent_state::stdio::write_stderr_line(&format!($($arg)*))
    };
}

/// Read from the program's stdin: the agent's descriptor 0 (the null device
/// unless the host passed one), or the process's.
pub fn read_stdin(buf: &mut [u8]) -> io::Result<usize> {
    if !is_agent() {
        return io::stdin().lock().read(buf);
    }
    // Read from a duplicate so a blocked read never holds the lock.
    let file = STDIN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|f| f.try_clone().ok());
    match file {
        Some(mut f) => f.read(buf),
        None => Ok(0),
    }
}

/// Read all of the program's stdin.
pub fn read_stdin_to_end(out: &mut Vec<u8>) -> io::Result<usize> {
    if !is_agent() {
        return io::stdin().lock().read_to_end(out);
    }
    let file = STDIN
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|f| f.try_clone().ok());
    match file {
        Some(mut f) => f.read_to_end(out),
        None => Ok(0),
    }
}

/// The program's stdin as an `io::Read` ([`read_stdin`]).
pub struct StdinReader;

impl Read for StdinReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        read_stdin(buf)
    }
}
