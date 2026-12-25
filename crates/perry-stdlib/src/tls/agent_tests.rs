//! Two agents with TLS servers in the shared tables: each delivers, scans and
//! is kept alive by its own entries only.

use super::*;
use perry_runtime::agent::{enter_agent_for_test, enter_worker_agent, retire_agent};

fn scanned(agent: AgentId) -> Vec<i64> {
    enter_agent_for_test(agent);
    let mut found = Vec::new();
    let mut record = |value: f64| found.push((value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64);
    scan_tls_roots_mut(&mut perry_runtime::gc::RuntimeRootVisitor::for_copy(
        &mut record,
    ));
    found.sort_unstable();
    found
}

/// A listening server with two (never called) closures, and its close queued.
fn closing_server(agent: AgentId, closures: [i64; 2]) -> i64 {
    enter_agent_for_test(agent);
    let id = thread_exit_probe::insert_server_for_test(closures[0], closures[1]);
    let mut all = servers().lock().unwrap();
    liveness::update_server(all.get_mut(&id).unwrap(), |server| server.listening = true);
    drop(all);
    push_tls_event(PendingTlsEvent::ServerClose(id));
    id
}

fn queued(agent: AgentId) -> usize {
    let pending = pending_events().lock().unwrap();
    pending.iter().filter(|(owner, _)| *owner == agent).count()
}

#[test]
fn each_agent_has_its_own_tls_events_roots_and_keep_alive() {
    let a = enter_worker_agent();
    let b = enter_worker_agent();
    let idle = enter_worker_agent();
    let server_a = closing_server(a, [0x1000, 0x2000]);
    let server_b = closing_server(b, [0x3000, 0x4000]);

    assert_eq!(scanned(a), [0x1000, 0x2000]);
    assert_eq!(scanned(b), [0x3000, 0x4000]);
    assert!(scanned(idle).is_empty());

    enter_agent_for_test(idle);
    assert_eq!(js_tls_has_active_handles(), 0);
    // SAFETY: no listener for 'close' is registered, so no closure runs.
    assert_eq!(unsafe { js_tls_process_pending() }, 0);

    enter_agent_for_test(a);
    assert_eq!(js_tls_has_active_handles(), 1);
    // SAFETY: as above.
    assert_eq!(unsafe { js_tls_process_pending() }, 1);
    // The close queued the release of the record.
    assert_eq!(queued(a), 1);
    // SAFETY: as above.
    assert_eq!(unsafe { js_tls_process_pending() }, 1);
    assert_eq!(js_tls_has_active_handles(), 0);
    assert!(!is_tls_server_handle(server_a));
    assert!(is_tls_server_handle(server_b));
    assert_eq!((queued(a), queued(b)), (0, 1));

    enter_agent_for_test(b);
    assert_eq!(js_tls_has_active_handles(), 1);
    // A second server keeps `b` alive by its record alone.
    let second = closing_server(b, [0x5000, 0x6000]);
    pending_events()
        .lock()
        .unwrap()
        .retain(|(owner, _)| *owner != b);
    assert_eq!(js_tls_has_active_handles(), 1);
    assert_eq!(scanned(b), [0x3000, 0x4000, 0x5000, 0x6000]);

    for agent in [idle, a, b] {
        enter_agent_for_test(agent);
        retire_agent(agent);
    }
    assert!(!is_tls_server_handle(second));
}

#[test]
fn a_retired_agent_leaves_nothing_in_the_tls_tables() {
    let a = enter_worker_agent();
    let b = enter_worker_agent();
    let server_a = closing_server(a, [0x1000, 0x2000]);
    let server_b = closing_server(b, [0x3000, 0x4000]);
    enter_agent_for_test(a);
    retire_agent(a);
    assert!(!is_tls_server_handle(server_a));
    assert!(!thread_exit_probe::listener_present(server_a, 0x2000));
    assert_eq!((queued(a), js_tls_has_active_handles()), (0, 0));
    assert!(is_tls_server_handle(server_b));
    assert!(thread_exit_probe::listener_present(server_b, 0x4000));
    assert_eq!(scanned(b), [0x3000, 0x4000]);
    assert_eq!((queued(b), js_tls_has_active_handles()), (1, 1));
    retire_agent(b);
    assert_eq!(queued(b), 0);
}
