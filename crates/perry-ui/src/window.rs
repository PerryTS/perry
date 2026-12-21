//! Window ids, and the methods of a `Window` whose receiver is not bound at compile time.
//!
//! `const w = Window(...); w.show()` compiles to the backend's function. A window read
//! from a field, a `Map` or an outer `let` is an opaque handle, and its method calls reach
//! the runtime's handle dispatch, which asks the functions registered here.

use std::cell::Cell;
use std::ops::Range;
use std::sync::OnceLock;

use perry_ffi::{JsValue, UI_WINDOW_ID_BAND_END, UI_WINDOW_ID_BAND_START};

unsafe extern "C" {
    fn js_register_handle_method_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *const f64, usize, *mut f64) -> i32,
    );
    fn js_register_handle_property_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *mut f64) -> i32,
    );
    fn js_class_method_bind(receiver: f64, name: *const u8, len: usize) -> f64;
    fn js_nanbox_get_pointer(value: f64) -> i64;
    fn js_number_coerce(value: f64) -> f64;
}

const IDS: Range<i64> = UI_WINDOW_ID_BAND_START as i64..UI_WINDOW_ID_BAND_END as i64;

/// The backend's window methods, as the compiler calls them.
pub struct WindowOps {
    pub set_body: extern "C" fn(i64, i64),
    pub show: extern "C" fn(i64),
    pub hide: extern "C" fn(i64),
    pub close: extern "C" fn(i64),
    pub set_size: extern "C" fn(i64, f64, f64),
    pub on_focus_lost: extern "C" fn(i64, f64),
}

static OPS: OnceLock<&'static WindowOps> = OnceLock::new();

thread_local! {
    static NEXT: Cell<i64> = const { Cell::new(IDS.start) };
}

/// The id of a new window. Ids are consecutive from [`index`] 0.
pub fn next_id(ops: &'static WindowOps) -> i64 {
    OPS.get_or_init(|| {
        // SAFETY: plain registrations of `'static` functions.
        unsafe {
            js_register_handle_method_dispatch_extension(dispatch_method);
            js_register_handle_property_dispatch_extension(dispatch_property);
        }
        ops
    });
    let id = NEXT.get();
    assert!(IDS.contains(&id), "too many perry/ui windows");
    NEXT.set(id + 1);
    id
}

/// The position of a window in creation order; `None` when `id` is not a window's.
pub fn index(id: i64) -> Option<usize> {
    IDS.contains(&id).then(|| (id - IDS.start) as usize)
}

fn call(ops: &WindowOps, id: i64, name: &[u8], args: &[f64]) -> bool {
    let arg = |i: usize| {
        args.get(i)
            .copied()
            .unwrap_or(f64::from_bits(JsValue::UNDEFINED.bits()))
    };
    // SAFETY: both helpers accept any value.
    let number = |i| unsafe { js_number_coerce(arg(i)) };
    match name {
        b"setBody" => (ops.set_body)(id, unsafe { js_nanbox_get_pointer(arg(0)) }),
        b"show" => (ops.show)(id),
        b"hide" => (ops.hide)(id),
        b"close" => (ops.close)(id),
        b"setSize" => (ops.set_size)(id, number(0), number(1)),
        b"onFocusLost" => (ops.on_focus_lost)(id, arg(0)),
        _ => return false,
    }
    true
}

/// # Safety
/// The runtime passes a live name and argument slice, and an `out` slot.
unsafe extern "C" fn dispatch_method(
    id: i64,
    name: *const u8,
    name_len: usize,
    args: *const f64,
    args_len: usize,
    out: *mut f64,
) -> i32 {
    let (Some(_), Some(ops)) = (index(id), OPS.get()) else {
        return 0;
    };
    let name = unsafe { std::slice::from_raw_parts(name, name_len) };
    let args = if args_len == 0 || args.is_null() {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(args, args_len) }
    };
    if !call(ops, id, name, args) {
        return 0;
    }
    unsafe { *out = f64::from_bits(JsValue::UNDEFINED.bits()) };
    1
}

/// Reads a method as a value: `typeof w.show`, `w.show?.()`.
///
/// # Safety
/// The runtime passes a live name and an `out` slot.
unsafe extern "C" fn dispatch_property(
    id: i64,
    name: *const u8,
    name_len: usize,
    out: *mut f64,
) -> i32 {
    if index(id).is_none() {
        return 0;
    }
    let known = matches!(
        unsafe { std::slice::from_raw_parts(name, name_len) },
        b"setBody" | b"show" | b"hide" | b"close" | b"setSize" | b"onFocusLost"
    );
    if known {
        let receiver = f64::from_bits(JsValue::from_handle(id as u64).bits());
        unsafe { *out = js_class_method_bind(receiver, name, name_len) };
    }
    i32::from(known)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static CALLS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn log(call: String) {
        CALLS.with_borrow_mut(|calls| calls.push(call));
    }
    extern "C" fn set_body(id: i64, widget: i64) {
        log(format!("setBody {:?} {widget}", index(id)));
    }
    extern "C" fn show(id: i64) {
        log(format!("show {:?}", index(id)));
    }
    extern "C" fn hide(id: i64) {
        log(format!("hide {:?}", index(id)));
    }
    extern "C" fn close(id: i64) {
        log(format!("close {:?}", index(id)));
    }
    extern "C" fn set_size(id: i64, width: f64, height: f64) {
        log(format!("setSize {:?} {width} {height}", index(id)));
    }
    extern "C" fn on_focus_lost(id: i64, callback: f64) {
        log(format!("onFocusLost {:?} {callback}", index(id)));
    }
    static OPS: WindowOps = WindowOps {
        set_body,
        show,
        hide,
        close,
        set_size,
        on_focus_lost,
    };

    fn method(id: i64, name: &str, args: &[f64]) -> Option<u64> {
        let mut out = 0.0;
        let claimed = unsafe {
            dispatch_method(
                id,
                name.as_ptr(),
                name.len(),
                args.as_ptr(),
                args.len(),
                &mut out,
            )
        };
        (claimed != 0).then_some(out.to_bits())
    }

    #[test]
    fn an_unbound_receiver_reaches_every_window_method_and_nothing_else() {
        let (first, second) = (next_id(&OPS), next_id(&OPS));
        assert_eq!((index(first), index(second)), (Some(0), Some(1)));
        let widget = f64::from_bits(JsValue::from_handle(7).bits());
        let calls: [(&str, &[f64]); 6] = [
            ("setBody", &[widget]),
            ("show", &[]),
            ("hide", &[]),
            ("close", &[]),
            ("setSize", &[30.0, 40.0]),
            ("onFocusLost", &[5.0]),
        ];
        for (name, args) in calls {
            assert_eq!(method(second, name, args), Some(JsValue::UNDEFINED.bits()));
            let mut out = 0.0;
            assert_eq!(
                unsafe { dispatch_property(second, name.as_ptr(), name.len(), &mut out) },
                1
            );
        }
        assert_eq!(method(second, "fly", &[]), None);
        // An id of another registry keeps its own `close`.
        assert_eq!(method(1, "close", &[]), None);
        assert_eq!(
            CALLS.take(),
            [
                "setBody Some(1) 7",
                "show Some(1)",
                "hide Some(1)",
                "close Some(1)",
                "setSize Some(1) 30 40",
                "onFocusLost Some(1) 5"
            ]
        );
    }
}
