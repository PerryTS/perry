//! #10511: the number-local loop clone, read from the emitted IR.
//!
//! The fixture is the SHA-2 shape reduced to one local:
//!
//! ```ts
//! function f(seed: any, n: number) {
//!   let h: any = seed;
//!   for (let i = 0; i < n; i++) { h = ~h ^ i; }
//!   return h;
//! }
//! ```
//!
//! `h` has no function-scope Number proof (its first write is an `any`
//! parameter), so before the tier every `~h` paid the bitwise guard and its
//! cold `js_dynamic_bitnot` arm. Each `declines_*` test is the witness for one
//! admission rule: it goes red when that rule is deleted from the matcher.
//! In particular the two clause tests are the C1 lesson (a proof that walks
//! only the body misses `for (…; …; s = "a")`): sabotage the condition or
//! update walk in `LoopFacts` and they fail.

#![cfg(test)]

use perry_hir::types::Type;
use perry_hir::{
    BinaryOp, CompareOp, Expr, Function, LogicalOp, Module, Param, Stmt, UnaryOp, UpdateOp,
};

use crate::{CompileOptions, compile_module};

const SEED: u32 = 1;
const N: u32 = 2;
const H: u32 = 3;
const I: u32 = 4;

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

fn bin(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        byte_offset: 0,
        op,
        left: Box::new(left),
        right: Box::new(right),
    }
}

/// `h = ~h ^ i`
fn mix_write() -> Stmt {
    Stmt::Expr(Expr::LocalSet(
        H,
        Box::new(bin(
            BinaryOp::BitXor,
            Expr::Unary {
                op: UnaryOp::BitNot,
                operand: Box::new(Expr::LocalGet(H)),
            },
            Expr::LocalGet(I),
        )),
    ))
}

fn counter_let() -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: I,
        name: "i".to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Integer(0)),
    }
}

fn i_lt_n() -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Lt,
        left: Box::new(Expr::LocalGet(I)),
        right: Box::new(Expr::LocalGet(N)),
    }
}

fn i_inc() -> Expr {
    Expr::Update {
        id: I,
        op: UpdateOp::Increment,
        prefix: false,
    }
}

fn module_ir(condition: Expr, update: Expr, body: Vec<Stmt>) -> String {
    module_ir_with(condition, update, body, |stmt| stmt)
}

fn module_ir_with(
    condition: Expr,
    update: Expr,
    body: Vec<Stmt>,
    wrap: impl Fn(Stmt) -> Stmt,
) -> String {
    let mut module = Module::new("number_local_loop");
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Integer(1), Expr::Integer(8)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![param(SEED, "seed", Type::Any), param(N, "n", Type::Number)],
        return_type: Type::Any,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id: H,
                name: "h".to_string(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::LocalGet(SEED)),
            },
            wrap(Stmt::For {
                init: Some(Box::new(counter_let())),
                condition: Some(condition),
                update: Some(update),
                body,
            }),
            Stmt::Return(Some(Expr::LocalGet(H)), 0),
        ],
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
    String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8")
}

/// The text of the blocks between the first label starting with `from` and
/// the first later label starting with `to`.
fn blocks_between<'a>(ir: &'a str, from: &str, to: &str) -> &'a str {
    let start = ir
        .find(&format!("\n{from}"))
        .unwrap_or_else(|| panic!("premise: no block `{from}*` in\n{ir}"));
    let end = ir[start + 1..]
        .find(&format!("\n{to}"))
        .map_or(ir.len(), |offset| start + 1 + offset);
    &ir[start..end]
}

#[test]
fn admits_a_bitwise_loop_over_an_unproven_local() {
    let ir = module_ir(i_lt_n(), i_inc(), vec![mix_write()]);
    assert!(
        ir.contains("for.number_locals.fast.preheader"),
        "the loop must take the number-local clone\n{ir}"
    );
    // The fast clone: `~h` and `^` are native, no guard and no helper arm.
    let fast = blocks_between(&ir, "for.number_locals_fast", "for.number_locals_slow");
    assert!(
        !fast.contains("@js_dynamic_bitnot") && !fast.contains("@js_dynamic_bitxor"),
        "#10511: the fast clone must not call the dynamic bitwise helpers\n{fast}"
    );
    assert!(
        !fast.contains("guarded_bitnot.dynamic"),
        "#10511: a proven-Number `~h` needs no guard diamond\n{fast}"
    );
    // Premise: the slow clone is the ordinary lowering, which still guards
    // `~h` with the cold helper (so the assertions above are about the clone,
    // not about a lowering that never calls the helper at all).
    let slow = blocks_between(&ir, "for.number_locals_slow", "for.number_locals.merge");
    assert!(
        slow.contains("@js_dynamic_bitnot"),
        "premise: the slow clone keeps the guarded helper arm\n{slow}"
    );
}

#[test]
fn declines_when_the_update_clause_writes_a_non_number() {
    // for (let i = 0; i < n; h = "a") { h = ~h ^ i; i++; }
    let update = Expr::LocalSet(H, Box::new(Expr::String("a".to_string())));
    let body = vec![mix_write(), Stmt::Expr(i_inc())];
    let ir = module_ir(i_lt_n(), update, body);
    assert!(
        !ir.contains("for.number_locals.fast.preheader"),
        "a non-Number write in the UPDATE clause must withdraw `h`\n{ir}"
    );
}

#[test]
fn declines_when_the_condition_writes_a_non_number() {
    // for (let i = 0; (h = "x") && i < n; i++) { h = ~h ^ i; }
    let condition = Expr::Logical {
        byte_offset: 0,
        op: LogicalOp::And,
        left: Box::new(Expr::LocalSet(H, Box::new(Expr::String("x".to_string())))),
        right: Box::new(i_lt_n()),
    };
    let ir = module_ir(condition, i_inc(), vec![mix_write()]);
    assert!(
        !ir.contains("for.number_locals.fast.preheader"),
        "a non-Number write in the CONDITION must withdraw `h`\n{ir}"
    );
}

#[test]
fn declines_a_body_write_that_may_concatenate() {
    // h = h + "" can produce a string.
    let body = vec![
        mix_write(),
        Stmt::Expr(Expr::LocalSet(
            H,
            Box::new(bin(
                BinaryOp::Add,
                Expr::LocalGet(H),
                Expr::String(String::new()),
            )),
        )),
    ];
    let ir = module_ir(i_lt_n(), i_inc(), body);
    assert!(
        !ir.contains("for.number_locals.fast.preheader"),
        "`h + \"\"` is not Number-producing, so `h` must not be admitted\n{ir}"
    );
}

fn labeled(label: &str, body: Stmt) -> Stmt {
    Stmt::Labeled {
        label: label.to_string(),
        body: Box::new(body),
    }
}

/// A loop label must never change codegen: a label no `break`/`continue`
/// targets only names the loop's region, so the tier lowers the loop exactly
/// as without it (RPG3l: labelling fnv's loop lost its i32 `imul`).
#[test]
fn an_untargeted_label_lowers_the_loop_as_without_it() {
    let plain = module_ir(i_lt_n(), i_inc(), vec![mix_write()]);
    let labelled = module_ir_with(i_lt_n(), i_inc(), vec![mix_write()], |l| labeled("mix", l));
    assert!(
        labelled.contains("for.number_locals.fast.preheader"),
        "the labelled loop must take the number-local tier\n{labelled}"
    );
    // The label adds only the region's loop IDs on the latches (every copy
    // of the loop carries them); the code is the same.
    assert!(
        labelled.contains("!llvm.loop !") && labelled.contains("number_local_loop.f.mix"),
        "the latches must name the region\n{labelled}"
    );
    let strip = |ir: &str| -> String {
        ir.lines()
            .filter(|line| !line.starts_with('!'))
            .map(|line| match line.find(", !llvm.loop !") {
                Some(at) => &line[..at],
                None => line,
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert!(
        strip(&plain) == strip(&labelled),
        "an untargeted label changed codegen"
    );
}

/// The tier cannot register a label: a label that a `continue` targets keeps
/// the generic lowering (which registers it), so the jump resolves.
#[test]
fn a_targeted_label_keeps_the_generic_loop() {
    let body = vec![
        mix_write(),
        Stmt::If {
            condition: Expr::Compare {
                byte_offset: 0,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(I)),
                right: Box::new(Expr::Integer(3)),
            },
            then_branch: vec![Stmt::LabeledContinue("mix".to_string())],
            else_branch: None,
        },
    ];
    let labelled = module_ir_with(i_lt_n(), i_inc(), body, |l| labeled("mix", l));
    assert!(
        !labelled.contains("for.number_locals.fast.preheader"),
        "a targeted label must keep the generic loop\n{labelled}"
    );
}

// ---------------------------------------------------------------------------
// STR-RECV (NXETAG4): string receivers tested once.
//
// ```ts
// function f(seed: any, n: any) {
//   let h = 8997, i = 0;
//   while (i < n) { h = h ^ seed.charCodeAt(i++); }   // the fnv1a52 ETag shape
//   return h;
// }
// ```
//
// `seed` is never written and read only as the receiver; `n` is a read-only
// operand. The clone tests `Pristine(String)`, the heap tag and the ASCII
// header of `seed` and that `n` is a Number once; inside it the read is the
// index test, the length bound and the byte load.

const R_SEED: u32 = 1;
const R_N: u32 = 2;
const R_H: u32 = 3;
const R_I: u32 = 4;
const R_T: u32 = 5;

fn char_code_at(receiver: u32, index: Expr) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(receiver)),
            property: "charCodeAt".to_string(),
            byte_offset: 0,
            byte_end: 0,
        }),
        args: vec![index],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

/// `h = h ^ seed.charCodeAt(i++)`
fn hash_step() -> Stmt {
    Stmt::Expr(Expr::LocalSet(
        R_H,
        Box::new(bin(
            BinaryOp::BitXor,
            Expr::LocalGet(R_H),
            char_code_at(
                R_SEED,
                Expr::Update {
                    id: R_I,
                    op: UpdateOp::Increment,
                    prefix: false,
                },
            ),
        )),
    ))
}

fn num_let(id: u32, name: &str, value: i64) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Integer(value)),
    }
}

fn string_loop_ir(body: Vec<Stmt>) -> String {
    let mut module = Module::new("string_receiver_loop");
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::String("abc".to_string()), Expr::Integer(3)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![param(R_SEED, "seed", Type::Any), param(R_N, "n", Type::Any)],
        return_type: Type::Any,
        body: vec![
            num_let(R_H, "h", 8997),
            num_let(R_I, "i", 0),
            Stmt::While {
                condition: Expr::Compare {
                    byte_offset: 0,
                    op: CompareOp::Lt,
                    left: Box::new(Expr::LocalGet(R_I)),
                    right: Box::new(Expr::LocalGet(R_N)),
                },
                body,
            },
            Stmt::Return(Some(Expr::LocalGet(R_H)), 0),
        ],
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
    String::from_utf8(compile_module(&module, opts).expect("module compiles"))
        .expect("LLVM IR is UTF-8")
}

#[test]
fn str_recv_tests_the_receiver_once() {
    let ir = string_loop_ir(vec![hash_step()]);
    assert!(
        ir.contains("strrecv.hdr"),
        "STR-RECV: the loop must take the clone with one receiver entry test\n{ir}"
    );
    let fast = blocks_between(&ir, "for.number_locals_fast", "for.number_locals_slow");
    for (what, needle) in [
        (
            "the method dispatch",
            "@js_typed_feedback_native_call_method_by_id",
        ),
        ("the checked entry", "@js_string_m_charCodeAt1"),
        // `emit_unlikely` (the Pristine test) expects false; an arithmetic guard expects true.
        ("a per-read prototype test", "i1 false)"),
        ("the generic compare", "@js_rel_lt"),
    ] {
        assert!(
            !fast.contains(needle),
            "STR-RECV: the clone must not keep {what} ({needle})\n{fast}"
        );
    }
    assert!(
        fast.contains("cca.fast"),
        "STR-RECV: the clone reads the byte inline\n{fast}"
    );
    // Premise: the ordinary loop keeps the per-read receiver dispatch.
    let slow = blocks_between(&ir, "for.number_locals_slow", "for.number_locals.merge");
    assert!(
        slow.contains("i1 false)") || slow.contains("@js_typed_feedback_native_call_method_by_id"),
        "premise: the ordinary loop tests the receiver at every read\n{slow}"
    );
}

#[test]
fn str_recv_declines_a_loop_that_runs_other_code() {
    // `t = seed.length` reads a property: not inert.
    let read_length = Stmt::Expr(Expr::LocalSet(
        R_T,
        Box::new(Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(R_N)),
            property: "length".to_string(),
            byte_offset: 0,
            byte_end: 0,
        }),
    ));
    let body = vec![num_let(R_T, "t", 0), hash_step(), read_length];
    let ir = string_loop_ir(body);
    assert!(
        !ir.contains("strrecv.hdr"),
        "STR-RECV: a loop with another property read keeps the ordinary lowering\n{ir}"
    );
}

#[test]
fn str_recv_declines_a_written_receiver() {
    let rebind = Stmt::Expr(Expr::LocalSet(
        R_SEED,
        Box::new(Expr::String("x".to_string())),
    ));
    let ir = string_loop_ir(vec![hash_step(), rebind]);
    assert!(
        !ir.contains("strrecv.hdr"),
        "STR-RECV: a receiver written in the loop is not tested once\n{ir}"
    );
}

#[test]
fn str_recv_declines_a_non_number_operand() {
    // `h = h + seed.charCodeAt(i++) + n`: `+` with `n` (an unproven read-only
    // local) is admitted only as an entry-tested Number; `h + "x"` is not.
    let concat = Stmt::Expr(Expr::LocalSet(
        R_H,
        Box::new(bin(
            BinaryOp::Add,
            Expr::LocalGet(R_H),
            Expr::String("x".to_string()),
        )),
    ));
    let ir = string_loop_ir(vec![hash_step(), concat]);
    assert!(
        !ir.contains("strrecv.hdr"),
        "STR-RECV: an operand that is not a Number may run program code\n{ir}"
    );
}
