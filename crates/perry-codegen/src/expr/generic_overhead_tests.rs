//! Pin both the removed generic work and the fallback that remains necessary.

use crate::testing::root_slots::function_slice;
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{CompareOp, Expr, Function, Module, Param, Stmt};

fn param(id: u32, ty: Type) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn probe_ir(params: Vec<Param>, body: Vec<Stmt>) -> String {
    let mut module = Module::new("cost_test");
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: 99,
        name: "sink".into(),
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::Number(0.0)),
    });
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "probe".into(),
        type_params: vec![],
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    let ir = String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                is_entry_module: false,
                ..CompileOptions::default()
            },
        )
        .expect("compile cost probe"),
    )
    .unwrap();
    let mut body = function_slice(&ir, "perry_fn_cost_test__probe").to_string();
    // A declared numeric parameter can introduce a guarded ABI wrapper. The
    // erased-type fallback, not the wrapper's dispatch, owns its root store.
    let generic = "perry_fn_cost_test__probe$generic";
    if ir.contains(&format!("@{generic}(")) {
        body.push_str(function_slice(&ir, generic));
    }
    body
}

fn global_store_ir(value: Expr, ty: Type) -> String {
    probe_ir(
        vec![param(1, ty)],
        vec![
            Stmt::Expr(Expr::LocalSet(99, Box::new(value))),
            Stmt::Return(Some(Expr::LocalGet(99)), 0),
        ],
    )
}

#[test]
fn scalar_global_stores_keep_the_store_without_root_shading() {
    for value in [
        Expr::Number(3.0),
        Expr::Number(-0.0),
        Expr::Number(f64::NAN),
        Expr::Integer(7),
        Expr::Bool(true),
        Expr::Null,
        Expr::Undefined,
        Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Eq,
            left: Box::new(Expr::LocalGet(1)),
            right: Box::new(Expr::Null),
        },
    ] {
        let ir = global_store_ir(value, Type::Any);
        assert!(
            ir.lines().any(|line| line.contains("store double")
                && line.contains("@perry_global_cost_test__99")),
            "store disappeared:\n{ir}"
        );
        assert!(
            !ir.contains("call void @js_write_barrier_root_nanbox("),
            "scalar barrier:\n{ir}"
        );
    }
}

#[test]
fn every_registered_global_store_omits_redundant_root_shading() {
    for ty in [Type::Any, Type::Number] {
        let ir = global_store_ir(Expr::LocalGet(1), ty);
        assert!(
            ir.contains("store double") && ir.contains("@perry_global_cost_test__99"),
            "registered-global store disappeared:\n{ir}"
        );
        assert!(
            !ir.contains("call void @js_write_barrier_root_nanbox("),
            "generated roots are fully rescanned at FinalRootRemark:\n{ir}"
        );
    }
    for value in [
        Expr::String("a heap string longer than SSO".into()),
        Expr::Array(vec![Expr::Number(3.0)], None),
        Expr::BigInt("123".into()),
    ] {
        let ir = global_store_ir(value, Type::Any);
        assert!(
            !ir.contains("call void @js_write_barrier_root_nanbox("),
            "heap-valued registered roots must use the final remark, not per-store shading:\n{ir}"
        );
    }
}

fn capture_store_ir() -> String {
    let mut module = Module::new("capture_cost");
    let mut body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "captured".into(),
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::String("before".into())),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "write".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Closure {
                type_params: Vec::new(),
                byte_offset: 0,
                func_id: 3,
                params: vec![],
                return_type: Type::Any,
                body: vec![Stmt::Expr(Expr::LocalSet(
                    1,
                    Box::new(Expr::String("after".into())),
                ))],
                captures: vec![1],
                mutable_captures: vec![],
                captures_this: false,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: None,
                is_arrow: true,
                is_async: false,
                is_generator: false,
                is_strict: true,
            }),
        },
    ];
    // A lexical for-head takes the existing snapshot-capture path rather
    // than the shared box path. Its closure therefore writes the capture
    // through js_closure_set_capture_bits, the owner this probe exercises.
    let init = body.remove(0);
    body.push(Stmt::Return(Some(Expr::LocalGet(2)), 0));
    let body = vec![Stmt::For {
        init: Some(Box::new(init)),
        condition: Some(Expr::LocalGet(1)),
        update: None,
        body,
    }];
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "capture_probe".into(),
        type_params: vec![],
        params: vec![],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                ..CompileOptions::default()
            },
        )
        .expect("compile capture store"),
    )
    .unwrap()
}

fn one_capture_barrier_owner(ir: &str) -> bool {
    ir.contains("call void @js_closure_set_capture_bits(")
        && !ir.contains("call void @js_write_barrier(")
}

#[test]
fn runtime_capture_setter_is_the_only_barrier_owner() {
    let ir = capture_store_ir();
    assert!(
        one_capture_barrier_owner(&ir),
        "capture setter must own the precise barrier:\n{ir}"
    );
    // A duplicate opaque barrier must turn the same verdict red. The setter
    // call's liveness assertion prevents an empty probe from passing.
    let duplicate = format!("{ir}\ncall void @js_write_barrier(i64 1, i64 2)");
    assert!(!one_capture_barrier_owner(&duplicate));
    let missing = ir.replace(
        "call void @js_closure_set_capture_bits(",
        "call void @removed_setter(",
    );
    assert!(!one_capture_barrier_owner(&missing));
}
