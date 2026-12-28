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

#[test]
fn an_arrow_calling_super_shares_a_cell() {
    let body = constructor("const f = () => { super(); this.x = 1; }; f(); this.y = 1;");
    let cell = crate::arrow_super_cell(&body).expect("the cell");
    let mut stores = 0;
    let mut receivers = Vec::new();
    crate::tdz_check::for_each_stmts_expr(&body, &mut |e| match e {
        Expr::PropertySet {
            object, property, ..
        } if property == "t" => {
            assert!(matches!(**object, Expr::LocalGet(id) if id == cell));
            stores += 1;
        }
        Expr::PutValueSet { target, key, .. } => {
            let Expr::String(key) = &**key else {
                panic!("{key:?}")
            };
            receivers.push((key.clone(), matches!(**target, Expr::This)));
        }
        _ => {}
    });
    assert_eq!(stores, 1, "{body:?}");
    assert_eq!(
        receivers,
        [("x".to_string(), false), ("y".to_string(), true)]
    );
}

#[test]
fn an_arrow_beside_super_declares_no_shared_cell() {
    let body = constructor("const f = () => this; super(); f();");
    assert_eq!(crate::arrow_super_cell(&body), None);
}
