//! Two scalar-replaced constructions of one class in one body: each copy of the
//! constructor stores its own locals.
use crate::{compile_module, CompileOptions};

fn make_ir(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "sl.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "sl", "sl.ts").unwrap();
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

/// The registers that hold a concatenation, and how many of them are used.
fn concatenations(ir: &str) -> (usize, usize) {
    let results: Vec<&str> = ir
        .lines()
        .filter(|line| line.contains("@js_dynamic_string_or_number_add("))
        .filter_map(|line| line.trim().split(" = ").next())
        .collect();
    let used = results
        .iter()
        .filter(|reg| {
            ir.match_indices(**reg)
                .filter(|(at, _)| !ir[at + reg.len()..].starts_with(|c: char| c.is_ascii_digit()))
                .count()
                > 1
        })
        .count();
    (results.len(), used)
}

#[test]
fn the_second_copy_of_a_constructor_stores_its_string_local() {
    for class in [
        "class T { e: any; constructor(n: any) { const p = 'x' + n; this.e = p; } }",
        "class B { e: any; constructor(n: any) { const p = 'x' + n; this.e = p; } } class T extends B {}",
    ] {
        let ir = make_ir(&format!(
            "{class} export function make(v: any): any {{
               const a = new T(v), b = new T(v); return [a.e, b.e]; }}"
        ));
        assert!(!ir.contains("_constructor("), "not scalar-replaced: {ir}");
        assert_eq!(concatenations(&ir), (2, 2), "{ir}");
    }
}
