//! CloseEvent: the Event a WebSocket fires when its connection closes.
use super::*;
use crate::closure::{ClosureHeader, JsThis};
use crate::collection_iter::{is_entry_object, throw_type_error};

fn receiver(this: JsThis) -> *mut ObjectHeader {
    let value = this.as_f64();
    if is_entry_object(value) {
        let obj = crate::value::js_nanbox_get_pointer(value) as *mut ObjectHeader;
        if state::has(obj, state::CLOSE_CODE) {
            return obj;
        }
    }
    crate::fs::validate::throw_type_error_with_code("Illegal invocation", "ERR_INVALID_THIS")
}

/// `CloseEventInit.code`: Node's unsigned-short conversion keeps the sign of
/// the truncated number (`-1` stays `-1`, `70000` becomes `4464`).
fn close_code(value: f64) -> f64 {
    if is_undefined(value) {
        return 0.0;
    }
    let number = crate::builtins::js_number_from_value(value);
    if !number.is_finite() {
        return 0.0;
    }
    number.trunc() % 65536.0 + 0.0
}

fn allocate(event_type: f64) -> *mut ObjectHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event_type = scope.root_nanbox_f64(event_type);
    let _ = crate::object::js_get_global_this();
    let event = scope.root_raw_mut_ptr(js_object_alloc(0, 0));
    event.with_mut_ptr(|ptr| state::link(ptr, "CloseEvent"));
    event.with_mut_ptr(|ptr| {
        init_event_fields(
            ptr,
            event_type.get_nanbox_f64(),
            undefined_value(),
            b"CloseEvent",
            None,
        )
    });
    event.with_mut_ptr(|event| event)
}

fn store(event: *mut ObjectHeader, was_clean: bool, code: f64, reason: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_raw_mut_ptr(event);
    let reason = scope.root_nanbox_f64(reason);
    event.with_mut_ptr(|ptr| state::set(ptr, state::CLOSE_WAS_CLEAN, bool_value(was_clean)));
    event.with_mut_ptr(|ptr| state::set(ptr, state::CLOSE_CODE, number_value(code)));
    event.with_mut_ptr(|ptr| state::set(ptr, state::CLOSE_REASON, reason.get_nanbox_f64()));
    event.with_mut_ptr::<ObjectHeader, _>(boxed_ptr)
}

pub(crate) fn construct(args: &[f64]) -> f64 {
    if args.is_empty() {
        throw_type_error("CloseEvent constructor: 1 argument required, but 0 found.");
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let event_type = scope.root_nanbox_f64(args[0]);
    let options = scope.root_nanbox_f64(args.get(1).copied().unwrap_or(undefined_value()));
    let event_type = scope.root_string_ptr(super::message_event::dom_string(
        event_type.get_nanbox_f64(),
        "CloseEvent",
        "type",
    ));
    if !crate::collection_iter::is_null_or_undefined(options.get_nanbox_f64())
        && !is_entry_object(options.get_nanbox_f64())
    {
        let shown = crate::builtins::js_template_string_coerce(options.get_nanbox_f64());
        let shown = crate::value::boxed_text::get_string_content(crate::value::js_nanbox_string(
            shown as i64,
        ));
        // Node's own message, missing context prefix included.
        throw_type_error(&format!(
            "undefined: Expected {shown} to be one of: Null, Undefined, Object."
        ));
    }
    // Node converts the dictionary members in lexicographic order, EventInit's
    // included, each once.
    let read = |name: &[u8]| super::message_event::option(options.get_nanbox_f64(), name);
    let truthy = |value: f64| crate::value::js_is_truthy(value) != 0;
    let bubbles = truthy(read(b"bubbles"));
    let cancelable = truthy(read(b"cancelable"));
    let code = close_code(read(b"code"));
    let composed = truthy(read(b"composed"));
    let reason = read(b"reason");
    let reason = scope.root_nanbox_f64(if is_undefined(reason) {
        string_value(b"")
    } else {
        // USVString: a Symbol fails as an ordinary string conversion.
        let text = crate::builtins::js_template_string_coerce(reason);
        crate::value::js_nanbox_string(crate::string::js_string_to_well_formed(text) as i64)
    });
    let was_clean = truthy(read(b"wasClean"));
    let event = scope.root_raw_mut_ptr(allocate(
        event_type.with_const_ptr::<StringHeader, _>(|t| crate::value::js_nanbox_string(t as i64)),
    ));
    event.with_mut_ptr(|ptr| {
        state::set(ptr, state::BUBBLES, bool_value(bubbles));
        state::set(ptr, state::CANCELABLE, bool_value(cancelable));
        state::set(ptr, state::COMPOSED, bool_value(composed));
    });
    event.with_mut_ptr(|ptr| store(ptr, was_clean, code, reason.get_nanbox_f64()))
}

/// The `close` event a WebSocket dispatches.
pub(crate) fn delivery(was_clean: bool, code: u16, reason: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let reason = scope.root_nanbox_f64(reason);
    let event = scope.root_raw_mut_ptr(allocate(string_value(b"close")));
    event.with_mut_ptr(|ptr| store(ptr, was_clean, f64::from(code), reason.get_nanbox_f64()))
}

macro_rules! getter {
    ($name:ident, $slot:expr_2021) => {
        extern "C" fn $name(_: *const ClosureHeader, this: JsThis) -> f64 {
            state::get(receiver(this), $slot)
        }
    };
}
getter!(was_clean, state::CLOSE_WAS_CLEAN);
getter!(code, state::CLOSE_CODE);
getter!(reason, state::CLOSE_REASON);

pub(super) fn install(proto: *mut ObjectHeader) {
    for (name, info) in [
        ("wasClean", crate::fn_info!(#[realm("CloseEvent.prototype.wasClean.<get>", effects = { returns(prim(bool)) })] export crate::event_target::close_event::was_clean, 0; with_name("get wasClean"), with_flags(crate::closure::FN_BUILTIN))),
        ("code", crate::fn_info!(#[realm("CloseEvent.prototype.code.<get>", effects = { returns(prim(num)) })] export crate::event_target::close_event::code, 0; with_name("get code"), with_flags(crate::closure::FN_BUILTIN))),
        ("reason", crate::fn_info!(#[realm("CloseEvent.prototype.reason.<get>", effects = { returns(prim(str)) })] export crate::event_target::close_event::reason, 0; with_name("get reason"), with_flags(crate::closure::FN_BUILTIN))),
    ] {
        prototype::accessor(proto, name, info, None, true);
    }
}
