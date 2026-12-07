//! EFFECT3 rule SYMFOR-CALL (ECMA-262 20.4.2.2, the GlobalSymbolRegistry):
//! a call of the native `Symbol.for` (a member call, as when `Symbol` is
//! read off the global object) returns the one registry Symbol of its key,
//! never a String or `undefined`. A constant key names it (rule SYM-ID,
//! `@@__perry_sf_<key>`, the identity `Expr::SymbolFor` gets), so the same
//! key is the same Symbol and the same property key. Effect's
//! `Yield = Symbol.for("effect/Effect/Yield")` gave any String to its
//! interpreter's `current`. `Symbol.keyFor` returns a String or
//! `undefined`, no Symbol. Each test also runs the negative control
//! (`sabotage = "symfor"`) and asserts it fails there.

use super::*;
use crate::model::prim;

fn v(src: &str, on: bool) -> crate::KindFact {
    let src = format!(
        "class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
         const S: any = (globalThis as any).Symbol;\n{src}"
    );
    let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    if !on {
        cfg.sabotage = Some("symfor".into());
    }
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    field(tmpl(&pf, "R"), "v").kind.clone()
}

fn both(src: &str, good: impl Fn(&crate::KindFact) -> bool) {
    let k = v(src, true);
    assert!(good(&k), "rule on: {}", k.desc());
    let k = v(src, false);
    assert!(!good(&k), "sabotage symfor should fail: {}", k.desc());
}

/// `S.for("k")` is a Symbol: no String, no `undefined` (node: "symbol").
#[test]
fn symbol_for_call_is_a_symbol() {
    both("console.log(new R(S.for(\"k\")).v);\n", |k| {
        !k.top && k.prims == prim::SYMBOL
    });
}

/// A computed key: still a Symbol, of unknown identity.
#[test]
fn symbol_for_computed_key_is_a_symbol() {
    both(
        "const key = \"k\" + String(Math.random());\n\
         console.log(new R(S.for(key)).v);\n",
        |k| !k.top && k.prims == prim::SYMBOL,
    );
}

/// The same key is the same Symbol, another key another one: a store
/// under `S.for("k")` is found by a later `o[Symbol.for("k")]` and by
/// `o[S.for("k")]`, and the function stored under `S.for("j")` is not
/// (node: 1 1).
#[test]
fn same_key_same_symbol_other_key_other_symbol() {
    both(
        "const o: any = {};\n\
         o[S.for(\"k\")] = 1;\n\
         o[S.for(\"j\")] = function () { return 0; };\n\
         console.log(new R(o[Symbol.for(\"k\")]).v, new R(o[S.for(\"k\")]).v);\n",
        |k| !k.top && k.prims & prim::NUM != 0 && k.funcs == 0,
    );
}

/// `typeof S.for("k")` is "symbol", never "string": the `typeof`
/// narrowing to String keeps nothing of it (node: 1).
#[test]
fn typeof_symbol_for_call_is_symbol() {
    both(
        "const s = S.for(\"k\");\n\
         console.log(new R(typeof s === \"string\" ? s : 1).v);\n",
        |k| !k.top && k.prims & prim::NUM != 0 && k.prims & prim::STR == 0,
    );
}

/// `S.keyFor(s)` is a String or `undefined`, never a Symbol.
#[test]
fn symbol_key_for_call_is_string_or_undefined() {
    both("console.log(new R(S.keyFor(S.for(\"k\"))).v);\n", |k| {
        !k.top && k.prims & prim::SYMBOL == 0 && k.prims & prim::STR != 0
    });
}
