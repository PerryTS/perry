//! Rule R-FN-CTOR: the prototype object a function is made with holds the
//! function as its `constructor` (ECMA-262 10.2.5 MakeConstructor step 6),
//! whoever asks for that object first: `new F()`, a read of `F.prototype`,
//! or the construction of a function object made per run of its enclosing
//! body. A generator's has no own `constructor` (27.3.4.3, 27.4.4.3); an
//! arrow, an async function, a method and an accessor are made without
//! MakeConstructor (15.3.4, 15.8.2, 15.4.4).

use super::*;
use crate::model::{prim, Model, Tok, TokKind};

fn solved(src: &str) -> Model {
    let src = &format!("export {{}};\n{src}");
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 5_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// The prototype objects of functions (not of classes) that exist, each
/// with the values of its own `constructor`.
fn fn_prototypes(m: &mut Model) -> Vec<(u32, Vec<Tok>)> {
    let ca = m.atom("constructor");
    let mut out = Vec::new();
    for (&f, &tm) in &m.fn_inst {
        let Some(&p) = m.tok_index.get(&TokKind::Proto(tm)) else {
            continue;
        };
        let held = m
            .fields
            .get(&(p, ca))
            .map(|&n| m.nodes[n as usize].pts.to_sorted())
            .unwrap_or_default();
        out.push((f, held));
    }
    out
}

/// The one function prototype of `src` holds its function, and only it.
fn states_its_function(m: &mut Model) -> u32 {
    let ps = fn_prototypes(m);
    assert_eq!(ps.len(), 1, "one function prototype: {ps:?}");
    let (f, held) = &ps[0];
    assert!(!held.is_empty(), "no constructor");
    for &t in held {
        assert!(
            matches!(m.toks[t as usize], TokKind::Func(g, _) if g == *f),
            "{:?}",
            m.toks[t as usize]
        );
    }
    *f
}

/// The first parameter of the one constructor function of `src` receives a
/// string: the call through `constructor` runs its body.
fn runs_with_a_string(src: &str) {
    let mut m = solved(src);
    let f = states_its_function(&mut m);
    let p = m.funcs[f as usize].params[0];
    assert!(
        m.nodes[p as usize].prim & prim::STR != 0,
        "the body does not run"
    );
}

#[test]
fn new_through_the_prototype_runs_the_function() {
    runs_with_a_string("function P(n: any) {}\nnew (P as any).prototype.constructor('s');");
}

#[test]
fn new_through_an_instance_runs_the_function() {
    runs_with_a_string(
        "function P(n: any) {}\nconst a = new (P as any)(1);\nnew a.constructor('s');",
    );
}

#[test]
fn a_function_made_per_run_is_its_prototypes_constructor() {
    runs_with_a_string(
        "function mk() { let k = 0; return function Q(n: any) { k += 1; }; }\n\
         const C: any = mk();\nnew C.prototype.constructor('s');",
    );
    runs_with_a_string(
        "function mk() { let k = 0; return function Q(n: any) { k += 1; }; }\n\
         const C: any = mk();\nconst a = new C(1);\nnew a.constructor('s');",
    );
}

#[test]
fn a_prototype_read_in_another_function_holds_the_constructor() {
    runs_with_a_string(
        "function P(n: any) {}\nfunction ctor(f: any) { return f.prototype.constructor; }\n\
         ctor(P)('s');",
    );
}

/// `Object.getOwnPropertyNames` lists `prototype` (ECMA-262 20.1.2.10): a
/// read under such a key reaches the object.
#[test]
fn a_prototype_read_under_a_listed_key_holds_the_constructor() {
    runs_with_a_string(
        "function P(n: any) {}\nfor (const k of Object.getOwnPropertyNames(P)) {\n\
         if (k === 'prototype') (P as any)[k].constructor('s');\n}",
    );
}

/// The function prototypes `src` makes have no own `constructor`.
fn states_nothing(src: &str) {
    let mut m = solved(src);
    let ps = fn_prototypes(&mut m);
    assert!(ps.iter().all(|(_, held)| held.is_empty()), "{src}: {ps:?}");
}

#[test]
fn a_generator_prototype_has_no_own_constructor() {
    for g in [
        "function* G() { yield 1; }",
        "async function* G() { yield 1; }",
    ] {
        let src = format!("{g}\nconsole.log(typeof (G as any).prototype.constructor);");
        let mut m = solved(&src);
        assert!(!fn_prototypes(&mut m).is_empty(), "{src}: read");
        states_nothing(&src);
    }
}

#[test]
fn a_function_without_a_prototype_object_states_nothing() {
    for (decl, f) in [
        ("const f: any = (n: any) => n;", "f"),
        ("const f: any = async (n: any) => n;", "f"),
        ("async function f(n: any) { return n; }", "(f as any)"),
        ("const f: any = async function (n: any) { return n; };", "f"),
        ("const o: any = { m(n: any) { return n; } };", "o.m"),
        ("const o: any = { async m(n: any) { return n; } };", "o.m"),
        (
            "class C { m(n: any) { return n; } }",
            "(C.prototype as any).m",
        ),
        ("class C { static m(n: any) { return n; } }", "(C as any).m"),
        (
            "class C { ['m'](n: any) { return n; } }",
            "(C.prototype as any).m",
        ),
        (
            "const o: any = Object.getOwnPropertyDescriptor({ get k() { return 1; } }, 'k');",
            "o.get",
        ),
    ] {
        states_nothing(&format!(
            "{decl}\nconst p: any = {f}.prototype;\nconsole.log(p);"
        ));
    }
}

#[test]
fn a_class_prototype_holds_the_class_only() {
    let mut m = solved(
        "class C { constructor(n: any) {} }\nconst a: any = new C(1);\n\
         new a.constructor('s');\nnew (C.prototype as any).constructor(2);",
    );
    assert!(fn_prototypes(&mut m).is_empty(), "no function prototype");
    let ca = m.atom("constructor");
    let mut classes = 0;
    for (&(o, a), &n) in &m.fields {
        let TokKind::Proto(tm) = m.toks[o as usize] else {
            continue;
        };
        if a == ca {
            classes += 1;
            let held = m.nodes[n as usize].pts.to_sorted();
            assert!(
                held.iter()
                    .all(|&t| m.toks[t as usize] == TokKind::ClassObj(tm)),
                "{held:?}"
            );
        }
    }
    assert_eq!(classes, 1);
}

/// A bound function has no `prototype` (20.2.3.2 Function.prototype.bind
/// note 1): none is made for it, and its target's is the target's alone.
#[test]
fn a_bound_function_gets_no_prototype_object() {
    let mut m = solved(
        "function P(n: any) {}\nconst b: any = P.bind(null);\nconsole.log(b.prototype);\n\
         new b(1);\nnew (P as any).prototype.constructor('s');",
    );
    states_its_function(&mut m);
    let pa = m.atom("prototype");
    for (&(o, a), &n) in &m.fields {
        if a == pa && matches!(m.toks[o as usize], TokKind::Bound(_)) {
            assert!(m.nodes[n as usize].pts.to_sorted().is_empty());
        }
    }
}
