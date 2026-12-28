//! Shared slow constructor for wide synthetic record shapes. Its boxed ABI
//! still implements strict property assignment, including descriptor/prototype
//! changes. Constant literal sites normally bypass it via a descriptor.

crate::cteval!(static);
/// `values` is an immediately consumed compiler stack buffer. Root every
/// operand before the first assignment, since a setter may enter user code
/// and collect. The keys address names an existing registered JSValue module root.
#[unsafe(no_mangle)]
pub extern "C" fn js_literal_shape_initialize(
    receiver: f64,
    keys_slot: *const u64,
    values: *const f64,
    count: u32,
) {
    if keys_slot.is_null() || values.is_null() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let receiver = scope.root_nanbox_f64(receiver);
    let keys = scope.root_raw_const_ptr(
        crate::value::JSValue::from_bits(unsafe { *keys_slot })
            .as_pointer::<crate::array::ArrayHeader>(),
    );
    let values: Vec<_> = unsafe { std::slice::from_raw_parts(values, count as usize) }
        .iter()
        .map(|value| scope.root_nanbox_f64(*value))
        .collect();
    for (i, value) in values.iter().enumerate() {
        // Inspect the rooted key array without letting its raw pointer escape.
        // The returned value stays owned by that array until js_put_value_set
        // roots all three operands at entry; no allocation occurs in between.
        let key = keys.with_const_ptr::<crate::array::ArrayHeader, _>(|keys_array| {
            if keys_array.is_null() || i >= unsafe { (*keys_array).length } as usize {
                None
            } else {
                Some(unsafe { *crate::array::array_elements_ptr(keys_array).add(i) })
            }
        });
        let Some(key) = key else { return };
        let this = receiver.get_nanbox_f64();
        crate::proxy::js_put_value_set(this, f64::from_bits(key), value.get_nanbox_f64(), this, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "C" fn collecting_setter(
        _closure: *const crate::ClosureHeader,
        _this: crate::closure::JsThis,
        _value: f64,
    ) -> f64 {
        crate::gc::gc_collect_minor();
        f64::from_bits(crate::value::TAG_UNDEFINED)
    }

}
