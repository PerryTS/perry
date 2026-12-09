//! Node-compatible argument validation for the `node:net` surface (#2013):
//! `server.listen(port)` / `socket.connect(port)` port range checks,
//! `net.createServer(options)` options-type check, and
//! `socket.setTimeout(msecs)` number/range check.
//!
//! Node throws synchronously on these bad arguments with a specific `.code`
//! (`ERR_SOCKET_BAD_PORT` / `ERR_INVALID_ARG_TYPE` / `ERR_OUT_OF_RANGE`);
//! Perry previously coerced silently (`as u16` / ignored), so
//! `assert.throws`-style tests saw "Missing expected exception". These helpers
//! reuse the generic Node-error primitives in [`crate::fs::validate`]
//! (`is_numeric`, `describe_received`, `throw_type_error_with_code`,
//! `throw_range_error_named`) — the shared validation home the issue calls out.
//!
//! The port/timeout validators are plain Rust fns called from the `perry-ext-net`
//! socket entry points (which already link `perry-runtime`); the
//! `createServer` validator is `#[unsafe(no_mangle)]` so the `Expr::NetCreateServer`
//! codegen can call it by symbol, mirroring the Buffer factory validators.

use crate::fs::validate::{
    describe_received, is_numeric, throw_error_with_code, throw_range_error_named,
    throw_type_error_with_code,
};
use crate::value::JSValue;

/// Render a finite/non-finite number the way Node prints the bare `Received …`
/// clause of an `ERR_OUT_OF_RANGE` message (no `type number (...)` wrapper).
fn format_received_number(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .to_string();
    }
    if n.fract() == 0.0 && n.abs() < 1e21 {
        format!("{}", n as i64)
    } else {
        format!("{}", n)
    }
}

/// Node's `validatePort`: a numeric `port` must be an integer in `[0, 65535]`
/// (`>= 0 && < 65536`); `NaN`, negatives, out-of-range, and non-integers throw
/// `RangeError [ERR_SOCKET_BAD_PORT]`. Non-numeric values (a string is a pipe
/// path, `undefined` requests a random port, an object is an options bag) are
/// left untouched for the caller's existing arg-shape handling — only *numbers*
/// are range-checked here, matching Node, where `listen('x')` does not throw.
///
/// `listen` is `true` for `server.listen` (whose message is prefixed
/// `options.port`) and `false` for `socket.connect` (prefixed `Port`).
fn validate_net_port(value: f64, listen: bool) {
    let jv = JSValue::from_bits(value.to_bits());
    if !is_numeric(jv) {
        return;
    }
    let n = jv.as_number();
    if n.is_finite() && n.fract() == 0.0 && (0.0..65536.0).contains(&n) {
        return;
    }
    let prefix = if listen { "options.port" } else { "Port" };
    // The bad value is always numeric here (we returned early otherwise), so
    // render the `type number (...)` clause directly — this avoids depending on
    // `describe_received`'s string/bigint/Infinity handling.
    let message = format!(
        "{prefix} should be >= 0 and < 65536. Received type number ({}).",
        format_received_number(n)
    );
    throw_range_error_named(&message, "ERR_SOCKET_BAD_PORT");
}

/// C-ABI entry for `server.listen(port)` port validation. `perry-ext-net`
/// declares and calls this by symbol (it has no Cargo dependency on
/// `perry-runtime` — the #2041 C-ABI pattern).
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_listen_port(value: f64) {
    validate_net_port(value, true);
}

/// C-ABI entry for `socket.connect(port)` / `net.connect({ port })` port
/// validation.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_connect_port(value: f64) {
    validate_net_port(value, false);
}

/// `socket.setTimeout(msecs)` — Node `validateNumber` + non-negative-finite
/// range check: a non-number throws `ERR_INVALID_ARG_TYPE`; `NaN`, `Infinity`,
/// or a negative value throws `ERR_OUT_OF_RANGE`. No-op on a valid value.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_socket_timeout(value: f64) {
    let jv = JSValue::from_bits(value.to_bits());
    if !is_numeric(jv) {
        let message = format!(
            "The \"msecs\" argument must be of type number. Received {}",
            describe_received(value)
        );
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let n = jv.as_number();
    if !(n.is_finite() && n >= 0.0) {
        let message = format!(
            "The value of \"msecs\" is out of range. It must be a non-negative finite number. Received {}",
            format_received_number(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_tos(value: f64) -> i32 {
    let jv = JSValue::from_bits(value.to_bits());
    if !is_numeric(jv) {
        let message = format!(
            "The \"tos\" argument must be of type number. Received {}",
            describe_received(value)
        );
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let n = jv.as_number();
    if n.is_nan() {
        let message = format!(
            "The \"tos\" argument must be of type number. Received {}",
            describe_received(value)
        );
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    if !(n.is_finite() && n.fract() == 0.0) {
        let message = format!(
            "The value of \"tos\" is out of range. It must be an integer. Received {}",
            format_received_number(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
    if !(0.0..=255.0).contains(&n) {
        let message = format!(
            "The value of \"tos\" is out of range. It must be >= 0 && <= 255. Received {}",
            format_received_number(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
    n as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_block_list_prefix(prefix: f64, max: f64) -> i32 {
    let jv = JSValue::from_bits(prefix.to_bits());
    if !is_numeric(jv) {
        let message = format!(
            "The \"prefix\" argument must be of type number. Received {}",
            describe_received(prefix)
        );
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let n = jv.as_number();
    if !(n.is_finite() && n.fract() == 0.0) {
        let message = format!(
            "The value of \"prefix\" is out of range. It must be an integer. Received {}",
            format_received_number(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
    if !(0.0..=max).contains(&n) {
        let message = format!(
            "The value of \"prefix\" is out of range. It must be >= 0 && <= {}. Received {}",
            format_received_number(max),
            format_received_number(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
    n as i32
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_throw_invalid_address() -> ! {
    throw_error_with_code("Invalid socket address", "ERR_INVALID_ADDRESS")
}

/// `net.setDefaultAutoSelectFamily(value)` accepts only booleans.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_default_auto_select_family(value: f64) -> i32 {
    let jv = JSValue::from_bits(value.to_bits());
    if !jv.is_bool() {
        let message = format!(
            "The \"value\" argument must be of type boolean. Received {}",
            describe_received(value)
        );
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    if jv.as_bool() {
        1
    } else {
        0
    }
}

/// `net.setDefaultAutoSelectFamilyAttemptTimeout(value)` accepts an integer
/// in `[1, 2147483647]`, then applies Node's effective 10ms minimum.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_default_auto_select_family_attempt_timeout(value: f64) -> i32 {
    validate_attempt_timeout(value, "\"value\" argument", "value")
}

/// `options.autoSelectFamilyAttemptTimeout` of `socket.connect()`: Node's
/// `validateInt32(value, name, 1)`, then the same 10ms minimum.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_connect_attempt_timeout(value: f64) -> i32 {
    let name = "options.autoSelectFamilyAttemptTimeout";
    validate_attempt_timeout(value, &format!("\"{name}\" property"), name)
}

/// `ERR_OUT_OF_RANGE`'s `Received` clause: an integer beyond 2^32 is
/// grouped with `_`, as Node's `addNumericalSeparator` writes it.
fn out_of_range_received(n: f64) -> String {
    let text = format_received_number(n);
    if n.fract() != 0.0 || n.abs() <= 4_294_967_296.0 || !n.is_finite() {
        return text;
    }
    let (sign, digits) = text.split_at(usize::from(n < 0.0));
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            grouped.push('_');
        }
        grouped.push(digit);
    }
    format!("{sign}{grouped}")
}

fn validate_attempt_timeout(value: f64, subject: &str, name: &str) -> i32 {
    let jv = JSValue::from_bits(value.to_bits());
    if !is_numeric(jv) {
        let message = format!(
            "The {subject} must be of type number. Received {}",
            describe_received(value)
        );
        throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let n = jv.as_number();
    if !(n.is_finite() && n.fract() == 0.0) {
        let message = format!(
            "The value of \"{name}\" is out of range. It must be an integer. Received {}",
            out_of_range_received(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
    if !(1.0..=2147483647.0).contains(&n) {
        let message = format!(
            "The value of \"{name}\" is out of range. It must be >= 1 && <= 2147483647. Received {}",
            out_of_range_received(n)
        );
        throw_range_error_named(&message, "ERR_OUT_OF_RANGE");
    }
    (n as i32).max(10)
}

/// `net.createServer(options?, connectionListener?)` — the first positional
/// argument must be either a function (the connection listener) or an object
/// (the options bag); `null`/`undefined` are accepted as "no options". A
/// number/boolean/string/bigint throws `TypeError [ERR_INVALID_ARG_TYPE]`,
/// matching Node's `Server` constructor. Closures and objects (incl. arrays)
/// are both `POINTER_TAG`, so a single `is_pointer` check covers the accepted
/// reference kinds. Diverges via `js_throw` on a bad value; no-op otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_create_server_options(value: f64) {
    let jv = JSValue::from_bits(value.to_bits());
    if jv.is_undefined() || jv.is_null() || jv.is_pointer() {
        return;
    }
    let message = format!(
        "The \"options\" argument must be of type object. Received {}",
        describe_received(value)
    );
    throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
}

fn pointer_addr(value: f64) -> Option<usize> {
    let bits = value.to_bits();
    let jv = JSValue::from_bits(bits);
    if jv.is_pointer() {
        Some(jv.as_pointer::<u8>() as usize)
    } else if (bits >> 48) == 0 {
        Some(bits as usize)
    } else {
        None
    }
}

unsafe fn array_from_value(value: f64) -> *const crate::array::ArrayHeader {
    let Some(addr) = pointer_addr(value) else {
        return std::ptr::null();
    };
    if addr < crate::gc::GC_HEADER_SIZE + 0x1000 {
        return std::ptr::null();
    }
    let gc_header =
        ((addr as *const u8).sub(crate::gc::GC_HEADER_SIZE)) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_array!((*gc_header).obj_type) {
        return std::ptr::null();
    }
    addr as *const crate::array::ArrayHeader
}

fn is_function_value(value: f64) -> bool {
    pointer_addr(value)
        .map(crate::closure::is_closure_ptr)
        .unwrap_or(false)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_net_callback_ptr(value: f64) -> i64 {
    if is_function_value(value) {
        pointer_addr(value).unwrap_or(0) as i64
    } else {
        0
    }
}

fn boxed_object(ptr: *mut crate::object::ObjectHeader) -> f64 {
    f64::from_bits(JSValue::pointer(ptr as *mut u8).bits())
}

unsafe fn object_from_shape(
    shape_id: u32,
    packed_keys: &'static [u8],
    values: &[f64],
) -> *mut crate::object::ObjectHeader {
    let obj = crate::object::js_object_alloc_with_shape(
        shape_id,
        values.len() as u32,
        packed_keys.as_ptr(),
        packed_keys.len() as u32,
    );
    for (index, value) in values.iter().enumerate() {
        crate::object::js_object_set_field(obj, index as u32, JSValue::from_bits(value.to_bits()));
    }
    obj
}

/// Node's legacy `net._normalizeArgs(args)` helper. It accepts the raw
/// overload argument array and returns `[options, callback]`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_normalize_args(args_value: f64) -> f64 {
    let args = array_from_value(args_value);
    let len = if args.is_null() {
        0
    } else {
        crate::array::js_array_length(args)
    };
    let arg = |index: u32| -> f64 {
        if !args.is_null() && index < len {
            crate::array::js_array_get_f64(args, index)
        } else {
            f64::from_bits(JSValue::undefined().bits())
        }
    };

    let first = arg(0);
    let first_value = JSValue::from_bits(first.to_bits());
    let first_is_string = first_value.is_string() || first_value.is_short_string();
    let first_is_object_options = first_value.is_pointer() && !is_function_value(first);

    let options = if len == 0 {
        boxed_object(object_from_shape(0x4E45_5400, b"", &[]))
    } else if first_is_object_options {
        first
    } else if first_is_string {
        boxed_object(object_from_shape(0x4E45_5401, b"path\0", &[first]))
    } else {
        let second = arg(1);
        let second_value = JSValue::from_bits(second.to_bits());
        if second_value.is_string() || second_value.is_short_string() {
            boxed_object(object_from_shape(
                0x4E45_5402,
                b"port\0host\0",
                &[first, second],
            ))
        } else {
            boxed_object(object_from_shape(0x4E45_5403, b"port\0", &[first]))
        }
    };

    let callback = if is_function_value(arg(2)) {
        arg(2)
    } else if is_function_value(arg(1)) {
        arg(1)
    } else {
        f64::from_bits(JSValue::null().bits())
    };

    let mut result = crate::array::js_array_alloc(2);
    result = crate::array::js_array_push_f64(result, options);
    result = crate::array::js_array_push_f64(result, callback);
    f64::from_bits(JSValue::pointer(result as *mut u8).bits())
}

/// Function-shaped placeholder for Node's internal helper. Full handle
/// creation is covered by the public `createServer`/`Server` paths.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_create_server_handle_stub(
    _address: f64,
    _port: f64,
    _address_type: f64,
    _fd: f64,
    _flags: f64,
) -> f64 {
    f64::from_bits(JSValue::undefined().bits())
}

/// Admit only object options bags (not arrays), while allowing the default.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_socket_address_options(value: f64) {
    use crate::builtins::arithmetic::{classify_value_typeof, ValueTypeofTag};

    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let jv = JSValue::from_bits(value.get_nanbox_u64());
    if jv.is_undefined() {
        return;
    }
    // Classify BEFORE IsArray: untagged numeric bits, including subnormals,
    // must never reach IsArray's legacy raw-pointer header inspection.
    if jv.is_null()
        || classify_value_typeof(value.get_nanbox_f64()) != ValueTypeofTag::Object
        || crate::array::js_array_is_array(value.get_nanbox_f64()).to_bits()
            == crate::value::TAG_TRUE
    {
        crate::fs::validate::throw_received_type_error(
            "The \"options\" argument must be of type object. Received ",
            value.get_nanbox_f64(),
        );
    }
}

/// Validate the original family value before address or numeric coercion.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_socket_address_family(value: f64) -> i32 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let jv = JSValue::from_bits(value.get_nanbox_u64());
    if jv.is_undefined() {
        return 0;
    }
    let text = if jv.is_any_string() {
        Some(crate::value::boxed_text::get_string_content(
            value.get_nanbox_f64(),
        ))
    } else {
        None
    };
    match text.as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("ipv4") => return 0,
        Some("ipv6") => return 1,
        _ => {}
    }
    let received = if let Some(text) = text {
        format!("'{text}'")
    } else if is_numeric(jv) {
        format_received_number(jv.as_number())
    } else {
        describe_received(value.get_nanbox_f64())
    };
    crate::validators::throw_invalid_arg_value("options.family", "is invalid", &received);
}

/// Default only undefined, then reuse the shared unsigned-integer validator.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_socket_address_flowlabel(value: f64) -> u32 {
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        0
    } else {
        crate::validators::validate_uint32(value, "options.flowlabel")
    }
}

/// Preserve the original JS argument through validation before the parser FFI.
#[unsafe(no_mangle)]
pub extern "C" fn js_net_validate_socket_address_parse_input(value: f64) -> i64 {
    if !JSValue::from_bits(value.to_bits()).is_any_string() {
        crate::fs::validate::throw_received_type_error(
            "The \"input\" argument must be of type string. Received ",
            value,
        );
    }
    crate::value::js_value_to_str_ptr_for_ffi(value)
}

#[cfg(test)]
#[test]
fn statics2_socket_address_parse_rejects_non_strings() {
    for value in [
        f64::from_bits(crate::value::TAG_UNDEFINED),
        f64::from_bits(crate::value::TAG_NULL),
        1.0,
    ] {
        assert!(
            crate::exception::catch_js_throw(|| js_net_validate_socket_address_parse_input(value))
                .is_err()
        );
    }
}

/// The address class `net.isIP` reports for `s`: 4 (an IPv4 dotted quad),
/// 6 (an IPv6 address, optionally with a `%zone`), else 0.
pub fn classify_ip(s: &str) -> i32 {
    if is_ipv4_str(s) {
        4
    } else if is_ipv6_str(s) {
        6
    } else {
        0
    }
}

/// `classify_ip` over the UTF-8 text `text[..len]`, for perry-ext-net's
/// sockets (it links the runtime by symbol).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_net_classify_ip(text: *const u8, len: usize) -> i32 {
    let bytes = unsafe { std::slice::from_raw_parts(text, len) };
    std::str::from_utf8(bytes).map_or(0, classify_ip)
}

fn is_ipv4_str(s: &str) -> bool {
    s.parse::<std::net::Ipv4Addr>().is_ok()
}

fn is_ipv6_str(s: &str) -> bool {
    if s.contains('[') || s.contains(']') {
        return false;
    }
    let address = match s.split_once('%') {
        Some((address, zone)) => {
            if zone.is_empty()
                || zone.contains('%')
                || !zone
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b':'))
            {
                return false;
            }
            address
        }
        None => s,
    };
    address.parse::<std::net::Ipv6Addr>().is_ok()
}

/// ToString(input) (ECMA-262 7.1.17): node's address tests run
/// `RegExpPrototypeExec` on the input, which converts it (a Symbol throws a
/// TypeError; an object runs its ToPrimitive with hint string).
fn ip_input_text(input: f64) -> String {
    let text = crate::builtins::js_template_string_coerce(input);
    crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(text as i64))
}

// `net.isIP(input)` (node lib/internal/net.js isIP): ToString of the input,
// which may run its `@@toPrimitive` / `toString` / `valueOf` (a Symbol, or an
// object with neither callable, is a TypeError); then 0, 4 or 6. It keeps
// nothing and calls nothing else.
crate::realm_decl! { "node:net.isIP", effects = { coerce(arg(0), ToPrimitive); throws(fresh(TypeError.prototype)); returns(prim(num)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_net_is_ip(input: f64) -> f64 {
    f64::from_bits(JSValue::number(classify_ip(&ip_input_text(input)) as f64).bits())
}

// `net.isIPv4(input)` / `net.isIPv6(input)`: the same ToString, then a Boolean.
crate::realm_decl! { "node:net.isIPv4", effects = { coerce(arg(0), ToPrimitive); throws(fresh(TypeError.prototype)); returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_net_is_ipv4(input: f64) -> f64 {
    f64::from_bits(JSValue::bool(is_ipv4_str(&ip_input_text(input))).bits())
}

crate::realm_decl! { "node:net.isIPv6", effects = { coerce(arg(0), ToPrimitive); throws(fresh(TypeError.prototype)); returns(prim(bool)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_net_is_ipv6(input: f64) -> f64 {
    f64::from_bits(JSValue::bool(is_ipv6_str(&ip_input_text(input))).bits())
}
