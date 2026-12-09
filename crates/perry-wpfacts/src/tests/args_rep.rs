//! Rule R-ARGS-REP: `BindingFacts::args_only` holds for a binding whose
//! every value is an `arguments` object, and for nothing else. It picks the
//! read arm that the object's birth word guards (perry-codegen
//! `expr::index_get::arguments_rep`), so a binding that may hold anything
//! else must not claim it (the arm would only miss, at a cost).

use super::*;

/// The facts of parameter 0 of function `f` in the program `src` (`path`
/// picks strict `.ts` or sloppy `.cts`).
fn param0(src: &str, path: &str, f: &str) -> crate::bindings::BindingFacts {
    let module = perry_parser::parse_typescript(src, path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", path).expect("lowers");
    let mut cfg = FactsConfig::default();
    cfg.max_work.get_or_insert(50_000_000);
    let pf = crate::compute(&[(path.to_string(), &hir)], &cfg);
    let id = hir
        .functions
        .iter()
        .find(|g| g.name == f)
        .unwrap_or_else(|| panic!("function {f}"))
        .params[0]
        .id;
    pf.bindings_for(path)
        .expect("module bindings")
        .locals
        .iter()
        .find(|(l, _)| *l == id)
        .unwrap_or_else(|| panic!("binding of {f}'s parameter"))
        .1
        .clone()
}

const G: &str = "function g(a: any) { return a.length + a[1]; }\n";

fn only(tail: &str, path: &str) -> bool {
    param0(&format!("{G}{tail}"), path, "g").args_only
}

#[test]
fn passed_arguments_only() {
    let tail = "function f(a: any, b: any) { return g(arguments); }
        let s = 0; for (let i = 0; i < 3; i++) { s += f(i, 1); } console.log(s);";
    assert!(only(&format!("export {{}};\n{tail}"), "t.ts"), "strict");
    assert!(only(tail, "t.cts"), "sloppy");
}

#[test]
fn an_array_beside_arguments() {
    let tail = "function f(a: any, b: any) { return g(arguments); }
        console.log(f(1, 2), g([1, 2]));";
    assert!(!only(tail, "t.cts"));
}

#[test]
fn a_number_beside_arguments() {
    let tail = "function f(a: any, b: any) { return g(arguments); }
        console.log(f(1, 2), g(3));";
    assert!(!only(tail, "t.cts"));
}

#[test]
fn reached_by_top() {
    let tail = "function f(a: any, b: any) { return g(arguments); }
        const unknown: any = new Function(process.argv[2])();
        unknown(g); console.log(f(1, 2));";
    assert!(!only(tail, "t.cts"));
}
