use super::{process_stdin_on, STDIN_OFF_FN, STDIN_ON_FN, STDIN_REMOVE_ALL_FN};
use std::sync::atomic::Ordering;
use std::sync::Mutex;

static REGISTERED: Mutex<Vec<(String, i64, i32)>> = Mutex::new(Vec::new());

extern "C" fn record_on(name: *const u8, len: usize, cb: i64, once: i32) {
    let name = unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(name, len)) };
    REGISTERED.lock().unwrap().push((name.to_owned(), cb, once));
}
extern "C" fn ignore_off(_: *const u8, _: usize, _: i64) {}
extern "C" fn ignore_remove_all(_: *const u8, _: usize, _: i32) {}

/// #15621: once readline owns the listener registry, `stdin.on` registers
/// there as a persistent listener, not on the runtime lists nobody drains.
#[test]
fn on_registers_with_the_installed_provider() {
    super::js_register_stdin_listener_ops(record_on, ignore_off, ignore_remove_all);
    let event = crate::string::js_string_from_bytes(b"end".as_ptr(), 3);
    let event = f64::from_bits(crate::value::JSValue::string_ptr(event).bits());
    let cb = f64::from_bits(crate::value::JSValue::pointer(0x1000 as *const u8).bits());
    process_stdin_on(
        std::ptr::null(),
        crate::closure::JsThis::UNDEFINED,
        event,
        cb,
    );
    for slot in [&STDIN_ON_FN, &STDIN_OFF_FN, &STDIN_REMOVE_ALL_FN] {
        slot.store(std::ptr::null_mut(), Ordering::Release);
    }
    assert_eq!(*REGISTERED.lock().unwrap(), [("end".to_owned(), 0x1000, 0)]);
}
