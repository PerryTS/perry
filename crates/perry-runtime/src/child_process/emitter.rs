use super::*;

use crate::closure::{
    ClosureHeader, JsThis, js_closure_alloc, js_closure_get_capture_ptr,
    js_closure_set_capture_ptr, js_native_call_value, native_call_value_this,
};
use crate::string::js_string_from_bytes;
use crate::value::JSValue;

/// Hidden field key holding the listener array for `event`.
pub(crate) fn cp_listener_key(event: &str) -> Vec<u8> {
    let mut k = b"__cpL_".to_vec();
    k.extend_from_slice(event.as_bytes());
    k
}

/// Append a listener closure to `target`'s `event` list (the `.on` body).
pub(crate) fn cp_register(target: f64, event: f64, cb: f64) {
    let name = match cp_value_to_string(event) {
        Some(n) => n,
        None => return,
    };
    let key = cp_listener_key(&name);
    let arr = match cp_array_ptr(cp_get_field(target, &key)) {
        Some(a) => a,
        None => crate::array::js_array_alloc(2),
    };
    let arr = crate::array::js_array_push_f64(arr, cb);
    cp_set_field(target, &key, cp_box_ptr(arr as *const u8));
}

/// Invoke every listener registered on `target` for `event`. Returns whether
/// any fired. The listener array is re-read each iteration so a moving GC
/// during a handler call can't strand us on a stale array pointer.
pub(crate) fn cp_emit(target: f64, event: &str, args: &[f64]) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let args = scope.root_nanbox_f64_slice(args);
    if event == "message"
        && args.first().is_some_and(|msg| {
            crate::cluster::consume_internal_message(target.get_nanbox_f64(), msg.get_nanbox_f64())
        })
    {
        return true;
    }

    let async_ids = cp_handle_of(target.get_nanbox_f64())
        .and_then(|handle| reactor::cp_async_scope_for_target(handle, target.get_nanbox_f64()));
    if let Some(ids) = async_ids {
        crate::async_hook_slots::enter_resource_scope(ids);
    }

    let key = cp_listener_key(event);
    let mut i: u32 = 0;
    let mut fired = false;
    loop {
        let arr = match cp_array_ptr(cp_get_field(target.get_nanbox_f64(), &key)) {
            Some(a) => a,
            None => break,
        };
        if i >= crate::array::js_array_length(arr) {
            break;
        }
        let cb = crate::array::js_array_get_f64(arr, i);
        let current_args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
        unsafe {
            let _ = native_call_value_this(
                cb,
                JsThis::from_f64(target.get_nanbox_f64()),
                current_args.as_ptr(),
                current_args.len(),
            );
        }
        fired = true;
        i += 1;
    }

    // `cp_build_readable` installs node:stream's async iterator on stdout/stderr,
    // and that iterator registers its `data`/`end`/`error` listeners in node:stream's
    // registry rather than the one above. Forward there too, so a `for await` over a
    // child's output sees the chunks the reactor delivers.
    if !JSValue::from_bits(cp_get_field(target.get_nanbox_f64(), b"readable").to_bits())
        .is_undefined()
    {
        let current_args = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&args);
        crate::node_stream::emit_to_stream_listeners(
            target.get_nanbox_f64(),
            event.as_bytes(),
            &current_args,
        );
    }

    if let Some(ids) = async_ids {
        crate::async_hook_slots::leave_resource_scope(ids.async_id);
    }
    fired
}

#[cfg(test)]
mod relocation_tests;

/// Deliver real pipe EOF and retain it for readers attaching after the event.
/// Keep this separate from public `.emit("end")`, which is not a pipe EOF.
#[cfg(not(unix))]
pub(crate) fn cp_readable_end(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    crate::node_stream::async_iterator::mark_foreign_readable_ended(stream.get_nanbox_f64());
    cp_emit(stream.get_nanbox_f64(), "end", &[]);
}

// ----- method bodies (each receives the closure; slot 0 = host `this`) -----

pub(crate) extern "C" fn cp_method_on(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    cp_register(this, event, cb);
    this
}
pub(crate) extern "C" fn cp_method_emit(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
    arg: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    let name = match cp_value_to_string(event) {
        Some(n) => n,
        None => return TAG_FALSE_F64,
    };
    if cp_emit(this, &name, &[arg]) {
        TAG_TRUE_F64
    } else {
        TAG_FALSE_F64
    }
}
pub(crate) extern "C" fn cp_method_this0(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    cp_this(this, closure)
}
/// Keep a live child attached to the event loop. Calls are idempotent, matching
/// Node and Bun's process-handle contract.
pub(crate) extern "C" fn cp_method_ref(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let this = cp_this(_this, closure);
    if let Some(handle) = cp_handle_of(this) {
        reactor::cp_live_set_refed(handle, true);
    }
    this
}

/// Let the program terminate while this child continues running. The reactor
/// still pumps and roots the child whenever another handle keeps the loop
/// alive; only the active-handle accounting changes.
pub(crate) extern "C" fn cp_method_unref(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let this = cp_this(_this, closure);
    if let Some(handle) = cp_handle_of(this) {
        reactor::cp_live_set_refed(handle, false);
    }
    this
}

/// Low-level `new ChildProcess().spawn(options)` validation boundary. Node's
/// constructor is public even though normal callers use `spawn()`; keep the
/// constructed idle object inert after its setup checks.
pub(crate) extern "C" fn cp_method_child_spawn(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    options: f64,
) -> f64 {
    // The checks read the options through getters, which can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let child = scope.root_nanbox_f64(cp_this(this, closure));
    crate::child_process::validate::cp_validate_child_process_spawn(options);
    child.get_nanbox_f64()
}
/// `child.stdout.setEncoding(encoding)` switches emitted chunks from Buffers
/// to decoded strings. The reactor reads this field when it delivers data.
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_method_set_encoding(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    encoding: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    cp_set_field(this, b"__cpEncoding", encoding);
    this
}
pub(crate) extern "C" fn cp_method_kill(
    closure: *const ClosureHeader,
    receiver: crate::closure::JsThis,
    signal: f64,
) -> f64 {
    // `kill.call(other)` is about `other`; a call without a receiver is about
    // the child the method was read from.
    let this = match cp_object_ptr(receiver.as_f64()) {
        Some(_) => receiver.as_f64(),
        None => cp_this(receiver, closure),
    };
    // Reading the signal's name can collect: the ChildProcess is rooted first.
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let signal = cp_kill_argument(signal);
    // #1934: signal the live child if one is still running. `__cpHandle` is the
    // reactor registry key set by `spawn`. Returns true when the signal was
    // delivered (Node's `kill()` returns a boolean), and only then `killed` is
    // set, by signal 0 too.
    if let Some(handle) = cp_handle_of(this.get_nanbox_f64()) {
        if reactor::cp_live_kill_signal(handle, signal) {
            cp_set_field(this.get_nanbox_f64(), b"killed", TAG_TRUE_F64);
            return TAG_TRUE_F64;
        }
    }
    TAG_FALSE_F64
}
/// `child[Symbol.dispose]()` — Node aliases this to `kill()` and returns
/// `undefined`, so `using child = spawn(...)` terminates the subprocess on
/// scope exit. #2556.
pub(crate) extern "C" fn cp_method_dispose(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
) -> f64 {
    let _ = cp_method_kill(closure, this, cp_undefined());
    cp_undefined()
}
pub(crate) fn js_fork_child(args_len: usize) -> f64 {
    cp_require_process_support();
    if args_len < 2 {
        crate::node_submodules::diagnostics::throw_type_error_no_code(
            b"Cannot destructure property 'initMessageChannel' of 'serialization[serializationMode]' as it is undefined.",
        );
    }
    f64::from_bits(JSValue::undefined().bits())
}
/// `removeListener(event, cb)` / `off(event, cb)` — rebuild the `event`
/// listener array without the matching closure (compared by NaN-boxed bits).
/// #1780.
pub(crate) extern "C" fn cp_method_remove_listener(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
    cb: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    if let Some(name) = cp_value_to_string(event) {
        let key = cp_listener_key(&name);
        if let Some(arr) = cp_array_ptr(cp_get_field(this, &key)) {
            let n = crate::array::js_array_length(arr);
            let mut out = crate::array::js_array_alloc(n);
            for i in 0..n {
                let v = crate::array::js_array_get_f64(arr, i);
                if v.to_bits() != cb.to_bits() {
                    out = crate::array::js_array_push_f64(out, v);
                }
            }
            cp_set_field(this, &key, cp_box_ptr(out as *const u8));
        }
    }
    this
}

/// `removeAllListeners([event])` — clear one event's listener list, or every
/// `__cpL_*` list when called with no event. #1780.
pub(crate) extern "C" fn cp_method_remove_all_listeners(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    event: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    if let Some(name) = cp_value_to_string(event) {
        let key = cp_listener_key(&name);
        let empty = crate::array::js_array_alloc(0);
        cp_set_field(this, &key, cp_box_ptr(empty as *const u8));
        return this;
    }
    // No event argument: clear every listener array on the object.
    if let Some(obj) = cp_object_ptr(this) {
        let keys = crate::object::js_object_keys(obj);
        if !keys.is_null() {
            let n = crate::array::js_array_length(keys);
            for i in 0..n {
                if let Some(k) = cp_value_to_string(crate::array::js_array_get_f64(keys, i)) {
                    if k.as_bytes().starts_with(b"__cpL_") {
                        let empty = crate::array::js_array_alloc(0);
                        cp_set_field(this, k.as_bytes(), cp_box_ptr(empty as *const u8));
                    }
                }
            }
        }
    }
    this
}

#[cfg(not(unix))]
pub(crate) extern "C" fn cp_method_read(
    _closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    _n: f64,
) -> f64 {
    TAG_NULL_F64
}

/// `child.stdout.pipe(dest)` — forward every `data` chunk to `dest.write(chunk)`
/// and call `dest.end()` at source EOF. Node skips the end-call for
/// `process.stdout`/`process.stderr`; those stream objects expose no `end`
/// method, so the lookup-miss skip below matches that naturally. Returns
/// `dest` (Node returns the destination for chaining).
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_method_pipe(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    dest: f64,
) -> f64 {
    let this = cp_this(_this, closure);

    let data_thunk = js_closure_alloc(crate::fn_info!(cp_pipe_data_thunk, 1; with_declared(1)), 1);
    js_closure_set_capture_ptr(data_thunk, 0, dest.to_bits() as i64);
    cp_register(
        this,
        cp_box_string("data"),
        cp_box_ptr(data_thunk as *const u8),
    );

    let end_thunk = js_closure_alloc(crate::fn_info!(cp_pipe_end_thunk, 0; with_declared(0)), 1);
    js_closure_set_capture_ptr(end_thunk, 0, dest.to_bits() as i64);
    cp_register(
        this,
        cp_box_string("end"),
        cp_box_ptr(end_thunk as *const u8),
    );

    dest
}

/// Pipe `data` forwarder: slot 0 = the destination; call `dest.write(chunk)`.
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_pipe_data_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let dest = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let write = cp_get_field(dest, b"write");
    if !crate::fs::extract_closure_ptr(write).is_null() {
        let args = [chunk];
        unsafe {
            let _ =
                native_call_value_this(write, JsThis::from_f64(dest), args.as_ptr(), args.len());
        }
    }
    cp_undefined()
}

/// Pipe `end` forwarder: slot 0 = the destination; call `dest.end()` when the
/// destination has one (`process.stdout`/`process.stderr` do not — matching
/// Node's doEnd exclusion for them).
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_pipe_end_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let dest = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let end = cp_get_field(dest, b"end");
    if !crate::fs::extract_closure_ptr(end).is_null() {
        let args = [cp_undefined()];
        unsafe {
            let _ = native_call_value_this(end, JsThis::from_f64(dest), args.as_ptr(), 0);
        }
    }
    cp_undefined()
}
/// Return the last callable argument from the two optional trailing stream
/// slots (`write(chunk, cb)` / `write(chunk, encoding, cb)`, and the matching
/// `end` overloads).
#[cfg(not(unix))]
fn cp_stream_callback(arg2: f64, arg3: f64) -> Option<f64> {
    [arg3, arg2]
        .into_iter()
        .find(|value| !crate::fs::extract_closure_ptr(*value).is_null())
}

/// Defer a successful writable completion callback to the next event-loop
/// turn. The wrapper closure roots the callback until delivery and invokes it
/// with no arguments, so `callback(error)` observes `undefined` on success.
#[cfg(not(unix))]
fn cp_defer_stream_callback(callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = scope.root_nanbox_f64(callback);
    let deferred = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(cp_stream_callback_thunk, 0; with_declared(0)),
        1,
    ));
    deferred.with_mut_ptr(|deferred: *mut ClosureHeader| {
        js_closure_set_capture_ptr(deferred, 0, callback.get_nanbox_f64().to_bits() as i64);
    });
    deferred.with_mut_ptr(|deferred: *mut ClosureHeader| {
        crate::builtins::js_queue_next_tick(deferred as i64);
    });
}

/// Deliver a deferred child-stdin completion callback captured in slot zero.
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_stream_callback_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let callback = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    let args: [f64; 0] = [];
    unsafe {
        let _ = js_native_call_value(
            callback,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            0,
        );
    }
    cp_undefined()
}

/// `child.stdin.write(chunk[, encoding][, callback])` — #1934 / #8512. The
/// `this` is the stdin Writable; route the bytes to the live child's stdin and
/// complete the optional callback asynchronously. OpenCode's Effect
/// `NodeSink.fromWritable` waits for this callback before sending the next LSP
/// frame, so dropping it stalls long-running language servers.
///
/// #9493: libuv's try-write. The bytes the pipe accepts now are committed
/// synchronously; the remainder is queued behind a drain thread instead of
/// parking the main thread, the return value is Node's `writableLength <
/// writableHighWaterMark`, and a `false` is followed by `'drain'` (the MCP
/// stdio client waits on exactly that pair). The callback of a queued write
/// fires once its bytes are written; a fully-committed write's callback is
/// deferred to the next turn as before.
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_method_stdin_write(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = match cp_stream_callback(arg2, arg3) {
        Some(cb) => Some(scope.root_nanbox_f64(cb)),
        None => None,
    };
    let mut result = TAG_TRUE_F64;
    let mut callback_queued = false;
    crate::validators::refuse_key_chunk(chunk);
    if let Some(handle) = cp_handle_of(this) {
        let bytes = cp_value_to_bytes(chunk);
        let callback_bits = callback.as_ref().map(|cb| cb.get_nanbox_f64().to_bits());
        if let Some(outcome) = reactor::cp_live_stdin_write(handle, &bytes, callback_bits) {
            callback_queued = outcome.callback_queued;
            if !outcome.below_high_water_mark {
                result = TAG_FALSE_F64;
            }
            cp_set_field(this, b"writableLength", outcome.writable_length as f64);
            cp_set_field(
                this,
                b"writableNeedDrain",
                if outcome.below_high_water_mark {
                    TAG_FALSE_F64
                } else {
                    TAG_TRUE_F64
                },
            );
        }
    }
    if !callback_queued {
        if let Some(callback) = callback {
            cp_defer_stream_callback(callback.get_nanbox_f64());
        }
    }
    result
}

/// `child.send(message[, sendHandle][, options][, callback])` — serialize
/// `message` and write it to the IPC channel of a `fork()`ed child (#1933 /
/// #3316). The `this` is the ChildProcess.
///
/// Node semantics this matches (`subprocess.send.length === 4`):
/// - Returns `true` when the message was queued on an open channel, `false`
///   once the channel is closed (after `disconnect()`).
/// - The optional trailing `callback` fires asynchronously (on the next tick)
///   with `null` on success or an `Error [ERR_IPC_CHANNEL_CLOSED]`
///   (`message: "Channel closed"`) when the channel is closed.
///
/// The four value slots map to `message, sendHandle, options, callback`; the
/// callback is detected as the last *function* argument so the documented
/// optional `sendHandle` / `options` slots are skipped (those handle-/serialize-
/// option forms are otherwise no-ops here, matching the prior behavior).
pub(crate) extern "C" fn cp_method_send(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    message: f64,
    a2: f64,
    a3: f64,
    a4: f64,
) -> f64 {
    let message_value = JSValue::from_bits(message.to_bits());
    if message_value.is_undefined() {
        crate::fs::validate::throw_type_error_with_code(
            "The \"message\" argument must be specified",
            "ERR_MISSING_ARGS",
        );
    }
    if unsafe { crate::symbol::js_is_symbol(message) != 0 }
        || (message_value.is_pointer() && !crate::fs::extract_closure_ptr(message).is_null())
    {
        crate::fs::validate::throw_type_error_with_code(
            "The \"message\" argument must be one of type string, object, number, or boolean",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    let this = cp_this(_this, closure);

    // The callback is the last argument when it is a function. dispatch pads
    // missing slots with `undefined`, so scan slots 4→2 for a closure.
    let callback = [a4, a3, a2].into_iter().find(|v| {
        JSValue::from_bits(v.to_bits()).is_pointer()
            && !crate::fs::extract_closure_ptr(*v).is_null()
    });

    // A closed IPC channel (after `disconnect()`, or never connected) returns
    // `false` and reports `ERR_IPC_CHANNEL_CLOSED` to the callback.
    let connected = cp_get_field(this, b"connected");
    let channel_open = connected.to_bits() == TAG_TRUE_F64.to_bits();

    let ok = if channel_open {
        match cp_handle_of(this) {
            Some(handle) => reactor::cp_ipc_send(handle, message),
            None => false,
        }
    } else {
        false
    };

    if let Some(cb) = callback {
        cp_defer_send_callback(cb, ok);
    }

    if ok { TAG_TRUE_F64 } else { TAG_FALSE_F64 }
}

/// Schedule the `send` callback to fire on the next tick (Node delivers it
/// asynchronously). `ok` selects the argument: `null` on success, otherwise an
/// `Error [ERR_IPC_CHANNEL_CLOSED]` (`message: "Channel closed"`). The deferred
/// closure captures the callback in slot 0 and the success flag in slot 1.
pub(crate) fn cp_defer_send_callback(cb: f64, ok: bool) {
    let deferred = js_closure_alloc(
        crate::fn_info!(cp_send_callback_thunk, 0; with_declared(0)),
        2,
    );
    js_closure_set_capture_ptr(deferred, 0, cb.to_bits() as i64);
    let flag = if ok { TAG_TRUE_F64 } else { TAG_FALSE_F64 };
    js_closure_set_capture_ptr(deferred, 1, flag.to_bits() as i64);
    crate::builtins::js_queue_next_tick(deferred as i64);
}

/// Deferred `send` callback body. Slot 0 = the user callback; slot 1 = the
/// success flag. Invokes `callback(null)` on success or `callback(err)` with a
/// Node-shaped `ERR_IPC_CHANNEL_CLOSED` error on failure.
pub(crate) extern "C" fn cp_send_callback_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let cb = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    if crate::fs::extract_closure_ptr(cb).is_null() {
        return cp_undefined();
    }
    let flag = f64::from_bits(js_closure_get_capture_ptr(closure, 1) as u64);
    let ok = flag.to_bits() == TAG_TRUE_F64.to_bits();
    let arg = if ok {
        TAG_NULL_F64
    } else {
        cp_channel_closed_error()
    };
    let args = [arg];
    unsafe {
        js_native_call_value(
            cb,
            crate::closure::plain_call_receiver(),
            args.as_ptr(),
            args.len(),
        )
    };
    cp_undefined()
}

/// Build a Node-shaped `Error [ERR_IPC_CHANNEL_CLOSED]` value (`message:
/// "Channel closed"`, `code: "ERR_IPC_CHANNEL_CLOSED"`).
pub(crate) fn cp_channel_closed_error() -> f64 {
    let msg = js_string_from_bytes(b"Channel closed".as_ptr(), 14);
    crate::node_submodules::register_error_code_pub(msg, "ERR_IPC_CHANNEL_CLOSED");
    let err = crate::error::js_error_new_with_message(msg);
    crate::value::js_nanbox_pointer(err as i64)
}

/// `child.disconnect()` (#1933).
pub(crate) extern "C" fn cp_method_disconnect(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    cp_begin_disconnect(cp_this(_this, closure));
    cp_undefined()
}

/// Node's `target._disconnect`: close this end of the IPC channel and emit
/// `'disconnect'` on the next tick.
pub(super) fn cp_begin_disconnect(child: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let child = scope.root_nanbox_f64(child);
    if let Some(handle) = cp_handle_of(child.get_nanbox_f64()) {
        reactor::cp_ipc_disconnect(handle);
    }
    cp_set_field(child.get_nanbox_f64(), b"connected", TAG_FALSE_F64);
    cp_set_field(child.get_nanbox_f64(), b"channel", TAG_NULL_F64);

    let deferred = js_closure_alloc(
        crate::fn_info!(cp_disconnect_emit_thunk, 0; with_declared(0)),
        1,
    );
    js_closure_set_capture_ptr(deferred, 0, child.get_nanbox_u64() as i64);
    crate::builtins::js_queue_next_tick(deferred as i64);
}

extern "C" fn cp_disconnect_emit_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let child = f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64);
    cp_emit(child, "disconnect", &[]);
    cp_undefined()
}

/// `child.stdin.end([chunk][, encoding][, callback])` — write the optional
/// final chunk, close the pipe so the child sees EOF, then complete the
/// optional callback asynchronously (#1934 / #8512).
#[cfg(not(unix))]
pub(crate) extern "C" fn cp_method_stdin_end(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
    arg2: f64,
    arg3: f64,
) -> f64 {
    let this = cp_this(_this, closure);
    let scope = crate::gc::RuntimeHandleScope::new();
    let callback = match cp_stream_callback(arg2, arg3)
        .or_else(|| (!crate::fs::extract_closure_ptr(chunk).is_null()).then_some(chunk))
    {
        Some(cb) => Some(scope.root_nanbox_f64(cb)),
        None => None,
    };
    let first_end = cp_get_field(this, b"writableEnded").to_bits() != TAG_TRUE_F64.to_bits();
    let handle = cp_handle_of(this);
    let mut close_pending_on = None;
    if let Some(handle) = handle {
        // Optional final data chunk. Skip `undefined`, the `0.0` arg-padding
        // sentinel, and a callback argument (`end(cb)`).
        let bits = chunk.to_bits();
        if !JSValue::from_bits(bits).is_undefined()
            && bits != 0
            && crate::fs::extract_closure_ptr(chunk).is_null()
        {
            crate::validators::refuse_key_chunk(chunk);
            let bytes = cp_value_to_bytes(chunk);
            if !bytes.is_empty() {
                let _ = reactor::cp_live_stdin_write(handle, &bytes, None);
            }
        }
        // #9493: with bytes still queued behind the pipe, the close — and the
        // callback — wait for the drain thread, so the child never sees EOF
        // ahead of data it was sent.
        if !reactor::cp_live_stdin_close(handle) {
            close_pending_on = Some(handle);
        }
    }
    cp_set_field(this, b"writable", TAG_FALSE_F64);
    cp_set_field(this, b"writableEnded", TAG_TRUE_F64);
    if let Some(callback) = callback {
        let queued = close_pending_on.is_some_and(|handle| {
            reactor::cp_live_stdin_queue_callback(handle, callback.get_nanbox_f64().to_bits())
        });
        if !queued {
            cp_defer_stream_callback(callback.get_nanbox_f64());
        }
    }
    // With bytes still queued, the drain completion emits `finish` after the
    // callbacks; otherwise it follows the deferred callbacks on the next turn.
    // A stdin with no live pipe (a failed spawn) never finishes.
    if first_end && handle.is_some() && close_pending_on.is_none() {
        cp_defer_stdin_finish(this);
    }
    this
}

/// Complete a stdin `end()`: set `writableFinished`, emit `finish`, then mark
/// the stream destroyed and closed and emit `close`, as Node's autoDestroy does.
#[cfg(not(unix))]
pub(crate) fn cp_stdin_finish(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if cp_get_field(stream.get_nanbox_f64(), b"writableFinished").to_bits()
        == TAG_TRUE_F64.to_bits()
    {
        return;
    }
    cp_set_field(stream.get_nanbox_f64(), b"writableFinished", TAG_TRUE_F64);
    cp_emit(stream.get_nanbox_f64(), "finish", &[]);
    cp_set_field(stream.get_nanbox_f64(), b"destroyed", TAG_TRUE_F64);
    cp_set_field(stream.get_nanbox_f64(), b"closed", TAG_TRUE_F64);
    cp_emit(stream.get_nanbox_f64(), "close", &[]);
}

#[cfg(not(unix))]
fn cp_defer_stdin_finish(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let deferred = scope.root_raw_mut_ptr(js_closure_alloc(
        crate::fn_info!(cp_stdin_finish_thunk, 0; with_declared(0)),
        1,
    ));
    deferred.with_mut_ptr(|deferred: *mut ClosureHeader| {
        js_closure_set_capture_ptr(deferred, 0, stream.get_nanbox_f64().to_bits() as i64);
    });
    deferred.with_mut_ptr(|deferred: *mut ClosureHeader| {
        crate::timer::schedule_native_immediate(deferred as i64, &[], "PIPEWRAP");
    });
}

#[cfg(not(unix))]
extern "C" fn cp_stdin_finish_thunk(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    cp_stdin_finish(f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64));
    cp_undefined()
}

/// Read the reactor registry key (`__cpHandle`) off a ChildProcess / stdio
/// sub-object, set by `spawn`. `None` when absent (e.g. a buffered child).
pub(crate) fn cp_handle_of(this: f64) -> Option<u64> {
    let h = cp_get_field(this, b"__cpHandle");
    if JSValue::from_bits(h.to_bits()).is_undefined() {
        return None;
    }
    if h.is_finite() && h >= 0.0 {
        Some(h as u64)
    } else {
        None
    }
}
