use super::{
    process_stdin_on, process_stdin_prepend_listener, process_stdin_prepend_once_listener,
    register_on_runtime_lists, STDIN_END_LISTENERS, STDIN_LISTENER_ONCE, STDIN_LISTENER_PREPEND,
    STDIN_OFF_FN, STDIN_ON_FN, STDIN_REMOVE_ALL_FN,
};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

static REGISTERED: Mutex<Vec<(String, i64, i32)>> = Mutex::new(Vec::new());

extern "C" fn record_on(name: *const u8, len: usize, cb: i64, flags: i32) {
    let name = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, len)) };
    REGISTERED
        .lock()
        .unwrap()
        .push((name.to_owned(), cb, flags));
}
extern "C" fn ignore_off(_: *const u8, _: usize, _: i64) {}
extern "C" fn ignore_remove_all(_: *const u8, _: usize, _: i32) {}

type Method =
    extern "C" fn(*const crate::closure::ClosureHeader, crate::closure::JsThis, f64, f64) -> f64;

fn end_event() -> f64 {
    let event = crate::string::js_string_from_bytes(b"end".as_ptr(), 3);
    f64::from_bits(crate::value::JSValue::string_ptr(event).bits())
}

fn callback(addr: usize) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(addr as *const u8).bits())
}

/// Call each method with readline's registry installed and return what it
/// received.
fn registered_with_provider(methods: &[Method]) -> Vec<(String, i64, i32)> {
    REGISTERED.lock().unwrap().clear();
    super::js_register_stdin_listener_ops(record_on, ignore_off, ignore_remove_all);
    for method in methods {
        method(
            std::ptr::null(),
            crate::closure::JsThis::UNDEFINED,
            end_event(),
            callback(0x1000),
        );
    }
    for slot in [&STDIN_ON_FN, &STDIN_OFF_FN, &STDIN_REMOVE_ALL_FN] {
        slot.store(std::ptr::null_mut(), Ordering::Release);
    }
    std::mem::take(&mut *REGISTERED.lock().unwrap())
}

/// #15621: once readline owns the listener registry, `stdin.on` registers
/// there as a persistent listener, not on the runtime lists nobody drains.
#[test]
fn on_registers_with_the_installed_provider() {
    assert_eq!(
        registered_with_provider(&[process_stdin_on]),
        [("end".to_owned(), 0x1000, 0)]
    );
}

#[test]
fn prepend_methods_pass_their_flags_to_the_provider() {
    assert_eq!(
        registered_with_provider(&[
            process_stdin_prepend_listener,
            process_stdin_prepend_once_listener
        ]),
        [
            ("end".to_owned(), 0x1000, STDIN_LISTENER_PREPEND),
            (
                "end".to_owned(),
                0x1000,
                STDIN_LISTENER_PREPEND | STDIN_LISTENER_ONCE
            ),
        ]
    );
}

/// Without readline, a prepended listener goes to the front of the runtime's
/// own list for its event.
#[test]
fn prepend_orders_the_runtime_list() {
    register_on_runtime_lists(end_event(), callback(0x1000), 0);
    register_on_runtime_lists(end_event(), callback(0x2000), STDIN_LISTENER_PREPEND);
    let order = std::mem::take(&mut *STDIN_END_LISTENERS.lock().unwrap());
    let order: Vec<i64> = order.iter().map(|l| l.cb).collect();
    assert_eq!(order, [0x2000, 0x1000]);
}
