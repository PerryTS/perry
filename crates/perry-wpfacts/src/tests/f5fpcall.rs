//! F5: `Function.prototype.call`/`apply` makes one call per (call, maker,
//! argument-list form), whatever the receiver functions: each receiver is
//! a callee of that one made call, held on its target node, and binds its
//! own `this`, parameters and result there (as `bind_via`'s per-call relay
//! does for a program call with several callees). Before, it made one call
//! per (call, receiver token) (nextjs at 2e9: 36.7k roots with up to ~340
//! made calls each, 1.3M made calls).
//! RED: four `f.call` sites over twelve receiver functions make four calls,
//! not 48. KEEP: every receiver still runs with its own parameters (a
//! callee passed as an argument runs), a positional `apply` with targets of
//! different arity binds each one's own parameter count, a spread `apply`
//! reaches every target, and the result of each target reaches the site.
use super::*;

fn solved(src: &str) -> crate::r#gen::Gen<'static> {
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.m.max_work = 50_000_000;
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g
}

fn made(g: &crate::r#gen::Gen<'static>, mk: u8) -> usize {
    g.m.solver_keyed.keys().filter(|k| k.1 == mk).count()
}

/// Whether function `name` is an active body after the whole pipeline.
fn runs(src: &str, name: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == name)
        .expect("fn")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

fn receivers() -> (String, String) {
    let defs = (0..12)
        .map(|i| format!("function r{i}(a: any) {{ return a + {i}; }}"))
        .collect::<Vec<_>>()
        .join("\n");
    let list = (0..12)
        .map(|i| format!("r{i}"))
        .collect::<Vec<_>>()
        .join(", ");
    (defs, list)
}

#[test]
fn f5_red_one_made_call_per_site() {
    let (defs, list) = receivers();
    let sites = (0..4)
        .map(|i| format!("function h{i}(f: any) {{ return f.call(null, {i}); }}\nfor (const v of [{list}]) console.log(h{i}(v));"))
        .collect::<Vec<_>>()
        .join("\n");
    let g = solved(&format!("{defs}\n{sites}\n"));
    let n = made(&g, crate::summary::MK_FN_CALL);
    assert!(n >= 4, "each site makes its call: {n}");
    assert!(
        n <= 4,
        "one made call per site, not per (site, receiver): {n}"
    );
}

#[test]
fn f5_red_one_made_apply_per_site() {
    let (defs, list) = receivers();
    let sites = (0..4)
        .map(|i| format!("function h{i}(f: any, xs: any) {{ return f.apply(null, xs); }}\nfor (const v of [{list}]) console.log(h{i}(v, [{i}]));"))
        .collect::<Vec<_>>()
        .join("\n");
    let g = solved(&format!("{defs}\n{sites}\n"));
    let n = made(&g, crate::summary::MK_FN_APPLY);
    assert!(n >= 4, "each site makes its call: {n}");
    assert!(
        n <= 4,
        "one made call per site (one parameter count), not per receiver: {n}"
    );
}

const KEEP: &str =
    "function gA() { return 1; }\nfunction gB() { return 2; }\nfunction gC() { return 3; }\n\
    function gD() { return 4; }\nfunction gE() { return 5; }\n\
    function one(a: any) { return a(); }\nfunction two(a: any, b: any) { return b(); }\n\
    function sp(...xs: any[]) { return xs[0](); }\n\
    function hc(f: any) { return f.call(null, gA); }\n\
    function ha(f: any) { return f.apply(null, [gB, gC]); }\n\
    function hs(f: any, xs: any) { return f.apply(null, xs); }\n\
    function back() { return gE; }\n\
    function hr(f: any) { return f.call(null)(); }\n\
    for (const v of [one, two]) console.log(hc(v), ha(v));\n\
    for (const v of [one, sp]) console.log(hs(v, [gD]));\n\
    for (const v of [back, sp]) console.log(hr(v));\n";

#[test]
fn f5_keep_each_receiver_binds_its_own_parameters() {
    assert!(runs(KEEP, "one"), "receiver one runs");
    assert!(runs(KEEP, "two"), "receiver two runs");
    assert!(
        runs(KEEP, "gA"),
        "call: the argument reaches one's parameter"
    );
}

#[test]
fn f5_keep_positional_apply_per_arity() {
    assert!(runs(KEEP, "gB"), "one(a) gets argArray[0]");
    assert!(runs(KEEP, "gC"), "two(a, b) gets argArray[1]");
}

#[test]
fn f5_keep_spread_apply_and_result() {
    assert!(runs(KEEP, "gD"), "argArray reaches one and the rest target");
    assert!(runs(KEEP, "gE"), "back's result reaches the call site");
}
