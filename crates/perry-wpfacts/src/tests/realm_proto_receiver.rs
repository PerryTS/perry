//! A realm prototype object as the receiver of its own methods
//! (`Array.prototype.concat(...xs)`, `String.prototype.split(",")`): the
//! call runs the method the prototype holds, so its result, its callbacks
//! and what it throws reach the program (ECMA-262 13.3.6.2 EvaluateCall:
//! `this` is the prototype itself, an ordinary receiver).

use super::*;

/// Is `hit` reached in the program `src`?
fn hit_runs(src: &str) -> bool {
    hit_runs_with(src, FactsConfig::default())
}

fn hit_runs_with(src: &str, cfg: FactsConfig) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..cfg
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

/// The `zzq` read on the result of `expr` (a throw gives the number 1):
/// its receivers, and whether an unknown value reaches it.
fn result_of(expr: &str, cfg: FactsConfig) -> (Vec<String>, bool) {
    let src = format!(
        "let v: any = 0;\ntry {{ v = {expr}; }} catch (e) {{ v = 1; }}\nconsole.log(v.zzq);\n"
    );
    let pf = facts_with(&src, cfg);
    let s = site(&pf, "zzq");
    (s.receivers.clone(), s.top)
}

/// Red on main: a member the prototype inherits from `Object.prototype`
/// (ECMA-262 10.1.8.1) ran as an undescribed method of the prototype, so
/// its result was unknown. `Object.prototype.valueOf` (20.1.3.7) returns
/// its receiver.
#[test]
fn a_member_inherited_from_object_prototype_is_not_the_prototypes_own() {
    let mut wrong = Vec::new();
    for p in [
        "Map",
        "Set",
        "Promise",
        "ArrayBuffer",
        "WeakRef",
        "RegExp",
        "DataView",
    ] {
        let (r, top) = result_of(
            &format!("({p}.prototype as any).valueOf()"),
            FactsConfig::default(),
        );
        if top || !r.contains(&format!("native:{p}")) {
            wrong.push(format!("{p}: {r:?} unknown={top}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Red on main: ToPrimitive of a prototype object (`"" + Map.prototype`,
/// 7.1.1.1 OrdinaryToPrimitive) called the inherited `valueOf` the same way.
/// `BigInt.prototype.valueOf` and `Symbol.prototype.valueOf` (21.2.3.4,
/// 20.4.3.4) return a bigint / a symbol or throw a TypeError.
#[test]
fn to_primitive_of_a_realm_prototype_makes_no_unknown_value() {
    let mut wrong = Vec::new();
    for e in [
        "'' + (Map.prototype as any)",
        "'' + (ArrayBuffer.prototype as any)",
        "`${Promise.prototype as any}`",
        "'' + (BigInt.prototype as any)",
        "'' + (Symbol.prototype as any)",
        "(BigInt.prototype as any).valueOf()",
        "(Symbol.prototype as any).valueOf()",
        "(Symbol.prototype as any).toString()",
        "(BigInt.prototype as any).toString()",
    ] {
        let (r, top) = result_of(e, FactsConfig::default());
        if top {
            wrong.push(format!("{e}: {r:?}"));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// Negative controls: a program that replaces the member, on the prototype
/// or on `Object.prototype`, runs its replacement.
#[test]
fn a_replaced_member_of_a_realm_prototype_keeps_its_effect() {
    let m = missed(&[
        "(Map.prototype as any).valueOf = function () { hit(); return 1; };\n\
         (Map.prototype as any).valueOf();",
        "(Map.prototype as any).valueOf = function () { hit(); return 1; };\n\
         const s = '' + (Map.prototype as any); s.length;",
        "(Object.prototype as any).valueOf = function () { hit(); return 1; };\n\
         (Map.prototype as any).valueOf();",
        "(BigInt.prototype as any).valueOf = function () { hit(); return 1; };\n\
         try { const s = '' + (BigInt.prototype as any); s.length; } catch (e) {}",
        "const k = ['valueOf', 'zz'][pick];\n\
         (Promise.prototype as any)[k] = function () { hit(); return 1; };\n\
         (Promise.prototype as any).valueOf();",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

/// The prototype gets the key after the call was first solved: the call
/// site runs before the definition in program order, and again after it.
#[test]
fn a_member_defined_later_on_a_realm_prototype_runs() {
    let m = missed(&[
        "function f() { return (Map.prototype as any).valueOf(); }\n\
         f();\n\
         Object.defineProperty(Map.prototype, 'valueOf', \
         { value: function () { hit(); return 1; }, configurable: true });\n\
         f();",
        "function g() { return '' + (ArrayBuffer.prototype as any); }\n\
         try { g(); } catch (e) {}\n\
         (ArrayBuffer.prototype as any).valueOf = function () { hit(); return 1; };\n\
         g();",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

/// A relinked chain: the member is the new parent's, not `Object.prototype`'s.
#[test]
fn a_relinked_realm_prototype_runs_its_new_parents_member() {
    let m = missed(&[
        "Object.setPrototypeOf(Map.prototype, { valueOf() { hit(); return 1; } });\n\
         (Map.prototype as any).valueOf();",
        "Object.setPrototypeOf(Promise.prototype, { valueOf() { hit(); return 1; } });\n\
         const s = '' + (Promise.prototype as any); s.length;",
        "(Set.prototype as any).__proto__ = { valueOf() { hit(); return 1; } };\n\
         (Set.prototype as any).valueOf();",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

/// A store under a key the analysis cannot name may be the member.
#[test]
fn a_store_under_an_unknown_key_onto_a_realm_prototype_may_be_the_member() {
    let m = missed(&[
        "const k: any = process.argv[2];\n\
         (Map.prototype as any)[k] = function () { hit(); return 1; };\n\
         (Map.prototype as any).valueOf();",
        "const k: any = process.argv[2];\n\
         (WeakRef.prototype as any)[k] = function () { hit(); return 1; };\n\
         const s = '' + (WeakRef.prototype as any); s.length;",
    ]);
    assert!(m.is_empty(), "{m:#?}");
}

/// Sabotage `protorecv` (every declared key taken as `Object.prototype`'s,
/// the prototype's own too): the own member no longer runs.
#[test]
fn sabotage_protorecv_loses_the_prototypes_own_member() {
    let src = "function hit() { return 1; }\n\
        (Array.prototype as any).concat([{ f: hit }]).forEach((o: any) => o.f());";
    assert!(hit_runs(src));
    assert!(!hit_runs_with(
        src,
        FactsConfig {
            sabotage: Some("protorecv".into()),
            ..FactsConfig::default()
        }
    ));
}
