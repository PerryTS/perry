//! A `var` read in a loop before its declarator (VARREAD1). The HIR hoists
//! the binding (`let x = undefined` at the top of the body) and keeps the
//! declarator `var x = e` as a `Stmt::Let` of the same local where it
//! stands. That declarator writes the binding the next iteration's read
//! sees (ECMA-262 14.3.2.1, 14.7.4.3 ForBodyEvaluation): entering the loop
//! must end the hoisted `undefined` version for the reads in it
//! (`Gen::narrow_enter_loop`, `stmt_writes`). Before, the reads kept seeing
//! only `undefined`: `(x ?? 0)` was proven 0 and the sum `s` an int32 0.
use super::*;

/// `name -> int_range` of the program's locals (the first local of that
/// name in the HIR) under `cfg`.
fn ranges(src: &str, cfg: FactsConfig) -> std::collections::HashMap<String, Option<(i64, i64)>> {
    let mut cfg = cfg;
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(!pf.stats.aborted, "the solve completes: {:?}", pf.stats);
    let mb = pf.bindings_for("t.ts").expect("module bindings");
    let text = format!("{hir:?}");
    let mut names: std::collections::HashMap<u32, String> = Default::default();
    let mut rest = text.as_str();
    while let Some(i) = rest.find("Let { id: ") {
        rest = &rest[i + "Let { id: ".len()..];
        let num: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let (Ok(id), Some(j)) = (num.parse::<u32>(), rest.find("name: \"")) {
            let name: String = rest[j + 7..].chars().take_while(|c| *c != '"').collect();
            names.entry(id).or_insert(name);
        }
    }
    let mut out = std::collections::HashMap::new();
    for (id, b) in &mb.locals {
        if let Some(name) = names.get(id) {
            out.entry(name.clone()).or_insert(b.int_range);
        }
    }
    out
}

/// `f(a)` sums what `x` held before this iteration's declarator ran.
fn program(f: &str) -> String {
    format!(
        "function nums(n: number): number[] {{ const a: number[] = []; for (let i = 0; i < n; i++) a.push(i + 0.5); return a; }}\n{f}\nconsole.log(f(nums(100)));\n"
    )
}

/// The shapes main proved wrong (each printed a truncated sum; Node prints
/// the fractions): the read of `x` before `var x = a[k]` in the same loop.
const READ_BEFORE_DECL: &[(&str, &str)] = &[
    (
        "for, ??",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); var x = a[k]; } return s; }",
    ),
    (
        "for, x === undefined ?:",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + (x === undefined ? 0 : x); var x: any = a[k]; } return s; }",
    ),
    (
        "while",
        "function f(a: number[]): any { let s = 0; let k = 0; while (k < a.length) { s = s + ((x as any) ?? 0); var x = a[k]; k++; } return s; }",
    ),
    (
        "do-while",
        "function f(a: number[]): any { let s = 0; let k = 0; do { s = s + ((x as any) ?? 0); var x = a[k]; k++; } while (k < a.length); return s; }",
    ),
    (
        "continue between",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); if (k % 7 === 3) continue; var x = a[k]; } return s; }",
    ),
    (
        "break between",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); if (k > 90) break; var x = a[k]; } return s; }",
    ),
    (
        "declarator in one branch",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); if (k % 2 === 0) { var x = a[k]; } } return s; }",
    ),
    (
        "declarator in try/finally",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); try { var x = a[k]; } finally { s = s + 0; } } return s; }",
    ),
    (
        "labeled continue",
        "function f(a: number[]): any { let s = 0; outer: for (let r = 0; r < 2; r++) { for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); var x = a[k]; if (k > 50) continue outer; } } return s; }",
    ),
    (
        "declared twice",
        "function f(a: number[]): any { let s = 0; var x = 0; for (let k = 0; k < a.length; k++) { s = s + x; var x = a[k]; } return s; }",
    ),
];

/// Shapes that were right on main: the write is an assignment, the read
/// follows the declarator, or the local is captured.
const CONTROLS: &[(&str, &str)] = &[
    (
        "var outside, assigned",
        "function f(a: number[]): any { let s = 0; var x: any; for (let k = 0; k < a.length; k++) { s = s + (x ?? 0); x = a[k]; } return s; }",
    ),
    (
        "let outside, assigned",
        "function f(a: number[]): any { let s = 0; let x: any; for (let k = 0; k < a.length; k++) { s = s + (x ?? 0); x = a[k]; } return s; }",
    ),
    (
        "read after the declarator",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { var x = a[k]; s = s + x; } return s; }",
    ),
    (
        "var without initializer, assigned",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + ((x as any) ?? 0); var x: any; x = a[k]; } return s; }",
    ),
    (
        "read in a closure",
        "function f(a: number[]): any { let s = 0; for (let k = 0; k < a.length; k++) { s = s + (() => (x as any) ?? 0)(); var x = a[k]; } return s; }",
    ),
];

#[test]
fn a_var_read_before_its_declarator_in_a_loop_sees_the_last_iteration() {
    // `s` sums `k + 0.5` values: no integer interval.
    let wrong: Vec<String> = READ_BEFORE_DECL
        .iter()
        .chain(CONTROLS)
        .filter_map(|(shape, f)| {
            let r = ranges(&program(f), FactsConfig::default());
            (r.get("s") != Some(&None)).then(|| format!("{shape}: s {:?}", r.get("s")))
        })
        .collect();
    assert!(wrong.is_empty(), "`s` claimed an int32: {wrong:#?}");
}

#[test]
fn a_loop_that_writes_no_var_keeps_the_version_before_it() {
    // Precision control: `x` is not written in the loop, so every read of
    // it there still sees `var x = 5` alone, and `t` holds 0 or 5.
    let r = ranges(
        "function f(n: number): number { var x = 5; let t = 0; for (let k = 0; k < n; k++) { t = x; } return t; }\nconsole.log(f(3));\n",
        FactsConfig::default(),
    );
    assert_eq!(r.get("t"), Some(&Some((0, 5))), "{r:?}");
}

#[test]
fn sabotage_vardeclwrite_proves_the_hoisted_undefined_again() {
    let r = ranges(
        &program(READ_BEFORE_DECL[0].1),
        FactsConfig {
            sabotage: Some("vardeclwrite".into()),
            ..Default::default()
        },
    );
    assert_eq!(
        r.get("s"),
        Some(&Some((0, 0))),
        "the sabotage claims `s` is 0: {r:?}"
    );
}

#[test]
fn a_var_redeclared_in_a_loop_ends_the_length_its_test_reads() {
    // `var a = [1, 2]` in the body replaces the Array the test `i < a.length`
    // and the read `t = a.length` see from the next iteration on: `t` holds
    // 2 as well as 8 (on main the loop ran to 8 over the 2-element Array).
    let r = ranges(
        "function f(): number { var a = [1, 2, 3, 4, 5, 6, 7, 8]; let t = a.length; for (let i = 0; i < a.length; i++) { t = a.length; if (i === 1) { var a = [1, 2]; } } return t; }\nconsole.log(f());\n",
        FactsConfig::default(),
    );
    let t = r.get("t").copied().flatten();
    assert!(
        t.is_none_or(|(lo, hi)| lo <= 2 && hi >= 8),
        "`t` holds 2 and 8: {r:?}"
    );
}
