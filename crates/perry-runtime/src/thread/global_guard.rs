//! The refusals behind the file-level variable guards of compiled code
//! (`perry-codegen/src/codegen/thread_guard.rs`).
//!
//! The guards run in programs with perry/thread agents only and call these
//! after they found that the current agent is a worker. The error is allocated
//! with collection held off: a guard sits between two instructions of its
//! emitter, which did not make its values visible to a collector there.

use super::{POINTER_MASK, POINTER_TAG};

unsafe fn refuse(verb: &str, name: *const u8, len: u32) -> ! {
    let name = String::from_utf8_lossy(std::slice::from_raw_parts(name, len as usize));
    let message = format!(
        "perry/thread: a worker cannot {verb} {name}. File-level variables belong to the main \
         thread; return values from the worker, or share memory with SharedArrayBuffer and Atomics"
    );
    crate::gc::gc_suppress();
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::CoreError::type_error(text);
    crate::gc::gc_unsuppress();
    crate::exception::throw_core(error)
}

/// A worker is about to store into the file-level variable `name`.
///
/// # Safety
/// `name` points to `len` bytes.
#[unsafe(no_mangle)]
#[cold]
pub unsafe extern "C" fn js_thread_global_write_refused(name: *const u8, len: u32) {
    refuse("write", name, len)
}

/// A worker loaded heap word `value` out of the file-level variable `name`.
/// Returns only for a `SharedArrayBuffer`, whose block belongs to no agent.
///
/// # Safety
/// `name` points to `len` bytes.
#[unsafe(no_mangle)]
#[cold]
pub unsafe extern "C" fn js_thread_global_read_refused(value: f64, name: *const u8, len: u32) {
    let bits = value.to_bits();
    if bits & !POINTER_MASK == POINTER_TAG
        && crate::shared_sab::is_shared_sab((bits & POINTER_MASK) as usize)
    {
        return;
    }
    refuse("read the object or string held by", name, len)
}
