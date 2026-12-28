//! Rule R-GET-ABSENT (`Model::index_get`, the declaration step `got(s)`): a
//! builtin's Get of an index below the length it read at its entry, with no
//! HasProperty test before it, finds `undefined` where the index is absent
//! (ECMA-262 23.1.3.9-12 FindViaPredicate). The predicate's first parameter
//! holds it exactly for a receiver that may lack an index.

use super::*;
use crate::model::prim::{NUM, UNDEF};

/// The primitive kinds of the first parameter of `seen`, the predicate.
fn seen_with(body: &str, cfg: FactsConfig) -> u16 {
    let src = format!("export {{}};\nfunction seen(v: any): any {{ return v === 7; }}\n{body}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "seen")
        .expect("function seen")
        .params[0]
        .id;
    let pf = facts_with(&src, cfg);
    let b = pf
        .bindings_for("t.ts")
        .expect("module bindings")
        .locals
        .iter()
        .find(|(l, _)| *l == id)
        .expect("the predicate's parameter")
        .1
        .clone();
    assert!(!b.top && !b.other, "{body}: {b:?}");
    b.prims
}

fn seen(body: &str) -> u16 {
    seen_with(body, FactsConfig::default())
}

const METHODS: [&str; 4] = ["find", "findIndex", "findLast", "findLastIndex"];

/// Receivers that may lack an index below the length read at entry.
const ABSENT: [(&str, &str); 9] = [
    (
        "array-like literal",
        "const a: any = { length: 3, 0: 1, 2: 3 }; console.log((Array.prototype as any).M.call(a, seen));",
    ),
    (
        "new Array(n)",
        "const a: number[] = new Array(3); a[0] = 1; a[2] = 3; console.log(a.M(seen));",
    ),
    (
        "length raised",
        "const a = [1, 3]; a.length = 3; console.log(a.M(seen));",
    ),
    (
        "store past the end",
        "const a: number[] = []; a[2] = 3; console.log(a.M(seen));",
    ),
    (
        "length lowered by the predicate",
        "const a = [1, 2, 3]; console.log(a.M((v: any) => { a.length = 1; return seen(v); }));",
    ),
    (
        "pop by the predicate",
        "const a = [1, 2, 3]; console.log(a.M((v: any) => { a.pop(); return seen(v); }));",
    ),
    (
        "shift by the predicate",
        "const a = [1, 2, 3]; console.log(a.M((v: any) => { a.shift(); return seen(v); }));",
    ),
    (
        "splice by the predicate",
        "const a = [1, 2, 3]; console.log(a.M((v: any) => { a.splice(0, 2); return seen(v); }));",
    ),
    (
        "alias in a callee",
        "const a = [1, 2, 3]; const h = { x: a }; function cut(o: any) { o.x.length = 1; }
         console.log(a.M((v: any) => { cut(h); return seen(v); }));",
    ),
];

#[test]
fn an_absent_index_reaches_the_predicate_as_undefined() {
    let mut missed = Vec::new();
    for m in METHODS {
        for (what, body) in ABSENT {
            if seen(&body.replace(".M", &format!(".{m}"))) & UNDEF == 0 {
                missed.push(format!("{m}: {what}"));
            }
        }
    }
    assert!(missed.is_empty(), "no `undefined`: {missed:?}");
}

#[test]
fn a_dense_array_never_shortened_gives_the_predicate_its_elements_only() {
    for m in METHODS {
        for body in [
            "const a = [1, 2]; a.push(3); console.log(a.M(seen));",
            "const a = [1, 2, 3], b = [4, 5]; console.log(a.M((v: any) => { b.length = 0; return seen(v); }));",
        ] {
            assert_eq!(
                seen(&body.replace(".M", &format!(".{m}"))),
                NUM,
                "{m}: {body}"
            );
        }
    }
}

/// A HasProperty-tested Get skips an absent index: the other callbacks keep
/// their elements.
#[test]
fn a_tested_index_is_never_absent() {
    for m in ["some", "every", "filter", "map", "forEach", "flatMap"] {
        let body = format!(
            "const a: number[] = new Array(3); a[0] = 1; a[2] = 3; console.log(a.{m}(seen));"
        );
        assert_eq!(seen(&body), NUM, "{m}");
    }
}

/// Negative control: `noabsent` takes the `undefined` away again.
#[test]
fn the_negative_control_claims_no_absent_index() {
    let cfg = FactsConfig {
        sabotage: Some("noabsent".into()),
        ..FactsConfig::default()
    };
    let (_, body) = ABSENT[1];
    assert_eq!(seen_with(&body.replace(".M", ".findIndex"), cfg), NUM);
}
