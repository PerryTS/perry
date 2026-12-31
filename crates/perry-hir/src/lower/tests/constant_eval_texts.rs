//! A constant `eval` text is read by the parser of run-time texts.

/// Does the program contain an expression that throws a `SyntaxError`?
fn throws(source: &str) -> bool {
    let module = perry_parser::parse_typescript(source, "t.cjs").expect("source parses");
    let hir = super::lower_module(&module, "t", "t.cjs").expect("source lowers");
    let hir = format!("{hir:?}");
    hir.contains("SyntaxError") || hir.contains("syntax_error")
}

#[test]
fn super_is_read_where_the_method_gives_it() {
    let method = |text: &str| throws(&format!("({{ m() {{ return eval({text:?}); }} }}).m();"));
    assert!(!method("super.x"));
    assert!(method("1 +"));
    assert!(!throws(
        "class A { m() { return eval('super.x'); } } new A().m();"
    ));
    assert!(throws("eval('super.x');"));
}
