use super::*;
use crate::value::JSValue;

fn call(receiver: f64, name: &str, args: &[f64]) -> f64 {
    unsafe {
        crate::object::js_native_call_method(
            receiver,
            name.as_ptr().cast(),
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

fn text(value: f64) -> String {
    assert!(JSValue::from_bits(value.to_bits()).is_any_string());
    let header = crate::value::js_get_string_pointer_unified(value) as *const crate::StringHeader;
    unsafe {
        let bytes = std::slice::from_raw_parts(
            crate::string::string_data(header),
            (*header).byte_len as usize,
        );
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[test]
fn only_a_word_with_a_zero_tag_is_a_subnormal_number() {
    for bits in [1u64, 0x1008, 1e-310f64.to_bits(), 0x0000_FFFF_FFFF_FFFF] {
        assert!(is_subnormal_number(f64::from_bits(bits)), "{bits:#x}");
    }
    let object = crate::object::js_object_alloc(0, 4) as u64;
    for bits in [
        0,
        2.2e-308f64.to_bits(),
        f64::MIN_POSITIVE.to_bits(),
        3.5f64.to_bits(),
        (-1e-310f64).to_bits(),
        f64::NAN.to_bits(),
        crate::value::TAG_UNDEFINED,
        crate::value::TAG_NULL,
        crate::value::POINTER_TAG | object,
        crate::value::STRING_TAG | object,
        crate::value::SHORT_STRING_TAG | object,
    ] {
        assert!(!is_subnormal_number(f64::from_bits(bits)), "{bits:#x}");
    }
}

/// A subnormal Number answers as a Number, whatever its bits.
#[test]
fn a_subnormal_number_answers_as_a_number() {
    crate::gc::initialize_runtime_fixture();
    crate::feature_hooks::js_runtime_install_collection_dispatch();
    crate::typedarray_hook_slots::install();
    let _no_move = crate::gc::GcSuppressScope::new();
    let mut limbs = [0u64; crate::bigint::BIGINT_LIMBS];
    limbs[0] = 42;
    let cells = [
        ("object", crate::object::js_object_alloc(0, 4) as usize),
        ("array", crate::array::js_array_alloc(4) as usize),
        (
            "string",
            crate::string::js_string_from_str("abcdef") as usize,
        ),
        (
            "bigint",
            crate::bigint::bigint_alloc_with_limbs(limbs) as usize,
        ),
        ("buffer", crate::buffer::js_buffer_alloc(2, 7) as usize),
        ("map", crate::map::js_map_alloc(0) as usize),
        ("set", crate::set::js_set_alloc(0) as usize),
        (
            "typed array",
            crate::typedarray::js_typed_array_new_empty(crate::typedarray::KIND_FLOAT64 as i32, 3)
                as usize,
        ),
    ];
    for (what, addr) in cells {
        let number = f64::from_bits(addr as u64);
        assert!(number.is_subnormal(), "{what}");
        assert_eq!(
            call(number, "valueOf", &[]).to_bits(),
            addr as u64,
            "{what}"
        );
        assert_eq!(text(call(number, "toFixed", &[2.0])), "0.00", "{what}");
    }
}
