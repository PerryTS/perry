//! R-TA-KIND-READ: a read of an integer typed-array element holds the
//! kind's interval (never `-0`, never NaN). With the read proven in bounds
//! it is an int32 read that is never `undefined`; without that proof it
//! keeps `undefined` beside the interval. Uint32 values reach 2^32 - 1, and
//! the float kinds have no interval.

use crate::FactsConfig;

struct Read {
    /// `number_element_reads`: `Some(may be undefined)`.
    number: Option<bool>,
    /// `int32_element_reads`: every Number the read yields is an int32.
    int32: bool,
}

fn read(src: &str, at: &str) -> Read {
    let offset = src.find(at).expect("read in source") as u32 + 1;
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    Read {
        number: mb
            .number_element_reads
            .iter()
            .find(|(o, _)| *o == offset)
            .map(|(_, u)| *u),
        int32: mb.int32_element_reads.contains(&offset),
    }
}

fn sum_loop(kind: &str, bound: u32) -> String {
    format!(
        "function f(): number {{\n\
           const a = new {kind}(8);\n\
           a[0] = 3;\n\
           let s = 0;\n\
           for (let i = 0; i < {bound}; i++) {{ s += a[i] * 3; }}\n\
           return s;\n\
         }}\n\
         console.log(f());\n"
    )
}

#[test]
fn an_in_bounds_integer_kind_read_is_an_int32_number() {
    // A `Uint8Array` read is the byte read (`Uint8ArrayGet`), not an element
    // read site of these facts.
    for kind in [
        "Int8Array",
        "Uint8ClampedArray",
        "Int16Array",
        "Uint16Array",
        "Int32Array",
    ] {
        let src = sum_loop(kind, 8);
        let r = read(&src, "a[i]");
        assert_eq!(r.number, Some(false), "{kind}: a Number, never undefined");
        assert!(r.int32, "{kind}: the kind's interval is int32");
    }
}

#[test]
fn a_read_that_may_run_past_the_end_keeps_undefined_beside_the_interval() {
    let src = sum_loop("Int16Array", 9);
    let r = read(&src, "a[i]");
    assert_eq!(r.number, Some(true), "past the end the read is undefined");
    assert!(r.int32, "its Numbers still have the kind's interval");
}

#[test]
fn uint32_and_float_kinds_are_no_int32_reads() {
    for kind in ["Uint32Array", "Float32Array", "Float64Array"] {
        let src = sum_loop(kind, 8);
        let r = read(&src, "a[i]");
        assert_eq!(r.number, Some(false), "{kind}: a Number");
        assert!(!r.int32, "{kind}: values outside int32 (or fractions)");
    }
}

#[test]
fn a_length_from_a_constant_shift_or_mask_proves_the_read_in_bounds() {
    // `owner_extent`: `1 << BITS` and the other int32 operators over
    // immutable numeric definitions are an allocation extent, as `+ - *`.
    for (len, bound) in [
        ("1 << BITS", 8),
        ("(1 << BITS) | 4", 12),
        ("64 >> BITS", 8),
        ("64 >>> BITS", 8),
        ("15 & 12", 12),
        ("9 ^ 1", 8),
    ] {
        let src = format!(
            "const BITS = 3;\n\
             const SIZE = {len};\n\
             const a = new Int16Array(SIZE);\n\
             function f(): number {{\n\
               let s = 0;\n\
               for (let i = 0; i < {bound}; i++) {{ s += a[i] * 3; }}\n\
               return s;\n\
             }}\n\
             console.log(f());\n"
        );
        let r = read(&src, "a[i]");
        assert_eq!(r.number, Some(false), "{len}: in bounds, never undefined");
        let past = src.replace(&format!("i < {bound}"), &format!("i < {}", bound + 1));
        let r = read(&past, "a[i]");
        assert_eq!(r.number, Some(true), "{len}: one past the end is undefined");
    }
}
