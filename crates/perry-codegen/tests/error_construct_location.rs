//! ERRLINE1: a `new Error(...)` (and every native Error kind) carries its
//! source byte offset in HIR, and under `--debug-symbols` codegen marks that
//! line right before the runtime call that builds the error. The runtime reads
//! an error's `.stack` line from the innermost JS frame's return address
//! through the DWARF line table, so the construct call has to carry the
//! construct's own line, not the line of the nearest earlier marked
//! expression (node prints the `new` line). A Windows program walks no native
//! frames: there the line is stored before the construct call.
//!
//! Asserted on the emitted LLVM IR: the last line marker, or store, before
//! each construct call names that construct's line; without `--debug-symbols`
//! neither is emitted (the default build is unchanged).

use perry_codegen::{CompileOptions, compile_module};
use perry_hir::{Expr, Module, ModuleInitKind, Stmt};

/// One construct per line: line N starts at byte index 4 * (N - 1), and a
/// HIR byte offset is 1-based (`span.lo`), so line N is offset 4 * N - 3.
const SRC: &str = "e1;\ne2;\ne3;\ne4;\ne5;\ne6;\ne7;\ne8;\n";

fn line(n: u32) -> u32 {
    4 * n - 3
}

fn s(v: &str) -> Box<Expr> {
    Box::new(Expr::String(v.to_string()))
}

fn module() -> Module {
    let mut m = Module::new("err.ts");
    m.init = vec![
        Stmt::Expr(Expr::ErrorNew(Some(s("a")), line(2))),
        Stmt::Expr(Expr::ErrorNew(None, line(3))),
        Stmt::Expr(Expr::TypeErrorNew(s("b"), line(4))),
        Stmt::Expr(Expr::RangeErrorNew(s("c"), line(5))),
        Stmt::Expr(Expr::ErrorNewWithCause {
            message: s("d"),
            cause: s("e"),
            byte_offset: line(6),
        }),
        Stmt::Expr(Expr::ErrorNewWithOptions {
            kind: 1,
            message: s("f"),
            options: Box::new(Expr::Undefined),
            byte_offset: line(7),
        }),
        Stmt::Expr(Expr::AggregateErrorNew {
            errors: Box::new(Expr::Undefined),
            message: s("g"),
            options: None,
            byte_offset: line(8),
        }),
    ];
    m.init_kind = ModuleInitKind::Eager;
    m
}

const FRAMES_WALKED: &str = "x86_64-unknown-linux-gnu";
const NO_FRAMES: &str = "x86_64-pc-windows-msvc";

fn opts(debug: bool, target: &str) -> CompileOptions {
    CompileOptions {
        target: Some(target.to_string()),
        emit_ir_only: true,
        is_entry_module: true,
        program_is_synchronous: true,
        output_type: "executable".to_string(),
        debug_locations: debug,
        module_source: debug.then(|| SRC.to_string()),
        ..Default::default()
    }
}

fn ir(debug: bool, target: &str) -> String {
    String::from_utf8(compile_module(&module(), opts(debug, target)).unwrap()).expect("IR is UTF-8")
}

/// The line of the last `; perrydbg` marker before byte `at` of `ir`.
fn marked_line_before(ir: &str, at: usize) -> Option<u32> {
    let head = &ir[..at];
    let m = head.rfind("; perrydbg ")?;
    head[m + "; perrydbg ".len()..]
        .split(' ')
        .next()?
        .parse()
        .ok()
}

/// The line the last call-site store before byte `at` of `ir` stores.
fn stored_line_before(ir: &str, at: usize) -> Option<u32> {
    let head = &ir[..at];
    let store = &head[head.rfind("call void @js_set_call_location(")?..];
    let args = store.split(')').next()?;
    args.rsplit("i32 ").next()?.parse().ok()
}

#[test]
fn each_error_construct_carries_its_own_line() {
    let (walked, stored) = (ir(true, FRAMES_WALKED), ir(true, NO_FRAMES));
    assert!(!walked.contains("call void @js_set_call_location("));
    let calls = [
        ("call i64 @js_error_new_from_value(", 2),
        ("call i64 @js_error_new(", 3),
        ("call i64 @js_error_new_kind_from_value(i32 1,", 4),
        ("call i64 @js_error_new_kind_from_value(i32 2,", 5),
        ("call i64 @js_error_new_with_cause_from_value(", 6),
        ("call i64 @js_error_new_kind_with_options_from_value(", 7),
        ("call i64 @js_aggregateerror_new_full(", 8),
    ];
    for (call, want) in calls {
        type LineBefore = fn(&str, usize) -> Option<u32>;
        for (ir, line_before) in [
            (&walked, marked_line_before as LineBefore),
            (&stored, stored_line_before),
        ] {
            let at = ir
                .find(call)
                .unwrap_or_else(|| panic!("expected `{call}` in IR:\n{ir}"));
            assert_eq!(
                line_before(ir, at),
                Some(want),
                "`{call}` must follow line {want}:\n{ir}"
            );
        }
    }
}

#[test]
fn no_marker_without_debug_symbols() {
    for target in [FRAMES_WALKED, NO_FRAMES] {
        let ir = ir(false, target);
        assert!(ir.contains("call i64 @js_error_new_from_value("), "{ir}");
        assert!(
            !ir.contains("; perrydbg ") && !ir.contains("call void @js_set_call_location("),
            "no line in a default build:\n{ir}"
        );
    }
}
