use perry_ffi::get_handle;

use crate::server::http2_server::{
    Http2StreamHandle, bind_handle_method, bool_value, emitter, empty_object_value, server_stream,
};
use crate::server::request::handle_to_pointer_f64;
use crate::server::types::{TAG_NULL, TAG_UNDEFINED};

/// The members of a stream that has its messages (`http2_server::server_stream`).
static SERVER_METHODS: [&[u8]; 10] = [
    b"read",
    b"pause",
    b"resume",
    b"pipe",
    b"@@asyncIterator",
    b"iterator",
    b"write",
    b"cork",
    b"uncork",
    b"destroy",
];

pub(crate) fn server_method(handle: i64, name: &str) -> Option<&'static [u8]> {
    let method = SERVER_METHODS
        .iter()
        .find(|method| **method == name.as_bytes())?;
    get_handle::<Http2StreamHandle>(handle)?.exchange?;
    Some(method)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_ext_http2_stream_dispatch_property(
    handle: i64,
    property_ptr: *const u8,
    property_len: usize,
) -> f64 {
    unsafe {
        let undef = f64::from_bits(TAG_UNDEFINED);
        let property =
            String::from_utf8_lossy(std::slice::from_raw_parts(property_ptr, property_len))
                .into_owned();
        match property.as_str() {
            name if let Some(method) = emitter::method(handle, name) => {
                bind_handle_method(handle, method)
            }
            "setEncoding" => bind_handle_method(handle, b"setEncoding"),
            "pushAllowed" => bool_value(false),
            name if let Some(method) = server_method(handle, name) => {
                bind_handle_method(handle, method)
            }
            "respond" => bind_handle_method(handle, b"respond"),
            "end" => bind_handle_method(handle, b"end"),
            "close" => bind_handle_method(handle, b"close"),
            "setTimeout" => bind_handle_method(handle, b"setTimeout"),
            "priority" => bind_handle_method(handle, b"priority"),
            "additionalHeaders" => bind_handle_method(handle, b"additionalHeaders"),
            "pushStream" => bind_handle_method(handle, b"pushStream"),
            "respondWithFD" => bind_handle_method(handle, b"respondWithFD"),
            "respondWithFile" => bind_handle_method(handle, b"respondWithFile"),
            "sendTrailers" => bind_handle_method(handle, b"sendTrailers"),
            "id" => get_handle::<Http2StreamHandle>(handle)
                .filter(|s| !s.pending)
                .map_or(undef, |s| s.id as f64),
            "pending" => bool_value(
                get_handle::<Http2StreamHandle>(handle)
                    .map(|s| s.pending)
                    .unwrap_or(false),
            ),
            "closed" => bool_value(
                get_handle::<Http2StreamHandle>(handle)
                    .map(|s| s.closed)
                    .unwrap_or(false),
            ),
            "destroyed" => bool_value(
                get_handle::<Http2StreamHandle>(handle)
                    .map(|s| s.destroyed)
                    .unwrap_or(false),
            ),
            "aborted" => bool_value(
                get_handle::<Http2StreamHandle>(handle)
                    .map(|s| s.aborted)
                    .unwrap_or(false),
            ),
            "readable" => bool_value(
                !server_stream::is_destroyed(handle) && !server_stream::end_emitted(handle),
            ),
            "readableEnded" => bool_value(server_stream::end_emitted(handle)),
            // For `finished()`, which also takes a stream with nothing left to read.
            "@@readableFinished" => bool_value(server_stream::is_read_to_end(handle)),
            "writable" => bool_value(
                !server_stream::is_destroyed(handle) && !server_stream::writable_ended(handle),
            ),
            "writableEnded" => bool_value(server_stream::writable_was_ended(handle)),
            "writableFinished" => bool_value(server_stream::writable_finished(handle)),
            "errored" => match server_stream::errored(handle) {
                error if error.to_bits() == TAG_UNDEFINED => f64::from_bits(TAG_NULL),
                error => error,
            },
            "rstCode" => get_handle::<Http2StreamHandle>(handle)
                .map(|s| f64::from(s.rst_code as u32))
                .unwrap_or(0.0),
            "headersSent" => bool_value(server_stream::head_is_sent(handle)),
            "sentHeaders" => server_stream::sent_headers(handle),
            "sentTrailers" => {
                get_handle::<Http2StreamHandle>(handle).map_or(undef, |s| s.sent_trailers)
            }
            "sentInfoHeaders" => {
                get_handle::<Http2StreamHandle>(handle).map_or(undef, |s| s.sent_info_headers)
            }
            "session" => get_handle::<Http2StreamHandle>(handle)
                .map(|s| handle_to_pointer_f64(s.session_handle))
                .unwrap_or(undef),
            "state" => empty_object_value(),
            "bufferSize" => 0.0,
            "endAfterHeaders" => bool_value(false),
            _ => undef,
        }
    }
}
