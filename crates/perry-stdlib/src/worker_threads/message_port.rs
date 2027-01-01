//! Same-process `MessagePort` object surface (#3157 / #3598).
//!
//! Split out of `worker_threads.rs` to keep that file under the 2000-line lint
//! cap (`scripts/check/check_file_size.sh`). Items are moved verbatim;
//! `message_port_object` is widened to `pub(super)` so the parent module's
//! `MessageChannel` / `moveMessagePortToContext` call sites keep resolving.

use super::*;

/// Build a MessagePort around its existing state ID.
pub(super) fn message_port_object(port_id: u64) -> *mut perry_runtime::object::ObjectHeader {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let object = scope.root_raw_mut_ptr(perry_runtime::messaging::message_port_object_with_id(
        port_id,
    ));
    perry_runtime::messaging::init_port_object(object.get_raw_mut_ptr());
    let object_bits = object_value(object.get_raw_mut_ptr()).to_bits();
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id) {
            state.object_bits = object_bits;
        }
    });
    object.get_raw_mut_ptr()
}

/// port.postMessage(value) — deliver to the peer port's inbox (#3157).
pub(crate) fn register_codec() {
    perry_runtime::messaging::port_transfer::register(lookup_lease, adopt_port);
    port_transport::register_worker_notice(|agent, worker_id| {
        push_parent_event(agent, WorkerEvent::DataReady(worker_id))
    });
}
fn lookup_lease(value: f64) -> Option<Lease> {
    let id = port_id_from_object(value)?;
    MESSAGE_PORTS.with(|ports| {
        ports
            .borrow()
            .get(&id)
            .filter(|state| state.object_bits == value.to_bits())
            .map(|state| state.lease)
    })
}
fn adopt_port(lease: Lease) -> f64 {
    ensure_environment_data_gc_scanner();
    super::async_shim::ensure_pump_registered();
    let id = next_port_id();
    MESSAGE_PORTS.with(|ports| {
        ports.borrow_mut().insert(
            id,
            MessagePortState {
                lease,
                ..Default::default()
            },
        );
    });
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let port = scope.root_nanbox_f64(object_value(message_port_object(id)));
    let ids =
        perry_runtime::async_hook_slots::init_resource("MESSAGEPORT", port.get_nanbox_f64(), true);
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&id) {
            state.async_ids = Some(ids);
        }
    });
    port.get_nanbox_f64()
}
pub(super) fn new_owned_port(lease: Lease) -> f64 {
    adopt_port(lease)
}
pub(super) fn port_post_message(port_id: u64, value: f64, transfer: f64) -> f64 {
    let lease = MESSAGE_PORTS.with(|ports| ports.borrow().get(&port_id).map(|state| state.lease));
    let Some(lease) = lease.filter(|lease| port_transport::alive(*lease)) else {
        return js_undefined();
    };
    let message = super::clone::clone_message_from_port(value, transfer, lease);
    perry_runtime::messaging::port_transfer::send(lease, message);
    js_bool(true)
}

fn listener_bits(value: f64) -> Option<u64> {
    let listener = JSValue::from_bits(value.to_bits());
    let object =
        listener.is_pointer() && unsafe { perry_runtime::symbol::js_is_symbol(value) == 0 };
    if !listener.is_undefined() && !listener.is_null() && !object {
        perry_runtime::validators::throw_invalid_arg_type(
            "listener",
            "an instance of EventListener",
            value,
        );
    }
    callback_bits_from_value(value)
}

fn added_listener_bits(value: f64) -> Option<u64> {
    let callback = listener_bits(value);
    let listener = JSValue::from_bits(value.to_bits());
    if listener.is_null() || listener.is_undefined() {
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let kind = if listener.is_null() {
            "null"
        } else {
            "undefined"
        };
        let message = scope.root_nanbox_f64(string_value(&format!(
            "addEventListener called with {kind} which has no effect."
        )));
        let name = scope.root_nanbox_f64(string_value("AddEventListenerArgumentTypeWarning"));
        perry_runtime::process::js_process_emit_warning(
            message.get_nanbox_f64(),
            name.get_nanbox_f64(),
            js_undefined(),
        );
    }
    callback
}

pub(super) fn add_event_listener(port_id: u64, event: f64, callback: f64, options: f64) -> f64 {
    let Some(cb_bits) = added_listener_bits(callback) else {
        return js_undefined();
    };
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let listener = scope.root_nanbox_f64(f64::from_bits(cb_bits));
    let event_name = string_value_to_string(event).unwrap_or_default();
    super::async_shim::ensure_pump_registered();
    // `once` can be a getter: its code can collect, which borrows the ports to
    // visit their listeners, and can use this port. So it is read first.
    let once = listener_once(options);
    let after_handler = super::worker_surface::web_worker_global_handler("onmessage").is_some();
    let cb_bits = listener.get_nanbox_f64().to_bits();
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id) {
            match event_name.as_str() {
                "message" => {
                    if !state
                        .message_event_cbs
                        .iter()
                        .any(|listener| listener.callback_bits == cb_bits)
                    {
                        let had = state.has_message_listeners();
                        state.message_event_cbs.push(EventListener {
                            callback_bits: cb_bits,
                            once,
                            after_handler,
                        });
                        state.update_listener_refs(had);
                    }
                }
                "close"
                    if !state
                        .close_event_cbs
                        .iter()
                        .any(|listener| listener.callback_bits == cb_bits) =>
                {
                    state.close_event_cbs.push(EventListener {
                        callback_bits: cb_bits,
                        once,
                        after_handler,
                    });
                }
                _ => {}
            }
        }
    });
    js_undefined()
}

/// The worker global has no `onmessage` handler that runs before a listener.
pub(super) fn forget_handler_place(port_id: u64) {
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id) {
            for listener in &mut state.message_event_cbs {
                listener.after_handler = false;
            }
        }
    });
}

/// port.removeEventListener(event, callback) (#3598).
pub(super) fn remove_event_listener(port_id: u64, event: f64, callback: f64) -> f64 {
    let Some(cb_bits) = listener_bits(callback) else {
        return js_undefined();
    };
    let event_name = string_value_to_string(event).unwrap_or_default();
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id) {
            match event_name.as_str() {
                "message" => {
                    let had = state.has_message_listeners();
                    state
                        .message_event_cbs
                        .retain(|listener| listener.callback_bits != cb_bits);
                    state.update_listener_refs(had);
                }
                "close" => state
                    .close_event_cbs
                    .retain(|listener| listener.callback_bits != cb_bits),
                _ => {}
            }
        }
    });
    js_undefined()
}

/// port.start() — enable delivery of queued messages to the listener (#3157).
fn port_start(port_id: u64) -> f64 {
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id) {
            state.started = true;
        }
    });
    js_undefined()
}

fn set_port_ref(port_id: u64, refed: bool) -> f64 {
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id)
            && !state.closed()
        {
            state.refed = refed;
        }
    });
    js_undefined()
}

pub(super) fn port_is_refed(port_id: u64) -> bool {
    MESSAGE_PORTS.with(|ports| {
        ports
            .borrow()
            .get(&port_id)
            .is_some_and(|state| !state.closed() && state.refed)
    })
}

/// The EventTarget `message` listener count changed: the first listener refs
/// and starts the port, removing the last one unrefs and stops it.
fn listeners_changed(port_id: u64, et_count: usize) {
    // A program that only uses MessageChannel never calls spawn_for_promise:
    // register the pump so the event loop ticks and drains the inboxes.
    super::async_shim::ensure_pump_registered();
    MESSAGE_PORTS.with(|ports| {
        if let Some(state) = ports.borrow_mut().get_mut(&port_id) {
            let had = state.has_message_listeners();
            state.has_port_listeners = et_count > 0;
            state.update_listener_refs(had);
        }
    });
}

fn queue_close_event(port_id: u64, state: &mut MessagePortState) {
    state.close_seen = true;
    state.close_pending = true;
    state.refed = false;
    CLOSING_PORTS.with(|closing| closing.borrow_mut().push((port_id, state.lease)));
}

/// Queue the port's `close` event if its peer closed and its inbox is drained.
/// The pump calls this as it visits each port, so peers of one batch of closes
/// queue in creation order, after any close a listener made earlier in the visit.
pub(super) fn observe_peer_close(port_id: u64) -> bool {
    MESSAGE_PORTS.with(|ports| {
        let mut ports = ports.borrow_mut();
        let Some(state) = ports.get_mut(&port_id) else {
            return false;
        };
        let observed = state.peer_closed();
        if observed {
            queue_close_event(port_id, state);
        }
        observed
    })
}

/// port.close() — stop sending and queue this port's `close` event (#3157). The
/// peer's is queued after this one fires.
pub(super) fn close_port(port_id: u64) -> f64 {
    MESSAGE_PORTS.with(|ports| {
        let mut ports = ports.borrow_mut();
        let Some(state) = ports.get_mut(&port_id) else {
            return;
        };
        // The endpoint stops sending even when the peer's close already queued
        // this port's event.
        if port_transport::begin_close(state.lease) && !state.close_seen {
            queue_close_event(port_id, state);
        }
    });
    perry_runtime::event_pump::js_notify_main_thread();
    js_undefined()
}

pub(crate) unsafe extern "C" fn dispatch_core_operation(
    operation: perry_runtime::messaging::MessagePortOperation,
    receiver: f64,
    value: f64,
    transfer: f64,
    result: *mut f64,
) -> bool {
    let Some(id) = port_id_from_object(receiver) else {
        return false;
    };
    let recognized = MESSAGE_PORTS.with(|ports| {
        ports
            .borrow()
            .get(&id)
            .is_some_and(|state| state.object_bits == receiver.to_bits())
    });
    if !recognized {
        return false;
    }
    use perry_runtime::messaging::MessagePortOperation;
    *result = match operation {
        MessagePortOperation::PostMessage => port_post_message(id, value, transfer),
        MessagePortOperation::Start => port_start(id),
        MessagePortOperation::Close => {
            // node: close(cb) registers cb with once("close").
            if callback_bits_from_value(value).is_some() {
                let scope = perry_runtime::gc::RuntimeHandleScope::new();
                let callback = scope.root_nanbox_f64(value);
                let port = scope.root_nanbox_f64(receiver);
                let event = scope.root_nanbox_f64(f64::from_bits(
                    JSValue::string_ptr(js_string_from_bytes(b"close".as_ptr(), 5)).bits(),
                ));
                perry_runtime::event_target_hook_slots::add_node_style_listener(
                    perry_runtime::value::js_nanbox_get_pointer(port.get_nanbox_f64())
                        as *mut perry_runtime::object::ObjectHeader,
                    event.get_nanbox_f64(),
                    callback.get_nanbox_f64(),
                    true,
                );
            }
            close_port(id)
        }
        MessagePortOperation::Ref => set_port_ref(id, true),
        MessagePortOperation::Unref => set_port_ref(id, false),
        MessagePortOperation::HasRef => js_bool(port_is_refed(id)),
        MessagePortOperation::ListenersChanged => {
            listeners_changed(id, value as usize);
            js_undefined()
        }
    };
    true
}
