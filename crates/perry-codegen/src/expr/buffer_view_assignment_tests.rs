//! A buffer view reads its data pointer and length from frame slots
//! (`expr/buffer_views.rs`). A declaration fills them in front of every read
//! in its scope; an assignment does not, so it must not start a view.
use crate::testing::root_slots::function_slice;
use crate::{compile_module, CompileOptions};
use perry_hir::{types::Type, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp};

const V: u32 = 10;
const I: u32 = 11;
const S: u32 = 12;

fn u8_type() -> Type {
    Type::Named("Uint8Array".into())
}

fn declare(id: u32, ty: Type, mutable: bool, init: Option<Expr>) -> Stmt {
    Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id,
        name: format!("b{id}"),
        ty,
        mutable,
        init,
    }
}

fn fresh() -> Expr {
    Expr::Uint8ArrayNew(Some(Box::new(Expr::Integer(16))))
}

/// `for (let i = 0; i < 16; i++) s = v[i];`
fn read_loop() -> Stmt {
    Stmt::For {
        init: Some(Box::new(declare(
            I,
            Type::Number,
            true,
            Some(Expr::Integer(0)),
        ))),
        condition: Some(Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(I)),
            right: Box::new(Expr::Integer(16)),
        }),
        update: Some(Expr::Update {
            id: I,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        body: vec![Stmt::Expr(Expr::LocalSet(
            S,
            Box::new(Expr::Uint8ArrayGet {
                array: Box::new(Expr::LocalGet(V)),
                index: Box::new(Expr::LocalGet(I)),
                element_offset: 0,
            }),
        ))],
    }
}

/// The IR of `witness(p)` with `body`, a read loop and `return s`.
fn witness(mut body: Vec<Stmt>) -> String {
    body.insert(0, declare(S, Type::Any, true, Some(Expr::Integer(0))));
    body.push(read_loop());
    body.push(Stmt::Return(Some(Expr::LocalGet(S)), 0));
    let mut module = Module::new("assigned_view");
    module.functions = vec![Function {
        byte_offset: 0,
        id: 1,
        name: "witness".into(),
        type_params: vec![],
        params: vec![Param {
            byte_offset: 0,
            id: 1,
            name: "p".into(),
            ty: Type::Any,
            default: None,
            decorators: vec![],
            is_rest: false,
            arguments_object: None,
        }],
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
    }];
    let ir = compile_module(
        &module,
        CompileOptions {
            emit_ir_only: true,
            ..Default::default()
        },
    )
    .unwrap();
    function_slice(
        &String::from_utf8(ir).unwrap(),
        "perry_fn_assigned_view__witness",
    )
    .to_string()
}

const VIEW: &str = "@js_native_buffer_data_ptr(";

#[test]
fn a_declaration_starts_a_view() {
    let ir = witness(vec![declare(V, u8_type(), false, Some(fresh()))]);
    assert!(ir.contains(VIEW), "{ir}");
}

#[test]
fn an_assignment_in_a_branch_starts_no_view() {
    let ir = witness(vec![
        declare(V, u8_type(), true, None),
        Stmt::If {
            condition: Expr::LocalGet(1),
            then_branch: vec![Stmt::Expr(Expr::LocalSet(V, Box::new(fresh())))],
            else_branch: None,
        },
    ]);
    assert!(ir.contains("@js_uint8array_alloc("), "{ir}");
    assert!(!ir.contains(VIEW), "{ir}");
}

#[test]
fn a_straight_line_assignment_starts_no_view() {
    let ir = witness(vec![
        declare(V, u8_type(), true, None),
        Stmt::Expr(Expr::LocalSet(V, Box::new(fresh()))),
    ]);
    assert!(ir.contains("@js_uint8array_alloc("), "{ir}");
    assert!(!ir.contains(VIEW), "{ir}");
}

/// The shape top-level `await` lowering gives `const v = ...; await x; read(v)`:
/// one call assigns `v`, a later call reads it and never passed the assignment.
#[test]
fn an_assignment_in_one_state_gives_the_next_call_no_view() {
    let ir = witness(vec![
        declare(V, u8_type(), true, None),
        Stmt::If {
            condition: Expr::LocalGet(1),
            then_branch: vec![Stmt::Expr(Expr::LocalSet(V, Box::new(fresh())))],
            else_branch: Some(vec![read_loop(), Stmt::Return(Some(Expr::LocalGet(S)), 0)]),
        },
    ]);
    assert!(ir.contains("@js_uint8array_alloc("), "{ir}");
    assert!(!ir.contains(VIEW), "{ir}");
}
