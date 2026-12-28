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

fn dead_zone_cells(function: &str) -> usize {
    let body = body(function);
    let seeds = body.iter().filter_map(|s| match s {
        Stmt::PreallocateTdzBoxes(ids) => Some(ids.len()),
        _ => None,
    });
    seeds.sum()
}

/// A closure that a default calls can read a parameter that has no value yet.
#[test]
fn a_parameter_a_running_default_can_read_has_a_dead_zone() {
    for function in [
        "function f(a = (() => b)(), b = 3) { return a; }",
        "function f(a = (() => a)()) { return a; }",
        "function f(a = () => b, c = a(), b = 3) { return c; }",
        "function f(a = (() => r)(), ...r) { return a; }",
        "function f(a = () => b, [c = a()] = [], b = 3) { return c; }",
        "function f(a = () => b, c = +a, b = 3) { return c; }",
        "function f(a = () => b, c = -[a], b = 3) { return c; }",
        "function f(a = () => b, c = ~a, b = 3) { return c; }",
        "function f(a = () => b, c = `${a}`, b = 3) { return c; }",
        "function f(a = () => b, c = a + 1, b = 3) { return c; }",
        "function f(a = () => b, c = delete a.d, b = 3) { return c; }",
    ] {
        assert_eq!(dead_zone_cells(function), 1, "{function}");
    }
}

/// Without code that can call the closure in time, the parameter stays a plain
/// one.
#[test]
fn a_parameter_only_later_code_can_read_has_no_dead_zone() {
    for function in [
        "function f(a = () => b, b = 3) { return a(); }",
        "function f(a = () => c, b = [-1, {}], c = 3) { return a(); }",
        "function f(a = () => c, b = [!a, typeof a, void a, +1, ~1], c = 3) { return a(); }",
        "function f(a = -1, b = 3) { return a + b; }",
        "function f(a, b = (() => a)()) { return b; }",
        "function f(a = [1].map((b) => b), b = 3) { return a; }",
    ] {
        assert_eq!(dead_zone_cells(function), 0, "{function}");
    }
}
