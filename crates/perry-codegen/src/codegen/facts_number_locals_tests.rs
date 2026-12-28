//! wpfacts-proven Number bindings (`codegen/facts_number_locals.rs`): a
//! parameter or `let` the facts prove holds only Numbers is a Number by
//! construction, so its arithmetic and comparisons take the raw-double
//! lowering and it owns no root slot. A binding the facts do not prove keeps
//! the guarded lowering and its slot.

use crate::testing::NativeRootsPin;
use crate::testing::root_slots::{function_slice, value_slot_binds};
use crate::{CompileOptions, compile_module};
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt, UpdateOp};

fn param(id: u32) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: format!("p{id}"),
        ty: Type::Any,
        default: None,
        decorators: vec![],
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

fn let_(id: u32, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("l{id}"),
        ty: Type::Any,
        mutable: false,
        init: Some(init),
    }
}

/// `probe(a, b) { const s = a + b; const t = s * 2; return t < 100 ? t : s }`
fn module() -> Module {
    let mut m = Module::new("facts_num.ts");
    m.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "probe".into(),
        type_params: vec![],
        params: vec![param(1), param(2)],
        return_type: Type::Any,
        body: vec![
            let_(3, bin(BinaryOp::Add, Expr::LocalGet(1), Expr::LocalGet(2))),
            let_(4, bin(BinaryOp::Mul, Expr::LocalGet(3), Expr::Integer(2))),
            Stmt::Return(
                Some(Expr::Conditional {
                    byte_offset: 0,
                    condition: Box::new(Expr::Compare {
                        byte_offset: 0,
                        op: CompareOp::Lt,
                        left: Box::new(Expr::LocalGet(4)),
                        right: Box::new(Expr::Integer(100)),
                    }),
                    then_expr: Box::new(Expr::LocalGet(4)),
                    else_expr: Box::new(Expr::LocalGet(3)),
                }),
                0,
            ),
        ],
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
    m
}

fn ir_with(numbers: &[u32]) -> String {
    ir_of(&module(), numbers)
}

fn ir_of(module: &Module, numbers: &[u32]) -> String {
    ir_in(module, numbers, false)
}

fn ir_in(module: &Module, numbers: &[u32], thread_agents: bool) -> String {
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.number_inputs.extend(numbers.iter().copied());
    String::from_utf8(
        compile_module(
            module,
            CompileOptions {
                emit_ir_only: true,
                is_entry_module: false,
                program_has_thread_agents: thread_agents,
                program_facts: crate::codegen::ProgramFactsView {
                    elision: std::sync::Arc::new(facts),
                    ..Default::default()
                },
                ..CompileOptions::default()
            },
        )
        .expect("module compiles"),
    )
    .unwrap()
}

fn dynamic_calls(body: &str) -> usize {
    body.lines()
        .filter(|l| {
            l.contains("@js_dynamic_") || l.contains("@js_rel_") || l.contains("@js_to_numeric")
        })
        .count()
}

#[test]
fn proven_bindings_take_raw_double_ops_and_own_no_root_slot() {
    let _pin = NativeRootsPin::shadow();
    let ir = ir_with(&[1, 2, 3, 4]);
    let body = function_slice(&ir, "perry_fn_facts_num_ts__probe");
    assert_eq!(
        dynamic_calls(body),
        0,
        "proven Numbers need no dynamic arm:\n{body}"
    );
    assert_eq!(
        value_slot_binds(body),
        0,
        "a proven Number binding never holds a pointer:\n{body}"
    );
    // A Number is a plain double, so the parameter takes its argument's bits
    // with no decode at entry; the entry witness checks it in check mode.
    assert!(
        !body.contains(crate::nanbox::INT32_TAG_I64),
        "a proven parameter takes its argument's bits at entry:\n{body}"
    );
}

#[test]
fn unproven_bindings_keep_the_guarded_lowering() {
    let _pin = NativeRootsPin::shadow();
    let ir = ir_with(&[]);
    let body = function_slice(&ir, "perry_fn_facts_num_ts__probe");
    assert!(
        dynamic_calls(body) > 0,
        "unproven operands keep their dynamic arm:\n{body}"
    );
    assert!(
        value_slot_binds(body) > 0,
        "unproven parameters stay rooted:\n{body}"
    );
}

/// One unproven operand keeps `a + b` guarded even when the other operand and
/// the result binding are proven.
#[test]
fn a_partially_proven_operation_stays_guarded() {
    let _pin = NativeRootsPin::shadow();
    let ir = ir_with(&[1, 3, 4]);
    let body = function_slice(&ir, "perry_fn_facts_num_ts__probe");
    assert!(
        body.contains("@js_dynamic_string_or_number_add") || body.contains("guarded_add"),
        "`a + b` with an unproven `b` keeps its guard:\n{body}"
    );
}

fn function(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: name.into(),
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
    }
}

fn step(id: u32) -> Stmt {
    Stmt::Expr(Expr::Update {
        id,
        op: UpdateOp::Increment,
        prefix: false,
    })
}

/// `walk(p, s) { while (p < s) p++; p = p + s; return p }`: `p` is written.
fn written_body() -> Vec<Stmt> {
    vec![
        Stmt::While {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Lt,
                left: Box::new(Expr::LocalGet(1)),
                right: Box::new(Expr::LocalGet(2)),
            },
            body: vec![step(1)],
        },
        Stmt::Expr(Expr::LocalSet(
            1,
            Box::new(bin(BinaryOp::Add, Expr::LocalGet(1), Expr::LocalGet(2))),
        )),
        Stmt::Return(Some(Expr::LocalGet(1)), 0),
    ]
}

fn written_ir(numbers: &[u32]) -> String {
    let mut m = Module::new("facts_num.ts");
    m.functions
        .push(function("walk", vec![param(1), param(2)], written_body()));
    ir_of(&m, numbers)
}

/// R-WRITTEN-PARAM: a parameter the body steps and assigns keeps the facts'
/// Number proof: raw-double compare and step, no root slot.
#[test]
fn a_written_parameter_proven_number_is_a_raw_double_without_a_root_slot() {
    let _pin = NativeRootsPin::shadow();
    let ir = written_ir(&[1, 2]);
    let body = function_slice(&ir, "perry_fn_facts_num_ts__walk");
    assert_eq!(
        dynamic_calls(body),
        0,
        "a proven written parameter needs no dynamic arm:\n{body}"
    );
    assert!(
        !body.contains("update.num"),
        "`p++` of a proven Number is one add:\n{body}"
    );
    assert_eq!(
        value_slot_binds(body),
        0,
        "a proven written parameter never holds a pointer:\n{body}"
    );
}

/// Without the fact (a caller may pass a string, or call short) the written
/// parameter keeps its root slot and the guarded step.
#[test]
fn a_written_parameter_without_the_fact_keeps_its_root_slot() {
    let _pin = NativeRootsPin::shadow();
    let ir = written_ir(&[2]);
    let body = function_slice(&ir, "perry_fn_facts_num_ts__walk");
    assert!(
        body.contains("update.num"),
        "an unproven `p++` keeps ToNumeric:\n{body}"
    );
    assert!(
        value_slot_binds(body) > 0,
        "an unproven written parameter stays rooted:\n{body}"
    );
}

fn written_set(params: &[Param], body: &[Stmt], boxed: &[u32], resumable: bool) -> Vec<u32> {
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.number_inputs.extend([1, 2, 3]);
    let boxed = boxed.iter().copied().collect();
    let mut ids: Vec<u32> = crate::codegen::facts_number_locals::facts_number_written_params(
        &facts, params, body, &boxed, resumable,
    )
    .into_iter()
    .collect();
    ids.sort_unstable();
    ids
}

/// The shapes the rule leaves alone, each on the same body.
#[test]
fn written_parameter_set_admits_by_shape() {
    let body = written_body();
    let plain = [param(1), param(2)];
    // Written and proven: `p`; `s` is only read and stays with the entry proof.
    assert_eq!(written_set(&plain, &body, &[], false), vec![1]);
    assert!(
        crate::codegen::facts_number_locals::facts_number_params(
            &{
                let mut f = crate::codegen::ElisionFacts::default();
                f.number_inputs.extend([1, 2]);
                f
            },
            &plain,
            &body,
            &Default::default()
        )
        .into_iter()
        .eq([2]),
        "the unwritten set is unchanged"
    );
    // A cell (captured and written), a generator or async body.
    assert!(written_set(&plain, &body, &[1], false).is_empty());
    assert!(written_set(&plain, &body, &[], true).is_empty());
    // Rest and default parameters.
    let mut rest = param(1);
    rest.is_rest = true;
    assert!(written_set(&[rest, param(2)], &body, &[], false).is_empty());
    let mut defaulted = param(1);
    defaulted.default = Some(Expr::Integer(0));
    assert!(written_set(&[defaulted, param(2)], &body, &[], false).is_empty());
    // A sloppy body with a mapped `arguments` object: no parameter of it,
    // aliased or not.
    let mut arguments = param(3);
    arguments.is_rest = true;
    arguments.arguments_object = Some(perry_hir::ArgumentsObjectMeta {
        strict: false,
        simple_parameters: true,
        mapped_parameter_ids: vec![(1, 2)],
        restricted_callee: false,
    });
    assert!(written_set(&[param(1), param(2), arguments.clone()], &body, &[], false).is_empty());
    // An unmapped (strict) `arguments` object aliases nothing.
    arguments.arguments_object = Some(perry_hir::ArgumentsObjectMeta {
        strict: true,
        simple_parameters: true,
        mapped_parameter_ids: vec![],
        restricted_callee: true,
    });
    assert_eq!(
        written_set(&[param(1), param(2), arguments], &body, &[], false),
        vec![1]
    );
    // `var p` in the body declares the parameter again.
    let mut redeclared = written_body();
    redeclared.insert(0, let_(1, Expr::Integer(0)));
    assert!(written_set(&plain, &redeclared, &[], false).is_empty());
    // A destructuring parameter's hidden binding stays out by the filter,
    // even on a body that writes it.
    let mut pattern = param(1);
    pattern.name = format!("{}0", perry_hir::OBJECT_PATTERN_PARAM_PREFIX);
    assert!(written_set(&[pattern, param(2)], &body, &[], false).is_empty());
}

/// R-NUM-CELL: the body that applies a parameter's default tests the raw
/// argument, which the parameter's node does not describe, so it takes no
/// number cell for it, declared there, inlined with a constructor or captured.
/// Another closure over the parameter only sees the defaulted value and does.
#[test]
fn a_defaulted_parameter_is_no_number_cell_where_its_default_is_applied() {
    let mut facts = crate::codegen::ElisionFacts::default();
    facts.undef_number_inputs.extend([1, 2]);
    let cells = |own: &[u32], captured: &[u32], body: &[Stmt]| {
        let mut ids: Vec<u32> = crate::codegen::facts_number_locals::facts_number_cells(
            &facts,
            own.iter().copied(),
            captured.iter().copied(),
            body,
            &[1].into(),
            &Default::default(),
            &Default::default(),
        )
        .into_iter()
        .collect();
        ids.sort_unstable();
        ids
    };
    let set = |id| Stmt::Expr(Expr::LocalSet(id, Box::new(Expr::Integer(42))));
    assert_eq!(cells(&[1, 2], &[], &[set(1), set(2)]), vec![2]);
    // The default is applied in a constructor inlined at `super()`: this
    // body's own statements do not assign the parameter.
    assert_eq!(cells(&[1, 2], &[], &[set(2)]), vec![2]);
    assert_eq!(cells(&[1, 2], &[1, 2], &[set(1), set(2)]), vec![2]);
    assert_eq!(cells(&[1, 2], &[1, 2], &[set(2)]), vec![1, 2]);
}

/// `let g = 7; function read(a) { return a + g; } function bump() { g++; }`:
/// `g` (id 9) lives in its module global.
fn global_module() -> Module {
    let mut m = Module::new("facts_num.ts");
    m.init = vec![let_(9, Expr::Integer(7))];
    m.functions.push(function(
        "read",
        vec![param(1)],
        vec![Stmt::Return(
            Some(bin(BinaryOp::Add, Expr::LocalGet(1), Expr::LocalGet(9))),
            0,
        )],
    ));
    let mut bump = function(
        "bump",
        vec![],
        vec![Stmt::Expr(Expr::Update {
            id: 9,
            op: UpdateOp::Increment,
            prefix: false,
        })],
    );
    bump.id = 2;
    m.functions.push(bump);
    m
}

/// R-NUM-GLOBAL: a module binding the facts prove Number is read as the raw
/// double it is, from the same global slot, and steps without ToNumeric.
#[test]
fn a_proven_module_binding_is_a_raw_double_in_its_global_slot() {
    let _pin = NativeRootsPin::shadow();
    let global = "@perry_global_facts_num_ts__9";
    let ir = ir_of(&global_module(), &[1, 9]);
    let read = function_slice(&ir, "perry_fn_facts_num_ts__read");
    assert!(
        read.contains(global),
        "the read stays a load of the global slot:\n{read}"
    );
    assert_eq!(
        dynamic_calls(read),
        0,
        "a proven module binding needs no dynamic arm:\n{read}"
    );
    let bump = function_slice(&ir, "perry_fn_facts_num_ts__bump");
    assert!(
        bump.contains(global),
        "the step writes the global slot:\n{bump}"
    );
    assert_eq!(
        dynamic_calls(bump),
        0,
        "a proven Number steps by a plain add:\n{bump}"
    );
    assert!(
        !bump.contains("@js_numeric_step"),
        "no ToNumeric step:\n{bump}"
    );
}

/// Without the fact for the binding the read keeps its guarded `+`, and a
/// fact for the parameter alone changes nothing about the global.
#[test]
fn an_unproven_module_binding_keeps_the_guarded_lowering() {
    let _pin = NativeRootsPin::shadow();
    let ir = ir_of(&global_module(), &[1]);
    let read = function_slice(&ir, "perry_fn_facts_num_ts__read");
    assert!(
        dynamic_calls(read) > 0,
        "an unproven module binding keeps its dynamic arm:\n{read}"
    );
    let bump = function_slice(&ir, "perry_fn_facts_num_ts__bump");
    assert!(
        dynamic_calls(bump) > 0 || bump.contains("@js_numeric_step"),
        "an unproven module binding steps through ToNumeric:\n{bump}"
    );
}

/// perry/thread agents share the canonical slot, so in such a program a proven
/// module binding keeps the guarded lowering; without agents it does not.
#[test]
fn a_module_binding_stays_guarded_in_a_program_with_thread_agents() {
    let _pin = NativeRootsPin::shadow();
    let alone = ir_in(&global_module(), &[1, 9], false);
    let read = function_slice(&alone, "perry_fn_facts_num_ts__read");
    assert_eq!(dynamic_calls(read), 0, "no agents, short read:\n{read}");
    let shared = ir_in(&global_module(), &[1, 9], true);
    let read = function_slice(&shared, "perry_fn_facts_num_ts__read");
    assert!(dynamic_calls(read) > 0, "agents, guarded read:\n{read}");
    let bump = function_slice(&shared, "perry_fn_facts_num_ts__bump");
    assert!(
        dynamic_calls(bump) > 0 || bump.contains("@js_numeric_step"),
        "agents, the step goes through ToNumeric:\n{bump}"
    );
}
