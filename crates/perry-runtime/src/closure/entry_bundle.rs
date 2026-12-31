//! Argument materialization selected by the callee's static entry. These are
//! GC roots, not an intermediate arguments array or a padded call buffer.

use super::{ClosureHeader, FN_REST_SYNTHETIC_ARGUMENTS, FN_REST_USER_AND_ARGUMENTS};

unsafe fn array_from_cells(values: &[std::cell::UnsafeCell<f64>], arguments: bool) -> f64 {
    let array = crate::array::js_array_alloc_literal(values.len() as u32);
    fill_from_cells(array, values, arguments)
}

/// `array` is a newborn literal of the length of `values`.
#[inline(always)]
unsafe fn fill_rest(
    array: *mut crate::array::ArrayHeader,
    values: &[std::cell::UnsafeCell<f64>],
) -> f64 {
    let elements = crate::array::array_elements_ptr(array).cast::<f64>();
    for (i, value) in values.iter().enumerate() {
        let value = *value.get();
        if !crate::array::is_ordinary_number(value.to_bits()) {
            return fill_from_cells(array, values, false);
        }
        // GC_STORE_AUDIT(POINTER_FREE): a Number, as the birth layout says.
        elements.add(i).write(value);
    }
    crate::array::ek_birth_prefix(array, values.len() as u32);
    crate::value::js_nanbox_pointer(array as i64)
}

/// [`fill_rest`] of any values.
#[inline(never)]
unsafe fn fill_from_cells(
    array: *mut crate::array::ArrayHeader,
    values: &[std::cell::UnsafeCell<f64>],
    arguments: bool,
) -> f64 {
    let elements = crate::array::array_elements_ptr(array).cast::<f64>();
    // The birth row of EK §3.1 (as `js_array_from_values`): P = the leading
    // run of non-hole values, so the bundle is admitted wherever an ordinary
    // dense Array is (the spread stack form reads a forwarded `arguments`
    // bundle in place, G8).
    let mut run = values.len() as u32;
    for (i, value) in values.iter().enumerate() {
        let value = *value.get();
        if run == values.len() as u32 && value.to_bits() == crate::value::TAG_HOLE {
            run = i as u32;
        }
        let slot = elements.add(i);
        // GC_STORE_AUDIT(BARRIERED): final array storage, published below as
        // js_array_from_values publishes its newborn; no per-element push.
        slot.write(value);
    }
    crate::array::publish_newborn_elements(array, values.len());
    crate::array::ek_birth_prefix(array, run);
    if arguments {
        crate::array::mark_array_as_arguments_object(array);
    }
    crate::value::js_nanbox_pointer(array as i64)
}

/// Called only by the compiler-emitted entry, before it enters the body. The
/// caller buffer is borrowed for this call and never retained.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_closure_entry_bundle(
    callee: *const ClosureHeader,
    arguments: *const std::cell::UnsafeCell<f64>,
    count: usize,
    fixed: u32,
    flags: u32,
    rest_out: *mut f64,
    arguments_out: *mut f64,
) {
    let values = if count == 0 {
        &[]
    } else {
        std::slice::from_raw_parts(arguments, count)
    };
    if flags
        & (crate::codegen_abi::FN_ARGUMENTS_OBJECT
            | FN_REST_SYNTHETIC_ARGUMENTS
            | FN_REST_USER_AND_ARGUMENTS)
        == 0
    {
        // A rest array in the open block: nothing collects, so nothing needs a root.
        let rest = &values[(fixed as usize).min(count)..];
        let array = crate::array::array_alloc_literal_no_collect(rest.len() as u32);
        if !array.is_null() {
            // GC_STORE_AUDIT(STACK): the same two cells of the emitted entry as below.
            rest_out.write(fill_rest(array, rest));
            // GC_STORE_AUDIT(STACK): as above.
            arguments_out.write(f64::from_bits(crate::value::TAG_UNDEFINED));
            return;
        }
    }
    bundle_rooted(callee, values, fixed, flags, rest_out, arguments_out);
}

/// Root values before the first allocation; construct directly into final
/// array storage. Both output values are published together after the last
/// allocation, so a rest-and-arguments body never receives a stale first array.
#[inline(never)]
unsafe fn bundle_rooted(
    callee: *const ClosureHeader,
    values: &[std::cell::UnsafeCell<f64>],
    fixed: u32,
    flags: u32,
    rest_out: *mut f64,
    arguments_out: *mut f64,
) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let callee = scope.root_raw_const_ptr(callee);
    // The scope owns the root descriptors. Array construction reads the
    // collector-rewritten caller cells directly and needs no handle vector.
    // The existing arguments-object builder consumes explicit handles.
    let handles = if flags & crate::codegen_abi::FN_ARGUMENTS_OBJECT != 0 {
        values
            .iter()
            .map(|cell| scope.root_nanbox_cell(cell))
            .collect()
    } else {
        for cell in values {
            scope.root_nanbox_cell(cell);
        }
        Vec::new()
    };
    let rest = if flags & crate::codegen_abi::FN_ARGUMENTS_OBJECT != 0 {
        crate::value::js_nanbox_pointer(crate::object::arguments_object_alloc_rooted(
            &handles,
            callee.with_const_ptr::<ClosureHeader, _>(|callee_ptr| {
                crate::value::js_nanbox_pointer(callee_ptr as i64)
            }),
            flags & crate::codegen_abi::FN_ARGUMENTS_RESTRICTED != 0,
            if flags & crate::codegen_abi::FN_ARGUMENTS_MAPPED != 0 {
                fixed
            } else {
                0
            },
        ) as i64)
    } else {
        let start = if flags & FN_REST_SYNTHETIC_ARGUMENTS != 0 {
            0
        } else {
            (fixed as usize).min(values.len())
        };
        array_from_cells(&values[start..], flags & FN_REST_SYNTHETIC_ARGUMENTS != 0)
    };
    let rest = scope.root_nanbox_f64(rest);
    let all = if flags & FN_REST_USER_AND_ARGUMENTS != 0 {
        array_from_cells(values, true)
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    // GC_STORE_AUDIT(STACK): Only emitted call_entry supplies rest_out as function.alloca_entry(DOUBLE), then loads and binds it as a shadow root before entering body (call_entry.rs120-147). Published after final allocation; rest array held in RuntimeHandleScope across arguments allocation.
    rest_out.write(rest.get_nanbox_f64());
    // GC_STORE_AUDIT(STACK): Only emitted call_entry supplies arguments_out as second function.alloca_entry(DOUBLE), loads and binds shadow root before entering body. No allocation between final array birth and both output writes.
    arguments_out.write(all);
}

#[cfg(test)]
mod tests {
    use std::cell::UnsafeCell;

    /// The rest array of `values` after one fixed argument, and whether its
    /// birth layout says that it holds no pointer.
    unsafe fn rest_of(values: &[f64]) -> (*const crate::array::ArrayHeader, bool) {
        let cells: Vec<_> = values.iter().map(|&value| UnsafeCell::new(value)).collect();
        let (mut rest, mut arguments) = (0.0, 0.0);
        super::js_closure_entry_bundle(
            std::ptr::null(),
            cells.as_ptr(),
            cells.len(),
            1,
            0,
            &mut rest,
            &mut arguments,
        );
        assert_eq!(arguments.to_bits(), crate::value::TAG_UNDEFINED);
        let array = crate::value::js_nanbox_get_pointer(rest) as *const crate::array::ArrayHeader;
        let header = crate::gc::header_from_trusted_user_ptr(array.cast());
        let layout = (*header)._reserved & crate::gc::GC_LAYOUT_STATE_MASK;
        (array, layout == crate::gc::GC_LAYOUT_POINTER_FREE)
    }

    #[test]
    fn a_rest_array_knows_which_of_its_values_are_pointers() {
        let _suppress = crate::gc::GcSuppressScope::new();
        let text = crate::string::js_string_from_bytes(b"a long enough string".as_ptr(), 20);
        let text = crate::value::js_nanbox_string(text as i64);
        let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
        for (values, pointer_free) in [
            (vec![], true),
            (vec![9.0], true),
            (vec![9.0, 1.0, 2.5], true),
            (vec![9.0, 1.0, 0.0, -3.0, f64::NAN, undefined], true),
            (vec![9.0, 1.0, text, 2.0], false),
        ] {
            unsafe {
                let (array, free) = rest_of(&values);
                let expected = values.get(1..).unwrap_or(&[]);
                assert_eq!(free, pointer_free, "{expected:?}");
                assert_eq!((*array).length as usize, expected.len());
                assert_eq!((*array).ek_prefix as usize, expected.len());
                for (at, value) in expected.iter().enumerate() {
                    let read = crate::array::js_array_get_f64(array, at as u32);
                    assert_eq!(read.to_bits(), value.to_bits());
                }
            }
        }
    }
}
