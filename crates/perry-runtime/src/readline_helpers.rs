//! Runtime helpers for classic `node:readline` module-level functions.

use crate::array::{js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64};
use crate::closure::{
    ClosureHeader, get_valid_func_ptr, js_closure_alloc, js_closure_get_capture_f64,
    js_closure_set_capture_f64,
};
use crate::string::{StringHeader, js_string_from_bytes};
use crate::value::{JSValue, TAG_UNDEFINED, js_jsvalue_to_string};

/// `readline.Interface(...)`, with or without `new`. perry-stdlib has the
/// interface and fills this in a program that imports `node:readline`.
pub static CONSTRUCT_INTERFACE: crate::feature_hooks::Hook<
    unsafe extern "C" fn(*const f64, usize) -> f64,
> = crate::feature_hooks::Hook::empty();

/// `readline.Interface.prototype`, also in a program that imports only
/// `createInterface`.
pub fn interface_prototype() -> f64 {
    crate::object::native_module_registry::install_readline_constructor_metadata();
    // Minted by the export's own body, so that a later `new` constructs it.
    crate::object::native_module::readline_interface_export(0);
    crate::object::native_export_prototype_value("readline", "Interface")
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn boxed_str(bytes: &[u8]) -> f64 {
    let ptr = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn raw_ptr_from_value(value: f64) -> Option<i64> {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_pointer() {
        let raw = js.as_pointer::<u8>() as i64;
        if raw >= 0x10000 {
            return Some(raw);
        }
    }
    None
}

fn is_callable(value: f64) -> bool {
    raw_ptr_from_value(value)
        .map(|raw| !get_valid_func_ptr(raw as *const ClosureHeader).is_null())
        .unwrap_or(false)
}

fn arg(args: *const crate::array::ArrayHeader, index: u32) -> f64 {
    if args.is_null() || index >= js_array_length(args) {
        undefined()
    } else {
        js_array_get_f64(args, index)
    }
}

fn number_arg(value: f64, default: f64) -> f64 {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_number() && value.is_finite() {
        value
    } else {
        default
    }
}

fn validated_callback(args: *const crate::array::ArrayHeader, index: u32) -> f64 {
    let callback = arg(args, index);
    if !JSValue::from_bits(callback.to_bits()).is_undefined() && !is_callable(callback) {
        let message = format!(
            "The \"callback\" argument must be of type function. Received {}",
            crate::fs::validate::describe_received(callback)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    callback
}

fn is_nullish(value: f64) -> bool {
    let js = JSValue::from_bits(value.to_bits());
    js.is_undefined() || js.is_null()
}

/// node's answer when there is nothing to write: the callback comes on a tick.
fn nothing_to_write(callback: f64) -> f64 {
    if let Some(callback) = raw_ptr_from_value(callback).filter(|_| is_callable(callback)) {
        let null = f64::from_bits(crate::value::TAG_NULL);
        // SAFETY: a live closure, and one argument that outlives the call.
        unsafe { crate::builtins::js_queue_next_tick_args(callback, &null, 1) };
    }
    f64::from_bits(crate::value::TAG_TRUE)
}

fn write_escape(stream: f64, bytes: &[u8], callback: f64) -> f64 {
    if is_nullish(stream) {
        return nothing_to_write(callback);
    }
    write_to_output(stream, bytes, &[callback])
}

/// What an interface throws once it is closed.
pub fn use_after_close_error() -> crate::error::CoreError {
    crate::error::CoreError::with_code("readline was closed", "ERR_USE_AFTER_CLOSE", 0)
}

/// Whether `input.<name>` can be called. A TLS socket is a native handle, which
/// has no fields of its own to look at.
pub fn has_method(input: f64, name: &str) -> bool {
    // SAFETY: the name outlives the call.
    let method =
        unsafe { crate::value::js_get_property(input, name.as_ptr() as i64, name.len() as i64) };
    crate::object::value_is_callable(method)
}

/// `output.write(text, ...rest)`: a method call, so that a socket, a subclass
/// and an object with a `write` of its own all get their receiver.
pub fn write_to_output(output: f64, text: &[u8], rest: &[f64]) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let output = scope.root_nanbox_f64(output);
    let rest = scope.root_nanbox_f64_slice(rest);
    let mut args = vec![boxed_str(text)];
    args.extend(rest.iter().map(|value| value.get_nanbox_f64()));
    // SAFETY: the name and `args` outlive the call.
    unsafe {
        crate::object::js_native_call_method(
            output.get_nanbox_f64(),
            b"write".as_ptr().cast(),
            5,
            args.as_ptr(),
            args.len(),
        )
    }
}

/// Takes the text of a chunk of bytes, and leaves a character that it cuts in
/// `partial` for the next one, as node's `StringDecoder`.
pub fn decode_chunk(partial: &mut Vec<u8>, chunk: &[u8]) -> String {
    partial.extend_from_slice(chunk);
    let cut = (1..=partial.len().min(3))
        .map(|tail| partial.len() - tail)
        .find(|&at| {
            std::str::from_utf8(&partial[at..])
                .is_err_and(|err| err.valid_up_to() == 0 && err.error_len().is_none())
        });
    let rest = partial.split_off(cut.unwrap_or(partial.len()));
    let whole = std::mem::replace(partial, rest);
    String::from_utf8(whole)
        .unwrap_or_else(|err| String::from_utf8_lossy(err.as_bytes()).into_owned())
}

fn ansi_clear_line(dir: f64) -> &'static [u8] {
    match number_arg(dir, 0.0) as i32 {
        -1 => b"\x1b[1K",
        1 => b"\x1b[0K",
        _ => b"\x1b[2K",
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_clear_line_args(args: *const crate::array::ArrayHeader) -> f64 {
    let callback = validated_callback(args, 2);
    write_escape(arg(args, 0), ansi_clear_line(arg(args, 1)), callback)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_clear_screen_down_args(
    args: *const crate::array::ArrayHeader,
) -> f64 {
    let callback = validated_callback(args, 1);
    write_escape(arg(args, 0), b"\x1b[0J", callback)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_cursor_to_args(args: *const crate::array::ArrayHeader) -> f64 {
    let (stream, x) = (arg(args, 0), arg(args, 1));
    let (mut y, mut callback) = (arg(args, 2), validated_callback(args, 3));
    if is_callable(y) {
        (y, callback) = (undefined(), y);
    }
    let number = |value: f64| {
        let js = JSValue::from_bits(value.to_bits());
        js.is_number().then_some(value)
    };
    for (name, value) in [("x", x), ("y", y)] {
        if number(value).is_some_and(f64::is_nan) {
            crate::validators::throw_invalid_arg_value_inspected(name, "is invalid", value);
        }
    }
    let seq = match (number(x), number(y)) {
        _ if is_nullish(stream) => return nothing_to_write(callback),
        (None, None) => return nothing_to_write(callback),
        (None, Some(_)) => crate::fs::validate::throw_type_error_with_code(
            "Cannot set cursor row without setting its column",
            "ERR_INVALID_CURSOR_POS",
        ),
        (Some(x), None) => format!("\x1b[{}G", x + 1.0),
        (Some(x), Some(y)) => format!("\x1b[{};{}H", y + 1.0, x + 1.0),
    };
    write_escape(stream, seq.as_bytes(), callback)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_move_cursor_args(args: *const crate::array::ArrayHeader) -> f64 {
    let callback = validated_callback(args, 3);
    let dx = number_arg(arg(args, 1), 0.0) as i32;
    let dy = number_arg(arg(args, 2), 0.0) as i32;
    let mut seq = String::new();
    if dx < 0 {
        seq.push_str(&format!("\x1b[{}D", -dx));
    } else if dx > 0 {
        seq.push_str(&format!("\x1b[{dx}C"));
    }
    if dy < 0 {
        seq.push_str(&format!("\x1b[{}A", -dy));
    } else if dy > 0 {
        seq.push_str(&format!("\x1b[{dy}B"));
    }
    if seq.is_empty() {
        return nothing_to_write(callback);
    }
    write_escape(arg(args, 0), seq.as_bytes(), callback)
}

fn string_bytes(value: f64) -> Vec<u8> {
    let ptr = js_jsvalue_to_string(value) as *const StringHeader;
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return Vec::new();
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        std::slice::from_raw_parts(data, len).to_vec()
    }
}

fn build_keypress_object(name: &str, ctrl: bool, shift: bool, meta: bool, seq: &str) -> f64 {
    crate::object::runtime_layouts::runtime_record!(obj, RECORD_F483_0);
    obj.set(
        0,
        JSValue::string_ptr(js_string_from_bytes(name.as_ptr(), name.len() as u32)),
    );
    obj.set(1, JSValue::bool(ctrl));
    obj.set(2, JSValue::bool(shift));
    obj.set(3, JSValue::bool(meta));
    obj.set(
        4,
        JSValue::string_ptr(js_string_from_bytes(seq.as_ptr(), seq.len() as u32)),
    );
    crate::value::js_nanbox_pointer(obj.finish() as i64)
}

fn parse_keypress(chunk: &[u8]) -> Option<(Option<String>, String, bool, bool, bool, String)> {
    if chunk.is_empty() {
        return None;
    }
    let seq = String::from_utf8_lossy(chunk).into_owned();
    if chunk.len() == 3 && chunk[0] == 0x1b && chunk[1] == b'[' {
        let name = match chunk[2] {
            b'A' => "up",
            b'B' => "down",
            b'C' => "right",
            b'D' => "left",
            b'H' => "home",
            b'F' => "end",
            _ => "undefined",
        };
        return Some((None, name.to_string(), false, false, false, seq));
    }
    if chunk.len() == 1 {
        let b = chunk[0];
        let (name, ctrl) = match b {
            b'\r' | b'\n' => ("return".to_string(), false),
            b'\t' => ("tab".to_string(), false),
            0x7f | 0x08 => ("backspace".to_string(), false),
            0x1b => ("escape".to_string(), false),
            b' ' => ("space".to_string(), false),
            0x01..=0x1a => (((b + b'a' - 1) as char).to_string(), true),
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' => ((b as char).to_string(), false),
            _ => (seq.clone(), false),
        };
        let shift = b.is_ascii_uppercase();
        return Some((Some(seq.clone()), name, ctrl, shift, false, seq));
    }
    Some((Some(seq.clone()), seq.clone(), false, false, false, seq))
}

/// Split a cooked-mode stream chunk into the logical key units that Node's
/// `emitKeypressEvents` parser emits. Raw-mode input already arrives one byte
/// at a time, while a pipe commonly arrives as `"abc\n"` in one read; treating
/// that whole read as one key was the cooked-input half of #9692.
pub fn split_keypress_chunks(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut chunks = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == 0x1b
            && index + 2 < bytes.len()
            && matches!(bytes[index + 1], b'[' | b'O')
        {
            let mut end = index + 2;
            while end < bytes.len() && end - index < 16 {
                if (0x40..=0x7e).contains(&bytes[end]) {
                    end += 1;
                    break;
                }
                end += 1;
            }
            chunks.push(bytes[index..end].to_vec());
            index = end;
            continue;
        }

        let width = match bytes[index] {
            0x00..=0x7f => 1,
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => 1,
        };
        let end = (index + width).min(bytes.len());
        if std::str::from_utf8(&bytes[index..end]).is_ok() {
            chunks.push(bytes[index..end].to_vec());
            index = end;
        } else {
            chunks.push(vec![bytes[index]]);
            index += 1;
        }
    }
    chunks
}

extern "C" fn emit_keypress_data(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
    chunk: f64,
) -> f64 {
    let stream_scope = crate::gc::RuntimeHandleScope::new();
    let stream = stream_scope.root_nanbox_f64(js_closure_get_capture_f64(closure, 0));
    let chunk = stream_scope.root_nanbox_f64(chunk);
    let bytes = string_bytes(chunk.get_nanbox_f64());
    for key_chunk in split_keypress_chunks(&bytes) {
        let Some((str_arg, name, ctrl, shift, meta, seq)) = parse_keypress(&key_chunk) else {
            continue;
        };
        let scope = crate::gc::RuntimeHandleScope::new();
        let event = boxed_str(b"keypress");
        let event = scope.root_nanbox_f64(event);
        let first = str_arg
            .as_ref()
            .map(|s| boxed_str(s.as_bytes()))
            .unwrap_or_else(undefined);
        let first = scope.root_nanbox_f64(first);
        let key = build_keypress_object(&name, ctrl, shift, meta, &seq);
        let key = scope.root_nanbox_f64(key);
        let args = scope.root_raw_mut_ptr(js_array_alloc(0));
        let pushed = args.with_mut_ptr::<crate::array::ArrayHeader, _>(|args| {
            js_array_push_f64(args, first.get_nanbox_f64())
        });
        args.set_raw_mut_ptr(pushed);
        let pushed = args.with_mut_ptr::<crate::array::ArrayHeader, _>(|args| {
            js_array_push_f64(args, key.get_nanbox_f64())
        });
        args.set_raw_mut_ptr(pushed);
        let Some(raw) = raw_ptr_from_value(stream.get_nanbox_f64()) else {
            return undefined();
        };
        args.with_mut_ptr::<crate::array::ArrayHeader, _>(|args| {
            crate::node_stream::js_node_stream_method_emit_args(
                raw,
                event.get_nanbox_f64(),
                args as i64,
            )
        });
    }
    undefined()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_readline_emit_keypress_events_args(
    args: *const crate::array::ArrayHeader,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(arg(args, 0));
    if raw_ptr_from_value(stream.get_nanbox_f64()).is_none() {
        return undefined();
    }
    let listener = js_closure_alloc(crate::fn_info!(emit_keypress_data, 1), 1);
    js_closure_set_capture_f64(listener, 0, stream.get_nanbox_f64());
    let listener = scope.root_raw_const_ptr(listener as *const ClosureHeader);
    let Some(raw) = raw_ptr_from_value(stream.get_nanbox_f64()) else {
        return undefined();
    };
    if crate::os_hook_slots::is_process_stdin_handle(raw) {
        listener.with_const_ptr::<ClosureHeader, _>(|listener| {
            crate::os_hook_slots::enable_process_stdin_keypress_events(listener as i64)
        });
    } else {
        let event = scope.root_nanbox_f64(boxed_str(b"data"));
        listener.with_const_ptr::<ClosureHeader, _>(|listener| {
            let listener_value = f64::from_bits(JSValue::pointer(listener as *const u8).bits());
            crate::node_stream::js_node_stream_method_on(
                raw,
                event.get_nanbox_f64(),
                listener_value,
            )
        });
    }
    undefined()
}
