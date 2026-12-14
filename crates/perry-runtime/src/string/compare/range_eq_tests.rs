use super::*;
use crate::string::{js_string_from_bytes, js_string_slice, js_string_substr, js_string_substring};

const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);

fn boxed(p: *mut StringHeader) -> f64 {
    f64::from_bits(JSValue::string_ptr(p).bits())
}

fn heap(text: &str) -> f64 {
    boxed(js_string_from_bytes(text.as_ptr(), text.len() as u32))
}

/// The inline representation of `text`, when it has one.
fn inline(text: &str) -> Option<f64> {
    JSValue::try_short_string(text.as_bytes()).map(|v| f64::from_bits(v.bits()))
}

const NUMBERS: [f64; 17] = [
    0.0,
    -0.0,
    1.0,
    2.0,
    3.0,
    2.9,
    -0.9,
    -1.0,
    -2.0,
    -99.0,
    7.0,
    99.0,
    2147483647.0,
    4294967297.0,
    -4294967297.0,
    f64::INFINITY,
    f64::NEG_INFINITY,
];

#[test]
fn each_range_matches_the_part_its_method_builds() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let numbers = NUMBERS.iter().copied().chain([f64::NAN]);
    for text in [
        "",
        "a",
        "ab",
        "a\0b",
        "source",
        "source.ts.meta.block.definition",
    ] {
        let h = js_string_from_bytes(text.as_ptr(), text.len() as u32);
        for recv in [Some(boxed(h)), inline(text)].into_iter().flatten() {
            for a in numbers.clone() {
                for b in numbers.clone() {
                    let (ia, ib) = (a as i32, b as i32);
                    for (entry, part) in [
                        (
                            js_string_slice_eq as extern "C" fn(f64, f64, f64, f64) -> i32,
                            js_string_slice(h, ia, ib),
                        ),
                        (js_string_substring_eq, js_string_substring(h, ia, ib)),
                        (js_string_substr_eq, js_string_substr(h, a, b)),
                    ] {
                        let built = crate::string::string_as_str(part).to_string();
                        assert_eq!(entry(recv, a, b, heap(&built)), 1, "{text:?} {a} {b}");
                        if let Some(other) = inline(&built) {
                            assert_eq!(entry(recv, a, b, other), 1, "{text:?} {a} {b}");
                        }
                        assert_eq!(entry(recv, a, b, heap(&format!("{built}x"))), 0);
                        if let Some(last) = built.pop_last() {
                            assert_eq!(entry(recv, a, b, heap(&last)), 0);
                        }
                    }
                }
            }
        }
    }
}

trait PopLast {
    /// This text with its last byte changed.
    fn pop_last(&self) -> Option<String>;
}

impl PopLast for String {
    fn pop_last(&self) -> Option<String> {
        let mut bytes = self.clone().into_bytes();
        *bytes.last_mut()? ^= 1;
        String::from_utf8(bytes).ok()
    }
}

#[test]
fn an_absent_bound_is_the_end_and_an_absent_start_is_zero() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let recv = heap("source.ts");
    for entry in [
        js_string_slice_eq,
        js_string_substring_eq,
        js_string_substr_eq,
    ] {
        assert_eq!(entry(recv, 7.0, UNDEFINED, heap("ts")), 1);
        assert_eq!(entry(recv, UNDEFINED, UNDEFINED, recv), 1);
        assert_eq!(entry(recv, UNDEFINED, 6.0, heap("source")), 1);
    }
}

#[test]
fn a_part_equals_no_value_that_is_not_a_string() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let recv = heap("5");
    for other in [
        5.0,
        f64::NAN,
        UNDEFINED,
        f64::from_bits(crate::value::TAG_NULL),
    ] {
        assert_eq!(js_string_slice_eq(recv, 0.0, 1.0, other), 0);
    }
}

#[test]
fn operands_the_builtin_must_evaluate_stay_undecided() {
    let _lock = crate::gc::global_side_table_test_lock();
    let _no_move = crate::gc::GcSuppressScope::new();
    let (ascii, t) = (heap("source"), heap("so"));
    let truth = f64::from_bits(crate::value::TAG_TRUE);
    for entry in [
        js_string_slice_eq,
        js_string_substring_eq,
        js_string_substr_eq,
    ] {
        // Receivers whose bytes are not their units, and non-strings.
        for text in ["é", "source é", "日本語", "\u{1F600}"] {
            for recv in [Some(heap(text)), inline(text)].into_iter().flatten() {
                assert_eq!(entry(recv, 0.0, 1.0, t), UNDECIDED, "{text}");
            }
        }
        for recv in [UNDEFINED, 5.0, truth] {
            assert_eq!(entry(recv, 0.0, 1.0, t), UNDECIDED);
        }
        // Indices whose coercion is the builtin's.
        for index in [truth, t, f64::from_bits(crate::value::TAG_NULL)] {
            assert_eq!(entry(ascii, index, 1.0, t), UNDECIDED);
            assert_eq!(entry(ascii, 0.0, index, t), UNDECIDED);
        }
    }
}
