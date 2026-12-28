//! A plain store onto a builtin prototype makes or updates a data property
//! (ECMA-262 10.1.9.2), so it answers no parked accessor query
//! (`__lookupGetter__`, B.2.2.4): it must not run them again. Before, each
//! new key stored on `Object.prototype` cost one visit per query, and each
//! visit walked every key stored so far. The bound is one of work.

/// The solve's work for `stores` named stores onto `Object.prototype` that
/// arrive after `queries` accessor queries were parked.
fn work(stores: usize, queries: usize) -> i64 {
    let mut src =
        String::from("const k: any = process.argv[2];\nconst h0: any = { v: Object.prototype };\n");
    for i in 0..40 {
        src += &format!("const h{}: any = {{ v: h{i}.v }};\n", i + 1);
    }
    for i in 0..queries {
        src +=
            &format!("const o{i}: any = {{ a{i}: 1 }}; console.log(o{i}.__lookupGetter__(k));\n");
    }
    for i in 0..stores {
        src += &format!("h40.v.s{i} = {i};\n");
    }
    let src: &'static str = Box::leak(src.into_boxed_str());
    let ast = Box::leak(Box::new(
        perry_parser::parse_typescript(src, "t.ts").unwrap(),
    ));
    let hir = Box::leak(Box::new(perry_hir::lower_module(ast, "t", "t.ts").unwrap()));
    let mut g = crate::r#gen::Gen::new(vec![("t.ts", &*hir)], false, false);
    g.register_all();
    g.link_exports();
    g.walk_all();
    g.feed_parent_values();
    g.m.summarize_and_replay();
    g.m.solve();
    g.m.work_total() as i64
}

#[test]
fn a_plain_store_runs_no_parked_accessor_query() {
    let (stores, queries) = (80, 200);
    // What the two cost together beyond what each costs alone.
    let both = work(stores, queries) - work(stores, 0) - work(0, queries) + work(0, 0);
    let product = (stores * queries) as i64;
    assert!(both < product / 8, "{both} work for {product} pairs");
}
