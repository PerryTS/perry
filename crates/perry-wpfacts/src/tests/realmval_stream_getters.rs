//! REALMVAL: a read of an accessor the stdout prototype chain declares reads
//! the getter's declared result (node: booleans, numbers), and never reaches
//! the "has no modelled value" panic of the activation pass.
use super::*;
use crate::model::prim;

const SRC: &str = r#"class R { a: any; b: any; c: any; d: any; constructor(a: any, b: any, c: any, d: any) { this.a = a; this.b = b; this.c = c; this.d = d; } }
const s: any = process.stdout;
const e: any = process.stderr;
const r = new R(s.closed, s.writable, s.writableLength, e.errored);
console.log(r.a, r.b, r.c, r.d);
"#;

#[test]
fn writable_getters_of_stdout_read_their_declared_results() {
    let pf = facts(SRC);
    for (f, want) in [
        ("a", prim::TRUE | prim::FALSE),
        ("b", prim::TRUE | prim::FALSE),
        ("c", prim::NUM),
    ] {
        let v = field(tmpl(&pf, "R"), f).kind.clone();
        assert!(!v.top && v.funcs == 0 && v.objs.is_empty(), "{f}: {v:?}");
        assert!(v.prims & want != 0, "{f}: {v:?}");
    }
    // errored holds any thrown value: the declared result is unknown | null.
    let d = field(tmpl(&pf, "R"), "d").kind.clone();
    assert!(d.top || d.prims & prim::NULL != 0, "d: {d:?}");
}
