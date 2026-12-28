//! What `resize`, `grow`, `transfer` and `transferToFixedLength` return
//! (ECMA-262 25.1.6.6, 25.2.5.3, 25.1.6.8, 25.1.6.9): `resize` and `grow`
//! undefined, the other two a new ArrayBuffer, never the receiver.

use crate::FactsConfig;
use crate::bindings::{ArrRep, ElemRep, Rep};

/// The rep of an Array filled with `value` after `setup`.
fn filled(setup: &str, value: &str) -> ArrRep {
    let src = format!(
        "const a = [0, 0, 0, 0];\n\
         function put(dst: any, x: any) {{ for (let i = 0; i < 4; i++) dst[i] = x; }}\n\
         function work() {{\n\
           {setup}\n\
           put(a, {value});\n\
         }}\n\
         work();\n\
         console.log(a[0] + a[3]);"
    );
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    match super::array_reps::reps_with(&src, cfg).get("a") {
        Some(Rep::Arr(x)) => *x,
        other => panic!("no Arr rep for a: {other:?}"),
    }
}

const FIXED: &str = "const b: any = new ArrayBuffer(8); b.tag = 1;";
const RESIZABLE: &str = "const b: any = new ArrayBuffer(8, { maxByteLength: 16 });";
const GROWABLE: &str = "const b: any = new SharedArrayBuffer(8, { maxByteLength: 16 });";

#[test]
fn resize_and_grow_return_undefined() {
    for (setup, call) in [(RESIZABLE, "b.resize(12)"), (GROWABLE, "b.grow(12)")] {
        let undefined = filled(setup, &format!("({call} === undefined ? 1 : \"x\")"));
        assert_eq!(undefined.elem, ElemRep::F64, "{call}");
        assert!(filled(setup, call).noptr, "{call}: no object");
    }
}

#[test]
fn a_transferred_buffer_is_not_the_receiver() {
    // `transferToFixedLength` marks the receiver as unknown; the result is
    // another buffer, so its own reads stay known.
    for call in ["b.transferToFixedLength()", "b.transferToFixedLength(16)"] {
        let setup = format!("{FIXED} const c: any = {call};");
        assert!(filled(&setup, "c.tag").noptr, "{call}");
        assert!(filled(&setup, "c.byteLength").noptr, "{call}");
    }
}
