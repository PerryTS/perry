//! A construction inlined while another one is being scalar-replaced has its
//! own heap `this`: its field definitions are stored on that instance, not
//! looked up among the outer binding's field slots.
use crate::{compile_module, CompileOptions};

fn go_body(source: &str) -> String {
    let ast = perry_parser::parse_typescript(source, "nested_new.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "nested_new", "nested_new.ts").unwrap();
    let ir = crate::proto_constants::with_test_census(perry_hir::ProtoCensus::default(), || {
        String::from_utf8(
            compile_module(
                &module,
                CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .unwrap()
    });
    let head = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains("__go("))
        .expect("go body");
    let start = ir.find(head).unwrap();
    ir[start..start + ir[start..].find("\n}").unwrap()].to_string()
}

/// Does the body hand the field value 7.25 to a store or a definition?
fn writes_the_value(body: &str) -> bool {
    body.contains("double 7.25") || body.contains("double 0x401D000000000000")
}

#[test]
fn a_field_initializer_construction_keeps_its_own_definitions() {
    let body = go_body(
        "class P { v = 7.25; }
class H { f: any = new P(); }
export function go(): any { const h = new H(); return h.f.v; }
",
    );
    assert!(writes_the_value(&body), "{body}");
}

#[test]
fn a_constructor_body_construction_keeps_its_own_definitions() {
    let body = go_body(
        "class P { v = 7.25; }
class H { f: any; constructor() { this.f = new P(); } }
export function go(): any { const h = new H(); return h.f.v; }
",
    );
    assert!(writes_the_value(&body), "{body}");
}
