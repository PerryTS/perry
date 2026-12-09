//! The HTTP pump owns a receiver only while its decoded exchanges await work.
//! Each exchange's moving words live on the private HTTP child. Native queues
//! keep reusable slot numbers and scalar protocol state.
use super::{object, object_handle, with_base_server, with_base_server_mut};
use perry_ext_net::native_transport as net;
use perry_ffi::{GcRootVisitor, JsValue, TransientRootScope, TransientRootedNanbox};
use std::cell::RefCell;

thread_local! {
    static READY: RefCell<Vec<f64>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::server) fn schedule(owner: f64) {
    READY.with_borrow_mut(|ready| {
        if !ready.iter().any(|entry| entry.to_bits() == owner.to_bits()) {
            ready.push(owner);
        }
    });
}

pub(in crate::server) fn scan(visitor: &mut GcRootVisitor<'_>) {
    READY.with_borrow_mut(|ready| {
        for owner in ready {
            visitor.visit_nanbox_f64_slot(owner);
        }
    });
}

pub(super) fn owners(scope: &TransientRootScope) -> Vec<TransientRootedNanbox> {
    READY.with_borrow(|ready| {
        ready
            .iter()
            .map(|&owner| scope.root_nanbox(owner))
            .collect()
    })
}

pub(in crate::server) fn clear() {
    READY.with_borrow_mut(Vec::clear);
}

pub(in crate::server) fn finish(owner: f64) {
    if super::TURNLOOP_UPGRADES
        .lock()
        .ok()
        .is_some_and(|q| q.iter().any(|u| u.server.to_bits() == owner.to_bits()))
    {
        return;
    }
    if with_base_server(object_handle(owner), |s| {
        s.pending.is_empty() && s.in_flight.is_empty() && s.pending_client_errors.is_empty()
    }) == Some(true)
    {
        READY.with_borrow_mut(|ready| ready.retain(|entry| entry.to_bits() != owner.to_bits()));
    }
}

pub(in crate::server) fn save(owner: TransientRootedNanbox, request: f64, response: f64) -> usize {
    let scope = TransientRootScope::enter();
    let request = scope.root_nanbox(request);
    let response = scope.root_nanbox(response);
    let child = scope.root_nanbox(object::child(owner.get()));
    let slot = with_base_server_mut(object_handle(owner.get()), |state| {
        state.free_exchange_slots.pop().unwrap_or_else(|| {
            let slot = state.next_exchange_slot;
            state.next_exchange_slot += 1;
            slot
        })
    })
    .expect("HTTP exchange owner has its private state");
    net::own_set(child.get(), &format!("request{slot}"), request.get());
    net::own_set(child.get(), &format!("response{slot}"), response.get());
    schedule(owner.get());
    slot
}

pub(in crate::server) fn values(owner: f64, slot: usize) -> (f64, f64) {
    let child = object::child(owner);
    (
        net::record_get(child, &format!("request{slot}")),
        net::record_get(child, &format!("response{slot}")),
    )
}

pub(in crate::server) fn release(owner: f64, slot: usize) {
    let child = JsValue::from_bits(object::child(owner).to_bits());
    // Both keys were created by save. Clearing an own data slot performs
    // the generational barrier and cannot allocate or run user code.
    unsafe {
        perry_ffi::object_record_set(child, &format!("request{slot}"), JsValue::UNDEFINED);
        perry_ffi::object_record_set(child, &format!("response{slot}"), JsValue::UNDEFINED);
    }
    with_base_server_mut(object_handle(owner), |s| s.free_exchange_slots.push(slot));
}
