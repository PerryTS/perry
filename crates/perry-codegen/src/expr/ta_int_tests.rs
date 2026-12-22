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
            .map(|t| {
                t.split(|c: char| c == ',' || c.is_whitespace())
                    .next()
                    .unwrap_or("")
            })
            .collect();
        // A guard's branch: overflow (unreachable) or ok; follow ok.
        let Some(next) = targets
            .iter()
            .find(|t| !t.starts_with("stack_guard.overflow."))
        else {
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
                .map(|t| {
                    t.split(|c: char| c == ',' || c.is_whitespace())
                        .next()
                        .unwrap_or("")
                })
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
        for generic in [
            "arrlike.u8.brand",
            "tav.width",
            "@js_object_get_index_polymorphic(",
        ] {
            assert!(
                !f.contains(generic),
                "kind {kind}: generic `{generic}` remains"
            );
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

const CMP: &str = r#"
export function cmp(a: any, b: any, i: number): number {
  if (a[i] !== b[i]) return 1;
  if (a[i] >= 2147483648) return 2;
  if (-1 < b[i]) return 3;
  return 0;
}
"#;

/// R2: integer element compares are one `icmp` of the lanes widened to i64,
/// every read bounds-guarded into the compare's own slow arm; no `fcmp uno`
/// NaN test on the fused path.
#[test]
fn int_element_compares_are_integer_compares() {
    for (kind, widen) in [
        (1u8, "zext i8"),
        (0, "sext i8"),
        (4, "sext i32"),
        (5, "zext i32"),
    ] {
        let ir = ir(CMP, kind);
        let f = body(&ir, "cmp");
        assert!(
            guarded_edges(f, "tael.get.load", "tael.icmp.slow") >= 4,
            "kind {kind}: each fused read needs its bounds-guarded edge:\n{f}"
        );
        assert!(
            f.contains("icmp ne i64"),
            "kind {kind}: no fused `!==`:\n{f}"
        );
        assert!(
            f.contains(", 2147483648\n") && f.contains("icmp sge i64"),
            "kind {kind}: no fused `>=` against the constant:\n{f}"
        );
        assert!(
            f.contains("icmp slt i64 -1, "),
            "kind {kind}: no fused `-1 <`:\n{f}"
        );
        assert!(f.contains(&format!("{widen} ")) && f.contains(" to i64"));
    }
    // A float kind keeps the existing lowering.
    let ir = ir(CMP, 7);
    assert!(!body(&ir, "cmp").contains("tael.icmp.slow"));
}

#[test]
fn int_compare_without_its_bounds_test_goes_red() {
    sabotaged_run("int_element_compares_are_integer_compares", "r2");
}

const CMP_VALUES: &str = r#"
export function vals(a: any, b: any, i: number): number {
  const lt = a[i] < b[i];
  const eq = a[i] == 7;
  let n = 0;
  if (lt) n += 1;
  if (eq) n += 2;
  if (a[i] <= b[i]) n += 4;
  return n;
}
"#;

fn labels(f: &str, block: &str) -> usize {
    f.lines()
        .filter(|l| l.starts_with(&format!("{block}.")) && l.trim_end().ends_with(':'))
        .count()
}

/// R2's slow arm is the generic compare and never the rule again: every
/// fused compare (in branch position and in value position) has exactly one
/// slow arm, one join only where its value is kept (a branch takes both
/// arms' bits itself, R-TA-INT-CMP-BRANCH), and no slow arm branches into
/// another slow arm.
/// Before the fix the slow arm re-entered the rule for the same compare and
/// the compiler overflowed its stack here.
#[test]
fn int_compare_slow_arm_does_not_reenter_the_rule() {
    for (src, name, fused, joins) in [(CMP, "cmp", 3usize, 0usize), (CMP_VALUES, "vals", 3, 2)] {
        let ir = ir(src, 1);
        let f = body(&ir, name);
        assert_eq!(
            labels(f, "tael.icmp.slow"),
            fused,
            "{name}: slow arms:\n{f}"
        );
        assert_eq!(labels(f, "tael.icmp.done"), joins, "{name}: joins:\n{f}");
        let mut in_slow = false;
        for l in f.lines() {
            if l.starts_with("tael.icmp.slow.") {
                in_slow = true;
            } else if !l.starts_with(' ') && l.trim_end().ends_with(':') {
                in_slow = false;
            } else if in_slow {
                assert!(
                    !l.contains("label %tael.icmp.slow."),
                    "{name}: a slow arm re-entered the rule:\n{f}"
                );
            }
        }
    }
}

const LOOP: &str = r#"
export function same(a: any, b: any, start: number, end: number): number {
  for (let at = start; at < end; at++) { if (a[at] !== b[at]) return 0; }
  return 1;
}
"#;

/// R4: the call-free copy tests `start` and `end` once against both
/// receivers' lengths (`nopoll.ranged`), and its counter reads then branch to
/// their loads unconditionally.
#[test]
fn counted_copy_tests_its_range_once() {
    let ir = ir(LOOP, 5);
    let f = body(&ir, "same");
    assert!(f.contains("nopoll.ranged"), "no entry range test:\n{f}");
    let entry = f
        .lines()
        .position(|l| l.contains("label %nopoll.ranged.") && l.trim().starts_with("br i1 "))
        .expect("the entry test branches to the ranged copy");
    let window = f.lines().take(entry).collect::<Vec<_>>();
    assert!(
        window
            .iter()
            .rev()
            .take(16)
            .any(|l| l.contains("fcmp ole double")),
        "the entry test must compare `end` with a length:\n{f}"
    );
    let unconditional = f
        .lines()
        .filter(|l| l.trim().starts_with("br label %tael.get.load."))
        .count();
    assert!(
        unconditional >= 2,
        "the ranged reads keep a bounds test:\n{f}"
    );
}

#[test]
fn counted_copy_without_its_range_test_goes_red() {
    sabotaged_run("counted_copy_tests_its_range_once", "r4");
}

/// Ids of the `let` bindings called `name`, at any depth.
fn let_ids(stmts: &[Stmt], name: &str, out: &mut Vec<u32>) {
    for s in stmts {
        if let Stmt::Let { id, name: n, .. } = s {
            if n == name {
                out.push(*id);
            }
        }
        perry_hir::walker::stmt_for_each_child(s, &mut |c| {
            let_ids(std::slice::from_ref(c), name, out)
        });
    }
}

/// R-KEY-INTEGRAL and R-KEY-I32-SOURCE: a cursor `p` with an interval past
/// 2^53, stepped by `p++` as the key of a load in a counted loop. The
/// loop's integer copy holds `p` in an i32 slot, so its key is that i32: no
/// conversion. The Number copy holds a double, which converts once, to i64.
#[test]
fn an_integral_key_made_from_an_i32_is_that_i32() {
    let source = "function f(a: any, c: any, n: number) { let p = c.len; let s = 0; \
                  for (let i = 0; i < n; i++) { s = s + a[p++]; } c.len = p; return s; } \
                  console.log(f);";
    let ast = perry_parser::parse_typescript(source, "takey.ts").unwrap();
    let m: Module = perry_hir::lower_module(&ast, "takey", "takey.ts").unwrap();
    let mut sites = Vec::new();
    let mut cursor = Vec::new();
    for f in &m.functions {
        stmt_sites(&f.body, &mut sites);
        let_ids(&f.body, "p", &mut cursor);
    }
    assert!(!sites.is_empty() && cursor.len() == 1);
    let mut elision = ElisionFacts::default();
    for site in sites {
        elision.ta_elements.insert(site, 1);
    }
    elision.number_inputs.insert(cursor[0]);
    elision.integral_inputs.insert(cursor[0]);
    let mut opts = crate::expr::class_field_barrier_tests::ir_opts();
    opts.target = Some("x86_64-unknown-linux-gnu".to_string());
    opts.program_facts = ProgramFactsView {
        elision: std::sync::Arc::new(elision),
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&m, opts).expect("module compiles")).unwrap();
    let f = body(&ir, "f");
    // The block holding the key of each copy: from the copy's body label to
    // the branch of the bounds test.
    let key_of = |copy: &str| -> &str {
        let start = f
            .find(&format!("\nfor.iv.{copy}.body."))
            .unwrap_or_else(|| panic!("no {copy} copy:\n{f}"));
        let end = f[start..]
            .find("label %tael.get.load")
            .expect("inline load");
        &f[start..start + end]
    };
    let fast = key_of("fast");
    assert!(
        fast.contains("icmp ult i32 ") && !fast.contains("cvttsd2si") && !fast.contains("fptosi"),
        "the integer copy converts its i32 cursor:\n{fast}"
    );
    let slow = key_of("slow");
    assert!(
        slow.contains("@llvm.x86.sse2.cvttsd2si64(") && !slow.contains("fptosi"),
        "the Number copy converts its cursor once:\n{slow}"
    );
}
