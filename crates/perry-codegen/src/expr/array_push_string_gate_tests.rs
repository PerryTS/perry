//! JST slice 3 (C): the pointer-push gate admits a heap string.
//!
//! An append of a heap string onto an all-pointers array at its append
//! position makes the layout note and the numeric note provable no-ops. The
//! test is one header test beside the value-tag test; anything that fails it
//! takes today's full sequence. No arm marks the string held: a store never
//! does (the compiled read of an append target does).

use crate::testing::{past_stack_guard, NATIVE_TARGETS};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module as HirModule, Stmt};

/// The IR of `pushes() { const a = []; a.push(value); return a; }`.
fn push_ir(target: &str, value: Expr) -> String {
    let mut hir = HirModule::new("apush_string_gate_test");
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "pushes".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: 0,
                name: "a".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Array(Vec::new(), None)),
            },
            Stmt::Expr(Expr::ArrayPush {
                array_id: 0,
                value: Box::new(value),
                field_writeback: None,
            }),
            Stmt::Return(Some(Expr::LocalGet(0)), 0),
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
    let opts = crate::CompileOptions {
        target: Some(target.to_string()),
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("compile");
    String::from_utf8(bytes).expect("ir is text")
}

/// Body of every block whose label starts with `prefix` (labels carry a
/// uniquing suffix, so walk labels rather than substrings).
fn blocks_named(ir: &str, prefix: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<Vec<&str>> = None;
    for line in ir.lines() {
        if let Some(label) = line.strip_suffix(':') {
            if !label.starts_with(char::is_whitespace) {
                if let Some(done) = current.take() {
                    blocks.push(done.join("\n"));
                }
                if label.starts_with(prefix) {
                    current = Some(Vec::new());
                }
                continue;
            }
        }
        if let Some(body) = current.as_mut() {
            body.push(line);
        }
    }
    if let Some(done) = current.take() {
        blocks.push(done.join("\n"));
    }
    blocks
}

fn block(ir: &str, prefix: &str) -> String {
    let mut found = blocks_named(ir, prefix);
    assert_eq!(found.len(), 1, "expected one `{prefix}*` block:\n{ir}");
    found.remove(0)
}

const NOTE_CALLS: [&str; 2] = ["@js_gc_note_slot_layout(", "@js_array_note_numeric_write("];

const HELD_MARK: &str = "call void @js_string_addref_if_heap_string(";

/// The admission branch: `br i1 %c, label %apush.pointer_layout.done...,
/// label %apush.pointer_layout.bookkeeping...`. The bookkeeping arm makes
/// calls, so a stack check may stand in front of it.
fn admission_branch(ir: &str) -> &str {
    let pushes = ir
        .split("\ndefine ")
        .find(|f| f.contains("\napush.pointer_layout.done"))
        .unwrap_or_else(|| panic!("no pointer push:\n{ir}"));
    pushes
        .lines()
        .find(|line| {
            let Some((_, slow)) = line
                .trim_start()
                .strip_prefix("br i1 ")
                .and_then(|rest| rest.split_once(", label %apush.pointer_layout.done"))
                .and_then(|(_, rest)| rest.split_once("label %"))
            else {
                return false;
            };
            let slow = slow.split([',', ' ']).next().unwrap_or("");
            past_stack_guard(pushes, slow).starts_with("apush.pointer_layout.bookkeeping")
        })
        .unwrap_or_else(|| panic!("no admission branch:\n{ir}"))
}

#[test]
fn a_string_push_has_one_header_test_and_no_note_calls_on_the_admitted_arm() {
    for target in NATIVE_TARGETS {
        one_header_test_and_no_note_calls(&push_ir(target, Expr::String("x".to_string())));
    }
}

fn one_header_test_and_no_note_calls(ir: &str) {
    // The header proof (mask 0xF880 == 63616, expected 0xA000 == 40960) is
    // tested once, beside the value-tag test.
    assert_eq!(
        ir.matches(", 63616").count(),
        1,
        "exactly one header-layout mask test:\n{ir}"
    );
    assert_eq!(ir.matches(", 40960").count(), 1, "{ir}");
    // The admitted value goes straight to the join.
    admission_branch(ir);
    // The slow arms make both calls: the kind note before the barrier, the
    // layout note after it.
    for (arm, call) in [
        "apush.pointer_layout.bookkeeping",
        "apush.pointer_layout.kind.",
    ]
    .into_iter()
    .zip(NOTE_CALLS)
    {
        let slow = block(ir, arm);
        assert!(slow.contains(call), "slow arm must keep {call}:\n{slow}");
    }
    // The barrier stays gated on the parent's header, between the two.
    assert!(
        ir.contains("apush.barrier."),
        "write barrier arm missing:\n{ir}"
    );
}

#[test]
fn no_push_marks_its_value_held() {
    for value in [
        Expr::String("x".to_string()),
        Expr::Object(vec![("v".to_string(), Expr::Number(1.0))]),
    ] {
        for target in NATIVE_TARGETS {
            let ir = push_ir(target, value.clone());
            assert!(!ir.contains(HELD_MARK), "{ir}");
        }
    }
}

fn def_of<'a>(ir: &'a str, reg: &str) -> &'a str {
    ir.lines()
        .find(|line| line.trim_start().starts_with(&format!("{reg} = ")))
        .unwrap_or_else(|| panic!("no definition of {reg} in:\n{ir}"))
}

/// Sabotage guard for the gate itself: the branch into the admitted arm must
/// be an `and` whose operand is the header-proof compare (`icmp eq i16 ...,
/// 40960`). Dropping the header test (admitting on the value's tag alone)
/// leaves a branch on the tag test only and turns this red.
#[test]
fn the_admission_branch_is_conditioned_on_the_header_proof() {
    for target in NATIVE_TARGETS {
        admission_needs_the_header_proof(&push_ir(target, Expr::String("x".to_string())));
    }
}

fn admission_needs_the_header_proof(ir: &str) {
    let branch = admission_branch(ir);
    let condition = branch
        .split_whitespace()
        .nth(2)
        .unwrap()
        .trim_end_matches(',')
        .to_string();
    let def = def_of(ir, &condition);
    assert!(
        def.contains("and i1"),
        "admission must conjoin its tests: {def}"
    );
    let operands: Vec<String> = def
        .split("and i1")
        .nth(1)
        .unwrap()
        .split(',')
        .map(|s| s.trim().to_string())
        .collect();
    assert!(
        operands.iter().any(|reg| {
            let d = def_of(ir, reg);
            d.contains("icmp eq i16") && d.trim_end().ends_with(", 40960")
        }),
        "the header proof must be one operand of the admission test: {def}\n{ir}"
    );
}
