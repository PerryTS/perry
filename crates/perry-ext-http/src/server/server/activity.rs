//! Server liveness is maintained when its existing state changes. No handle
//! enumeration and no remembered active bit: the state is the authority.
use super::{deferred_events::server_is_active, HttpServer};
use crate::server::client_error::ClientError;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock};

// Primary-agent pump threads share the primary count. Worker servers retain
// their creator's counter, so destruction on another thread decrements the
// right agent and never keeps that thread's agent alive.
static PRIMARY: LazyLock<Arc<AtomicUsize>> = LazyLock::new(|| Arc::new(AtomicUsize::new(0)));
thread_local! {
    static WORKER: Arc<AtomicUsize> = Arc::new(AtomicUsize::new(0));
}

pub(crate) fn current_count() -> Arc<AtomicUsize> {
    if perry_ffi::agent_post::current_agent() == 0 {
        Arc::clone(&PRIMARY)
    } else {
        WORKER.with(Arc::clone)
    }
}

pub(crate) fn has_active_servers() -> bool {
    if perry_ffi::agent_post::current_agent() == 0 {
        PRIMARY.load(Ordering::Relaxed) != 0
    } else {
        WORKER.with(|count| count.load(Ordering::Relaxed) != 0)
    }
}

impl HttpServer {
    pub(crate) fn finish_activity_change(&self, was_active: bool) {
        match (was_active, server_is_active(self)) {
            (false, true) => {
                self.activity_count.fetch_add(1, Ordering::Relaxed);
            }
            (true, false) => {
                self.activity_count.fetch_sub(1, Ordering::Relaxed);
            }
            _ => {}
        }
    }

    pub(crate) fn set_listening(&mut self, listening: bool) {
        let before = server_is_active(self);
        self.listening = listening;
        self.finish_activity_change(before);
    }

    /// Mutate the queued `'clientError'`s, which keep the server active.
    pub(crate) fn with_client_errors<R>(
        &mut self,
        f: impl FnOnce(&mut std::collections::VecDeque<ClientError>) -> R,
    ) -> R {
        let before = server_is_active(self);
        let result = f(&mut self.pending_client_errors);
        self.finish_activity_change(before);
        result
    }

    pub(crate) fn set_refed(&mut self, refed: bool) {
        let before = server_is_active(self);
        self.refed = refed;
        self.finish_activity_change(before);
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        if server_is_active(self) {
            self.activity_count.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::deferred_events::*;
    use super::*;

    // The primary count is shared by every primary-agent thread, and every
    // test thread is one, so exact deltas on it race with parallel tests.
    // Worker agents own a thread-local count: tests that assert exact
    // values run as a worker agent on their own thread.
    fn on_private_agent(body: impl FnOnce() + Send + 'static) {
        std::thread::spawn(move || {
            perry_runtime::agent::enter_worker_agent();
            body();
        })
        .join()
        .unwrap();
    }

    #[test]
    fn activity_count_covers_ref_deferred_close_and_removal() {
        on_private_agent(|| {
            let count = current_count();
            assert_eq!(count.load(Ordering::Relaxed), 0);
            let mut server = HttpServer::with_handler(0);
            server.set_listening(true);
            server.set_listening(true);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            server.set_refed(false);
            assert_eq!(count.load(Ordering::Relaxed), 0);
            queue_deferred_listening_emit(&mut server);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            server.set_listening(false);
            queue_deferred_close_emit(&mut server);
            let handle = perry_ffi::register_handle(server);
            assert_eq!(drain_deferred_listen_for::<HttpServer, _>(handle, |s| s), 0);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            assert_eq!(drain_deferred_close_for::<HttpServer, _>(handle, |s| s), 0);
            assert_eq!(count.load(Ordering::Relaxed), 0);
            assert!(perry_ffi::drop_handle(handle));
            assert!(!perry_ffi::handle_exists(handle));

            let mut server = HttpServer::with_handler(0);
            server.with_client_errors(|errors| {
                errors.push_back(ClientError {
                    exchange_slot: None,
                    socket: 0.0,
                    code: "HPE_INVALID_EOF_STATE".into(),
                    kind: crate::server::client_error::ClientErrorKind::Timeout,
                    read_ended: true,
                    head_sent: false,
                })
            });
            assert_eq!(count.load(Ordering::Relaxed), 1);
            server.with_client_errors(|errors| errors.clear());
            assert_eq!(count.load(Ordering::Relaxed), 0);

            // Removal must also release an active server, including wrappers.
            let mut server = HttpServer::with_handler(0);
            server.set_listening(true);
            let handle = perry_ffi::register_handle(server);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            assert!(perry_ffi::drop_handle(handle));
            assert_eq!(count.load(Ordering::Relaxed), 0);
        });
    }

    /// `close(cb)` on a server whose transport still drains owes nothing yet:
    /// the pump finds no emit, and the callback alone keeps no loop alive.
    #[test]
    fn a_close_callback_waits_for_the_drained_transport() {
        on_private_agent(|| {
            let count = current_count();
            let mut server = HttpServer::with_handler(0);
            // A slot no drain in this test reaches with a live closure.
            register_close_callback(&mut server, 8);
            let handle = perry_ffi::register_handle(server);
            assert_eq!(count.load(Ordering::Relaxed), 0);
            assert_eq!(drain_deferred_close_for::<HttpServer, _>(handle, |s| s), 0);
            let server = perry_ffi::get_handle_mut::<HttpServer>(handle).unwrap();
            assert_eq!(server.deferred_close_cbs, [8]);
            assert_eq!(server.listeners["close"], [8]);
            queue_deferred_close_emit(server);
            assert_eq!(count.load(Ordering::Relaxed), 1);
            assert!(perry_ffi::drop_handle(handle));
            assert_eq!(count.load(Ordering::Relaxed), 0);
        });
    }

    #[test]
    fn activity_count_does_not_include_another_agents_servers() {
        // Each agent's servers retain that agent's own counter; a server
        // only ever adjusts the counter it retained at creation.
        let primary = current_count();
        let server = std::thread::spawn(|| {
            perry_runtime::agent::enter_worker_agent();
            let mut server = HttpServer::with_handler(0);
            server.set_listening(true);
            assert!(has_active_servers());
            server
        })
        .join()
        .unwrap();
        assert!(!Arc::ptr_eq(&server.activity_count, &primary));
        let worker_count = Arc::clone(&server.activity_count);
        assert_eq!(worker_count.load(Ordering::Relaxed), 1);
        drop(server);
        assert_eq!(worker_count.load(Ordering::Relaxed), 0);
        // A second primary pump thread observes the primary's same count.
        // Other tests also hold primary servers, so only this server's
        // contribution is asserted, not the absolute value.
        let mut server = HttpServer::with_handler(0);
        server.set_listening(true);
        assert!(Arc::ptr_eq(&server.activity_count, &primary));
        assert!(Arc::ptr_eq(
            &std::thread::spawn(current_count).join().unwrap(),
            &primary
        ));
        assert!(std::thread::spawn(has_active_servers).join().unwrap());
        drop(server);
    }

    #[test]
    fn a_finished_exchange_keeps_its_request_readable_and_removes_its_response() {
        use super::super::in_flight::finalize_request_handles;
        use crate::server::request::IncomingMessage;
        use crate::server::response::ServerResponse;
        let mut message = IncomingMessage::new(
            "POST".into(),
            "/".into(),
            Default::default(),
            Vec::new(),
            b"{}".to_vec(),
            String::new(),
            0,
        );
        message.listeners.insert("data".into(), vec![1]);
        let request = perry_ffi::register_handle(message);
        let response = perry_ffi::register_handle(ServerResponse::new());
        finalize_request_handles(
            crate::server::request::handle_to_pointer_f64(request),
            crate::server::request::handle_to_pointer_f64(response),
            true,
        );
        let message = crate::server::request::message(request)
            .expect("the collector, not the exchange, releases the request");
        assert_eq!(message.method, "POST");
        assert!(message.close_emitted && message.destroyed && message.complete);
        assert!(message.listeners.is_empty() && message.body_bytes.is_empty());
        assert!(!perry_ffi::handle_exists(response));
        assert!(perry_ffi::drop_handle(request));
    }

    #[test]
    fn a_cancelled_exchange_gives_its_ids_back_once_no_value_names_them() {
        use super::super::in_flight::finalize_request_handles;
        use crate::server::request::{message, timer_response, IncomingMessage};
        use crate::server::response::ServerResponse;
        use perry_ffi::handle_lifecycle::{is_parked, observe_for_tests, trace_phase_for_tests};
        let boxed = |id: i64| crate::server::request::handle_to_pointer_f64(id);
        let mut request = IncomingMessage::new(
            "GET".into(),
            "/".into(),
            Default::default(),
            Vec::new(),
            Vec::new(),
            String::new(),
            0,
        );
        request.http2_compat = true;
        let request = perry_ffi::register_handle(request);
        let response = perry_ffi::register_handle(ServerResponse::new());
        crate::server::request::message_mut(request)
            .unwrap()
            .h2_response = response;
        finalize_request_handles(boxed(request), boxed(response), false);

        // A held request does not name the response, whose id can be another's.
        assert_eq!(message(request).unwrap().h2_response, 0);
        assert_eq!(timer_response(request), None);

        let trace = |held: &[i64]| {
            trace_phase_for_tests(0);
            for &id in held {
                assert!(observe_for_tests(boxed(id).to_bits()));
            }
            trace_phase_for_tests(1);
        };
        for _ in 0..3 {
            trace(&[response]);
        }
        assert!(is_parked(response), "a handler still holds the response");
        assert!(
            !perry_ffi::handle_exists(response),
            "a late call finds nothing"
        );
        assert!(!is_parked(request) && !perry_ffi::handle_exists(request));
        trace(&[]);
        assert!(!is_parked(response), "nothing names the id any more");
    }
}

/// Count client sessions with the same per-agent liveness total as servers.
pub(crate) fn new_session_count(active: bool) -> Arc<AtomicUsize> {
    let count = current_count();
    if active {
        count.fetch_add(1, Ordering::Relaxed);
    }
    count
}

impl crate::server::http2_server::Http2SessionHandle {
    pub(crate) fn mark_closed(&mut self) {
        self.mark_destroyed();
        self.closed = true;
    }

    /// The `'close'` listeners to run, in registration order. Each
    /// `close(cb)` callback is Node's `once('close', cb)`: its own entry is
    /// removed before it runs, and an `on('close', cb)` of the same function
    /// stays.
    pub(crate) fn take_close_listeners(&mut self) -> Vec<i64> {
        let once = std::mem::take(&mut self.close_callbacks);
        let listeners = self.listeners.entry("close".into()).or_default();
        let snapshot = listeners.clone();
        for callback in once {
            // `close(cb)` registers after the session's earlier listeners.
            if let Some(at) = listeners.iter().rposition(|&l| l == callback) {
                listeners.remove(at);
            }
        }
        snapshot
    }

    /// Node's `destroy()`: `destroyed` without `closed`, which only
    /// `close()` sets.
    pub(crate) fn mark_destroyed(&mut self) {
        if self.session_type == 1 && !self.destroyed {
            self.activity_count.fetch_sub(1, Ordering::Relaxed);
        }
        self.destroyed = true;
    }
}

impl Drop for crate::server::http2_server::Http2SessionHandle {
    fn drop(&mut self) {
        self.mark_closed();
    }
}
