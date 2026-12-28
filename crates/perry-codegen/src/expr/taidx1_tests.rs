//! TAIDX1: typed-array element updates whose key is not statically a Number
//! (`hist[buf[i]]++`) lower inline. A key that is not a Number misses the inline read and store,
//! and each miss keeps its complete `[[Get]]` / `[[Set]]`.

use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Function, Module as HirModule, Param, Stmt};

const HIST: u32 = 1;
const BUF: u32 = 2;
const I: u32 = 3;
const X: u32 = 4;

fn param(id: u32, name: &str, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

/// `function access(hist: Uint32Array, buf: Uint8Array, i: number, x: any) { return <e> }`
fn compile(e: Expr) -> String {
    let mut hir = HirModule::new("taidx1");
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "access".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(HIST, "hist", Type::Named("Uint32Array".to_string())),
            param(BUF, "buf", Type::Named("Uint8Array".to_string())),
            param(I, "i", Type::Number),
            param(X, "x", Type::Any),
        ],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(e), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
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
    let ir = String::from_utf8(bytes).expect("LLVM IR is UTF-8");
    let start = ir
        .lines()
        .position(|l| l.starts_with("define") && l.contains("access"))
        .expect("access is defined");
    ir.lines()
        .skip(start)
        .take_while(|l| *l != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

fn update(index: Expr) -> Expr {
    Expr::IndexUpdate {
        object: Box::new(Expr::LocalGet(HIST)),
        index: Box::new(index),
        op: BinaryOp::Add,
        prefix: false,
        strict: true,
        byte_offset: 0,
        byte_end: 0,
        element_offset: 0,
    }
}

#[test]
fn an_update_keyed_by_a_byte_read_takes_the_typed_array_update() {
    let ir = compile(update(Expr::Uint8ArrayGet {
        element_offset: 0,
        array: Box::new(Expr::LocalGet(BUF)),
        index: Box::new(Expr::LocalGet(I)),
    }));
    assert!(
        ir.contains("tael.upd.store"),
        "kind-specialised typed-array update arm (R-TA-KIND-UPDATE):\n{ir}"
    );
    assert!(
        !ir.contains("@js_put_value_set_dynamic"),
        "no generic update store:\n{ir}"
    );
}

#[test]
fn an_update_keyed_by_an_any_value_takes_the_typed_array_update() {
    let ir = compile(update(Expr::LocalGet(X)));
    assert!(
        ir.contains("tael.upd.store"),
        "kind-specialised typed-array update arm (R-TA-KIND-UPDATE):\n{ir}"
    );
    assert!(
        !ir.contains("@js_put_value_set_dynamic"),
        "no generic update store:\n{ir}"
    );
}
