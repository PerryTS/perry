//! `Expr::IndexSet` with a static string key (`o["k"] ??= v`, `o["k"] += v`
//! reach codegen as `IndexSet`) lowers through the static-key store site
//! (`perry_store_or_put`), as `o.k = v` and `o["k"] = v` do, not the bare
//! `js_put_value_set`.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Param, Stmt};

fn compile(name: &str, is_strict: bool, index: Expr) -> String {
    let mut hir = HirModule::new(name);
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "o".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body: vec![Stmt::Expr(Expr::IndexSet {
            object: Box::new(Expr::LocalGet(1)),
            index: Box::new(index),
            value: Box::new(Expr::Number(80.0)),
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })],
        is_async: false,
        is_generator: false,
        is_strict,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

fn build_body(ir: &str) -> &str {
    let start = ir
        .find("__build(")
        .and_then(|at| ir[..at].rfind("define "))
        .expect("the function is emitted");
    let end = ir[start..].find("\n}\n").map_or(ir.len(), |e| start + e);
    &ir[start..end]
}

#[test]
fn literal_key_index_set_uses_the_static_store_site() {
    for strict in [true, false] {
        let ir = compile(
            "index_set_literal_key",
            strict,
            Expr::String("x-forwarded-port".to_string()),
        );
        let body = build_body(&ir);
        let strict_flag = if strict { "i32 1)" } else { "i32 0)" };
        let site = body
            .lines()
            .find(|l| l.contains("@perry_store_or_put("))
            .unwrap_or_else(|| panic!("the static-key store site is emitted:\n{body}"));
        assert!(
            site.trim_end().ends_with(strict_flag),
            "the site carries the reference's strictness: {site}"
        );
        assert!(
            !body.contains("@js_put_value_set("),
            "no bare [[Set]] call at the site:\n{body}"
        );
    }
}

/// A computed (non-static) key stays on the dynamic entries.
#[test]
fn computed_key_index_set_keeps_the_dynamic_store() {
    let ir = compile(
        "index_set_computed_key",
        true,
        Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            left: Box::new(Expr::String("x-".to_string())),
            right: Box::new(Expr::LocalGet(1)),
        },
    );
    assert!(!build_body(&ir).contains("@perry_store_or_put("));
}
