//! Per-agent TLS event delivery and active-handle accounting.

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
    // The second question can read the heap: not under the lock.
    let ours = sockets().lock().unwrap().contains_key(&handle);
    ours || perry_runtime::tls::is_tls_client_handle(handle)
}

fn take_tick(socket_id: i64) -> Option<flow::Tick> {
    let agent = current_agent();
    let mut pending = pending_events().lock().unwrap();
    let at = pending.iter().position(|(owner, event)| {
        *owner == agent && matches!(event, PendingTlsEvent::SocketFlow(id, _) if *id == socket_id)
    })?;
    match pending.remove(at) {
        (_, PendingTlsEvent::SocketFlow(_, tick)) => Some(tick),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_process_pending() -> i32 {
    unsafe {
        let agent = current_agent();
        let events: Vec<_> = pending_events()
            .lock()
            .unwrap()
            .extract_if(.., |(owner, _)| *owner == agent)
            .collect();
        let count = events.len() as i32;
        for (_, event) in events {
            match event {
                PendingTlsEvent::ServerListening(id) => {
                    // `close()` can come before its turn.
                    let open = servers().lock().unwrap().get(&id).map(|s| s.listening);
                    if open != Some(true) {
                        continue;
                    }
                    notify(id, &"listening".into(), &[]);
                }
                PendingTlsEvent::ServerSecureConnection(server_id, socket_id) => {
                    turnloop_server::announce(socket_id, || {
                        for name in ["secureConnection", "connection"] {
                            notify(server_id, &name.into(), &[nanbox_handle(socket_id)]);
                        }
                    });
                }
                PendingTlsEvent::ServerClose(server_id) => {
                    notify(server_id, &"close".into(), &[]);
                    if let Some(server) = servers().lock().unwrap().remove(&server_id) {
                        liveness::step(server.owner, liveness::server_keeps_alive(&server), false);
                    }
                    clear_listeners(server_id);
                    tls_handle_ended(server_id);
                }
                PendingTlsEvent::HandleEnded(handle) => {
                    release_ended_handle(handle);
                    continue;
                }
                PendingTlsEvent::ServerDrop(server_id, addresses) => {
                    let data = addresses.map(|addresses| dropped_connection(addresses));
                    notify(server_id, &"drop".into(), data.as_slice());
                }
                PendingTlsEvent::ServerListenError(id, failure) => {
                    let error = perry_ext_net::listen_error_value(
                        failure.code,
                        failure.errno,
                        failure.syscall,
                        &failure.address,
                        failure.port,
                    );
                    if listens(id, &"error".into()) {
                        notify(id, &"error".into(), &[error]);
                    } else {
                        perry_ext_net::native_transport::uncaught(error);
                    }
                }
                PendingTlsEvent::ServerError(id, msg) => {
                    notify(id, &"error".into(), &[build_error_object(&msg)]);
                }
                PendingTlsEvent::SocketError(id, failure) => flow::on_error(id, &failure),
                PendingTlsEvent::ServerAsksName(server_id, socket_id, name) => {
                    callbacks::ask_name(server_id, socket_id, &name);
                }
                PendingTlsEvent::ServerTlsClientError(server_id, socket_id, msg, code) => {
                    let err = flow::refusal(socket_id)
                        .unwrap_or_else(|| build_error_object_with_code(&msg, code.as_deref()));
                    notify(
                        server_id,
                        &"tlsClientError".into(),
                        &[err, nanbox_handle(socket_id)],
                    );
                }
                PendingTlsEvent::SocketData(id, bytes) => {
                    flow::on_data(id, bytes);
                }
                PendingTlsEvent::SocketEnd(id) => {
                    // What the data before it queued runs first, as in Node.
                    while let Some(tick) = take_tick(id) {
                        flow::on_tick(id, tick);
                        run_poll_callback_checkpoint();
                    }
                    flow::on_end(id);
                }
                PendingTlsEvent::SocketFlow(id, tick) => flow::on_tick(id, tick),
                PendingTlsEvent::SocketWrote(id, write) => flow::on_wrote(id, write),
                PendingTlsEvent::SocketFinish(id) => flow::on_finish(id),
                PendingTlsEvent::SocketLateWrite(id) => flow::on_late_write(id),
                event @ (PendingTlsEvent::SocketClose(socket_id)
                | PendingTlsEvent::SocketGone(socket_id)) => {
                    if matches!(event, PendingTlsEvent::SocketClose(_)) {
                        let failed = flow::on_close(socket_id);
                        notify(socket_id, &"close".into(), &[failed]);
                        run_poll_callback_checkpoint();
                    }
                    if flow::owes_callbacks(socket_id) {
                        push_tls_event(PendingTlsEvent::SocketGone(socket_id));
                        continue;
                    }
                    let socket = sockets().lock().unwrap().remove(&socket_id);
                    if let Some(socket) = socket {
                        liveness::step(socket.owner, liveness::socket_keeps_alive(&socket), false);
                        flow::keep(socket_id, &socket);
                    }
                    clear_listeners(socket_id);
                    tls_handle_ended(socket_id);
                }
            }
            // Each event is a callback of its own: its ticks and microtasks run
            // before the next one, as in Node.
            run_poll_callback_checkpoint();
        }
        count
    }
}

pub fn js_tls_has_active_handles() -> i32 {
    let agent = current_agent();
    if pending_events()
        .lock()
        .unwrap()
        .iter()
        .any(|(owner, _)| *owner == agent)
    {
        return 1;
    }
    // turnloop P0: O(1) (`tls/liveness.rs`); debug builds re-derive the count.
    #[cfg(debug_assertions)]
    liveness::debug_verify(agent);
    i32::from(liveness::any(agent))
}
