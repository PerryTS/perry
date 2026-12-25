//! turnloop P0: O(1) TLS keep-alive.
//!
//! `js_tls_has_active_handles` runs on every event-loop turn once the stdlib
//! pump is registered, so it must not walk every TLS server and socket under
//! their locks. `KEEPALIVE` counts, per agent, exactly the records that walk would find:
//! servers that are listening or draining connections after `close()`, and
//! server-side sockets with a live turnloop transport. Every state change a record
//! makes is bracketed by `keeps_alive` before and after, under that record's
//! map lock, and every removal releases what the record held.

use super::{AgentId, TlsServerState, TlsSocketState};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Per agent; an agent without such records has no entry. Taken last, after a
/// record's map lock.
static KEEPALIVE: Mutex<BTreeMap<AgentId, usize>> = Mutex::new(BTreeMap::new());

fn keepalive() -> MutexGuard<'static, BTreeMap<AgentId, usize>> {
    KEEPALIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) fn server_keeps_alive(server: &TlsServerState) -> bool {
    server.listening || (server.closing && server.active_connections > server.quiet_connections)
}

pub(super) fn socket_keeps_alive(socket: &TlsSocketState) -> bool {
    socket.server_side && socket.live_transport && !socket.quiet
}

/// Apply the transition of one of `owner`'s records from `before` to `after`.
pub(super) fn step(owner: AgentId, before: bool, after: bool) {
    match (before, after) {
        (false, true) => *keepalive().entry(owner).or_default() += 1,
        (true, false) => {
            let mut counts = keepalive();
            let count = counts.get(&owner).copied().unwrap_or(0);
            debug_assert!(count > 0, "TLS keep-alive count underflow");
            if count > 1 {
                counts.insert(owner, count - 1);
            } else {
                counts.remove(&owner);
            }
        }
        _ => {}
    }
}

/// Forget an agent whose records are gone.
pub(super) fn retire(agent: AgentId) {
    keepalive().remove(&agent);
}

/// Note whether a socket has nothing left to receive or send, which keeps no
/// loop alive while the program does not read what is held.
pub(super) fn set_quiet(socket_id: i64, quiet: bool) {
    let changed = {
        let mut sockets = super::sockets().lock().unwrap();
        let Some(socket) = sockets.get_mut(&socket_id).filter(|s| s.quiet != quiet) else {
            return;
        };
        let before = socket_keeps_alive(socket);
        socket.quiet = quiet;
        step(socket.owner, before, socket_keeps_alive(socket));
        socket.server_handle
    };
    let mut servers = super::servers().lock().unwrap();
    if let Some(server) = changed.and_then(|server| servers.get_mut(&server)) {
        update_server(server, |server| {
            let count = server.quiet_connections;
            server.quiet_connections = if quiet {
                count + 1
            } else {
                count.saturating_sub(1)
            };
        });
    }
}

/// Mutate a server record, keeping the count in step. Call with the lock held.
pub(super) fn update_server<R>(
    server: &mut TlsServerState,
    change: impl FnOnce(&mut TlsServerState) -> R,
) -> R {
    let before = server_keeps_alive(server);
    let result = change(server);
    step(server.owner, before, server_keeps_alive(server));
    result
}

pub(super) fn any(agent: AgentId) -> bool {
    keepalive().contains_key(&agent)
}

#[cfg(debug_assertions)]
pub(super) fn debug_verify(agent: AgentId) {
    let servers = super::servers()
        .lock()
        .unwrap()
        .values()
        .filter(|s| s.owner == agent && server_keeps_alive(s))
        .count();
    let sockets = super::sockets()
        .lock()
        .unwrap()
        .values()
        .filter(|s| s.owner == agent && socket_keeps_alive(s))
        .count();
    debug_assert_eq!(
        keepalive().get(&agent).copied().unwrap_or(0),
        servers + sockets,
        "TLS keep-alive count drifted from its registries"
    );
}

#[cfg(test)]
pub(super) fn count_for_test() -> usize {
    let agent = super::current_agent();
    keepalive().get(&agent).copied().unwrap_or(0)
}
