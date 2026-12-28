//! A `Uint8Array` argument reaches its callee as a `TaPtr`, like every other
//! numeric typed-array kind.
//!
//! `new Uint8Array(n)` lowers to `Expr::Uint8ArrayNew`, not
//! `Expr::TypedArrayNew`, so the call-site pre-pass never proved its binding:
//! the callee kept the boxed ABI and `s = s + a[i]` went through
//! `js_dynamic_string_or_number_add` on every iteration. The runtime object is
//! the same non-view byte store either way (`GC_TYPE_BUFFER_UINT8ARRAY`).

use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt};

const ARR: u32 = 10;
const I: u32 = 11;
const S: u32 = 12;
const V: u32 = 13;
const TABLE: u32 = 20;

fn local(id: u32, name: &str) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Integer(0)),
    }
}

fn add(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn bit_and(left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::BitAnd,
        left: Box::new(left),
        right: Box::new(right),
    }
}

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

/// The `while (i < 1024) { <body>; i = i + 1; }` skeleton every case shares.
fn count_body(body: Vec<Stmt>) -> Vec<Stmt> {
    let mut stmts = vec![local(I, "i")];
    let mut loop_body = body;
    loop_body.push(Stmt::Expr(Expr::LocalSet(
        I,
        Box::new(add(Expr::LocalGet(I), Expr::Integer(1))),
    )));
    stmts.push(Stmt::While {
        condition: Expr::Compare {
            byte_offset: 0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(I)),
            right: Box::new(Expr::Integer(1024)),
        },
        body: loop_body,
    });
    stmts
}

/// `function sum(a: Uint8Array) { let i = 0; let s = 0; while (i < 1024) { s = s + a[i]; i = i + 1; } return s; }`
fn sum_function() -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "sum".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: ARR,
            name: "a".to_string(),
            ty: Type::Named("Uint8Array".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Number,
        body: vec![
            local(I, "i"),
            local(S, "s"),
            Stmt::While {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(I)),
                    right: Box::new(Expr::Integer(1024)),
                },
                body: vec![
                    Stmt::Expr(Expr::LocalSet(
                        S,
                        Box::new(add(
                            Expr::LocalGet(S),
                            Expr::Uint8ArrayGet {
                                element_offset: 0,
                                array: Box::new(Expr::LocalGet(ARR)),
                                index: Box::new(Expr::LocalGet(I)),
                            },
                        )),
                    )),
                    Stmt::Expr(Expr::LocalSet(
                        I,
                        Box::new(add(Expr::LocalGet(I), Expr::Integer(1))),
                    )),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(S)), 0),
        ],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

/// Compile `const table = new Uint8Array(<length>); f(table);` and return the
/// body of the function whose `define` line contains `marker`.
fn specialized_clone_ir(
    file: &str,
    length: Expr,
    function: Function,
    extra_args: Vec<Expr>,
    marker: &str,
) -> String {
    let callee = function.id;
    let mut module = Module::new(file);
    module.functions.push(function);
    module.init.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: TABLE,
            name: "table".to_string(),
            ty: Type::Named("Uint8Array".to_string()),
            mutable: false,
            init: Some(Expr::Uint8ArrayNew(Some(Box::new(length)))),
        },
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(callee)),
            args: std::iter::once(Expr::LocalGet(TABLE))
                .chain(extra_args)
                .collect(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
    ]);
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let start = ir
        .lines()
        .position(|line| line.starts_with("define ") && line.contains(marker))
        .unwrap_or_else(|| panic!("missing specialized clone {marker}:\n{ir}"));
    ir.lines()
        .skip(start)
        .take_while(|line| *line != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

fn assert_reads_are_raw_bytes_into_a_double(clone: &str) {
    assert!(
        !clone.contains("js_dynamic_string_or_number_add"),
        "`s = s + a[i]` over a Uint8Array TaPtr is a Number by construction; \
         the add must not keep a dynamic arm:\n{clone}"
    );
    for helper in [
        "js_typed_array_index_get_dynamic",
        "js_uint8array_index_get_value",
    ] {
        assert!(
            !clone.contains(helper),
            "a TaPtr read is a bounds-checked load off the hoisted data \
             pointer, with no receiver guard and no `{helper}` arm:\n{clone}"
        );
    }
    assert!(
        clone.contains("load i8"),
        "the element read must be a raw byte load:\n{clone}"
    );
    assert!(
        clone.contains("alloca double"),
        "the accumulator must live in a raw double slot:\n{clone}"
    );
}

#[test]
fn uint8array_with_non_literal_length_reaches_the_ta_ptr_clone() {
    // `new Uint8Array(1 << 20)`
    let clone = specialized_clone_ir(
        "u8_shift_length.ts",
        shift_1_20(),
        sum_function(),
        Vec::new(),
        "sum$spec_ta1(",
    );
    assert_reads_are_raw_bytes_into_a_double(&clone);
}

#[test]
fn uint8array_with_literal_length_reaches_the_ta_ptr_clone() {
    // `new Uint8Array(1048576)`
    let clone = specialized_clone_ir(
        "u8_literal_length.ts",
        Expr::Integer(1 << 20),
        sum_function(),
        Vec::new(),
        "sum$spec_ta1x1048576(",
    );
    assert_reads_are_raw_bytes_into_a_double(&clone);
}

/// `new Uint8Array(1 << 20)`: a computed length, so the clone carries no `xN`.
fn shift_1_20() -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Shl,
        left: Box::new(Expr::Integer(1)),
        right: Box::new(Expr::Integer(20)),
    }
}

/// `function paint(a: Uint8Array) { let i = 0; while (i < 1024) { a[i] = i & 255; i = i + 1; } }`
fn paint_function() -> Function {
    Function {
        byte_offset: 0,
        id: 2,
        name: "paint".to_string(),
        type_params: Vec::new(),
        params: vec![param(ARR, "a", Type::Named("Uint8Array".to_string()))],
        return_type: Type::Void,
        body: count_body(vec![Stmt::Expr(Expr::Uint8ArraySet {
            element_offset: 0,
            array: Box::new(Expr::LocalGet(ARR)),
            index: Box::new(Expr::LocalGet(I)),
            value: Box::new(bit_and(Expr::LocalGet(I), Expr::Integer(255))),
        })]),
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

/// `function fill(a: Uint8Array, v: number) { let i = 0; while (i < 1024) { a[i] = v + i; i = i + 1; } }`
fn fill_from_param_function() -> Function {
    Function {
        byte_offset: 0,
        id: 3,
        name: "fill".to_string(),
        type_params: Vec::new(),
        params: vec![
            param(ARR, "a", Type::Named("Uint8Array".to_string())),
            param(V, "v", Type::Number),
        ],
        return_type: Type::Void,
        body: count_body(vec![Stmt::Expr(Expr::Uint8ArraySet {
            element_offset: 0,
            array: Box::new(Expr::LocalGet(ARR)),
            index: Box::new(Expr::LocalGet(I)),
            value: Box::new(add(Expr::LocalGet(V), Expr::LocalGet(I))),
        })]),
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn assert_store_is_inline(clone: &str) {
    for helper in ["js_uint8array_set", "js_typed_array_index_set_dynamic"] {
        assert!(
            !clone.contains(helper),
            "a `TaPtr` byte store is a bounds-checked store off the hoisted \
             data pointer, with no `{helper}` arm:\n{clone}"
        );
    }
    assert!(
        !clone.contains("u8c.set"),
        "the proven-view store needs no per-store receiver guard:\n{clone}"
    );
    assert!(
        clone.contains("store i8"),
        "the element write must be a raw byte store:\n{clone}"
    );
}

#[test]
fn uint8array_ta_ptr_store_of_a_proven_integer_is_inline() {
    // `a[i] = i & 255`: an exact-i32 value, so ToUint8 is the low byte and the
    // store is one bounds compare plus `store i8`.
    let clone = specialized_clone_ir(
        "u8_store_proven_value.ts",
        shift_1_20(),
        paint_function(),
        Vec::new(),
        "paint$spec_ta1",
    );
    assert_store_is_inline(&clone);
}

#[test]
fn uint8array_ta_ptr_store_of_an_unproven_value_keeps_the_guard() {
    // `a[i] = v + i` with `v` an unproven Number: ToUint8 must stay with the
    // runtime path, so the receiver guard and `js_uint8array_set` survive.
    let clone = specialized_clone_ir(
        "u8_store_unproven_value.ts",
        shift_1_20(),
        fill_from_param_function(),
        // A non-integral second argument keeps `v` a plain Number inside the
        // body, so `v + i` stays unproven.
        vec![Expr::Number(1.5)],
        "fill$spec_ta1",
    );
    assert!(
        clone.contains("u8c.set.slow") && clone.contains("js_uint8array_set"),
        "an unproven store value must keep the guarded store and its slow arm:\n{clone}"
    );
}
