//! SYMID1 rule SYM-ID (DECISIONS 243 (6)): a Symbol whose identity is a
//! compile-time fact is a named key. `Symbol.<wk>`, `Symbol.for("<lit>")`
//! and each `Symbol(desc)` expression give the value an identity
//! (`Node::syms`); a computed read, call or store under a key of known
//! identities names those Symbol-keyed properties alone (ECMA-262 7.1.19:
//! a Symbol is its own key), not every Symbol-keyed slot. pino's
//! `this[serializersSym]` read every Symbol slot of the logger (its
//! methods among them), which a for-in then walked into
//! `Function.prototype`.

use super::*;
use crate::model::prim;

fn program(src: &str) -> ProgramFacts {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    compute(&[("t.ts".to_string(), &hir)], &cfg)
}

fn v(src: &str) -> crate::KindFact {
    let pf = program(&format!(
        "class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n{src}"
    ));
    field(tmpl(&pf, "R"), "v").kind.clone()
}

/// Two `Symbol()` sites name two properties: the read under one finds its
/// own value, not the function stored under the other (node: 1).
#[test]
fn site_symbol_read_names_its_own_slot() {
    let k = v("const a = Symbol(\"a\"); const b = Symbol(\"b\");\n\
               const o: any = {};\n\
               o[a] = 1;\n\
               o[b] = function () { return 0; };\n\
               console.log(new R(o[a]).v);\n");
    assert!(
        !k.top && k.prims & prim::NUM != 0 && k.funcs == 0,
        "{}",
        k.desc()
    );
}

/// The identity travels with the value: through an object property and a
/// `this` read in a method (pino's symbols module and `this[sym]`).
#[test]
fn site_symbol_identity_flows_through_a_record() {
    let k = v(
        "const syms = { ser: Symbol(\"ser\"), wr: Symbol(\"wr\") };\n\
               const { ser, wr } = syms;\n\
               const o: any = { get(this: any) { return this[ser]; } };\n\
               o[ser] = { x: 1 };\n\
               o[wr] = function () { return 0; };\n\
               console.log(new R(o.get()).v);\n",
    );
    assert!(!k.top && k.funcs == 0, "{}", k.desc());
}

/// A call under a site symbol runs that method alone (node: 1).
#[test]
fn site_symbol_call_runs_its_own_method() {
    let k = v("const a = Symbol(\"a\"); const b = Symbol(\"b\");\n\
               const o: any = {};\n\
               o[a] = function () { return 1; };\n\
               o[b] = function () { return \"s\"; };\n\
               console.log(new R(o[a]()).v);\n");
    assert!(
        !k.top && k.prims & prim::NUM != 0 && k.prims & prim::STR == 0,
        "{}",
        k.desc()
    );
}

/// A literal's computed members under site symbols (the source-ordered
/// literal with an accessor, as pino's prototype): each its own key.
#[test]
fn literal_members_under_site_symbols_stay_apart() {
    let k = v("const a = Symbol(\"a\"); const b = Symbol(\"b\");\n\
               const p: any = { get x() { return 2; }, [a]: function () { return 1; }, [b]: function () { return \"s\"; } };\n\
               console.log(new R(p[a]()).v);\n");
    assert!(
        !k.top && k.prims & prim::NUM != 0 && k.prims & prim::STR == 0,
        "{}",
        k.desc()
    );
}

/// `Symbol.for("<lit>")` and a well-known symbol are keys apart from a
/// site symbol's (20.4.2.2: the registry's one Symbol per String).
#[test]
fn registry_and_well_known_keys_stay_apart() {
    let k = v(
        "const a = Symbol(\"a\"); const f = Symbol.for(\"x\"); const t = Symbol.toStringTag;\n\
               const o: any = {};\n\
               o[a] = 1;\n\
               o[f] = function () { return 0; };\n\
               o[t] = \"tag\";\n\
               console.log(new R(o[a]).v);\n",
    );
    assert!(
        !k.top && k.funcs == 0 && k.prims & prim::STR == 0,
        "{}",
        k.desc()
    );
}

/// Soundness: a Symbol of unknown identity (one `getOwnPropertySymbols`
/// returns) still reads every site symbol's slot (node: a function).
#[test]
fn unknown_symbol_still_reads_site_slots() {
    let k = v("const a = Symbol(\"a\"); const b = Symbol(\"b\");\n\
               const o: any = {};\n\
               o[a] = 1;\n\
               o[b] = function () { return 0; };\n\
               const ks = Object.getOwnPropertySymbols(o);\n\
               console.log(new R(o[ks[1]]).v);\n");
    assert!(k.top || k.funcs > 0, "{}", k.desc());
}

/// Soundness: one `Symbol()` site run twice makes two Symbols that can
/// both live on one object (6.1.5.1, 20.4.1.1); its one key stands for
/// both, so the read under either sees both values (node: 1).
#[test]
fn site_run_twice_reads_both_values() {
    let k = v("function mk() { return Symbol(\"m\"); }\n\
               const s1 = mk(); const s2 = mk();\n\
               const o: any = {};\n\
               o[s1] = 1;\n\
               o[s2] = function () { return 0; };\n\
               console.log(new R(o[s1]).v);\n");
    assert!(
        k.top || (k.prims & prim::NUM != 0 && k.funcs > 0),
        "{}",
        k.desc()
    );
}

/// Rule LIT-ACC-KEY: an object literal's `get [Symbol.toStringTag]()` is
/// the accessor of that one key, so a read under a registry symbol on an
/// heir does not run it (pino's prototype: `this[serializersSym]` held
/// the getter's 'Pino'). `PERRY_FACTS_LITACCKEY=0` fails it.
#[test]
fn literal_well_known_accessor_stays_on_its_key() {
    let k = v("const sym = Symbol.for(\"pino.serializers\");\n\
               const p: any = { get [Symbol.toStringTag]() { return \"Pino\"; },\n\
                 child(this: any) { return this[sym]; } };\n\
               const i: any = Object.create(p);\n\
               i[sym] = { x: 1 };\n\
               console.log(new R(i.child()).v);\n");
    assert!(!k.top && k.prims & prim::STR == 0, "{}", k.desc());
}

/// Soundness: the read under the accessor's own key still runs it.
#[test]
fn literal_well_known_accessor_runs_under_its_key() {
    let k = v(
        "const p: any = { get [Symbol.toStringTag]() { return \"Pino\"; } };\n\
               const i: any = Object.create(p);\n\
               console.log(new R(i[Symbol.toStringTag]).v);\n",
    );
    assert!(k.top || k.prims & prim::STR != 0, "{}", k.desc());
}
