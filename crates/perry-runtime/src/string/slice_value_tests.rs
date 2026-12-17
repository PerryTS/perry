//! The boxed slice entries return the inline value for short ASCII results and
//! the heap string otherwise; both read back the same bytes.

use super::*;
use crate::gc::RuntimeHandleScope;
use crate::value::JSValue;

fn bytes_of(v: f64) -> Vec<u8> {
    let p = crate::value::js_get_string_pointer_unified(v) as *const StringHeader;
    unsafe { slice::from_raw_parts(string_data(p), (*p).byte_len as usize).to_vec() }
}

#[test]
fn short_ascii_results_are_inline_and_longer_or_non_ascii_results_are_heap() {
    let scope = RuntimeHandleScope::new();
    let ascii = scope.root_string_ptr(js_string_from_str("abcdefghij"));
    let wide = scope.root_string_ptr(js_string_from_str("h\u{e9}llo wor"));
    let a = ascii.get_raw_const_ptr::<StringHeader>();
    let w = wide.get_raw_const_ptr::<StringHeader>();
    for n in 1..=7u32 {
        let v = js_string_slice_value(a, 2, 2 + n as i32);
        let want = &b"abcdefghij"[2..2 + n as usize];
        assert_eq!(
            JSValue::from_bits(v.to_bits()).is_short_string(),
            n <= 5,
            "n={n}"
        );
        assert_eq!(bytes_of(v), want);
        let v = js_string_substring_value(a, 2 + n as i32, 2);
        assert_eq!(
            JSValue::from_bits(v.to_bits()).is_short_string(),
            n <= 5,
            "n={n}"
        );
        assert_eq!(bytes_of(v), want);
        let len = f64::from(n);
        let v = js_string_substr_value(a, 2.0, len);
        assert_eq!(
            JSValue::from_bits(v.to_bits()).is_short_string(),
            n <= 5,
            "n={n}"
        );
        assert_eq!(bytes_of(v), want);
    }
    let v = js_string_slice_value(w, 0, 3);
    assert!(!JSValue::from_bits(v.to_bits()).is_short_string());
    assert_eq!(bytes_of(v), "h\u{e9}l".as_bytes());
    let v = js_string_slice_value(a, 4, 4);
    assert!(!JSValue::from_bits(v.to_bits()).is_short_string());
    assert_eq!(bytes_of(v), b"");
}
