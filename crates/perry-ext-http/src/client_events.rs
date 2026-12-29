//! #4905 / #4909 — client-request event helpers for the pending-event
//! drain loop: response/error/timeout/flush handling, no-arg/error
//! listener firing, and transport-error → Node-coded Error mapping.

use super::*;

unsafe extern "C" {
    /// perry-runtime method dispatch by string key (`obj[name](args)`,
    /// binding `this = obj`). Used to drive `dest.write(chunk)` / `dest.end()`
    /// on a `.pipe(dest)` destination.
    fn js_native_call_method_str_key(
        object: f64,
        name_handle: i64,
        args_ptr: *const f64,
        args_len: usize,
    ) -> f64;
    fn js_object_set_field_by_name(object: *mut ObjectHeader, key: *const StringHeader, value: f64);
}

/// Set `key` on the JS object `owner` as an own data property.
unsafe fn set_own(owner: f64, key: &str, value: f64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let owner = scope.root_nanbox(owner);
        let value = scope.root_nanbox(value);
        let key = scope.root_addr(alloc_string(key).as_raw() as i64);
        js_object_set_field_by_name(
            JsValue::from_bits(owner.get().to_bits()).as_pointer(),
            key.get() as *const StringHeader,
            value.get(),
        );
    }
}

/// Forward a body chunk to a `.pipe(dest)` destination: `dest.write(chunk)`.
/// Both arguments are NaN-boxed JS values and are rooted before method-name
/// allocation or dynamic dispatch can collect. Returns what `write` did.
pub(crate) unsafe fn forward_pipe_write_value(dest: f64, chunk: f64) -> f64 {
    unsafe {
        if chunk.to_bits() == TAG_UNDEFINED {
            return chunk;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let dest = scope.root_nanbox(dest);
        let chunk = scope.root_nanbox(chunk);
        let name = alloc_string("write");
        let name = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(name.as_raw()).bits(),
        ));
        let args = [chunk.get()];
        js_native_call_method_str_key(
            dest.get(),
            (name.get().to_bits() & PTR_MASK) as i64,
            args.as_ptr(),
            1,
        )
    }
}

/// `dest.once('drain', callback)`.
pub(crate) unsafe fn once_pipe_drain(dest: f64, callback: f64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let dest = scope.root_nanbox(dest);
        let callback = scope.root_nanbox(callback);
        let text = |text: &str| JsValue::from_string_ptr(alloc_string(text).as_raw()).bits();
        let event = scope.root_nanbox(f64::from_bits(text("drain")));
        let name = scope.root_nanbox(f64::from_bits(text("once")));
        let args = [event.get(), callback.get()];
        js_native_call_method_str_key(
            dest.get(),
            (name.get().to_bits() & PTR_MASK) as i64,
            args.as_ptr(),
            args.len(),
        );
    }
}

/// Tell a `.pipe(dest)` destination it was detached from `src`:
/// `dest.emit('unpipe', src, { hasUnpiped: false })`, as Node's `unpipe`.
pub(crate) unsafe fn forward_pipe_unpipe(dest: f64, src: f64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let dest = scope.root_nanbox(dest);
        let src = scope.root_nanbox(src);
        let info = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        set_own(
            info.get(),
            "hasUnpiped",
            f64::from_bits(JsValue::from_bool(false).bits()),
        );
        let event = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(alloc_string("unpipe").as_raw()).bits(),
        ));
        let name = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(alloc_string("emit").as_raw()).bits(),
        ));
        let args = [event.get(), src.get(), info.get()];
        js_native_call_method_str_key(
            dest.get(),
            (name.get().to_bits() & PTR_MASK) as i64,
            args.as_ptr(),
            args.len(),
        );
    }
}

/// Finish a `.pipe(dest)` destination once the response body ends: `dest.end()`.
pub(crate) unsafe fn forward_pipe_end(dest_bits: u64) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let dest = scope.root_nanbox(f64::from_bits(dest_bits));
        let name = alloc_string("end");
        let name = scope.root_nanbox(f64::from_bits(
            JsValue::from_string_ptr(name.as_raw()).bits(),
        ));
        js_native_call_method_str_key(
            dest.get(),
            (name.get().to_bits() & PTR_MASK) as i64,
            std::ptr::null(),
            0,
        );
    }
}

/// Fire a client request's `event` listeners with no arguments.
///
/// # Safety
///
/// Listener entries are raw closure headers registered via `.on()`; they
/// stay live for the program's lifetime (GC scanner pins them).
fn take_client_event_listener_entries(listeners: &mut Vec<ClientEventListener>) -> Vec<i64> {
    let callbacks = listeners.iter().map(|listener| listener.callback).collect();
    listeners.retain(|listener| !listener.once);
    callbacks
}

fn take_request_event_listeners(request: &mut ClientRequestHandle, event: &str) -> Vec<i64> {
    let Some(listeners) = request.listeners.get_mut(event) else {
        return Vec::new();
    };
    take_client_event_listener_entries(listeners)
}

/// Call the listeners of one event the client emits, in order. A throw is an
/// uncaught exception, and the listeners after it are not called, as in an
/// `emit` out of a socket callback; the exchange goes on in the caller. The
/// trap holds the call alone, so a throw skips no frame that owns anything.
/// Returns whether every listener returned.
///
/// # Safety
/// Each callback is zero or a live closure.
pub(crate) unsafe fn call_listeners(
    callbacks: &[perry_ffi::TransientRootedAddr],
    this: perry_ffi::JsThis,
    args: &[&perry_ffi::TransientRootedNanbox],
) -> bool {
    match unsafe { thrown_by_listeners(callbacks, this, args) } {
        Some(error) => {
            perry_ext_net::native_transport::uncaught(error);
            false
        }
        None => true,
    }
}

/// [`call_listeners`] for an event of a call the program made: the first throw
/// is the caller's to report.
unsafe fn thrown_by_listeners(
    callbacks: &[perry_ffi::TransientRootedAddr],
    this: perry_ffi::JsThis,
    args: &[&perry_ffi::TransientRootedNanbox],
) -> Option<f64> {
    for callback in callbacks {
        if callback.get() == 0 {
            continue;
        }
        let values: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
        let result = unsafe {
            let closure = JsClosure::from_raw(callback.get() as *const RawClosureHeader);
            crate::server::call_catching(|| closure.call_slice(this, &values))
        };
        if result.thrown.is_some() {
            return result.thrown;
        }
    }
    None
}

pub(crate) unsafe fn fire_request_event_listeners(request_handle: Handle, event: &str) {
    unsafe {
        let listeners = get_handle_mut::<ClientRequestHandle>(request_handle)
            .map(|request| take_request_event_listeners(request, event))
            .unwrap_or_default();
        let scope = perry_ffi::TransientRootScope::enter();
        let listeners = scope.root_addrs(&listeners);
        call_listeners(&listeners, perry_ffi::JsThis::UNDEFINED, &[]);
    }
}

/// `req.emit(event, ...args)`: whether a listener took it. An `'error'` nobody
/// listens for is thrown.
pub(crate) unsafe fn emit_request_event(request: Handle, event: &str, args: &[f64]) -> bool {
    // A `once` wrapper takes its own listener off just before calling it, so a
    // listener that emits again or throws leaves the later ones in place.
    let listeners = get_handle::<ClientRequestHandle>(request)
        .map(|request| {
            let factory = match request.response_raw_wrapper {
                0 => request.response_callback,
                wrapper => wrapper,
            };
            let factory = (event == "response" && factory != 0).then_some(factory);
            let own = request.listeners.get(event).into_iter().flatten();
            factory
                .into_iter()
                .chain(own.map(|listener| match listener.raw_wrapper {
                    0 => listener.callback,
                    wrapper => wrapper,
                }))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    if listeners.is_empty() {
        if event == "error" {
            let undefined = f64::from_bits(TAG_UNDEFINED);
            perry_ffi::throw_program_value(args.first().copied().unwrap_or(undefined));
        }
        return false;
    }
    let scope = perry_ffi::TransientRootScope::enter();
    let listeners = scope.root_addrs(&listeners);
    let args: Vec<_> = args.iter().map(|arg| scope.root_nanbox(*arg)).collect();
    let this = f64::from_bits(client_payloads::handle_word(request));
    for listener in listeners {
        let args: Vec<f64> = args.iter().map(|arg| arg.get()).collect();
        let listener = f64::from_bits(JsValue::from_object_ptr(listener.get() as *mut u8).bits());
        unsafe { perry_ffi::call_value(listener, perry_ffi::JsThis::from_f64(this), &args) };
    }
    true
}

pub(crate) unsafe fn fire_request_socket_event(request_handle: Handle) {
    unsafe {
        let Some((due, over)) = get_handle_mut::<ClientRequestHandle>(request_handle)
            .map(|request| (std::mem::take(&mut request.socket_due), request.completed))
        else {
            return;
        };
        if over {
            if due {
                refuse_socket(request_handle);
            }
            return;
        }
        let (socket, listeners) = get_handle_mut::<ClientRequestHandle>(request_handle)
            .map(|request| {
                (
                    request.socket_handle,
                    take_request_event_listeners(request, "socket"),
                )
            })
            .unwrap_or_default();
        if socket == 0 {
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_nanbox(f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(socket as usize as *mut u8).bits(),
        ));
        let listeners = scope.root_addrs(&listeners);
        call_listeners(&listeners, perry_ffi::JsThis::UNDEFINED, &[&socket]);
    }
}

/// The socket of a request that was destroyed, or aborted, before it came: it
/// is free for another one, and only now does the request end, as in Node.
unsafe fn refuse_socket(request_handle: Handle) {
    unsafe {
        finish_agent_request(request_handle, true);
        let failed = get_handle_mut::<ClientRequestHandle>(request_handle)
            .is_some_and(|request| request.program_error_bits != 0);
        if !failed && !client_request_surface::request_aborted(request_handle) {
            client_request_surface::hang_up(request_handle);
        }
        close_request(request_handle);
    }
}

/// Returns whether every listener returned.
pub(crate) unsafe fn fire_incoming_event(incoming: Handle, event: &str, arg: Option<f64>) -> bool {
    match unsafe { emit_incoming_event(incoming, event, arg) } {
        Some(error) => {
            perry_ext_net::native_transport::uncaught(error);
            false
        }
        None => true,
    }
}

/// Call the response's listeners of `event`, and return what one threw.
pub(crate) unsafe fn emit_incoming_event(
    incoming: Handle,
    event: &str,
    arg: Option<f64>,
) -> Option<f64> {
    unsafe {
        let listeners = get_handle_mut::<IncomingMessageHandle>(incoming)
            .and_then(|response| response.listeners.get(event).cloned())
            .unwrap_or_default();
        let scope = perry_ffi::TransientRootScope::enter();
        let listeners = scope.root_addrs(&listeners);
        let arg = arg.map(|value| scope.root_nanbox(value));
        let this = crate::client_incoming_read::this_value(incoming);
        thrown_by_listeners(&listeners, this, arg.as_ref().as_slice())
    }
}

unsafe fn handle_incoming_transport_abort(request_handle: Handle, incoming: Handle, error: f64) {
    unsafe {
        // A message its program destroyed emits its own events.
        let destroyed =
            with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.destroyed);
        if destroyed != Some(true) {
            client_incoming_read::mark_destroyed(incoming);
            let scope = perry_ffi::TransientRootScope::enter();
            let error = scope.root_nanbox(error);
            // Node's destroy catches a throw from 'aborted' and reports it as
            // the reason. It emits 'error' and 'close' in one step, so a throw
            // from 'error' skips 'close'.
            let thrown = emit_incoming_event(incoming, "aborted", None);
            let error = thrown.unwrap_or_else(|| error.get());
            client_incoming_read::set_errored(incoming, error);
            if fire_incoming_event(incoming, "error", Some(error)) {
                fire_incoming_event(incoming, "close", None);
            }
        }
        if let Some(socket) = crate::current_request_socket(request_handle) {
            perry_ext_net::native_transport::destroy(socket.value());
        }
        end_request(request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::ResponseDestroyed`, in Node's order:
/// the response's `'aborted'`, the request's `'close'`, then the response's
/// ECONNRESET `'error'` and `'close'`. Only an error given to `destroy()` is
/// also one of the request, and comes first.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_response_destroyed_event(request_handle: Handle) {
    unsafe {
        let incoming =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| req.incoming_handle)
                .unwrap_or(0);
        let given = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
            std::mem::take(&mut req.program_error_bits)
        })
        .unwrap_or(0);
        if given != 0 {
            fire_request_error_listeners(request_handle, f64::from_bits(given));
        }
        let scope = perry_ffi::TransientRootScope::enter();
        // As in Node, the error a listener of 'aborted' throws is the reason.
        let thrown = emit_incoming_event(incoming, "aborted", None);
        let thrown = thrown.map(|error| scope.root_nanbox(error));
        fire_request_close_once(request_handle);
        let error = thrown.map_or_else(
            || {
                let kind = perry_ffi::ErrorKind::Error;
                f64::from_bits(
                    perry_ffi::error_value_with_code("aborted", "ECONNRESET", kind).bits(),
                )
            },
            |error| error.get(),
        );
        client_incoming_read::set_errored(incoming, error);
        if fire_incoming_event(incoming, "error", Some(error)) {
            fire_incoming_event(incoming, "close", None);
        }
    }
}

/// Fire a client request's `'error'` listeners with `arg`.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn fire_request_error_listeners(request_handle: Handle, arg: f64) {
    unsafe {
        let listeners = get_handle_mut::<ClientRequestHandle>(request_handle)
            .map(|request| take_request_event_listeners(request, "error"))
            .unwrap_or_default();
        let scope = perry_ffi::TransientRootScope::enter();
        let listeners = scope.root_addrs(&listeners);
        let arg = scope.root_nanbox(arg);
        call_listeners(&listeners, perry_ffi::JsThis::UNDEFINED, &[&arg]);
    }
}

/// [`fire_request_error_listeners`], and an uncaught exception without any.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn raise_request_error(request_handle: Handle, error: f64) {
    let heard = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
        request
            .listeners
            .get("error")
            .is_some_and(|listeners| !listeners.is_empty())
    })
    .unwrap_or(false);
    if heard {
        unsafe { fire_request_error_listeners(request_handle, error) };
    } else {
        perry_ext_net::native_transport::uncaught(error);
    }
}

/// Fire `'close'` exactly once per request (#4909 — the response, error,
/// timeout and destroy paths can each reach the close edge; Node emits it
/// a single time). The request reads as destroyed from here on.
pub(crate) fn fire_request_close_once(request_handle: Handle) {
    let fire = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
        if req.close_emitted {
            false
        } else {
            req.close_emitted = true;
            req.surface.destroyed = true;
            true
        }
    })
    .unwrap_or(false);
    if fire {
        client_stream::drop_unsent(request_handle);
        unsafe {
            fire_request_event_listeners(request_handle, "close");
        }
    }
}

/// #4905 — map a transport error message to the value handed to
/// `'error'` listeners. Recognized shapes become real Error objects
/// carrying the Node `.code` (corpus tests assert
/// `err.code === 'ECONNRESET'`); unrecognized messages keep the legacy
/// string argument so existing consumers are unaffected.
pub(crate) fn error_event_arg(error_message: &str) -> f64 {
    let lower = error_message.to_lowercase();
    let coded = if lower.contains("connection reset")
        || lower.contains("incompletemessage")
        || lower.contains("connection closed before")
    {
        Some(("socket hang up".to_string(), "ECONNRESET"))
    } else if lower.contains("connection refused") {
        Some((error_message.to_string(), "ECONNREFUSED"))
    } else {
        None
    };
    match coded {
        Some((msg, code)) => f64::from_bits(
            perry_ffi::error_value_with_code(&msg, code, perry_ffi::ErrorKind::Error).bits(),
        ),
        None => {
            let s = alloc_string(error_message);
            f64::from_bits(STRING_TAG | (s.as_raw() as u64 & PTR_MASK))
        }
    }
}

/// Deliver the response head, actual Socket and binary upgrade head. The
/// client already stored net's route on this same cell; no adoption is needed.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_upgrade_event(
    request_handle: Handle,
    status: u16,
    status_message: String,
    headers: Vec<(String, String)>,
    socket_handle: Handle,
    head: Vec<u8>,
    http_version: (u8, u8),
) {
    unsafe {
        let scope = perry_ffi::TransientRootScope::enter();
        let socket = scope.root_addr(socket_handle);
        let already_done = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
            let was = req.completed;
            req.completed = true;
            was
        })
        .unwrap_or(true);
        if already_done {
            return;
        }
        client_abort::cleanup_request_signal(request_handle);

        debug_assert!(
            perry_ext_net::native_transport::socket_link(f64::from_bits(
                POINTER_TAG | (socket.get() as u64 & PTR_MASK),
            ))
            .is_ok(),
            "HTTP upgrade must retain its actual Socket"
        );

        let incoming = register_handle(IncomingMessageHandle {
            owner_agent: perry_ffi::agent_post::current_agent(),
            status_code: status,
            status_message,
            headers,
            trailers: Vec::new(),
            body: Vec::new(),
            listeners: HashMap::new(),
            encoding: None,
            decoder_pending: Vec::new(),
            pipes: Vec::new(),
            socket_handle: socket.get(),
            request_handle,
            http_version,
            complete: true,
            read: Default::default(),
        });

        let upgrade_listeners =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
                req.incoming_handle = incoming;
                let event = match req.method.as_str() {
                    "CONNECT" => "connect",
                    _ => "upgrade",
                };
                take_request_event_listeners(req, event)
            })
            .unwrap_or_default();

        let res_arg = scope.root_nanbox(f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(incoming as usize as *mut u8).bits(),
        ));
        let socket_arg = scope.root_nanbox(if socket.get() == 0 {
            f64::from_bits(TAG_UNDEFINED)
        } else {
            f64::from_bits(
                perry_ffi::JsValue::from_object_ptr(socket.get() as usize as *mut u8).bits(),
            )
        });
        let listeners = scope.root_addrs(&upgrade_listeners);
        if listeners.is_empty() {
            end_request(request_handle);
            return;
        }
        detach_upgraded_socket(request_handle);
        // Node always hands the listener a Buffer here, even when the peer sent
        // no bytes past the header block (`Buffer.isBuffer(head) === true` for a
        // zero-length upgrade head) — never `undefined`.
        let head_arg = {
            let buf = perry_ffi::alloc_buffer(&head);
            f64::from_bits(perry_ffi::JsValue::from_object_ptr(buf as usize as *mut u8).bits())
        };

        let head_arg = scope.root_nanbox(head_arg);
        call_listeners(
            &listeners,
            perry_ffi::JsThis::UNDEFINED,
            &[&res_arg, &socket_arg, &head_arg],
        );

        fire_request_close_once(request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::ResponseHead` (streaming path):
/// build the IncomingMessage handle with an empty body, remember it on the
/// request, and fire the factory callback + `'response'` listeners. Body
/// chunks and the end edge arrive as separate events.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_response_head_event(
    request_handle: Handle,
    status: u16,
    status_message: String,
    headers: Vec<(String, String)>,
    http_version: (u8, u8),
) {
    unsafe {
        // A destroyed request delivers nothing.
        let Some(socket_handle) = get_handle::<ClientRequestHandle>(request_handle)
            .filter(|request| !request.completed)
            .map(|request| request.socket_handle)
        else {
            return;
        };
        let incoming = register_handle(IncomingMessageHandle {
            owner_agent: perry_ffi::agent_post::current_agent(),
            status_code: status,
            status_message,
            headers,
            trailers: Vec::new(),
            body: Vec::new(),
            listeners: HashMap::new(),
            encoding: None,
            decoder_pending: Vec::new(),
            pipes: Vec::new(),
            socket_handle,
            request_handle,
            http_version,
            // The body streams in later (`ResponseChunk`/`ResponseEnd`); Node
            // keeps `res.complete` false until the end edge.
            complete: false,
            read: Default::default(),
        });
        crate::client_incoming_emitter::install_response_on_end(incoming);
        let (response_callback, mut response_listeners) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |request| {
                request.incoming_handle = incoming;
                let callback = std::mem::take(&mut request.response_callback);
                request.response_raw_wrapper = 0;
                (callback, take_request_event_listeners(request, "response"))
            })
            .unwrap_or_default();

        let arg = f64::from_bits(
            perry_ffi::JsValue::from_object_ptr(incoming as usize as *mut u8).bits(),
        );
        let scope = perry_ffi::TransientRootScope::enter();
        let unheard = response_callback == 0 && response_listeners.is_empty();
        with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| im.read.unheard = unheard);
        let arg = scope.root_nanbox(arg);
        response_listeners.insert(0, response_callback);
        let response_listeners = scope.root_addrs(&response_listeners);
        call_listeners(&response_listeners, perry_ffi::JsThis::UNDEFINED, &[&arg]);
    }
}

/// Drain handler for `PendingHttpEvent::ResponseChunk`: deliver to the
/// message's `'data'` listeners and pipes, or buffer when none are flowing
/// (paused mode, or listeners that attach after the response callback).
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_response_chunk_event(request_handle: Handle, chunk: Bytes) {
    unsafe {
        let (incoming, done) = get_handle_mut::<ClientRequestHandle>(request_handle)
            .map(|r| (r.incoming_handle, r.completed))
            .unwrap_or((0, true));
        // `completed` mid-stream means the request was destroyed — chunks
        // never arrive after the end edge, so this only suppresses delivery
        // into a torn-down exchange.
        if incoming == 0 || done {
            return;
        }
        if let Some(bytes) = client_incoming_read::accept_chunk(incoming, chunk.as_ref()) {
            client_incoming_read::deliver_to_consumers(incoming, &bytes, false);
        }
    }
}

/// Drain handler for `PendingHttpEvent::ResponseEnd`: mark the body complete
/// (flowing consumers get the rest and `'end'`; a paused-mode reader gets the
/// EOF `'readable'`), then `'close'` on the request.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_response_end_event(
    request_handle: Handle,
    trailers: Vec<(String, String)>,
) {
    unsafe {
        let (incoming, was_done) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
                let was = req.completed;
                req.completed = true;
                (req.incoming_handle, was)
            })
            .unwrap_or((0, true));
        // `was_done` means the request was destroyed mid-stream — the
        // teardown already emitted its own error/close edges.
        if incoming == 0 || was_done {
            return;
        }
        client_abort::cleanup_request_signal(request_handle);
        if !trailers.is_empty() {
            with_handle_mut::<IncomingMessageHandle, _, _>(incoming, |im| {
                im.trailers = trailers;
            });
        }
        // #10467 — `res.complete` flips before any `'end'` listener observes it.
        client_incoming_read::complete(incoming, request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::Error`: `'error'` listeners then
/// `'close'`, suppressed entirely once the request already completed
/// (e.g. a `req.destroy()` raced the transport failure).
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_error_event(request_handle: Handle, error_message: &str) {
    unsafe {
        let (already_done, incoming) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
                let was = req.completed;
                req.completed = true;
                (was, req.incoming_handle)
            })
            .unwrap_or((false, 0));
        if already_done {
            return;
        }
        client_abort::cleanup_request_signal(request_handle);
        if incoming != 0 {
            let error = perry_ffi::error_value_with_code(
                "aborted",
                "ECONNRESET",
                perry_ffi::ErrorKind::Error,
            );
            handle_incoming_transport_abort(request_handle, incoming, f64::from_bits(error.bits()));
            return;
        }
        fire_request_error_listeners(request_handle, error_event_arg(error_message));
        // Node emits `'close'` on the request after `'error'` (#4905).
        end_request(request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::ProgramError`: `'error'` listeners
/// get the very value `checkServerIdentity` returned, or the one the program
/// or its socket failed with (`agent::connect`), as in Node, then `'close'`. Suppressed once the request already completed.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_program_error_event(request_handle: Handle) {
    unsafe {
        let refusal = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
            // An error of a request that is over waits for its socket's close.
            (!std::mem::replace(&mut req.completed, true)).then(|| {
                let bits = std::mem::take(&mut req.program_error_bits);
                (bits, req.incoming_handle)
            })
        })
        .flatten();
        let Some((bits, incoming)) = refusal else {
            return;
        };
        if incoming != 0 {
            client_abort::cleanup_request_signal(request_handle);
            let error = perry_ffi::error_value_with_code(
                "aborted",
                "ECONNRESET",
                perry_ffi::ErrorKind::Error,
            );
            handle_incoming_transport_abort(request_handle, incoming, f64::from_bits(error.bits()));
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let refusal = scope.root_nanbox(f64::from_bits(bits));
        client_abort::cleanup_request_signal(request_handle);
        fire_request_error_listeners(request_handle, refusal.get());
        end_request(request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::CodedError`: like
/// [`handle_error_event`], but the error is built with Node's `.code` directly
/// instead of being recognized from a message string. A request whose
/// response already started gets the `'aborted'` edge, as for any error.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_coded_error_event(request_handle: Handle, message: &str, code: &str) {
    unsafe {
        let (already_done, incoming) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
                let was = req.completed;
                req.completed = true;
                (was, req.incoming_handle)
            })
            .unwrap_or((false, 0));
        if already_done {
            return;
        }
        client_abort::cleanup_request_signal(request_handle);
        if incoming != 0 {
            let error = perry_ffi::error_value_with_code(
                "aborted",
                "ECONNRESET",
                perry_ffi::ErrorKind::Error,
            );
            handle_incoming_transport_abort(request_handle, incoming, f64::from_bits(error.bits()));
            return;
        }
        let error = perry_ffi::error_value_with_code(message, code, perry_ffi::ErrorKind::Error);
        fire_request_error_listeners(request_handle, f64::from_bits(error.bits()));
        end_request(request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::TransportError`: fire `'error'`
/// listeners with a real Node-coded `Error` (`.code` / `.syscall` / `.errno`)
/// then `'close'`. Suppressed once the request already completed (same race
/// guard as [`handle_error_event`]).
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_transport_error_event(
    request_handle: Handle,
    message: &str,
    code: &str,
    syscall: &str,
    errno: i64,
    peer: Option<(&str, u16)>,
) {
    unsafe {
        let (already_done, incoming) =
            with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
                let was = req.completed;
                req.completed = true;
                (was, req.incoming_handle)
            })
            .unwrap_or((false, 0));
        if already_done {
            return;
        }
        client_abort::cleanup_request_signal(request_handle);
        let scope = perry_ffi::TransientRootScope::enter();
        let err = scope.root_nanbox(f64::from_bits(
            perry_ffi::system_error_value(message, code, syscall, errno).bits(),
        ));
        // Node names the peer a failed lookup or connect was attempting.
        if let Some((host, port)) = peer {
            let host = f64::from_bits(JsValue::from_string_ptr(alloc_string(host).as_raw()).bits());
            if syscall == "getaddrinfo" {
                set_own(err.get(), "hostname", host);
            } else {
                set_own(err.get(), "address", host);
                set_own(err.get(), "port", f64::from(port));
            }
        }
        if incoming != 0 {
            handle_incoming_transport_abort(request_handle, incoming, err.get());
            return;
        }
        fire_request_error_listeners(request_handle, err.get());
        end_request(request_handle);
    }
}

/// Drain handler for `PendingHttpEvent::Timeout`: `'timeout'`, once per request
/// and never after the response or an error completed it. As in Node it ends
/// nothing: the canonical handler calls `req.destroy()`.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_timeout_event(request_handle: Handle) {
    let fire = with_handle_mut::<ClientRequestHandle, _, _>(request_handle, |req| {
        !req.completed && !std::mem::replace(&mut req.timeout_fired, true)
    });
    if fire == Some(true) {
        unsafe { fire_request_event_listeners(request_handle, "timeout") };
    }
}

/// Drain handler for `PendingHttpEvent::Informational`.
///
/// # Safety
///
/// Same listener-liveness contract as [`fire_request_event_listeners`].
pub(crate) unsafe fn handle_informational_event(
    request_handle: Handle,
    status: u16,
    status_message: &str,
    headers: &[(String, String)],
    (major, minor): (u8, u8),
) {
    unsafe {
        if status == 100 {
            fire_request_event_listeners(request_handle, "continue");
        }
        let listeners = get_handle_mut::<ClientRequestHandle>(request_handle)
            .filter(|request| !request.completed)
            .map(|request| take_request_event_listeners(request, "information"))
            .unwrap_or_default();
        if listeners.is_empty() {
            return;
        }
        let scope = perry_ffi::TransientRootScope::enter();
        let listeners = scope.root_addrs(&listeners);
        let info = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
        let text = |text: &str| {
            f64::from_bits(JsValue::from_string_ptr(alloc_string(text).as_raw()).bits())
        };
        set_own(info.get(), "statusCode", f64::from(status));
        set_own(info.get(), "statusMessage", text(status_message));
        set_own(info.get(), "httpVersion", text(&format!("{major}.{minor}")));
        set_own(info.get(), "httpVersionMajor", f64::from(major));
        set_own(info.get(), "httpVersionMinor", f64::from(minor));
        set_own(
            info.get(),
            "headers",
            build_response_headers_object(headers),
        );
        let raw = response_headers::build_raw_headers_array(headers);
        set_own(info.get(), "rawHeaders", raw);
        call_listeners(&listeners, perry_ffi::JsThis::UNDEFINED, &[&info]);
    }
}

/// Whether the request can no longer send: it was destroyed, or a transport
/// error closed it.
pub(crate) fn request_gone(request_handle: Handle) -> bool {
    get_handle::<ClientRequestHandle>(request_handle)
        .is_none_or(|req| req.close_emitted || req.surface.destroyed)
}

#[cfg(test)]
mod listener_order_tests {
    use super::*;

    #[test]
    fn mixed_persistent_and_once_listeners_keep_registration_order() {
        let mut listeners = vec![
            ClientEventListener::persistent(11),
            ClientEventListener {
                callback: 22,
                raw_wrapper: 222,
                once: true,
            },
            ClientEventListener::persistent(33),
        ];

        assert_eq!(
            take_client_event_listener_entries(&mut listeners),
            vec![11, 22, 33]
        );
        assert_eq!(
            listeners
                .iter()
                .map(|listener| listener.callback)
                .collect::<Vec<_>>(),
            vec![11, 33]
        );
    }
}
