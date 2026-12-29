//! The console of a compile that shows its line.
//!
//! The descriptors 1 and 2 of the C library stand for the output: `dup2` on
//! one of them also sets the standard handle that Rust and child processes
//! use, so LLVM, Rust and the linker all write to the pipe.

use super::{Got, Line, QUIET, copy};
use crate::terminal_progress::Terminal;
use std::io::{IsTerminal, PipeReader, Read, Write};
use std::os::windows::io::IntoRawHandle;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Once, mpsc};
use std::thread::JoinHandle;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Storage::FileSystem::WriteFile;
use windows_sys::Win32::System::Console as console_api;
use windows_sys::Win32::System::Diagnostics::Debug;

const OUT: libc::c_int = 1;
const ERR: libc::c_int = 2;

/// What a handler needs to give the console back.
static REDIRECTED: AtomicBool = AtomicBool::new(false);
static READER_DONE: AtomicBool = AtomicBool::new(true);
static TERMINAL: AtomicI32 = AtomicI32::new(-1);
static STDOUT: AtomicI32 = AtomicI32::new(-1);
static PIPE: AtomicI32 = AtomicI32::new(-1);

/// A descriptor of the C library.
struct Fd(libc::c_int);

impl Fd {
    fn copy_of(fd: libc::c_int) -> Option<Self> {
        // SAFETY: a new descriptor that nothing else owns.
        let new = unsafe { libc::dup(fd) };
        (new >= 0).then_some(Self(new))
    }
}

impl Drop for Fd {
    fn drop(&mut self) {
        // SAFETY: owned by this value.
        unsafe { libc::close(self.0) };
    }
}

pub(super) struct Opened {
    terminal: Fd,
    stdout: Option<Fd>,
    reader: PipeReader,
    writer: Fd,
}

/// Stdout and stderr of the process, on a pipe until this is dropped.
pub(super) struct Screen {
    reader: Option<JoinHandle<()>>,
    _fds: (Fd, Option<Fd>, Fd),
}

/// The screen itself, whatever the standard handles are now.
struct Out {
    handle: isize,
    /// Not a terminal emulator on a pipe, such as mintty.
    console: bool,
}

impl Write for Out {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        let handle = self.handle as HANDLE;
        let mut written = 0;
        // Bytes go through the code page of the console, UTF-16 does not.
        let text = std::str::from_utf8(bytes).ok().filter(|_| self.console);
        if let Some(text) = text {
            let units: Vec<u16> = text.encode_utf16().collect();
            for part in units.chunks(8 << 10) {
                // SAFETY: the handle is open while the screen is.
                unsafe {
                    console_api::WriteConsoleW(
                        handle,
                        part.as_ptr(),
                        part.len() as u32,
                        &mut written,
                        std::ptr::null(),
                    )
                };
            }
            return Ok(bytes.len());
        }
        let length = bytes.len().min(1 << 20) as u32;
        let none = std::ptr::null_mut();
        // SAFETY: as above.
        match unsafe { WriteFile(handle, bytes.as_ptr(), length, &mut written, none) } {
            0 => Err(std::io::Error::last_os_error()),
            _ => Ok(written as usize),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn width(handle: isize) -> usize {
    // SAFETY: zero is a valid value, and the call fills it.
    unsafe {
        let mut info: console_api::CONSOLE_SCREEN_BUFFER_INFO = std::mem::zeroed();
        match console_api::GetConsoleScreenBufferInfo(handle as HANDLE, &mut info) {
            0 => 80,
            _ => (info.srWindow.Right - info.srWindow.Left + 1).max(1) as usize,
        }
    }
}

impl Screen {
    /// `None` when stderr is no terminal, or one that cannot clear a line.
    pub(super) fn open() -> Option<(Opened, Terminal)> {
        if !std::io::stderr().is_terminal() {
            return None;
        }
        let terminal = Fd::copy_of(ERR)?;
        let stdout = match std::io::stdout().is_terminal() {
            true => Some(Fd::copy_of(OUT)?),
            false => None,
        };
        // SAFETY: an open descriptor.
        let handle = unsafe { libc::get_osfhandle(terminal.0) };
        let mut mode = 0;
        // SAFETY: an open handle; the call fails when it is no console.
        let console = unsafe { console_api::GetConsoleMode(handle as HANDLE, &mut mode) } != 0;
        let sequences = mode | console_api::ENABLE_VIRTUAL_TERMINAL_PROCESSING;
        // SAFETY: as above.
        if console && unsafe { console_api::SetConsoleMode(handle as HANDLE, sequences) } == 0 {
            return None;
        }
        let (reader, writer) = std::io::pipe().ok()?;
        // SAFETY: the descriptor owns the handle from here.
        let writer =
            unsafe { libc::open_osfhandle(writer.into_raw_handle() as isize, libc::O_BINARY) };
        let opened = Opened {
            terminal,
            stdout,
            reader,
            writer: (writer >= 0).then_some(Fd(writer))?,
        };
        let terminal = Terminal {
            out: Box::new(Out { handle, console }),
            width: Box::new(move || width(handle)),
        };
        Some((opened, terminal))
    }
}

impl Opened {
    pub(super) fn start(self, line: Arc<Line>) -> Option<Screen> {
        let _ = std::io::stdout().flush();
        TERMINAL.store(self.terminal.0, Ordering::SeqCst);
        let stdout = self.stdout.as_ref().map_or(-1, |fd| fd.0);
        STDOUT.store(stdout, Ordering::SeqCst);
        PIPE.store(self.writer.0, Ordering::SeqCst);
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
        static ONCE: Once = Once::new();
        // SAFETY: the descriptors are open until the screen is dropped, and
        // the handlers use nothing else.
        unsafe {
            ONCE.call_once(|| {
                // An `exit` in C code; Rust code calls `compile_line::exit`.
                libc::atexit(give_back);
                let before = Debug::SetUnhandledExceptionFilter(Some(on_fault));
                *BEFORE.lock().unwrap() = before;
            });
            console_api::SetConsoleCtrlHandler(Some(on_ctrl), 1);
            libc::dup2(self.writer.0, ERR);
            if stdout >= 0 {
                libc::dup2(self.writer.0, OUT);
            }
        }
        REDIRECTED.store(true, Ordering::SeqCst);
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
        // SAFETY: removes what `start` added.
        unsafe { console_api::SetConsoleCtrlHandler(Some(on_ctrl), 0) };
    }
}

/// Ctrl-C and a closed window: the next handler ends the process.
unsafe extern "system" fn on_ctrl(_event: u32) -> i32 {
    give_back();
    0
}

static BEFORE: std::sync::Mutex<Debug::LPTOP_LEVEL_EXCEPTION_FILTER> = std::sync::Mutex::new(None);

unsafe extern "system" fn on_fault(fault: *const Debug::EXCEPTION_POINTERS) -> i32 {
    give_back();
    let before = BEFORE.try_lock().ok().and_then(|before| *before);
    // SAFETY: the filter this one replaced, with what it expects.
    before.map_or(0, |before| unsafe { before(fault) })
}

/// Points the process at the console again and tells the reader that nothing
/// follows.
fn end_output() {
    if !REDIRECTED.swap(false, Ordering::SeqCst) {
        return;
    }
    // SAFETY: the descriptors are open while `REDIRECTED` is set.
    unsafe {
        libc::dup2(TERMINAL.load(Ordering::SeqCst), ERR);
        let stdout = STDOUT.load(Ordering::SeqCst);
        if stdout >= 0 {
            libc::dup2(stdout, OUT);
        }
        let end = super::END;
        libc::write(
            PIPE.load(Ordering::SeqCst),
            end.as_ptr().cast(),
            end.len() as u32,
        );
    }
}

/// For a process that ends here: waits until the console has everything that
/// was printed and no progress line.
pub(super) extern "C" fn give_back() {
    end_output();
    for _ in 0..100 {
        if READER_DONE.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

/// A pipe has no wait with a limit, so one more thread reads it.
pub(super) fn read(mut input: PipeReader, line: &Line) {
    let (sender, output) = mpsc::channel::<Vec<u8>>();
    // Ends with the pipe, which a child may keep open.
    std::thread::spawn(move || {
        let mut buffer = vec![0; 1 << 16];
        while let Ok(n @ 1..) = input.read(&mut buffer) {
            if sender.send(buffer[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    copy(line, |pending, waiting| {
        let got = match waiting {
            true => output.recv_timeout(QUIET),
            false => output
                .recv()
                .map_err(|_| mpsc::RecvTimeoutError::Disconnected),
        };
        match got {
            Ok(bytes) => {
                pending.extend(bytes);
                Got::Output
            }
            Err(mpsc::RecvTimeoutError::Timeout) => Got::Nothing,
            Err(mpsc::RecvTimeoutError::Disconnected) => Got::End,
        }
    });
}
