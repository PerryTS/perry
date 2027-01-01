//! Compiler-private box access is emitted only for an exact direct arrow
//! literal; the public closure body and indirect closure values stay checked.

use crate::{CompileOptions, compile_module};
use perry_hir::types::{FunctionType, Type};
use perry_hir::{BinaryOp, Expr, Function, Module, ModuleInitKind, Param, Stmt, UpdateOp};
use std::collections::{HashMap, HashSet};

use super::closure_collect::{select_trusted_box_closures, select_versioned_loop_callbacks};

const COUNT: u32 = 10;
const CALLBACK: u32 = 20;
const CALLBACK_FUNC: u32 = 99;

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

fn callback_type() -> Type {
    Type::Function(FunctionType {
        params: Vec::new(),
        return_type: Box::new(Type::Void),
        is_async: false,
        is_generator: false,
    })
}

fn consume_function() -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "consume".to_string(),
        type_params: Vec::new(),
        params: vec![param(2, "callback", callback_type())],
        return_type: Type::Void,
        body: Vec::new(),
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

fn outer_function(direct_literal: bool) -> Function {
    let mut body = vec![Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: COUNT,
        name: "count".to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Integer(0)),
    }];
    let call_arg = if direct_literal {
        callback()
    } else {
        body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: CALLBACK,
            name: "callback".to_string(),
            ty: callback_type(),
            mutable: false,
            init: Some(callback()),
        });
        Expr::LocalGet(CALLBACK)
    };
    body.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![call_arg],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    Function {
        byte_offset: 0,
        id: 3,
        name: "outer".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Void,
        body,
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

fn callback() -> Expr {
    callback_with(CALLBACK_FUNC, Vec::new(), callback_body())
}

fn callback_body() -> Vec<Stmt> {
    vec![Stmt::Expr(Expr::Update {
        id: COUNT,
        op: UpdateOp::Increment,
        prefix: false,
    })]
}

fn callback_with(func_id: u32, params: Vec<Param>, body: Vec<Stmt>) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params,
        return_type: Type::Void,
        body,
        captures: vec![COUNT],
        mutable_captures: vec![COUNT],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: true,
    }
}

fn versioned_callback(func_id: u32) -> Expr {
    const ENTITY: u32 = 29;
    const POS: u32 = 30;
    const VEL: u32 = 31;
    let property = |id, name: &str| Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::LocalGet(id)),
        property: name.to_string(),
        byte_offset: 0,
    };
    callback_with(
        func_id,
        vec![
            param(ENTITY, "entity", Type::Any),
            param(POS, "pos", Type::Any),
            param(VEL, "vel", Type::Any),
        ],
        vec![Stmt::Expr(Expr::LocalSet(
            COUNT,
            Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::LocalGet(COUNT)),
                right: Box::new(Expr::Binary {
                    byte_offset: 0,
                    op: BinaryOp::Add,
                    left: Box::new(property(POS, "x")),
                    right: Box::new(property(VEL, "vx")),
                }),
            }),
        ))],
    )
}

fn versioned_update_callback(func_id: u32, op: UpdateOp, prefix: bool) -> Expr {
    callback_with(
        func_id,
        vec![
            param(29, "entity", Type::Any),
            param(30, "pos", Type::Any),
            param(31, "vel", Type::Any),
        ],
        vec![Stmt::Expr(Expr::Update {
            id: COUNT,
            op,
            prefix,
        })],
    )
}

fn select(closures: Vec<(u32, Expr)>, direct: impl IntoIterator<Item = u32>) -> HashSet<u32> {
    select_trusted_box_closures(
        &closures,
        &direct.into_iter().collect(),
        &HashSet::from([COUNT]),
        &HashMap::new(),
        &HashSet::new(),
        &crate::scope_env::ScopeMap::default(),
    )
    .into_keys()
    .collect()
}

fn emit(direct_literal: bool) -> String {
    emit_with_tdz(direct_literal, false)
}

#[test]
fn escaped_boxed_closure_birth_uses_rooted_bulk_initializer() {
    for tdz in [false, true] {
        let ir = emit_with_tdz(false, tdz);
        let outer = function_body(&ir, "perry_fn_trusted_box_callback_ts__outer");
        assert!(outer.contains("@js_closure_alloc_small"), "{outer}");
        assert!(
            !outer.contains("@js_closure_set_box_capture_ptr"),
            "{outer}"
        );
    }
}

fn emit_with_tdz(direct_literal: bool, tdz: bool) -> String {
    let mut module = Module::new("trusted_box_callback.ts");
    module.init_kind = ModuleInitKind::Eager;
    module.functions = vec![consume_function(), outer_function(direct_literal)];
    if tdz {
        module.functions[1]
            .body
            .insert(0, Stmt::PreallocateTdzBoxes(vec![COUNT]));
    }
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(3)),
        args: Vec::new(),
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
    String::from_utf8(compile_module(&module, opts).expect("fixture compiles"))
        .expect("LLVM IR is UTF-8")
}

fn emit_versioned_callback_with(callback: Expr) -> String {
    let mut outer = outer_function(true);
    let call = outer.body.last_mut().expect("outer call exists");
    let Stmt::Expr(Expr::Call { args, .. }) = call else {
        panic!("outer tail is a call");
    };
    args[0] = callback;

    let mut module = Module::new("versioned_loop_callback.ts");
    module.init_kind = ModuleInitKind::Eager;
    module.functions = vec![consume_function(), outer];
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(3)),
        args: Vec::new(),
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
    String::from_utf8(compile_module(&module, opts).expect("fixture compiles"))
        .expect("LLVM IR is UTF-8")
}

fn emit_versioned_callback() -> String {
    emit_versioned_callback_with(versioned_callback(100))
}

fn function_body(ir: &str, symbol: &str) -> String {
    let start = ir
        .lines()
        .position(|line| line.starts_with("define") && line.contains(&format!("@{symbol}(")))
        .unwrap_or_else(|| panic!("missing definition for {symbol}:\n{ir}"));
    ir.lines()
        .skip(start)
        .take_while(|line| *line != "}")
        .collect::<Vec<_>>()
        .join("\n")
}

fn erased_captured_closure_ir(reassigned: bool, under_applied: bool) -> String {
    let params = if under_applied {
        vec![param(30, "value", Type::Any)]
    } else {
        Vec::new()
    };
    let mut target = callback_with(98, params, vec![Stmt::Return(Some(Expr::Integer(7)), 0)]);
    if let Expr::Closure {
        return_type,
        captures,
        mutable_captures,
        ..
    } = &mut target
    {
        *return_type = Type::Number;
        captures.clear();
        mutable_captures.clear();
    }
    let mut caller = callback_with(
        CALLBACK_FUNC,
        Vec::new(),
        vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(CALLBACK)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })],
    );
    if let Expr::Closure {
        captures,
        mutable_captures,
        ..
    } = &mut caller
    {
        *captures = vec![CALLBACK];
        *mutable_captures = vec![CALLBACK];
    }
    let mut outer = outer_function(false);
    outer.body = vec![
        Stmt::PreallocateBoxes(vec![CALLBACK]),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: CALLBACK,
            name: "target".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(target),
        },
        Stmt::Expr(caller),
    ];
    if reassigned {
        outer
            .body
            .push(Stmt::Expr(Expr::LocalSet(CALLBACK, Box::new(Expr::Null))));
    }
    let mut module = Module::new("erased_immutable_closure.ts");
    module.init_kind = ModuleInitKind::Eager;
    module.functions = vec![outer];
    String::from_utf8(
        compile_module(
            &module,
            CompileOptions {
                emit_ir_only: true,
                output_type: "executable".into(),
                ..Default::default()
            },
        )
        .expect("fixture compiles"),
    )
    .expect("UTF-8 IR")
}

#[test]
fn immutable_captured_closure_with_erased_type_uses_its_proven_body() {
    let ir = erased_captured_closure_ir(false, false);
    let caller = function_body(
        &ir,
        "perry_closure_erased_immutable_closure_ts__.f.outer.a0",
    );
    assert!(
        caller.contains("call double @perry_closure_erased_immutable_closure_ts__.f.outer..target"),
        "an immutable captured target must use its proven body despite the erased type:\n{caller}"
    );
}

#[test]
fn reassigned_captured_closure_with_erased_type_keeps_dynamic_dispatch() {
    let ir = erased_captured_closure_ir(true, false);
    let caller = function_body(
        &ir,
        "perry_closure_erased_immutable_closure_ts__.f.outer.a0",
    );
    assert!(caller.contains("@js_closure_call0("), "{caller}");
    assert!(
        !caller
            .contains("call double @perry_closure_erased_immutable_closure_ts__.f.outer..target"),
        "{caller}"
    );
}

#[test]
fn under_applied_captured_closure_with_erased_type_keeps_argument_padding() {
    let ir = erased_captured_closure_ir(false, true);
    let caller = function_body(
        &ir,
        "perry_closure_erased_immutable_closure_ts__.f.outer.a0",
    );
    assert!(caller.contains("@js_closure_call0("), "{caller}");
    assert!(
        !caller
            .contains("call double @perry_closure_erased_immutable_closure_ts__.f.outer..target"),
        "{caller}"
    );
}

fn named_block_body(function: &str, prefix: &str) -> String {
    let start = function
        .lines()
        .position(|line| line.starts_with(prefix) && line.ends_with(':'))
        .unwrap_or_else(|| panic!("missing block {prefix}:\n{function}"));
    function
        .lines()
        .skip(start + 1)
        .take_while(|line| !line.ends_with(':'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn named_tdz_reads_reach_public_and_trusted_callbacks() {
    let ir = emit_with_tdz(true, true);
    let public = function_body(&ir, "perry_closure_trusted_box_callback_ts__.f.outer.a0");
    let trusted = function_body(
        &ir,
        "perry_closure_trusted_box_callback_ts__.f.outer.a0$trusted_boxes",
    );
    // The TDZ-seeded binding lives in a scope object: the public body reads
    // the slot inline and raises the named error from a cold arm.
    let public_cold = named_block_body(&public, "scope_slot.tdz");
    assert!(
        public_cold.contains("@js_box_get_bits_trusted_named("),
        "{public}"
    );
    let cold = named_block_body(&trusted, "trusted_box.tdz");
    assert!(cold.contains("@js_box_get_bits_trusted_named("), "{cold}");
    assert!(
        ir.contains("c\"count\\00\""),
        "binding name must be in the string pool"
    );
}

#[test]
fn direct_arrow_gets_a_private_body_but_keeps_the_public_validation_path() {
    let ir = emit(true);
    let public = function_body(&ir, "perry_closure_trusted_box_callback_ts__.f.outer.a0");
    let trusted = function_body(
        &ir,
        "perry_closure_trusted_box_callback_ts__.f.outer.a0$trusted_boxes",
    );

    assert!(public.contains("@js_box_get_bits("), "{public}");
    assert!(public.contains("@js_box_set_bits("), "{public}");
    assert!(!public.contains("@js_box_get_bits_trusted("), "{public}");

    // The exact clone reads its immutable raw-box capture pointer once from
    // the closure entry layout, then directly accesses the non-moving cell.
    // Normal reads and writes need no helper at all.
    assert!(trusted.contains("getelementptr i8, ptr"), "{trusted}");
    // Captures start right after the closure header.
    assert!(
        trusted.contains(&format!(
            ", i64 {}",
            crate::runtime_abi::CLOSURE_HEADER_SIZE
        )),
        "{trusted}"
    );
    assert!(trusted.contains("inttoptr i64"), "{trusted}");
    assert!(trusted.contains("load i64, ptr"), "{trusted}");
    assert!(trusted.contains("store i64"), "{trusted}");
    // No PreallocateTdzBoxes seeds this box, so it never holds the dead-zone
    // sentinel (R-CONST-CELL): its read is the plain load, with no sentinel
    // compare and no cold getter. The seeded twin keeps both:
    // `named_tdz_reads_reach_public_and_trusted_callbacks`.
    assert!(!trusted.contains(crate::nanbox::TAG_TDZ_I64), "{trusted}");
    assert!(!trusted.contains("trusted_box.tdz"), "{trusted}");
    assert!(!trusted.contains("@js_box_get_bits_trusted("), "{trusted}");
    assert!(
        !trusted.contains("@js_closure_get_capture_bits("),
        "{trusted}"
    );
    assert!(!trusted.contains("@js_box_get_bits("));
    assert!(!trusted.contains("@js_box_set_bits("));
    // The cell write takes the slot barrier before the store (`capture_set`),
    // never the post-store opaque wrapper, which has no SATB half.
    assert!(trusted.contains("capture_set.barrier."), "{trusted}");
    assert!(!trusted.contains("@js_write_barrier("), "{trusted}");

    // The body's `JsFunctionInfo` names the trusted clone and its exact
    // one-box capture layout (`crate::fn_info`).
    let info = info_line(&ir, "perry_closure_trusted_box_callback_ts__.f.outer.a0");
    assert!(
        info.contains(
            "i32 1, ptr @perry_closure_trusted_box_callback_ts__.f.outer.a0$trusted_boxes, i64 1, ptr null"
        ),
        "{info}"
    );
}

/// The `@<body>$info = ...` definition line of `body`.
fn info_line<'a>(ir: &'a str, body: &str) -> &'a str {
    let prefix = format!("@{body}$info = ");
    ir.lines()
        .find(|line| line.starts_with(&prefix))
        .unwrap_or_else(|| panic!("no info for {body} in IR:\n{ir}"))
}

#[test]
fn additive_property_callback_gets_a_cold_deopting_private_body() {
    let ir = emit_versioned_callback();
    let special = function_body(
        &ir,
        "perry_closure_versioned_loop_callback_ts__.f.outer.a0$trusted_boxes$versioned_loop",
    );
    assert!(
        special.lines().next().is_some_and(|line| {
            !line.contains("ptr %versioned_loop_deopt") && line.contains(" internal ")
        }),
        "the private ABI must reuse the unused first callback argument:\n{special}"
    );
    assert!(
        // The property read's decline reaches the cacheless slow read.
        special.contains("js_object_get_field_value")
            && special.contains("guarded_add.dynamic")
            && special.contains("versioned_callback.deopt.mark"),
        "both observable cold arms must poison the loop before fallback:\n{special}"
    );
    let info = info_line(&ir, "perry_closure_versioned_loop_callback_ts__.f.outer.a0");
    assert!(
        info.contains(
            "ptr @perry_closure_versioned_loop_callback_ts__.f.outer.a0$trusted_boxes$versioned_loop, i32 1, i16"
        ) && info.contains("i64 1, i16 0 }")
            && info.contains("ptr @perry_closure_versioned_loop_callback_ts__.f.outer.a0$call_entry, { ptr, i32, i32 }"),
        "{info}"
    );
}

#[test]
fn captured_update_callback_guards_number_and_deopts_before_tonumeric() {
    let ir =
        emit_versioned_callback_with(versioned_update_callback(100, UpdateOp::Increment, false));
    let special = function_body(
        &ir,
        "perry_closure_versioned_loop_callback_ts__.f.outer.a0$trusted_boxes$versioned_loop",
    );
    assert!(special.contains("versioned_update.number"), "{special}");
    assert!(special.contains("versioned_update.tonumeric"), "{special}");
    assert!(
        special.contains("versioned_callback.deopt.mark")
            && special.contains("@js_to_numeric(")
            && special.contains("@js_numeric_step("),
        "the cold arm must poison the loop before preserving full update semantics:\n{special}"
    );
    let fast = named_block_body(&special, "versioned_update.number");
    assert!(fast.contains("fadd double"), "{fast}");
    assert!(!fast.contains("@js_to_numeric("), "{fast}");
    assert!(!fast.contains("@js_numeric_step("), "{fast}");
    assert!(!fast.contains("@js_write_barrier("), "{fast}");
}

#[test]
fn versioned_callback_selector_rejects_calls_and_heap_writes() {
    const VERSIONED_FUNC: u32 = 100;
    let eligible = versioned_callback(VERSIONED_FUNC);
    let closures = vec![(VERSIONED_FUNC, eligible.clone())];
    let direct = HashSet::from([VERSIONED_FUNC]);
    let boxed = HashSet::from([COUNT]);
    let globals = HashMap::new();
    let trusted = select_trusted_box_closures(
        &closures,
        &direct,
        &boxed,
        &globals,
        &HashSet::new(),
        &crate::scope_env::ScopeMap::default(),
    );
    assert!(
        select_versioned_loop_callbacks(
            &closures,
            &trusted,
            &boxed,
            &globals,
            &crate::scope_env::ScopeMap::default()
        )
        .contains(&VERSIONED_FUNC)
    );

    for (op, prefix) in [
        (UpdateOp::Increment, false),
        (UpdateOp::Increment, true),
        (UpdateOp::Decrement, false),
        (UpdateOp::Decrement, true),
    ] {
        let update = versioned_update_callback(VERSIONED_FUNC, op, prefix);
        let closures = vec![(VERSIONED_FUNC, update)];
        let trusted = select_trusted_box_closures(
            &closures,
            &direct,
            &boxed,
            &globals,
            &HashSet::new(),
            &crate::scope_env::ScopeMap::default(),
        );
        assert!(
            select_versioned_loop_callbacks(
                &closures,
                &trusted,
                &boxed,
                &globals,
                &crate::scope_env::ScopeMap::default()
            )
            .contains(&VERSIONED_FUNC),
            "unused-result {op:?} prefix={prefix} must be eligible"
        );
    }

    for rejected_body in [
        vec![Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(30)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        })],
        vec![Stmt::Expr(Expr::PropertySet {
            object: Box::new(Expr::LocalGet(30)),
            property: "x".to_string(),
            value: Box::new(Expr::Integer(1)),
            byte_offset: 0,
            byte_end: 0,
        })],
    ] {
        let rejected = callback_with(
            VERSIONED_FUNC,
            vec![param(30, "value", Type::Any)],
            rejected_body,
        );
        let closures = vec![(VERSIONED_FUNC, rejected)];
        assert!(
            select_versioned_loop_callbacks(
                &closures,
                &trusted,
                &boxed,
                &globals,
                &crate::scope_env::ScopeMap::default()
            )
            .is_empty()
        );
    }

    let used_first_param = callback_with(
        VERSIONED_FUNC,
        vec![param(30, "value", Type::Any)],
        vec![Stmt::Expr(Expr::LocalSet(
            COUNT,
            Box::new(Expr::Binary {
                byte_offset: 0,
                op: BinaryOp::Add,
                left: Box::new(Expr::LocalGet(COUNT)),
                right: Box::new(Expr::LocalGet(30)),
            }),
        ))],
    );
    let closures = vec![(VERSIONED_FUNC, used_first_param)];
    let trusted = select_trusted_box_closures(
        &closures,
        &direct,
        &boxed,
        &globals,
        &HashSet::new(),
        &crate::scope_env::ScopeMap::default(),
    );
    assert!(
        select_versioned_loop_callbacks(
            &closures,
            &trusted,
            &boxed,
            &globals,
            &crate::scope_env::ScopeMap::default()
        )
        .is_empty()
    );
}

#[test]
fn closure_first_stored_as_a_value_does_not_get_a_trusted_body() {
    let ir = emit(false);
    assert!(!ir.contains("$trusted_boxes"));
    assert!(
        !ir.contains("$trusted_boxes"),
        "no info may name a trusted clone"
    );
}

#[test]
fn default_and_rest_parameter_callbacks_stay_on_the_public_body() {
    let mut default_param = param(30, "value", Type::Number);
    default_param.default = Some(Expr::Integer(1));
    let mut rest_param = param(31, "values", Type::Array(Box::new(Type::Number)));
    rest_param.is_rest = true;

    let closures = vec![
        (
            100,
            callback_with(100, vec![default_param], callback_body()),
        ),
        (101, callback_with(101, vec![rest_param], callback_body())),
    ];
    assert!(select(closures, [100, 101]).is_empty());
}

#[test]
fn oversized_callback_body_is_not_cloned() {
    // Each expression statement contributes two HIR nodes, so this is over
    // the 64-node clone budget even before considering any future overhead.
    let body = (0..33).map(|_| Stmt::Expr(Expr::LocalGet(COUNT))).collect();
    assert!(select(vec![(102, callback_with(102, Vec::new(), body))], [102]).is_empty());
}

#[test]
fn module_clone_budget_selects_only_the_sixteen_cheapest_candidates() {
    let closures: Vec<_> = (1..=17)
        .map(|func_id| (func_id, callback_with(func_id, Vec::new(), callback_body())))
        .collect();
    let selected = select(closures, 1..=17);

    assert_eq!(selected.len(), 16);
    assert!((1..=16).all(|func_id| selected.contains(&func_id)));
    assert!(!selected.contains(&17));
}

#[test]
fn captured_scope_callee_resolution_uses_a_decoded_base() {
    let mut outer = outer_function(false);
    outer.params = vec![param(2, "input", callback_type())];
    outer.body = vec![
        Stmt::PreallocateBoxes(vec![COUNT, CALLBACK]),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: COUNT,
            name: "count".into(),
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Integer(0)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: CALLBACK,
            name: "callback".into(),
            ty: callback_type(),
            mutable: true,
            init: Some(Expr::LocalGet(2)),
        },
        Stmt::Expr(Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id: CALLBACK_FUNC,
            params: Vec::new(),
            return_type: Type::Void,
            body: vec![Stmt::While {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: perry_hir::CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(COUNT)),
                    right: Box::new(Expr::Integer(3)),
                },
                body: vec![
                    Stmt::Expr(Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::LocalGet(CALLBACK)),
                        args: Vec::new(),
                        type_args: Vec::new(),
                        byte_offset: 0,
                        callee_text: None,
                    }),
                    Stmt::Expr(Expr::Update {
                        id: COUNT,
                        op: UpdateOp::Increment,
                        prefix: false,
                    }),
                ],
            }],
            captures: vec![COUNT, CALLBACK],
            mutable_captures: vec![COUNT, CALLBACK],
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: true,
            is_async: false,
            is_generator: false,
            is_strict: true,
        }),
    ];
    let mut module = Module::new("scoped_callee_root.ts");
    module.functions = vec![outer];
    let boxed = super::boxed_locals::collect_module_boxed_vars(&module);
    let map = crate::scope_env::ScopeMap::build(&module, &boxed, &Default::default());
    assert_eq!(map.slot(CALLBACK).expect("scoped callback").index, 1);
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".into(),
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("fixture compiles")).unwrap();
    let body = function_body(&ir, "perry_closure_scoped_callee_root_ts__.f.outer.a0");
    let entry = body
        .split("@js_closure_resolve_plain_direct_call")
        .next()
        .unwrap();
    assert!(
        body.contains("@js_closure_resolve_plain_direct_call"),
        "{body}"
    );
    // The callback is scope slot 1. Its entry read must derive +8 from the
    // decoded scope base, never from the tagged closure capture word.
    // Follow the exact load that supplies the resolution, so decoding a
    // different scope read earlier in the entry cannot satisfy this witness.
    let lines = entry.lines().collect::<Vec<_>>();
    let last_load = lines
        .iter()
        .rposition(|line| line.contains(" = load i64, ptr "))
        .expect("entry callback value load");
    let ptr = lines[last_load]
        .split("ptr ")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap();
    let ptr_def = lines
        .iter()
        .find(|line| line.trim().starts_with(&format!("{ptr} = inttoptr i64 ")))
        .expect("callback slot pointer");
    let addr = ptr_def
        .split("inttoptr i64 ")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    let addr_def = lines
        .iter()
        .find(|line| line.trim().starts_with(&format!("{addr} = add i64 ")))
        .expect("nonzero callback slot offset");
    let base = addr_def
        .split("add i64 ")
        .nth(1)
        .unwrap()
        .split(',')
        .next()
        .unwrap();
    assert!(
        lines.iter().any(|line| {
            line.trim().starts_with(&format!("{base} = and i64 "))
                && line.contains(crate::nanbox::POINTER_MASK_I64)
        }),
        "entry callback value is loaded from an encoded scope base:\n{entry}"
    );
}

#[test]
fn captured_array_and_with_writes_decode_the_box_container() {
    let mut outer = outer_function(false);
    outer.body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: COUNT,
            name: "array".into(),
            ty: Type::Array(Box::new(Type::Number)),
            mutable: true,
            init: Some(Expr::Array(Vec::new(), None)),
        },
        Stmt::Expr(callback_with(
            CALLBACK_FUNC,
            Vec::new(),
            vec![
                Stmt::Expr(Expr::ArrayPush {
                    array_id: COUNT,
                    value: Box::new(Expr::Integer(1)),
                    field_writeback: None,
                }),
                Stmt::Expr(Expr::ArrayUnshift {
                    array_id: COUNT,
                    value: Box::new(Expr::Integer(2)),
                }),
                Stmt::Expr(Expr::WithSet {
                    object: Box::new(Expr::Object(Vec::new())),
                    property: "array".into(),
                    value: Box::new(Expr::Array(Vec::new(), None)),
                    fallback: perry_hir::WithSetFallback::Local(COUNT),
                    strict: false,
                }),
            ],
        )),
    ];
    let mut module = Module::new("captured_box_writes.ts");
    module.functions = vec![outer];
    let boxed = super::boxed_locals::collect_module_boxed_vars(&module);
    assert!(boxed.contains(&COUNT));
    assert!(crate::scope_env::ScopeMap::build(&module, &boxed, &Default::default()).is_empty());
    let opts = CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module, opts).expect("fixture compiles")).unwrap();
    let body = function_body(&ir, "perry_closure_captured_box_writes_ts__.f.outer.a0");
    let setters = body
        .lines()
        .filter_map(|line| {
            line.split_once("@js_box_set_bits(i64 ")
                .map(|(_, args)| args.split(',').next().unwrap())
        })
        .collect::<Vec<_>>();
    assert!(
        setters.len() >= 3,
        "push, unshift and with fallback must write their box:\n{body}"
    );
    for cell in setters {
        assert!(
            body.lines().any(|line| {
                line.trim().starts_with(&format!("{cell} = and i64 "))
                    && line.contains(crate::nanbox::POINTER_MASK_I64)
            }),
            "box setter receives an encoded capture instead of its decoded container:\n{body}"
        );
    }
}

/// `capture_set` census probe (`expr::barrier_stem_census_tests`): a trusted
/// clone's captured update, with the versioned clone's cold ToNumeric arm.
pub(crate) fn capture_update_ir() -> String {
    emit_versioned_callback_with(versioned_update_callback(100, UpdateOp::Increment, false))
}

/// `capture_set` probe for an assignment to a trusted captured cell.
pub(crate) fn capture_assign_ir() -> String {
    emit_versioned_callback()
}
