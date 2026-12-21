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
        s.pending.is_empty()
            && s.in_flight.is_empty()
            && s.pending_client_errors.is_empty()
            && !s.body_ready
    }) == Some(true)
    {
        READY.with_borrow_mut(|ready| ready.retain(|entry| entry.to_bits() != owner.to_bits()));
    }
}

/// The private child's array of queued exchanges: `[request, response]` of
/// slot `n` at `2n` and `2n + 1`.
const EXCHANGES: &str = "exchanges";

fn array_of(value: f64) -> *mut perry_ffi::ArrayHeader {
    object_handle(value) as *mut perry_ffi::ArrayHeader
}

pub(in crate::server) fn save(owner: TransientRootedNanbox, request: f64, response: f64) -> usize {
    let scope = TransientRootScope::enter();
    let request = scope.root_nanbox(request);
    let response = scope.root_nanbox(response);
    let slot = with_base_server_mut(object_handle(owner.get()), |state| {
        state.free_exchange_slots.pop().unwrap_or_else(|| {
            let slot = state.next_exchange_slot;
            state.next_exchange_slot += 1;
            slot
        })
    })
    .expect("HTTP exchange owner has its private state");
    let child = scope.root_nanbox(object::child(owner.get()));
    let exchanges = net::record_get(child.get(), EXCHANGES);
    let word = |value: &TransientRootedNanbox| JsValue::from_bits(value.get().to_bits());
    let exists = JsValue::from_bits(exchanges.to_bits()).is_pointer();
    // SAFETY: the child's own array; a stored slot allocates nothing, and the
    // growing path reloads each word from its root after every allocation.
    unsafe {
        if exists && 2 * slot < perry_ffi::js_array_length(array_of(exchanges)) as usize {
            let exchanges = array_of(exchanges);
            perry_ffi::js_array_set(exchanges, 2 * slot as u32, word(&request));
            perry_ffi::js_array_set(exchanges, 2 * slot as u32 + 1, word(&response));
        } else {
            let exchanges = if exists {
                array_of(exchanges)
            } else {
                perry_ffi::js_array_alloc(2)
            };
            let exchanges = perry_ffi::js_array_push(exchanges, word(&request));
            let exchanges = perry_ffi::js_array_push(exchanges, word(&response));
            let exchanges = f64::from_bits(JsValue::from_object_ptr(exchanges.cast::<u8>()).bits());
            net::own_set(child.get(), EXCHANGES, exchanges);
        }
    }
    schedule(owner.get());
    slot
}

pub(in crate::server) fn values(owner: f64, slot: usize) -> (f64, f64) {
    let exchanges = array_of(net::record_get(object::child(owner), EXCHANGES));
    // SAFETY: `save` stored both words of `slot`.
    let word = |index: usize| unsafe {
        f64::from_bits(perry_ffi::js_array_get(exchanges, index as u32).bits())
    };
    (word(2 * slot), word(2 * slot + 1))
}

pub(in crate::server) fn release(owner: f64, slot: usize) {
    take(owner, slot);
}

/// The words of `slot`, which is free again.
pub(in crate::server) fn take(owner: f64, slot: usize) -> (f64, f64) {
    let exchanges = array_of(net::record_get(object::child(owner), EXCHANGES));
    // SAFETY: `save` created both elements: each clear is one element store.
    let word = |index: usize| unsafe {
        let word = f64::from_bits(perry_ffi::js_array_get(exchanges, index as u32).bits());
        perry_ffi::js_array_set(exchanges, index as u32, JsValue::UNDEFINED);
        word
    };
    let words = (word(2 * slot), word(2 * slot + 1));
    with_base_server_mut(object_handle(owner), |s| s.free_exchange_slots.push(slot));
    words
}
