//! A default constructor passes a packed argument list on spread, and any
//! other parameter as it is.
use crate::{compile_module, CompileOptions};

fn child_constructor(parent: &str) -> String {
    let source = format!(
        "export class Parent {{ v: any; {parent} }}
         export class Child extends Parent {{ again() {{ return new Child(3, 4); }} }}"
    );
    let ast = perry_parser::parse_typescript(&source, "fwd.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "fwd", "fwd.ts").unwrap();
    let census = perry_hir::ProtoCensus {
        relink: true,
        ..Default::default()
    };
    let ir = crate::proto_constants::with_test_census(census, || {
        let options = CompileOptions {
            emit_ir_only: true,
            ..Default::default()
        };
        String::from_utf8(compile_module(&module, options).unwrap()).unwrap()
    });
    let head = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains("__Child_constructor("))
        .unwrap_or_else(|| panic!("no Child constructor in\n{ir}"));
    let start = ir.find(head).unwrap();
    ir[start..start + ir[start..].find("\n}").unwrap()].to_string()
}

#[test]
fn a_packed_list_is_spread() {
    for parent in [
        "constructor(...r: any[]) { this.v = r; }",
        "constructor(a: any, ...r: any[]) { this.v = [a, r]; }",
        "constructor(a: any) { this.v = arguments.length; }",
    ] {
        let ir = child_constructor(parent);
        assert!(ir.contains("@js_array_spread_append("), "{parent}\n{ir}");
        assert!(
            ir.contains("@js_class_super_construct_apply("),
            "{parent}\n{ir}"
        );
    }
}

#[test]
fn plain_parameters_are_passed_on() {
    let ir = child_constructor("constructor(a: any, b: any) { this.v = [a, b]; }");
    assert!(!ir.contains("@js_array_spread_append("), "{ir}");
}
