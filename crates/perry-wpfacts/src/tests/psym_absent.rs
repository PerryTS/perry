//! PSYM-ABSENT: a key a program `Symbol(desc)` makes is a new Symbol
//! (ECMA-262 20.4.1.1), which no intrinsic prototype owns. A call `c[sym](x)`
//! whose receiver's chain may pass a builtin's prototype (redact's clone
//! `Object.create(Object.getPrototypeOf(v))` of a number, string, function,
//! Date) finds no callee there, nor on `Object.prototype`: it throws a
//! TypeError and `x` reaches no code (pino `this[setLevelSym](lvl)`).
//! `PERRY_FACTS_PSYM=0`: off.
use super::*;

const SRC: &str = r#"class H { v: number; constructor(v: number) { this.v = v; } }
const sym = Symbol("k");
class L { [sym](x: any) { return x.v; } }
function clone(v: any) { return Object.create(Object.getPrototypeOf(v)); }
const vals: any[] = [new L(), 5, "s", function f() { return 1; }, new Date(0), new Map()];
for (const v of vals) {
  const c = clone(v);
  try { console.log(c[sym](new H(1))); } catch (e) { console.log("threw"); }
}
"#;

#[test]
fn a_program_symbol_on_a_builtin_prototype_is_no_callee() {
    let pf = facts(SRC);
    assert_eq!(tmpl(&pf, "H").escape, None, "{}", pf.dump_text());
}
