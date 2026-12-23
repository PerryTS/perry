//! A scalar-replaced construction gives a parameter that a closure shares the
//! cell the closure reads.
use crate::{compile_module, CompileOptions};

/// A cell made for a value the body holds. The capture's fallback for an empty
/// slot makes one of a constant.
const CELL: &str = "@js_box_alloc_bits(i64 %";

fn main_ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "sp.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "sp", "sp.ts").unwrap();
    let options = CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, options).unwrap()).unwrap();
    let head = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains("__make("))
        .unwrap_or_else(|| panic!("no make in\n{ir}"));
    let start = ir.find(head).unwrap();
    ir[start..start + ir[start..].find("\n}").unwrap()].to_string()
}

fn cells(params: &str, body: &str, extends: bool, args: &str) -> usize {
    let sub = if extends { "class S extends E {}" } else { "" };
    let class = if extends { "S" } else { "E" };
    let ir = main_ir(&format!(
        "class E {{ e: any; constructor({params}) {{ {body} }} }} {sub}
         export function make(v: any): any {{ const x = new {class}({args}); return x.e; }}"
    ));
    assert!(
        !ir.contains("_constructor("),
        "the construction must be scalar-replaced: {ir}"
    );
    ir.matches(CELL).count()
}

#[test]
fn a_shared_parameter_gets_a_cell() {
    let read = "const m = () => n; this.e = m();";
    for (params, body, extends, args) in [
        ("n = 1", read, false, "v"),
        ("n = 1", read, false, ""),
        ("n = 1", read, true, "v"),
        ("private n = 1", read, false, "v"),
        (
            "n: any",
            "n++; const m = () => n; this.e = m();",
            false,
            "v",
        ),
    ] {
        let context = format!("({params}) {{ {body} }} extends={extends} new({args})");
        assert_eq!(cells(params, body, extends, args), 1, "{context}");
    }
}

#[test]
fn a_parameter_no_closure_changes_gets_none() {
    assert_eq!(cells("n: any", "this.e = n;", false, "v"), 0);
}

/// A closure body names only the ids its own source refers to as cells.
#[test]
fn a_shared_parameter_gets_a_cell_in_a_closure_body() {
    let source = "class E { e: any; constructor(n = 1) { const m = () => n; this.e = m(); } }
         export const make = (v: any): any => { const x = new E(v); return x.e; };";
    let ast = perry_parser::parse_typescript(source, "sp.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "sp", "sp.ts").unwrap();
    let options = CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, options).unwrap()).unwrap();
    let cells: usize = ir
        .split("\ndefine ")
        .filter(|f| f.lines().next().unwrap().contains("perry_closure_sp"))
        .map(|f| f.matches(CELL).count())
        .sum();
    assert_eq!(cells, 1, "{ir}");
}
