//! The checks of `new net.Socket(options)` and `socket.connect(options)`.

use super::payload_transport as p;
use perry_ffi::{ErrorKind, JsValue, TransientRootScope, throw_with_code};

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
    fn js_util_inspect(value: f64, options: f64) -> f64;
    fn js_runtime_describe_received(value: f64) -> f64;
}

fn boxed(value: f64) -> JsValue {
    JsValue::from_bits(value.to_bits())
}

fn truthy(value: f64) -> bool {
    // SAFETY: Truthiness reads a live value and runs no JS.
    unsafe { js_is_truthy(value) != 0 }
}

/// Node's `ERR_INVALID_ARG_TYPE`. A name with a dot is the option of an object.
pub fn throw_invalid_type(name: &str, expected: &str, value: f64) -> ! {
    // SAFETY: The describer reads a live value on this agent and returns a string.
    let received = unsafe { crate::jsvalue_to_owned_string(js_runtime_describe_received(value)) };
    let kind = match name.contains('.') {
        true => "property",
        false => "argument",
    };
    throw_with_code(
        &format!(
            "The \"{name}\" {kind} must be {expected}. Received {}",
            received.unwrap_or_default()
        ),
        "ERR_INVALID_ARG_TYPE",
        ErrorKind::TypeError,
    )
}

fn refuse_value(name: &str, problem: &str, value: f64) -> ! {
    // SAFETY: The inspector reads a live value on this agent and returns a string.
    let received =
        unsafe { crate::jsvalue_to_owned_string(js_util_inspect(value, p::undefined())) };
    throw_with_code(
        &format!(
            "The property '{name}' {problem}. Received {}",
            received.unwrap_or_default()
        ),
        "ERR_INVALID_ARG_VALUE",
        ErrorKind::TypeError,
    )
}

/// `perry_runtime::validators::format_range_received` for a crate that links
/// `perry-ffi` rather than the runtime: Node's `ERR_OUT_OF_RANGE` clause groups
/// an integer beyond 2^32 with `_` and keeps the sign of `-0`.
pub fn format_received_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n < 0.0 { "-Infinity" } else { "Infinity" }.to_string();
    }
    if n == 0.0 && n.is_sign_negative() {
        return "-0".to_string();
    }
    let text = format!("{n}");
    if n.fract() != 0.0 || n.abs() <= 4_294_967_296.0 || n.abs() >= 1e21 {
        return text;
    }
    let (sign, digits) = text.split_at(usize::from(n < 0.0));
    let mut grouped = String::from(sign);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push('_');
        }
        grouped.push(digit);
    }
    grouped
}

/// Node's `validateInt32`.
pub(crate) fn int32(name: &str, value: f64, min: i32, max: i32) -> i32 {
    let number = match boxed(value).is_number() {
        true => boxed(value).to_number(),
        false => throw_invalid_type(name, "of type number", value),
    };
    let expected = if number.fract() != 0.0 || !number.is_finite() {
        "an integer".to_string()
    } else if number < f64::from(min) || number > f64::from(max) {
        format!(">= {min} && <= {max}")
    } else {
        return number as i32;
    };
    throw_with_code(
        &format!(
            "The value of \"{name}\" is out of range. It must be {expected}. Received {}",
            format_received_number(number)
        ),
        "ERR_OUT_OF_RANGE",
        ErrorKind::RangeError,
    )
}

/// What a socket takes from its constructor's options.
#[derive(Default)]
pub(crate) struct SocketOptions {
    pub(crate) type_of_service: u8,
    /// `None` for the default.
    pub(crate) write_high_water: Option<usize>,
}

pub(crate) fn socket(options: f64) -> SocketOptions {
    if !boxed(options).is_pointer() {
        return SocketOptions::default();
    }
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let option = |name: &str| p::own_get(options.get(), name);
    for (name, key) in [
        ("options.objectMode", "objectMode"),
        ("options.readableObjectMode", "readableObjectMode"),
        ("options.writableObjectMode", "writableObjectMode"),
    ] {
        let value = option(key);
        if truthy(value) {
            refuse_value(name, "is not supported", value);
        }
    }
    let mut write_high_water = None;
    for (name, key) in [
        ("options.readableHighWaterMark", "readableHighWaterMark"),
        ("options.writableHighWaterMark", "writableHighWaterMark"),
    ] {
        let absent = |value| boxed(value).is_undefined() || boxed(value).is_null();
        let both = option("highWaterMark");
        let value = if absent(both) { option(key) } else { both };
        if absent(value) {
            continue;
        }
        let number = boxed(value).to_number();
        if !boxed(value).is_number() || number.fract() != 0.0 || number.is_nan() || number < 0.0 {
            refuse_value(name, "is invalid", value);
        }
        if key == "writableHighWaterMark" {
            write_high_water = Some(number as usize);
        }
    }
    let tos = option("typeOfService");
    let type_of_service = match boxed(tos).is_undefined() {
        true => 0,
        false => int32("options.typeOfService", tos, 0, 255) as u8,
    };
    let list = option("blockList");
    if truthy(list) && !boxed(crate::js_net_block_list_is_block_list(list)).to_bool() {
        throw_invalid_type("options.blockList", "an net.BlockList", list);
    }
    SocketOptions {
        type_of_service,
        write_high_water,
    }
}

/// The endpoint checks of `connect(options)`, in the order in which Node reports
/// them. The port's range and the attempt timeout are checked by the caller.
pub(crate) fn connect(options: f64) {
    let scope = TransientRootScope::enter();
    let options = scope.root_nanbox(options);
    let option = |name: &str| p::own_get(options.get(), name);
    let absent = |value| boxed(value).is_undefined() || boxed(value).is_null();
    let port = scope.root_nanbox(option("port"));
    let path = option("path");
    if boxed(port.get()).is_undefined() && absent(path) {
        port_or_path(port.get());
    }
    if truthy(path) {
        if !boxed(path).is_any_string() {
            throw_invalid_type("options.path", "of type string", path);
        }
        return;
    }
    host(option("host"));
    if !boxed(port.get()).is_undefined() {
        port_or_path(port.get());
    }
    let auto_select = option("autoSelectFamily");
    if !absent(auto_select) && !boxed(auto_select).is_bool() {
        throw_invalid_type("options.autoSelectFamily", "of type boolean", auto_select);
    }
}

/// The port of `connect(port)`, or of options that name no path.
pub(crate) fn port_or_path(port: f64) {
    if boxed(port).is_undefined() {
        throw_with_code(
            "The \"options\" or \"port\" or \"path\" argument must be specified",
            "ERR_MISSING_ARGS",
            ErrorKind::TypeError,
        );
    }
    if !boxed(port).is_number() && !boxed(port).is_any_string() {
        throw_invalid_type("options.port", "one of type number or string", port);
    }
}

/// `options.host`, whatever way it was given.
pub(crate) fn host(value: f64) {
    if !truthy(value) {
        return;
    }
    // SAFETY: The conversion reads a live string value on this agent.
    match unsafe { crate::jsvalue_to_owned_string(value) } {
        Some(host) if !host.contains('\0') => {}
        Some(_) => {
            let problem = "must be a string without null bytes";
            refuse_value("options.host", problem, value)
        }
        None => throw_invalid_type("options.host", "of type string", value),
    }
}

/// Node's `toNumber`: text is a port when it is a number that is not negative.
pub(crate) fn is_port(text: &str) -> bool {
    port_number(text) >= 0.0
}

/// `Number(text)` for decimal text, NaN for any other.
pub(crate) fn port_number(text: &str) -> f64 {
    match text.trim() {
        "" => 0.0,
        text if text
            .bytes()
            .all(|b| b.is_ascii_digit() || b"+.eE".contains(&b)) =>
        {
            text.parse().unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_a_port_only_when_it_is_a_number() {
        for text in ["80", " 80 ", "", "8e1"] {
            assert!(is_port(text), "{text:?}");
        }
        for text in ["/tmp/socket", "-1", "80x", "infinity", "e"] {
            assert!(!is_port(text), "{text:?}");
        }
    }
}
