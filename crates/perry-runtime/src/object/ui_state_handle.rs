//! The members of a `perry/ui` `State` whose receiver is not bound at compile time.
//!
//! `const s = State(0); s.value` compiles to the backend's function. A state read from a
//! field, an array, a `Map` or an outer `let` is an opaque handle, and its members resolve
//! here, through the handle dispatch. The id band tells a state from other handles.

use std::sync::OnceLock;

use crate::value::addr_class::{UI_STATE_ID_BAND_END, UI_STATE_ID_BAND_START};
use crate::value::{JSValue, TAG_UNDEFINED};

type Get = extern "C" fn(i64) -> f64;
type Set = extern "C" fn(i64, f64);

static OPS: OnceLock<(Get, Set)> = OnceLock::new();

/// Called by the state owner (`perry_ui::reactive`, `web_state`) before its first state.
#[unsafe(no_mangle)]
pub extern "C" fn js_ui_state_handles_install(get: Get, set: Set) {
    OPS.get_or_init(|| {
        // SAFETY: plain registrations of `'static` functions.
        unsafe {
            super::class_handles::js_register_handle_method_dispatch_extension(method);
            super::class_handles::js_register_handle_property_dispatch_extension(property);
        }
        (get, set)
    });
}

fn ops(id: i64) -> Option<&'static (Get, Set)> {
    (UI_STATE_ID_BAND_START as i64..UI_STATE_ID_BAND_END as i64)
        .contains(&id)
        .then(|| OPS.get())?
}

/// # Safety
/// The dispatch passes a live name and argument slice, and an `out` slot.
unsafe extern "C" fn method(
    id: i64,
    name: *const u8,
    name_len: usize,
    args: *const f64,
    args_len: usize,
    out: *mut f64,
) -> i32 {
    let Some((get, set)) = ops(id) else { return 0 };
    let undefined = f64::from_bits(TAG_UNDEFINED);
    *out = match std::slice::from_raw_parts(name, name_len) {
        b"get" => get(id),
        b"set" => {
            set(id, if args_len == 0 { undefined } else { *args });
            undefined
        }
        // The value itself is called; one that is no function throws.
        b"value" => {
            let this = f64::from_bits(JSValue::handle(id as usize).bits());
            let this = crate::closure::JsThis::from_f64(this);
            crate::closure::native_call_value_this(get(id), this, args, args_len)
        }
        _ => return 0,
    };
    1
}

/// # Safety
/// The dispatch passes a live name and an `out` slot.
unsafe extern "C" fn property(id: i64, name: *const u8, name_len: usize, out: *mut f64) -> i32 {
    let Some((get, _)) = ops(id) else { return 0 };
    *out = match std::slice::from_raw_parts(name, name_len) {
        b"value" => get(id),
        b"get" | b"set" => {
            let receiver = f64::from_bits(JSValue::handle(id as usize).bits());
            super::js_class_method_bind(receiver, name, name_len)
        }
        _ => return 0,
    };
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web_state::{perry_ui_state_create, perry_ui_state_get};

    fn call(receiver: f64, name: &str, args: &[f64]) -> f64 {
        unsafe {
            crate::object::js_native_call_method(
                receiver,
                name.as_ptr() as *const i8,
                name.len(),
                args.as_ptr(),
                args.len(),
            )
        }
    }

    #[test]
    fn an_unbound_receiver_reaches_its_own_state_and_a_missing_method_throws() {
        let (first, second) = (perry_ui_state_create(5.0), perry_ui_state_create(6.0));
        let state = f64::from_bits(JSValue::handle(second as usize).bits());

        assert_eq!(call(state, "set", &[7.0]).to_bits(), TAG_UNDEFINED);
        assert_eq!(
            (perry_ui_state_get(first), perry_ui_state_get(second)),
            (5.0, 7.0)
        );
        assert_eq!(call(state, "get", &[]), 7.0);
        let mut out = 0.0;
        unsafe {
            assert_eq!(property(second, b"value".as_ptr(), 5, &mut out), 1);
            assert_eq!(out, 7.0);
            assert_eq!(property(second, b"size".as_ptr(), 4, &mut out), 0);
            // An id of another registry keeps its own members.
            assert_eq!(property(1, b"value".as_ptr(), 5, &mut out), 0);
        }
        assert!(crate::exception::js_call_catching(|| call(state, "fly", &[])).is_err());
    }
}
