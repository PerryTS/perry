use perry_ffi::get_handle;

use crate::server::http2_server::{
    bind_handle_method, bool_value, empty_object_value, pairs_to_js_object, Http2StreamHandle,
};
use crate::server::request::handle_to_pointer_f64;
use crate::server::types::TAG_UNDEFINED;

/// What only a server stream answers to (`http2_server::server_stream`).
static SERVER_METHODS: [&[u8]; 14] = [
    b"once",
    b"prependOnceListener",
    b"removeListener",
    b"off",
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
            "on" => bind_handle_method(handle, b"on"),
            "addListener" => bind_handle_method(handle, b"addListener"),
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
                .map(|s| s.id as f64)
                .unwrap_or(0.0),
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
            "rstCode" => get_handle::<Http2StreamHandle>(handle)
                .map(|s| f64::from(s.rst_code as u32))
                .unwrap_or(0.0),
            "headersSent" => bool_value(
                get_handle::<Http2StreamHandle>(handle)
                    .map(|s| s.headers_sent)
                    .unwrap_or(false),
            ),
            "sentHeaders" => match get_handle::<Http2StreamHandle>(handle) {
                Some(stream) if stream.exchange.is_none() => {
                    pairs_to_js_object(&stream.sent_headers)
                }
                Some(stream) if stream.headers_sent => {
                    let scope = perry_ffi::TransientRootScope::enter();
                    let headers = scope.root_nanbox(pairs_to_js_object(&stream.sent_headers));
                    let status = f64::from(stream.response_status);
                    perry_ffi::runtime_set(headers.get(), b":status", status);
                    headers.get()
                }
                _ => undef,
            },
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
