//! Rooting coverage for the spread argument-bundle accumulator (#7664).
//!
//! # What is asserted, and why it cannot pass vacuously
//!
//! **Ordering, never slot counts.** The harness is slice 7's and the reason is
//! slice 8's, restated because it is the trap this file would otherwise fall
//! into: on the DEFAULT build `reserve_shadow_slot` hands back a stack-map
//! index, no `js_shadow_frame_enter` is emitted, and **no `js_gc_temp_root_*`
//! call is emitted either** — the pooled-alloca lowering is a plain
//! `store`/`load` pair. So `temp_root_calls(ir) > 0` reads **zero** here and a
//! test built on it would assert nothing at all. The property that is visible
//! in all three lowerings (pooled alloca, shadow frame, FFI fallback) is
//! **where the accumulator operand is defined**: below the allocating call, or
//! above it.
//!
//! **Every fold is checked, not the first one.** `require_call_line` returns
//! the first match; a bundle emits one `js_array_concat` per spread source, and
//! checking only the first would leave a partially-fixed loop green. [`assert_every_fold_rereads_the_accumulator`]
//! walks them all.
//!
//! # The window, and why it is never empty
//!
//! `js_array_like_to_array` allocates unconditionally. An `Expr::CallSpread`
//! has at least one spread source by construction, so every bundle has at least
//! one allocating call between `js_array_alloc` and the `js_array_concat` that
//! consumes the accumulator. That is why these tests use INERT operands
//! (`Expr::Number`) in one arm: the hazard does not need a user callback to
//! exist, and an operands-only "can this collect?" predicate answers `false`
//! for `f(...[1, 2])` while the accumulator is still at risk.

use perry_hir::types::Type;
use perry_hir::{CallArg, Expr, Function, Module as HirModule, Stmt};

use super::slice7_rooting_tests::allocating;

/// Compile a one-function module whose body is `stmts` and return its LLVM IR.
///
/// A local copy rather than a re-export: `compile_body` is private to slice 7
/// and duplicating six fields is cheaper than widening its visibility for one
/// caller.
fn compile_body(name: &str, body: Vec<Stmt>) -> String {
    let mut hir = HirModule::new(name);
    hir.functions.push(Function {
        byte_offset: 0,
        id: 0,
        name: "build".to_string(),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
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
    });
    let opts = crate::CompileOptions {
        emit_ir_only: true,
        ..Default::default()
    };
    let bytes = crate::compile_module(&hir, opts).expect("test module compiles");
    String::from_utf8(bytes).expect("LLVM IR is UTF-8")
}

/// Line indices of every non-`declare` call to `callee`.
fn call_lines(ir: &str, callee: &str) -> Vec<usize> {
    let needle = format!("@{callee}(");
    ir.lines()
        .enumerate()
        .filter(|(_, l)| l.contains(&needle) && !l.trim_start().starts_with("declare"))
        .map(|(i, _)| i)
        .collect()
}

/// The register passed as argument 0 of the call on `line`.
fn first_operand(ir: &str, line: usize) -> String {
    let text = ir.lines().nth(line).expect("line index came from this IR");
    let args = text
        .rsplit_once('(')
        .unwrap_or_else(|| panic!("call has no argument list: {text}"))
        .1;
    args.split(',')
        .next()
        .expect("a call has at least one argument")
        .trim()
        .rsplit(' ')
        .next()
        .expect("an operand is a type followed by a register")
        .trim_end_matches(')')
        .to_string()
}

fn definition_line(ir: &str, reg: &str) -> Option<usize> {
    let prefix = format!("{reg} = ");
    ir.lines().position(|l| l.trim_start().starts_with(&prefix))
}

/// The register passed as argument `n` of the call on `line`.
fn nth_operand(ir: &str, line: usize, n: usize) -> String {
    let text = ir.lines().nth(line).expect("line index came from this IR");
    let args = text
        .split_once('(')
        .unwrap_or_else(|| panic!("call has no argument list: {text}"))
        .1;
    args.split(',')
        .nth(n)
        .unwrap_or_else(|| panic!("call has no argument {n}: {text}"))
        .trim()
        .rsplit(' ')
        .next()
        .expect("an operand is a type followed by a register")
        .trim_end_matches(')')
        .to_string()
}

/// Every spread fold `js_array_spread_append(acc, part)` in `ir` must read an
/// accumulator register defined BELOW `part`'s definition.
///
/// That is the whole invariant. Evaluating the spread operand allocates (an
/// array literal, a call); a register defined above it and used below it is
/// the `unrooted:alloc` hazard `--statepoints --moving-only` reports, because
/// nothing in its cast chain appears in that safepoint's live bundle.
fn assert_every_fold_rereads_the_accumulator(ir: &str, what: &str) {
    let folds = call_lines(ir, "js_array_spread_append");
    assert!(
        !folds.is_empty(),
        "{what}: no js_array_spread_append in the emitted IR, so this test asserts \
         nothing about the bundle it was written for. The lowering changed \
         shape — re-aim the test rather than deleting it.\n{ir}"
    );
    for fold in folds {
        let acc = nth_operand(ir, fold, 0);
        let part = nth_operand(ir, fold, 1);
        let def = definition_line(ir, &acc)
            .unwrap_or_else(|| panic!("{what}: no definition for the accumulator {acc} in:\n{ir}"));
        let window = definition_line(ir, &part).unwrap_or_else(|| {
            panic!("{what}: no definition for the spread part {part} in:\n{ir}")
        });
        assert!(
            def > window,
            "{what}: js_array_spread_append at line {fold} reads {acc}, defined at line {def}, \
             ABOVE the spread operand {part} (line {window}). Evaluating it allocates, \
             so an evacuating minor relocates the half-built argument array and \
             the append writes from-space. The accumulator must be rooted above the window \
             and re-read below it.\n{ir}"
        );
    }
}

/// `cb(...spread, regular)` — a regular argument AFTER a spread, which forces
/// the source-ordered single-array path (`interleaved`).
#[test]
fn an_interleaved_spread_bundle_rereads_its_accumulator_below_the_array_conversion() {
    let ir = compile_body(
        "interleaved_spread",
        vec![Stmt::Expr(Expr::CallSpread {
            byte_offset: 0,
            byte_end: 0,
            callee: Box::new(allocating("cb")),
            args: vec![
                CallArg::Spread(allocating("a")),
                CallArg::Expr(allocating("b")),
                CallArg::Spread(allocating("c")),
            ],
            type_args: Vec::new(),
            callee_text: None,
        })],
    );
    assert_every_fold_rereads_the_accumulator(&ir, "interleaved spread bundle");
}

/// `cb(...a, ...b)` — two spread sources and no regular argument, which takes
/// the multi-spread marshalling arm instead.
#[test]
fn a_multi_spread_bundle_rereads_its_accumulator_below_the_array_conversion() {
    let ir = compile_body(
        "multi_spread",
        vec![Stmt::Expr(Expr::CallSpread {
            byte_offset: 0,
            byte_end: 0,
            callee: Box::new(allocating("cb")),
            args: vec![
                CallArg::Spread(allocating("a")),
                CallArg::Spread(allocating("b")),
            ],
            type_args: Vec::new(),
            callee_text: None,
        })],
    );
    assert_every_fold_rereads_the_accumulator(&ir, "multi-spread bundle");
}

/// #7803 — `new F(...args, src)`, the zod `Doc.compile` shape that corrupted
/// the heap. `NewDynamicSpread` carried a private copy of the bundling loop
/// with the accumulator in a bare register; `js_array_push_f64` through its
/// pre-move address wrote a NaN-boxed string over recycled from-space bytes,
/// which is where every 0x7FFF-high-half garbage header in the #7803 latch
/// reports came from. The arm now routes through `bundle_args_rooted`; this
/// pins the ordering that IS the fix.
#[test]
fn a_spread_new_bundle_rereads_its_accumulator_below_the_array_conversion() {
    let ir = compile_body(
        "spread_new",
        vec![Stmt::Expr(Expr::NewDynamicSpread {
            byte_end: 0,
            callee: Box::new(allocating("f")),
            args: vec![
                CallArg::Spread(allocating("xs")),
                CallArg::Expr(allocating("s")),
            ],
            byte_offset: 0,
            callee_text: None,
        })],
    );
    // Liveness first: the arm under test must have lowered at all.
    assert_eq!(
        call_lines(&ir, "js_new_function_construct_apply").len(),
        1,
        "spread-new did not dispatch through js_new_function_construct_apply, so \
         nothing below tests the NewDynamicSpread arm.\n{ir}"
    );
    assert_every_fold_rereads_the_accumulator(&ir, "spread-new bundle");
}

/// #7803's second half in the same arm: the CALLEE outlives the bundle. Same
/// defect `8842a0be4` fixed in this file's two non-spread construct arms —
/// this arm was not among the three. The callee register the apply dispatch
/// reads must be defined BELOW the last collection point of the bundling,
/// which can only happen if it was rooted above the window and re-read below.
#[test]
fn a_spread_new_rereads_its_callee_below_the_bundle() {
    let ir = compile_body(
        "spread_new_callee",
        vec![Stmt::Expr(Expr::NewDynamicSpread {
            byte_end: 0,
            callee: Box::new(allocating("f")),
            args: vec![
                CallArg::Spread(allocating("xs")),
                CallArg::Expr(allocating("s")),
            ],
            byte_offset: 0,
            callee_text: None,
        })],
    );
    let dispatches = call_lines(&ir, "js_new_function_construct_apply");
    assert_eq!(dispatches.len(), 1, "no spread-new dispatch in:\n{ir}");
    let dispatch = dispatches[0];
    let callee = first_operand(&ir, dispatch);
    let def = definition_line(&ir, &callee)
        .unwrap_or_else(|| panic!("no definition for the callee {callee} in:\n{ir}"));
    let last_window = call_lines(&ir, "js_array_spread_append")
        .into_iter()
        .chain(call_lines(&ir, "js_array_push_f64"))
        .filter(|&l| l < dispatch)
        .max()
        .unwrap_or_else(|| panic!("no bundling window above the dispatch in:\n{ir}"));
    assert!(
        def > last_window,
        "spread-new reads callee {callee}, defined at line {def}, ABOVE the last \
         bundling collection point at line {last_window}. An evacuating minor \
         anywhere in the bundle relocates the callee and the construct dispatches \
         a from-space address. The callee must be rooted above the window and \
         re-read below it.\n{ir}"
    );
}

/// ★ The operands are INERT — `[1, 2]` and `3` cannot run user code — and the
/// accumulator still has to be rooted, because `js_array_like_to_array` itself
/// allocates.
///
/// This is the arm that pins the `protect` predicate. An operands-only "can
/// anything here collect?" test answers `false` for this program, which is the
/// answer `rooting::any_operand_may_collect` gives on its own; the bundle
/// disjoins the spread-present test precisely so this case still roots.
#[test]
fn an_all_inert_spread_bundle_still_roots_its_accumulator() {
    let ir = compile_body(
        "inert_spread",
        vec![Stmt::Expr(Expr::CallSpread {
            byte_offset: 0,
            byte_end: 0,
            callee: Box::new(allocating("cb")),
            args: vec![
                CallArg::Spread(Expr::Array(
                    vec![Expr::Number(1.0), Expr::Number(2.0)],
                    None,
                )),
                CallArg::Expr(Expr::Number(3.0)),
                CallArg::Spread(Expr::Array(vec![Expr::Number(4.0)], None)),
            ],
            type_args: Vec::new(),
            callee_text: None,
        })],
    );
    assert_every_fold_rereads_the_accumulator(&ir, "all-inert spread bundle");
}
