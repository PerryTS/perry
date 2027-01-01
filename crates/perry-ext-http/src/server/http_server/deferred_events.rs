//! Deferred server lifecycle events shared by HTTP, HTTPS, and HTTP/2.

use super::*;

/// The callbacks run with `this` bound to the emitting server (Node's
/// `EventEmitter` contract); `this_value` is the rooted receiver, re-read for
/// every callback.
struct DeferredCallbacksCall {
    callbacks: *const perry_ffi::TransientRootedAddr,
    len: usize,
    this_value: *const perry_ffi::TransientRootedNanbox,
}

unsafe extern "C" fn call_deferred_callbacks(data: *mut std::ffi::c_void) -> f64 {
    unsafe {
        let call = &*(data as *const DeferredCallbacksCall);
        let callbacks = std::slice::from_raw_parts(call.callbacks, call.len);
        let listeners: Vec<i64> = callbacks.iter().map(|callback| callback.get()).collect();
        crate::server::http2_server::emit((*call.this_value).get(), &listeners, || []);
        listeners.len() as f64
    }
}

/// #4903 — record a pending `'listening'` emit on a server (http / https /
/// http2 all share the `HttpServer` base). The `listen(port, cb)` callback is
/// not an argument: `register_listen_callback` already put it on the server
/// when `listen()` was entered (`ListenArgs::settle`), before the bind.
pub(crate) fn queue_deferred_listening_emit(s: &mut HttpServer) {
    let was_active = server_is_active(s);
    s.pending_listening_emit = true;
    s.finish_activity_change(was_active);
}

/// Register a `listen(port, cb)` callback on entry to `listen()`, ahead of
/// everything that can allocate (the options stringify, the bind). Node
/// registers it as a *once* `'listening'` listener inside `listen()`, so it
/// goes into the live listener list (correct emit order vs. listeners added
/// before/after `listen()`) and into `deferred_listen_cbs`, which the pump
/// uses to remove it again after the emit fires. Both are scanned and
/// rewritten by `scan_http_server_roots`, so the closure is rooted from here
/// on; `queue_deferred_listening_emit` arms the emit once the bind succeeds.
/// When it fails, `keep_listen_callbacks` leaves them to the next `listen()`
/// and `withdraw_listen_callbacks` drops them.
pub(crate) fn register_listen_callback(s: &mut HttpServer, callback: i64) {
    let was_active = server_is_active(s);
    if callback != 0 {
        // An object has it as a real `once` listener.
        if s.object.to_bits() == TAG_UNDEFINED {
            s.add_listener("listening", callback, false, false);
        }
        s.deferred_listen_cbs.push(callback);
        s.listen_failed = false;
    }
    s.finish_activity_change(was_active);
}

/// The callbacks of a `listen()` that did not listen are, as in Node, still
/// once-listeners of `'listening'`. Waiting for another `listen()` does not
/// keep the loop alive.
pub(crate) fn keep_listen_callbacks(s: &mut HttpServer) {
    let was_active = server_is_active(s);
    s.listen_failed = true;
    s.finish_activity_change(was_active);
}

/// Undo `register_listen_callback` for a `listen()` that did not listen.
pub(crate) fn withdraw_listen_callbacks(s: &mut HttpServer) {
    let was_active = server_is_active(s);
    let once = std::mem::take(&mut s.deferred_listen_cbs);
    if let Some(ls) = s.listeners.get_mut("listening") {
        for cb in &once {
            if let Some(pos) = ls.iter().position(|it| it.callback == *cb) {
                ls.remove(pos);
            }
        }
    }
    s.finish_activity_change(was_active);
}

/// Register a `close(cb)` callback as a once `'close'` listener. It does not
/// keep the loop alive: the transport the emit waits for does.
pub(crate) fn register_close_callback(s: &mut HttpServer, callback: i64) {
    if callback != 0 {
        s.add_listener("close", callback, false, false);
        s.deferred_close_cbs.push(callback);
    }
}

/// However many `close()` calls waited for the listener, it closes once.
pub(crate) fn queue_deferred_close_emit(s: &mut HttpServer) {
    let was_active = server_is_active(s);
    s.pending_close_emit = s.pending_close_emit.max(1);
    s.finish_activity_change(was_active);
}

/// `server.close(cb)` for every server kind. `'close'` is owed once the
/// transport listener emits its own, which follows the last connection's close;
/// a server without a listener waits for its unanswered requests.
pub(crate) fn close_server(server_handle: i64, callback: i64) {
    let _ = super::with_base_server_mut(server_handle, |s| {
        s.set_listening(false);
        // Node emits `'listening'` only while the listener is still there.
        let was_active = server_is_active(s);
        s.pending_listening_emit = false;
        s.finish_activity_change(was_active);
        keep_listen_callbacks(s);
        s.closes = s.closes.wrapping_add(1);
        s.connections_checking_interval_destroyed = true;
        register_close_callback(s, callback);
    });
    match crate::server::turnloop_serve::listener_for_server(server_handle) {
        Some(listener) => {
            crate::server::turnloop_serve::close_listener(listener, server_handle);
        }
        None => {
            let _ = super::with_base_server_mut(server_handle, |s| {
                let was_active = server_is_active(s);
                s.pending_close_emit += 1;
                s.finish_activity_change(was_active);
            });
        }
    }
}

/// #4903 — fire a server's queued `'listening'` listeners + `listen(cb)`
/// callbacks with implicit `this` bound to the server. Runs from the
/// main-thread pump, never from inside `listen()` itself: Node emits
/// `'listening'` on a later event-loop tick, so the listen callback only
/// runs after the current synchronous script segment (including the
/// `const server = ...` assignment) has finished, and `'listening'`
/// listeners registered after `listen()` returned still fire. The
/// listener snapshot is taken here at drain time for that same reason,
/// and the queue is detached (`mem::take`) before any callback runs so
/// a re-entrant `listen()` from a callback can't double-fire.
/// Drain a server's pending `listen()` outcome.
///
/// A `listen()` either succeeded — a `'listening'` emit is pending — or failed,
/// in which case `queue_deferred_error_emit` cleared the `'listening'` emit and
/// left an `'error'` one. Never both, so the two are drained together and the
/// `'error'` goes first: Node emits it *instead of* `'listening'`, not after.
pub(crate) fn drain_deferred_listen_for<T, F>(server_handle: i64, base_of: F) -> i32
where
    T: Send + Sync + 'static,
    F: Fn(&mut T) -> &mut HttpServer + Copy,
{
    let errors = drain_deferred_error_for::<T, F>(server_handle, base_of);
    if errors > 0 {
        return errors;
    }
    let (cbs, async_id): (Vec<i64>, u64) = match get_handle_mut::<T>(server_handle) {
        Some(t) => {
            let s = base_of(t);
            let was_active = server_is_active(s);
            if !std::mem::take(&mut s.pending_listening_emit) {
                return 0;
            }
            let snapshot = take_server_event_listeners(s, "listening");
            // The `listen(port, cb)` callbacks are once-listeners: now that
            // this emit has snapshotted them, drop them from the live list
            // so a future emit / listener introspection doesn't see them.
            let once: Vec<i64> = std::mem::take(&mut s.deferred_listen_cbs);
            if let Some(ls) = s.listeners.get_mut("listening") {
                for cb in &once {
                    if let Some(pos) = ls.iter().position(|it| it.callback == *cb) {
                        ls.remove(pos);
                    }
                }
            }
            s.finish_activity_change(was_active);
            (snapshot, s.async_id)
        }
        None => return 0,
    };
    let this_val = crate::server::http2_server::object::value(server_handle);
    // #8082: the drained snapshot crosses each callback — root it.
    let scope = perry_ffi::TransientRootScope::enter();
    let rooted = scope.root_addrs(&cbs);
    let this_rooted = scope.root_nanbox(this_val);
    perry_ext_ws::attached_server_listening(server_handle);
    let mut call = DeferredCallbacksCall {
        callbacks: rooted.as_ptr(),
        len: rooted.len(),
        this_value: &this_rooted,
    };
    unsafe {
        crate::js_async_hooks_provider_run_catching_with_this(
            async_id,
            this_val,
            0,
            call_deferred_callbacks,
            &mut call as *mut DeferredCallbacksCall as *mut std::ffi::c_void,
        ) as i32
    }
}

pub(crate) fn drain_deferred_close_for<T, F>(server_handle: i64, base_of: F) -> i32
where
    T: Send + Sync + 'static,
    F: FnOnce(&mut T) -> &mut HttpServer,
{
    let (callbacks, async_id) = match get_handle_mut::<T>(server_handle) {
        Some(server) => {
            let base = base_of(server);
            let was_active = server_is_active(base);
            // A SCHED_RR worker's adopted connections are nobody's children:
            // its unanswered requests are what `'close'` waits for.
            let unanswered = !(base.pending.is_empty() && base.in_flight.is_empty())
                && perry_ext_net::native_transport::server_link(base.transport_listener).is_err();
            if unanswered || base.pending_close_emit == 0 {
                return 0;
            }
            base.pending_close_emit -= 1;
            let callbacks = take_server_event_listeners(base, "close");
            let once = std::mem::take(&mut base.deferred_close_cbs);
            if let Some(listeners) = base.listeners.get_mut("close") {
                for callback in once {
                    if let Some(index) = listeners.iter().position(|it| it.callback == callback) {
                        listeners.remove(index);
                    }
                }
            }
            base.finish_activity_change(was_active);
            let async_id = std::mem::take(&mut base.async_id);
            (callbacks, async_id)
        }
        None => return 0,
    };
    let this_value = crate::server::http2_server::object::value(server_handle);
    let scope = perry_ffi::TransientRootScope::enter();
    let callbacks = scope.root_addrs(&callbacks);
    let this_rooted = scope.root_nanbox(this_value);
    let mut call = DeferredCallbacksCall {
        callbacks: callbacks.as_ptr(),
        len: callbacks.len(),
        this_value: &this_rooted,
    };
    unsafe {
        crate::js_async_hooks_provider_run_catching_with_this(
            async_id,
            this_value,
            1,
            call_deferred_callbacks,
            &mut call as *mut DeferredCallbacksCall as *mut std::ffi::c_void,
        ) as i32
    }
}
pub(super) fn server_is_active(s: &HttpServer) -> bool {
    // #5011 — an `unref()`ed server no longer keeps the event loop alive
    // just by being bound, so a quietly-listening unref'd server lets the
    // process exit (Node semantics). Pending listen callbacks and queued
    // requests below still keep the loop alive long enough to flush any
    // in-flight work.
    if s.listening && s.refed {
        return true;
    }
    // #4903 — a queued `'listening'` emit / listen callback must keep the
    // loop alive until the pump fires it, even if `close()` already ran.
    if s.pending_listening_emit
        || (!s.deferred_listen_cbs.is_empty() && !s.listen_failed)
        || s.pending_close_emit > 0
        || s.pending_error_emit.is_some()
        || !s.pending_client_errors.is_empty()
    {
        return true;
    }
    false
}

// ── A failed `listen()` ─────────────────────────────────────────────────────

/// A `listen()` that failed before the server ever listened, carried to the
/// main thread so the `'error'` event fires where Node fires it.
///
/// Node emits `'error'` on the server **asynchronously** — measured on 26.5.1,
/// the order is `after-listen-call, error`, `'listening'` never fires, the
/// `listen(cb)` callback never runs and `server.listening` stays false. So this
/// is queued exactly like `'listening'` and `'close'` are, and drained by the
/// same pump.
#[derive(Clone, Debug)]
pub struct ListenError {
    /// Node's `err.code`, e.g. `"EADDRINUSE"`.
    pub code: String,
    /// Node's `err.errno` — the negated OS code (`-98` for EADDRINUSE on Linux).
    pub errno: i32,
    /// Node's `err.syscall`, always `"listen"` here.
    pub syscall: String,
    /// Node's `err.address` — the host that was being bound.
    pub address: String,
    /// Node's `err.port`, -1 for a path.
    pub port: i32,
}

struct DeferredErrorCall {
    callbacks: *const perry_ffi::TransientRootedAddr,
    len: usize,
    error: *const ListenError,
    /// The rooted receiver: the emitting server (see `DeferredCallbacksCall`).
    this_value: *const perry_ffi::TransientRootedNanbox,
}

unsafe extern "C" fn call_deferred_error_callbacks(data: *mut std::ffi::c_void) -> f64 {
    unsafe {
        let call = &*(data as *const DeferredErrorCall);
        let callbacks = std::slice::from_raw_parts(call.callbacks, call.len);
        // The error value is built and rooted HERE, not by the caller: each
        // `call1` can run arbitrary JS and collect, so the value is re-read from
        // its root slot for every listener rather than carried in a bare local.
        let roots = perry_ffi::TransientRootScope::enter();
        let failed = &*call.error;
        let error = roots.root_nanbox(perry_ext_net::listen_error_value(
            &failed.code,
            failed.errno,
            &failed.syscall,
            &failed.address,
            failed.port,
        ));
        if callbacks.is_empty() {
            perry_ext_net::native_transport::uncaught(error.get());
        }
        let listeners: Vec<i64> = callbacks.iter().map(|callback| callback.get()).collect();
        let this = (*call.this_value).get();
        crate::server::http2_server::emit(this, &listeners, || [error.get()]);
        listeners.len() as f64
    }
}

/// Record a failed `listen()` for the pump to emit as `'error'`.
pub(crate) fn queue_deferred_error_emit(s: &mut HttpServer, err: ListenError) {
    // Node never emits `'listening'` for a listen that failed, and the
    // `listen(cb)` callback never runs, so a queued one is dropped here.
    let was_active = server_is_active(s);
    s.pending_listening_emit = false;
    s.listening = false;
    s.pending_error_emit = Some(err);
    s.finish_activity_change(was_active);
}

/// Queue a failed `listen()` from a `turnloop_net::NetError`.
pub(crate) fn queue_listen_error_parts(
    server_handle: i64,
    address: &str,
    port: impl Into<i32>,
    code: &str,
    errno: i32,
    syscall: &str,
) {
    let errno = if errno != 0 {
        errno
    } else {
        // `errno_for_code` returns libuv's errno, which is what Node reports.
        perry_ffi::turnloop_net::errno_for_code(code)
    };
    let err = ListenError {
        code: code.to_string(),
        errno,
        syscall: if syscall.is_empty() {
            "listen".to_string()
        } else {
            syscall.to_string()
        },
        address: address.to_string(),
        port: port.into(),
    };
    if let Some(s) = get_handle_mut::<HttpServer>(server_handle) {
        queue_deferred_error_emit(s, err);
        return;
    }
    if let Some(s) = get_handle_mut::<crate::server::http2_server::Http2SecureServer>(server_handle)
    {
        queue_deferred_error_emit(&mut s.base, err);
    }
}

/// Fire a server's queued `'error'` listeners, with implicit `this` bound to
/// the server — on the pump's tick, never inside `listen()`, because Node emits
/// it asynchronously (measured: `after-listen-call, error`).
///
/// An `'error'` with no listener is uncaught, as Node's EventEmitter throws it.
fn drain_deferred_error_for<T, F>(server_handle: i64, base_of: F) -> i32
where
    T: Send + Sync + 'static,
    F: FnOnce(&mut T) -> &mut HttpServer,
{
    let (cbs, async_id, error): (Vec<i64>, u64, ListenError) =
        match get_handle_mut::<T>(server_handle) {
            Some(t) => {
                let s = base_of(t);
                let was_active = server_is_active(s);
                let Some(error) = s.pending_error_emit.take() else {
                    return 0;
                };
                s.finish_activity_change(was_active);
                let snapshot = take_server_event_listeners(s, "error");
                (snapshot, s.async_id, error)
            }
            None => return 0,
        };
    let this_val = crate::server::http2_server::object::value(server_handle);
    let scope = perry_ffi::TransientRootScope::enter();
    let rooted = scope.root_addrs(&cbs);
    let this_rooted = scope.root_nanbox(this_val);
    let mut call = DeferredErrorCall {
        callbacks: rooted.as_ptr(),
        len: rooted.len(),
        error: &error as *const ListenError,
        this_value: &this_rooted,
    };
    unsafe {
        crate::js_async_hooks_provider_run_catching_with_this(
            async_id,
            this_val,
            0,
            call_deferred_error_callbacks,
            &mut call as *mut DeferredErrorCall as *mut std::ffi::c_void,
        ) as i32
    }
}

#[cfg(test)]
mod listen_error_tests {
    use super::*;

    fn err(code: &str, address: &str, port: u16) -> ListenError {
        ListenError {
            code: code.to_string(),
            errno: -98,
            syscall: "listen".to_string(),
            address: address.to_string(),
            port: port.into(),
        }
    }

    /// A `listen(cb)` whose bind was posted to the loop's owner registers its
    /// callback up front (so the scanner roots it) without arming the
    /// `'listening'` emit; a bind that then fails must take the callback back
    /// out, or `server_is_active` would keep the process alive for it forever
    /// and a later `'listening'` emit would still run it.
    #[test]
    fn a_withdrawn_listen_callback_leaves_nothing_behind() {
        let mut server = HttpServer::with_handler(0);
        server.add_listener("listening", 11, false, false);
        register_listen_callback(&mut server, 22);
        assert!(
            !server.pending_listening_emit,
            "registering must not arm the emit; only a successful bind does"
        );
        assert_eq!(server.callbacks("listening"), vec![11, 22]);
        assert!(server_is_active(&server));

        keep_listen_callbacks(&mut server);
        assert_eq!(server.callbacks("listening"), vec![11, 22]);
        assert!(
            !server_is_active(&server),
            "nothing is owed until a listen()"
        );

        withdraw_listen_callbacks(&mut server);
        assert!(server.deferred_listen_cbs.is_empty());
        assert_eq!(
            server.callbacks("listening"),
            vec![11],
            "a listener the program added itself must survive"
        );
        assert!(!server_is_active(&server));
    }

    /// A failed listen never became a listening server, so a `'listening'`
    /// emit queued before the bind was attempted must not survive it — Node
    /// fires `'error'` and nothing else.
    #[test]
    fn queueing_an_error_cancels_a_pending_listening_emit() {
        let mut server = HttpServer::with_handler(0);
        queue_deferred_listening_emit(&mut server);
        server.set_listening(true);
        queue_deferred_error_emit(&mut server, err("EADDRINUSE", "127.0.0.1", 47421));
        assert!(!server.pending_listening_emit);
        assert!(!server.listening);
        assert!(server.pending_error_emit.is_some());
        assert!(
            server_is_active(&server),
            "the queued 'error' must keep the loop alive until the pump emits it"
        );
    }
}
