//! FNPROTO-ABSENT: on a receiver whose chain may pass `Function.prototype`
//! (redact's clone `Object.create(Object.getPrototypeOf(v))` of a function or
//! a class), a key `Function.prototype` does not own (ECMA-262 20.2.3) and no
//! store wrote there continues on `Object.prototype` (10.1.8.1 OrdinaryGet).
//! A key neither holds is no callee: the call throws a TypeError (7.3.14) and
//! `x` reaches no code (pino `this.emit(...)`). `PERRY_FACTS_FNPROTO=0`: off.
use super::*;

const SRC: &str = r#"class H { v: number; constructor(v: number) { this.v = v; } }
class L { emit(x: any) { return x.v; } }
function clone(v: any) { return Object.create(Object.getPrototypeOf(v)); }
class K { static n = 1; }
const vals: any[] = [new L(), function f() { return 1; }, K];
for (const v of vals) {
  const c = clone(v);
  try { console.log(c.emit(new H(1))); } catch (e) { console.log("threw"); }
}
"#;

#[test]
fn a_key_function_prototype_lacks_is_no_callee() {
    let pf = facts(SRC);
    assert_eq!(tmpl(&pf, "H").escape, None, "{}", pf.dump_text());
}
