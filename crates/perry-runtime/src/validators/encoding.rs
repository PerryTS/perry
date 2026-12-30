//! The encodings of the writable streams.

use crate::value::JSValue;

/// Throws `ERR_UNKNOWN_ENCODING` unless `value` names an encoding.
pub(crate) fn validate_encoding(value: f64) {
    if crate::buffer::js_buffer_is_encoding(value) == 0 {
        throw_unknown_encoding(value);
    }
}

/// Node's `ERR_UNKNOWN_ENCODING`, whose message formats `value` with `%s`.
#[cold]
pub fn throw_unknown_encoding(value: f64) -> ! {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    // `js_util_format` replaces a lone surrogate, which the message keeps.
    let text = if JSValue::from_bits(value.get_nanbox_u64()).is_any_string() {
        value.get_nanbox_f64()
    } else {
        let template = crate::string::js_string_from_bytes(b"%s".as_ptr(), 2);
        let template = scope.root_nanbox_u64(JSValue::string_ptr(template).bits());
        let values = crate::array::js_array_alloc(2);
        let values = crate::array::js_array_push_f64(values, template.get_nanbox_f64());
        let values = crate::array::js_array_push_f64(values, value.get_nanbox_f64());
        crate::builtins::js_util_format(values)
    };
    let mut message = b"Unknown encoding: ".to_vec();
    crate::string::with_string_value_bytes(text, |text| message.extend_from_slice(text));
    let message = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::node_submodules::register_error_code_pub(message, "ERR_UNKNOWN_ENCODING");
    crate::exception::throw_core(crate::error::CoreError::type_error(message))
}

/// The check of `write(chunk, encoding)`: a truthy encoding names one node
/// knows, and "buffer" goes with bytes only. A function there is the callback.
pub(crate) fn validate_write_encoding(chunk: f64, encoding: f64) {
    if crate::value::js_is_truthy(encoding) == 0
        || super::is_closure_value(encoding)
        || crate::proxy_hooks::proxy_wraps_callable(encoding)
    {
        return;
    }
    let names_bytes = !JSValue::from_bits(chunk.to_bits()).is_any_string()
        && crate::string::with_string_value_bytes(encoding, |name| name == b"buffer") == Some(true);
    if !names_bytes {
        validate_encoding(encoding);
    }
}

/// The encoding that `setDefaultEncoding(encoding)` stores: a name in lower case.
pub(crate) fn default_encoding(encoding: f64) -> f64 {
    let lower = crate::string::with_string_value_bytes(encoding, <[u8]>::to_ascii_lowercase);
    let encoding = match lower {
        Some(name) => {
            let name = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            f64::from_bits(JSValue::string_ptr(name).bits())
        }
        None => encoding,
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let encoding = scope.root_nanbox_f64(encoding);
    validate_encoding(encoding.get_nanbox_f64());
    encoding.get_nanbox_f64()
}
