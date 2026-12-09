//! F3: a native body whose work depends on its receiver only through the
//! tokens it holds runs once per (call, function); each receiver token the
//! call runs with is added to that body's receiver node
//! (`Model::native_recv`). Before, `Object.prototype.toString` made a fresh
//! `@@toStringTag` read and String methods on a non-string receiver ran
//! their whole body once per receiver token (nextjs: 524k
//! `tostringtag-read` nodes, 31M points-to entries at 2e9).
//! RED: four call sites over twelve builtin receivers make one
//! `@@toStringTag` read per call and one split body per call, not one per
//! (call, receiver).
//! KEEP: every receiver's own `@@toStringTag` getter still runs, and a
//! String method's ToString(this) still runs each receiver's `toString`.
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

const RECEIVERS: &str =
    "Number, String, Symbol, Boolean, Object, Array, Date, RegExp, Map, Set, Promise, Error";

fn sites(n: usize, body: &str) -> String {
    (0..n)
        .map(|i| format!("function h{i}(x: any) {{ return {body}; }}\nfor (const v of [{RECEIVERS}]) console.log(h{i}(v));"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn f3_red_one_tostringtag_read_per_call() {
    let g = solved(&sites(4, "Object.prototype.toString.call(x)"));
    let n = count_label(&g, "tostringtag-read");
    assert!(n >= 1, "the tag is read: {n}");
    assert!(
        n <= 8,
        "one @@toStringTag read per call, not per (call, receiver): {n}"
    );
}

#[test]
fn f3_red_one_string_body_per_call() {
    let g = solved(&sites(4, "String.prototype.split.call(x, x)"));
    let n = count_label(&g, "split separator");
    assert!(n >= 1, "split runs: {n}");
    assert!(
        n <= 8,
        "one split body per (call, function), not per receiver: {n}"
    );
}

#[test]
fn f3_keep_each_receiver_tag_getter_runs() {
    let src = "function tagA() { return \"A\"; }\nfunction tagB() { return \"B\"; }\n\
        class A { get [Symbol.toStringTag]() { return tagA(); } }\n\
        class B { get [Symbol.toStringTag]() { return tagB(); } }\n\
        function h(x: any) { return Object.prototype.toString.call(x); }\n\
        for (const v of [new A(), new B(), 1, Number]) console.log(h(v));\n";
    assert!(runs(src, "tagA"), "A's tag getter runs");
    assert!(runs(src, "tagB"), "B's tag getter runs");
}

#[test]
fn f3_keep_string_method_tostring_of_each_receiver_runs() {
    let src = "function sA() { return \"a\"; }\nfunction sB() { return \"b\"; }\n\
        class A { toString() { return sA(); } }\n\
        class B { toString() { return sB(); } }\n\
        function h(x: any) { return String.prototype.trim.call(x); }\n\
        for (const v of [new A(), new B(), Number]) console.log(h(v));\n";
    assert!(runs(src, "sA"), "A's toString runs");
    assert!(runs(src, "sB"), "B's toString runs");
}
