//! The order of the parameter prologue, in every form of a function.

use crate::ir::Stmt;

fn body(function: &str) -> Vec<Stmt> {
    let mut cache = perry_diagnostics::SourceCache::new();
    let parsed =
        perry_parser::parse_typescript_with_cache(function, "t.ts", &mut cache).expect("parse");
    let module = crate::lower_module(&parsed.module, "t", "t.ts").expect("lower");
    let found = module.functions.into_iter().find(|f| f.name == "f");
    found.expect("the function `f`").body
}

fn is_guard(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::If { .. })
}

#[test]
fn a_default_runs_after_the_patterns_before_it() {
    let body = body("function f([a]: any, e = a) { return e; }");
    let guard = body.iter().rposition(is_guard).expect("a default guard");
    let binding = body
        .iter()
        .position(|s| matches!(s, Stmt::Let { name, .. } if name == "a"))
        .expect("the binding of the pattern");
    assert!(binding < guard, "{body:?}");
}

/// The code that fills a default at the call site expects guard `i` at
/// statement `i`.
#[test]
fn constant_defaults_lead_the_body() {
    let body = body("function f(x = 1, [a]: any = [2], y = 3) { return a + x + y; }");
    assert!(is_guard(&body[0]), "{body:?}");
}
