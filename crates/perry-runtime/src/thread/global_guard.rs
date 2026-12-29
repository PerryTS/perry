//! The refusals behind the file-level variable guards of compiled code
//! (`perry-codegen/src/codegen/thread_guard.rs`).
//!
//! The guards run in programs with perry/thread agents only and call these
//! after they found that the current agent is a worker. The error is allocated
//! with collection held off: a guard sits between two instructions of its
//! emitter, which did not make its values visible to a collector there.

/// How the compiler's name of a class capture starts (`module_globals_emit.rs`).
const CAPTURED: &str = "a variable that ";
const READ_OBJECT: &str = "read the object or string held by";

unsafe fn refuse(verb: &str, name: *const u8, len: u32) -> ! {
    let name = String::from_utf8_lossy(std::slice::from_raw_parts(name, len as usize));
    let message = if name.starts_with(CAPTURED) {
        format!(
            "perry/thread: a worker cannot read {name}. The class was evaluated more than once, or \
             the value cannot be copied to a thread; declare the class in the function that the \
             thread runs"
        )
    } else {
        format!(
            "perry/thread: a worker cannot {verb} {name}. File-level variables belong to the main \
             thread; return values from the worker, or share memory with SharedArrayBuffer and \
             Atomics"
        )
    };
    crate::gc::gc_suppress();
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    let error = crate::error::CoreError::type_error(text);
    crate::gc::gc_unsuppress();
    crate::exception::throw_core(error)
}

/// An agent other than the main one is about to store into the file-level
/// variable `name`. Returns for a Worker, which has its own.
///
/// # Safety
/// `name` points to `len` bytes.
#[unsafe(no_mangle)]
#[cold]
pub unsafe extern "C" fn js_thread_global_write_refused(name: *const u8, len: u32) {
    if !super::agent_slots::is_thread_worker() {
        return;
    }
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
    let addr = crate::value::addr_class::object_ref_addr(value);
    if addr != 0 && crate::shared_sab::is_shared_sab(addr) {
        return;
    }
    refuse(READ_OBJECT, name, len)
}

/// The refusal of the static field that `what` names, read through its class.
pub(super) unsafe fn refuse_object_read(what: &[u8]) -> ! {
    refuse(READ_OBJECT, what.as_ptr(), what.len() as u32)
}

/// `value`, a variable that a class captured, unless this worker was not given
/// it (`agent_slots`): then a TypeError.
#[inline]
pub(crate) fn refuse_other_agent_capture(value: f64) -> f64 {
    if value.to_bits() == crate::codegen_abi::TAG_OTHER_AGENT {
        let name = b"a variable that a class captured";
        // SAFETY: a live slice.
        unsafe { refuse("read the value of", name.as_ptr(), name.len() as u32) }
    }
    value
}
