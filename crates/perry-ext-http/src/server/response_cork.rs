//! node 26.12's message-level cork on a `ServerResponse` (nodejs/node
//! f9175a212c, PR 64987): the cork count and the chunk buffer live on the
//! response state; `uncork()` sends the buffered chunked writes as one chunk.

use perry_ffi::{JsValue, RawClosureHeader};

use crate::server::request::handle_to_pointer_f64;
use crate::server::response::{
    begin_streaming_head, has_write_callbacks, response_state, response_state_mut,
    take_write_callbacks,
};
use crate::server::response_end::{array_addrs, call_program, closure_array};
use crate::server::turnloop_route::{self, RootedConnection};
use crate::server::types::{PTR_MASK, TAG_UNDEFINED};

unsafe extern "C" {
    fn js_buffer_is_encoding(value: f64) -> i32;
}

/// node f9175a212c (`write_`): a string chunk written to a chunked message
/// with an encoding `Buffer.isEncoding` rejects throws `ERR_UNKNOWN_ENCODING`.
/// The head is prepared first (node's `_implicitHeader()`), since the framing
/// decides whether the message is chunked; it stays unsent. An ended or
/// destroyed message answers the write with its own error first (node).
pub(crate) fn throw_unknown_chunked_encoding(handle: i64, chunk: f64, encoding_bits: i64) {
    let encoding = f64::from_bits(encoding_bits as u64);
    if response_state(handle).is_none_or(|sr| sr.writable_ended || sr.destroyed)
        || !crate::is_string_value(chunk)
        || !crate::is_string_value(encoding)
        || unsafe { js_buffer_is_encoding(encoding) } != 0
    {
        return;
    }
    // SAFETY: `encoding` is a NaN-boxed string (checked above).
    let name = unsafe { crate::extract_string_value(encoding) }.unwrap_or_default();
    if name.is_empty() || !begin_streaming_head(handle, true) {
        return;
    }
    let Some((conn, seq)) = response_state(handle).and_then(|sr| sr.turnloop) else {
        return;
    };
    if crate::server::turnloop_route::http1_chunked(
        &conn.root(crate::server::response::response_socket(handle)),
        seq,
    ) == Some(true)
    {
        perry_ffi::throw_with_code(
            &format!("Unknown encoding: {name}"),
            "ERR_UNKNOWN_ENCODING",
            perry_ffi::ErrorKind::TypeError,
        );
    }
}

/// `res.cork()`: node's `this[kCorked]++`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_cork(handle: i64) {
    if let Some(sr) = response_state_mut(handle) {
        sr.corked += 1;
    }
}

/// `res.uncork()`: node's `this[kCorked]--`, then the buffered chunked writes
/// go out as one chunk once the count is zero (node f9175a212c).
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_uncork(handle: i64) {
    let Some(sr) = response_state_mut(handle) else {
        return;
    };
    sr.corked -= 1;
    if sr.corked == 0 {
        flush_chunked_buffer(handle);
    }
}

/// node's `OutgoingMessage.writableLength` (f9175a212c) without the socket
/// term: the buffered body, plus the buffered chunk with its framing and,
/// while it is not sent, the head. node's `socket.writableLength` counts what
/// a synchronous write left unsent; perry's connection queues every write
/// until the loop flushes it, so its queued count is not that number.
pub(crate) fn writable_length(handle: i64) -> usize {
    let Some(sr) = response_state(handle) else {
        return 0;
    };
    let mut len = sr.buffered_body.len();
    if !sr.chunked_buffer.is_empty() {
        len += chunked_buffer_wire_len(sr.chunked_buffer.len());
        if let Some((conn, seq)) = sr.turnloop {
            len += crate::server::turnloop_route::unsent_head_len(
                &conn.root(crate::server::response::response_socket(handle)),
                seq,
            );
        }
    }
    len
}

/// The bytes a buffered chunk adds to node's `writableLength`: the data, its
/// hex length line and the two CRLFs (node f9175a212c).
pub(crate) fn chunked_buffer_wire_len(len: usize) -> usize {
    if len == 0 {
        0
    } else {
        len + format!("{len:x}").len() + 4
    }
}

/// Send the bytes collected while the message was corked as one chunk. A
/// destroyed response drops them, as node's `uncork()` does.
pub(crate) fn flush_chunked_buffer(handle: i64) {
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let Some(sr) = response_state_mut(response_root.get()) else {
        return;
    };
    let bytes = std::mem::take(&mut sr.chunked_buffer);
    if bytes.is_empty() {
        return;
    }
    if sr.destroyed {
        return queue_write_callbacks(response_root.get(), true);
    }
    let Some((conn, seq)) = sr.turnloop else {
        return;
    };
    let conn = conn.root(crate::server::response::response_socket(
        response_root.get(),
    ));
    let _ = send_with_callbacks(response_root.get(), &conn, seq, &bytes);
}

/// Send body bytes of an HTTP/1 response. The queued write callbacks run once
/// the socket took the bytes, and with an error when it is gone.
pub(crate) fn send_with_callbacks(
    handle: i64,
    conn: &RootedConnection,
    seq: u64,
    bytes: &[u8],
) -> Option<bool> {
    if !has_write_callbacks(handle) {
        return turnloop_route::send_body(conn, seq, bytes);
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_addr(handle);
    let mut armed = false;
    let mut notify = || {
        armed = true;
        write_callbacks_job(owner.get(), false)
    };
    let sent = turnloop_route::send_body_notified(conn, seq, bytes, Some(&mut notify));
    if !armed {
        queue_write_callbacks(owner.get(), sent.is_none());
    }
    sent
}

/// Run the queued write callbacks on the next tick: nothing of theirs is on its
/// way to the socket. Until then they stay with the response, so that a later
/// write or `end()` takes them along, ahead of its own callback.
pub(crate) fn queue_write_callbacks(handle: i64, destroyed: bool) {
    if !has_write_callbacks(handle) {
        return;
    }
    let job = if destroyed {
        write_callbacks_job(handle, destroyed)
    } else {
        let scope = perry_ffi::TransientRootScope::enter();
        let owner = scope.root_nanbox(handle_to_pointer_f64(handle));
        let info = perry_ffi::js_function_info!(write_callbacks_tick, 0);
        let tick = perry_ffi::alloc_closure(info, 1);
        // SAFETY: the fresh closure has one capture slot; nothing allocates here.
        unsafe { perry_ffi::set_closure_capture_f64(tick, 0, owner.get()) };
        f64::from_bits(JsValue::from_object_ptr(tick).bits())
    };
    unsafe { js_queue_next_tick((job.to_bits() & PTR_MASK) as i64) };
}

extern "C" fn write_callbacks_tick(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the closure was allocated with one capture slot.
    let owner = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    let handle = (owner.to_bits() & PTR_MASK) as i64;
    // Bytes that were corked since then carry the callbacks.
    if response_state(handle).is_none_or(|sr| sr.chunked_buffer.is_empty())
        && !crate::server::http2_server::server_stream::hold_write_callbacks(handle)
    {
        let callbacks = scope.root_addrs(&take_write_callbacks(handle));
        call_in_order(&callbacks, f64::from_bits(JsValue::NULL.bits()));
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// A throw is an uncaught exception and skips the rest, as in Node.
fn call_in_order(callbacks: &[perry_ffi::TransientRootedAddr], error: f64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let _ = callbacks
        .iter()
        .all(|callback| call_program(undefined, callback.get(), || [error.get()]));
}

/// Take the queued write callbacks into one closure that runs them.
fn write_callbacks_job(handle: i64, destroyed: bool) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let callbacks = scope.root_addrs(&take_write_callbacks(handle));
    let callbacks = closure_array(&scope, &callbacks);
    let job = perry_ffi::alloc_closure(perry_ffi::js_function_info!(run_write_callbacks, 1), 2);
    // SAFETY: the fresh closure has two capture slots; nothing allocates here.
    unsafe {
        perry_ffi::set_closure_capture_f64(job, 0, callbacks.get());
        perry_ffi::set_closure_capture_f64(job, 1, f64::from(u8::from(destroyed)));
    }
    f64::from_bits(JsValue::from_object_ptr(job).bits())
}

extern "C" fn run_write_callbacks(
    closure: *const RawClosureHeader,
    _: perry_ffi::JsThis,
    error: f64,
) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the closure was allocated with two capture slots.
    let (callbacks, destroyed) = unsafe {
        (
            perry_ffi::closure_capture_f64(closure, 0),
            perry_ffi::closure_capture_f64(closure, 1) != 0.0,
        )
    };
    let callbacks = scope.root_addrs(&array_addrs(callbacks));
    let error = if destroyed {
        write_after_destroy()
    } else if JsValue::from_bits(error.to_bits()).is_pointer() {
        error
    } else {
        f64::from_bits(JsValue::NULL.bits())
    };
    call_in_order(&callbacks, error);
    f64::from_bits(TAG_UNDEFINED)
}

/// Queue what node's `emitErrorNt` does for a `write()` after `end()`.
pub(crate) fn queue_write_after_end(handle: i64, callback: i64, compat: bool) {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(handle_to_pointer_f64(handle));
    let callback = match callback {
        0 => f64::from_bits(TAG_UNDEFINED),
        callback => f64::from_bits(JsValue::from_object_ptr(callback as *mut u8).bits()),
    };
    let callback = scope.root_nanbox(callback);
    let tick = perry_ffi::alloc_closure(perry_ffi::js_function_info!(write_after_end_tick, 0), 3);
    // SAFETY: the fresh closure has three capture slots; nothing allocates here.
    unsafe {
        perry_ffi::set_closure_capture_f64(tick, 0, owner.get());
        perry_ffi::set_closure_capture_f64(tick, 1, callback.get());
        perry_ffi::set_closure_capture_f64(tick, 2, f64::from(u8::from(compat)));
        js_queue_next_tick(tick as i64);
    }
}

extern "C" fn write_after_end_tick(closure: *const RawClosureHeader, _: perry_ffi::JsThis) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the closure was allocated with three capture slots.
    let [owner, callback, compat] =
        [0, 1, 2].map(|i| unsafe { perry_ffi::closure_capture_f64(closure, i) });
    let [owner, callback] = [owner, callback].map(|value| scope.root_nanbox(value));
    let error = perry_ffi::error_value_with_code(
        "write after end",
        "ERR_STREAM_WRITE_AFTER_END",
        perry_ffi::ErrorKind::Error,
    );
    let error = scope.root_nanbox(f64::from_bits(error.bits()));
    perry_ffi::call_destroy_callback(callback.get(), false, error.get());
    let handle = (owner.get().to_bits() & PTR_MASK) as i64;
    if compat == 0.0 && !super::response_destroyed(handle) {
        let event = f64::from_bits(
            JsValue::from_string_ptr(perry_ffi::alloc_string("error").as_raw()).bits(),
        );
        // SAFETY: the response is rooted, and nothing allocates before the call.
        unsafe { perry_ffi::runtime_call(owner.get(), b"emit", &[event, error.get()]) };
    }
    f64::from_bits(TAG_UNDEFINED)
}

fn write_after_destroy() -> f64 {
    let error = perry_ffi::error_value_with_code(
        "Cannot call write after a stream was destroyed",
        "ERR_STREAM_DESTROYED",
        perry_ffi::ErrorKind::Error,
    );
    f64::from_bits(error.bits())
}

unsafe extern "C" {
    fn js_queue_next_tick(callback: i64);
}

/// node's `process.nextTick(connectionCorkNT, msg)`.
pub(crate) fn queue_connection_cork_tick(handle: i64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_nanbox(handle_to_pointer_f64(handle));
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(connection_cork_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        1,
    ) as i64);
    // SAFETY: the rooted closure has one traced capture slot; the response
    // value is reloaded from its root after the allocation.
    unsafe {
        perry_ffi::set_closure_capture_f64(job.get() as *mut RawClosureHeader, 0, response.get());
        js_queue_next_tick(job.get());
    }
}

/// node's `connectionCorkNT(msg)`: `if (msg[kCorked]) msg.uncork()`.
unsafe extern "C" fn connection_cork_tick(
    closure: *const RawClosureHeader,
    _: perry_ffi::JsThis,
) -> f64 {
    unsafe {
        let handle = (perry_ffi::closure_capture_f64(closure, 0).to_bits() & PTR_MASK) as i64;
        if response_state(handle).is_some_and(|sr| sr.corked != 0) {
            js_node_http_res_uncork(handle);
        }
        f64::from_bits(TAG_UNDEFINED)
    }
}
