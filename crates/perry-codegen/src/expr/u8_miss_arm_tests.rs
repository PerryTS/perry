//! The miss arm of R-U8-ARITH (`expr::u8_arith::MissArm`), checked on the
//! emitted IR of
//! `sub(b: Uint8Array, n) { let i = 0; while (i < n) { b[i] = b[i] - b[i - 1]; i = i + 1 } }`
//! with every access proven (R-TA-SITE).
use super::{body, function, param};
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Module, ModuleInitKind, Stmt};

const READ_A: u32 = 31;
const READ_B: u32 = 33;
const STORE: u32 = 35;

fn binary(op: BinaryOp, left: Expr, right: Expr) -> Expr {
    Expr::Binary {
        op,
        left: Box::new(left),
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn read(element_offset: u32, index: Expr) -> Expr {
    Expr::IndexGet {
        element_offset,
        byte_offset: 0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(1)),
        index: Box::new(index),
    }
}

fn module() -> Module {
    let i = || Expr::LocalGet(4);
    let value = binary(
        BinaryOp::Sub,
        read(READ_A, i()),
        read(READ_B, binary(BinaryOp::Sub, i(), Expr::Number(1.0))),
    );
    let f = function(
        10,
        "sub",
        vec![
            param(1, "b", Type::Named("Uint8Array".to_string())),
            param(2, "n", Type::Number),
        ],
        vec![
            Stmt::Let {
                lexical: true,
                byte_offset: 0,
                id: 4,
                name: "i".to_string(),
                ty: Type::Number,
                mutable: true,
                init: Some(Expr::Number(0.0)),
            },
            Stmt::While {
                condition: Expr::Compare {
                    op: CompareOp::Lt,
                    left: Box::new(i()),
                    right: Box::new(Expr::LocalGet(2)),
                    byte_offset: 0,
                },
                body: vec![
                    Stmt::Expr(Expr::IndexSet {
                        element_offset: STORE,
                        byte_offset: 0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(1)),
                        index: Box::new(i()),
                        value: Box::new(value),
                    }),
                    Stmt::Expr(Expr::LocalSet(
                        4,
                        Box::new(binary(BinaryOp::Add, i(), Expr::Number(1.0))),
                    )),
                ],
            },
        ],
    );
    let mut m = Module::new("u8_miss_arm.ts");
    m.functions = vec![f];
    m.init_kind = ModuleInitKind::Eager;
    m
}

fn compile() -> anyhow::Result<String> {
    let mut elision = ElisionFacts::default();
    for site in [READ_A, READ_B, STORE] {
        elision.ta_elements.insert(site, 1);
    }
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    Ok(String::from_utf8(compile_module(&module(), opts)?).expect("LLVM IR should be UTF-8"))
}

/// The lines of the block whose label starts with `prefix`.
fn block<'a>(f: &'a str, prefix: &str) -> Vec<&'a str> {
    f.lines()
        .skip_while(|l| !l.starts_with(prefix))
        .take_while(|l| !l.is_empty() && (l.starts_with(prefix) || !l.ends_with(':')))
        .collect()
}

/// One exit store per statement, reached from both reads' exits, and it
/// joins behind the hot store; no miss flag is left in the hot path.
#[test]
fn the_exits_share_one_store_and_the_hot_path_has_no_flag() {
    let ir = compile().expect("module compiles");
    let f = body(&ir, "sub");
    let stores = f.lines().filter(|l| l.starts_with("u8.miss.store")).count();
    assert_eq!(stores, 1, "{f}");
    let entries = f
        .lines()
        .filter(|l| l.trim_start().starts_with("br label %u8.miss.store"))
        .count();
    assert_eq!(entries, 2, "both reads finish in the exit's store:\n{f}");
    assert!(!f.contains("phi i1 [ false"), "a miss flag is left:\n{f}");
    let store = block(f, "u8.miss.store");
    let calls: Vec<_> = store.iter().filter(|l| l.contains("@js_")).collect();
    assert_eq!(calls.len(), 1, "{store:#?}");
    assert!(calls[0].contains("@js_dyn_index_set_strict"), "{store:#?}");
    assert!(
        store
            .last()
            .is_some_and(|l| l.contains("br label %u8.miss.end")),
        "{store:#?}"
    );
}

/// The exit's blocks are inside the loop's live hold region: the `[[Set]]`
/// refreshes the hold like any other call, and the region proof refuses a
/// call in the exit's store that does not.
#[test]
fn the_exit_is_inside_the_live_hold_region() {
    let ir = compile().expect("module compiles");
    let f = body(&ir, "sub");
    assert!(
        f.contains("; ta.hold.entry"),
        "the loop holds nothing:\n{f}"
    );
    let store = block(f, "u8.miss.store");
    assert!(
        store.iter().any(|l| l.contains("; ta.hold.refresh")),
        "{store:#?}"
    );

    crate::expr::u8_arith::INJECT_RAW_CALL.with(|c| c.set(true));
    let result = compile();
    crate::expr::u8_arith::INJECT_RAW_CALL.with(|c| c.set(false));
    let err = match result {
        Ok(_) => panic!("a raw call in the exit's store compiled"),
        Err(e) => format!("{e:#}"),
    };
    assert!(
        err.contains("R-TA-HOLD region proof failed")
            && err.contains("u8.miss.store")
            && err.contains("@js_gc_collect"),
        "unexpected error: {err}"
    );
}
