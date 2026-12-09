//! OWNLESS-CHAIN: a WeakRef owns no property (ECMA-262 26.1.1.1: its target
//! is the internal slot [[WeakRefTarget]], `[[target]]`; 26.1.4); a key its
//! prototype's realm chain (`WeakRef.prototype`, `Object.prototype`) lacks is
//! what the program stored on it or `undefined` (10.1.8.1 OrdinaryGet), never
//! an opaque builtin function (on-exit-leak-free `callRefs`: `ref.fn` on a
//! WeakRef read back from an array, then `fn(obj, event)`).
//! `PERRY_FACTS_OWNLESS=0`: off.
use super::*;

const SRC: &str = r#"class H { v: number; constructor(v: number) { this.v = v; } }
class R { f: any; constructor(f: any) { this.f = f; } }
class P { p: any; constructor(p: any) { this.p = p; } }
const refs: any[] = [];
function done(o: any, ev: string) { console.log(o.v, ev); }
function reg(o: any, fn: any) { const w: any = new WeakRef(o); w.fn = fn; refs.push(w); }
reg(new H(1), done);
for (const x of refs) {
  const obj = x.deref();
  const fn = x.fn;
  const r = new R(fn);
  if (obj !== undefined) fn(obj, "exit");
  const q = new P(x.probe);
  console.log(r.f, q.p);
}
"#;

#[test]
fn a_program_key_on_a_weakref_reads_its_value_or_undefined() {
    let pf = facts(SRC);
    assert_eq!(tmpl(&pf, "H").escape, None, "{}", pf.dump_text());
    let f = field(tmpl(&pf, "R"), "f").kind.clone();
    assert!(!f.top && f.funcs == 1 && f.builtin_objs == 0, "{f:?}");
}

/// A key no object of the chain holds (`probe`) reads `undefined` only.
#[test]
fn a_key_the_weakref_chain_lacks_reads_undefined() {
    let pf = facts(SRC);
    let p = field(tmpl(&pf, "P"), "p").kind.clone();
    assert!(
        !p.top
            && p.prims == crate::model::prim::UNDEF
            && p.objs.is_empty()
            && p.funcs == 0
            && p.builtin_objs == 0,
        "{p:?}"
    );
}
