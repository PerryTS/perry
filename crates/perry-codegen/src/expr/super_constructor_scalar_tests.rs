//! A non-escaping `new` of a derived class is scalar-replaced only while its
//! whole heritage chain is proven unrelinked: the inlined construction runs
//! the named parents, and GetSuperConstructor (ECMA-262 13.3.7.2) reads the
//! live [[Prototype]] of the active function.
use crate::{compile_module, CompileOptions};

const SOURCE: &str = "
class A { x: any = { zz: 1 }; }
class B extends A {}
class D extends B {}
export function go(): string { const b: any = new D(); return typeof b.x; }
";

fn ir(census: perry_hir::ProtoCensus) -> String {
    let ast = perry_parser::parse_typescript(SOURCE, "rtu8_sr.ts").unwrap();
    let module = perry_hir::lower_module(&ast, "rtu8_sr", "rtu8_sr.ts").unwrap();
    crate::proto_constants::with_test_census(census, || {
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
    })
}

fn go_body(ir: &str) -> &str {
    let head = ir
        .lines()
        .find(|line| line.starts_with("define ") && line.contains("__go("))
        .expect("go body");
    let start = ir.find(head).unwrap();
    &ir[start..start + ir[start..].find("\n}").unwrap()]
}

/// Constructions that leave the inlined chain: the checked edge guard, the
/// live super construct, or a standalone constructor entry.
fn constructs_through_edges(body: &str) -> bool {
    body.contains("super.checked.")
        || body.contains("construct_site(")
        || body.contains("_constructor(")
}

#[test]
fn an_unrelinked_chain_keeps_the_scalar_replaced_construction() {
    let ir = ir(perry_hir::ProtoCensus::default());
    let body = go_body(&ir);
    assert!(!constructs_through_edges(body), "{body}");
}

#[test]
fn a_relinkable_chain_constructs_through_the_live_edges() {
    let ir = ir(perry_hir::ProtoCensus {
        relink: true,
        ..Default::default()
    });
    let body = go_body(&ir);
    assert!(constructs_through_edges(body), "{body}");
}
