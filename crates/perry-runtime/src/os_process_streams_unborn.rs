//! R-STDOUT-WRITE-UNBORN: `process.stdout.write(...)` without the stream's
//! birth.
//!
//! A compiled `process.stdout.write(a, ...)` (`process` the unshadowed
//! global or a `node:process` import, as every `process.stdout.<m>` site
//! the compiler already lowers to the singleton) reads its callee with
//! [`js_process_stdout_write_callee`] BEFORE the arguments (ECMA-262
//! 13.3.6.1) and calls it with [`js_process_stdout_write_call`] after them.
//!
//! The callee read answers from structure, never from a flag:
//!
//! - the stream is unborn: no program code has held it, so no own key of it
//!   was written. Its `[[Get]](write)` is then its prototype's `write`: the
//!   tty `WriteStream.prototype` on a terminal, `process.stdio.<prototype>`
//!   otherwise (the one [`build_stream_object_with_write`] links). An unborn
//!   prototype holds the builtin; a born one is read (allocation-free, data
//!   keys only, `native_get::try_data_get_bytes`) and must hold it.
//! - the stream is born: the same structural read on the stream itself, the
//!   whole chain, must answer the builtin `write`.
//!
//! Both answer "the builtin" as `TAG_HOLE` (no JavaScript value is the hole),
//! and the call then runs exactly what the builtin runs on the singleton
//! receiver (`write_chunk_to_fd(1, ...)`). Anything else performs the
//! ordinary `[[Get]]` on the materialized stream (a getter, a user `write`,
//! a deleted one) and the call is the ordinary method call of that value.

use super::*;

/// Is `value` the builtin `write` closure (`process_stream_write_stub`)?
fn is_builtin_write(value: crate::value::JSValue) -> bool {
    let bits = value.bits();
    if bits & !crate::value::POINTER_MASK != crate::value::POINTER_TAG {
        return false;
    }
    let ptr = (bits & crate::value::POINTER_MASK) as usize;
    crate::closure::is_closure_ptr(ptr)
        && unsafe { (*(ptr as *const crate::closure::ClosureHeader)).code() }
            == process_stream_write_stub as *const u8
}

/// `[[Get]](obj, "write")` is the builtin, read from the shapes alone
/// (allocation-free, runs no code). `false` when the shapes do not answer.
fn chain_write_is_builtin(obj: usize) -> bool {
    let value = crate::value::JSValue::pointer(obj as *const u8);
    unsafe { crate::object::native_get::try_data_get_bytes(value, b"write") }
        .is_some_and(is_builtin_write)
}

/// The prototype an unborn `process.stdout` would link, if it is born:
/// `Some(0)` when it is not.
fn unborn_stdout_prototype() -> usize {
    if crate::tty::is_tty_fd(1) {
        crate::object::class_prototype_object(crate::tty::CLASS_ID_TTY_WRITE_STREAM) as usize
    } else {
        STDIO_PROTOTYPE.with(|slot| *slot.borrow())
    }
}

/// Does `process.stdout.write` read the builtin `write`? Structure only;
/// allocation-free.
pub(crate) fn stdout_write_is_builtin() -> bool {
    let stream = STDOUT_STREAM_SINGLETON.with(|slot| *slot.borrow());
    if stream != 0 {
        return chain_write_is_builtin(stream);
    }
    match unborn_stdout_prototype() {
        0 => true,
        proto => chain_write_is_builtin(proto),
    }
}

/// Test-only switch: drop the rooting of [`js_process_stdout_write_call`]
/// (the sabotage twin of the stdout-write birth test: the arguments only).
#[cfg(test)]
thread_local! {
    pub(crate) static SABOTAGE_UNROOTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The callee half of a compiled `process.stdout.write(...)`: `TAG_HOLE`
/// when the read is the builtin `write` ([`stdout_write_is_builtin`]: no
/// birth), else `[[Get]](process.stdout, "write")` (births the stream, runs
/// a getter).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_process_stdout_write_callee() -> f64 {
    if stdout_write_is_builtin() {
        return f64::from_bits(crate::value::TAG_HOLE);
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(crate::os_hook_slots::js_process_stdout());
    let key = string_key(b"write");
    let stream = crate::value::js_nanbox_get_pointer(stream.get_nanbox_f64())
        as *const crate::object::ObjectHeader;
    crate::object::js_object_get_field_by_name_f64(stream, key)
}

/// The call half: `callee` is what [`js_process_stdout_write_callee`]
/// answered, `args` the call's `argc` arguments. The hole runs the builtin
/// `write` on the singleton (`write(chunk[, encoding][, callback])`: the
/// stub's three parameters, missing ones `undefined`); a non-callable value
/// throws `TypeError: process.stdout.write is not a function` (node's text);
/// a callable one is called with `process.stdout` as `this` and the
/// arguments as written.
///
/// # Safety
/// `args` holds `argc` values; `text` is null or a static NUL-terminated
/// string naming the callee.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_process_stdout_write_call(
    callee: f64,
    args: *const f64,
    argc: usize,
    text: *const std::ffi::c_char,
) -> f64 {
    let arg = |i: usize| {
        if i < argc && !args.is_null() {
            *args.add(i)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    };
    let bits = callee.to_bits();
    if bits == crate::value::TAG_HOLE {
        return write_chunk_to_fd(1, arg(0), arg(1), arg(2));
    }
    // `process.stdout.write(...)` with a non-callable `write` (nullish or
    // not) throws node's TypeError named after the call expression.
    if !(crate::object::value_is_callable(callee) || crate::proxy::is_callable_function(callee)) {
        crate::closure::throw_not_callable_named(text);
    }
    #[cfg(test)]
    if SABOTAGE_UNROOTED.with(std::cell::Cell::get) {
        // Test twin: the arguments are not rooted across the birth (the
        // callee stays rooted so the call itself still lands).
        let scope = crate::gc::RuntimeHandleScope::new();
        let callee = scope.root_nanbox_f64(callee);
        let values: Vec<f64> = (0..argc).map(arg).collect();
        let recv = crate::os_hook_slots::js_process_stdout();
        return crate::object::method_call::js_method_call_value(
            callee.get_nanbox_f64(),
            recv,
            values.as_ptr(),
            values.len(),
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_nanbox_f64(callee);
    let values: Vec<f64> = (0..argc).map(arg).collect();
    let values = scope.root_nanbox_f64_slice(&values);
    let recv = crate::os_hook_slots::js_process_stdout();
    let values = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&values);
    crate::object::method_call::js_method_call_value(
        callee.get_nanbox_f64(),
        recv,
        values.as_ptr(),
        values.len(),
    )
}

/// K-B1 R-STDIO-VALUE-REACH: `process.stdout.write(...)` in a program that
/// cannot hold a stdio stream as a value (perry links no `process-stdio`
/// install). No stream and no stream prototype is ever born there, so the
/// `[[Get]](write)` is the builtin and the call is its body on fd 1: the
/// hole arm of [`js_process_stdout_write_call`], with no callee half.
///
/// # Safety
/// `args` holds `argc` values.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn js_process_stdout_write_unborn(
    args: *const f64,
    argc: usize,
) -> f64 {
    let arg = |i: usize| {
        if i < argc && !args.is_null() {
            *args.add(i)
        } else {
            f64::from_bits(crate::value::TAG_UNDEFINED)
        }
    };
    write_chunk_to_fd(1, arg(0), arg(1), arg(2))
}

/// `process.stdout.on(event, f)` whose value the program drops: the
/// registration of [`crate::tty::js_process_stdout_on`] without reading the
/// stream (its value is the only thing that read births).
#[unsafe(no_mangle)]
pub extern "C" fn js_process_stdout_on_discard(
    event_ptr: *const crate::string::StringHeader,
    callback: i64,
) -> f64 {
    crate::tty::process_stdout_on_register(event_ptr, callback);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[cfg(test)]
#[path = "os_process_streams/unborn_tests.rs"]
mod tests;

/// Test support: is the `process.stdout` singleton born on this thread?
#[cfg(test)]
pub(crate) fn stdout_is_born() -> bool {
    STDOUT_STREAM_SINGLETON.with(|slot| *slot.borrow()) != 0
}
