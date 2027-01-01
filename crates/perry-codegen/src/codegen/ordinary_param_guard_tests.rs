//! #8079 — erased ordinary-parameter annotations may optimize only behind the
//! public runtime guard. Pin the three-symbol contract and the recovered
//! string lowering so a later routing refactor cannot silently seed the
//! generic body or discard the proof-bearing clone.

use crate::{CompileOptions, compile_module};
use perry_hir::types::{ObjectType, PropertyInfo, Type};
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt, TypeAlias, UpdateOp};
use std::collections::HashMap;

fn function_ir<'a>(ir: &'a str, marker: &str) -> &'a str {
    let start = ir
        .match_indices("define ")
        .find(|(index, _)| {
            let line_end = ir[*index..]
                .find('\n')
                .map(|offset| index + offset)
                .unwrap_or(ir.len());
            ir[*index..line_end].contains(marker)
        })
        .map(|(index, _)| index)
        .unwrap_or_else(|| panic!("missing function containing {marker}:\n{ir}"));
    let end = ir[start..]
        .find("\n}")
        .map(|offset| start + offset)
        .expect("function terminator");
    &ir[start..end]
}

fn root_slots(ir: &str) -> usize {
    ir.matches("alloca i64").count() + ir.matches("@js_shadow_slot_bind(").count()
}

#[test]
fn guarded_string_literal_parameter_length_is_numeric_only_in_the_guarded_body() {
    let mut module = Module::new("literal_length_guard_ts");
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 10,
            name: "label".to_string(),
            ty: Type::StringLiteral("abc".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Number,
        body: vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(10)),
                    property: "length".to_string(),
                    byte_offset: 0,
                }),
                right: Box::new(Expr::Integer(1)),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::String("abc".to_string())],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let specialized = function_ir(&ir, "probe$spec_");
    let generic = function_ir(&ir, "probe$generic(");
    assert!(
        specialized.contains("fadd double")
            && !specialized.contains("js_dynamic_string_or_number_add"),
        "the call-site-proven literal parameter must lower `.length` numerically:\n{specialized}"
    );
    assert!(
        generic.contains("call double @js_dynamic_string_or_number_add("),
        "the fallback body must keep generic `+` semantics:\n{generic}"
    );
}

#[test]
fn public_guard_routes_to_proof_clone_and_conservative_fallback() {
    let payload = Type::Object(ObjectType {
        name: Some("Payload".to_string()),
        properties: HashMap::from([(
            "label".to_string(),
            PropertyInfo {
                ty: Type::String,
                optional: false,
                readonly: false,
            },
        )]),
        property_order: Some(vec!["label".to_string()]),
        index_signature: None,
    });
    let render = Function {
        byte_offset: 0,
        id: 1,
        name: "render".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 10,
            name: "payload".to_string(),
            ty: Type::Named("Payload".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::String,
        body: vec![Stmt::Return(
            Some(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(10)),
                    property: "label".to_string(),
                    byte_offset: 0,
                }),
                right: Box::new(Expr::String("!".to_string())),
            }),
            0,
        )],
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    };
    let mut module = Module::new("ordinary_param_guard.ts");
    module.type_aliases.push(TypeAlias {
        id: 1,
        name: "Payload".to_string(),
        type_params: Vec::new(),
        ty: payload.clone(),
        is_exported: false,
    });
    module.functions.push(render);
    // An unknown live value nominates the declaration-guarded plan but cannot
    // provide a call-site proof. It must target the public wrapper.
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Undefined],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));

    // The driver aggregates aliases into CompileOptions before codegen. Mirror
    // that production boundary: Module::type_aliases is retained for HIR
    // metadata, while CrossModuleCtx resolves Named types from this map.
    let mut opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    opts.type_aliases = std::sync::Arc::new([("Payload".to_string(), payload)].into());
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");

    let public = function_ir(&ir, "@perry_fn_ordinary_param_guard_ts__render(");
    let specialized = function_ir(&ir, "$spec_b(");
    let generic = function_ir(&ir, "$generic(");

    // Here the declaration-seeded generic body already lowers `payload.label`
    // exactly like the clone (see the #8033 note below), so the clone consumes
    // nothing the guard establishes. The public entry therefore forwards to
    // the generic body without paying `js_param_type_guard` per call; the
    // guard-kept contract is pinned by
    // `a_class_parameter_is_guarded_by_identity_and_declared_fields`, whose
    // clone and generic body differ.
    assert!(
        !public.contains("call i32 @js_param_type_guard("),
        "{public}"
    );
    assert!(!public.contains("$spec_b("), "{public}");
    assert!(public.contains("$generic("), "{public}");
    assert!(!generic.contains("js_param_type_guard"));
    assert!(!specialized.contains("js_param_type_guard"));
    assert!(
        specialized.contains("call double @js_string_concat_box(")
            || specialized.contains("call i64 @js_value_concat_string(")
            || specialized.contains("call i64 @js_string_concat_value("),
        "the successful clone must consume the guarded string field proof:\n{specialized}"
    );
    assert!(!specialized.contains("js_dynamic_string_or_number_add"));
    // Keep #8033 intact: declaration annotations may still improve ordinary
    // generic lowering. The safety boundary pinned here is that only the
    // successful clone receives entry proofs, while the fallback contains no
    // guard-derived facts or recursive guard call.
}

#[test]
fn mixed_ta_clone_guards_numeric_array_shape_at_the_direct_call() {
    let lr = Param {
        byte_offset: 0,
        id: 10,
        name: "lr".to_string(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let table = Param {
        byte_offset: 0,
        id: 11,
        name: "table".to_string(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let loaded = Expr::IndexGet {
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(10)),
        index: Box::new(Expr::Integer(0)),
    };
    let encipher = Function {
        byte_offset: 0,
        id: 1,
        name: "encipher".to_string(),
        type_params: Vec::new(),
        params: vec![lr, table],
        return_type: Type::Number,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 12,
                name: "value".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(loaded),
            },
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(11)),
                    index: Box::new(Expr::Integer(0)),
                })],
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 13,
                name: "accumulator".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Integer(3)),
            },
            Stmt::Expr(Expr::LocalSet(
                13,
                Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::LocalGet(13)),
                    right: Box::new(Expr::Integer(1)),
                }),
            )),
            Stmt::Expr(Expr::LocalSet(
                12,
                Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::BitXor,
                    left: Box::new(Expr::LocalGet(12)),
                    right: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::BitXor,
                        left: Box::new(Expr::LocalGet(13)),
                        right: Box::new(Expr::IndexGet {
                            element_offset: 0,
                            byte_offset: 0,
                            byte_end: 0,
                            object: Box::new(Expr::LocalGet(11)),
                            index: Box::new(Expr::Integer(0)),
                        }),
                    }),
                }),
            )),
            Stmt::Expr(Expr::IndexSet {
                object: Box::new(Expr::LocalGet(10)),
                index: Box::new(Expr::Integer(0)),
                value: Box::new(Expr::LocalGet(12)),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            }),
            Stmt::Return(Some(Expr::LocalGet(12)), 0),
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
    };
    let mut module = Module::new("number_array_guard.ts");
    module.functions.push(encipher);
    module.init.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "lr".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Array(vec![Expr::Integer(1), Expr::Integer(2)], None)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 21,
            name: "table".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::TypedArrayNew {
                kind: perry_hir::TYPED_ARRAY_KIND_INT32,
                arg: Some(Box::new(Expr::Integer(4))),
            }),
        },
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![Expr::LocalGet(20), Expr::LocalGet(21)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
    ]);

    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let init = function_ir(&ir, "@number_array_guard_ts__init_body(");
    let specialized = function_ir(&ir, "encipher$spec_b_ta4x4(");
    let generic = function_ir(&ir, "@perry_fn_number_array_guard_ts__encipher(");

    assert!(
        init.contains("call i32 @js_param_type_guard("),
        "direct call must validate the inferred array proof:\n{init}"
    );
    assert!(init.contains("encipher$spec_b_ta4x4("), "{init}");
    assert!(init.contains("@perry_fn_number_array_guard_ts__encipher("));
    assert!(!specialized.contains("js_dynamic_bitxor"));
    assert!(
        !specialized.contains("js_number_coerce"),
        "the guarded element must enter a canonical i32 slot before the hot bitwise update:\n{specialized}"
    );
    assert!(generic.contains("js_dynamic_bitxor"));
}

#[test]
fn numeric_by_construction_local_drops_specialized_clone_root() {
    let encipher = Function {
        byte_offset: 0,
        id: 1,
        name: "encipher".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 10,
            name: "table".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Void,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "n".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Undefined),
            },
            Stmt::While {
                condition: Expr::Bool(false),
                body: vec![Stmt::Expr(Expr::LocalSet(
                    11,
                    Box::new(Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(10)),
                        index: Box::new(Expr::Integer(0)),
                    }),
                ))],
            },
            Stmt::Return(None, 0),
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
    };
    let mut module = Module::new("numeric_local_root.ts");
    module.functions.push(encipher);
    module.init.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "table".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::TypedArrayNew {
                kind: perry_hir::TYPED_ARRAY_KIND_INT32,
                arg: Some(Box::new(Expr::Integer(4))),
            }),
        },
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![Expr::LocalGet(20)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
    ]);

    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let specialized = function_ir(&ir, "encipher$spec_ta4x4(");
    let generic = function_ir(&ir, "@perry_fn_numeric_local_root_ts__encipher(");

    assert_eq!(
        root_slots(specialized),
        1,
        "the specialized clone retains its exact owner, while every value of n is non-pointer:\n{specialized}"
    );
    assert_eq!(
        root_slots(generic),
        2,
        "the annotation-agnostic fallback must retain roots for both the receiver and n:\n{generic}"
    );
}

#[test]
fn guarded_typed_array_clone_keeps_prefix_update_indices_native() {
    let read = Function {
        byte_offset: 0,
        id: 1,
        name: "read".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 10,
            name: "table".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Number,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 11,
                name: "i".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Integer(0)),
            },
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 12,
                name: "sum".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Integer(0)),
            },
            Stmt::While {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(11)),
                    right: Box::new(Expr::Integer(2)),
                },
                body: vec![
                    Stmt::Expr(Expr::LocalSet(
                        12,
                        Box::new(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::BitXor,
                            left: Box::new(Expr::LocalGet(12)),
                            right: Box::new(Expr::IndexGet {
                                element_offset: 0,
                                byte_offset: 0,
                                byte_end: 0,
                                object: Box::new(Expr::LocalGet(10)),
                                index: Box::new(Expr::Update {
                                    id: 11,
                                    op: UpdateOp::Increment,
                                    prefix: true,
                                }),
                            }),
                        }),
                    )),
                    Stmt::Expr(Expr::LocalSet(
                        12,
                        Box::new(Expr::Binary {
                            byte_offset: 0,
                            op: BinaryOp::BitXor,
                            left: Box::new(Expr::LocalGet(12)),
                            right: Box::new(Expr::IndexGet {
                                element_offset: 0,
                                byte_offset: 0,
                                byte_end: 0,
                                object: Box::new(Expr::LocalGet(10)),
                                index: Box::new(Expr::Update {
                                    id: 11,
                                    op: UpdateOp::Increment,
                                    prefix: true,
                                }),
                            }),
                        }),
                    )),
                ],
            },
            Stmt::Return(Some(Expr::LocalGet(12)), 0),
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
    };
    let mut module = Module::new("prefix_update_typed_array.ts");
    module.functions.push(read);
    module.init.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 20,
            name: "table".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::TypedArrayNew {
                kind: perry_hir::TYPED_ARRAY_KIND_INT32,
                arg: Some(Box::new(Expr::Integer(4))),
            }),
        },
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::FuncRef(1)),
            args: vec![Expr::LocalGet(20)],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
    ]);

    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let specialized = function_ir(&ir, "read$spec_ta4x4(");

    assert!(
        specialized.contains("load i32"),
        "the guarded descriptor clone must load Int32Array elements natively:\n{specialized}"
    );
    assert!(
        !specialized.contains("js_typed_array_index_get_dynamic")
            && !specialized.contains("js_typed_array_get"),
        "both prefix-update reads must retain their proven element ranges:\n{specialized}"
    );
}

#[test]
fn nonsuspending_async_function_needs_no_direct_call_site_for_its_guarded_clone() {
    // An async body with no `await` runs to completion synchronously, so the
    // entry guard still describes the live arguments when the body reads them.
    // No direct call site is required: the public wrapper is the route.
    //
    // The parameters are PRIMITIVES. `guard_blocked` (see `compile_module`)
    // refuses a descriptor proof for a reference-typed parameter in a body that
    // can reach unknown code, and `lookup.has(...)` is such a reach — the third
    // function below pins exactly that, so this fixture stays a test of the
    // async rule instead of silently becoming a test of the generic path.
    let payload = Type::Object(ObjectType {
        name: Some("Payload".to_string()),
        properties: HashMap::from([(
            "label".to_string(),
            PropertyInfo {
                ty: Type::String,
                optional: false,
                readonly: false,
            },
        )]),
        property_order: Some(vec!["label".to_string()]),
        index_signature: None,
    });
    let map_type = Type::Generic {
        base: "Map".to_string(),
        type_args: vec![Type::String, Type::Number],
    };
    let render = Function {
        byte_offset: 0,
        id: 21,
        name: "renderAsync".to_string(),
        type_params: Vec::new(),
        params: vec![
            Param {
                byte_offset: 0,
                id: 210,
                name: "label".to_string(),
                ty: Type::String,
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            },
            Param {
                byte_offset: 0,
                id: 211,
                name: "weight".to_string(),
                ty: Type::Number,
                default: None,
                decorators: Vec::new(),
                is_rest: false,
                optional: false,
                arguments_object: None,
            },
        ],
        return_type: Type::Boolean,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 212,
                name: "lookup".to_string(),
                ty: map_type,
                mutable: false,
                init: Some(Expr::MapNew),
            },
            Stmt::Expr(Expr::MapSet {
                map: Box::new(Expr::LocalGet(212)),
                key: Box::new(Expr::LocalGet(210)),
                value: Box::new(Expr::LocalGet(211)),
            }),
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(Expr::LocalGet(212)),
                    key: Box::new(Expr::LocalGet(210)),
                }),
                0,
            ),
        ],
        is_async: true,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    };
    let mut module = Module::new("ordinary_param_guard_async.ts");
    module.type_aliases.push(TypeAlias {
        id: 1,
        name: "Payload".to_string(),
        type_params: Vec::new(),
        ty: payload.clone(),
        is_exported: false,
    });
    module.functions.push(render);
    module.functions.push(Function {
        byte_offset: 0,
        id: 22,
        name: "renderAfterAwait".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 220,
            name: "payload".to_string(),
            ty: Type::Named("Payload".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::String,
        body: vec![Stmt::Return(
            Some(Expr::Await(
                Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(220)),
                    property: "label".to_string(),
                    byte_offset: 0,
                }),
                0,
            )),
            0,
        )],
        is_async: true,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    // The discriminating negative for the primitive-parameter choice above: the
    // SAME body shape with a reference-typed parameter gets no clone at all,
    // because a call can reach that object through an alias the caller arranged
    // before entry. If that rule is ever weakened, this row goes red rather
    // than the fixture above silently starting to measure something else.
    module.functions.push(Function {
        byte_offset: 0,
        id: 23,
        name: "renderReferenceParam".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 230,
            name: "payload".to_string(),
            ty: Type::Named("Payload".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Boolean,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 231,
                name: "lookup".to_string(),
                ty: Type::Generic {
                    base: "Map".to_string(),
                    type_args: vec![Type::String, Type::Number],
                },
                mutable: false,
                init: Some(Expr::MapNew),
            },
            Stmt::Return(
                Some(Expr::MapHas {
                    map: Box::new(Expr::LocalGet(231)),
                    key: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(230)),
                        property: "label".to_string(),
                        byte_offset: 0,
                    }),
                }),
                0,
            ),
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
    });

    let mut opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    opts.type_aliases = std::sync::Arc::new([("Payload".to_string(), payload)].into());
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let public = function_ir(&ir, "@perry_fn_ordinary_param_guard_async_ts__renderAsync(");
    // (#8079) Scalar descriptors are decided by the typed-abi leaf guards —
    // same predicate, none of the interpretive validator's per-call cost.
    // The interpretive validator must not appear for a string/number tuple.
    assert!(!public.contains("call i32 @js_param_type_guard("));
    // Both legs are inline predicates now: the String leg tests the two
    // string tags, the Number leg admits plain doubles with one signed compare
    // (int32 boxes are converted on a second tier). No runtime guard call.
    assert!(!public.contains("call i32 @js_typed_string_arg_guard("));
    assert!(
        public.contains(", 32767"),
        "heap string tag test:\n{public}"
    );
    assert!(!public.contains("call i32 @js_typed_f64_arg_guard("));
    assert_eq!(
        public.matches(", 9221401712017801215").count(),
        1,
        "{public}"
    );
    assert!(public.contains("$spec_b_b("));
    assert!(public.contains("$generic("));
    let specialized = function_ir(&ir, "renderAsync$spec_b_b(");
    let generic = function_ir(&ir, "renderAsync$generic(");
    assert!(specialized.contains("@js_map_has_string_key("));
    assert!(!specialized.contains("@js_map_has("));
    assert!(generic.contains("@js_map_has("));
    assert!(!generic.contains("@js_map_has_string_key("));

    let suspended = function_ir(
        &ir,
        "@perry_fn_ordinary_param_guard_async_ts__renderAfterAwait(",
    );
    assert!(!suspended.contains("js_param_type_guard"));
    assert!(!suspended.contains("$spec_"));

    let reference_param = function_ir(
        &ir,
        "@perry_fn_ordinary_param_guard_async_ts__renderReferenceParam(",
    );
    assert!(
        !ir.contains("renderReferenceParam$spec_") && !ir.contains("renderReferenceParam$generic"),
        "a reference parameter in a body that can reach unknown code must not be guarded:\n{ir}"
    );
    assert!(
        !reference_param.contains("js_param_type_guard")
            && reference_param.contains("@js_map_has("),
        "the unguarded body must keep the generic key lowering:\n{reference_param}"
    );
}

#[test]
fn guarded_discriminant_branch_narrows_a_union_parameter_inside_the_clone() {
    // Renamed from `guarded_discriminant_branch_routes_recursive_field_to_clone`.
    // The routing half of that name described a recursive CALL, which
    // `guard_blocked` does not admit for a reference parameter: a call can
    // reach the guarded object through an alias the caller arranged before
    // entry, so a reference-typed parameter cannot keep a descriptor proof
    // across it. The narrowing machinery it was really exercising survives
    // on a call-free body, and the recursive call is kept below as the
    // negative that pins the rule.
    let numeric_node = Type::Object(ObjectType {
        name: None,
        properties: HashMap::from([
            (
                "kind".to_string(),
                PropertyInfo {
                    ty: Type::StringLiteral("num".to_string()),
                    optional: false,
                    readonly: false,
                },
            ),
            (
                "num".to_string(),
                PropertyInfo {
                    ty: Type::Number,
                    optional: false,
                    readonly: false,
                },
            ),
        ]),
        property_order: Some(vec!["kind".to_string(), "num".to_string()]),
        index_signature: None,
    });
    let flat_node = Type::Union(vec![
        numeric_node,
        Type::Object(ObjectType {
            name: None,
            properties: HashMap::from([
                (
                    "kind".to_string(),
                    PropertyInfo {
                        ty: Type::StringLiteral("bin".to_string()),
                        optional: false,
                        readonly: false,
                    },
                ),
                (
                    "left".to_string(),
                    PropertyInfo {
                        ty: Type::Number,
                        optional: false,
                        readonly: false,
                    },
                ),
            ]),
            property_order: Some(vec!["kind".to_string(), "left".to_string()]),
            index_signature: None,
        }),
    ]);
    fn discriminant_let(id: u32, owner: u32) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: "kind".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::PropertyGet {
                byte_end: 0,
                object: Box::new(Expr::LocalGet(owner)),
                property: "kind".to_string(),
                byte_offset: 0,
            }),
        }
    }
    let eval = Function {
        byte_offset: 0,
        id: 31,
        name: "evalNode".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 310,
            name: "node".to_string(),
            ty: Type::Named("FlatNode".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Number,
        body: vec![
            discriminant_let(311, 310),
            // The arm returns, so its complement dominates the statement that
            // follows. This pins the control-flow merge that interpreter-style
            // chains of discriminator checks rely on.
            Stmt::If {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(311)),
                    right: Box::new(Expr::String("num".to_string())),
                },
                then_branch: vec![Stmt::Return(
                    Some(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            object: Box::new(Expr::LocalGet(310)),
                            property: "num".to_string(),
                            byte_offset: 0,
                        }),
                        right: Box::new(Expr::Number(1.0)),
                    }),
                    0,
                )],
                else_branch: None,
            },
            Stmt::Return(Some(Expr::Integer(0)), 0),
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
    };
    // Same union, same discriminant chain, but the "bin" arm recurses. The
    // call is what removes the clone.
    let eval_recursive = Function {
        byte_offset: 0,
        id: 32,
        name: "evalRecursive".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 320,
            name: "node".to_string(),
            ty: Type::Named("FlatNode".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Number,
        body: vec![
            discriminant_let(321, 320),
            Stmt::If {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(321)),
                    right: Box::new(Expr::String("bin".to_string())),
                },
                then_branch: vec![Stmt::Return(
                    Some(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::FuncRef(32)),
                        args: vec![Expr::LocalGet(320)],
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    0,
                )],
                else_branch: None,
            },
            Stmt::Return(Some(Expr::Integer(0)), 0),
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
    };
    let mut module = Module::new("recursive_guard_narrowing.ts");
    module.type_aliases.push(TypeAlias {
        id: 31,
        name: "FlatNode".to_string(),
        type_params: Vec::new(),
        ty: flat_node.clone(),
        is_exported: false,
    });
    module.functions.push(eval);
    module.functions.push(eval_recursive);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(31)),
        args: vec![Expr::Undefined],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));

    let mut opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    opts.type_aliases = std::sync::Arc::new([("FlatNode".to_string(), flat_node)].into());
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");
    let public = function_ir(&ir, "@perry_fn_recursive_guard_narrowing_ts__evalNode(");
    assert!(public.contains("call i32 @js_param_type_guard("));
    assert!(public.contains("evalNode$spec_b("));
    assert!(public.contains("evalNode$generic("));

    let specialized = function_ir(&ir, "evalNode$spec_b(");
    let generic = function_ir(&ir, "evalNode$generic(");
    // Inside the clone the entry guard proved `Node`, so `kind === "num"`
    // narrows the union to its first arm and `node.num` is a proven number:
    // the add lowers to a raw `fadd`. The generic body has no such proof and
    // must keep the dynamic add — that pair is the whole subject.
    assert!(
        specialized.contains("fadd double")
            && !specialized.contains("js_dynamic_string_or_number_add"),
        "the guarded clone should narrow the discriminated union and add raw:\n{specialized}"
    );
    // The generic body keeps the dynamic add. Since #9157 it also carries a
    // guarded `fadd` in a fast arm, so the distinction that matters is not
    // "has no fadd" but "has no PROOF": its add still dispatches dynamically
    // whenever the runtime tag test fails, which the specialized clone above
    // does not even emit.
    assert!(
        generic.contains("call double @js_dynamic_string_or_number_add("),
        "the unproven body must keep the dynamic add:\n{generic}"
    );
    assert!(
        !generic.contains("fadd double") || generic.contains("guarded_add.numeric"),
        "an fadd in the unproven body must be guarded:\n{generic}"
    );

    // The negative that pins the rule: same union, same discriminant chain,
    // one recursive call — and the clone is gone. Without this, weakening
    // `guard_blocked` would go unnoticed here.
    assert!(
        !ir.contains("evalRecursive$spec_") && !ir.contains("evalRecursive$generic"),
        "a reference parameter must not keep a descriptor proof across a call:\n{ir}"
    );
    let recursive = function_ir(
        &ir,
        "@perry_fn_recursive_guard_narrowing_ts__evalRecursive(",
    );
    assert!(
        !recursive.contains("js_param_type_guard"),
        "the recursive walker must stay on the unguarded body:\n{recursive}"
    );
}

/// #8099: a CLASS-typed parameter is guarded exactly like an interface-typed
/// one, and the pair of bodies is the subject.
///
/// The refusal this replaces (`param_guard.rs::build_named`) said compact class
/// instances expose no `keys_array` to validate declared fields against. They
/// do — `object_alloc_class_inline_keys_impl` installs a per-class array built
/// once at module init — so the same by-name field validation that serves
/// interfaces serves classes, plus a `class_chain_reaches` identity check no
/// structural type can satisfy.
///
/// The `Named("Label")` receiver in the clone is what turns the dynamic add
/// into a string concat. Identity WITHOUT the fields was tried first and
/// reverted: with an empty field list the clone came out structurally
/// identical to the `$generic` sibling it routes around (same line count, same
/// call multiset), because a class-annotated receiver already reaches the
/// class-field guard path without any parameter proof. Asserting the two
/// bodies DIFFER is therefore not decoration — it is the only thing that
/// distinguishes this from a clone that costs a guard call and buys nothing.
#[test]
fn a_class_parameter_is_guarded_by_identity_and_declared_fields() {
    let label = perry_hir::Class {
        id: 41,
        name: "Label".to_string(),
        type_params: Vec::new(),
        extends: None,
        extends_name: None,
        native_extends: None,
        extends_expr: None,
        heritage_lexically_shadowed: false,
        fields: vec![
            perry_hir::ClassField {
                byte_offset: 0,
                origin: perry_hir::ClassFieldOrigin::Definition,
                name: "label".to_string(),
                key_expr: None,
                ty: Type::String,
                init: None,
                is_private: false,
                is_readonly: false,
                decorators: Vec::new(),
            },
            perry_hir::ClassField {
                byte_offset: 0,
                origin: perry_hir::ClassFieldOrigin::Definition,
                name: "count".to_string(),
                key_expr: None,
                ty: Type::Number,
                init: None,
                is_private: false,
                is_readonly: false,
                decorators: Vec::new(),
            },
        ],
        constructor: None,
        methods: Vec::new(),
        getters: Vec::new(),
        setters: Vec::new(),
        static_accessor_names: Vec::new(),
        static_accessor_fn_ids: Vec::new(),
        static_fields: Vec::new(),
        static_methods: Vec::new(),
        computed_members: Vec::new(),
        decorators: Vec::new(),
        is_exported: false,
        is_nested: false,
        decl_stmt: None,
        alloc_width_hint: 0,
        specialized_from: None,
        aliases: Vec::new(),
    };
    let render = Function {
        byte_offset: 0,
        id: 42,
        name: "renderLabel".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: 420,
            name: "payload".to_string(),
            ty: Type::Named("Label".to_string()),
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        // `result` is `any` and reassigned, so it carries no proof of its own
        // and the ADD is what the parameter proof has to reach through. A
        // simpler `payload.label + "!"` is measurably vacuous here: the
        // class-field typed-feedback path already resolves that one without
        // any parameter evidence, and the two bodies come out identical.
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 421,
                name: "result".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::PropertyGet {
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(420)),
                    property: "label".to_string(),
                    byte_offset: 0,
                }),
            },
            Stmt::Expr(Expr::LocalSet(
                421,
                Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(Expr::Binary {
                        byte_offset: 0,
                        op: BinaryOp::Add,
                        left: Box::new(Expr::LocalGet(421)),
                        right: Box::new(Expr::String(":".to_string())),
                    }),
                    right: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(420)),
                        property: "count".to_string(),
                        byte_offset: 0,
                    }),
                }),
            )),
            Stmt::Return(Some(Expr::LocalGet(421)), 0),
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
    };
    let mut module = Module::new("class_param_guard.ts");
    module.classes.push(label);
    module.functions.push(render);
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(42)),
        args: vec![Expr::Undefined],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));

    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        disable_constfn_shapes: false,
        unloadable_image: false,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8");

    let public = function_ir(&ir, "@perry_fn_class_param_guard_ts__renderLabel(");
    assert!(public.contains("call i32 @js_param_type_guard("));
    assert!(public.contains("renderLabel$spec_b("));
    assert!(public.contains("renderLabel$generic("));

    // The descriptor must carry a NON-ZERO class id. Codegen emitted a literal
    // zero for every object node before this, which left the runtime's
    // `class_chain_reaches` branch (`param_type_guard.rs`) with no caller at
    // all — the descriptor byte after opcode 11 is that id.
    let descriptor = ir
        .lines()
        .find(|line| line.contains("@perry_param_guard_class_param_guard_ts_42_0 ="))
        .expect("the parameter descriptor must be emitted as rodata");
    assert!(
        !descriptor.contains("\\0B\\00\\00\\00\\00"),
        "the object node's class id must not be zero, or the runtime identity \
         check stays dead:\n{descriptor}"
    );

    let specialized = function_ir(&ir, "renderLabel$spec_b(");
    let generic = function_ir(&ir, "renderLabel$generic(");
    assert!(
        specialized.contains("js_string_concat_value")
            || specialized.contains("js_string_concat_box")
            || specialized.contains("js_get_string_pointer_unified"),
        "the clone must consume the guarded string-field proof:\n{specialized}"
    );
    assert!(
        !specialized.contains("js_dynamic_string_or_number_add"),
        "the clone must not fall back to the dynamic add:\n{specialized}"
    );
    assert!(
        generic.contains("js_dynamic_string_or_number_add"),
        "the unguarded body must keep the dynamic add — if it does not, the \
         clone above is buying nothing and this test is vacuous:\n{generic}"
    );
}

#[test]
fn specialized_typed_parameter_keeps_its_own_owner_root() {
    use perry_hir::{Function, Module, Param};
    crate::temp_root_coverage::under_both_lowerings(|mode| {
        let mut module = Module::new("spec_owner.ts");
        module.functions.push(Function {
            byte_offset: 0,
            id: 10,
            name: "read".into(),
            type_params: vec![],
            params: [1, 2]
                .into_iter()
                .map(|id| Param {
                    byte_offset: 0,
                    id,
                    name: format!("p{id}"),
                    ty: Type::Any,
                    default: None,
                    decorators: vec![],
                    is_rest: false,
                    optional: false,
                    arguments_object: None,
                })
                .collect(),
            return_type: Type::Number,
            body: vec![
                Stmt::Expr(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::GlobalGet(100)),
                    args: vec![],
                    type_args: vec![],
                    byte_offset: 0,
                    callee_text: None,
                }),
                Stmt::Return(
                    Some(Expr::index_get_at(
                        Box::new(Expr::LocalGet(1)),
                        Box::new(Expr::LocalGet(2)),
                        0,
                    )),
                    0,
                ),
            ],
            is_async: false,
            is_generator: false,
            is_strict: true,
            is_exported: false,
            captures: vec![],
            decorators: vec![],
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        });
        module.init = vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 20,
                name: "array".into(),
                ty: Type::Named("Float64Array".into()),
                mutable: false,
                init: Some(Expr::TypedArrayNew {
                    kind: perry_hir::TYPED_ARRAY_KIND_FLOAT64,
                    arg: Some(Box::new(Expr::Integer(64))),
                }),
            },
            Stmt::Expr(Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::FuncRef(10)),
                args: vec![Expr::LocalGet(20), Expr::Integer(0)],
                type_args: vec![],
                byte_offset: 0,
                callee_text: None,
            }),
        ];
        let ir = String::from_utf8(
            crate::compile_module(
                &module,
                crate::CompileOptions {
                    emit_ir_only: true,
                    ..Default::default()
                },
            )
            .unwrap(),
        )
        .unwrap();
        let definition = ir
            .lines()
            .find(|line| line.starts_with("define ") && line.contains("$spec_ta"))
            .unwrap_or_else(|| panic!("{mode}: no specialized entry:\n{ir}"));
        let specialized = ir[ir.find(definition).unwrap()..]
            .split("\n}\n")
            .next()
            .unwrap();
        let marker = specialized
            .lines()
            .find(|line| line.contains("; bytes.spec.owner.root "))
            .unwrap();
        let slot = format!("%{}", marker.split("owner=").nth(1).unwrap().trim());
        let roots = crate::testing::root_slots::bound_slots(specialized);
        assert!(
            roots.contains_key(&slot) || specialized.contains(&format!("{slot} = alloca i64")),
            "{mode}: specialized interior pointer has no callee owner root:\n{specialized}"
        );
        assert!(
            specialized.contains("asm sideeffect"),
            "{mode}: owner not live after call"
        );
        let extent = specialized
            .lines()
            .find(|line| line.contains("; bytes.spec.extent.hoist "))
            .unwrap();
        let length = format!("%{}", extent.split("length=").nth(1).unwrap().trim());
        assert!(
            specialized.contains(&format!("{length} = alloca i32")),
            "{mode}: sealed extent must have a scalar preheader home:\n{specialized}"
        );
        assert!(
            specialized
                .lines()
                .any(|line| line.trim_start().starts_with("store i32 ")
                    && line.ends_with(&format!(", ptr {length}"))),
            "{mode}: actual owner length was not hoisted:\n{specialized}"
        );
    });
}

#[test]
fn dropping_specialized_owner_root_turns_the_invariant_red() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "codegen::ordinary_param_guard_tests::specialized_typed_parameter_keeps_its_own_owner_root",
            "--nocapture",
        ])
        .env("PERRY_B4_SABOTAGE", "spec_owner")
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&child.stdout).contains("running 1 test"));
    assert!(
        !child.status.success(),
        "missing specialized owner root must be detected"
    );
}

#[test]
fn dropping_specialized_extent_hoist_turns_the_invariant_red() {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "codegen::ordinary_param_guard_tests::specialized_typed_parameter_keeps_its_own_owner_root", "--nocapture"])
        .env("PERRY_B4_SABOTAGE", "spec_extent").output().unwrap();
    assert!(String::from_utf8_lossy(&child.stdout).contains("running 1 test"));
    assert!(
        !child.status.success(),
        "loss of the extent hoist must be detected"
    );
}

/// `root_slots` reads the scan spelling of a home and nothing else.
#[test]
fn root_slots_counts_homes_and_shadow_binds_only_param_guard() {
    let ir = "  %a = alloca double\n  %b = alloca i64\n  %c = alloca i32\n  %d = alloca ptr\n  call void @js_shadow_slot_bind(i32 0, ptr %b)\n";
    assert_eq!(root_slots(ir), 2);
    assert_eq!(
        root_slots("  %a = alloca double\n  %c = alloca [6 x i64]\n"),
        0
    );
}
