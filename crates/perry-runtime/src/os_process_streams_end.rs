//! `end` and `destroy` of `process.stdout` and `process.stderr`.
//!
//! Node's dummy `_destroy` gives the stream back to the program after its
//! `'close'`, so `end()` refuses writes only until the tick that finishes it.

use super::*;
use crate::closure::{ClosureHeader, JsThis};
use crate::value::{JSValue, TAG_FALSE, TAG_NULL, TAG_TRUE, TAG_UNDEFINED};

/// The slot of `fd` in [`STDIO_ENDING`].
fn slot_of(fd: i32) -> usize {
    usize::from(fd == 2)
}

/// Whether `end()` was called on the stream of `fd` and is not finished.
pub(super) fn is_ending(fd: i32) -> bool {
    STDIO_ENDING.with(|ending| ending.get()[slot_of(fd)])
}

fn set_ending(stream: f64, fd: i32, on: bool) {
    STDIO_ENDING.with(|ending| {
        let mut flags = ending.get();
        flags[slot_of(fd)] = on;
        ending.set(flags);
    });
    let writable = f64::from_bits(if on { TAG_FALSE } else { TAG_TRUE });
    crate::runtime_state_key!(b"writable").write_value(stream, writable);
}

/// `end([chunk][, encoding][, callback])`.
pub(super) extern "C" fn process_stream_end_stub(
    _closure: *const ClosureHeader,
    this: JsThis,
    chunk: f64,
    encoding: f64,
    callback: f64,
) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let callable = crate::object::value_is_callable;
    let (chunk, encoding, callback) = match (chunk, encoding) {
        (first, _) if callable(first) => (undefined, undefined, first),
        (_, second) if callable(second) => (chunk, undefined, second),
        _ => (chunk, encoding, callback),
    };
    let has_chunk = !matches!(chunk.to_bits(), TAG_UNDEFINED | TAG_NULL);
    let scope = crate::gc::RuntimeHandleScope::new();
    let [this, chunk, encoding, callback] =
        [this.as_f64(), chunk, encoding, callback].map(|value| scope.root_nanbox_f64(value));
    let Some(fd) = singleton_write_fd(this.get_nanbox_f64()) else {
        // Another receiver has a `write` of its own, bound to its descriptor.
        if has_chunk {
            let args = [chunk.get_nanbox_f64(), encoding.get_nanbox_f64()];
            unsafe {
                crate::runtime_state_key!(b"write").call_value(
                    this.get_nanbox_f64(),
                    args.as_ptr(),
                    args.len(),
                )
            };
        }
        crate::node_stream::queue_write_error_callback(
            callback.get_nanbox_f64(),
            f64::from_bits(TAG_NULL),
        );
        return this.get_nanbox_f64();
    };
    if is_ending(fd) {
        let error = if has_chunk {
            crate::node_stream::writable_write_after_end_error()
        } else {
            f64::from_bits(TAG_NULL)
        };
        crate::node_stream::queue_write_error_callback(callback.get_nanbox_f64(), error);
        return this.get_nanbox_f64();
    }
    if has_chunk {
        write_chunk_to_fd(
            fd,
            chunk.get_nanbox_f64(),
            encoding.get_nanbox_f64(),
            undefined,
        );
    }
    set_ending(this.get_nanbox_f64(), fd, true);
    let tick = crate::closure::js_closure_alloc(crate::fn_info!(finish_end, 0), 2);
    crate::closure::js_closure_set_capture_f64(tick, 0, this.get_nanbox_f64());
    crate::closure::js_closure_set_capture_f64(tick, 1, callback.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
    this.get_nanbox_f64()
}

/// The stream finished: its state, then the callback of `end()`.
extern "C" fn finish_end(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let [stream, callback] = [0, 1].map(|index| {
        scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, index))
    });
    if let Some(fd) = singleton_write_fd(stream.get_nanbox_f64()) {
        set_ending(stream.get_nanbox_f64(), fd, false);
    }
    call_with(callback.get_nanbox_f64(), f64::from_bits(TAG_NULL));
    f64::from_bits(TAG_UNDEFINED)
}

/// `destroy([error][, callback])` closes nothing: the descriptor stays open.
pub(super) extern "C" fn process_stream_destroy_stub(
    _closure: *const ClosureHeader,
    this: JsThis,
    error: f64,
    callback: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let error = if crate::value::js_is_truthy(error) != 0 {
        error
    } else {
        f64::from_bits(TAG_NULL)
    };
    call_with(callback, error);
    this.get_nanbox_f64()
}

fn call_with(callback: f64, argument: f64) {
    if crate::object::value_is_callable(callback) {
        let undefined = JsThis::from_f64(f64::from_bits(TAG_UNDEFINED));
        unsafe { crate::closure::call_value(callback, undefined, &[argument]) };
    }
}

/// The `end` closure value that the stdio and tty prototypes share.
pub(crate) fn process_stream_end_value() -> f64 {
    let closure = crate::closure::js_closure_alloc_singleton(
        crate::fn_info!(#[realm(realm_decl! { "process.stdio.<prototype>.end", provider = closure_alloc; "node:tty.WriteStream.prototype.end", provider = closure_alloc; })] export crate::os::process_streams::end::process_stream_end_stub, 3; with_declared(3)),
    );
    crate::object::set_bound_native_closure_name(closure, "end");
    crate::object::set_builtin_closure_length(closure as usize, 3);
    f64::from_bits(JSValue::pointer(closure as *const u8).bits())
}
