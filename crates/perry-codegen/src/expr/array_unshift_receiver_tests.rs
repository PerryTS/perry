//! `arr.unshift(value)`: the array is read before the argument, held in a root
//! across it, and the head goes back to the variable only while that still
//! holds this array. The write-back of `arr.splice(...)` has the same test.

use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Param, Stmt};

/// `function f(a, b) { a.unshift(<value>); return a; }`
fn unshift_ir(value: Expr) -> String {
    call_ir(Expr::ArrayUnshift {
        array_id: 0,
        value: Box::new(value),
    })
}

/// `function f(a, b) { <call>; return a; }`
fn call_ir(call: Expr) -> String {
    let mut hir = HirModule::new("unshift_receiver_test");
    let param = |id: u32, name: &str, ty: Type| Param {
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(0, "a", Type::Array(Box::new(Type::Number))),
            param(1, "b", Type::Any),
        ],
        return_type: Type::Any,
        body: vec![Stmt::Expr(call), Stmt::Return(Some(Expr::LocalGet(0)), 0)],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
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

/// The definition of the register the builtin call takes as its receiver.
fn receiver_definition(ir: &str) -> &str {
    let call = "@js_array_unshift_f64(i64 ";
    let at = ir
        .find(&format!("call i64 {call}"))
        .expect("a builtin call");
    let register = ir[at..].split_once(call).unwrap().1;
    let register = register.split(',').next().unwrap();
    ir[..at]
        .lines()
        .rev()
        .find(|line| line.trim().starts_with(&format!("{register} = ")))
        .expect("the receiver is defined above its call")
}

#[test]
fn the_runtime_gets_the_whole_receiver_value() {
    for value in [Expr::Number(5.0), Expr::LocalGet(1)] {
        let ir = unshift_ir(value);
        assert!(
            receiver_definition(&ir).contains("bitcast double"),
            "the receiver is not the value itself:\n{ir}"
        );
    }
}

#[test]
fn the_head_goes_back_only_to_a_variable_that_still_holds_the_array() {
    let assign = || Expr::LocalSet(0, Box::new(Expr::LocalGet(1)));
    let splice = Expr::ArraySplice {
        array_id: 0,
        start: Box::new(assign()),
        delete_count: None,
        items: vec![Expr::Number(5.0)],
    };
    for (ir, callee) in [
        (unshift_ir(assign()), "js_array_unshift_f64"),
        (call_ir(splice), "js_array_splice_values"),
    ] {
        let call = ir.find(&format!("call i64 @{callee}(")).unwrap();
        let after = &ir[call..];
        let test = after.find("icmp eq i64").expect("a test after the call");
        let branch = after
            .find("label %fill.writeback")
            .expect("a write-back arm");
        assert!(test < branch, "the write-back is not tested:\n{ir}");
    }
}
