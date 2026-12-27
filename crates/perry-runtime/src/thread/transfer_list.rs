//! Message-method transfer admission, before entry validation or detachment.
use crate::builtins::arithmetic::js_value_is_object;
use crate::gc::RuntimeHandleScope;
use crate::validators::received::throw_type_error_with_code;
use crate::value::JSValue;

fn collect(mut step: impl FnMut(i64) -> Option<f64>) -> f64 {
    let scope = RuntimeHandleScope::new();
    let result = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    let mut index = 0;
    while let Some(value) = step(index) {
        let item_scope = RuntimeHandleScope::new();
        let value = item_scope.root_nanbox_f64(value);
        let array =
            result.with_mut_ptr(|p| crate::array::js_array_push_f64(p, value.get_nanbox_f64()));
        result.set_raw_mut_ptr(array);
        index += 1;
    }
    result
        .with_mut_ptr::<crate::array::ArrayHeader, _>(|p| crate::value::js_nanbox_pointer(p as i64))
}

/// Node spreads SafeArrayIterator(transferList) into the constructor's
/// internal list. Each step reads length again, including after a getter.
pub fn worker_data_transfer_sequence(value: f64) -> f64 {
    if crate::value::js_is_truthy(value) == 0 {
        return f64::from_bits(JSValue::undefined().bits());
    }
    let scope = RuntimeHandleScope::new();
    let list = scope.root_nanbox_f64(value);
    collect(|index| {
        (index < crate::array::arraylike_length(list.get_nanbox_f64()))
            .then(|| crate::array::arraylike_get(list.get_nanbox_f64(), index))
    })
}

fn iterator_sequence(value: f64, check: impl Fn(i64, f64)) -> Option<f64> {
    if !js_value_is_object(value) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let symbol = crate::symbol::well_known_symbol("iterator");
    let method = unsafe {
        crate::symbol::js_object_get_symbol_property(
            value.get_nanbox_f64(),
            crate::value::js_nanbox_pointer(symbol as i64),
        )
    };
    if !crate::proxy::is_callable_function(method) {
        return None;
    }
    let method = scope.root_nanbox_f64(method);
    let iterator = unsafe {
        crate::closure::native_call_value_this(
            method.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(value.get_nanbox_f64()),
            std::ptr::null(),
            0,
        )
    };
    if !js_value_is_object(iterator) {
        return None;
    }
    let iterator = scope.root_nanbox_f64(iterator);
    let next = unsafe { crate::array::js_iterator_next_method(iterator.get_nanbox_f64()) };
    if !crate::proxy::is_callable_function(next) {
        return None;
    }
    let next = scope.root_nanbox_f64(next);
    Some(collect(|index| {
        let mut item = f64::from_bits(JSValue::undefined().bits());
        if unsafe {
            crate::array::js_iterator_step(
                iterator.get_nanbox_f64(),
                next.get_nanbox_f64(),
                &mut item,
            )
        } != 0
        {
            return None;
        }
        check(index, item);
        Some(item)
    }))
}

fn optional_sequence(value: f64) -> Option<f64> {
    // MessagePort admission snapshots the length and roots each indexed
    // Get in port_transfer::prepare. Never even read an Array's @@iterator.
    if crate::proxy_hooks::proxy_is_proxy(value) == 0
        && crate::array::js_array_is_array(value).to_bits() == JSValue::bool(true).bits()
    {
        return Some(value);
    }
    iterator_sequence(value, |_, _| {})
}

fn transfer_option(options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let key = crate::string::intern_ascii_literal(b"transfer");

    unsafe { crate::object::native_get::get_by_canonical_key(options.get_nanbox_f64(), key) }
}

/// Web IDL sequence<object> validates each yield before requesting the next.
pub(crate) fn structured_clone_transfer_sequence(options: f64) -> f64 {
    let options_value = JSValue::from_bits(options.to_bits());
    if options_value.is_undefined() || options_value.is_null() {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    if !js_value_is_object(options) {
        throw_type_error_with_code(
            "Failed to execute 'structuredClone': Options cannot be converted to a dictionary",
            "ERR_INVALID_ARG_TYPE",
        );
    }

    let value = transfer_option(options);
    if JSValue::from_bits(value.to_bits()).is_undefined() {
        return value;
    }
    iterator_sequence(value, |index, item| {
        if !js_value_is_object(item) {
            throw_type_error_with_code(
                &format!("Failed to execute 'structuredClone': transfer in Options[{index}] is not an object."),
                "ERR_INVALID_ARG_TYPE",
            );
        }
    })
    .unwrap_or_else(|| {
        throw_type_error_with_code(
            "Failed to execute 'structuredClone': transfer in Options cannot be converted to sequence.",
            "ERR_INVALID_ARG_TYPE",
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_worker_transfer_sequence(value: f64) -> f64 {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let js = JSValue::from_bits(value.get_nanbox_u64());
    if js.is_undefined() || js.is_null() {
        return f64::from_bits(JSValue::undefined().bits());
    }
    if !js_value_is_object(value.get_nanbox_f64()) {
        throw_type_error_with_code(
            "Optional transferList argument must be an iterable",
            "ERR_INVALID_ARG_TYPE",
        );
    }
    if let Some(sequence) = optional_sequence(value.get_nanbox_f64()) {
        return sequence;
    }
    // A malformed direct record falls back only after its factory/next reads.
    let transfer = transfer_option(value.get_nanbox_f64());
    if JSValue::from_bits(transfer.to_bits()).is_undefined() {
        return transfer;
    }
    if let Some(sequence) = optional_sequence(transfer) {
        return sequence;
    }
    throw_type_error_with_code(
        "Optional options.transfer argument must be an iterable",
        "ERR_INVALID_ARG_TYPE",
    )
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_WORKER_TRANSFER_SEQUENCE: extern "C-unwind" fn(f64) -> f64 =
    js_worker_transfer_sequence;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::js_nanbox_get_pointer;

    fn field(object: f64, name: &[u8], value: f64) {
        let scope = RuntimeHandleScope::new();
        let object = scope.root_nanbox_f64(object);
        let value = scope.root_nanbox_f64(value);
        let key = crate::string::intern_ascii_literal(name);
        crate::object::js_object_set_field_by_name(
            js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut crate::object::ObjectHeader,
            key,
            value.get_nanbox_f64(),
        );
    }

    extern "C" fn captured(
        closure: *const crate::closure::ClosureHeader,
        _this: crate::closure::JsThis,
    ) -> f64 {
        crate::closure::js_closure_get_capture_f64(closure, 0)
    }

    #[test]
    fn worker_transfer_sequence_materializes_and_falls_back() {
        let scope = RuntimeHandleScope::new();
        let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(1));
        array.with_mut_ptr(|p| crate::array::js_array_push_f64(p, 7.0));
        let input = crate::value::js_nanbox_pointer(
            array.get_raw_mut_ptr::<crate::array::ArrayHeader>() as i64,
        );
        let result = scope.root_nanbox_f64(js_worker_transfer_sequence(input));
        let output =
            js_nanbox_get_pointer(result.get_nanbox_f64()) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_length(output), 1);
        assert_eq!(crate::array::js_array_get_f64(output, 0), 7.0);
        for primitive in [true, false] {
            let malformed = if primitive {
                42.0
            } else {
                crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64)
            };
            let malformed = scope.root_nanbox_f64(malformed);
            let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
            let object_value = || {
                crate::value::js_nanbox_pointer(
                    object.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64,
                )
            };
            field(
                object_value(),
                b"transfer",
                crate::value::js_nanbox_pointer(
                    array.get_raw_mut_ptr::<crate::array::ArrayHeader>() as i64,
                ),
            );
            let factory = crate::closure::js_closure_alloc(crate::fn_info!(captured, 0), 1);
            crate::closure::js_closure_set_capture_f64(factory, 0, malformed.get_nanbox_f64());
            let factory = scope.root_nanbox_f64(crate::value::js_nanbox_pointer(factory as i64));
            let symbol = crate::symbol::js_symbol_well_known_iterator();
            unsafe {
                crate::symbol::js_object_set_symbol_property(
                    object_value(),
                    symbol,
                    factory.get_nanbox_f64(),
                );
            }
            let result = js_worker_transfer_sequence(object_value());
            assert_eq!(
                crate::array::js_array_length(
                    js_nanbox_get_pointer(result) as *const crate::array::ArrayHeader
                ),
                1
            );
        }
    }

    #[test]
    fn worker_transfer_sequence_rejects_primitives_and_nested_noniterables() {
        assert!(
            JSValue::from_bits(
                js_worker_transfer_sequence(f64::from_bits(JSValue::undefined().bits())).to_bits()
            )
            .is_undefined()
        );
        assert!(crate::exception::catch_js_throw(|| js_worker_transfer_sequence(1.0)).is_err());
        let scope = RuntimeHandleScope::new();
        let object = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
        let value = crate::value::js_nanbox_pointer(
            object.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64,
        );
        field(value, b"transfer", 1.0);
        assert!(
            crate::exception::catch_js_throw(|| js_worker_transfer_sequence(
                crate::value::js_nanbox_pointer(
                    object.get_raw_mut_ptr::<crate::object::ObjectHeader>() as i64
                )
            ))
            .is_err()
        );
    }
}
