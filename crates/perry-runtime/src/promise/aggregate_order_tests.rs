//! #15932: the iterable an `AggregateError` (and every Promise combinator)
//! consumes, and when `AggregateError` consumes it. Expected behaviour is
//! Node 26's.

use std::cell::Cell;

thread_local! {
    // The getter runs on the test's own thread, inside the constructor call.
    static CAUSE_READS: Cell<usize> = const { Cell::new(0) };
}

extern "C" fn recording_cause_getter(
    _closure: *const crate::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    CAUSE_READS.set(CAUSE_READS.get() + 1);
    7.0
}

fn key(name: &[u8]) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        name.as_ptr(),
        name.len() as u32,
    ) as i64)
}

/// `const a = [1]; a[Symbol.iterator] = 1; AggregateError(a)` throws a
/// TypeError in Node: GetIterator calls the array's own `@@iterator`. The
/// array fast path cloned the indexed elements and ignored the override.
#[test]
fn an_array_with_its_own_iterator_is_stepped_through_it() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::gc_init();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let arr = crate::array::js_array_push_f64(crate::array::js_array_alloc(1), 1.0);
    let value = crate::value::js_nanbox_pointer(arr as i64);
    assert!(
        super::combinator_iterable_to_array_caught(value).is_ok(),
        "a plain array is iterable"
    );
    let sym = crate::symbol::well_known_symbol("iterator");
    let sym = f64::from_bits(crate::value::JSValue::pointer(sym as *const u8).bits());
    unsafe { crate::symbol::js_object_set_symbol_property(value, sym, 1.0) };
    assert!(
        super::combinator_iterable_to_array_caught(value).is_err(),
        "a non-callable own @@iterator must reject, not be skipped by the clone"
    );
}

/// `AggregateError(undefined, "m", { get cause() { ... } })` runs the `cause`
/// getter before rejecting the non-iterable `errors` (ECMA-262 20.5.7.1.1:
/// InstallErrorCause precedes IterableToList).
#[test]
fn aggregate_error_reads_its_cause_before_its_errors() {
    let _lock = crate::gc::global_side_table_test_lock();
    crate::gc::gc_init();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let options = crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64);
    let getter = crate::value::js_nanbox_pointer(crate::closure::js_closure_alloc(
        crate::fn_info!(recording_cause_getter, 0),
        0,
    ) as i64);
    crate::object::js_object_define_getter(options, key(b"cause"), getter);
    CAUSE_READS.set(0);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let thrown = crate::exception::catch_thrown(|| {
        crate::error::js_aggregateerror_new_full(undefined, key(b"m"), options)
    });
    assert!(thrown.is_err(), "undefined errors are not iterable");
    assert_eq!(
        CAUSE_READS.get(),
        1,
        "the cause is read once, before the errors are consumed"
    );
}
