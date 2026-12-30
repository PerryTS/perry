//! The property bag on the native record of a TLS server or socket.

use super::*;
use perry_runtime::agent::{enter_worker_agent, retire_agent};
use perry_runtime::gc::RuntimeHandleScope;
use perry_runtime::object::handle_expando::{handle_expando_get, handle_expando_set};

/// Two full collections: the first one ages an id that was just parked.
fn collect() {
    perry_runtime::gc::testing::collect_rooted_only(2);
}

/// The number in the object that `handle` holds as `payload`.
fn payload(handle: i64) -> Option<f64> {
    let object = pointer_addr(handle_expando_get(handle, "payload")?)?;
    Some(perry_runtime::object::js_object_get_field_f64(
        object as *mut ObjectHeader,
        0,
    ))
}

fn set_payload(handle: i64, value: f64) {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 1));
    perry_runtime::object::js_object_set_field_f64(object.get_raw_mut_ptr(), 0, value);
    let object = object.get_raw_mut_ptr::<ObjectHeader>();
    handle_expando_set(handle, "payload", js_nanbox_pointer(object as i64));
}

fn on_worker(run: impl FnOnce(AgentId) + Send + 'static) {
    let _serial = crate::common::handle::REGISTRATION_TEST_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let worker = std::thread::spawn(move || {
        perry_runtime::gc::gc_init();
        // Installs the process-wide hooks; idempotent.
        crate::common::dispatch::js_stdlib_init_dispatch();
        let agent = enter_worker_agent();
        run(agent);
        retire_agent(agent);
    });
    worker.join().unwrap();
}

#[test]
fn properties_live_as_long_as_the_server_or_a_reference_to_it() {
    on_worker(|_| {
        let id = thread_exit_probe::insert_server_for_test(0, 0);
        set_payload(id, 73.0);
        // Only the server's own state names it.
        collect();
        assert_eq!(payload(id), Some(73.0));

        let roots = RuntimeHandleScope::new();
        let server = roots.root_nanbox_f64(nanbox_handle(id));
        push_tls_event(PendingTlsEvent::ServerClose(id));
        // SAFETY: no listener for 'close' is registered, so no closure runs.
        while js_tls_process_pending() != 0 {}
        assert!(!is_tls_server_handle(id) && is_closed_tls_handle(id));
        collect();
        assert_eq!(payload(id), Some(73.0));
        set_payload(id, 74.0);
        assert_eq!(payload(id), Some(74.0));

        server.set_nanbox_f64(undefined());
        collect();
        assert!(!crate::common::handle::handle_exists(id));
        assert_eq!(payload(id), None);
    });
}

#[test]
fn an_answer_that_can_still_come_keeps_the_id_of_its_client() {
    on_worker(|_| {
        let id = new_tls_handle();
        let roots = RuntimeHandleScope::new();
        // A slice is named on the handle stack, which these collections read.
        let answer = roots.root_nanbox_f64_slice(&[callbacks::answer_function(id)]);
        release_ended_handle(id);
        collect();
        assert!(crate::common::handle::handle_exists(id));

        answer[0].set_nanbox_f64(undefined());
        collect();
        assert!(!crate::common::handle::handle_exists(id));
    });
}

#[test]
fn a_callback_is_a_value_that_the_collector_follows() {
    on_worker(|_| {
        let closure = perry_runtime::value::js_nanbox_get_pointer(callbacks::answer_function(1));
        let callback = JSValue::from_bits(callbacks::callback_value(closure).to_bits());
        assert!(callback.is_pointer() && !callback.is_handle());
    });
}

#[test]
fn an_id_starts_without_the_listeners_of_its_last_owner() {
    on_worker(|_| {
        let id = thread_exit_probe::insert_server_for_test(0, 0);
        servers().lock().unwrap().remove(&id);
        register_listener(id, "close".into(), 0, false, false);
        assert!(listeners::has_listener(id, 0, false));
        first_use(id);
        assert!(!listeners::has_listener(id, 0, false));
    });
}

#[test]
fn a_record_stays_until_its_queued_events_are_delivered() {
    on_worker(|_| {
        let id = thread_exit_probe::insert_server_for_test(0, 0);
        servers().lock().unwrap().remove(&id);
        tls_handle_ended(id);
        collect();
        assert!(is_closed_tls_handle(id));
        // SAFETY: the event runs no closure.
        while js_tls_process_pending() != 0 {}
        collect();
        assert!(!is_closed_tls_handle(id));
    });
}

#[test]
fn a_retired_agent_drops_its_records() {
    let (send, receive) = std::sync::mpsc::channel();
    on_worker(move |_| {
        let id = thread_exit_probe::insert_server_for_test(0, 0);
        set_payload(id, 73.0);
        // An accepted connection that never became a socket.
        let connection = new_tls_handle();
        send.send([id, connection]).unwrap();
    });
    for id in receive.recv().unwrap() {
        assert!(!crate::common::handle::handle_exists(id));
    }
}

#[test]
fn a_constructed_socket_ends_with_the_last_value_that_holds_it() {
    on_worker(|_| {
        // SAFETY: undefined arguments run no user code.
        let make = || unsafe {
            js_tls_tlssocket_constructor(undefined().to_bits() as i64, undefined().to_bits() as i64)
        };
        let roots = RuntimeHandleScope::new();
        let held = make();
        // A slice is named on the handle stack, which these collections read.
        let socket = roots.root_nanbox_f64_slice(&[nanbox_handle(held)]);
        let dropped = make();
        register_listener(held, "error".into(), 0, false, false);
        register_listener(dropped, "error".into(), 0, false, false);
        set_payload(held, 73.0);
        collect();
        assert!(is_tls_socket_handle(held) && listeners::has_listener(held, 0, false));
        assert_eq!(payload(held), Some(73.0));
        assert!(!sockets().lock().unwrap().contains_key(&dropped));
        assert!(!listeners::has_listener(dropped, 0, false));
        assert!(!crate::common::handle::handle_exists(dropped));

        socket[0].set_nanbox_f64(undefined());
        collect();
        assert!(!sockets().lock().unwrap().contains_key(&held));
        assert!(!crate::common::handle::handle_exists(held));
    });
}
