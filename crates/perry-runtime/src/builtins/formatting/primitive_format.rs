//! `util.format` over primitives, for a program that holds no object.
//!
//! The scan of the format string is [`super::util_format::scan_format`], the
//! one the object-aware formatter uses; only the text of a value differs.
use super::{format_finite_number_js, format_util_number, jsvalue_string_content};
use crate::value::JSValue;

/// `String(value)`, with `-0` as the console prints it.
fn text(value: f64) -> String {
    let v = JSValue::from_bits(value.to_bits());
    if let Some(number) = as_number(v) {
        format_util_number(number)
    } else if v.is_undefined() {
        "undefined".to_owned()
    } else if v.is_null() {
        "null".to_owned()
    } else if v.is_bool() {
        v.as_bool().to_string()
    } else {
        jsvalue_string_content(value).unwrap_or_default()
    }
}

/// `String(value)`: `-0` is `0`.
fn string_of(value: f64) -> String {
    if value == 0.0 {
        "0".to_owned()
    } else {
        text(value)
    }
}

fn as_number(v: JSValue) -> Option<f64> {
    v.is_number().then(|| v.as_number())
}

/// `util.inspect(value)`: a string is quoted. `inspect.defaultOptions` and
/// `inspect.styles` are objects: to read them would link the object support.
fn inspected(value: f64) -> String {
    use super::array_layout::{
        BREAK_LENGTH, STRING_PIECE_SEPARATOR, inspect_wtf8_pieces, shown_text,
    };
    let Some(bytes) = super::jsvalue_string_wtf8(value) else {
        return text(value);
    };
    let (shown, more) = shown_text(&bytes);
    inspect_wtf8_pieces(&shown, 0, BREAK_LENGTH).join(STRING_PIECE_SEPARATOR) + &more
}

/// `util.format(...args)`.
pub(crate) fn format(args: &[f64]) -> String {
    let Some(&first) = args.first() else {
        return String::new();
    };
    let Some(fmt) = jsvalue_string_content(first) else {
        return args.iter().map(|&v| text(v)).collect::<Vec<_>>().join(" ");
    };
    if args.len() == 1 {
        return fmt;
    }
    let (mut out, next) = super::util_format::scan_format(&fmt, args.len(), |spec, i, out| {
        let value = args[i];
        match spec {
            b's' => out.push_str(&text(value)),
            b'd' => out.push_str(&format_util_number(
                crate::builtins::numbers::number_of_primitive(value),
            )),
            b'i' => {
                let n = crate::builtins::numbers::parse_int_of_text(&string_of(value));
                out.push_str(&format_util_number(n));
            }
            b'f' => {
                let n = crate::builtins::numbers::parse_float_bytes(string_of(value).as_bytes());
                out.push_str(&if n.is_nan() {
                    "NaN".to_owned()
                } else {
                    format_finite_number_js(n)
                });
            }
            b'o' | b'O' => out.push_str(&inspected(value)),
            b'j' => out.push_str(&json(value)),
            b'c' => {}
            _ => return false,
        }
        true
    });
    for &value in &args[next..] {
        out.push(' ');
        out.push_str(&text(value));
    }
    out
}

/// `JSON.stringify(value)`.
pub(crate) fn json(value: f64) -> String {
    let v = JSValue::from_bits(value.to_bits());
    if let Some(text) = jsvalue_string_content(value) {
        let mut out = String::new();
        // SAFETY: the escape reads only the bytes of `text`.
        unsafe { crate::string::quote::escaping::write_escaped_string(&mut out, &text) };
        out
    } else {
        match as_number(v) {
            Some(n) if !n.is_finite() => "null".to_owned(),
            Some(n) => format_util_number(n + 0.0),
            None => text(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn string(text: &str) -> f64 {
        let p = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(JSValue::string_value(p).bits())
    }

    /// `util.format(...args)` of the formatter that knows objects.
    fn full(args: &[f64]) -> String {
        let mut array = crate::array::js_array_alloc(args.len() as u32);
        for &value in args {
            array = crate::array::js_array_push_f64(array, value);
        }
        jsvalue_string_content(crate::builtins::js_util_format(array)).unwrap()
    }

    #[test]
    fn primitives_print_as_the_full_formatter_prints_them() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let values = [
            f64::from_bits(crate::value::TAG_UNDEFINED),
            f64::from_bits(crate::value::TAG_NULL),
            f64::from_bits(JSValue::bool(true).bits()),
            0.0,
            -0.0,
            12.75,
            -1e21,
            f64::NAN,
            f64::INFINITY,
            string(""),
            string("12.5px"),
            string("0x1f"),
            string("it's \"é\"\n%s"),
            string("a longer text with 100%"),
            string(&"a line that inspect breaks\n".repeat(12)),
            string(&"é".repeat(10_050)),
        ];
        for first in values {
            assert_eq!(format(&[first]), full(&[first]));
            for second in values {
                let args = [first, second];
                assert_eq!(format(&args), full(&args));
            }
        }
        for spec in [
            "%s", "%d", "%i", "%f", "%o", "%O", "%j", "%c", "%x", "%%", "%", "é%sé%s",
        ] {
            for value in values {
                let args = [string(spec), value, 1.0];
                assert_eq!(format(&args), full(&args), "{spec}");
            }
        }
    }
}
