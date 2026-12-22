//! `new TypedArray(array)` takes the Array arm of
//! `typed_array_new_from_heap_source` before the Map / Set / iterator /
//! generator probes. The result is the element copy it always was
//! (`js_typed_array_new_from_array`): values converted per kind, a hole read
//! as `undefined`.
use super::*;
use crate::value::{JSValue, TAG_HOLE, TAG_UNDEFINED};

fn array_of(values: &[f64]) -> f64 {
    let mut arr = crate::array::js_array_alloc(values.len() as u32);
    for &v in values {
        arr = crate::array::js_array_push_f64(arr, v);
    }
    f64::from_bits(JSValue::pointer(arr as *mut u8).bits())
}

fn elements(ta: *mut TypedArrayHeader) -> Vec<f64> {
    (0..js_typed_array_length(ta))
        .map(|i| js_typed_array_get(ta, i))
        .collect()
}

#[test]
fn an_array_source_is_copied_per_kind() {
    let src = array_of(&[1.0, 2.5, -3.0, 300.0]);
    let f32 = js_typed_array_new(KIND_FLOAT32 as i32, src);
    assert_eq!(elements(f32), vec![1.0, 2.5, -3.0, 300.0]);
    let u8c = js_typed_array_new(KIND_UINT8_CLAMPED as i32, src);
    assert_eq!(elements(u8c), vec![1.0, 2.0, 0.0, 255.0]);
    let i8 = js_typed_array_new(KIND_INT8 as i32, src);
    assert_eq!(elements(i8), vec![1.0, 2.0, -3.0, 44.0]);
}

#[test]
fn a_hole_or_undefined_element_reads_as_nan() {
    let src = array_of(&[
        1.0,
        f64::from_bits(TAG_HOLE),
        f64::from_bits(TAG_UNDEFINED),
        4.0,
    ]);
    let got = elements(js_typed_array_new(KIND_FLOAT64 as i32, src));
    assert_eq!(got.len(), 4);
    assert_eq!((got[0], got[3]), (1.0, 4.0));
    assert!(got[1].is_nan() && got[2].is_nan(), "{got:?}");
}

#[test]
fn an_empty_array_source_gives_length_zero() {
    let ta = js_typed_array_new(KIND_INT32 as i32, array_of(&[]));
    assert_eq!(js_typed_array_length(ta), 0);
}
