//! Delivery of received bytes to a socket's read buffer or `'data'` listeners.

use super::payload_socket::{HIGH_WATER_MARK, flow, link};
use super::payload_transport as p;
use super::{payload_events as events, payload_provider as provider};
use perry_ffi::native_payload::{self as np, OwnerLink};
use perry_ffi::turnloop_net as tl;
use perry_ffi::{JsValue, TransientRootScope};
use std::borrow::Cow;

/// Owned policy copied out before allocating a chunk or invoking listeners.
enum DataDelivery<'a> {
    Silent,
    Readable,
    /// The program ended the readable side with `unshift(null)`.
    AfterEof,
    /// The bytes to deliver, as text in the encoding when there is one.
    Chunk(Cow<'a, [u8]>, Option<i32>),
}

fn data_delivery<'a>(
    payload: &mut p::SocketPayload,
    socket: OwnerLink,
    bytes: &'a [u8],
    listeners: usize,
) -> DataDelivery<'a> {
    let fields = &mut payload.ext;
    if fields.read_ended {
        return DataDelivery::AfterEof;
    }
    // Bytes that wait for the tick of `resume()` go before these.
    let waits = !fields.read_buffer.is_empty();
    if fields.flowing == Some(false) || fields.raw_consumer || listeners == 0 || waits {
        fields.read_buffer.extend(bytes.iter().copied());
        if fields.raw_consumer {
            return DataDelivery::Silent;
        }
        // Node's `onStreamRead`: a push the full buffer refuses stops the read.
        if !fields.read_stopped && fields.read_buffer.len() >= HIGH_WATER_MARK {
            fields.read_stopped = tl::link_read_stop(&mut payload.core, socket).is_ok();
        }
        return DataDelivery::Readable;
    }
    let ready = match fields.encoding {
        Some(tag) => perry_ffi::take_decodable(&mut fields.undecoded, bytes, tag, false),
        None => bytes.into(),
    };
    if ready.is_empty() {
        DataDelivery::Silent
    } else {
        fields.did_read = true;
        DataDelivery::Chunk(ready, fields.encoding)
    }
}

/// The completion already proved this plain socket. No native borrow crosses
/// chunk allocation or a listener; its resource is rooted once for dispatch.
/// # Safety
/// window is a live callback-free projection and owner is rooted in scope.
pub(crate) unsafe fn data_proven(
    scope: &TransientRootScope,
    owner: &perry_ffi::TransientRootedNanbox,
    window: np::PayloadWindow<p::SocketPayload>,
    bytes: &[u8],
    listeners: usize,
) {
    unsafe {
        let delivery = data_delivery(&mut *window.payload, window.link, bytes, listeners);
        if !matches!(delivery, DataDelivery::Chunk(..)) {
            p::account_socket(window.link);
        }
        let resource = scope.root_nanbox(p::record_get(window.state, provider::TCP));
        deliver_data(scope, owner, &resource, delivery);
    }
}

pub(crate) fn data(owner: f64, bytes: &[u8]) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let listeners = events::listener_count(owner.get(), "data");
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let delivery = unsafe {
        p::socket_ptr(socket)
            .ok()
            .map(|payload| data_delivery(&mut *payload, socket, bytes, listeners))
    };
    if let Some(delivery) = delivery {
        let resource = scope.root_nanbox(provider::resource(owner.get()));
        deliver_data(&scope, &owner, &resource, delivery);
    }
}

fn deliver_data(
    scope: &TransientRootScope,
    owner: &perry_ffi::TransientRootedNanbox,
    resource: &perry_ffi::TransientRootedNanbox,
    delivery: DataDelivery<'_>,
) {
    let (bytes, encoding) = match delivery {
        DataDelivery::Silent => return,
        DataDelivery::AfterEof => {
            super::payload_socket::destroy(owner.get(), push_after_eof());
            return;
        }
        DataDelivery::Readable => {
            events::emit_rooted(scope, resource, owner, "readable", &[]);
            // With resume() but no data listener, Node buffers the push and
            // flows through read(). Recheck after the readable callback.
            let socket = link(owner.get());
            // SAFETY: project again after JS; no borrow crosses read().
            if unsafe {
                p::socket_ptr(socket).is_ok_and(|payload| {
                    let fields = &(*payload).ext;
                    fields.flowing == Some(true) && !fields.resume_scheduled
                })
            } && provider::resource(owner.get()).to_bits() == resource.get().to_bits()
            {
                super::payload_socket::read(owner.get(), p::undefined());
            }
            return;
        }
        DataDelivery::Chunk(bytes, encoding) => (bytes, encoding),
    };
    let value = chunk_value(&bytes, encoding);
    events::emit_rooted(scope, resource, owner, "data", &[value]);
}

/// The error of a stream that gets data after its end.
pub fn push_after_eof() -> f64 {
    let error = perry_ffi::error_value_with_code(
        "stream.push() after EOF",
        "ERR_STREAM_PUSH_AFTER_EOF",
        perry_ffi::ErrorKind::Error,
    );
    f64::from_bits(error.bits())
}

/// The JS value of a delivered chunk: a string with an encoding, else a Buffer.
pub(crate) fn chunk_value(bytes: &[u8], encoding: Option<i32>) -> f64 {
    let value = match encoding {
        Some(tag) => perry_ffi::decode_bytes(bytes, tag),
        None => JsValue::from_object_ptr(perry_ffi::alloc_buffer(bytes)),
    };
    f64::from_bits(value.bits())
}

/// At EOF the bytes the decoder held go back to the front of the read buffer,
/// where the next delivery decodes them as the end of the stream.
pub(crate) fn flush_undecoded(owner: f64, undecoded: Vec<u8>) {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let socket = link(owner.get());
    // SAFETY: The retained link belongs to this agent; each projection checks family/open
    // lifecycle, and field access ends before JS.
    unsafe {
        if let Ok(payload) = p::socket_ptr(socket) {
            let buffer = &mut (*payload).ext.read_buffer;
            for byte in undecoded.into_iter().rev() {
                buffer.push_front(byte);
            }
        }
    }
    flow(owner.get());
}
