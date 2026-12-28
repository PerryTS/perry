use super::*;

#[test]
fn an_undefined_array_equals_one_filled_by_ordinary_stores() {
    for len in [0u32, 1, 5, 200] {
        let fast = undefined_array(len);
        unsafe {
            assert_eq!((*fast).length, len);
            for i in 0..len {
                let bits = private_slot(fast, i).to_bits();
                assert_eq!(bits, crate::value::TAG_UNDEFINED);
                assert_eq!(crate::array::js_array_get_f64(fast, i).to_bits(), bits);
            }
            assert_eq!((*fast).ek_prefix, len);
        }
    }
}

#[test]
fn a_collected_value_lands_in_a_grown_array() {
    let arr = undefined_array(1);
    let mut grown = arr;
    for i in 0..100 {
        grown = crate::array::js_array_push_f64(grown, i as f64);
    }
    assert_ne!(grown, arr, "the growth moved the array");
    unsafe {
        set_collected(arr, 0, 5.0);
        assert_eq!(listed_element(arr, 0), 5.0);
        assert_eq!(listed_element(grown, 0), 5.0);
        assert_eq!(listed_element(grown, 100), 99.0);
        let hole = crate::array::js_array_get_f64(grown, 101).to_bits();
        assert_eq!(listed_element(grown, 101).to_bits(), hole);
    }
}

#[test]
fn a_private_number_is_replaced_in_place() {
    let arr = crate::array::js_array_alloc_with_length(1);
    crate::array::js_array_set_f64(arr, 0, 3.0);
    unsafe {
        set_private_number(arr, 0, 2.0);
        assert_eq!(private_slot(arr, 0), 2.0);
    }
}
