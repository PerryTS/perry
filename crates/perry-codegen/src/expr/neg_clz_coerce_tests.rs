//! R-I32-NEG-CLZ and R-COERCE-ARM at the IR level.
//!
//! * `-x` read by a ToInt32 operator is `sub i32 0, x` over the operand's
//!   own i32: no double round trip, no `js_dynamic_bitand` arm.
//! * `Math.clz32` of an int32 expression feeds `llvm.ctlz.i32` its i32.
//! * A residual ToNumber of an arithmetic operand calls `js_number_coerce`
//!   only in the cold arm of an inline plain-double test, never on the
//!   merge of a conditional.
//!
//! Sabotage: drop the `Unary { Neg }` arm of `lower_bitwise_operand_i32`
//! and `neg_under_a_bitwise_operator_is_an_i32_sub` goes red; route
//! `emit_residual_coerce` back to a bare call and
//! `residual_coerce_of_a_conditional_is_a_cold_arm` goes red.

use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, Expr, Function, Module, Param, Stmt, UnaryOp};

const A: u32 = 1;
const C: u32 = 3;

fn param(id: u32, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

/// `function f(a, b) { <body> }`, called once from module init, as IR.
fn function_ir(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> String {
    let mut module = Module::new(name);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: params.iter().map(|_| Expr::Undefined).collect(),
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "f".to_string(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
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
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    // `f` and every clone of it (`f$spec_*`, `f$generic`): the public entry
    // of a function with typed parameters only dispatches.
    let bodies: Vec<&str> = ir
        .match_indices("define ")
        .filter(|(index, _)| {
            let line_end = ir[*index..].find('\n').map_or(ir.len(), |o| index + o);
            let header = &ir[*index..line_end];
            header.contains("__f(") || header.contains("__f$")
        })
        .map(|(start, _)| {
            let end = ir[start..].find("\n}").map_or(ir.len(), |o| start + o);
            &ir[start..end]
        })
        .collect();
    assert!(!bodies.is_empty(), "missing function f:\n{ir}");
    bodies.join("\n}\n")
}

fn neg(operand: Expr) -> Expr {
    Expr::Unary {
        op: UnaryOp::Neg,
        operand: Box::new(operand),
    }
}

/// `p | 0`: an int32 whatever `p` is.
fn int32_of(id: u32) -> Expr {
    bin(BinaryOp::BitOr, Expr::LocalGet(id), Expr::Integer(0))
}

/// `(a | 0) & -(a | 0)`, the lowest set bit.
#[test]
fn neg_under_a_bitwise_operator_is_an_i32_sub() {
    let ir = function_ir(
        "neg_bitand",
        vec![param(A, Type::Any)],
        vec![Stmt::Return(
            Some(bin(BinaryOp::BitAnd, int32_of(A), neg(int32_of(A)))),
            0,
        )],
    );
    assert!(
        ir.contains("= sub i32 0, "),
        "`-x` under `&` should negate the operand's i32:\n{ir}"
    );
    assert!(
        !ir.contains("@js_dynamic_bitand("),
        "`x & -x` over int32 operands needs no dynamic arm:\n{ir}"
    );
    assert!(
        !ir.contains("fneg double"),
        "`-x` under `&` should not round-trip through a double:\n{ir}"
    );
}

/// `Math.clz32((a | 0) & -(a | 0))`: the count reads the i32 directly.
#[test]
fn clz32_of_an_int32_expression_takes_its_i32() {
    let ir = function_ir(
        "clz32_lowest",
        vec![param(A, Type::Any)],
        vec![Stmt::Return(
            Some(Expr::MathClz32(Box::new(bin(
                BinaryOp::BitAnd,
                int32_of(A),
                neg(int32_of(A)),
            )))),
            0,
        )],
    );
    assert!(ir.contains("call i32 @llvm.ctlz.i32("), "{ir}");
    assert!(ir.contains("= sub i32 0, "), "{ir}");
    assert!(!ir.contains("fneg double"), "{ir}");
}

/// A bare `-x` keeps its double: `-0` and 2^31 do not fit an i32.
#[test]
fn bare_neg_stays_a_double() {
    let ir = function_ir(
        "neg_value",
        vec![param(A, Type::Any)],
        vec![Stmt::Return(Some(neg(int32_of(A))), 0)],
    );
    assert!(
        !ir.contains("= sub i32 0, "),
        "a materialized `-x` must keep -0 and 2^31:\n{ir}"
    );
}

/// `(c ? "7" : 3) ^ 2`: the string arm needs ToNumber, the Number arm does
/// not; the coerce runs only for a tagged value, in its own block.
#[test]
fn residual_coerce_of_a_conditional_is_a_cold_arm() {
    let ir = function_ir(
        "coerce_arm",
        vec![param(C, Type::Any)],
        vec![Stmt::Return(
            Some(bin(
                BinaryOp::BitXor,
                Expr::Conditional {
                    byte_offset: 0,
                    condition: Box::new(Expr::LocalGet(C)),
                    then_expr: Box::new(Expr::String("7".into())),
                    else_expr: Box::new(Expr::Integer(3)),
                },
                Expr::Integer(2),
            )),
            0,
        )],
    );
    let mut block = "";
    let mut calls = 0;
    for line in ir.lines() {
        if !line.starts_with(' ') && line.contains(':') {
            block = line;
        }
        if line.contains("call double @js_number_coerce(") {
            calls += 1;
            assert!(
                block.starts_with("math.tonum.slow"),
                "js_number_coerce outside its cold arm (block `{block}`):\n{ir}"
            );
        }
    }
    assert!(
        calls > 0,
        "the unproven arm still needs its ToNumber:\n{ir}"
    );
}
