//! Rule ONCE and inlining: `const C = make()` holds the one class of the
//! template only while one inlined copy of `make`'s class expression exists.
//! Two copies evaluate the template twice, so no `new` names its class.
use super::*;

fn construct_sites(body: &str) -> usize {
    let src = format!("{{ const make = () => class {{ v = 1; }};\n{body} }}");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    let (methods, functions, fields, classes) = Default::default();
    perry_transform::inline_functions(&mut hir, &methods, &functions, &fields, &classes);
    let mut copies = 0;
    perry_hir::walker::module_for_each_expr(&hir, &mut |e| {
        copies += usize::from(matches!(e, perry_hir::Expr::ClassExprFresh { .. }));
    });
    assert!(copies > 0, "the factory is inlined");
    let pf = compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    pf.bindings[0].new_classes.len()
}

#[test]
fn one_inlined_evaluation_is_the_class() {
    let body = "const A: any = make(); console.log(new A().v);";
    assert_eq!(construct_sites(body), 1);
}

#[test]
fn two_inlined_evaluations_are_two_classes() {
    let body = "const A: any = make(); const B: any = make(); console.log(new A().v, new B().v);";
    assert_eq!(construct_sites(body), 0);
}
