//! Cost and identity of `push_listener_record`.
use super::*;

extern "C" fn noop(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    undefined_value()
}

fn callback() -> i64 {
    let func = crate::fn_info!(noop, 0; with_declared(0));
    crate::closure::js_closure_alloc(func, 0) as i64
}

fn add(target: *mut ObjectHeader, listener: i64, options: f64) {
    unsafe {
        js_event_target_add_event_listener_with_options(target, key(b"abort"), listener, options)
    }
}

fn remove(target: *mut ObjectHeader, listener: i64) {
    unsafe { js_event_target_remove_event_listener(target, key(b"abort"), listener) }
}

fn option(name: &[u8], value: f64) -> f64 {
    let options = js_object_alloc(0, 0);
    js_object_set_field_by_name(options, key(name), value);
    boxed_ptr(options)
}

fn count(target: *mut ObjectHeader) -> usize {
    listener_count(target, string_value(b"abort"))
}

fn signal() -> *mut ObjectHeader {
    let controller = crate::url::js_abort_controller_new();
    crate::url::js_abort_controller_signal(controller)
}

#[test]
fn abort_signal_any_appends_without_examining_records() {
    let _gc = crate::gc::GcSuppressScope::new();
    let shared = signal();
    let before = RECORDS_EXAMINED.load(Relaxed);
    for _ in 0..50 {
        let mut sources = js_array_alloc(2);
        for source in [shared, signal()] {
            sources = js_array_push_f64(sources, boxed_ptr(source));
        }
        crate::url::js_abort_signal_any(boxed_ptr(sources));
    }
    assert_eq!(count(shared), 50);
    assert_eq!(RECORDS_EXAMINED.load(Relaxed) - before, 0);
}

#[test]
fn signal_option_listeners_append_without_examining_records() {
    let _gc = crate::gc::GcSuppressScope::new();
    let shared = signal();
    let options = option(b"signal", boxed_ptr(shared));
    let before = RECORDS_EXAMINED.load(Relaxed);
    for _ in 0..50 {
        add(js_event_target_new(), callback(), options);
    }
    assert_eq!(count(shared), 50);
    assert_eq!(RECORDS_EXAMINED.load(Relaxed) - before, 0);
}

#[test]
fn the_duplicate_check_reads_no_field_by_name() {
    let _gc = crate::gc::GcSuppressScope::new();
    let target = js_event_target_new();
    let before = NAMED_READS.load(Relaxed);
    for _ in 0..50 {
        add(target, callback(), undefined_value());
    }
    assert_eq!(NAMED_READS.load(Relaxed) - before, 0);
}

#[test]
fn a_listener_is_identified_by_callback_and_capture() {
    let _gc = crate::gc::GcSuppressScope::new();
    let target = js_event_target_new();
    let first = callback();
    // Past the inline slots of the record and of a small list.
    for _ in 0..20 {
        add(target, callback(), undefined_value());
    }
    add(target, first, undefined_value());
    add(target, first, undefined_value());
    add(target, first, bool_value(false));
    add(target, first, option(b"once", bool_value(true)));
    assert_eq!(count(target), 21);
    add(target, first, bool_value(true));
    add(target, first, option(b"capture", bool_value(true)));
    assert_eq!(count(target), 22);
    remove(target, first);
    assert_eq!(count(target), 21);
    add(target, first, undefined_value());
    add(target, first, undefined_value());
    assert_eq!(count(target), 22);
}
