//! `port.addEventListener(type, listener, { get once() { .. } })`: the getter is code of the
//! program. It can collect, which borrows the ports to visit their listeners, and it can use the
//! port itself, so it runs while the ports are not borrowed.

use super::*;

thread_local! {
    static PORT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

extern "C" fn listener(
    _closure: *const perry_runtime::closure::ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    js_undefined()
}

extern "C" fn once(
    _closure: *const perry_runtime::closure::ClosureHeader,
    _this: perry_runtime::closure::JsThis,
) -> f64 {
    // The first call reads it for the "message" listener, which is not added
    // yet; that listener has started the port when the "close" call reads it.
    let message_listener = CALLS.get() > 0;
    CALLS.set(CALLS.get() + 1);
    perry_runtime::gc::js_gc_collect();
    assert_eq!(
        message_port::port_is_refed(PORT.get()),
        message_listener,
        "the listener is added after its options are read"
    );
    f64::from_bits(JSValue::bool(true).bits())
}

#[test]
fn a_once_getter_collects_and_uses_the_port() {
    std::thread::spawn(|| {
        let agent = perry_runtime::agent::enter_worker_agent();
        perry_runtime::gc::gc_init();
        ensure_environment_data_gc_scanner();
        let id = 998;
        PORT.set(id);
        MESSAGE_PORTS.with(|ports| {
            ports.borrow_mut().insert(
                id,
                MessagePortState {
                    lease: port_transport::pair().0,
                    ..Default::default()
                },
            );
        });
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let options = scope.root_raw_mut_ptr(perry_runtime::object::js_object_alloc(0, 0));
        let getter = scope.root_nanbox_f64(object_value(
            perry_runtime::closure::js_closure_alloc(perry_runtime::fn_info!(once, 0), 0).cast(),
        ));
        let key = scope.root_nanbox_f64(string_value("once"));
        perry_runtime::object::js_object_define_getter(
            object_value(options.get_raw_mut_ptr()),
            key.get_nanbox_f64(),
            getter.get_nanbox_f64(),
        );
        for (event, calls) in [("message", 1), ("close", 2)] {
            let callback = scope.root_nanbox_f64(object_value(
                perry_runtime::closure::js_closure_alloc(perry_runtime::fn_info!(listener, 0), 0)
                    .cast(),
            ));
            let event = scope.root_nanbox_f64(string_value(event));
            message_port::add_event_listener(
                id,
                event.get_nanbox_f64(),
                callback.get_nanbox_f64(),
                object_value(options.get_raw_mut_ptr()),
            );
            assert_eq!(CALLS.get(), calls, "the option is read once per call");
        }
        MESSAGE_PORTS.with(|ports| {
            let state = ports.borrow_mut().remove(&id).unwrap();
            for listeners in [&state.message_event_cbs, &state.close_event_cbs] {
                assert_eq!(listeners.len(), 1);
                assert!(listeners[0].once);
            }
        });
        perry_runtime::agent::retire_agent(agent);
    })
    .join()
    .unwrap();
}
