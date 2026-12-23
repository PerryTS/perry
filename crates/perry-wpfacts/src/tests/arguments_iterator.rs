//! An arguments object's own `@@iterator` is `%Array.prototype.values%`
//! (ECMA-262 10.4.4.6 step 7, 10.4.4.7 step 20): `next()` yields its elements.

use super::*;

/// Whether `hit` may run.
fn hits(src: &str, sabotage: Option<&str>) -> bool {
    let src = format!("function hit(...a: any[]): any {{ return 1; }}\n{src}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string),
        max_work: Some(50_000_000),
        ..FactsConfig::default()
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

#[test]
fn an_arguments_objects_iterator_yields_its_elements() {
    let src =
        "function f(a: any) { (arguments as any)[Symbol.iterator]().next().value(); } f(hit);";
    assert!(hits(src, None));
    assert!(!hits(src, Some("argsiterator")), "sabotage");
}
