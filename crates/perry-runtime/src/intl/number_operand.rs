//! What a number format writes: a double, or the digits of a BigInt or of a
//! decimal string that a double would round (ECMA-402 ToIntlMathematicalValue).

use crate::value::JSValue;

pub(crate) struct Operand {
    pub(crate) value: f64,
    /// The magnitude in digits, when `value` does not hold it.
    digits: Option<String>,
}

impl From<f64> for Operand {
    fn from(value: f64) -> Self {
        Self {
            value,
            digits: None,
        }
    }
}

impl Operand {
    /// The operand of a JS value; it can run a `valueOf` of the program.
    pub(crate) fn of(value: f64) -> Self {
        if JSValue::from_bits(value.to_bits()).is_number() {
            return value.into();
        }
        let scope = crate::gc::RuntimeHandleScope::new();
        let primitive = scope.root_nanbox_f64(crate::buffer::to_primitive_number(value));
        let value = crate::builtins::js_number_from_value(primitive.get_nanbox_f64());
        let bits = JSValue::from_bits(primitive.get_nanbox_f64().to_bits());
        let digits = if bits.is_bigint() {
            let text = crate::bigint_hooks::js_bigint_to_string(bits.as_bigint_ptr());
            crate::string::with_string_value_bytes(
                crate::value::js_nanbox_string(text as i64),
                |text| {
                    let text = text.strip_prefix(b"-").unwrap_or(text);
                    String::from_utf8_lossy(text).into_owned()
                },
            )
        } else if value.is_finite() {
            crate::string::with_string_value_bytes(primitive.get_nanbox_f64(), |text| {
                decimal_digits(std::str::from_utf8(text).ok()?)
            })
            .flatten()
        } else {
            None
        };
        Self { value, digits }
    }

    pub(crate) fn negative(&self) -> bool {
        self.value < 0.0 || (self.value == 0.0 && self.value.is_sign_negative())
    }

    /// The digits without a sign, times 100 for a percent; `None` for an
    /// infinity. A double gives its shortest digits (`Display` has no exponent).
    pub(crate) fn magnitude(&self, percent: bool) -> Option<String> {
        let digits = match &self.digits {
            Some(digits) => digits.clone(),
            None if self.value.is_infinite() => return None,
            None => self.value.abs().to_string(),
        };
        Some(if percent {
            moved_point(&digits, 2)
        } else {
            digits
        })
    }
}

/// The magnitude of a decimal literal. `None` for another one (`0x1f`).
fn decimal_digits(text: &str) -> Option<String> {
    /// Beyond every finite double.
    const MOST: i32 = 2000;
    let text = text.trim().trim_start_matches(['+', '-']);
    let (digits, exponent) = match text.split_once(['e', 'E']) {
        Some((digits, exponent)) => (digits, exponent.parse().ok()?),
        None => (text, 0),
    };
    let plain = digits.bytes().all(|b| b.is_ascii_digit() || b == b'.');
    (plain && (-MOST..=MOST).contains(&exponent)).then(|| moved_point(digits, exponent))
}

/// The decimal `digits` times a power of ten, without needless zeros.
pub(super) fn moved_point(digits: &str, by: i32) -> String {
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    let places = by.unsigned_abs() as usize;
    let (whole, fraction) = if by >= 0 {
        let moved = format!("{fraction:0<places$}");
        (
            format!("{whole}{}", &moved[..places]),
            moved[places..].to_string(),
        )
    } else {
        let padded = format!("{whole:0>places$}");
        let at = padded.len() - places;
        (
            padded[..at].to_string(),
            format!("{}{fraction}", &padded[at..]),
        )
    };
    let whole = match whole.trim_start_matches('0') {
        "" => "0",
        whole => whole,
    };
    match fraction.trim_end_matches('0') {
        "" => whole.to_string(),
        fraction => format!("{whole}.{fraction}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_string_keeps_all_its_digits() {
        for (text, digits) in [
            (" 12345678901234567890.50 ", "12345678901234567890.5"),
            ("-1e3", "1000"),
            ("+.5", "0.5"),
            ("5.", "5"),
            ("12.34e-3", "0.01234"),
            ("0012", "12"),
            ("", "0"),
        ] {
            assert_eq!(decimal_digits(text).as_deref(), Some(digits), "{text}");
        }
        assert_eq!(decimal_digits("0x1f"), None);
        assert_eq!(decimal_digits("1e99999999999"), None);
    }

    #[test]
    fn a_percent_moves_the_point_and_does_not_multiply() {
        assert_eq!(
            Operand::from(1.005).magnitude(true).as_deref(),
            Some("100.5")
        );
        assert_eq!(moved_point("1234567", -6), "1.234567");
        assert_eq!(moved_point("5", -3), "0.005");
    }
}
