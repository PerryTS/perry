//! The HIR folds that make a Buffer (`Buffer.concat`, `Buffer.from(ab, off)`,
//! `slice` of a Buffer birth) make one with `Buffer.prototype` on its chain
//! (Node lib/buffer.js `new FastBuffer(..)`): a method only that prototype
//! holds is found, and the call has the method's result. An object without
//! it reads `undefined` there (ECMA-262 10.1.8.1), and the call of
//! `undefined` (7.3.14 step 2) has no result: the fact of a call that never
//! returns.
use super::*;

/// The kinds field `v` (first `null`) holds after `h.v = <expr>`.
fn held(expr: &str) -> String {
    let pf = facts(&format!(
        "class H {{ v: any = null; }}\nconst h = new H();\n\
         const a: Buffer[] = [Buffer.from(\"abcd\"), Buffer.from(\"efgh\")];\n\
         const ab = new ArrayBuffer(16);\n\
         h.v = {expr};\nconsole.log(h.v);\n"
    ));
    kind_of(&pf)
}

/// The kinds field `v` holds.
fn kind_of(pf: &ProgramFacts) -> String {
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
        assert_ne!(want, held("null"), "{call}");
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

/// `os.userInfo({ encoding: "buffer" })` has Buffer text fields and Number
/// ids; `buffer.transcode` is a function of the module and makes a Buffer.
#[test]
fn bufbirth_user_info_and_transcode_make_buffers() {
    let of = |import: &str, expr: &str| {
        let pf = facts(&format!(
            "{import}\nclass H {{ v: any = \"\"; }}\nconst h = new H();\n\
             h.v = {expr};\nconsole.log(h.v);\n"
        ));
        kind_of(&pf)
    };
    let os = "import * as os from \"node:os\";";
    let info = "os.userInfo({ encoding: \"buffer\" })";
    let buffer =
        "import * as buffer from \"node:buffer\";\nimport { transcode } from \"node:buffer\";";
    let read = of("", "Buffer.alloc(8).readUInt32LE(0)");
    assert_eq!(of(os, &format!("{info}.homedir.readUInt32LE(0)")), read);
    // A named read off the record also has the absent value.
    assert_eq!(of(os, &format!("{info}.uid")), format!("{read}|undef"));
    let recoded = "transcode(Buffer.from(\"abcd\"), \"utf8\", \"latin1\")";
    for f in ["", "buffer."] {
        assert_eq!(
            of(buffer, &format!("{f}{recoded}.readUInt32LE(0)")),
            read,
            "{f}"
        );
    }
}
