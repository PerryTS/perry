//! The encoding of the strings that a `WriteStream` writes.

use super::*;

/// The bytes of `chunk`: a string in `encoding`, or in the default one.
pub(super) fn chunk_bytes(id: usize, chunk: f64, encoding: f64) -> Vec<u8> {
    crate::validators::validate_write_encoding(chunk, encoding);
    if !JSValue::from_bits(chunk.to_bits()).is_any_string() {
        return bytes_from_value(chunk);
    }
    let given = crate::value::js_is_truthy(encoding) != 0 && !is_write_callback(encoding);
    let tag = if given {
        crate::buffer::js_encoding_tag_from_value(encoding)
    } else {
        STREAM_REGISTRY.with(|registry| {
            let registry = registry.borrow();
            registry.get(&id).map_or(0, |state| state.default_encoding)
        })
    };
    // Also for utf8: the bytes of the string itself can hold a lone surrogate.
    bytes_from_string_value(chunk, tag)
}

pub(super) extern "C" fn write_stream_set_default_encoding_impl(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    encoding: f64,
) -> f64 {
    let id = stream_id_of(closure);
    let tag = default_encoding_tag(encoding);
    STREAM_REGISTRY.with(|registry| {
        if let Some(state) = registry.borrow_mut().get_mut(&id) {
            state.default_encoding = tag;
        }
    });
    current_receiver_value(this)
}

/// Throws `ERR_UNKNOWN_ENCODING` for a value that names no encoding.
pub(super) fn default_encoding_tag(encoding: f64) -> i32 {
    crate::buffer::js_encoding_tag_from_value(crate::validators::default_encoding(encoding))
}

/// The `encoding` option, or the options that are an encoding, when it is
/// truthy. Throws as node's `getOptions` for a value that names none.
pub(super) fn checked_encoding_option(options: f64) -> Option<f64> {
    let encoding = if JSValue::from_bits(options.to_bits()).is_any_string() {
        options
    } else {
        f64::from_bits(unsafe { options_field_value(options, b"encoding") }?.bits())
    };
    if crate::value::js_is_truthy(encoding) == 0 {
        return None;
    }
    if crate::buffer::js_buffer_is_encoding(encoding) == 0
        && js_string_value(encoding).as_deref() != Some("buffer")
    {
        crate::validators::throw_invalid_arg_value_inspected(
            "encoding",
            "is invalid encoding",
            encoding,
        );
    }
    Some(encoding)
}
