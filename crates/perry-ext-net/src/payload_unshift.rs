//! `socket.unshift(chunk[, encoding])`, Node's `readableAddChunkUnshiftByteMode`.

use super::payload_socket::{destroy, link, queue_read_end, schedule_readable, HIGH_WATER_MARK};
use super::{
    payload_delivery::chunk_value, payload_events as events, payload_io, payload_transport as p,
};
use perry_ffi::native_payload::OwnerLink;
use perry_ffi::{JsValue, TransientRootScope};

/// The bytes of a chunk, as Node's `Buffer.from(chunk, encoding)`; `None` for a
/// value that is neither a string nor bytes.
pub fn unshift_bytes(chunk: f64, encoding: f64) -> Option<Vec<u8>> {
    unsafe extern "C" {
        fn js_encoding_tag_from_value(value: f64) -> i32;
        fn js_buffer_from_value(value: i64, encoding: i32) -> *mut perry_ffi::BufferHeader;
    }
    let value = JsValue::from_bits(chunk.to_bits());
    if value.is_any_string() {
        // Text is its own UTF-8, but a lone surrogate takes the long way.
        let utf8 = JsValue::from_bits(encoding.to_bits()).is_undefined();
        if let Some(text) = utf8.then(|| value.to_owned_string()).flatten()
            && !text.contains(char::REPLACEMENT_CHARACTER)
        {
            return Some(text.into_bytes());
        }
        let scope = TransientRootScope::enter();
        let chunk = scope.root_nanbox(chunk);
        let tag = unsafe { js_encoding_tag_from_value(encoding) };
        let buffer = scope
            .root_addr(unsafe { js_buffer_from_value(chunk.get().to_bits() as i64, tag) } as i64);
        return Some(perry_ffi::bytes::no_gc(|guard| {
            perry_ffi::read_buffer_bytes(buffer.get() as *const perry_ffi::BufferHeader, guard)
                .unwrap_or(&[])
                .to_vec()
        }));
    }
    perry_ffi::bytes::no_gc(|scope| perry_ffi::bytes::borrow(value, scope).map(<[u8]>::to_vec))
}

/// [`unshift_bytes`] of a socket: no bytes for `undefined`, and an encoding that
/// does not exist throws.
pub fn socket_unshift_bytes(chunk: f64, encoding: f64) -> Option<Vec<u8>> {
    let value = JsValue::from_bits(chunk.to_bits());
    if value.is_undefined() {
        return Some(Vec::new());
    }
    let scope = TransientRootScope::enter();
    let chunk = scope.root_nanbox(chunk);
    let encoding = scope.root_nanbox(encoding);
    if value.is_any_string() {
        // SAFETY: a live JS value, rooted above.
        unsafe { crate::jsvalue::encoding_tag_or_throw(encoding.get()) };
    }
    unshift_bytes(chunk.get(), encoding.get())
}

/// The error of an `unshift` after `'end'`.
pub fn unshift_after_end() -> f64 {
    let error = perry_ffi::error_value_with_code(
        "stream.unshift() after end event",
        "ERR_STREAM_UNSHIFT_AFTER_END_EVENT",
        perry_ffi::ErrorKind::Error,
    );
    f64::from_bits(error.bits())
}

/// The error for a chunk [`unshift_bytes`] refuses.
pub fn unshift_refused(chunk: f64) -> f64 {
    unsafe extern "C" {
        fn js_runtime_describe_received(value: f64) -> f64;
    }
    // SAFETY: describes any live JS value.
    let received = unsafe { js_runtime_describe_received(chunk) };
    let received = JsValue::from_bits(received.to_bits())
        .to_owned_string()
        .unwrap_or_default();
    let error = perry_ffi::error_value_with_code(
        &format!(
            "The \"chunk\" argument must be of type string or an instance of Buffer, \
             TypedArray, or DataView. Received {received}"
        ),
        "ERR_INVALID_ARG_TYPE",
        perry_ffi::ErrorKind::TypeError,
    );
    f64::from_bits(error.bits())
}

enum Put {
    /// `'data'` now, as text in the encoding when there is one.
    Now(Option<i32>),
    /// In the buffer; whether a tick must tell the readers of it.
    Held(bool),
    Ended,
}

/// Whether received bytes go to `'data'`. The listener of a `for await` loop
/// does not set `flowing`, and data reaches it all the same.
fn flowing(state: Option<bool>, listeners: usize) -> bool {
    state.unwrap_or(listeners != 0)
}

fn flows(owner: f64, socket: OwnerLink) -> bool {
    let listeners = events::listener_count(owner, "data");
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle.
    unsafe { p::socket_ptr(socket).is_ok_and(|payload| flowing((*payload).ext.flowing, listeners)) }
}

pub(crate) fn unshift(owner: f64, chunk: f64, encoding: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let chunk = scope.root_nanbox(chunk);
    let socket = link(owner.get());
    let _account = p::AccountSocket(socket);
    let boolean = |value: bool| f64::from_bits(JsValue::from_bool(value).bits());
    let value = JsValue::from_bits(chunk.get().to_bits());
    if value.is_null() {
        // A paused socket ends once it is read again.
        if payload_io::end_reading(owner.get()) && flows(owner.get(), socket) {
            queue_read_end(owner.get());
        }
        return boolean(false);
    }
    let Some(bytes) = socket_unshift_bytes(chunk.get(), encoding) else {
        let error = unshift_refused(chunk.get());
        destroy(owner.get(), error);
        return boolean(false);
    };
    // The conversion can run JS, so the listeners are counted after it.
    let listeners = events::listener_count(owner.get(), "data");
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field access ends before allocation or JS.
    let (put, room) = unsafe {
        let Ok(payload) = p::socket_ptr(socket) else {
            return boolean(false);
        };
        let fields = &mut (*payload).ext;
        let put = if bytes.is_empty() {
            Put::Held(false)
        } else if fields.read_end_emitted {
            Put::Ended
        } else if flowing(fields.flowing, listeners)
            && listeners != 0
            && fields.read_buffer.is_empty()
        {
            // Bytes are not decoded: only text gets the socket's encoding.
            Put::Now(fields.encoding.filter(|_| value.is_any_string()))
        } else {
            let first = fields.read_buffer.is_empty();
            // These bytes go before the part of a character the decoder holds.
            let held = std::mem::take(&mut fields.undecoded);
            for byte in bytes.iter().chain(&held).rev() {
                fields.read_buffer.push_front(*byte);
            }
            let flows = fields.flowing == Some(true);
            Put::Held(first && !fields.resume_scheduled && (flows || !fields.read_ended))
        };
        let length = fields.read_buffer.len();
        (put, !fields.read_ended && length < HIGH_WATER_MARK)
    };
    match put {
        Put::Now(encoding) => {
            let value = chunk_value(&bytes, encoding);
            events::emit(owner.get(), "data", &[value]);
        }
        Put::Held(true) => schedule_readable(owner.get()),
        Put::Held(false) => {}
        Put::Ended => {
            destroy(owner.get(), unshift_after_end());
            return boolean(false);
        }
    }
    boolean(room)
}
