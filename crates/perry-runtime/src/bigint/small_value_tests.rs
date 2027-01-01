//! The one- and two-limb arms against `num_bigint`, limb for limb. Operands lie on both
//! sides of every boundary an arm tests, so each pair also checks that the arm
//! declines what it cannot hold.
use super::*;
use std::cmp::Ordering;

type Binary = extern "C" fn(*const BigIntHeader, *const BigIntHeader) -> *mut BigIntHeader;
type Unary = extern "C" fn(*const BigIntHeader) -> *mut BigIntHeader;
type WideBinary = fn(&BigInt, &BigInt) -> BigInt;
type WideUnary = fn(BigInt) -> BigInt;

fn two_to(exponent: usize) -> BigInt {
    BigInt::from(1) << exponent
}

/// 0, and every ±(2^n + d) next to a limb, sign or Number boundary, plus
/// reproducible random values of one, two and three limbs.
fn operands() -> Vec<BigInt> {
    let mut values = vec![BigInt::zero()];
    for exponent in [
        0, 1, 7, 31, 32, 53, 62, 63, 64, 65, 126, 127, 128, 1023, 1024,
    ] {
        for offset in -2..=2 {
            let value = two_to(exponent) + BigInt::from(offset);
            values.extend([value.clone(), -value]);
        }
    }
    let mut state = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for round in 0..24 {
        values.push(BigInt::from(next() as i64 >> (round * 2)));
        values.push(BigInt::from(next()));
        values.push(integer_from_limbs(&[next(), next()]));
        values.push(integer_from_limbs(&[next(), next(), next()]));
    }
    values.sort();
    values.dedup();
    values
}

/// Run `op` on fresh operands that stay rooted while the second is built.
fn apply(op: Binary, a: &BigInt, b: &BigInt) -> Vec<u64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let a = scope.root_bigint_ptr(bigint_alloc_integer(a.clone()));
    let b = scope.root_bigint_ptr(bigint_alloc_integer(b.clone()));
    whole(op(
        a.get_raw_const_ptr::<BigIntHeader>(),
        b.get_raw_const_ptr::<BigIntHeader>(),
    ))
}

/// Every limb, so a wrong count or sign extension fails too.
fn whole(value: *const BigIntHeader) -> Vec<u64> {
    unsafe { BigIntHeader::all_limbs(value).to_vec() }
}

fn header(value: &BigInt) -> *mut BigIntHeader {
    bigint_alloc_integer(value.clone())
}

#[test]
fn small_means_exactly_one_signed_limb() {
    for value in operands() {
        assert_eq!(bigint_small(header(&value)), value.to_i64(), "{value}");
        assert_eq!(fits_in_i64(&integer_limbs(&value)), value.to_i64());
        assert_eq!(
            whole(bigint_alloc_with_limbs(integer_limbs(&value))),
            integer_limbs(&value)
        );
        if let Some(value) = value.to_i128() {
            assert_eq!(
                whole(bigint_alloc_i128(value)),
                integer_limbs(&value.into())
            );
        }
    }
    assert_eq!(bigint_small(std::ptr::null()), Some(0));
}

/// The signed-byte encoding, as a reference independent of the limb code.
fn byte_limbs(value: &BigInt) -> Vec<u64> {
    let mut bytes = value.to_signed_bytes_le();
    let count = bytes.len().div_ceil(8).max(BIGINT_LIMBS);
    bytes.resize(count * 8, if value.is_negative() { 0xff } else { 0 });
    bytes
        .as_chunks::<8>()
        .0
        .iter()
        .map(|&word| u64::from_le_bytes(word))
        .collect()
}

#[test]
fn limb_conversions_match_the_byte_encoding() {
    let mut values = operands();
    for exponent in [4095, 4096, 4097] {
        values.extend([two_to(exponent) - 1, two_to(exponent), -two_to(exponent)]);
        values.push(-two_to(exponent) + 1);
    }
    for value in values {
        let limbs = byte_limbs(&value);
        assert_eq!(integer_limbs(&value), limbs, "{value}");
        assert_eq!(integer_from_limbs(&limbs), value, "{value}");
        // Redundant sign words read as the same value.
        let mut longer = limbs.clone();
        longer.push(if value.is_negative() { u64::MAX } else { 0 });
        assert_eq!(integer_from_limbs(&longer), value, "{value}");
    }
}

#[test]
fn two_limb_values_read_as_i128() {
    for value in operands() {
        assert_eq!(bigint_small128(header(&value)), value.to_i128(), "{value}");
    }
    assert_eq!(bigint_small128(std::ptr::null()), Some(0));
}

#[test]
fn small_binary_operations_match_the_wide_path() {
    let cases: [(&str, Binary, WideBinary); 8] = [
        ("+", js_bigint_add, |a, b| a + b),
        ("-", js_bigint_sub, |a, b| a - b),
        ("*", js_bigint_mul, |a, b| a * b),
        ("/", js_bigint_div, |a, b| a / b),
        ("%", js_bigint_mod, |a, b| a % b),
        ("&", js_bigint_and, |a, b| a & b),
        ("|", js_bigint_or, |a, b| a | b),
        ("^", js_bigint_xor, |a, b| a ^ b),
    ];
    let values = operands();
    for (name, op, wide) in cases {
        for a in &values {
            for b in &values {
                if b.is_zero() && matches!(name, "/" | "%") {
                    continue;
                }
                assert_eq!(
                    apply(op, a, b),
                    integer_limbs(&wide(a, b)),
                    "{a} {name} {b}"
                );
            }
        }
    }
}

#[test]
fn small_unary_operations_match_the_wide_path() {
    let cases: [(&str, Unary, WideUnary); 2] =
        [("-", js_bigint_neg, |a| -a), ("~", js_bigint_not, |a| !a)];
    for (name, op, wide) in cases {
        for a in operands() {
            assert_eq!(
                whole(op(header(&a))),
                integer_limbs(&wide(a.clone())),
                "{name}{a}"
            );
        }
    }
}

#[test]
fn small_comparisons_match_the_wide_path() {
    let values = operands();
    for a in &values {
        for b in &values {
            let scope = crate::gc::RuntimeHandleScope::new();
            let a_ptr = scope.root_bigint_ptr(header(a));
            let b_ptr = scope.root_bigint_ptr(header(b));
            let (a_ptr, b_ptr) = (
                a_ptr.get_raw_const_ptr::<BigIntHeader>(),
                b_ptr.get_raw_const_ptr::<BigIntHeader>(),
            );
            assert_eq!(js_bigint_cmp(a_ptr, b_ptr), a.cmp(b) as i32, "{a} <=> {b}");
            assert_eq!(js_bigint_eq(a_ptr, b_ptr), i32::from(a == b), "{a} == {b}");
        }
        let sign = a.cmp(&BigInt::zero()) as i32;
        assert_eq!(js_bigint_cmp(header(a), std::ptr::null()), sign);
        assert_eq!(js_bigint_cmp(std::ptr::null(), header(a)), -sign);
    }
}

/// Numbers around every operand and limit, with their neighbours and halves.
fn numbers() -> Vec<f64> {
    let mut numbers = vec![0.0, -0.0, 0.5, -0.5, 1.5, -1.5, f64::MAX, f64::MIN, 1e300];
    for value in operands() {
        let value = value.to_f64().unwrap();
        numbers.extend([value, value.next_up(), value.next_down(), value / 2.0]);
    }
    numbers.retain(|value| value.is_finite());
    numbers
}

#[test]
fn small_number_conversions_match_the_wide_path() {
    for number in numbers() {
        if number.fract() == 0.0 {
            assert_eq!(
                whole(js_bigint_from_f64(number)),
                integer_limbs(&BigInt::from_f64(number).unwrap()),
                "BigInt({number})"
            );
        }
    }
    for value in operands() {
        assert_eq!(
            js_bigint_to_f64(header(&value)).to_bits(),
            value.to_f64().unwrap().to_bits(),
            "Number({value}n)"
        );
        if let Some(value) = value.to_i64() {
            assert_eq!(
                whole(js_bigint_from_i64(value)),
                integer_limbs(&value.into())
            );
        }
        if let Some(value) = value.to_u64() {
            assert_eq!(
                whole(js_bigint_from_u64(value)),
                integer_limbs(&value.into())
            );
        }
        if let Some(value) = value.to_i128() {
            assert_eq!(
                whole(js_bigint_from_i128_parts(
                    value as u64,
                    (value >> 64) as i64
                )),
                integer_limbs(&value.into())
            );
        }
    }
}

#[test]
fn small_number_comparison_matches_the_wide_path() {
    let numbers = numbers();
    for value in operands() {
        let x = header(&value);
        for &number in &numbers {
            let floor = BigInt::from_f64(number.floor()).unwrap();
            let wide = match value.cmp(&floor) {
                Ordering::Equal if number > number.floor() => Ordering::Less,
                order => order,
            };
            assert_eq!(
                bigint_cmp_f64(x, number),
                wide as i32,
                "{value}n <=> {number}"
            );
        }
        assert_eq!(bigint_cmp_f64(x, f64::NAN), 2);
        assert_eq!(bigint_cmp_f64(x, f64::INFINITY), -1);
        assert_eq!(bigint_cmp_f64(x, f64::NEG_INFINITY), 1);
    }
}

#[test]
fn small_shifts_match_the_wide_path() {
    let floor_shift = |a: &BigInt, count: i64| {
        if count >= 0 {
            a << count as usize
        } else {
            a >> count.unsigned_abs() as usize
        }
    };
    let counts = (-70..=70).chain([-1100, -200, -129, -128, -127, 126, 127, 128, 129, 200, 1100]);
    for count in counts {
        let by = BigInt::from(count);
        for a in operands() {
            assert_eq!(
                apply(js_bigint_shl, &a, &by),
                integer_limbs(&floor_shift(&a, count)),
                "{a} << {count}"
            );
            assert_eq!(
                apply(js_bigint_shr, &a, &by),
                integer_limbs(&floor_shift(&a, -count)),
                "{a} >> {count}"
            );
        }
    }
    // Counts no result could hold: a right shift leaves the sign, and 0 stays 0.
    for a in operands() {
        let sign = integer_limbs(&BigInt::from(if a.is_negative() { -1 } else { 0 }));
        for count in [BigInt::from(i64::MAX), two_to(64)] {
            assert_eq!(apply(js_bigint_shr, &a, &count), sign, "{a} >> {count}");
            assert_eq!(apply(js_bigint_shl, &a, &-&count), sign, "{a} << -{count}");
        }
        assert_eq!(apply(js_bigint_shl, &a, &i64::MIN.into()), sign);
    }
    let zero = BigInt::zero();
    assert_eq!(apply(js_bigint_shl, &zero, &i64::MAX.into()), ZERO_LIMBS);
    assert_eq!(apply(js_bigint_shr, &zero, &i64::MIN.into()), ZERO_LIMBS);
}

#[test]
fn small_as_n_matches_the_wide_path() {
    for bits in (0..=70).chain([126, 127, 128, 129, 200, 1024, u32::MAX]) {
        for a in operands() {
            // asUintN of a negative value to 2^32-1 bits is past the size limit.
            if bits == u32::MAX && a.is_negative() {
                continue;
            }
            let (unsigned, signed) = if bits == u32::MAX {
                (a.clone(), a.clone())
            } else {
                let modulus = two_to(bits as usize);
                let unsigned = ((&a % &modulus) + &modulus) % &modulus;
                let signed = if bits > 0 && unsigned >= two_to(bits as usize - 1) {
                    &unsigned - modulus
                } else {
                    unsigned.clone()
                };
                (unsigned, signed)
            };
            assert_eq!(
                whole(js_bigint_as_uint_n(bits, header(&a))),
                integer_limbs(&unsigned),
                "asUintN({bits}, {a})"
            );
            assert_eq!(
                whole(js_bigint_as_int_n(bits, header(&a))),
                integer_limbs(&signed),
                "asIntN({bits}, {a})"
            );
        }
    }
}

#[test]
fn small_to_string_matches_the_wide_path() {
    for value in operands() {
        for radix in 2..=36 {
            let text = js_bigint_to_string_radix(header(&value), radix);
            assert_eq!(
                unsafe { crate::exception::string_header_to_string(text) },
                value.to_str_radix(radix as u32),
                "({value}).toString({radix})"
            );
        }
    }
}

/// The i64 decimal shortcut of `js_bigint_from_string` yields the limbs of the
/// general parser, and every other spelling still takes the general parser.
#[test]
fn from_string_shortcut_matches_general_parser() {
    for text in [
        "0",
        "-0",
        "+0",
        "5",
        "+5",
        "-5",
        "123456789012345",
        "9223372036854775807",
        "-9223372036854775808",
        "9223372036854775808",
        "-9223372036854775809",
        "18446744073709551616",
        " 12 ",
        "0x1f",
        "",
        "007",
    ] {
        let expected = parse_bigint_string(text).expect("valid");
        let got = js_bigint_from_string(text.as_ptr(), text.len() as u32);
        assert_eq!(whole(got), expected_limbs(&expected), "{text:?}");
    }
    for text in ["-", "+", "1_0", "1 2", "--1", "1.5", "９"] {
        assert!(parse_bigint_string(text).is_err(), "{text:?}");
    }
}

fn expected_limbs(limbs: &[u64]) -> Vec<u64> {
    let ptr = bigint_alloc_with_limbs(limbs);
    whole(ptr)
}
