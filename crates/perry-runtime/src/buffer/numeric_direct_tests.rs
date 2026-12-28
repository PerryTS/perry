use super::*;
use crate::codegen_abi::{
    BUFFER_NUMERIC_BIG_ENDIAN as BE, BUFFER_NUMERIC_FLOAT as FLOAT,
    BUFFER_NUMERIC_SIGNED as SIGNED, BUFFER_NUMERIC_WRITE as WRITE,
};

fn buffer(brand: u8, len: u32) -> f64 {
    let cell = crate::buffer::store::store_alloc(brand, len, crate::buffer::store::Init::Zero);
    crate::value::js_nanbox_pointer(cell as i64)
}

const CODES: [i32; 14] = [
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
