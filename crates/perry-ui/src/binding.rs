//! How a NaN-boxed state value reads in a widget binding, for every native backend.

use perry_ffi::JsValue;

unsafe extern "C" {
    fn js_is_truthy(value: f64) -> i32;
}

/// Whether a visibility or toggle binding is on: JavaScript truthiness.
pub fn is_truthy(value: f64) -> bool {
    // SAFETY: the runtime predicate accepts any NaN-boxed value.
    unsafe { js_is_truthy(value) != 0 }
}

/// The text a label or text field bound to `value` shows.
pub fn label_text(value: f64) -> String {
    // Covers heap and inline short strings without allocating in the Perry heap.
    if let Some(text) = JsValue::from_bits(value.to_bits()).to_owned_string() {
        text
    } else if value.fract() == 0.0 && value.abs() < 1e15 {
        format!("{}", value as i64)
    } else {
        format!("{value}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_ffi::alloc_string;

    fn heap(text: &str) -> f64 {
        f64::from_bits(JsValue::from_string_ptr(alloc_string(text).as_raw()).bits())
    }

    /// An inline short string: tag 0x7FF9, length in bits 40..48, bytes below.
    fn short(text: &str) -> f64 {
        let mut data = [0u8; 8];
        data[..text.len()].copy_from_slice(text.as_bytes());
        let len = (text.len() as u64) << 40;
        f64::from_bits(0x7FF9_0000_0000_0000 | len | u64::from_le_bytes(data))
    }

    fn boxed(value: JsValue) -> f64 {
        f64::from_bits(value.bits())
    }

    #[test]
    fn truthiness_is_javascripts() {
        let object = boxed(JsValue::from_bits(0x7FFD_0000_0010_0000));
        for (name, value) in [
            ("true", boxed(JsValue::TRUE)),
            ("1", 1.0),
            ("heap \"x\"", heap("x")),
            ("short \"x\"", short("x")),
            ("object", object),
        ] {
            assert!(is_truthy(value), "{name} is truthy");
        }
        for (name, value) in [
            ("false", boxed(JsValue::FALSE)),
            ("0", 0.0),
            ("-0", -0.0),
            ("NaN", f64::NAN),
            ("heap \"\"", heap("")),
            ("short \"\"", short("")),
            ("undefined", boxed(JsValue::UNDEFINED)),
            ("null", boxed(JsValue::NULL)),
        ] {
            assert!(!is_truthy(value), "{name} is falsy");
        }
    }

    #[test]
    fn label_shows_strings_as_is_and_numbers_in_decimal() {
        assert_eq!(label_text(short("cd")), "cd");
        assert_eq!(label_text(short("")), "");
        assert_eq!(label_text(heap("a longer string")), "a longer string");
        assert_eq!(label_text(heap("")), "");
        assert_eq!(label_text(3.0), "3");
        assert_eq!(label_text(-0.0), "0");
        assert_eq!(label_text(2.5), "2.5");
    }
}
