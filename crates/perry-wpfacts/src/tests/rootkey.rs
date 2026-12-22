//! ROOTKEY: a native's call made while it runs for a program call is keyed
//! under that program call (`Model::chain_call`). A native runs once per
//! (call, function, receiver token), so a call per run was one per receiver
//! token, each with its own callee fan-out under a new root (nextjs: 318k
//! made calls at `sym_call` for ~20k program call x position keys).
//! RED: a generic string helper reached with many receiver kinds makes
//! fewer than one call per added receiver. KEEP: the
//! `@@split` method and the `replace` callback still run from every site.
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

/// The generic helper, reached with `n` receivers: a String object per site.
fn helper(n: usize) -> String {
    let recv: Vec<String> = (0..n).map(|i| format!("new String(\"s{i}\")")).collect();
    format!(
        r#"function splitter(s: any) {{ return [s]; }}
function cb(m: any) {{ return m; }}
const p: any = {{ [Symbol.split]: splitter }};
function c(x: any) {{
  const a = x.split(p);
  const b = x.replace("a", cb);
  return a.length + b;
}}
for (const v of [{}]) console.log(c(v));
"#,
        recv.join(", ")
    )
}

/// The calls the solver made (beyond the program's own).
fn made_calls(src: &str) -> usize {
    let g = solved(src);
    g.m.calls.len() - g.m.sum.n_prog
}

#[test]
fn rootkey_red_calls_do_not_grow_with_receivers() {
    let few = made_calls(&helper(2));
    let many = made_calls(&helper(12));
    // Before: a made call per run (per receiver token): 34 -> 89.
    assert!(
        many < few + 10,
        "ten more receivers of the same program calls make fewer than one call each: {few} -> {many}"
    );
}

#[test]
fn rootkey_keep_split_method_and_replace_callback_run() {
    let src = helper(12);
    assert!(runs(&src, "splitter"), "the @@split method runs");
    assert!(runs(&src, "cb"), "the replace callback runs");
}

#[test]
fn typed_store_reaches_a_proxy_above_the_concrete_prototype() {
    let source = r#"
        const a = new Uint16Array(8);
        function trap(t: any, k: any, v: any, r: any) { return true; }
        const proxy = new Proxy({}, { set: trap });
        Object.setPrototypeOf(Uint16Array.prototype, proxy);
    "#;
    assert!(runs(&format!("{source} a['mark'] = 4;"), "trap"));
    assert!(!runs(&format!("{source} a[1] = 4;"), "trap"));
}
