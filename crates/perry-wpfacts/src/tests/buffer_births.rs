//! The HIR folds that make a Buffer (`Buffer.concat`, `Buffer.from(ab, off)`,
//! `slice` of a Buffer birth) make one with `Buffer.prototype` on its chain
//! (Node lib/buffer.js `new FastBuffer(..)`): a method only that prototype
//! holds is found, and the call has the method's result. An object without
//! it reads `undefined` there (ECMA-262 10.1.8.1), and the call of
//! `undefined` (7.3.14 step 2) has no result: the fact of a call that never
//! returns.
use super::*;

/// The kinds field `v` holds after `h.v = <expr>`.
fn held(expr: &str) -> String {
    let pf = facts(&format!(
        "class H {{ v: any = undefined; }}\nconst h = new H();\n\
         const a: Buffer[] = [Buffer.from(\"abcd\"), Buffer.from(\"efgh\")];\n\
         const ab = new ArrayBuffer(16);\n\
         h.v = {expr};\nconsole.log(h.v);\n"
    ));
    let d = pf.dump_text();
    let line = d.lines().find(|l| l.contains(" F v "));
    let line = line.unwrap_or_else(|| panic!("no field v\n{d}"));
    let kind = line.split(" kind=").nth(1).expect("a kind");
    kind.split(' ').next().unwrap_or_default().to_owned()
}

const BIRTHS: [&str; 5] = [
    "Buffer.concat(a)",
    "Buffer.concat(a, 8)",
    "Buffer.from(ab, 4)",
    "Buffer.from(ab, 4, 8)",
    "Buffer.concat(a).slice(0, 8)",
];

/// A read method's result is what the same call on `Buffer.alloc(8)` has.
#[test]
fn bufbirth_buffer_methods_have_their_result() {
    for call in [
        "readUInt32LE(0)",
        "readBigUInt64LE(0)",
        "toString(\"hex\")",
        "equals(a[0])",
        "write(\"x\", 0)",
        "toJSON()",
    ] {
        let want = held(&format!("Buffer.alloc(8).{call}"));
        assert_ne!(want, held("undefined"), "{call}");
        for b in BIRTHS {
            assert_eq!(held(&format!("{b}.{call}")), want, "{b}.{call}");
        }
    }
}

/// A range fact: an accumulator over such a call is not the initial value.
#[test]
fn bufbirth_accumulator_is_not_its_initial_value() {
    for b in BIRTHS {
        assert_eq!(
            held(&format!(
                "((s: number) => {{ s += {b}.readUInt32LE(0); return s; }})(0)"
            )),
            held("((s: number) => { s += Buffer.alloc(8).readUInt32LE(0); return s; })(0)"),
            "{b}"
        );
    }
}
