use perry_ffi::get_handle;

use crate::server::http2_server::{
    Http2StreamHandle, bool_value, empty_object_value, object, server_stream,
};
use crate::server::types::{TAG_NULL, TAG_UNDEFINED};

/// A member of an `Http2Stream` that tells of its state.
pub(crate) fn stream_property(handle: i64, name: &str) -> f64 {
    let undef = f64::from_bits(TAG_UNDEFINED);
    match name {
        "pushAllowed" => bool_value(false),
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
        "readable" => {
            bool_value(!server_stream::is_destroyed(handle) && !server_stream::end_emitted(handle))
        }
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
            .filter(|stream| !stream.destroyed)
            .map(|s| object::value(s.session_handle))
            .unwrap_or(undef),
        "headRequest" => bool_value(server_stream::is_head_request(handle)),
        "state" => empty_object_value(),
        "bufferSize" => 0.0,
        "endAfterHeaders" => bool_value(false),
        _ => undef,
    }
}
