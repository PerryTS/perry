//! `res.end()` — the tail of a server response: flush, then run the queued
//! write callbacks, the end callback and the `'finish'` / `'close'` listeners
//! in Node's order.
//!
//! Split out of `response.rs` (which sits at the 2,000-line lint gate) when
//! #8163 gave this family its rooting discipline. The four entry points share
//! `EndTail`, which parks every snapshot the sequence consumes in the
//! runtime's transient-root stack before any of it crosses a JS call.

use perry_ffi::{ArrayHeader, JsThis, JsValue, RawClosureHeader};

use crate::client_outgoing::{callback_from_bits, pick_trailing_callback};
use crate::server::http2_server::emit;
use crate::server::request::handle_to_pointer_f64;
use crate::server::response::{
    EndOf, EndOutcome, ServerResponse, checked_chunk, finalize_buffered_end,
    response_event_listeners, socket_write, take_write_callbacks,
};
use crate::server::turnloop_serve::wire::{self, Framing};
use crate::server::types::{PTR_MASK, TAG_UNDEFINED, jsvalue_to_body_bytes};

/// `res.end([chunk][, encoding][, callback])` — the full Node surface routed
/// from the static native dispatch table. Handles the `end(cb)` form (callback
/// in the first slot) as well as `end(chunk[, encoding][, callback])`. Queued
/// write callbacks fire first (in order), then the end callback, then the
/// `'finish'`/`'close'` listeners — Node's ordering where `'finish'` never
/// precedes the end callback (#4909).
///
/// # Safety
/// FFI entry; `handle` must be a live `ServerResponse` handle (or absent).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_end_full(handle: i64, chunk: f64, arg2: i64, arg3: i64) {
    unsafe {
        let response_scope = perry_ffi::TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        // `end(cb)` passes the callback as the first arg; otherwise it trails.
        let first_cb = callback_from_bits(chunk.to_bits() as i64);
        let (real_chunk, callback) = if first_cb != 0 {
            (f64::from_bits(TAG_UNDEFINED), first_cb)
        } else {
            (chunk, pick_trailing_callback(arg2, arg3))
        };
        let callback = response_scope.root_addr(callback);
        let encoding = f64::from_bits(arg2 as u64);
        if super::response_lean::end(response_root.get(), real_chunk, encoding, callback.get()) {
            return;
        }
        let real_chunk = checked_chunk(response_root.get(), real_chunk, encoding, true);
        let callback = callback.get();

        let is_standalone = super::response::response_state(response_root.get())
            .map(|sr| sr.standalone)
            .unwrap_or(false);
        if is_standalone {
            // standalone_end already runs write cbs → end cb → listeners in order.
            standalone_end(response_root.get(), real_chunk, callback);
            return;
        }

        let has_chunk = super::response_payload::truthy(real_chunk);
        // `None`: this response already ended, so this call finishes nothing.
        let (finished, finish_listeners, close_listeners) =
            match finalize_buffered_end(response_root.get(), real_chunk, callback) {
                Some(EndOutcome::Deferred) => return,
                Some(EndOutcome::Immediate { finish, close }) => (true, finish, close),
                None if end_again(response_root.get(), has_chunk, callback) => return,
                None => (false, Vec::new(), Vec::new()),
            };
        let write_cbs = super::response::take_write_callbacks(response_root.get());
        // #8163: every snapshot crosses the JS calls below — root them all first.
        let scope = perry_ffi::TransientRootScope::enter();
        let tail = EndTail::root(
            &scope,
            response_root.get(),
            &write_cbs,
            callback,
            &finish_listeners,
            &close_listeners,
        );
        // node's `onFinish`: queued write callbacks, the end callbacks
        // (`flushEndCallbacks`), then `'finish'`, then `'close'`.
        if finished {
            tail.run();
        } else {
            tail.run_queued();
        }
    }
}

/// `res.end(chunk?)` — append final chunk + hand the response to the
/// connection's encoder + fire `'finish'` and `'close'` listeners.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http_res_end(handle: i64, chunk: f64) {
    if super::response_lean::end(handle, chunk, f64::from_bits(TAG_UNDEFINED), 0) {
        return;
    }
    let response_scope = perry_ffi::TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    if super::response::response_state(response_root.get()).is_some_and(|sr| sr.standalone) {
        unsafe { standalone_end(response_root.get(), chunk, 0) };
        return;
    }
    if let Some(EndOutcome::Immediate {
        finish: finish_listeners,
        close: close_listeners,
    }) = finalize_buffered_end(response_root.get(), chunk, 0)
    {
        // #8163: the `'close'` snapshot crosses the `'finish'` emits.
        let scope = perry_ffi::TransientRootScope::enter();
        let tail = EndTail::root(
            &scope,
            response_root.get(),
            &[],
            0,
            &finish_listeners,
            &close_listeners,
        );
        tail.run();
    }
}

/// `res.end([chunk][, callback])` — callback-aware variant. Standalone
/// responses flush through the assigned socket; everything else goes to the
/// connection's encoder. Queued write callbacks run first, in
/// order, then the end callback (#4904).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_res_end_with_cb(handle: i64, chunk: f64, callback: i64) {
    unsafe {
        if super::response_lean::end(handle, chunk, f64::from_bits(TAG_UNDEFINED), callback) {
            return;
        }
        let callback_scope = perry_ffi::TransientRootScope::enter();
        let callback_root = callback_scope.root_addr(callback);
        let response_scope = perry_ffi::TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        let is_standalone = super::response::response_state(response_root.get())
            .map(|sr| sr.standalone)
            .unwrap_or(false);
        if is_standalone {
            standalone_end(response_root.get(), chunk, callback_root.get());
            return;
        }
        // #4909 — Node's flush ordering, matching `js_node_http_res_end_full`:
        // queued write callbacks → end callback → `'finish'` → `'close'` (node's
        // `onFinish` flushes the end callbacks before it emits).
        let has_chunk = super::response_payload::truthy(chunk);
        let (finished, finish_listeners, close_listeners) =
            match finalize_buffered_end(response_root.get(), chunk, callback_root.get()) {
                Some(EndOutcome::Deferred) => return,
                Some(EndOutcome::Immediate { finish, close }) => (true, finish, close),
                None if end_again(response_root.get(), has_chunk, callback_root.get()) => return,
                None => (false, Vec::new(), Vec::new()),
            };
        let write_cbs = super::response::take_write_callbacks(response_root.get());
        // #8163: every snapshot crosses the JS calls below — root them all first.
        let scope = perry_ffi::TransientRootScope::enter();
        let tail = EndTail::root(
            &scope,
            response_root.get(),
            &write_cbs,
            callback_root.get(),
            &finish_listeners,
            &close_listeners,
        );
        if finished {
            tail.run();
        } else {
            tail.run_queued();
        }
    }
}

/// Flush a standalone response: serialize the head + buffered body and
/// write them through the assigned socket's JS `write` method — one write
/// for head+body, then the zero-length finish chunk Node's corked flush
/// emits. The body is suppressed for HEAD requests.
unsafe fn standalone_end(handle: i64, chunk: f64, callback: i64) {
    unsafe {
        let callback_scope = perry_ffi::TransientRootScope::enter();
        let callback_root = callback_scope.root_addr(callback);
        let response_scope = perry_ffi::TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        let v = JsValue::from_bits(chunk.to_bits());
        let final_chunk = if v.is_undefined() || v.is_null() {
            None
        } else {
            jsvalue_to_body_bytes(chunk)
        };

        let heap = super::response_payload::is_response(response_root.get());
        if heap {
            // node's `end`: an implicit `writeHead(this.statusCode)` when no head
            // was written, reading the fields a program may have set.
            let committed = match super::response::response_state(response_root.get()) {
                Some(sr) if !sr.writable_ended => sr.header_committed,
                _ => return,
            };
            if committed {
                // The committed head already fixes status and date. Node end()
                // only consults the current strictContentLength option here.
                let strict =
                    super::response_payload::field(response_root.get(), b"strictContentLength")
                        .is_some_and(super::response_payload::truthy);
                if let Some(sr) = super::response::response_state_mut(response_root.get()) {
                    sr.strict_content_length = strict;
                }
            } else {
                super::response::heap_implicit_head(response_root.get(), Some(chunk));
            }
        }
        let original_headers =
            super::response::header_values::take_wire_headers(response_root.get());
        let has_explicit_length = original_headers.iter().any(|(n, _)| {
            n.eq_ignore_ascii_case("content-length") || n.eq_ignore_ascii_case("transfer-encoding")
        });
        let payload;
        let head_len;
        let mut content_length = None;
        {
            let sr = match super::response::response_state_mut(response_root.get()) {
                Some(s) => s,
                None => return,
            };
            if sr.writable_ended {
                return;
            }
            if let Some(c) = final_chunk {
                sr.buffered_body.extend_from_slice(&c);
            }
            sr.headers_sent = true;
            sr.writable_ended = true;
            let auto_content_length = !has_explicit_length && sr.ensure_content_length();
            let body = std::mem::take(&mut sr.buffered_body);
            let mut headers = original_headers;
            if auto_content_length {
                headers.push(("Content-Length".into(), body.len().to_string()));
            }
            let framing = wire::framing_for(
                &headers,
                sr.status_code,
                sr.standalone_req_method.as_deref().unwrap_or("GET"),
                1,
                None,
                false,
            );
            wire::align_headers(&mut headers, framing, auto_content_length);
            let head = match wire::encode_head(
                sr.status_code,
                sr.status_message.as_deref(),
                &headers,
                framing,
            ) {
                Ok(head) => head,
                Err(message) => {
                    perry_ffi::throw_with_code(
                        &message,
                        "ERR_HTTP_INVALID_HEADER_VALUE",
                        perry_ffi::ErrorKind::TypeError,
                    );
                }
            };
            let mut bytes = head.bytes;
            head_len = bytes.len();
            if auto_content_length {
                content_length = Some(body.len());
            }
            if matches!(framing, Framing::Sized(_)) {
                // Preserve the standalone response's existing permissive writes:
                // Content-Length is framing metadata, not an implicit strict
                // length check that may discard the caller's final chunk.
                bytes.extend_from_slice(&body);
            } else if let Some(mut encoder) = head.encoder {
                if !body.is_empty() {
                    let _ = encoder.body(&body, &mut bytes);
                }
                let trailers = sr
                    .snapshot_trailers()
                    .into_iter()
                    .map(|(name, value)| turnloop_http::http1::Header {
                        name,
                        value: value.into_bytes(),
                    })
                    .collect::<Vec<_>>();
                let _ = encoder.finish(&trailers, &mut bytes);
            } else if framing != Framing::NoBody {
                bytes.extend_from_slice(&body);
            }
            payload = bytes;
            sr.writable_finished = true;
        }
        if heap {
            // node's `_storeHeader` / `_send` / `end` fields, then the flush: the
            // response finishes when the socket has taken the last chunk (never
            // without one, as in node).
            let h = response_root.get();
            if super::response::response_state(h).is_some_and(|s| !s.header_committed) {
                super::response_payload::set_header_text(h, &payload[..head_len]);
            }
            if let Some(n) = content_length {
                super::response_payload::set_content_length(h, n as f64);
            }
            super::response_payload::mark_ended(h);
            let scope = perry_ffi::TransientRootScope::enter();
            let socket = scope.root_nanbox(super::response::response_socket(h));
            let write_cbs =
                scope.root_addrs(&super::response::take_write_callbacks(response_root.get()));
            super::response_payload::close(response_root.get());
            if JsValue::from_bits(socket.get().to_bits()).is_pointer() {
                socket_write(socket.get(), &payload);
                super::response_payload::finish_on_flush(
                    response_root.get(),
                    socket.get(),
                    &EndTail::current(&write_cbs),
                    callback_root.get(),
                );
            }
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let end_callback = scope.root_addr(callback_root.get());
        let socket = scope.root_nanbox(super::response::response_socket(response_root.get()));
        let write_cbs =
            scope.root_addrs(&super::response::take_write_callbacks(response_root.get()));
        let finish = scope.root_addrs(&response_event_listeners(response_root.get(), "finish"));
        let close = scope.root_addrs(&response_event_listeners(response_root.get(), "close"));
        let tail = EndTail::root(
            &scope,
            0,
            &EndTail::current(&write_cbs),
            end_callback.get(),
            &EndTail::current(&finish),
            &EndTail::current(&close),
        );
        if !JsValue::from_bits(socket.get().to_bits()).is_undefined() {
            socket_write(socket.get(), &payload);
            socket_write(socket.get(), b"");
        }
        tail.run();
    }
}

/// The `res.end()` tail — queued write callbacks, the end callback, and the
/// `'finish'` / `'close'` listeners — with every snapshot ROOTED for the whole
/// sequence (#8163).
///
/// The listener vectors are taken OUT of the `ServerResponse` handle
/// (`take_event_listeners`), the write callbacks are `mem::take`n, and the end
/// callback is a raw argument: from that moment the registered mutable-root
/// scanner (`scan_http_server_roots`) no longer sees any of them. Each of the
/// four steps runs JS and can therefore trigger a moving collection, so a plain
/// `Vec<i64>` snapshot used AFTER an earlier step is a pre-move address.
/// Rooting inside `emit` alone is not enough — it roots
/// what it is *handed*, which could already be a stale snapshot.
///
/// Every address lives in the runtime's transient-root stack (marked AND
/// rewritten on evacuation) and is re-read at each use. The caller decides the
/// order — the buffered path fires the end callback *after* `'finish'` (Node
/// registers `end(cb)` as a `'finish'` listener behind the existing ones,
/// #4909), the standalone path fires it before.
struct EndTail<'a> {
    _scope: &'a perry_ffi::TransientRootScope,
    /// A heap response emits its own events through its `emit` (node's
    /// `this.emit('finish')`); a legacy one fires the snapshot lists.
    owner: perry_ffi::TransientRootedAddr,
    write_cbs: Vec<perry_ffi::TransientRootedAddr>,
    /// Of each `end()`.
    end_cbs: Vec<perry_ffi::TransientRootedAddr>,
    finish: Vec<perry_ffi::TransientRootedAddr>,
    close: Vec<perry_ffi::TransientRootedAddr>,
    /// The listeners were not taken: they are read when the event comes.
    held: bool,
}

impl<'a> EndTail<'a> {
    /// Root every snapshot. Must be called before ANY of them crosses a JS
    /// call — i.e. immediately after they are taken out of the handle.
    fn root(
        scope: &'a perry_ffi::TransientRootScope,
        owner: i64,
        write_cbs: &[i64],
        callback: i64,
        finish: &[i64],
        close: &[i64],
    ) -> Self {
        Self {
            _scope: scope,
            owner: scope.root_addr(owner),
            write_cbs: scope.root_addrs(write_cbs),
            end_cbs: vec![scope.root_addr(callback)],
            finish: scope.root_addrs(finish),
            close: scope.root_addrs(close),
            held: false,
        }
    }

    /// The tail of an HTTP/2 response that was held back.
    fn held(scope: &'a perry_ffi::TransientRootScope, owner: i64, end_cbs: &[i64]) -> Self {
        Self {
            held: true,
            end_cbs: scope.root_addrs(end_cbs),
            ..Self::root(scope, owner, &take_write_callbacks(owner), 0, &[], &[])
        }
    }

    /// node's `onFinish` and what follows it, for every response: the queued
    /// write callbacks, the end callbacks (`flushEndCallbacks`), `'finish'`
    /// and `'close'`.
    fn run(&self) {
        if self.run_callbacks() || self.is_h2() {
            self.run_close();
        }
    }

    /// Whether the tail goes on: in Node a throw ends an HTTP/1 one there, with
    /// no `'finish'` and no `'close'`.
    fn run_callbacks(&self) -> bool {
        self.mark_finished();
        self.run_queued()
    }

    /// The queued write callbacks, then the end callbacks; whether the tail
    /// goes on. A throw skips the rest, except that Node runs each write
    /// callback of HTTP/2 on its own.
    fn run_queued(&self) -> bool {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let null = f64::from_bits(JsValue::NULL.bits());
        for cb in &self.write_cbs {
            if !call_program(undefined, cb.get(), || [null]) && !self.is_h2() {
                return false;
            }
        }
        let compat = self.is_h2();
        self.end_cbs.iter().all(|cb| {
            if compat {
                call_program(undefined, cb.get(), || [])
            } else {
                call_program(undefined, cb.get(), || [null])
            }
        })
    }

    /// An HTTP/2 response is the one that is still a handle.
    fn is_h2(&self) -> bool {
        let owner = self.owner.get();
        owner != 0 && !super::response_payload::is_response(owner)
    }

    /// The compat layer of HTTP/2 closes the request first, from the stream's
    /// `'close'`. A stream that the program asks for from this tail or after it
    /// comes here too, and the pair closes once.
    fn run_close(&self) {
        if self.is_h2() {
            let owner = self.owner.get();
            let response = perry_ffi::get_handle_mut::<ServerResponse>(owner);
            if response.is_none_or(|sr| std::mem::replace(&mut sr.pair_closed, true)) {
                return;
            }
            let request = super::response::req_handle_of(owner);
            crate::server::request::close_incoming_message(request);
        }
        self.emit_finish();
        self.emit_close();
    }

    /// node's `onFinish` sets `kWritableFinished` before its callbacks run.
    fn mark_finished(&self) {
        let owner = self.owner.get();
        if owner != 0 && super::response_payload::is_response(owner) {
            super::response_payload::set(
                owner,
                super::response_payload::Key::WritableFinished,
                f64::from_bits(super::types::TAG_TRUE),
            );
        }
    }

    fn run_end_callback_with(&self, error: f64) -> bool {
        let undefined = f64::from_bits(TAG_UNDEFINED);
        self.end_cbs
            .iter()
            .all(|cb| call_program(undefined, cb.get(), || [error]))
    }

    fn emit_finish(&self) {
        self.emit("finish", &self.finish);
    }

    fn emit_close(&self) {
        self.emit("close", &self.close);
        let owner = self.owner.get();
        if owner != 0 && super::response_payload::is_response(owner) {
            // Node ends and destroys the request once its response closed.
            if let Some(req) = super::response_payload::field(owner, b"req") {
                crate::server::request::end_server_request(req);
            }
        }
    }

    fn emit(&self, event: &str, listeners: &[perry_ffi::TransientRootedAddr]) {
        let owner = self.owner.get();
        if owner != 0 && super::response_payload::is_response(owner) {
            if event == "close" {
                super::response_payload::emit_close(owner);
            } else if event == "finish" {
                super::response_payload::emit_finish(owner);
            } else {
                super::response_payload::emit(owner, event);
            }
            return;
        }
        let this = match owner {
            0 => f64::from_bits(TAG_UNDEFINED),
            owner => handle_to_pointer_f64(owner),
        };
        if self.held {
            emit(this, &response_event_listeners(owner, event), || []);
        } else {
            emit(this, &Self::current(listeners), || []);
        }
    }

    /// The post-collection addresses, read at the moment of use.
    fn current(rooted: &[perry_ffi::TransientRootedAddr]) -> Vec<i64> {
        rooted.iter().map(|cb| cb.get()).collect()
    }
}

/// `end([chunk][, callback])` of a response that already ended; whether `handle`
/// is one. For HTTP/2, Node runs `callback` on the next tick, which comes after the first
/// `end()`'s own only when that had nothing to send.
fn end_again(handle: i64, has_chunk: bool, callback: i64) -> bool {
    let state = super::response::response_state_mut(handle);
    if state.is_none() && !super::response_payload::is_response(handle) {
        return false;
    }
    if !state.is_some_and(|sr| sr.http2_compat) {
        if !has_chunk {
            end_again_h1(handle, callback);
        } else if !super::response::response_destroyed(handle) {
            super::response_cork::queue_write_after_end(handle, callback, false);
        }
        return true;
    }
    let Some(sr) = perry_ffi::get_handle_mut::<ServerResponse>(handle) else {
        return true;
    };
    match &mut sr.held_end {
        _ if callback == 0 => {}
        Some(end_cbs) if !sr.held_data => end_cbs.push((EndOf::Again, callback)),
        _ => unsafe { js_queue_next_tick(callback) },
    }
    true
}

/// A later `end(callback)` of an HTTP/1 response: `callback` runs behind that of
/// the first one, and gets an error when the response finished before.
fn end_again_h1(handle: i64, callback: i64) {
    if callback == 0 {
        return;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_nanbox(handle_to_pointer_f64(handle));
    let callback = scope.root_addr(callback);
    if super::response::js_node_http_res_writable_finished(handle) != 0 {
        let error = perry_ffi::error_value_with_code(
            "Cannot call end after a stream was finished",
            "ERR_STREAM_ALREADY_FINISHED",
            perry_ffi::ErrorKind::Error,
        );
        let undefined = f64::from_bits(TAG_UNDEFINED);
        call_program(undefined, callback.get(), || [f64::from_bits(error.bits())]);
        return;
    }
    let job = perry_ffi::alloc_closure(perry_ffi::js_function_info!(call_with_null, 0), 1);
    let callback = f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut u8).bits());
    // SAFETY: the fresh closure has one capture slot; nothing allocates here.
    unsafe { perry_ffi::set_closure_capture_f64(job, 0, callback) };
    let job = scope.root_nanbox(f64::from_bits(JsValue::from_object_ptr(job).bits()));
    let event =
        f64::from_bits(JsValue::from_string_ptr(perry_ffi::alloc_string("finish").as_raw()).bits());
    // SAFETY: the rooted response, and values read after the last allocation.
    unsafe { perry_ffi::runtime_call(response.get(), b"once", &[event, job.get()]) };
}

extern "C" fn call_with_null(closure: *const RawClosureHeader, _this: JsThis) -> f64 {
    // SAFETY: the closure was allocated with one capture slot.
    let callback = unsafe { perry_ffi::closure_capture_f64(closure, 0) };
    let null = f64::from_bits(JsValue::NULL.bits());
    perry_ffi::call_destroy_callback(callback, false, null);
    f64::from_bits(TAG_UNDEFINED)
}

/// Until [`run_held_tail`], ending `handle` leaves its tail for that call.
pub(crate) fn hold_tail(handle: i64) {
    if let Some(sr) = perry_ffi::get_handle_mut::<ServerResponse>(handle) {
        sr.hold_tail = true;
    }
}

pub(crate) fn tail_is_held(handle: i64) -> bool {
    perry_ffi::get_handle::<ServerResponse>(handle).is_some_and(|sr| sr.hold_tail)
}

/// Run the tail of a response that ended since [`hold_tail`]. An
/// `Http2Stream` runs its own.
pub(crate) fn run_held_tail(handle: i64) {
    let Some(sr) = perry_ffi::get_handle_mut::<ServerResponse>(handle) else {
        return;
    };
    sr.hold_tail = false;
    if sr.h2_stream == 0 && sr.held_end.is_some() {
        run_held_callbacks(handle);
        run_held_close(handle);
    }
}

/// The first half of a held tail: the write callbacks and the end callbacks.
/// Whether those of `end()` returned.
pub(crate) fn run_held_callbacks(handle: i64) -> bool {
    let Some(sr) = perry_ffi::get_handle_mut::<ServerResponse>(handle) else {
        return true;
    };
    let end_cbs = sr.held_end.replace(Vec::new()).unwrap_or_default();
    let stream = sr.h2_stream;
    let scope = perry_ffi::TransientRootScope::enter();
    if stream == 0 {
        let end_cbs: Vec<i64> = end_cbs.iter().map(|(_, callback)| *callback).collect();
        return EndTail::held(&scope, handle, &end_cbs).run_queued();
    }
    let end_cbs = EndCallbacks::root(&scope, &end_cbs);
    EndTail::held(&scope, handle, &[]).run_queued();
    end_cbs.run(stream)
}

/// The callbacks that `end()` of an `Http2Stream` and of its response left.
struct EndCallbacks {
    callbacks: Vec<(EndOf, perry_ffi::TransientRootedAddr)>,
    /// Node calls those of the stream as the elements of this array.
    of_stream: perry_ffi::TransientRootedNanbox,
}

impl EndCallbacks {
    fn root(scope: &perry_ffi::TransientRootScope, held: &[(EndOf, i64)]) -> Self {
        let of_stream = held.iter().filter(|(of, _)| *of == EndOf::Stream);
        let of_stream: Vec<i64> = of_stream.map(|(_, callback)| *callback).collect();
        let of_stream = scope.root_addrs(&of_stream);
        let root = |&(of, callback): &(EndOf, i64)| (of, scope.root_addr(callback));
        let callbacks = held.iter().map(root).collect();
        let of_stream = closure_array(scope, &of_stream);
        Self {
            callbacks,
            of_stream,
        }
    }

    /// Whether all returned: a throw skips the rest.
    fn run(&self, stream: i64) -> bool {
        let null = f64::from_bits(JsValue::NULL.bits());
        self.callbacks.iter().all(|(of, callback)| match of {
            EndOf::Stream => call_program(self.of_stream.get(), callback.get(), || [null]),
            EndOf::Response => {
                let stream = crate::server::http2_server::object::value(stream);
                call_program(stream, callback.get(), || [])
            }
            EndOf::Again => call_program(f64::from_bits(TAG_UNDEFINED), callback.get(), || []),
        })
    }

    /// The stream was destroyed first. The callback of its response waits for
    /// `'finish'` in Node, which does not come.
    fn fail(&self, error: impl Fn() -> f64) {
        for (of, callback) in &self.callbacks {
            match of {
                EndOf::Stream => {
                    call_program(self.of_stream.get(), callback.get(), || [error()]);
                }
                EndOf::Response => {}
                EndOf::Again => {
                    call_program(f64::from_bits(TAG_UNDEFINED), callback.get(), || []);
                }
            }
        }
    }
}

/// The second half: the pair closes.
pub(crate) fn run_held_close(handle: i64) {
    let sr = perry_ffi::get_handle_mut::<ServerResponse>(handle);
    if sr.is_some_and(|sr| sr.held_end.take().is_some()) {
        close_pair(handle);
    }
}

pub(crate) fn close_pair(handle: i64) {
    let scope = perry_ffi::TransientRootScope::enter();
    EndTail::held(&scope, handle, &[]).run_close();
}

/// An `Http2Stream` closed before its response ended: nothing more is sent.
pub(crate) fn abandon(handle: i64) {
    let sr = perry_ffi::get_handle_mut::<ServerResponse>(handle);
    if let Some(sr) = sr.filter(|sr| !sr.writable_ended) {
        sr.destroyed = true;
        sr.held_end = Some(Vec::new());
    }
}

/// An `Http2Stream` was destroyed before the transport had its data: the
/// callbacks still queued get `error`. Node's first one is of the write under
/// way, which has no error of its own.
pub(crate) fn fail(handle: i64, error: Option<f64>) {
    abandon(handle);
    let Some(sr) = perry_ffi::get_handle_mut::<ServerResponse>(handle) else {
        return;
    };
    sr.writable_finished = false;
    let end_cbs = sr.held_end.replace(Vec::new()).unwrap_or_default();
    let scope = perry_ffi::TransientRootScope::enter();
    let given = error.is_some();
    let error = error.map(|error| scope.root_nanbox(error));
    let end_cbs = EndCallbacks::root(&scope, &end_cbs);
    let write_cbs = scope.root_addrs(&take_write_callbacks(handle));
    let error = |method: &str| match &error {
        Some(error) => error.get(),
        None => {
            let message = format!("Cannot call {method} after a stream was destroyed");
            let kind = perry_ffi::ErrorKind::Error;
            let error = perry_ffi::error_value_with_code(&message, "ERR_STREAM_DESTROYED", kind);
            f64::from_bits(error.bits())
        }
    };
    let undefined = f64::from_bits(TAG_UNDEFINED);
    for (index, callback) in write_cbs.iter().enumerate() {
        call_program(undefined, callback.get(), || {
            [match index {
                0 if !given => f64::from_bits(JsValue::NULL.bits()),
                _ => error("write"),
            }]
        });
    }
    end_cbs.fail(|| error("end"));
}

/// The callback an HTTP/1.1 `res.end()` registers on its final socket write:
/// it carries the tail the response still owes, which runs once the bytes
/// have reached the OS (Node's `'finish'`).
pub(crate) fn flush_callback(handle: i64, end_callback: i64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let owner = scope.root_nanbox(if super::response_payload::is_response(handle) {
        crate::server::request::handle_to_pointer_f64(handle)
    } else {
        f64::from_bits(TAG_UNDEFINED)
    });
    let write_cbs = scope.root_addrs(&take_write_callbacks(handle));
    let finish = scope.root_addrs(&response_event_listeners(handle, "finish"));
    let close = scope.root_addrs(&response_event_listeners(handle, "close"));
    let end_callback = scope.root_addr(end_callback);
    let closure = scope
        .root_addr(
            perry_ffi::alloc_closure(perry_ffi::js_function_info!(tail_after_flush, 1), 5) as i64,
        );
    let captures = [
        closure_array(&scope, &write_cbs),
        closure_value(&scope, &end_callback),
        closure_array(&scope, &finish),
        closure_array(&scope, &close),
        owner,
    ];
    for (index, capture) in captures.iter().enumerate() {
        // SAFETY: the closure was allocated with five capture slots and is rooted.
        unsafe {
            perry_ffi::set_closure_capture_f64(
                closure.get() as *mut RawClosureHeader,
                index as u32,
                capture.get(),
            )
        };
    }
    f64::from_bits(JsValue::from_object_ptr(closure.get() as *mut RawClosureHeader).bits())
}

/// [`flush_callback`] of a response whose object is its only state: the
/// response and the end callback are all the tail needs.
pub(crate) fn lean_flush_callback(response: f64, end_callback: i64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    let response = scope.root_nanbox(response);
    let end_callback = scope.root_addr(end_callback);
    let closure = perry_ffi::alloc_closure(perry_ffi::js_function_info!(lean_tail, 1), 2);
    let callback = if end_callback.get() == 0 {
        TAG_UNDEFINED
    } else {
        JsValue::from_object_ptr(end_callback.get() as *mut RawClosureHeader).bits()
    };
    // SAFETY: the fresh closure has two capture slots; nothing allocates here.
    unsafe {
        perry_ffi::set_closure_capture_f64(closure, 0, response.get());
        perry_ffi::set_closure_capture_f64(closure, 1, f64::from_bits(callback));
    }
    f64::from_bits(JsValue::from_object_ptr(closure).bits())
}

extern "C" fn lean_tail(closure: *const RawClosureHeader, _this: JsThis, error: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the closure was allocated with two capture slots.
    let owner = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    let callback = unsafe { perry_ffi::closure_capture_f64(closure, 1) }.to_bits();
    let callback = if callback == TAG_UNDEFINED {
        0
    } else {
        (callback & PTR_MASK) as i64
    };
    let handle = (owner.get().to_bits() & PTR_MASK) as i64;
    let tail = EndTail::root(&scope, handle, &[], callback, &[], &[]);
    if JsValue::from_bits(error.to_bits()).is_pointer() {
        if tail.run_end_callback_with(error) {
            tail.emit_close();
        }
    } else if tail.run_callbacks() {
        tail.emit_finish();
        queue_close_tick(f64::from_bits(TAG_UNDEFINED), owner.get());
    }
    f64::from_bits(TAG_UNDEFINED)
}

fn closure_value(
    scope: &perry_ffi::TransientRootScope,
    callback: &perry_ffi::TransientRootedAddr,
) -> perry_ffi::TransientRootedNanbox {
    scope.root_nanbox(if callback.get() == 0 {
        f64::from_bits(TAG_UNDEFINED)
    } else {
        f64::from_bits(JsValue::from_object_ptr(callback.get() as *mut RawClosureHeader).bits())
    })
}

pub(super) fn closure_array(
    scope: &perry_ffi::TransientRootScope,
    callbacks: &[perry_ffi::TransientRootedAddr],
) -> perry_ffi::TransientRootedNanbox {
    if callbacks.is_empty() {
        return scope.root_nanbox(f64::from_bits(TAG_UNDEFINED));
    }
    // SAFETY: each allocation result is rooted before the next one; every
    // callback is re-read from its root at the moment it is pushed.
    unsafe {
        let mut array = scope.root_addr(perry_ffi::js_array_alloc(callbacks.len() as u32) as i64);
        for callback in callbacks.iter().filter(|cb| cb.get() != 0) {
            let value = JsValue::from_object_ptr(callback.get() as *mut RawClosureHeader);
            array = scope
                .root_addr(perry_ffi::js_array_push(array.get() as *mut ArrayHeader, value) as i64);
        }
        scope.root_nanbox(f64::from_bits(
            JsValue::from_object_ptr(array.get() as *mut ArrayHeader).bits(),
        ))
    }
}

pub(super) fn array_addrs(array: f64) -> Vec<i64> {
    let array = JsValue::from_bits(array.to_bits());
    if !array.is_pointer() {
        return Vec::new();
    }
    let array = array.as_pointer::<ArrayHeader>();
    // SAFETY: the array is a capture of the running closure, so it is live.
    unsafe {
        (0..perry_ffi::js_array_length(array))
            .map(|i| (perry_ffi::js_array_get(array, i).bits() & PTR_MASK) as i64)
            .collect()
    }
}

/// Runs the tail [`flush_callback`] captured. A write that failed because the
/// socket closed first never finished the response, so only `'close'` fires.
extern "C" fn tail_after_flush(closure: *const RawClosureHeader, _this: JsThis, error: f64) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the closure was allocated with five capture slots.
    let capture =
        |index| scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, index) });
    let write_cbs = capture(0);
    let end_callback = capture(1);
    let finish = capture(2);
    let close = capture(3);
    let response = capture(4);
    let failed = JsValue::from_bits(error.to_bits()).is_pointer();
    let end_callback_bits = end_callback.get().to_bits();
    let end_callback = if JsValue::from_bits(end_callback_bits).is_pointer() {
        (end_callback_bits & PTR_MASK) as i64
    } else {
        0
    };
    let owner_bits = response.get().to_bits();
    let owner = if JsValue::from_bits(owner_bits).is_pointer() {
        (owner_bits & PTR_MASK) as i64
    } else {
        0
    };
    let tail = EndTail::root(
        &scope,
        owner,
        &array_addrs(write_cbs.get()),
        end_callback,
        &array_addrs(finish.get()),
        &array_addrs(close.get()),
    );
    if failed {
        // node's `onFinish(outmsg, err)`: the end callbacks get the error and
        // the message never finishes.
        if tail.run_end_callback_with(error) {
            tail.emit_close();
        }
    } else if tail.run_callbacks() {
        // node's `onFinish`: `flushEndCallbacks`, then `emit('finish')`.
        tail.emit_finish();
        // node's `resOnFinish` (the first `'finish'` listener) then queues
        // `process.nextTick(emitCloseNT, res)`: `'close'` comes a tick later,
        // after the request's `resume_` tick its `_dump()` queued.
        // The listeners can move `closure`: only the roots are valid here.
        queue_close_tick(close.get(), response.get());
    }
    f64::from_bits(TAG_UNDEFINED)
}

unsafe extern "C" {
    fn js_queue_next_tick(callback: i64);
}

/// node's `process.nextTick(emitCloseNT, res)`: the tail's `'close'` (its
/// listener snapshot `close`, its response `owner`) on the next tick.
fn queue_close_tick(close: f64, owner: f64) {
    let scope = perry_ffi::TransientRootScope::enter();
    let close = scope.root_nanbox(close);
    let owner = scope.root_nanbox(owner);
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(close_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        2,
    ) as i64);
    // SAFETY: the rooted closure has two traced capture slots; the values
    // are reloaded from their roots after the allocation.
    unsafe {
        perry_ffi::set_closure_capture_f64(job.get() as *mut RawClosureHeader, 0, close.get());
        perry_ffi::set_closure_capture_f64(job.get() as *mut RawClosureHeader, 1, owner.get());
        js_queue_next_tick(job.get());
    }
}

/// node's `emitCloseNT(res)` for a tail [`queue_close_tick`] queued.
extern "C" fn close_tick(closure: *const RawClosureHeader, _this: JsThis) -> f64 {
    let scope = perry_ffi::TransientRootScope::enter();
    // SAFETY: the closure was allocated with two capture slots.
    let close = scope.root_nanbox(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
    let owner_bits = unsafe { perry_ffi::closure_capture_f64(closure, 1) }.to_bits();
    let owner = if JsValue::from_bits(owner_bits).is_pointer() {
        (owner_bits & PTR_MASK) as i64
    } else {
        0
    };
    let tail = EndTail::root(&scope, owner, &[], 0, &[], &array_addrs(close.get()));
    tail.emit_close();
    f64::from_bits(TAG_UNDEFINED)
}

/// The head `writeHead` renders for a heap response's `_header` (node's
/// `_storeHeader`): the headers so far, framed as nothing more is known yet.
pub(crate) fn render_head(handle: i64) -> Option<Vec<u8>> {
    let sr = super::response::response_state_mut(handle)?;
    let status = sr.status_code;
    let method = sr.standalone_req_method.as_deref().unwrap_or("GET");
    let late = (!wire::body_forbidden(status, method))
        .then(|| sr.late_length())
        .flatten();
    if let Some(mut headers) = sr.committed_headers.take() {
        let own = headers.len();
        headers.extend(late.map(|length| ("Content-Length".to_string(), length.to_string())));
        let head = render_fields(sr, &mut headers);
        headers.truncate(own);
        sr.committed_headers = Some(headers);
        return head;
    }
    let mut headers = super::response::header_values::snapshot(handle);
    render_fields(super::response::response_state(handle)?, &mut headers)
}

/// [`render_head`] of the fields the caller holds, left as they were.
pub(crate) fn render_fields(
    sr: &super::response::ResponseState,
    headers: &mut Vec<(String, String)>,
) -> Option<Vec<u8>> {
    let own = headers.len();
    let method = sr.standalone_req_method.as_deref().unwrap_or("GET");
    let framing = wire::framing_for(headers, sr.status_code, method, 1, None, false);
    wire::align_headers(headers, framing, false);
    let message = sr.status_message.as_deref();
    let head = wire::plain_head(sr.status_code, message, headers, framing).or_else(|| {
        wire::encode_head(sr.status_code, message, headers, framing)
            .ok()
            .map(|head| head.bytes)
    });
    // `align_headers` only appends when no length was synthesized.
    headers.truncate(own);
    head
}

/// Call a callback of the program, and return whether it returned: a throw out
/// of it is an uncaught exception, reported here.
pub(crate) fn call_program<const N: usize>(
    this: f64,
    callback: i64,
    args: impl FnOnce() -> [f64; N],
) -> bool {
    if callback == 0 {
        return true;
    }
    let thrown = crate::server::http2_server::emit_catching(this, &[callback], args);
    if let Some(error) = thrown {
        perry_ext_net::native_transport::uncaught(error);
    }
    thrown.is_none()
}
