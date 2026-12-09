//! BIRTH2 rule R-FRESH-ROOT (DESIGN BIRTH1 sections 0 and 4): a call the
//! solver makes for a receiver token with no maker call behind it (the
//! member call a host setter or getter runs in, one per (token, key)) is
//! sited at the program call that birthed the token. What its native
//! births (`site_tmpl`) is one template per (program root, code position),
//! not one per receiver token. Workbench: feather-dom's `on*` setters pass
//! their handler 32 fresh Event objects, born at each of 209,018 setter
//! calls of element tokens (13.38M tokens). `PERRY_FACTS_SABOTAGE=freshroot`
//! restores one site per token: the fold test goes red.

use crate::model::{Model, TokKind, NO_CTX};

const T_DOM: &str = include_str!("host_surface/t-dom.json");

/// `t-dom.json` with an `onping` accessor on `EventTarget.prototype` whose
/// setter calls its handler with a fresh MouseEvent (an `on*` handler
/// setter, HTML 8.1.8.1, reduced).
fn provider() -> String {
    let at = T_DOM
        .find(r#"{"key":"addEventListener""#)
        .expect("addEventListener member");
    let onping = r#"{"key":"onping","kind":"accessor","attributes":6,"get":{"entry":{"operation":"kGet_onping"},"effects":[{"returns":{"prim":["null"]}}],"throws":[]},"set":{"entry":{"operation":"kSet_onping"},"args":[{"idl":"any"}],"effects":[{"calls":{"callee":{"root":{"arg":0}},"this":{"slot":{"root":"this"}},"args":[{"fresh":{"proto":"MouseEvent.prototype"}}]}},{"returns":{"prim":["undefined"]}}],"throws":[]}},"#;
    format!("{}{onping}{}", &T_DOM[..at], &T_DOM[at..])
}

/// The solved model of `src` with the test provider, R-FRESH-ROOT on or
/// sabotaged.
fn solved(src: &str, sabotage: bool) -> Model {
    let p: &'static str = Box::leak(provider().into_boxed_str());
    let host = crate::host::load(&[("t-dom.json", p)], "macos").expect("the test provider loads");
    let _h = crate::host::table::install(Some(host));
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.m.freshroot_off = sabotage;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    assert!(!g.m.work_exceeded(), "the solve finishes");
    g.m
}

/// `n` call sites of a rest helper (one run per site, rule E2) that makes an
/// element and sets its `onping` handler: one element token per site, so
/// one setter call per site.
fn program(n: usize) -> String {
    let mut s = String::from(
        "const doc: any = globalThis.document;
         const seen: any[] = [];
         function mk(tag: string, ...rest: any[]): any {
           const e = doc.createElement(tag);
           e.onping = (ev: any) => { seen.push(ev); };
           return e;
         }\n",
    );
    for i in 0..n {
        s.push_str(&format!("console.log(mk(\"p\", {i}));\n"));
    }
    s.push_str("console.log(seen.length);\n");
    s
}

/// Object tokens of the MouseEvent objects the setter passes, and their
/// templates.
fn events(m: &Model) -> (usize, usize) {
    let mut tms = std::collections::BTreeSet::new();
    let mut n = 0;
    for i in 0..m.toks.len() {
        if let TokKind::Obj(tm, c) = m.toks[i] {
            if c != NO_CTX
                && m.tmpls[tm as usize]
                    .display
                    .contains("MouseEvent.prototype")
            {
                n += 1;
                tms.insert(tm);
            }
        }
    }
    (n, tms.len())
}

#[test]
fn a_setter_birth_of_many_receivers_is_one_per_program_site() {
    let n = 12;
    let (toks, tms) = events(&solved(&program(n), false));
    assert!(
        toks >= 1 && toks <= 2 && tms <= 2,
        "MouseEvent for {n} receivers: {toks} tokens, {tms} templates"
    );
}

#[test]
fn sabotage_freshroot_births_per_receiver() {
    let n = 12;
    let (toks, tms) = events(&solved(&program(n), true));
    assert!(
        tms >= n,
        "sabotaged: a MouseEvent template per receiver ({n}): {toks} tokens, {tms} templates"
    );
}
