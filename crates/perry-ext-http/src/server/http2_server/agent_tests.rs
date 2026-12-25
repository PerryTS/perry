//! Agents with HTTP/2 sessions in the shared event queue: each delivers and is
//! kept alive by its own events only.

use super::*;
use perry_runtime::agent::{enter_worker_agent, retire_agent};

fn queued(session: i64) -> usize {
    let queue = H2_PENDING_EVENTS.lock().unwrap();
    queue
        .iter()
        .filter(|(_, event)| pump::event_handles(event).0 == Some(session))
        .count()
}

/// A session of the calling agent with its `'close'` queued.
fn closing_session() -> i64 {
    ensure_gc_scanner_registered();
    let mut session = test_client_session(0);
    session.close_emitted = false;
    let session = register_handle(session);
    push_h2_event(Http2PendingEvent::ClientClose {
        session_handle: session,
    });
    session
}

fn close_emitted(session: i64) -> bool {
    perry_ffi::get_handle::<Http2SessionHandle>(session).is_none_or(|s| s.close_emitted)
}

fn on_another_agent(run: impl FnOnce() + Send + 'static) {
    std::thread::spawn(|| {
        let agent = enter_worker_agent();
        run();
        retire_agent(agent);
    })
    .join()
    .unwrap();
}

#[test]
fn an_agent_delivers_and_waits_for_its_own_events_only() {
    on_another_agent(|| {
        let session = closing_session();
        on_another_agent(move || {
            assert!(!has_active_h2_clients());
            let own = closing_session();
            assert!(has_active_h2_clients());
            assert_eq!(process_pending_h2_events(), 1);
            assert!(close_emitted(own) && !close_emitted(session));
        });
        assert!(has_active_h2_clients());
        assert_eq!(queued(session), 1);
        assert_eq!(process_pending_h2_events(), 1);
        assert!(close_emitted(session));
        assert_eq!(queued(session), 0);
    });
}

#[test]
fn a_retired_agent_leaves_only_the_events_of_the_others() {
    on_another_agent(|| {
        let session = closing_session();
        let (send, receive) = std::sync::mpsc::channel();
        on_another_agent(move || send.send(closing_session()).unwrap());
        assert_eq!(queued(receive.recv().unwrap()), 0);
        assert_eq!(queued(session), 1);
        assert_eq!(process_pending_h2_events(), 1);
    });
}
