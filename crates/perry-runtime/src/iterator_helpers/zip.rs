//! `Iterator.zip` and `Iterator.zipKeyed` (Joint Iteration, IteratorZip).
//!
//! An `OP_ZIP` helper holds the Iterator Records in `F_ITERATED`, the padding
//! list in `F_ARG`, zipKeyed's keys in `F_NEXT` (undefined for zip) and the
//! mode in `F_STATE`. A record is replaced by `null` once it is exhausted or
//! has thrown, so the non-null entries, in order, are the spec's `openIters`.

use super::statics::{get_iterator_method, is_js_object};
use super::{
    alloc_helper, call, field, get, get_iterator_direct, get_iterator_flattenable, helper_step,
    helper_step_done, is_nullish, set_field, type_error, undefined, F_ARG, F_ITERATED, F_NEXT,
    F_STATE, OP_ZIP,
};
use crate::array::ArrayHeader;
use crate::closure::{ClosureHeader, JsThis};
use crate::exception::{catch_thrown, rethrow_caught, Caught};
use crate::gc::RuntimeHandleScope;
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer, TAG_NULL};

const SHORTEST: f64 = 0.0;
const LONGEST: f64 = 1.0;
const STRICT: f64 = 2.0;

fn null() -> f64 {
    f64::from_bits(TAG_NULL)
}

fn array(value: f64) -> *mut ArrayHeader {
    js_nanbox_get_pointer(value) as *mut ArrayHeader
}

fn new_array(capacity: u32) -> f64 {
    js_nanbox_pointer(crate::array::js_array_alloc(capacity) as i64)
}

/// Push onto the array rooted in `list`, which a push may reallocate.
unsafe fn push(list: &crate::gc::RuntimeHandle<'_>, value: f64) {
    let updated = crate::array::js_array_push_f64(array(list.get_nanbox_f64()), value);
    list.set_nanbox_f64(js_nanbox_pointer(updated as i64));
}

/// IteratorCloseAll over the open records of `list` in reverse order, then
/// `last`. A throw completion `thrown` survives every `return`; otherwise the
/// first `return` error does, and the remaining records are still closed.
unsafe fn close_all(list: f64, last: Option<f64>, thrown: Option<Caught>) -> Option<Caught> {
    let scope = RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(list);
    let last = scope.root_nanbox_f64(last.unwrap_or_else(null));
    let mut error = thrown.map(|caught| caught.root(&scope));
    let len = crate::array::js_array_length(array(list.get_nanbox_f64()));
    let records = (0..len).rev().map(Some).chain([None]);
    for index in records {
        let record = match index {
            Some(i) => crate::array::js_array_get_f64(array(list.get_nanbox_f64()), i),
            None => last.get_nanbox_f64(),
        };
        if crate::value::JSValue::from_bits(record.to_bits()).is_null() {
            continue;
        }
        if error.is_some() {
            super::close_quietly(record);
        } else if let Err(caught) = catch_thrown(|| super::close_normal(record)) {
            error = Some(caught.root(&scope));
        }
    }
    error.map(|rooted| rooted.caught())
}

/// `IfAbruptCloseIterators`: close and rethrow `caught`.
unsafe fn close_and_rethrow(list: f64, last: Option<f64>, caught: Caught) -> ! {
    let caught = close_all(list, last, Some(caught)).expect("a throw completion survives");
    rethrow_caught(caught)
}

/// `IteratorCloseAll(openIters, ReturnCompletion(undefined))`.
pub(super) unsafe fn close_open(list: f64) {
    if let Some(caught) = close_all(list, None, None) {
        rethrow_caught(caught);
    }
}

/// GetIterator(value, sync) as a record.
unsafe fn get_iterator(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let method = get_iterator_method(value.get_nanbox_f64());
    if !crate::object::value_is_callable(method) {
        type_error("object is not iterable");
    }
    let iter = call(method, value.get_nanbox_f64(), &[]);
    if !is_js_object(iter) {
        type_error("Iterator is not an object");
    }
    get_iterator_direct(iter)
}

/// GetOptionsObject, then the `mode` and (for "longest") `padding` options.
unsafe fn read_options(options: f64) -> (f64, f64) {
    let v = crate::value::JSValue::from_bits(options.to_bits());
    if v.is_undefined() {
        return (SHORTEST, undefined());
    }
    if !is_js_object(options) {
        type_error("options must be an object");
    }
    let scope = RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let mode_value = get(options.get_nanbox_f64(), b"mode");
    let mode = if crate::value::JSValue::from_bits(mode_value.to_bits()).is_undefined() {
        Some(SHORTEST)
    } else {
        crate::string::with_string_value_bytes(mode_value, |bytes| match bytes {
            b"shortest" => Some(SHORTEST),
            b"longest" => Some(LONGEST),
            b"strict" => Some(STRICT),
            _ => None,
        })
        .flatten()
    };
    let Some(mode) = mode else {
        type_error("mode must be \"shortest\", \"longest\" or \"strict\"");
    };
    if mode != LONGEST {
        return (mode, undefined());
    }
    let padding = get(options.get_nanbox_f64(), b"padding");
    if !crate::value::JSValue::from_bits(padding.to_bits()).is_undefined() && !is_js_object(padding)
    {
        type_error("padding must be an object");
    }
    (mode, padding)
}

unsafe fn new_zip(iters: f64, mode: f64, padding: f64, keys: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let helper = scope.root_nanbox_f64(alloc_helper(OP_ZIP, iters, padding, keys));
    set_field(helper.get_nanbox_f64(), F_STATE, mode);
    helper.get_nanbox_f64()
}

/// `Iterator.zip(iterables, options)`.
pub(super) unsafe extern "C" fn zip_thunk(
    _closure: *const ClosureHeader,
    _this: JsThis,
    iterables: f64,
    options: f64,
) -> f64 {
    if !is_js_object(iterables) {
        type_error("Iterator.zip called on non-object");
    }
    let scope = RuntimeHandleScope::new();
    let iterables = scope.root_nanbox_f64(iterables);
    let (mode, padding_option) = read_options(options);
    let padding_option = scope.root_nanbox_f64(padding_option);
    let iters = scope.root_nanbox_f64(new_array(4));
    let input = scope.root_nanbox_f64(get_iterator(iterables.get_nanbox_f64()));
    loop {
        let next = match catch_thrown(|| helper_step(input.get_nanbox_f64())) {
            Ok(next) => next,
            Err(caught) => close_and_rethrow(iters.get_nanbox_f64(), None, caught),
        };
        let Some(next) = next else { break };
        match catch_thrown(|| get_iterator_flattenable(next)) {
            Ok(iter) => push(&iters, iter),
            Err(caught) => {
                close_and_rethrow(iters.get_nanbox_f64(), Some(input.get_nanbox_f64()), caught)
            }
        }
    }
    let count = crate::array::js_array_length(array(iters.get_nanbox_f64()));
    let padding = scope.root_nanbox_f64(undefined());
    if mode == LONGEST {
        padding.set_nanbox_f64(new_array(count));
        let mut using = !is_nullish(padding_option.get_nanbox_f64());
        let padding_iter = scope.root_nanbox_f64(undefined());
        if using {
            match catch_thrown(|| get_iterator(padding_option.get_nanbox_f64())) {
                Ok(iter) => padding_iter.set_nanbox_f64(iter),
                Err(caught) => close_and_rethrow(iters.get_nanbox_f64(), None, caught),
            }
        }
        for _ in 0..count {
            let mut value = undefined();
            if using {
                match catch_thrown(|| helper_step(padding_iter.get_nanbox_f64())) {
                    Ok(Some(next)) => value = next,
                    Ok(None) => using = false,
                    Err(caught) => close_and_rethrow(iters.get_nanbox_f64(), None, caught),
                }
            }
            push(&padding, value);
        }
        if using {
            if let Err(caught) = catch_thrown(|| super::close_normal(padding_iter.get_nanbox_f64()))
            {
                close_and_rethrow(iters.get_nanbox_f64(), None, caught);
            }
        }
    }
    new_zip(
        iters.get_nanbox_f64(),
        mode,
        padding.get_nanbox_f64(),
        undefined(),
    )
}

/// `Iterator.zipKeyed(iterables, options)`.
pub(super) unsafe extern "C" fn zip_keyed_thunk(
    _closure: *const ClosureHeader,
    _this: JsThis,
    iterables: f64,
    options: f64,
) -> f64 {
    if !is_js_object(iterables) {
        type_error("Iterator.zipKeyed called on non-object");
    }
    let scope = RuntimeHandleScope::new();
    let iterables = scope.root_nanbox_f64(iterables);
    let (mode, padding_option) = read_options(options);
    let padding_option = scope.root_nanbox_f64(padding_option);
    let iters = scope.root_nanbox_f64(new_array(4));
    let keys = scope.root_nanbox_f64(new_array(4));
    let all_keys = scope.root_nanbox_f64(crate::proxy::js_reflect_own_keys(
        iterables.get_nanbox_f64(),
    ));
    let key = scope.root_nanbox_f64(undefined());
    let all_len = crate::array::js_array_length(array(all_keys.get_nanbox_f64()));
    for i in 0..all_len {
        key.set_nanbox_f64(crate::array::js_array_get_f64(
            array(all_keys.get_nanbox_f64()),
            i,
        ));
        let step = catch_thrown(|| {
            let desc = crate::proxy::js_reflect_get_own_property_descriptor(
                iterables.get_nanbox_f64(),
                key.get_nanbox_f64(),
            );
            if !is_js_object(desc) || !super::truthy(get(desc, b"enumerable")) {
                return None;
            }
            let value = crate::proxy::js_reflect_get(
                iterables.get_nanbox_f64(),
                key.get_nanbox_f64(),
                iterables.get_nanbox_f64(),
            );
            if crate::value::JSValue::from_bits(value.to_bits()).is_undefined() {
                return None;
            }
            Some(get_iterator_flattenable(value))
        });
        match step {
            Ok(Some(iter)) => {
                push(&iters, iter);
                push(&keys, key.get_nanbox_f64());
            }
            Ok(None) => {}
            Err(caught) => close_and_rethrow(iters.get_nanbox_f64(), None, caught),
        }
    }
    let count = crate::array::js_array_length(array(iters.get_nanbox_f64()));
    let padding = scope.root_nanbox_f64(undefined());
    if mode == LONGEST {
        padding.set_nanbox_f64(new_array(count));
        for i in 0..count {
            let value = if is_nullish(padding_option.get_nanbox_f64()) {
                undefined()
            } else {
                let key = crate::array::js_array_get_f64(array(keys.get_nanbox_f64()), i);
                match catch_thrown(|| {
                    crate::proxy::js_reflect_get(
                        padding_option.get_nanbox_f64(),
                        key,
                        padding_option.get_nanbox_f64(),
                    )
                }) {
                    Ok(value) => value,
                    Err(caught) => close_and_rethrow(iters.get_nanbox_f64(), None, caught),
                }
            };
            push(&padding, value);
        }
    }
    new_zip(
        iters.get_nanbox_f64(),
        mode,
        padding.get_nanbox_f64(),
        keys.get_nanbox_f64(),
    )
}

/// The results list as zip's array or zipKeyed's null-prototype object.
unsafe fn finish(results: f64, keys: f64) -> f64 {
    if crate::value::JSValue::from_bits(keys.to_bits()).is_undefined() {
        return results;
    }
    let scope = RuntimeHandleScope::new();
    let results = scope.root_nanbox_f64(results);
    let keys = scope.root_nanbox_f64(keys);
    let obj = scope.root_nanbox_f64(crate::object::js_object_create(null()));
    let len = crate::array::js_array_length(array(keys.get_nanbox_f64()));
    for i in 0..len {
        let key = crate::array::js_array_get_f64(array(keys.get_nanbox_f64()), i);
        let value = crate::array::js_array_get_f64(array(results.get_nanbox_f64()), i);
        crate::proxy::create_data_property(obj.get_nanbox_f64(), key, value);
    }
    obj.get_nanbox_f64()
}

/// `IteratorCloseAll(openIters, ThrowCompletion(TypeError))`.
unsafe fn fail_strict(list: f64) -> ! {
    let Err(caught) =
        catch_thrown(|| type_error("Iterator.zip: iterators of unequal length in strict mode"));
    close_and_rethrow(list, None, caught)
}

/// One IteratorZip step: the next results, or `None` once the zip is done.
pub(super) unsafe fn zip_step(helper: f64) -> Option<f64> {
    let scope = RuntimeHandleScope::new();
    let helper = scope.root_nanbox_f64(helper);
    let iters = scope.root_nanbox_f64(field(helper.get_nanbox_f64(), F_ITERATED));
    let list = || array(iters.get_nanbox_f64());
    let count = crate::array::js_array_length(list());
    if count == 0 {
        return None;
    }
    let mode = field(helper.get_nanbox_f64(), F_STATE);
    let padding_at =
        |i: u32| crate::array::js_array_get_f64(array(field(helper.get_nanbox_f64(), F_ARG)), i);
    let results = scope.root_nanbox_f64(new_array(count));
    for i in 0..count {
        let record = crate::array::js_array_get_f64(list(), i);
        let value = if crate::value::JSValue::from_bits(record.to_bits()).is_null() {
            padding_at(i)
        } else {
            match catch_thrown(|| helper_step(record)) {
                Ok(Some(value)) => value,
                Err(caught) => {
                    crate::array::js_array_set_f64(list(), i, null());
                    close_and_rethrow(iters.get_nanbox_f64(), None, caught)
                }
                Ok(None) => {
                    crate::array::js_array_set_f64(list(), i, null());
                    if mode == SHORTEST {
                        close_open(iters.get_nanbox_f64());
                        return None;
                    }
                    if mode == STRICT {
                        if i != 0 {
                            fail_strict(iters.get_nanbox_f64());
                        }
                        for k in 1..count {
                            let other = crate::array::js_array_get_f64(list(), k);
                            match catch_thrown(|| helper_step_done(other)) {
                                Ok(true) => crate::array::js_array_set_f64(list(), k, null()),
                                Ok(false) => fail_strict(iters.get_nanbox_f64()),
                                Err(caught) => {
                                    crate::array::js_array_set_f64(list(), k, null());
                                    close_and_rethrow(iters.get_nanbox_f64(), None, caught)
                                }
                            }
                        }
                        return None;
                    }
                    let open = (0..count).any(|k| {
                        !crate::value::JSValue::from_bits(
                            crate::array::js_array_get_f64(list(), k).to_bits(),
                        )
                        .is_null()
                    });
                    if !open {
                        return None;
                    }
                    padding_at(i)
                }
            }
        };
        push(&results, value);
    }
    Some(finish(
        results.get_nanbox_f64(),
        field(helper.get_nanbox_f64(), F_NEXT),
    ))
}

/// `Iterator.zip` and `Iterator.zipKeyed` on the `Iterator` constructor.
pub(super) fn install_zip_statics(s: &mut crate::object::global_this::ConstructorStatics) {
    s.method(
        "zip",
        crate::fn_info!(#[realm("Iterator.zip")] export crate::iterator_helpers::zip::zip_thunk, 2; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
    s.method(
        "zipKeyed",
        crate::fn_info!(#[realm("Iterator.zipKeyed")] export crate::iterator_helpers::zip::zip_keyed_thunk, 2; with_declared(1), with_flags(crate::closure::FN_BUILTIN)),
        1,
    );
}
