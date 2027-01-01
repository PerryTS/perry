//! A retired request is marked through `edges` and visited by `scan_http_server_roots` until it
//! is dropped: a slot only the scan knows holds a freed cell after a full collection.

use super::*;
use perry_ffi::handle_lifecycle::ParkedPayloadOwner;

#[test]
fn a_parked_request_names_every_slot_the_scanner_visits() {
    let word = |address: usize| JsValue::from_object_ptr(address as *mut u8).bits();
    let mut message = standalone_message();
    message.owner_agent = perry_ffi::agent_post::current_agent();
    message.signal_controller = f64::from_bits(word(0x1000));
    message.signal = f64::from_bits(word(0x2000));
    message.error = f64::from_bits(word(0x3000));
    message.socket_value = f64::from_bits(word(0x4000));
    message.listeners.insert("close".to_string(), vec![0x5000]);
    let id = alloc_incoming_message(message);
    let mut edges = Vec::new();
    SERVER_REQUEST_PAYLOADS.edges(id, &mut edges);
    // Adopted from a thread that ended: its cells are gone.
    perry_ffi::with_handle_mut::<IncomingMessage, _, _>(id, |message| {
        message.owner_agent = u64::MAX;
    });
    let mut adopted = Vec::new();
    SERVER_REQUEST_PAYLOADS.edges(id, &mut adopted);
    perry_ffi::drop_handle(id);
    for address in [0x1000, 0x2000, 0x3000, 0x4000, 0x5000] {
        assert!(edges.contains(&word(address)), "no edge to {address:#x}");
    }
    // An empty property bag is the word zero.
    adopted.retain(|word| *word != 0);
    assert!(adopted.is_empty(), "{adopted:x?}");
}
