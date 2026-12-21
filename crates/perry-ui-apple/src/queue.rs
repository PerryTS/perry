//! Work that moves between the main thread, which owns the views and the program, and the
//! background queues of the system.

use std::ffi::{c_int, c_long, c_void};

unsafe extern "C" {
    // `dispatch_get_main_queue()` is a macro for the address of this symbol.
    static _dispatch_main_q: c_void;
    fn dispatch_get_global_queue(identifier: c_long, flags: usize) -> *mut c_void;
    fn dispatch_async_f(
        queue: *mut c_void,
        context: *mut c_void,
        work: unsafe extern "C" fn(*mut c_void),
    );
    fn pthread_main_np() -> c_int;
}

/// The main queue, for the system calls that take one.
pub fn main() -> *mut c_void {
    (&raw const _dispatch_main_q).cast_mut()
}

/// Do `work` on the main thread: now when this is that thread, else in a later turn.
pub fn on_main(work: impl FnOnce() + Send + 'static) {
    if unsafe { pthread_main_np() } != 0 {
        work();
    } else {
        later_on_main(work);
    }
}

/// Do `work` on the main thread, in a later turn even when this is that thread.
pub fn later_on_main(work: impl FnOnce() + Send + 'static) {
    submit(main(), work);
}

/// Do `work` on a background queue of the system.
pub fn in_background(work: impl FnOnce() + Send + 'static) {
    const DEFAULT_PRIORITY: c_long = 0;
    submit(
        unsafe { dispatch_get_global_queue(DEFAULT_PRIORITY, 0) },
        work,
    );
}

fn submit<F: FnOnce() + Send + 'static>(queue: *mut c_void, work: F) {
    unsafe extern "C" fn perform<F: FnOnce()>(work: *mut c_void) {
        let work = unsafe { Box::from_raw(work.cast::<F>()) };
        work();
    }
    unsafe {
        dispatch_async_f(queue, Box::into_raw(Box::new(work)).cast(), perform::<F>);
    }
}

/// A value that queued work carries although its type cannot change threads.
pub struct Carried<T>(T);

unsafe impl<T> Send for Carried<T> {}

impl<T> Carried<T> {
    /// # Safety
    /// Only one thread at a time uses the value, and it is opened and dropped on a thread that
    /// its type allows.
    pub unsafe fn new(value: T) -> Self {
        Self(value)
    }

    pub fn open(self) -> T {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn background_work_runs_off_the_thread_that_queued_it() {
        let (tx, rx) = channel();
        in_background(move || tx.send(std::thread::current().id()).unwrap());
        assert_ne!(rx.recv().unwrap(), std::thread::current().id());
    }
}
