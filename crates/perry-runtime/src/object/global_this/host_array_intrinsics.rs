//! Native Array adapters over main's generic property/species/sort engines.
use super::host_core_intrinsics::{define_data, factory_function};
use crate::array::{
    native_arraylike_get as get, native_arraylike_has as has, native_arraylike_length as length,
    native_arraylike_to_object as to_object, ArrayHeader,
};
use crate::closure::{ClosureHeader, JsFunctionInfo, JsThis, FN_BUILTIN, FN_NON_CONSTRUCTOR};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::value::JSValue;

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
fn boxed<T>(value: *const T) -> f64 {
    crate::value::js_nanbox_pointer(value as i64)
}
fn range_error(message: &[u8]) -> ! {
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_open(boxed(crate::error::js_rangeerror_new(text)))
}
fn integer(value: f64) -> f64 {
    let number = crate::builtins::js_number_coerce(value);
    if number.is_nan() || number == 0.0 {
        0.0
    } else {
        number.trunc()
    }
}
fn receiver<'a>(scope: &'a RuntimeHandleScope, value: f64) -> (RuntimeHandle<'a>, i64) {
    let object = scope.root_nanbox_f64(value);
    object.set_nanbox_f64(to_object(object.get_nanbox_f64()));
    let count = length(object.get_nanbox_f64());
    (object, count)
}
fn new_array(scope: &RuntimeHandleScope, count: i64) -> RuntimeHandle<'_> {
    if count < 0 || count > u32::MAX as i64 {
        range_error(b"Invalid array length");
    }
    scope.root_nanbox_f64(boxed(crate::array::js_array_alloc_with_length(
        count as u32,
    )))
}
fn write(array: &RuntimeHandle<'_>, index: i64, value: f64) {
    // The caller owns a fresh exact-length dense array with no descriptors.
    // Initialize its own slot, never an inherited setter; retain main's
    // string-alias demotion and the INIT store's layout note/write barrier.
    crate::string::js_string_addref_if_heap_string(value);
    crate::array::js_array_set_f64_unchecked(
        crate::value::js_nanbox_get_pointer(array.get_nanbox_f64()) as *mut ArrayHeader,
        index as u32,
        value,
    );
}
fn invoke(target: f64, receiver: f64, args: &[f64]) -> f64 {
    match crate::object::host_global::invoke_function(target, receiver, args) {
        Ok(value) => value,
        Err(reason) => crate::exception::throw_open(reason),
    }
}

extern "C" fn to_reversed(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    let scope = RuntimeHandleScope::new();
    let (object, count) = receiver(&scope, this.as_f64());
    let result = new_array(&scope, count);
    // Read-through-holes, in descending source order. A forward snapshot would
    // change observable getter order and would therefore be an invalid adapter.
    for k in 0..count {
        let value = get(object.get_nanbox_f64(), count - k - 1);
        write(&result, k, value);
    }
    result.get_nanbox_f64()
}

extern "C" fn array_with(
    _closure: *const ClosureHeader,
    this: JsThis,
    index: f64,
    value: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let index = scope.root_nanbox_f64(index);
    let replacement = scope.root_nanbox_f64(value);
    let (object, count) = receiver(&scope, this.as_f64());
    let relative = integer(index.get_nanbox_f64());
    let actual = if relative < 0.0 {
        count as f64 + relative
    } else {
        relative
    };
    if actual < 0.0 || actual >= count as f64 {
        range_error(b"Invalid array index");
    }
    let actual = actual as i64;
    let result = new_array(&scope, count);
    for k in 0..count {
        // The replaced source property is deliberately never read.
        let value = if k == actual {
            replacement.get_nanbox_f64()
        } else {
            get(object.get_nanbox_f64(), k)
        };
        write(&result, k, value);
    }
    result.get_nanbox_f64()
}

// Main spec toSpliced (argument order, length caps, hole reads) is the
// one algorithm; only the function object is realm-owned in a native realm.
extern "C" fn to_spliced(
    closure: *const ClosureHeader,
    this: JsThis,
    args: *const f64,
    argc: usize,
) -> f64 {
    super::array_error::array_prototype_to_spliced_thunk(closure, this, args, argc)
}

extern "C" fn compare_bridge(
    closure: *const ClosureHeader,
    _this: JsThis,
    left: f64,
    right: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let closure = scope.root_raw_const_ptr(closure);
    let left = scope.root_nanbox_f64(left);
    let right = scope.root_nanbox_f64(right);
    let target = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(
        closure.get_raw_const_ptr(),
        0,
    ));
    invoke(
        target.get_nanbox_f64(),
        undefined(),
        &[left.get_nanbox_f64(), right.get_nanbox_f64()],
    )
}

extern "C" fn to_sorted(_closure: *const ClosureHeader, this: JsThis, comparator: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(this.as_f64());
    let comparator = scope.root_nanbox_f64(comparator);
    // This validation precedes ToObject/LengthOfArrayLike, even for length0.
    let comparator_ptr = crate::array::js_validate_array_comparator(comparator.get_nanbox_f64());
    let (object, count) = receiver(&scope, object.get_nanbox_f64());
    let result = new_array(&scope, count);
    for k in 0..count {
        write(&result, k, get(object.get_nanbox_f64(), k));
    }
    let sorted = if comparator_ptr == 0 {
        crate::array::js_array_sort_default(crate::value::js_nanbox_get_pointer(
            result.get_nanbox_f64(),
        ) as *mut ArrayHeader)
    } else {
        // Main's stable sorter retains undefined ordering and ToNumber/NaN
        // comparison semantics. Only its callback entry is adapted to the real
        // native invocation boundary; no sorting algorithm is duplicated.
        let bridge = scope.root_raw_mut_ptr(crate::closure::js_closure_alloc(
            crate::fn_info!(compare_bridge, 2; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)),
            1,
        ));
        crate::closure::js_closure_set_capture_f64(
            bridge.get_raw_mut_ptr(),
            0,
            comparator.get_nanbox_f64(),
        );
        crate::array::js_array_sort_with_comparator(
            crate::value::js_nanbox_get_pointer(result.get_nanbox_f64()) as *mut ArrayHeader,
            bridge.get_raw_mut_ptr(),
        )
    };
    boxed(sorted)
}

extern "C" fn flat_map(
    closure: *const ClosureHeader,
    this: JsThis,
    callback: f64,
    this_arg: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let method_owner = scope.root_nanbox_f64(boxed(closure));
    let callback = scope.root_nanbox_f64(callback);
    let this_arg = scope.root_nanbox_f64(this_arg);
    let (object, count) = receiver(&scope, this.as_f64());
    crate::array::js_validate_array_map_callback(0, callback.get_nanbox_f64());
    let result = scope.root_nanbox_f64(unsafe {
        crate::array::native_array_species_create_in_realm(
            object.get_nanbox_f64(),
            0,
            method_owner.get_nanbox_f64(),
        )
    });
    let mapped = scope.root_nanbox_f64(undefined());
    let mut output = 0usize;
    let append = |output: &mut usize, value: f64| {
        if *output as u64 >= 9_007_199_254_740_991 {
            crate::object::throw_object_type_error(b"Flattened array exceeds maximum safe length");
        }
        let iteration = RuntimeHandleScope::new();
        let value = iteration.root_nanbox_f64(value);
        let name = output.to_string();
        let key = iteration.root_nanbox_u64(
            JSValue::string_ptr(crate::string::js_string_from_bytes(
                name.as_ptr(),
                name.len() as u32,
            ))
            .bits(),
        );
        if !crate::proxy::create_data_property(
            result.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
        ) {
            crate::object::throw_object_type_error(b"Cannot create flatMap result element");
        }
        *output += 1;
    };
    for k in 0..count {
        if !has(object.get_nanbox_f64(), k) {
            continue;
        }
        let value = get(object.get_nanbox_f64(), k);
        mapped.set_nanbox_f64(invoke(
            callback.get_nanbox_f64(),
            this_arg.get_nanbox_f64(),
            &[value, k as f64, object.get_nanbox_f64()],
        ));
        if crate::value::js_is_truthy(crate::array::js_array_is_array(mapped.get_nanbox_f64())) != 0
        {
            let sub_length = length(mapped.get_nanbox_f64());
            for sub in 0..sub_length {
                if has(mapped.get_nanbox_f64(), sub) {
                    append(&mut output, get(mapped.get_nanbox_f64(), sub));
                }
            }
        } else {
            append(&mut output, mapped.get_nanbox_f64());
        }
    }
    result.get_nanbox_f64()
}

extern "C" fn to_locale_string(
    _closure: *const ClosureHeader,
    this: JsThis,
    locales: f64,
    options: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let locales = scope.root_nanbox_f64(locales);
    let options = scope.root_nanbox_f64(options);
    let (object, count) = receiver(&scope, this.as_f64());
    let output = scope.root_raw_mut_ptr(crate::string::js_string_from_bytes(b"".as_ptr(), 0));
    let comma = scope.root_raw_mut_ptr(crate::string::js_string_from_bytes(b",".as_ptr(), 1));
    let key = scope.root_nanbox_u64(
        JSValue::string_ptr(crate::string::js_string_from_bytes(
            b"toLocaleString".as_ptr(),
            14,
        ))
        .bits(),
    );
    for k in 0..count {
        if k != 0 {
            output.set_raw_mut_ptr(crate::string::js_string_concat(
                output.get_raw_mut_ptr(),
                comma.get_raw_mut_ptr(),
            ));
        }
        let value = scope.root_nanbox_f64(get(object.get_nanbox_f64(), k));
        if matches!(
            value.get_nanbox_u64(),
            crate::value::TAG_NULL | crate::value::TAG_UNDEFINED
        ) {
            continue;
        }
        let target_object = scope.root_nanbox_f64(to_object(value.get_nanbox_f64()));
        let method = scope.root_nanbox_f64(crate::proxy::js_reflect_get_with_explicit_receiver(
            target_object.get_nanbox_f64(),
            key.get_nanbox_f64(),
            value.get_nanbox_f64(),
        ));
        let result = scope.root_nanbox_f64(invoke(
            method.get_nanbox_f64(),
            value.get_nanbox_f64(),
            &[locales.get_nanbox_f64(), options.get_nanbox_f64()],
        ));
        let text =
            scope.root_raw_mut_ptr(crate::value::js_jsvalue_to_string(result.get_nanbox_f64()));
        output.set_raw_mut_ptr(crate::string::js_string_concat(
            output.get_raw_mut_ptr(),
            text.get_raw_mut_ptr(),
        ));
    }
    f64::from_bits(JSValue::string_ptr(output.get_raw_mut_ptr()).bits())
}

fn methods() -> [(&'static str, &'static JsFunctionInfo, u32); 6] {
    [
        (
            "flatMap",
            unsafe { &*crate::fn_info!(flat_map, 2; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)) },
            1,
        ),
        (
            "toLocaleString",
            unsafe {
                &*crate::fn_info!(to_locale_string, 2; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            0,
        ),
        (
            "toReversed",
            unsafe {
                &*crate::fn_info!(to_reversed, 0; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            0,
        ),
        (
            "toSorted",
            unsafe { &*crate::fn_info!(to_sorted, 1; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR)) },
            1,
        ),
        (
            "toSpliced",
            unsafe {
                &*crate::fn_info!(native_args to_spliced, 2; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            2,
        ),
        (
            "with",
            unsafe {
                &*crate::fn_info!(array_with, 2; with_flags(FN_BUILTIN | FN_NON_CONSTRUCTOR))
            },
            2,
        ),
    ]
}
pub(crate) fn install(prototype: u64, function_proto: u64) {
    let scope = RuntimeHandleScope::new();
    let prototype = scope.root_nanbox_u64(prototype);
    let function_proto = scope.root_nanbox_u64(function_proto);
    for (name, info, length) in methods() {
        let function = scope.root_nanbox_f64(factory_function(
            name,
            info,
            length,
            false,
            function_proto.get_nanbox_u64(),
        ));
        define_data(
            prototype.get_nanbox_u64(),
            name,
            function.get_nanbox_u64(),
            true,
            false,
            true,
        );
    }
}
pub(crate) fn is_intrinsic_code(code: *const u8) -> bool {
    methods().into_iter().any(|(_, info, _)| info.code == code)
}
