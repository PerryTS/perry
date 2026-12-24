//! Main-thread TLS event delivery and active-handle accounting.

use super::*;
use perry_runtime::promise::microtasks::run_poll_callback_checkpoint;

pub fn record_tls_client_handle(handle: i64) {
    if handle <= 0 {
        return;
    }
    crate::common::async_bridge::ensure_pump_registered();
    ensure_tls_gc_scanner_registered();
    if !perry_runtime::tls::is_tls_client_handle(handle) {
        unsafe {
            perry_runtime::tls::js_tls_client_record_start(
                handle,
                undefined(),
                std::ptr::null(),
                0,
            );
        }
    }
}

pub fn is_tls_server_handle(handle: i64) -> bool {
    servers().lock().unwrap().contains_key(&handle)
}

pub fn is_tls_socket_handle(handle: i64) -> bool {
    sockets().lock().unwrap().contains_key(&handle)
        || perry_runtime::tls::is_tls_client_handle(handle)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_tls_process_pending() -> i32 {
    let mut events = {
        let mut pending = pending_events().lock().unwrap();
        std::mem::take(&mut *pending)
    };
    let count = events.len() as i32;
    for event in events.drain(..) {
        match event {
            PendingTlsEvent::ServerListening(id) => {
                emit(id, &"listening".into(), &[], true);
            }
            PendingTlsEvent::ServerSecureConnection(server_id, socket_id) => {
                for name in ["secureConnection", "connection"] {
                    emit(server_id, &name.into(), &[nanbox_handle(socket_id)], true);
                }
            }
            PendingTlsEvent::ServerClose(server_id) => {
                emit(server_id, &"close".into(), &[], true);
                if let Some(server) = servers().lock().unwrap().remove(&server_id) {
                    liveness::step(liveness::server_keeps_alive(&server), false);
                }
                clear_listeners(server_id);
            }
            PendingTlsEvent::ServerError(id, msg) | PendingTlsEvent::SocketError(id, msg) => {
                emit(id, &"error".into(), &[build_error_object(&msg)], true);
            }
            PendingTlsEvent::ServerTlsClientError(server_id, socket_id, msg, code) => {
                let err = build_error_object_with_code(&msg, code.as_deref());
                emit(
                    server_id,
                    &"tlsClientError".into(),
                    &[err, nanbox_handle(socket_id)],
                    true,
                );
            }
            PendingTlsEvent::SocketData(id, bytes) => {
                emit(id, &"data".into(), &[buffer_from_bytes(&bytes)], true);
            }
            PendingTlsEvent::SocketEnd(id) => {
                emit(id, &"end".into(), &[], true);
                // What a tick or a microtask of a listener writes is sent too.
                run_poll_callback_checkpoint();
                turnloop_server::after_end(id);
            }
            event @ (PendingTlsEvent::SocketClose(socket_id)
            | PendingTlsEvent::SocketGone(socket_id)) => {
                if matches!(event, PendingTlsEvent::SocketClose(_)) {
                    emit(socket_id, &"close".into(), &[], true);
                }
                if let Some(socket) = sockets().lock().unwrap().remove(&socket_id) {
                    liveness::step(liveness::socket_keeps_alive(&socket), false);
                }
                clear_listeners(socket_id);
            }
        }
        // Each event is a callback of its own: its ticks and microtasks run
        // before the next one, as in Node.
        run_poll_callback_checkpoint();
    }
    count
}

pub fn js_tls_has_active_handles() -> i32 {
    if !pending_events().lock().unwrap().is_empty() {
        return 1;
    }
    // turnloop P0: O(1) (`tls/liveness.rs`); debug builds re-derive the count.
    #[cfg(debug_assertions)]
    liveness::debug_verify();
    i32::from(liveness::any())
}
