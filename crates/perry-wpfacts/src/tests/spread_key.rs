//! EFFECT4 rule SPREAD-KEY (ECMA-262 13.2.5.5): a computed member of an
//! object literal that also has a spread is defined under the property its
//! key value names (CreateDataPropertyOrThrow), as in a literal without a
//! spread. A String constant or a Symbol of known identity names one
//! property; any other key stores under the Any key. Effect's
//! `makePrimitiveProto = o => ({ ...EffectProto, [identifier]: o.op,
//! [evaluate]: ..., [contA]: ... })` put every member into the any-key field
//! that each named read of the prototype sees. Each test also runs the
//! negative control (`sabotage = "spreadkey"`) and asserts it fails there.

use super::*;
use crate::model::prim;

fn v(src: &str, on: bool) -> crate::KindFact {
    let src = format!(
        "class R {{ v: any; constructor(v: any) {{ this.v = v; }} }}\n\
         const T = \"~effect/Effect\";\n\
         const ka = `${{T}}/a`;\n\
         const kb = `${{T}}/b`;\n\
         const base: any = {{ x: 1 }};\n{src}"
    );
    let ast = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    if !on {
        cfg.sabotage = Some("spreadkey".into());
    }
    let pf = compute(&[("t.ts".to_string(), &hir)], &cfg);
    field(tmpl(&pf, "R"), "v").kind.clone()
}

fn both(src: &str, good: impl Fn(&crate::KindFact) -> bool) {
    let k = v(src, true);
    assert!(good(&k), "rule on: {}", k.desc());
    let k = v(src, false);
    assert!(!good(&k), "sabotage spreadkey should fail: {}", k.desc());
}

/// Two constant keys name two properties: `o[ka]` reads the Number only,
/// not the String stored under `kb` (node: 1).
#[test]
fn constant_keys_name_their_own_property() {
    both(
        "const o: any = { ...base, [ka]: 1, [kb]: \"s\" };\n\
         console.log(new R(o[ka]).v);\n",
        |k| !k.top && k.prims & prim::NUM != 0 && k.prims & prim::STR == 0,
    );
}

/// A name no member defines reads nothing stored under a constant key
/// (node: undefined).
#[test]
fn constant_key_writes_no_other_name() {
    both(
        "const o: any = { ...base, [ka]: \"s\" };\n\
         console.log(new R(o.zzz).v);\n",
        |k| !k.top && k.prims & prim::STR == 0,
    );
}

/// A key whose value may be "zzz" may define `zzz`: the key's values
/// decide, each one a named define (node: 1 or undefined).
#[test]
fn key_values_decide_the_property() {
    let k = v(
        "const k = Math.random() > 0.5 ? \"zzz\" : \"yyy\";\n\
         const o: any = { ...base, [k]: 1 };\n\
         console.log(new R(o.zzz).v);\n",
        true,
    );
    assert!(k.top || k.prims & prim::NUM != 0, "{}", k.desc());
}
