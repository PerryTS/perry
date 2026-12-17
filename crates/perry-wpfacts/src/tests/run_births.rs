//! BIRTH2 rule R-RUN-IMAGE (DESIGN BIRTH1 section 4): a per-site run (a
//! rest function's run per call site, the nested run of what it calls)
//! births per (birth site, calling site). A birth whose contents at birth
//! are run-free (constants, absolute nodes, shared outer slots) is the same
//! object in every run up to renaming: it is born once per birth site, in
//! the run's site-free context. A rest array, or a literal built from the
//! run's arguments, stays per site. `PERRY_FACTS_SABOTAGE=runimage` restores
//! the per-site births: the fold tests go red.

use crate::model::prim;
use crate::model::{Model, TokKind, NO_CTX};

fn solved(src: &str, sabotage: bool) -> Model {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 5_000_000;
    g.m.runimage_off = sabotage;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// The object tokens (not the template's own `NO_CTX` token) of the
/// templates whose display starts with `prefix`.
fn toks(m: &Model, prefix: &str) -> Vec<u32> {
    (0..m.toks.len() as u32)
        .filter(|&t| match m.toks[t as usize] {
            TokKind::Obj(tm, c) => c != NO_CTX && m.tmpls[tm as usize].display.starts_with(prefix),
            _ => false,
        })
        .collect()
}

/// PCFB5's localize/lookup (workbench.js:6904): `localize` has a rest
/// parameter, so it runs once per call site; `lookupMessage` runs nested in
/// each of those runs; its `new Error(msg)` keeps only Strings. Every
/// caller passes a value that may fail the `typeof` test.
/// The Error is constructed through a binding of `Error`, as on workbench:
/// the constructor call's birth (`error_tok`, `Error@call`).
fn lookup(n: usize) -> String {
    let mut s = String::from("const E: any = Error;\n");
    s.push_str(
        &"function lookupMessage(data: any, key: string): string {
           const v = data[key];
           if (typeof v !== \"string\") { throw new CTOR(\"missing message \" + key); }
           return v;
         }
         function localize(data: any, key: string, ...args: any[]): string {
           try { return lookupMessage(data, key) + args.length; } catch (e: any) { return e.message; }
         }\n"
            .replace("CTOR", "E"),
    );
    for i in 0..n {
        // A String for some runs, undefined for others (`process.argv[2]`):
        // each caller's run may throw.
        let v = if i % 2 == 0 {
            "process.argv[2]".to_string()
        } else {
            format!("{i}")
        };
        s.push_str(&format!(
            "console.log(localize({{ k{i}: {v} }}, \"k{i}\", {i}));\n"
        ));
    }
    s
}

#[test]
fn a_run_free_error_in_per_site_runs_is_one_object() {
    let n = 12;
    let m = solved(&lookup(n), false);
    let e = toks(&m, "Error@");
    assert_eq!(
        e.len(),
        1,
        "one constructed Error token for {n} callers: {e:?}"
    );
}

#[test]
fn sabotage_runimage_births_an_error_per_caller() {
    let n = 12;
    let m = solved(&lookup(n), true);
    let e = toks(&m, "Error@");
    assert!(
        e.len() >= n,
        "sabotaged: one constructed Error per caller ({n}), got {}",
        e.len()
    );
}

/// The `_format` replace of workbench.js: a regex literal in a rest
/// function, one per birth site.
fn format(n: usize) -> String {
    let mut s = String::from(
        "function format(message: string, ...args: any[]): string {
           return message.replace(/\\{(\\d+)\\}/g, (m: string, i: string) => String(args[Number(i)]));
         }\n",
    );
    for i in 0..n {
        s.push_str(&format!("console.log(format(\"a{{0}}{i}\", {i}));\n"));
    }
    s
}

#[test]
fn a_regex_literal_in_per_site_runs_is_one_object() {
    let n = 10;
    let on = toks(&solved(&format(n), false), "t.ts:RegExp#");
    assert_eq!(on.len(), 1, "one RegExp token for {n} callers: {on:?}");
    let off = toks(&solved(&format(n), true), "t.ts:RegExp#");
    assert!(
        off.len() >= n,
        "sabotaged: one RegExp per caller ({n}), got {}",
        off.len()
    );
}

/// A rest array holds the run's arguments: one per call site, each holding
/// only its own site's argument (E2 kept).
#[test]
fn a_rest_array_stays_per_site() {
    let m = solved(
        "class A { a = 1; } class B { b = 2; } class C { c = 3; }
         function f(...xs: any[]): any { return xs; }
         const ra = f(new A()); const rb = f(new B()); const rc = f(new C());
         console.log(ra.length, rb.length, rc.length);",
        false,
    );
    let rest: Vec<u32> = (0..m.toks.len() as u32)
        .filter(|&t| match m.toks[t as usize] {
            TokKind::Obj(tm, c) => c != NO_CTX && m.rest_param_tmpls.contains(&tm),
            _ => false,
        })
        .collect();
    assert!(rest.len() >= 3, "a rest array per site: {rest:?}");
    for t in rest {
        let Some(&f) = m.field_any.get(&t) else {
            continue;
        };
        let classes: std::collections::BTreeSet<String> = m.nodes[f as usize]
            .pts
            .to_sorted()
            .into_iter()
            .filter_map(|x| match m.toks[x as usize] {
                TokKind::Obj(tm, _) => Some(m.tmpls[tm as usize].display.clone()),
                _ => None,
            })
            .collect();
        assert!(
            classes.len() <= 1,
            "rest array {t} holds one site's argument: {classes:?}"
        );
    }
}

/// A literal built from the run's argument stays per site: `mk(o1).v` and
/// `mk(o2).v` are different values.
#[test]
fn a_literal_of_run_arguments_stays_per_site() {
    let m = solved(
        "class A { a = 1; } class B { b = 2; }
         function mk(x: any, ...r: any[]): any { return { v: x }; }
         const p = mk(new A()); const q = mk(new B());
         console.log(p.v.a, q.v.b);",
        false,
    );
    let lits: Vec<u32> = (0..m.toks.len() as u32)
        .filter(|&t| match m.toks[t as usize] {
            TokKind::Obj(tm, c) => {
                c != NO_CTX
                    && m.fields
                        .keys()
                        .any(|&(o, a)| o == t && m.atoms[a as usize] == "v")
                    && !m.tmpls[tm as usize].display.starts_with("A")
                    && !m.tmpls[tm as usize].display.starts_with("B")
            }
            _ => false,
        })
        .collect();
    assert!(lits.len() >= 2, "a {{ v: x }} per site: {lits:?}");
}

/// The documented loss: callers' writes after birth meet on the one object
/// (allocation-site precision). Each caller's `e.code` write is seen by
/// both: `code` may be a Number or a String.
#[test]
fn writes_after_birth_meet_on_the_folded_error() {
    let m = solved(
        "const E: any = Error;
         function mkErr(k: string, ...r: any[]): any { return new E(\"no \" + k); }
         const a = mkErr(\"a\"); a.code = 1;
         const b = mkErr(\"b\"); b.code = \"s\";
         console.log(a.code, b.code);",
        false,
    );
    let e = toks(&m, "Error@");
    assert_eq!(e.len(), 1, "one Error token: {e:?}");
    let code = m.atoms.iter().position(|a| a == "code").expect("atom code") as u32;
    let f = m.fields[&(e[0], code)];
    let p = m.nodes[f as usize].prim;
    assert!(
        p & prim::NUM != 0 && p & prim::STR != 0,
        "code is number|string: {p:#x}"
    );
}
