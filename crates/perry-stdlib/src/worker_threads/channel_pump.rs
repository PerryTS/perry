//! Event-loop pump for `MessageChannel` / `BroadcastChannel` inboxes.
//!
use super::{
    call_callback1, call_message_callback1, deserialize_nanbox_on_current_thread, event_object,
    EventListener, SerializedValue, BROADCAST_CHANNELS, CLOSING_PORTS, MESSAGE_PORTS,
};

/// While a port dispatches, only its own queue drains; otherwise a port is due
/// if it has messages to deliver or its peer's close to observe.
fn deliverable(
    port_id: u64,
    state: &super::MessagePortState,
    active: &Option<(u64, super::port_transport::DispatchGuard)>,
) -> bool {
    match active {
        Some((id, _)) => *id == port_id && state.pending(),
        None => (state.pending() && !state.closed()) || state.peer_closed(),
    }
}

/// Visit each port once, in creation order: deliver its queued messages, then
/// queue its `close` event if its peer closed.
fn process_message_ports(active: &mut Option<(u64, super::port_transport::DispatchGuard)>) -> i32 {
    let mut dispatched = 0;
    // Snapshot deliverable (port_id, callback, message) tuples, then invoke the
    // callbacks OUTSIDE the MESSAGE_PORTS borrow — a listener may re-enter
    // postMessage / close, which needs to borrow MESSAGE_PORTS again.
    struct MessageDispatch {
        port_id: u64,
        lease: super::Lease,
        target_bits: u64,
        event_cbs: Vec<EventListener>,
        global_handler: Option<u64>,
        msg: SerializedValue,
        async_ids: Option<perry_runtime::async_hook_slots::AsyncResourceIds>,
    }

    let mut visited = 0;
    // A port a listener creates is visited by the next pump.
    let last = MESSAGE_PORTS.with(|ports| ports.borrow().keys().next_back().copied());
    loop {
        let candidates: Vec<(u64, u64)> = MESSAGE_PORTS.with(|ports| {
            ports
                .borrow()
                .range(visited + 1..)
                .take_while(|(port_id, _)| last.is_some_and(|last| **port_id <= last))
                .filter(|(port_id, state)| deliverable(**port_id, state, active))
                .map(|(port_id, state)| (*port_id, state.object_bits))
                .collect()
        });
        let mut next: Option<MessageDispatch> = None;
        for (port_id, target_bits) in candidates {
            if active.is_none() && super::message_port::observe_peer_close(port_id) {
                visited = port_id;
                continue;
            }
            let dispatch_et = super::message_port::et_message_listeners(target_bits) > 0;
            let global_handler = (port_id == super::parent_port::id())
                .then(|| super::worker_surface::web_worker_global_handler("onmessage"))
                .flatten();
            next = MESSAGE_PORTS.with(|ports| {
                let mut ports = ports.borrow_mut();
                let state = ports.get_mut(&port_id)?;
                let has_event_target =
                    state.started && (!state.message_event_cbs.is_empty() || dispatch_et);
                if (state.closed() && !active.as_ref().is_some_and(|(id, _)| *id == port_id))
                    || (!has_event_target && global_handler.is_none())
                {
                    return None;
                }
                super::port_transport::receive(state.lease).map(|msg| {
                    let event_cbs = state.message_event_cbs.clone();
                    state.message_event_cbs.retain(|listener| !listener.once);
                    if state.message_event_cbs.is_empty() && !dispatch_et {
                        state.refed = false;
                    }
                    MessageDispatch {
                        port_id,
                        lease: state.lease,
                        target_bits: state.object_bits,
                        event_cbs,
                        global_handler,
                        msg,
                        async_ids: state.async_ids,
                    }
                })
            });
            if next.is_some() {
                break;
            }
        }
        match next {
            Some(dispatch) => {
                if active.is_none() {
                    let Some(guard) = super::port_transport::begin_dispatch(dispatch.lease) else {
                        continue;
                    };
                    *active = Some((dispatch.port_id, guard));
                }
                // The listeners run inside the port's MESSAGEPORT resource.
                let async_ids = dispatch.async_ids;
                if let Some(ids) = async_ids {
                    perry_runtime::async_hook_slots::enter_resource_scope(ids);
                }
                let scope = perry_runtime::gc::RuntimeHandleScope::new();
                let target = scope.root_nanbox_f64(f64::from_bits(dispatch.target_bits));
                let event_cbs = dispatch
                    .event_cbs
                    .into_iter()
                    .map(|listener| {
                        (
                            scope.root_nanbox_f64(f64::from_bits(listener.callback_bits)),
                            listener.global_event,
                        )
                    })
                    .collect::<Vec<_>>();
                let global_handler = dispatch
                    .global_handler
                    .map(|bits| scope.root_nanbox_f64(f64::from_bits(bits)));
                let global = (global_handler.is_some()
                    || event_cbs.iter().any(|(_, global)| *global))
                .then(|| scope.root_nanbox_f64(perry_runtime::object::js_get_global_this()));
                let (value, ports) =
                    unsafe { perry_runtime::thread::deserialize_message(&dispatch.msg, true) };
                let value = scope.root_nanbox_u64(value);
                let ports = scope.root_nanbox_u64(ports);
                // The port's own listeners in registration order: node-style
                // ones get the value, the others (`onmessage` among them) a
                // MessageEvent (node's kHybridDispatch).
                let make_event = || {
                    perry_runtime::event_target_hook_slots::node_message_event(
                        value.get_nanbox_f64(),
                        Some(ports.get_nanbox_f64()),
                    )
                };
                let message_type = scope.root_nanbox_f64(perry_runtime::value::js_nanbox_string(
                    perry_runtime::string::js_string_from_bytes(b"message".as_ptr(), 7) as i64,
                ));
                perry_runtime::event_target_hook_slots::hybrid_dispatch(
                    perry_runtime::value::js_nanbox_get_pointer(target.get_nanbox_f64())
                        as *mut perry_runtime::ObjectHeader,
                    message_type.get_nanbox_f64(),
                    value.get_nanbox_f64(),
                    &make_event,
                );
                let global_event = global.as_ref().map(|_| {
                    let event = perry_runtime::event_target_hook_slots::message_event_with_ports(
                        value.get_nanbox_f64(),
                        ports.get_nanbox_f64(),
                    );
                    scope.root_nanbox_f64(event)
                });
                if !event_cbs.is_empty() {
                    let event = perry_runtime::event_target_hook_slots::node_message_event(
                        value.get_nanbox_f64(),
                        Some(ports.get_nanbox_f64()),
                    );
                    let event = scope.root_nanbox_f64(event);
                    for (callback, is_global) in event_cbs {
                        let (receiver, event) = if is_global {
                            (global.as_ref().unwrap(), global_event.as_ref().unwrap())
                        } else {
                            (&target, &event)
                        };
                        call_message_callback1(
                            callback.get_nanbox_f64().to_bits(),
                            receiver.get_nanbox_f64().to_bits(),
                            event.get_nanbox_f64(),
                        );
                    }
                }
                if let (Some(handler), Some(global), Some(event)) =
                    (global_handler, global, global_event)
                {
                    call_message_callback1(
                        handler.get_nanbox_f64().to_bits(),
                        global.get_nanbox_f64().to_bits(),
                        event.get_nanbox_f64(),
                    );
                }
                if let Some(ids) = async_ids {
                    perry_runtime::async_hook_slots::leave_resource_scope(ids.async_id);
                }
                dispatched += 1;
                // Node runs a microtask checkpoint after each message callback.
                perry_runtime::promise::microtasks::run_poll_callback_checkpoint();
            }
            None => match active.take() {
                Some((port_id, guard)) => {
                    drop(guard);
                    super::message_port::observe_peer_close(port_id);
                    visited = port_id;
                }
                None => break,
            },
        }
    }
    dispatched
}

/// Drain queued MessageChannel inboxes, dispatching to `message` listeners and
/// firing `close` events for closed ports. Called from the event-loop pump.
/// Returns the number of messages/events dispatched (#3157).
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_channels_process_pending() -> i32 {
    // Node delivers port and broadcast messages in a loop iteration's poll
    // phase and close events after it, so after that iteration's due timers:
    // nothing before the loop's first timers phase.
    if !perry_runtime::timer::timers_phase_has_run() {
        return 0;
    }
    // Keep the lease outside the JS trap so a thrown callback also ends its drain.
    let mut active = None;
    let outcome = perry_runtime::exception::catch_thrown(|| process_message_ports(&mut active));
    drop(active);
    let mut dispatched = match outcome {
        Ok(count) => count,
        Err(caught) => perry_runtime::exception::rethrow_caught(caught),
    };

    loop {
        let next = BROADCAST_CHANNELS.with(|channels| {
            channels
                .borrow_mut()
                .values_mut()
                .find_map(|state| state.inbox.pop_front().map(|msg| (state.object_bits, msg)))
        });
        let Some((target_bits, msg)) = next else {
            break;
        };
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(f64::from_bits(target_bits));
        let value = f64::from_bits(unsafe { deserialize_nanbox_on_current_thread(&msg) });
        let event = perry_runtime::event_target_hook_slots::node_message_event(value, None);
        let event = scope.root_nanbox_f64(event);
        unsafe {
            perry_runtime::event_target_hook_slots::dispatch_event(
                perry_runtime::value::js_nanbox_get_pointer(target.get_nanbox_f64())
                    as *mut perry_runtime::ObjectHeader,
                event.get_nanbox_f64(),
            );
        }
        dispatched += 1;
    }

    // Fire `close` callbacks for the ports that began closing before this batch,
    // last one first. A port that closes during the batch waits for the next.
    let mut remaining = CLOSING_PORTS.with(|closing| closing.borrow().len());
    while remaining > 0 {
        remaining -= 1;
        let next = CLOSING_PORTS.with(|closing| {
            let mut closing = closing.borrow_mut();
            (remaining < closing.len()).then(|| closing.remove(remaining))
        });
        let Some((port_id, lease)) = next else {
            continue;
        };
        if !super::port_transport::close(lease) {
            // A callback of this port is still running: it closes after that.
            CLOSING_PORTS.with(|closing| closing.borrow_mut().push((port_id, lease)));
            continue;
        }
        let Some((target_bits, async_ids, event_cbs)) = MESSAGE_PORTS.with(|ports| {
            let mut ports = ports.borrow_mut();
            let state = ports.get_mut(&port_id)?;
            state.close_pending = false;
            let event_cbs = state.close_event_cbs.clone();
            state.close_event_cbs.retain(|listener| !listener.once);
            Some((state.object_bits, state.async_ids.take(), event_cbs))
        }) else {
            continue;
        };
        let scope = perry_runtime::gc::RuntimeHandleScope::new();
        let target = scope.root_nanbox_f64(f64::from_bits(target_bits));
        let event_cbs = event_cbs
            .into_iter()
            .map(|listener| scope.root_nanbox_f64(f64::from_bits(listener.callback_bits)))
            .collect::<Vec<_>>();
        // A destroy hook runs JavaScript, which can collect: the port and its
        // listeners, `once` ones already out of the port table, are rooted first.
        if let Some(ids) = async_ids {
            perry_runtime::async_hook_slots::destroy(ids.async_id);
        }
        let close_name = scope.root_nanbox_f64(perry_runtime::value::js_nanbox_string(
            perry_runtime::string::js_string_from_bytes(b"close".as_ptr(), 5) as i64,
        ));
        let web_close = unsafe {
            perry_runtime::array::js_array_length(
                perry_runtime::event_target_hook_slots::js_event_target_get_event_listeners(
                    perry_runtime::value::js_nanbox_get_pointer(target.get_nanbox_f64())
                        as *mut perry_runtime::ObjectHeader,
                    perry_runtime::value::js_nanbox_get_pointer(close_name.get_nanbox_f64())
                        as *const perry_runtime::string::StringHeader,
                ),
            )
        } > 0;
        if web_close {
            let close_event = perry_runtime::event_target_hook_slots::js_event_new(
                close_name.get_nanbox_f64(),
                super::js_undefined(),
                1,
            );
            let close_event =
                scope.root_nanbox_f64(perry_runtime::value::js_nanbox_pointer(close_event as i64));
            unsafe {
                perry_runtime::event_target_hook_slots::dispatch_event(
                    perry_runtime::value::js_nanbox_get_pointer(target.get_nanbox_f64())
                        as *mut perry_runtime::ObjectHeader,
                    close_event.get_nanbox_f64(),
                );
            }
        }
        if !event_cbs.is_empty() {
            let close_event = event_object("close", target.get_nanbox_f64().to_bits(), None);
            let close_event = scope.root_nanbox_f64(close_event);
            for callback in event_cbs {
                call_callback1(
                    callback.get_nanbox_f64().to_bits(),
                    target.get_nanbox_f64().to_bits(),
                    close_event.get_nanbox_f64(),
                );
            }
        }
        dispatched += 1;
    }

    dispatched
}

/// Keep the event loop alive while any MessageChannel port still has a started
/// `message` listener with queued or potentially-incoming messages (#3157).
#[unsafe(no_mangle)]
pub extern "C" fn js_worker_threads_channels_has_pending() -> i32 {
    // Runs after every worker callback (#12448): no allocation for the usual
    // handful of ports. `port_is_refed` may run an `onmessage` getter, so the
    // ids are copied out of the borrow first.
    let mut inline = [0u64; 8];
    let mut spilled = Vec::new();
    let count = MESSAGE_PORTS.with(|ports| {
        let ports = ports.borrow();
        if ports.len() > inline.len() {
            spilled.extend(ports.keys().copied());
        } else {
            for (slot, id) in inline.iter_mut().zip(ports.keys()) {
                *slot = *id;
            }
        }
        ports.len()
    });
    let port_ids = if spilled.is_empty() {
        &inline[..count]
    } else {
        &spilled[..]
    };
    if port_ids
        .iter()
        .copied()
        .any(super::message_port::port_is_refed)
    {
        return 1;
    }
    let pending_without_onmessage = MESSAGE_PORTS.with(|ports| {
        ports.borrow().values().any(|state| {
            let has_event_target = state.started
                && (!state.message_event_cbs.is_empty()
                    || super::message_port::et_message_listeners(state.object_bits) > 0);
            (!state.closed() && state.pending() && has_event_target)
                || state.close_pending
                || state.peer_closed()
        })
    });
    if pending_without_onmessage {
        return 1;
    }

    let onmessage_targets: Vec<u64> = MESSAGE_PORTS.with(|ports| {
        ports
            .borrow()
            .values()
            .filter_map(|state| (!state.closed() && state.pending()).then_some(state.object_bits))
            .collect()
    });
    if onmessage_targets
        .into_iter()
        .any(|target_bits| super::message_port::et_message_listeners(target_bits) > 0)
    {
        return 1;
    }

    BROADCAST_CHANNELS.with(|channels| {
        channels
            .borrow()
            .values()
            .any(|state| !state.inbox.is_empty()) as i32
    })
}
