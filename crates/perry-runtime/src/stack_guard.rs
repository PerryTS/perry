//! #10812: a runaway recursion throws a catchable
//! `RangeError: Maximum call stack size exceeded` instead of running into the
//! guard page and dying with SIGSEGV (exit 139, no diagnostic).
//!
//! Every compiled JS function, method and closure body begins with a stack
//! check (`perry-codegen/src/expr/stack_guard.rs`): it reads this agent's
//! limit from [`AGENT_PTR_STACK_LIMIT`] in the per-agent pointer block and, if
//! the frame address is below it, calls [`js_stack_overflow`]. Recursion through
//! native bodies alone has no such prologue: each way into a native
//! body, and a native body that calls itself, use [`check_native_stack`].
//!
//! The limit sits [`reserve`] bytes above the lowest usable stack address, so
//! the runtime frames between two checks and the throw itself (building the
//! error, capturing its stack, the unwinder) still have room. A null slot
//! means "no limit known" and never fires: the slot is published once per
//! thread from `tls_hot::fill`, which every agent runs before its first
//! allocation (on the main thread, during `js_gc_init`).

use crate::agent_ptrs::{AGENT_PTR_STACK_LIMIT, publish};
use std::cell::Cell;
#[cfg(target_vendor = "apple")]
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// Headroom kept below the limit: at most 1 MiB, at most a quarter of the
/// stack. A main-thread stack is 8 MiB (Linux default rlimit) and a runtime
/// thread's floor is 32 MiB (`gc::raise_default_thread_stack_floor`).
fn reserve(size: usize) -> usize {
    (1 << 20).min(size / 4)
}

/// What a thread published about its native stack.
#[derive(Clone, Copy)]
struct Published {
    /// The armed limit, and the lower one in force while
    /// [`js_stack_overflow`] builds its error; 0 while unknown.
    limit: usize,
    relaxed: usize,
    /// `[low, top)` of the stack, both 0 while unknown. See
    /// [`on_live_native_stack`].
    #[cfg(any(test, debug_assertions))]
    low: usize,
    top: usize,
}

// One raw slot, not `perry_thread_local!`: `publish_stack_limit` runs inside
// the hot-TLS fill, which that macro's accessor would re-enter.
thread_local! {
    static LIMITS: Cell<Published> = const {
        Cell::new(Published {
            limit: 0,
            relaxed: 0,
            #[cfg(any(test, debug_assertions))]
            low: 0,
            top: 0,
        })
    };
}

/// `(lowest usable address, size)` of the calling thread's stack.
#[cfg(any(target_os = "linux", target_os = "android"))]
fn stack_bounds() -> Option<(usize, usize)> {
    crate::native_stack::stack_bounds()
}

/// `(lowest usable address, size)` of the calling thread's stack.
#[cfg(target_vendor = "apple")]
fn stack_bounds() -> Option<(usize, usize)> {
    // #11625: call `libc`'s own declarations of these two Darwin extensions
    // instead of redeclaring them locally — a second, independently hand-
    // rolled `extern "C"` block for `pthread_get_stackaddr_np` in
    // `error_stack_frames.rs` typed the parameter as `*mut c_void` rather
    // than `libc::pthread_t` (`uintptr_t`/`usize` on Apple targets), and
    // `-D warnings` promotes the resulting `clashing_extern_declarations`
    // into a hard build failure.
    // SAFETY: plain queries about the calling thread.
    let (top, size) = unsafe {
        let me = libc::pthread_self();
        (
            libc::pthread_get_stackaddr_np(me) as usize,
            libc::pthread_get_stacksize_np(me),
        )
    };
    (top != 0 && size != 0 && top > size).then(|| (top - size, size))
}

/// `(lowest usable address, size)` of the calling thread's stack: the whole
/// reservation, which the system commits page by page as frames reach it.
#[cfg(windows)]
fn stack_bounds() -> Option<(usize, usize)> {
    let (mut low, mut high) = (0usize, 0usize);
    // SAFETY: a query about the calling thread that fills both words.
    unsafe {
        windows_sys::Win32::System::Threading::GetCurrentThreadStackLimits(&mut low, &mut high);
    }
    (low != 0 && high > low).then(|| (low, high - low))
}

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple",
    windows
)))]
fn stack_bounds() -> Option<(usize, usize)> {
    None
}

/// Is `addr` inside a live frame of the calling thread's native stack: at or
/// above the caller's own frame and below the stack's top?
///
/// The collector asks this of a precise root outside every arena region
/// (`gc::root_words::admit_precise_root_addr`): a frame-born closure (FRAMECL)
/// has the heap birth's image with the arena flag clear, which its header
/// alone cannot tell from a malloc cell. Its frame is a caller of the
/// collection, so it lies in this range; a heap cell never does. A thread
/// whose top is unknown answers false.
#[inline]
pub(crate) fn on_live_native_stack(addr: usize) -> bool {
    let here = std::ptr::addr_of!(addr) as usize;
    addr >= here && addr < LIMITS.with(Cell::get).top
}

/// Does the caller run on the stack this thread published? [`on_live_native_stack`]
/// bounds frames by the caller's own frame, so an asker on another stack (a
/// helper thread admitting this thread's roots) would test the wrong range.
#[cfg(any(test, debug_assertions))]
#[inline(never)]
pub(crate) fn runs_on_published_stack() -> bool {
    let Published { low, top, .. } = LIMITS.with(Cell::get);
    let here = std::ptr::addr_of!(low) as usize;
    top == 0 || (low <= here && here < top)
}

/// `(low, exclusive top)` of the stack `bounds` describes.
fn stack_range_of(bounds: Option<(usize, usize)>) -> (usize, usize) {
    bounds.map_or((0, 0), |(low, size)| (low, low.saturating_add(size)))
}

/// Publish this thread's stack limit and stack top. Idempotent; a thread
/// whose bounds are unknown keeps the null slot and is never checked.
pub(crate) fn publish_stack_limit() {
    if LIMITS.with(Cell::get).limit != 0 {
        return;
    }
    let bounds = stack_bounds();
    let range = stack_range_of(bounds);
    let top = range.1;
    let (limit, relaxed) = bounds.map_or((0, 0), |(low, size)| {
        (low + reserve(size), low + reserve(size) / 2)
    });
    LIMITS.with(|l| {
        l.set(Published {
            limit,
            relaxed,
            #[cfg(any(test, debug_assertions))]
            low: range.0,
            top,
        })
    });
    if limit == 0 {
        return;
    }
    publish(AGENT_PTR_STACK_LIMIT, limit as *const u8);
    // SAFETY: a query about the calling thread.
    #[cfg(target_vendor = "apple")]
    if unsafe { libc::pthread_main_np() } == 1 {
        MAIN.0.store(limit, Relaxed);
        MAIN.1.store(top - limit, Relaxed);
    }
}

/// The main thread's `[limit, limit + span)`: a frame in it is on that stack
/// and above its limit. No other thread ever gets this stack, so
/// [`check_native_stack`] answers from it without a thread-local, which costs
/// three times as much on Darwin. A zero span admits nothing.
#[cfg(target_vendor = "apple")]
static MAIN: (AtomicUsize, AtomicUsize) = (AtomicUsize::new(0), AtomicUsize::new(0));

/// A compiled prologue's stack check, for a runtime entry that a cycle of
/// runtime frames alone can re-enter (a builtin that dispatches by name back
/// into the same lookup) and that no compiled body's check would bound.
/// Throws `RangeError: Maximum call stack size exceeded` once the calling
/// frame is below this agent's limit; a null limit never fires.
#[inline(always)]
pub(crate) fn check_native_stack() {
    let frame = std::mem::MaybeUninit::<usize>::uninit();
    let here = frame.as_ptr() as usize;
    #[cfg(target_vendor = "apple")]
    if here.wrapping_sub(MAIN.0.load(Relaxed)) >= MAIN.1.load(Relaxed) {
        check_agent_limit(here);
    }
    #[cfg(not(target_vendor = "apple"))]
    if here < crate::agent_ptrs::read(AGENT_PTR_STACK_LIMIT) as usize {
        js_stack_overflow();
    }
}

#[cfg(target_vendor = "apple")]
#[cold]
#[inline(never)]
fn check_agent_limit(here: usize) {
    if here < crate::agent_ptrs::read(AGENT_PTR_STACK_LIMIT) as usize {
        js_stack_overflow();
    }
}

crate::cteval!(pure);
/// Called by a function prologue whose frame is below this thread's limit.
/// Never returns (it throws, or exits when the error itself overflows).
///
/// The throw needs stack of its own (the error object, its captured stack,
/// the unwinder), and building the error can run user code
/// (`Error.prepareStackTrace`), whose own prologues would re-enter here. So
/// the limit is relaxed to half the reserve while the error is built and
/// restored before the throw; an overflow inside that window is fatal.
#[unsafe(no_mangle)]
#[cold]
#[optimize(size)]
#[inline(never)]
pub extern "C-unwind" fn js_stack_overflow() -> ! {
    let Published { limit, relaxed, .. } = LIMITS.with(Cell::get);
    let armed = crate::agent_ptrs::read(AGENT_PTR_STACK_LIMIT) as usize;
    if limit == 0 || armed != limit {
        eprintln!("RangeError: Maximum call stack size exceeded");
        std::process::exit(1);
    }
    publish(AGENT_PTR_STACK_LIMIT, relaxed as *const u8);
    let msg = b"Maximum call stack size exceeded";
    let msg = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    let err = crate::error::CoreError::range_error(msg);
    publish(AGENT_PTR_STACK_LIMIT, limit as *const u8);
    crate::exception::throw_core(err)
}

/// True for the `RangeError` a stack overflow throws (see
/// [`js_stack_overflow`]): the error Node's console rethrows from a stream
/// `write` while it swallows every other one (`isStackOverflowError`, which
/// likewise compares name and message, not identity).
pub(crate) fn is_stack_overflow_error(value: f64) -> bool {
    const MSG: &[u8] = b"Maximum call stack size exceeded";
    let v = crate::value::JSValue::from_bits(value.to_bits());
    if !v.is_pointer() {
        return false;
    }
    let ptr = v.as_pointer::<crate::error::ErrorHeader>();
    unsafe {
        if !crate::error::ptr_is_native_error(ptr as usize)
            || (*ptr).error_kind != crate::error::ERROR_KIND_RANGE_ERROR
        {
            return false;
        }
        let msg = (*ptr).message;
        if msg.is_null() {
            return false;
        }
        let len = (*msg).byte_len as usize;
        let data = crate::string::string_data(msg);
        std::slice::from_raw_parts(data, len) == MSG
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stack_overflow_error_is_the_range_error_with_its_message() {
        use crate::error::CoreError;
        let s = |m: &[u8]| crate::string::js_string_from_bytes(m.as_ptr(), m.len() as u32);
        let msg = b"Maximum call stack size exceeded";
        let overflow = CoreError::range_error(s(msg)).value();
        assert!(super::is_stack_overflow_error(overflow));
        assert!(!super::is_stack_overflow_error(
            CoreError::type_error(s(msg)).value()
        ));
        assert!(!super::is_stack_overflow_error(
            CoreError::range_error(s(b"boom")).value()
        ));
        assert!(!super::is_stack_overflow_error(
            CoreError::range_error(s(b"Maximum call stack size exceeded!")).value()
        ));
        assert!(!super::is_stack_overflow_error(1.5));
    }

    #[test]
    fn reserve_never_exceeds_a_quarter_of_a_small_stack() {
        assert_eq!(super::reserve(256 * 1024), 64 * 1024);
        assert_eq!(super::reserve(8 << 20), 1 << 20);
    }

    #[cfg(any(
        target_os = "linux",
        target_os = "android",
        target_vendor = "apple",
        windows
    ))]
    #[test]
    fn published_limit_is_below_the_current_frame() {
        std::thread::spawn(|| {
            super::publish_stack_limit();
            let super::Published { limit, relaxed, .. } = super::LIMITS.with(|l| l.get());
            assert!(relaxed < limit);
            let here = &limit as *const usize as usize;
            assert!(
                limit != 0 && limit < here,
                "limit {limit:#x} frame {here:#x}"
            );
        })
        .join()
        .unwrap();
    }
}
