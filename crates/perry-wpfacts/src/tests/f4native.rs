//! F4: a declared native run with a receiver token (`run_native`) runs
//! the effects that use its receiver only through the values its node
//! holds once per (call, entry), on one receiver node to which each
//! receiver token is added (the split `bind_via` makes for program
//! functions); the effects that depend on the token itself (`elems(this)`,
//! a store into the receiver, `bound`, `species`) still run per token.
//! Before, every receiver token ran the whole declaration: a fresh
//! `native-get` per (call, receiver, field step) (nextjs: 1.24M
//! `native-get` nodes holding 108M points-to entries at 2e9).
//! RED: four `Function.prototype.bind` call sites over twelve receivers
//! read `length` and `name` once per call, not once per (call, receiver).
//! KEEP: each receiver's `name` getter still runs; each bound function
//! still calls its own target (`bound`, per token); a per-token store into
//! the receiver's elements (`Array.prototype.fill`) and a callback over
//! each receiver's elements (`Array.prototype.forEach`) still see every
//! receiver.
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

fn count_label(g: &crate::r#gen::Gen<'static>, label: &str) -> usize {
    g.m.labels.iter().filter(|l| **l == label).count()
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

const RECEIVERS: &str = "Number, String, Symbol, Boolean, Object, Array, Date, RegExp, Map, Set, \
    Promise, Error";

#[test]
fn f4_red_one_field_read_per_call() {
    let src = (0..4)
        .map(|i| format!("function h{i}(x: any) {{ return x.bind(null); }}\nfor (const v of [{RECEIVERS}]) console.log(h{i}(v));"))
        .collect::<Vec<_>>()
        .join("\n");
    let g = solved(&src);
    let n = count_label(&g, "native-get");
    assert!(n >= 4, "the fields are read: {n}");
    assert!(
        n <= 16,
        "one read per (call, field step), not per (call, receiver): {n}"
    );
}

#[test]
fn f4_keep_each_receiver_name_getter_runs() {
    let src = "function nA() { return \"A\"; }\nfunction nB() { return \"B\"; }\n\
        class A { static get name() { return nA(); } }\n\
        class B { static get name() { return nB(); } }\n\
        function h(x: any) { return x.bind(null); }\n\
        for (const v of [A, B, Number]) console.log(h(v));\n";
    assert!(runs(src, "nA"), "A's name getter runs");
    assert!(runs(src, "nB"), "B's name getter runs");
}

#[test]
fn f4_keep_per_token_bound_target() {
    let src = "function fA() { return 1; }\nfunction fB() { return 2; }\n\
        function h(x: any) { return x.bind(null); }\n\
        for (const v of [fA, fB]) console.log(h(v)());\n";
    assert!(runs(src, "fA"), "the bound function of fA calls fA");
    assert!(runs(src, "fB"), "the bound function of fB calls fB");
}

#[test]
fn f4_keep_per_token_elems_store() {
    let src = "function fA() { return 1; }\nfunction fB() { return 2; }\n\
        const a: any[] = [0];\nconst o: any = { length: 1 };\n\
        function h(x: any, v: any) { return Array.prototype.fill.call(x, v); }\n\
        h(a, fA); h(o, fB);\nconsole.log(a[0](), o[0]());\n";
    assert!(runs(src, "fA"), "the Array receiver's element is stored");
    assert!(
        runs(src, "fB"),
        "the array-like receiver's element is stored"
    );
}

#[test]
fn f4_keep_per_token_elems_callback() {
    let src = "function fA() { return 1; }\nfunction fB() { return 2; }\n\
        const o: any = { length: 1, 0: fB };\n\
        function h(x: any) { Array.prototype.forEach.call(x, (e: any) => console.log(e())); }\n\
        h([fA]); h(o);\n";
    assert!(
        runs(src, "fA"),
        "the Array receiver's element reaches the callback"
    );
    assert!(
        runs(src, "fB"),
        "the array-like receiver's element reaches the callback"
    );
}
