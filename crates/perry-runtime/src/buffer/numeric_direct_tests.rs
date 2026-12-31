use super::*;
use crate::codegen_abi::{
    BUFFER_NUMERIC_BIG_ENDIAN as BE, BUFFER_NUMERIC_FLOAT as FLOAT,
    BUFFER_NUMERIC_SIGNED as SIGNED, BUFFER_NUMERIC_VARIABLE as VARIABLE,
    BUFFER_NUMERIC_WRITE as WRITE,
};

fn buffer(brand: u8, len: u32) -> f64 {
    let cell = crate::buffer::store::store_alloc(brand, len, crate::buffer::store::Init::Zero);
    crate::value::js_nanbox_pointer(cell as i64)
}

const CODES: [i32; 20] = [
    1,
    1 | SIGNED,
    2,
    2 | BE,
    2 | SIGNED,
    2 | SIGNED | BE,
    4,
    4 | BE,
    4 | SIGNED,
    4 | SIGNED | BE,
    4 | FLOAT,
    4 | FLOAT | BE,
    8 | FLOAT,
    8 | FLOAT | BE,
    1 | VARIABLE,
    3 | VARIABLE | BE,
    3 | VARIABLE | SIGNED,
    5 | VARIABLE | BE,
    6 | VARIABLE,
    6 | VARIABLE | SIGNED | BE,
];

#[test]
fn direct_accessors_agree_with_the_builtin_bodies() {
    let buf = buffer(crate::gc::GC_TYPE_BUFFER, 16);
    let mut answered = 0;
    for code in CODES {
        for value in [0.0, 1.5, 200.0, -3.0, 40_000.0, 3e9, -2e9, 1e300, f64::NAN] {
            let end = js_buffer_write_direct(buf, value, 3.0, code);
            if end.to_bits() == TAG_HOLE {
                continue;
            }
            answered += 1;
            let direct = js_buffer_read_direct(buf, 3.0, code);
            assert_eq!(
                end,
                js_buffer_numeric_builtin(buf, value, 3.0, code | WRITE)
            );
            let body = js_buffer_numeric_builtin(buf, value, 3.0, code);
            assert_eq!(direct.to_bits(), body.to_bits(), "{}", accessor_name(code));
        }
    }
    assert!(answered > 60, "{answered}");
}

#[test]
fn what_needs_a_check_or_a_conversion_misses() {
    let missed = |r: f64| r.to_bits() == TAG_HOLE;
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let buf = buffer(crate::gc::GC_TYPE_BUFFER, 8);
    assert_eq!(js_buffer_read_direct(buf, undefined, 4), 0.0);
    assert_eq!(js_buffer_read_direct(buf, 4.0, 4), 0.0);
    for offset in [5.0, 8.0, -1.0, 0.5, f64::NAN, f64::INFINITY, 1e300] {
        assert!(missed(js_buffer_read_direct(buf, offset, 4)), "{offset}");
        assert!(missed(js_buffer_write_direct(buf, 1.0, offset, 4)));
    }
    for value in [-1.0, -0.5, 255.5, 256.0, undefined] {
        assert!(missed(js_buffer_write_direct(buf, value, 0.0, 1)));
    }
    let bytes = buffer(crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, 8);
    for other in [bytes, undefined, 5.0] {
        assert!(missed(js_buffer_read_direct(other, 0.0, 1)));
        assert_eq!(js_buffer_numeric_plain(other), 0);
    }
    assert!(missed(js_buffer_read_direct(
        buffer(crate::gc::GC_TYPE_BUFFER, 0),
        undefined,
        1
    )));
}

#[test]
fn a_big_integer_is_read_and_written_in_its_range() {
    let missed = |r: f64| r.to_bits() == TAG_HOLE;
    let big = |v: i128| {
        let p = crate::bigint::js_bigint_from_i128_parts(v as u64, (v >> 64) as i64);
        f64::from_bits(JSValue::bigint_ptr(p).bits())
    };
    let buf = buffer(crate::gc::GC_TYPE_BUFFER, 9);
    for (code, inside, outside) in [
        (
            8 | SIGNED | BE,
            [i64::MIN as i128, i64::MAX as i128],
            [i64::MIN as i128 - 1, i64::MAX as i128 + 1],
        ),
        (8, [0, u64::MAX as i128], [-1, u64::MAX as i128 + 1]),
    ] {
        for v in inside {
            assert_eq!(js_buffer_write_big_direct(buf, big(v), 1.0, code), 9.0);
            let read = js_buffer_read_big_direct(buf, 1.0, code);
            assert!(crate::value::js_jsvalue_equals(read, big(v)) != 0, "{v}");
        }
        for v in outside {
            assert!(
                missed(js_buffer_write_big_direct(buf, big(v), 1.0, code)),
                "{v}"
            );
        }
        assert!(missed(js_buffer_write_big_direct(buf, 1.0, 1.0, code)));
    }
}

#[test]
fn a_variable_width_has_no_default_offset() {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    let buf = buffer(crate::gc::GC_TYPE_BUFFER, 8);
    let missed = |r: f64| r.to_bits() == TAG_HOLE;
    assert!(missed(js_buffer_read_direct(buf, undefined, 3 | VARIABLE)));
    assert!(missed(js_buffer_write_direct(
        buf,
        -1.5,
        0.0,
        6 | VARIABLE | SIGNED
    )));
}

/// A Buffer whose `.buffer` was read keeps its members; one with a property of
/// the program, or a prototype of its own, does not vouch for them.
#[test]
fn only_a_bag_of_the_engine_is_plain() {
    let owner = buffer(crate::gc::GC_TYPE_BUFFER, 8);
    let addr = |v: f64| (v.to_bits() & crate::value::POINTER_MASK) as usize;
    let view = crate::buffer::js_buffer_view_direct(owner, 2.0, 6.0);
    js_buffer_write_direct(owner, 77.0, 3.0, 1);
    for buf in [owner, view] {
        unsafe { crate::buffer::store::bag_ensure(addr(buf)) };
        assert_eq!(js_buffer_numeric_plain(buf), 1);
    }
    crate::buffer::header::ensure_buffer_ab_alias(addr(owner));
    assert_eq!(js_buffer_read_direct(owner, 3.0, 1), 77.0);
    assert_eq!(js_buffer_read_direct(view, 1.0, 1), 77.0);
    let own: &[u8] = b"mine";
    for (buf, key) in [(owner, own), (view, crate::buffer::store::PROTOTYPE_KEY)] {
        unsafe { crate::buffer::store::bag_set(addr(buf), key, 1.0, false) };
        assert_eq!(js_buffer_numeric_plain(buf), 0, "{key:?}");
    }
}
