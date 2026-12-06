//! WEAKREF-DEREF: `WeakRef.prototype.deref` is declared by the runtime
//! (weakref_proto_thunks.rs `weakref_proto_deref_thunk` -> weakref.rs
//! `js_weakref_deref`: the target while it is alive, else `undefined`;
//! ECMA-262 26.1.3.2, 9.12 WeakRefDeref). A `deref()` the HIR does not fold
//! by name (a WeakRef read back from an array: on-exit-leak-free `callRefs`)
//! reads the target from `[[target]]` or `undefined`; the WeakRef does not
//! escape. Sabotage: the declaration dropped from the runtime source.
use super::*;
use crate::model::prim;

const SRC: &str = r#"class H { v: number; constructor(v: number) { this.v = v; } }
class R { o: any; constructor(o: any) { this.o = o; } }
const refs: any[] = [];
function reg(o: any) { const w = new WeakRef(o); refs.push(w); }
reg(new H(1));
for (const x of refs) {
  const got = x.deref();
  const r = new R(got);
  console.log(r.o);
}
"#;

#[test]
fn deref_of_a_stored_weakref_reads_its_target_or_undefined() {
    let pf = facts(SRC);
    let o = field(tmpl(&pf, "R"), "o").kind.clone();
    assert!(!o.top && o.funcs == 0 && o.prims == prim::UNDEF, "{o:?}");
    assert_eq!(o.objs.len(), 1, "{o:?}");
}
