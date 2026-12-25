//! Checked value conversions for the public `perry/native` profile.
//!
//! These helpers intentionally return ordinary JS-compatible values. The
//! compiler may consume them in an exact native lane (for example while
//! initializing a POD field), but a standalone result remains a JavaScript
//! number, and a `bigint` for `u64` and `i64`. `usize` and `isize` are numbers,
//! so they accept only safe integers.

use crate::value::JSValue;

const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

#[derive(Clone, Copy, Debug)]
enum ScalarConversion {
    I8,
    I16,
    U8,
    U16,
    I32,
    U32,
    USize,
    ISize,
    F32,
    F64,
}

impl ScalarConversion {
    fn name(self) -> &'static str {
        match self {
            Self::I8 => "i8",
            Self::I16 => "i16",
            Self::U8 => "u8",
            Self::U16 => "u16",
            Self::I32 => "i32",
            Self::U32 => "u32",
            Self::USize => "usize",
            Self::ISize => "isize",
            Self::F32 => "f32",
            Self::F64 => "f64",
        }
    }
}

fn checked_number(value: f64, conversion: ScalarConversion) -> Result<f64, &'static str> {
    let js_value = JSValue::from_bits(value.to_bits());
    if !js_value.is_number() {
        return Err("type");
    }

    let number = js_value.as_number();
    let valid = match conversion {
        ScalarConversion::I8 => integer_in_range(number, i8::MIN as f64, i8::MAX as f64),
        ScalarConversion::I16 => integer_in_range(number, i16::MIN as f64, i16::MAX as f64),
        ScalarConversion::U8 => integer_in_range(number, 0.0, u8::MAX as f64),
        ScalarConversion::U16 => integer_in_range(number, 0.0, u16::MAX as f64),
        ScalarConversion::I32 => integer_in_range(number, i32::MIN as f64, i32::MAX as f64),
        ScalarConversion::U32 => integer_in_range(number, 0.0, u32::MAX as f64),
        ScalarConversion::USize => integer_in_range(number, 0.0, MAX_SAFE_INTEGER),
        ScalarConversion::ISize => integer_in_range(number, -MAX_SAFE_INTEGER, MAX_SAFE_INTEGER),
        ScalarConversion::F32 => number.is_finite() && (number as f32).is_finite(),
        ScalarConversion::F64 => number.is_finite(),
    };
    if !valid {
        return Err("range");
    }

    Ok(match conversion {
        ScalarConversion::F32 => (number as f32) as f64,
        _ => number,
    })
}

fn integer_in_range(number: f64, min: f64, max: f64) -> bool {
    number.is_finite()
        && number >= min
        && number <= max
        && number.trunc() == number
        && !(number == 0.0 && number.is_sign_negative())
}

fn convert_or_throw(value: f64, conversion: ScalarConversion) -> f64 {
    match checked_number(value, conversion) {
        Ok(number) => number,
        Err("type") => crate::collection_iter::throw_type_error(&format!(
            "perry/native {}() expects a number",
            conversion.name()
        )),
        Err(_) => throw_not_exact(conversion.name()),
    }
}

fn throw_not_exact(name: &str) -> ! {
    let message = format!("perry/native {name}() cannot represent the value exactly");
    let string = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::range_error(string))
}

/// The 64-bit conversions take a `bigint` or an integral number and return a
/// `bigint`. `fits` tests a `bigint`, `birth` makes one from a safe integer.
fn bigint_or_throw(
    value: f64,
    name: &str,
    min: f64,
    fits: fn(&[u64]) -> bool,
    birth: fn(f64) -> *mut crate::bigint::BigIntHeader,
) -> f64 {
    let js_value = JSValue::from_bits(value.to_bits());
    if js_value.is_bigint() {
        // Nothing can collect before the limbs are tested.
        let limbs = unsafe { crate::bigint::BigIntHeader::all_limbs(js_value.as_bigint_ptr()) };
        return match fits(limbs) {
            true => value,
            false => throw_not_exact(name),
        };
    }
    if !js_value.is_number() {
        crate::collection_iter::throw_type_error(&format!(
            "perry/native {name}() expects a number or a bigint"
        ));
    }
    let number = js_value.as_number();
    if !integer_in_range(number, min, MAX_SAFE_INTEGER) {
        throw_not_exact(name);
    }
    f64::from_bits(JSValue::bigint_ptr(birth(number)).bits())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_perry_native_u64(value: f64) -> f64 {
    let fits = |limbs: &[u64]| crate::native_abi::u64_from_limbs(limbs).is_some();
    let birth = |number: f64| crate::bigint::js_bigint_from_u64(number as u64);
    bigint_or_throw(value, "u64", 0.0, fits, birth)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_perry_native_i64(value: f64) -> f64 {
    let fits = |limbs: &[u64]| crate::native_abi::i64_from_limbs(limbs).is_some();
    let birth = |number: f64| crate::bigint::js_bigint_from_i64(number as i64);
    bigint_or_throw(value, "i64", -MAX_SAFE_INTEGER, fits, birth)
}

macro_rules! scalar_conversion {
    ($function:ident, $conversion:ident) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn $function(value: f64) -> f64 {
            convert_or_throw(value, ScalarConversion::$conversion)
        }
    };
}

scalar_conversion!(js_perry_native_i32, I32);
scalar_conversion!(js_perry_native_i8, I8);
scalar_conversion!(js_perry_native_i16, I16);
scalar_conversion!(js_perry_native_u8, U8);
scalar_conversion!(js_perry_native_u16, U16);
scalar_conversion!(js_perry_native_u32, U32);
scalar_conversion!(js_perry_native_usize, USize);
scalar_conversion!(js_perry_native_isize, ISize);
scalar_conversion!(js_perry_native_f32, F32);
scalar_conversion!(js_perry_native_f64, F64);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integer_conversions_reject_fractional_out_of_range_and_imprecise_numbers() {
        assert_eq!(checked_number(-128.0, ScalarConversion::I8), Ok(-128.0));
        assert_eq!(checked_number(127.0, ScalarConversion::I8), Ok(127.0));
        assert_eq!(
            checked_number(-32_768.0, ScalarConversion::I16),
            Ok(-32_768.0)
        );
        assert_eq!(
            checked_number(65_535.0, ScalarConversion::U16),
            Ok(65_535.0)
        );
        assert_eq!(checked_number(0.0, ScalarConversion::U8), Ok(0.0));
        assert_eq!(checked_number(255.0, ScalarConversion::U8), Ok(255.0));
        assert_eq!(
            checked_number(-2_147_483_648.0, ScalarConversion::I32),
            Ok(-2_147_483_648.0)
        );
        assert_eq!(
            checked_number(4_294_967_295.0, ScalarConversion::U32),
            Ok(4_294_967_295.0)
        );
        assert!(checked_number(1.5, ScalarConversion::I32).is_err());
        assert!(checked_number(-1.0, ScalarConversion::U8).is_err());
        assert!(checked_number(256.0, ScalarConversion::U8).is_err());
        assert!(checked_number(-129.0, ScalarConversion::I8).is_err());
        assert!(checked_number(128.0, ScalarConversion::I8).is_err());
        assert!(checked_number(32_768.0, ScalarConversion::I16).is_err());
        assert!(checked_number(65_536.0, ScalarConversion::U16).is_err());
        assert!(checked_number(-1.0, ScalarConversion::U32).is_err());
        assert!(checked_number(4_294_967_296.0, ScalarConversion::U32).is_err());
        assert!(checked_number(9_007_199_254_740_992.0, ScalarConversion::USize).is_err());
        assert!(checked_number(-0.0, ScalarConversion::ISize).is_err());
        assert!(checked_number(9_007_199_254_740_992.0, ScalarConversion::ISize).is_err());
    }

    #[test]
    fn float_conversions_are_finite_and_f32_rounds_explicitly() {
        assert_eq!(
            checked_number(0.1, ScalarConversion::F32),
            Ok((0.1_f64 as f32) as f64)
        );
        assert_eq!(checked_number(0.1, ScalarConversion::F64), Ok(0.1));
        assert!(checked_number(f64::NAN, ScalarConversion::F32).is_err());
        assert!(checked_number(f64::INFINITY, ScalarConversion::F64).is_err());
    }
    #[test]
    fn conversions_of_64_bit_integers_give_bigints() {
        let limbs = |value: f64| {
            let value = JSValue::from_bits(value.to_bits());
            assert!(value.is_bigint());
            let limbs = unsafe { crate::bigint::BigIntHeader::all_limbs(value.as_bigint_ptr()) };
            limbs.to_vec()
        };
        let largest = crate::bigint::js_bigint_from_u64(u64::MAX);
        let largest = f64::from_bits(JSValue::bigint_ptr(largest).bits());
        let as_u64 = |value: f64| crate::native_abi::u64_from_limbs(&limbs(value));
        let as_i64 = |value: f64| crate::native_abi::i64_from_limbs(&limbs(value));
        assert_eq!(as_u64(js_perry_native_u64(42.0)), Some(42));
        assert_eq!(as_u64(js_perry_native_u64(0.0)), Some(0));
        assert_eq!(as_u64(js_perry_native_u64(largest)), Some(u64::MAX));
        assert_eq!(as_i64(js_perry_native_i64(-42.0)), Some(-42));
        assert_eq!(as_i64(largest), None);
    }
}
