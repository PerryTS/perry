//! A callback that detaches the buffer of the array it is called for: the
//! method still visits every index, and each lost element is `undefined`.
use super::*;
use crate::closure::ClosureHeader;
use std::cell::RefCell;

thread_local! {
    static SEEN: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn record_and_detach(value: f64, receiver: f64) {
    SEEN.with(|seen| seen.borrow_mut().push(value.to_bits()));
    crate::buffer::detach_array_buffer(crate::value::js_nanbox_get_pointer(receiver) as usize);
}

/// Answers its `this`, so that the caller chooses what the method sees.
extern "C" fn detaching_callback(
    _callback: *const ClosureHeader,
    this: crate::closure::JsThis,
    value: f64,
    _index: f64,
    receiver: f64,
) -> f64 {
    record_and_detach(value, receiver);
    f64::from_bits(this.bits())
}

extern "C" fn detaching_reducer(
    _callback: *const ClosureHeader,
    _this: crate::closure::JsThis,
    accumulator: f64,
    value: f64,
    _index: f64,
    receiver: f64,
) -> f64 {
    record_and_detach(value, receiver);
    accumulator
}

fn numbers() -> *mut TypedArrayHeader {
    let source = typed_array_alloc(KIND_FLOAT64, 3);
    for i in 0..3 {
        js_typed_array_set(source, i, 7.0);
    }
    source
}

fn assert_only_the_first_was_there(name: &str) {
    let undefined = crate::value::TAG_UNDEFINED;
    let seen = SEEN.with(|seen| std::mem::take(&mut *seen.borrow_mut()));
    assert_eq!(seen, [7.0_f64.to_bits(), undefined, undefined], "{name}");
}

#[test]
fn elements_lost_to_a_detach_in_the_callback_are_undefined() {
    let yes = f64::from_bits(crate::value::TAG_TRUE);
    let no = f64::from_bits(crate::value::TAG_FALSE);
    let callback = crate::closure::js_closure_alloc(crate::fn_info!(detaching_callback, 3), 0);
    type Run = fn(*const TypedArrayHeader, *const ClosureHeader, f64);
    let runs: [(&str, f64, Run); 7] = [
        ("forEach", no, |t, c, a| {
            typed_array_for_each_this(t, c, a);
        }),
        ("map", no, |t, c, a| {
            typed_array_map_this(t, c, a);
        }),
        ("filter", yes, |t, c, a| {
            typed_array_filter_this(t, c, a);
        }),
        ("every", yes, |t, c, a| {
            typed_array_every_this(t, c, a);
        }),
        ("some", no, |t, c, a| {
            typed_array_some_this(t, c, a);
        }),
        ("find", no, |t, c, a| {
            typed_array_find_this(t, c, a);
        }),
        ("findIndex", no, |t, c, a| {
            typed_array_find_index_this(t, c, a);
        }),
    ];
    for (name, answer, run) in runs {
        run(numbers(), callback, answer);
        assert_only_the_first_was_there(name);
    }

    let reducer = crate::closure::js_closure_alloc(crate::fn_info!(detaching_reducer, 4), 0);
    js_typed_array_reduce(numbers(), reducer, 1, 0.0);
    assert_only_the_first_was_there("reduce");
    js_typed_array_reduce_right(numbers(), reducer, 1, 0.0);
    assert_only_the_first_was_there("reduceRight");
}
