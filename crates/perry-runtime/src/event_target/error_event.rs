//! ErrorEvent: the Event a WebSocket fires when its connection fails.
use super::*;
use crate::closure::{ClosureHeader, JsThis};
use crate::collection_iter::{is_entry_object, throw_type_error};

fn receiver(this: JsThis) -> *mut ObjectHeader {
    let value = this.as_f64();
    if is_entry_object(value) {
        let obj = crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader;
        if state::has(obj, state::ERROR_EVENT_LINENO) {
            return obj;
        }
    }
    crate::fs::validate::throw_type_error_with_code("Illegal invocation", "ERR_INVALID_THIS")
}

/// `lineno` / `colno`: Node's unsigned-long conversion keeps the sign of the
/// truncated number (`-1.5` is `-1`) modulo 2^32.
fn unsigned_long(value: f64) -> f64 {
    if is_undefined(value) {
        return 0.0;
    }
    let number = crate::builtins::js_number_from_value(value);
    if !number.is_finite() {
        return 0.0;
    }
    number.trunc() % 4_294_967_296.0 + 0.0
}

fn string_of(value: f64) -> f64 {
    if is_undefined(value) {
        return string_value(b"");
    }
    crate::value::js_nanbox_string(crate::builtins::js_template_string_coerce(value) as i64)
}

fn allocate(event_type: f64) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event_type = scope.root_nanbox_f64(event_type);
    let _ = crate::object::js_get_global_this();
    let event = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    event.with_mut_ptr(|ptr| state::link(ptr, "ErrorEvent"));
    event.with_mut_ptr(|ptr| {
        init_event_fields(
            ptr,
            event_type.get_nanbox_f64(),
            undefined_value(),
            b"ErrorEvent",
            None,
        )
    });
    event.with_mut_ptr(|event| event)
}

struct ErrorFields {
    message: f64,
    filename: f64,
    lineno: f64,
    colno: f64,
    error: f64,
}

fn store(event: *mut ObjectHeader, fields: ErrorFields) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_raw_mut_ptr(event);
    let message = scope.root_nanbox_f64(fields.message);
    let filename = scope.root_nanbox_f64(fields.filename);
    let error = scope.root_nanbox_f64(fields.error);
    event.with_mut_ptr(|ptr| {
        state::set(ptr, state::ERROR_EVENT_MESSAGE, message.get_nanbox_f64());
        state::set(ptr, state::ERROR_EVENT_FILENAME, filename.get_nanbox_f64());
        state::set(ptr, state::ERROR_EVENT_LINENO, number_value(fields.lineno));
        state::set(ptr, state::ERROR_EVENT_COLNO, number_value(fields.colno));
        state::set(ptr, state::ERROR_EVENT_ERROR, error.get_nanbox_f64());
    });
    event.with_mut_ptr::<ObjectHeader, _>(boxed_ptr)
}

pub(crate) fn construct(args: &[f64]) -> f64 {
    if args.is_empty() {
        throw_type_error("ErrorEvent constructor: 1 argument required, but 0 found.");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let event_type = scope.root_nanbox_f64(args[0]);
    let options = scope.root_nanbox_f64(args.get(1).copied().unwrap_or(undefined_value()));
    let event_type = scope.root_nanbox_f64(string_of(event_type.get_nanbox_f64()));
    if !crate::collection_iter::is_null_or_undefined(options.get_nanbox_f64())
        && !is_entry_object(options.get_nanbox_f64())
    {
        let message = format!(
            "The \"options\" argument must be of type object. Received {}",
            crate::fs::validate::describe_received(options.get_nanbox_f64())
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    let read = |name: &[u8]| super::message_event::option(options.get_nanbox_f64(), name);
    let truthy = |value: f64| crate::value::js_is_truthy(value) != 0;
    // Node reads EventInit's members for the Event, then every member of
    // ErrorEventInit in lexicographic order, EventInit's again included.
    for name in [b"bubbles".as_slice(), b"cancelable", b"composed"] {
        read(name);
    }
    let bubbles = truthy(read(b"bubbles"));
    let cancelable = truthy(read(b"cancelable"));
    let colno = unsigned_long(read(b"colno"));
    let composed = truthy(read(b"composed"));
    let error = scope.root_nanbox_f64(read(b"error"));
    let filename = scope.root_nanbox_f64(string_of(read(b"filename")));
    let lineno = unsigned_long(read(b"lineno"));
    let message = read(b"message");
    if JSValue::from_bits(message.to_bits()).is_pointer()
        && crate::symbol::is_registered_symbol(crate::value::js_nanbox_get_pointer(message) as usize)
    {
        // Node's own message, missing context included.
        throw_type_error(
            "undefined: undefined.message is a symbol, which cannot be converted to a DOMString.",
        );
    }
    let message = scope.root_nanbox_f64(string_of(message));
    let event = scope.root_raw_mut_ptr(allocate(event_type.get_nanbox_f64()));
    event.with_mut_ptr(|ptr| {
        state::set(ptr, state::BUBBLES, bool_value(bubbles));
        state::set(ptr, state::CANCELABLE, bool_value(cancelable));
        state::set(ptr, state::COMPOSED, bool_value(composed));
    });
    event.with_mut_ptr(|ptr| {
        store(
            ptr,
            ErrorFields {
                message: message.get_nanbox_f64(),
                filename: filename.get_nanbox_f64(),
                lineno,
                colno,
                error: error.get_nanbox_f64(),
            },
        )
    })
}

/// The `error` event a WebSocket dispatches when its connection fails: an
/// empty message and an empty TypeError, as Node's.
pub(crate) fn delivery() -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(
        crate::error::js_typeerror_new(crate::string::js_string_from_bytes(std::ptr::null(), 0))
            as i64,
    ));
    let event = scope.root_raw_mut_ptr(allocate(string_value(b"error")));
    event.with_mut_ptr(|ptr| {
        store(
            ptr,
            ErrorFields {
                message: string_value(b""),
                filename: string_value(b""),
                lineno: 0.0,
                colno: 0.0,
                error: error.get_nanbox_f64(),
            },
        )
    })
}

macro_rules! getter {
    ($name:ident, $slot:expr_2021) => {
        extern "C" fn $name(_: *const ClosureHeader, this: JsThis) -> f64 {
            state::get(receiver(this), $slot)
        }
    };
}
getter!(message, state::ERROR_EVENT_MESSAGE);
getter!(filename, state::ERROR_EVENT_FILENAME);
getter!(lineno, state::ERROR_EVENT_LINENO);
getter!(colno, state::ERROR_EVENT_COLNO);
getter!(error, state::ERROR_EVENT_ERROR);

pub(super) fn install(proto: *mut ObjectHeader) {
    for (name, info) in [
        ("message", crate::fn_info!(#[realm("ErrorEvent.prototype.message.<get>", effects = { returns(prim(str)) })] export crate::event_target::error_event::message, 0; with_name("get message"), with_flags(crate::closure::FN_BUILTIN))),
        ("filename", crate::fn_info!(#[realm("ErrorEvent.prototype.filename.<get>", effects = { returns(prim(str)) })] export crate::event_target::error_event::filename, 0; with_name("get filename"), with_flags(crate::closure::FN_BUILTIN))),
        ("lineno", crate::fn_info!(#[realm("ErrorEvent.prototype.lineno.<get>", effects = { returns(prim(num)) })] export crate::event_target::error_event::lineno, 0; with_name("get lineno"), with_flags(crate::closure::FN_BUILTIN))),
        ("colno", crate::fn_info!(#[realm("ErrorEvent.prototype.colno.<get>", effects = { returns(prim(num)) })] export crate::event_target::error_event::colno, 0; with_name("get colno"), with_flags(crate::closure::FN_BUILTIN))),
        ("error", crate::fn_info!(#[realm("ErrorEvent.prototype.error.<get>", effects = { returns(islot(this, error)) })] export crate::event_target::error_event::error, 0; with_name("get error"), with_flags(crate::closure::FN_BUILTIN))),
    ] {
        prototype::accessor(proto, name, info, None, true);
    }
}
