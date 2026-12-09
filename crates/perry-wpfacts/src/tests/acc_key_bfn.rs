//! PCFB4 rule ACC-KEY-BFN (ECMA-262 B.2.2.2 `__defineGetter__`: ToObject(this),
//! DefinePropertyOrThrow under ToPropertyKey(P)): on a builtin function the
//! define writes the names the key spells. A getter under a computed
//! key of String constants made an any-key accessor on every builtin function
//! the receiver may be, so every field of each read the getter (an unknown getter: ⊤, the PCFB3
//! writer 1).
//! Node v26.12.1: after `push.__defineGetter__(k, g)` with k "alpha" or
//! "beta", `push.alpha` runs g and `push.gamma` is `undefined`.

use super::*;

const SRC: &str = "class Marker { m = 1; }
class Named { v: any; constructor(v: any) { this.v = v; } }
class Other { v: any; constructor(v: any) { this.v = v; } }
const f: any = process.argv.length > 9 ? Array.prototype.push : Math.max;
const k = process.argv.length > 8 ? \"alpha\" : \"beta\";
f.__defineGetter__(k, function () { return new Marker(); });
console.log(new Other(f.gamma).v);
";

/// Twin: the key it spells runs the unknown getter.
const READ_ALPHA: &str = "console.log(new Named(f.alpha).v);\n";

fn v_of(pf: &ProgramFacts, c: &str) -> crate::KindFact {
    field(tmpl(pf, c), "v").kind.clone()
}

#[test]
fn computed_key_getter_on_a_builtin_function_writes_the_key_names_only() {
    let pf = facts(SRC);
    let other = v_of(&pf, "Other");
    assert!(
        !other.top && !other.objs.iter().any(|o| o.ends_with(":Marker")),
        "gamma is no key the define spells: {other:?}\n{}",
        pf.dump_text()
    );
}

#[test]
fn computed_key_getter_on_a_builtin_function_runs_under_its_key() {
    let pf = facts(&format!("{SRC}{READ_ALPHA}"));
    let named = v_of(&pf, "Named");
    assert!(
        named.objs.iter().any(|o| o.ends_with(":Marker")),
        "alpha runs the getter: {named:?}"
    );
}

/// An unknown getter (a value from outside the program) under the computed
/// key: `f.gamma` names no key the define spells, so it reads no getter and
/// stays exact; `f.alpha` may run the getter (⊤).
const UNKNOWN: &str = "class Other { v: any; constructor(v: any) { this.v = v; } }
class Named { v: any; constructor(v: any) { this.v = v; } }
const f: any = process.argv.length > 9 ? Array.prototype.push : Math.max;
const k = process.argv.length > 8 ? \"alpha\" : \"beta\";
const g: any = (globalThis as any)[process.argv[2]];
f.__defineGetter__(k, g);
console.log(new Other(f.gamma).v);
console.log(new Named(f.alpha).v);
";

#[test]
fn unknown_getter_under_a_computed_key_leaves_other_names_exact() {
    let pf = facts(UNKNOWN);
    let other = v_of(&pf, "Other");
    assert!(!other.top, "gamma is no key the define spells: {other:?}");
    assert!(v_of(&pf, "Named").top, "alpha may run the unknown getter");
}

/// Negative control: with rule ACC-KEY-BFN off the define is an any-key
/// accessor, so `f.gamma` may run the unknown getter.
#[test]
fn sabotage_accbfn_makes_every_name_run_the_getter() {
    let pf = facts_with(
        UNKNOWN,
        FactsConfig {
            sabotage: Some("accbfn".into()),
            ..Default::default()
        },
    );
    assert!(
        v_of(&pf, "Other").top,
        "sabotage: gamma must read the any-key accessor"
    );
}
