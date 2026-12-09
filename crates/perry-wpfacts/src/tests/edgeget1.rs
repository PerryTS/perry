//! EDGEGET1 rule CLS-ACC-ANY: a class accessor under a computed key that
//! names no one property key (`get [kRunning]()`, `kRunning` a Symbol) is
//! defined on its home object, the prototype or (`static`) the class object,
//! under ToPropertyKey of the key (ECMA-262 15.4.4 MethodDefinitionEvaluation
//! -> DefinePropertyOrThrow). It runs only where a [[Get]] / [[Set]] reaches
//! the home object, with that receiver as `this` (10.1.8.1 step 7, 10.1.9.2):
//! never as unknown code, no ⊤ (nextjs undici `Agent`, the first ⊤ after
//! DYNIMP: "accessor under a computed key", escaped beside ⊤).

use super::*;
use crate::SiteFacts;

fn reads<'p>(pf: &'p ProgramFacts, key: &str) -> Vec<&'p SiteFacts> {
    pf.sites
        .iter()
        .filter(|s| s.key == key && !s.is_call)
        .collect()
}

/// Every `key` read is no ⊤ and reads an instance of `class` (a computed
/// read `p[k]` also reads every other member of `p`: `Key::Any`).
fn reads_class(pf: &ProgramFacts, key: &str, class: &str) {
    let v = reads(pf, key);
    assert!(!v.is_empty(), "no {key} read\n{}", pf.dump_text());
    for s in v {
        assert!(
            !s.top
                && s.receivers
                    .iter()
                    .any(|r| r.ends_with(&format!(":{class}"))),
            "{key}: {:?} top={}\n{}",
            s.receivers,
            s.top,
            pf.dump_text()
        );
    }
}

/// Red on main: the getter escaped, its `this` and the read through it ⊤.
#[test]
fn a_prototype_getter_under_a_symbol_key_runs_with_its_receiver() {
    let pf = facts(
        r#"
const kRunning = Symbol("kRunning");
class Inner { w = 2; }
class Pool {
  inner: Inner;
  constructor() { this.inner = new Inner(); }
  get [kRunning]() { return this.inner; }
}
const p: any = new Pool();
const q = p[kRunning];
console.log(q.w);
"#,
    );
    reads_class(&pf, "inner", "Pool");
    reads_class(&pf, "w", "Inner");
}

/// Red on main: a static getter under a Symbol key is the class object's.
#[test]
fn a_static_getter_under_a_symbol_key_runs_on_the_class_object() {
    let pf = facts(
        r#"
const k = Symbol("k");
class Inner { w = 2; }
class Reg {
  static box: Inner = new Inner();
  static get [k]() { return this.box; }
}
const q = (Reg as any)[k];
console.log(q.w);
"#,
    );
    reads_class(&pf, "w", "Inner");
}

/// Red on main: the setter escaped, unknown code stored ⊤ through it.
#[test]
fn a_setter_under_a_symbol_key_receives_the_stored_value() {
    let pf = facts(
        r#"
const k = Symbol("k");
class Inner { w = 2; }
class Holder {
  v: any;
  set [k](x: any) { this.v = x; }
}
const h: any = new Holder();
h[k] = new Inner();
console.log(h.v.w);
"#,
    );
    reads_class(&pf, "w", "Inner");
}
