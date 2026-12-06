//! Rule WRAP-GETTER (`builtins::loads::wrapper_member`): an unknown string key
//! on a primitive wrapper reads the realm chain of the wrapper; an accessor
//! there (`Symbol.prototype.description`, ECMA-262 20.4.3.2) reads what its
//! getter returns on the receiver (10.1.8.1 OrdinaryGet step 7), a string or
//! `undefined`, never an unknown builtin function. pino-std-serializers
//! err.js: `for (const key in err) _err[key] = err[key]` over boxed
//! primitives put such a function into `_err.cause`, and getErrorCause's
//! `err.cause()` escaped `_err`. `PERRY_FACTS_WRAP_GETTER=0` fails the first test.
use super::*;
use crate::model::prim;

fn src(use_: &str) -> String {
    format!(
        r#"
        class Cell {{ witness = 1; }}
        class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}
        const w: any = Object(Symbol("d"));
        const key = process.argv[2];
        {use_}
    "#
    )
}

/// The called member is a known function of the chain: the receiver
/// holding the witness does not escape.
#[test]
fn wrapper_accessor_under_unknown_key_is_no_unknown_callee() {
    let pf = facts(&src("const h: any = { cell: new Cell() };\n\
         h.cause = w[key];\n\
         h.cause();\n\
         console.log((h.cell as Cell).witness);"));
    let sites: Vec<_> = pf.sites.iter().filter(|s| s.key == "witness").collect();
    assert_eq!(sites.len(), 1, "{sites:?}");
    assert!(
        !matches!(sites[0].verdict, Verdict::No(_)),
        "{:?}",
        sites[0].verdict
    );
}

/// Soundness (control, passes with the rule off too): the getter's result
/// (`"d"` in node) reaches the read.
#[test]
fn wrapper_accessor_under_unknown_key_reads_the_getter_result() {
    let pf = facts(&src("console.log(new R(w[key]).v);"));
    let k = field(tmpl(&pf, "R"), "v").kind.clone();
    assert!(k.top || k.prims & prim::STR != 0, "{}", k.desc());
}
