//! GETV1: what [[Get]] of a key reads on a token with that token as the
//! receiver is one node per (token, key) (`Model::member_value`), shared by
//! every method call that reads it; before, every call made its own node
//! holding the same set (nextjs: 835k `builtin-function-read` nodes, 56M
//! points-to entries at 5e8).
//! RED: eight method call sites of one key over twelve builtin functions
//! make one member node per (receiver, key), not per (site, receiver).
//! KEEP: each site's call still runs the member it reads with its own
//! receiver: a program method installed on a builtin function runs.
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

fn sites(n: usize) -> String {
    (0..n)
        .map(|i| format!("function h{i}(x: any) {{ return x.toString(); }}\nfor (const v of [{RECEIVERS}]) console.log(h{i}(v));"))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn getv1_red_one_member_node_per_receiver_and_key() {
    let n = count_label(&solved(&sites(8)), "builtin-function-read");
    assert!(n >= 1, "the members are read: {n}");
    assert!(
        n <= 12,
        "one node per (receiver, key), not one per (site, receiver): {n}"
    );
}

#[test]
fn getv1_keep_program_member_on_builtin_runs() {
    let src = format!(
        "function mine() {{ return 1; }}\n(Number as any).toString = mine;\n{}\n",
        sites(3)
    );
    assert!(runs(&src, "mine"), "the program's own member runs");
}
