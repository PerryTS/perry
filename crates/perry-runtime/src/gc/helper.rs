//! The one thread of the process that works for the collector beside the
//! program.
//!
//! Started by the first work that is worth a thread ([`start`]); it sleeps while
//! there is none ([`wake`]) and ends with the process, which never waits for it.
//! A kind of work is a function that does one bounded piece and says whether it
//! found any ([`run`]).
//!
//! No thread on wasm, and none where the system refuses one: callers then do
//! their pieces themselves. A child of `fork` has none until it starts its own.

use std::sync::atomic::{AtomicPtr, AtomicU8, Ordering::*};
use std::thread::Thread;

const NONE: u8 = 0;
const STARTING: u8 = 1;
const RUNNING: u8 = 2;
static STATE: AtomicU8 = AtomicU8::new(NONE);
/// Set before `RUNNING`, never freed.
static THREAD: AtomicPtr<Thread> = AtomicPtr::new(std::ptr::null_mut());

fn run() {
    loop {
        if !super::give_back::work() {
            std::thread::park();
        }
    }
}

pub(super) fn running() -> bool {
    STATE.load(Acquire) == RUNNING
}

/// There is new work. Never blocks and allocates nothing.
pub(super) fn wake() {
    if running() {
        unsafe { (*THREAD.load(Acquire)).unpark() };
    }
}

/// Start the thread if there is none. False: there is none, do the work here.
pub(super) fn start() -> bool {
    if cfg!(target_family = "wasm") {
        return false;
    }
    if STATE
        .compare_exchange(NONE, STARTING, AcqRel, Acquire)
        .is_err()
    {
        return running();
    }
    let thread = without_signals(|| {
        #[cfg(test)]
        if tests::REFUSE.load(Relaxed) {
            return None;
        }
        let builder = std::thread::Builder::new().name("perry-gc".into());
        builder.spawn(run).ok()
    });
    let Some(thread) = thread else {
        STATE.store(NONE, Release);
        return false;
    };
    #[cfg(unix)]
    {
        static FORKS: std::sync::Once = std::sync::Once::new();
        FORKS.call_once(|| unsafe {
            libc::pthread_atfork(Some(before_fork), Some(after_fork), Some(after_fork_child));
        });
    }
    let thread = Box::new(thread.thread().clone());
    THREAD.store(Box::into_raw(thread), Release);
    STATE.store(RUNNING, Release);
    // What was handed over while it started.
    wake();
    true
}

/// A thread inherits the signal mask: the program's handlers stay on the
/// program's threads.
#[cfg(unix)]
fn without_signals<T>(f: impl FnOnce() -> T) -> T {
    unsafe {
        let mut all: libc::sigset_t = std::mem::zeroed();
        let mut old: libc::sigset_t = std::mem::zeroed();
        libc::sigfillset(&mut all);
        let blocked = libc::pthread_sigmask(libc::SIG_SETMASK, &all, &mut old) == 0;
        let out = f();
        if blocked {
            libc::pthread_sigmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
        }
        out
    }
}
#[cfg(not(unix))]
fn without_signals<T>(f: impl FnOnce() -> T) -> T {
    f()
}

#[cfg(unix)]
extern "C" fn before_fork() {
    super::give_back::before_fork();
}
#[cfg(unix)]
extern "C" fn after_fork() {
    super::give_back::after_fork(false);
}
#[cfg(unix)]
extern "C" fn after_fork_child() {
    STATE.store(NONE, Release);
    super::give_back::after_fork(true);
}

#[cfg(test)]
pub(super) mod tests {
    pub(in crate::gc) static REFUSE: std::sync::atomic::AtomicBool =
        std::sync::atomic::AtomicBool::new(false);
}
