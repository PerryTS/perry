//! `super()` evaluates to the `this` it binds; a `super();` statement reads no
//! value and stays the bare call the passes look for.

use crate::ir::{Expr, Stmt};

fn constructor(body: &str) -> Vec<Stmt> {
    let source =
        format!("class B {{}} export class C extends B {{ constructor(...a) {{ {body} }} }}");
    let ast = perry_parser::parse_typescript(&source, "t.ts").expect("source parses");
    let hir = super::lower_module(&ast, "t", "t.ts").expect("source lowers");
    let class = hir.classes.into_iter().find(|c| c.name == "C");
    let constructor = class.expect("class C").constructor;
    constructor.expect("its constructor").body
}

#[test]
fn a_statement_is_the_bare_call() {
    for (body, spread) in [("super();", false), ("super(...a);", true)] {
        let body = constructor(body);
        assert!(
            body.iter().any(|s| match s {
                Stmt::Expr(Expr::SuperCall(..)) => !spread,
                Stmt::Expr(Expr::SuperCallSpread(_)) => spread,
                _ => false,
            }),
            "{body:?}"
        );
    }
}

/// Minified code: the captures are stored after the leading `super()`.
#[test]
fn a_comma_statement_starts_with_the_bare_call() {
    let body = constructor("super(), this.x = 1;");
    assert!(
        body.iter().any(|s| matches!(
            s,
            Stmt::Expr(Expr::Sequence(steps)) if matches!(steps[0], Expr::SuperCall(..))
        )),
        "{body:?}"
    );
}

#[test]
fn a_value_is_this() {
    let body = constructor("const x = super();");
    assert!(
        body.iter().any(|s| matches!(
            s,
            Stmt::Let { init: Some(Expr::Sequence(steps)), .. }
                if matches!(steps.as_slice(), [Expr::SuperCall(..), Expr::This])
        )),
        "{body:?}"
    );
}
