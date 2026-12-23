use super::*;

/// How many methods of `source` are standalone functions (one shared function
/// object) and how many are closures (a new one per evaluation).
fn methods(source: &str) -> (usize, usize) {
    let parsed = perry_parser::parse_typescript(source, "t.ts").unwrap();
    let module = lower_module(&parsed, "t", "t.ts").unwrap();
    let shared = module
        .functions
        .iter()
        .filter(|f| f.name.starts_with("__obj_method_"))
        .count();
    let mut fresh = 0;
    crate::walker::module_for_each_expr(&module, &mut |expr| {
        fresh += usize::from(matches!(expr, Expr::Closure { is_arrow: false, params, .. }
            if params.iter().any(|p| p.name == "mark")));
    });
    (shared, fresh)
}

#[test]
fn a_literal_evaluated_once_shares_its_method() {
    assert_eq!(methods("const o = { m(mark) { return 1; } };"), (1, 0));
}

#[test]
fn every_repeated_evaluation_makes_its_own_method() {
    for source in [
        "function f() { return { m(mark) { return 1; } }; }",
        "const f = () => ({ m(mark) { return 1; } });",
        "for (let i = 0; i < 2; i++) g({ m(mark) { return 1; } });",
        "for (const x of xs) g({ m(mark) { return 1; } });",
        "while (g({ m(mark) { return 1; } })) {}",
        "do h(); while (g({ m(mark) { return 1; } }));",
        "do g({ m(mark) { return 1; } }); while (h());",
        "class C { x = { m(mark) { return 1; } }; }",
    ] {
        let (shared, fresh) = methods(source);
        assert_eq!(shared, 0, "{source}");
        assert!(fresh >= 1, "{source}");
    }
}
