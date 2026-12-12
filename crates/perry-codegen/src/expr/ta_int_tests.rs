//! R-TA-I32-LEAF, R-TA-INT-CMP and R-NOPOLL-RANGE, checked on the emitted IR
//! of source functions whose element sites the facts prove one owner kind
//! (wpfacts `ta_elements`, every site of the module). Each rule has a
//! negative control (`PERRY_TA_INT_SABOTAGE=<rule>` drops its guard) that
//! must turn its test red.
use super::body;
use crate::codegen::{ElisionFacts, ProgramFactsView};
use crate::compile_module;
use perry_hir::{Expr, Module, Stmt};

fn element_sites(e: &Expr, out: &mut Vec<u32>) {
    if let Expr::IndexGet { element_offset, .. } = e {
        out.push(*element_offset);
    }
    perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| element_sites(c, out));
}

fn stmt_sites(stmts: &[Stmt], out: &mut Vec<u32>) {
    for s in stmts {
        perry_hir::walker::stmt_any_expr(s, &mut |e: &Expr| {
            element_sites(e, out);
            false
        });
    }
}

/// `source` compiled with every element site proven an owner of `kind`.
fn ir(source: &str, kind: u8) -> String {
    let ast = perry_parser::parse_typescript(source, "taint.ts").unwrap();
    let m: Module = perry_hir::lower_module(&ast, "taint", "taint.ts").unwrap();
    let mut sites = Vec::new();
    for f in &m.functions {
        stmt_sites(&f.body, &mut sites);
    }
    assert!(!sites.is_empty(), "no element site in the source");
    let mut elision = ElisionFacts::default();
    for site in sites {
        elision.ta_elements.insert(site, kind);
    }
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    String::from_utf8(compile_module(&m, opts).expect("module compiles"))
        .expect("LLVM IR should be UTF-8")
}

/// `br i1 %c, label %<then>.N, label %<miss>.M` lines: a guarded edge into
/// `then` whose failing edge is `miss`.
/// The block a branch target reaches: the call emission puts a stack guard
/// (`stack_guard.call` -> `stack_guard.ok` -> the call's block) in front of a
/// slow arm, so a miss edge is followed through those blocks.
fn reached(f: &str, label: &str) -> String {
    let mut at = label.to_string();
    while at.starts_with("stack_guard.") {
        let body: Vec<&str> = f
            .lines()
            .skip_while(|l| l.trim_end() != format!("{at}:"))
            .skip(1)
            .take_while(|l| !l.trim_end().ends_with(':'))
            .collect();
        let Some(br) = body.iter().rev().find(|l| l.trim().starts_with("br ")) else {
            break;
        };
        let targets: Vec<&str> = br
            .split("label %")
            .skip(1)
            .map(|t| t.trim_end_matches(|c: char| c == ',' || c.is_whitespace()))
            .collect();
        // A guard's branch: overflow (unreachable) or ok; follow ok.
        let Some(next) = targets.iter().find(|t| !t.starts_with("stack_guard.overflow.")) else {
            break;
        };
        at = next.to_string();
    }
    at
}

fn guarded_edges(f: &str, then: &str, miss: &str) -> usize {
    f.lines()
        .filter(|l| {
            let l = l.trim();
            if !l.starts_with("br i1 ") {
                return false;
            }
            let targets: Vec<&str> = l
                .split("label %")
                .skip(1)
                .map(|t| t.trim_end_matches(|c: char| c == ',' || c.is_whitespace()))
                .collect();
            targets.len() == 2
                && targets[0].starts_with(&format!("{then}."))
                && reached(f, targets[1]).starts_with(&format!("{miss}."))
        })
        .count()
}

fn sabotaged_run(test: &str, rule: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("expr::typed_element_tests::ta_int::{test}"),
            "--nocapture",
        ])
        .env("PERRY_TA_INT_SABOTAGE", rule)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("running 1 test"),
        "the sabotaged run did not find {test}"
    );
    assert!(
        !child.status.success(),
        "{test} must fail with its guard dropped ({rule})"
    );
}

const LEAF: &str = r#"
export function leaf(a: any, i: number): number { return (a[i] | 0) + (a[i] >>> 0); }
"#;

/// R1: each read under `|` / `>>>` is the int-kind arm: bounds-guarded load
/// of the lane, widened to i32, with the one `[[Get]]` exit, and no generic
/// any-receiver read.
#[test]
fn bitwise_reads_take_the_int_lane() {
    for (kind, lane, widen) in [
        (0u8, "load i8", Some("sext i8")),
        (1, "load i8", Some("zext i8")),
        (2, "load i16", Some("sext i16")),
        (3, "load i16", Some("zext i16")),
        (4, "load i32", None),
        (5, "load i32", None),
        (8, "load i8", Some("zext i8")),
    ] {
        let ir = ir(LEAF, kind);
        let f = body(&ir, "leaf");
        assert_eq!(
            guarded_edges(f, "tael.get.load", "tael.i32.slow"),
            2,
            "kind {kind}: each read needs its bounds-guarded edge:\n{f}"
        );
        assert!(f.contains(lane), "kind {kind}: no `{lane}`:\n{f}");
        if let Some(widen) = widen {
            assert!(
                f.contains(&format!("{widen} ")) && f.contains(" to i32"),
                "kind {kind}: lane not widened with `{widen}`:\n{f}"
            );
        }
        assert!(f.contains("call double @js_dyn_index_get("));
        for generic in ["arrlike.u8.brand", "tav.width", "@js_object_get_index_polymorphic("] {
            assert!(!f.contains(generic), "kind {kind}: generic `{generic}` remains");
        }
    }
    // A float kind keeps the existing lowering.
    let ir = ir(LEAF, 6);
    assert!(!body(&ir, "leaf").contains("tael.i32.slow"));
}

#[test]
fn bitwise_leaf_without_its_bounds_test_goes_red() {
    sabotaged_run("bitwise_reads_take_the_int_lane", "r1");
}
