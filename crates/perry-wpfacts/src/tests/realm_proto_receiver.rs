//! A realm prototype object as the receiver of its own methods
//! (`Array.prototype.concat(...xs)`, `String.prototype.split(",")`): the
//! call runs the method the prototype holds, so its result, its callbacks
//! and what it throws reach the program (ECMA-262 13.3.6.2 EvaluateCall:
//! `this` is the prototype itself, an ordinary receiver).

use super::*;

/// Is `hit` reached in the program `src`?
fn hit_runs(src: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(pf.body_reach.complete, "activated");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

fn missed(cases: &[&str]) -> Vec<String> {
    let head = "function hit() { return 1; }\nconst A: any = Array.prototype;\n\
        const S: any = String.prototype;\nconst pick = process.argv.length > 99 ? 1 : 0;\n";
    cases
        .iter()
        .filter(|c| !hit_runs(&format!("{head}{c}")))
        .map(|c| c.to_string())
        .collect()
}

#[test]
fn a_method_called_on_its_own_prototype_returns_its_result() {
    let m = missed(&[
        "Array.prototype.concat([{ f: hit }] as any).forEach((o: any) => o.f());",
        "const xs: any[] = [[{ f: hit }], { f: hit }];\n\
         for (const o of Array.prototype.concat(...xs)) (o as any).f();",
        "A.reduce((a: any) => a, { f: hit }).f();",
        "A.filter(() => true).concat([{ f: hit }])[0].f();",
        "A.toSpliced(0, 0, { f: hit })[0].f();",
        "if (A.join('-').length === 0) hit();",
        "if (S.trim().length === 0) hit();",
        "for (const p of S.split(',')) { p.length; hit(); }",
        "if ((Number.prototype as any).toFixed(2).length === 4) hit();",
        "const b = (Function.prototype as any).bind(null); if (b.length === 0) hit();",
        "import { EventEmitter } from 'node:events';\n\
         if ((EventEmitter.prototype as any).eventNames().length === 0) hit();",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

#[test]
fn a_method_called_under_a_computed_key_or_a_symbol_returns_its_result() {
    let m = missed(&[
        "A[['concat', 'slice'][pick]]([{ f: hit }])[0].f();",
        "if (A[Symbol.iterator]().next().done) hit();",
        "if (S[Symbol.iterator]().next().done) hit();",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

#[test]
fn a_receiver_check_of_a_method_called_on_its_own_prototype_throws() {
    let m = missed(&[
        "try { (Date.prototype as any).getTime(); } catch (e) { hit(); }",
        "try { (Map.prototype as any).get(1); } catch (e) { hit(); }",
        "try { (Promise.prototype as any).then(() => 1); } catch (e) { hit(); }",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

/// A key no link of the chain holds names no callee: the call throws and its
/// arguments are handed to nothing.
#[test]
fn an_absent_method_of_a_realm_prototype_calls_nothing() {
    assert!(!hit_runs(
        "function hit() { return 1; }\n(Array.prototype as any).noSuchMethod(hit);"
    ));
}
