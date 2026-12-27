//! Rule EXIT-ARM (`gen/narrow.rs`, "The arm that completes"). After
//! `if (c) A else B` with exactly one arm that always leaves, the rest of
//! the list runs after the other arm ran (ECMA-262 14.6.2, 14.2.2). A
//! local that arm may write holds the value the test saw or one of the
//! arm's writes. Before, the early-exit guard narrowed the local as if the
//! arm had not run: `t = i` below was proven `[0, 9]` while `i` held 1000+.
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

/// `f(i0, q)` with `i0` up to 99999; `t` is what the local `i` holds after
/// the `if`. `param`: `i` is the parameter itself. A solved interval may be
/// widened to the next rung (`[0, 9]` to `[0, 127]`), so the tests compare
/// with 127 (narrowed by `i < 10`) and 1000 (a write of the arm).
fn program_of(body: &str, param: bool) -> String {
    let (p, init) = if param {
        ("i", "")
    } else {
        ("i0", "let i = i0;")
    };
    format!(
        "function f({p}: number, q: number): number {{ {init} {body} let t = 0; t = i; return t; }}\n\
         let s = 0;\nfor (let k = 0; k < 100000; k++) s += f(k, k & 1);\nconsole.log(s);\n"
    )
}

fn program(body: &str) -> String {
    program_of(body, false)
}

/// The arm that completes writes `i` (1000 or more on some path).
const ARM_WRITES: &[(&str, &str)] = &[
    (
        "then leaves",
        "if (i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }",
    ),
    (
        "else leaves",
        "if (i < 10) { if (q > 0) { i = i + 1000; } } else { return -1; }",
    ),
    (
        "throw",
        "if (i >= 10) { throw new Error('x'); } else { if (q > 0) { i = i + 1000; } }",
    ),
    (
        "nested if/else",
        "if (i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } else { if (i > 5) { i = 3; } } }",
    ),
    (
        "for in the arm",
        "if (i >= 10) { return -1; } else { for (let j = 0; j < q; j++) { i = i + 1000; } }",
    ),
    (
        "while in the arm",
        "if (i < 10) { while (q > 0) { i = i + 1000; q--; } } else { return -1; }",
    ),
    (
        "try/catch",
        "if (i >= 10) { return -1; } else { try { if (q > 0) throw new Error('x'); } catch { i = 2000 + i; } }",
    ),
    (
        "try/finally",
        "if (i >= 10) { return -1; } else { try { q = q + 1; } finally { if (q > 1) i = i + 1000; } }",
    ),
    (
        "switch",
        "if (i >= 10) { return -1; } else { switch (q) { case 1: i = 4096; break; default: break; } }",
    ),
    (
        "compound",
        "if (i >= 10) { return -1; } else { if (q > 0) { i += 1000; } }",
    ),
    (
        "two bounds",
        "if (i < 0 || i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }",
    ),
    (
        "test of a copy",
        "const c = i; if (c >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }",
    ),
    (
        "every path writes",
        "if (i >= 10) { return -1; } else { i = 1000 + q; }",
    ),
    (
        "var declarator",
        "var j = i; if (j >= 10) { return -1; } else { if (q > 0) { var j = 1000; } } i = j;",
    ),
];

/// The arm that completes leaves `i` alone: the test's interval holds.
const ARM_KEEPS: &[(&str, &str)] = &[
    ("no else", "if (i >= 10) { return -1; }"),
    (
        "arm writes another local",
        "let u = 0; if (i >= 10) { return -1; } else { if (q > 0) { u = u + 1000; } } q = u;",
    ),
    (
        "only the leaving arm writes",
        "if (i >= 10) { i = i + 1000; return i; } else { q = q + 1; }",
    ),
    (
        "else leaves, arm reads",
        "let u = 0; if (i < 10) { u = i + 1000; } else { return -1; } q = u;",
    ),
];

#[test]
fn a_local_the_completing_arm_writes_is_not_narrowed_by_the_test() {
    let wrong: Vec<String> = ARM_WRITES
        .iter()
        .filter_map(|(shape, body)| {
            let wrong = |param: bool| {
                let r = ranges(&program_of(body, param), FactsConfig::default());
                let t = r.get("t").copied().flatten();
                t.is_some_and(|(_, hi)| hi < 1000)
                    .then(|| format!("{shape} (param {param}): t {t:?}"))
            };
            wrong(false).or_else(|| wrong(true))
        })
        .collect();
    assert!(wrong.is_empty(), "`t` claimed below 1000: {wrong:#?}");
}

#[test]
fn a_local_the_completing_arm_keeps_is_narrowed() {
    let lost: Vec<String> = ARM_KEEPS
        .iter()
        .filter_map(|(shape, body)| {
            let r = ranges(&program(body), FactsConfig::default());
            let t = r.get("t").copied().flatten();
            (!t.is_some_and(|(lo, hi)| lo == 0 && hi <= 127)).then(|| format!("{shape}: t {t:?}"))
        })
        .collect();
    assert!(lost.is_empty(), "`t` is within [0, 127]: {lost:#?}");
}

#[test]
fn the_written_local_holds_the_clipped_value_joined_with_the_writes() {
    // Not the local's own node (up to 99999, every value `i` ever holds):
    // the value the test left, `[0, 9]`, or the arm's write.
    let r = ranges(
        &program("if (i >= 10) { return -1; } else { if (q > 0) { i = 50; } }"),
        FactsConfig::default(),
    );
    let t = r.get("t").copied().flatten();
    assert!(
        t.is_some_and(|(lo, hi)| lo == 0 && (50..=127).contains(&hi)),
        "{r:?}"
    );
    let r = ranges(
        &program("if (i < 10) { if (q > 0) { i = -7; } } else { return -1; }"),
        FactsConfig::default(),
    );
    let t = r.get("t").copied().flatten();
    assert!(
        t.is_some_and(|(lo, hi)| (-128..=-7).contains(&lo) && (9..=127).contains(&hi)),
        "{r:?}"
    );
}

#[test]
fn sabotage_exitnarrow_claims_the_tests_interval_again() {
    for (shape, body) in &ARM_WRITES[..2] {
        for param in [false, true] {
            let r = ranges(
                &program_of(body, param),
                FactsConfig {
                    sabotage: Some("exitnarrow".into()),
                    ..Default::default()
                },
            );
            let t = r.get("t").copied().flatten();
            assert!(
                t.is_some_and(|(_, hi)| hi <= 127),
                "{shape} (param {param}): {r:?}"
            );
        }
    }
}

/// Whether `written_locals` (the rule's write scan) finds a write of the
/// parameter `i` in `function f(i, q) { <arm> }`.
fn scan_finds_write(arm: &str, file: &str) -> bool {
    let src = format!(
        "const xs: any = [1000, 2000];\nconst o: any = {{ i: 3000 }};\n\
         function f(i: any, q: any): any {{ {arm} return i; }}\nconsole.log(f(1, 2));\n"
    );
    let module = perry_parser::parse_typescript(&src, file).expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", file).expect("lowers"));
    let f = hir
        .functions
        .iter()
        .find(|f| f.name == "f")
        .expect("function f");
    let i = f.params[0].id;
    let mut out = Vec::new();
    for s in &f.body {
        crate::r#gen::narrow::written_locals(s, &mut out);
    }
    out.contains(&i)
}

/// Every form a write of a local takes in the source.
const WRITE_FORMS: &[&str] = &[
    "i = 1000;",
    "[i] = xs;",
    "[q, i] = xs;",
    "[i = 5] = xs;",
    "[...i] = xs;",
    "({ i } = o);",
    "({ i: i } = o);",
    "({ a: [i] } = o);",
    "({ ...i } = o);",
    "[i, q] = [q, i];",
    "for (i of xs) { q++; }",
    "for (i in o) { q++; }",
    "for ([i] of xs) { q++; }",
    "for (const k in o) { i = k; }",
    "for (const v of xs) { i = v; }",
    "i += 1000;",
    "i -= 1;",
    "i <<= 2;",
    "i **= 2;",
    "i ??= 5;",
    "i ||= 9;",
    "i &&= 7;",
    "i++;",
    "--i;",
    "q = i++ + 1;",
    "q = (q, i = 4, q);",
    "q = q > 0 ? (i = 4) : 0;",
    "q = xs[i = 4];",
    "blk: { if (q > 0) { i = 1; break blk; } q++; }",
    "outer: for (;;) { for (;;) { i = 1; break outer; } }",
    "switch (q) { case 1: i = 4096; break; default: break; }",
    "switch (q) { case (i = 3): break; }",
    "try { q++; } catch { i = 2; }",
    "try { q++; } catch (e) { q = e; } finally { i = 2; }",
    "while (q-- > 0) { i = q; }",
    "do { i = q; } while (q-- > 0);",
    "for (i = 0; q < 3; q++) {}",
    "for (let k = 0; k < 3; k++, i = k) {}",
    "if (q) { if (q > 1) { i = 1; } else { q = 2; } }",
    "throw (i = 5);",
];

#[test]
fn the_write_scan_sees_every_write_form() {
    let missed: Vec<&str> = WRITE_FORMS
        .iter()
        .copied()
        .filter(|arm| !scan_finds_write(arm, "t.ts"))
        .collect();
    assert!(missed.is_empty(), "writes of `i` not found: {missed:#?}");
    // Controls: reads, and a write in a closure body (such a local is
    // outside the narrowing scope, `scope_locals`).
    for arm in [
        "q = i + 1;",
        "q = xs[i];",
        "const g = () => { i = 5; }; g();",
    ] {
        assert!(!scan_finds_write(arm, "t.ts"), "{arm}");
    }
}

#[test]
fn each_written_form_keeps_the_read_after_the_if_wide() {
    // The same forms as the arm that completes: `t` never claims the
    // test's `[0, 9]` for a write of 1000 or more.
    let wrong: Vec<String> = [
        "[i] = [1000 + q];",
        "({ i } = { i: 1000 + q });",
        "for (i of [1000, 2000]) { q++; }",
        "i += 1000;",
        "i <<= 10;",
        "i ||= 1000;",
        "i &&= 1000;",
        "blk: { if (q > 0) { i = i + 1000; break blk; } q++; }",
        "switch (q) { case 1: i = 4096; break; default: break; }",
        "i++; if (q > 0) { i = i * 1000; }",
    ]
    .iter()
    .filter_map(|arm| {
        let body = format!("if (i >= 10) {{ return -1; }} else {{ {arm} }}");
        let r = ranges(&program_of(&body, true), FactsConfig::default());
        let t = r.get("t").copied().flatten();
        t.is_some_and(|(_, hi)| hi < 1000)
            .then(|| format!("{arm}: t {t:?}"))
    })
    .collect();
    assert!(wrong.is_empty(), "`t` claimed below 1000: {wrong:#?}");
}

#[test]
fn the_write_scan_sees_a_with_statement_fallback_write() {
    // Sloppy code: `with (o) { i = 5; }` writes `o.i` or, when `o` has no
    // such property, the local (`Expr::WithSet`'s fallback).
    let src =
        "var o = {};\nfunction f(i, q) { with (o) { i = 5; } return i; }\nconsole.log(f(1, 2));\n";
    let module = perry_parser::parse_typescript(src, "t.js").expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", "t.js").expect("lowers"));
    let f = hir
        .functions
        .iter()
        .find(|f| f.name == "f")
        .expect("function f");
    let i = f.params[0].id;
    let mut out = Vec::new();
    for s in &f.body {
        crate::r#gen::narrow::written_locals(s, &mut out);
    }
    assert!(out.contains(&i), "{:?}", f.body);
}

/// Rule EXIT-ARM for cells (`narrow::arm_cells_kept`): `f(i0, q)` with the
/// test on a cell `i` (`module`: a module binding, rule R-SUM-GUARD; else a
/// local a closure captures, rule R-CELL-GUARD); `bump` adds 1000 to it.
fn cell_program(body: &str, module: bool) -> String {
    if module {
        format!(
            "let i = 0;\nfunction bump(): void {{ i += 1000; }}\n\
             function f(i0: number, q: number): number {{ i = i0; {body} let t = 0; t = i; return t; }}\n\
             let s = 0;\nfor (let k = 0; k < 100000; k++) s += f(k, k & 1);\nconsole.log(s);\n"
        )
    } else {
        format!(
            "function f(i0: number, q: number): number {{ let i = i0; const bump = () => {{ i += 1000; }}; {body} let t = 0; t = i; bump(); return t; }}\n\
             let s = 0;\nfor (let k = 0; k < 100000; k++) s += f(k, k & 1);\nconsole.log(s);\n"
        )
    }
}

/// The completing arm writes the cell: itself (an update, a constant, a
/// sum with another local) or through code it runs (a call).
const CELL_WRITES: &[(&str, &str)] = &[
    (
        "own update",
        "if (i >= 10) { return -1; } else { i += 1000; }",
    ),
    ("constant", "if (i >= 10) { return -1; } else { i = 1000; }"),
    (
        "else leaves",
        "if (i < 10) { i = i + 1000; } else { return -1; }",
    ),
    (
        "sum with a local",
        "if (i >= 10) { return -1; } else { i = 1000 + q; }",
    ),
    (
        "conditional write",
        "if (i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }",
    ),
    ("call", "if (i >= 10) { return -1; } else { bump(); }"),
    (
        "call in a nested if",
        "if (i >= 10) { return -1; } else { if (q > 0) { bump(); } }",
    ),
];

/// The completing arm leaves the cell alone and runs no other code.
const CELL_KEEPS: &[(&str, &str)] = &[
    ("no else", "if (i >= 10) { return -1; }"),
    ("pure arm", "if (i >= 10) { return -1; } else { q = 5; }"),
];

#[test]
fn a_cell_the_completing_arm_may_write_is_not_narrowed_by_the_test() {
    let mut wrong = Vec::new();
    for (shape, body) in CELL_WRITES {
        for module in [true, false] {
            let r = ranges(&cell_program(body, module), FactsConfig::default());
            let t = r.get("t").copied().flatten();
            if t.is_some_and(|(_, hi)| hi < 1000) {
                wrong.push(format!("{shape} (module {module}): t {t:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "`t` claimed below 1000: {wrong:#?}");
}

#[test]
fn a_cell_the_completing_arm_keeps_is_narrowed() {
    let mut lost = Vec::new();
    for (shape, body) in CELL_KEEPS {
        for module in [true, false] {
            let r = ranges(&cell_program(body, module), FactsConfig::default());
            let t = r.get("t").copied().flatten();
            if !t.is_some_and(|(lo, hi)| lo == 0 && hi <= 127) {
                lost.push(format!("{shape} (module {module}): t {t:?}"));
            }
        }
    }
    assert!(lost.is_empty(), "`t` is within [0, 127]: {lost:#?}");
}

#[test]
fn a_cell_the_arm_only_updates_holds_the_clipped_value_joined_with_the_write() {
    // Every step of the arm reads only the cell: it stays narrowed, and its
    // collector takes the write (`[0, 9]` joined with `1000`).
    for module in [true, false] {
        let r = ranges(
            &cell_program(
                "if (i >= 10) { return -1; } else { if (i > 5) { i = 1000; } }",
                module,
            ),
            FactsConfig::default(),
        );
        let t = r.get("t").copied().flatten();
        assert!(
            t.is_some_and(|(lo, hi)| lo == 0 && (1000..=2047).contains(&hi)),
            "module {module}: {r:?}"
        );
    }
}

#[test]
fn sabotage_exitnarrow_claims_the_tests_interval_of_a_cell_again() {
    for (shape, body) in [CELL_WRITES[0], CELL_WRITES[5]] {
        for module in [true, false] {
            let r = ranges(
                &cell_program(body, module),
                FactsConfig {
                    sabotage: Some("exitnarrow".into()),
                    ..Default::default()
                },
            );
            let t = r.get("t").copied().flatten();
            assert!(
                t.is_some_and(|(_, hi)| hi <= 127),
                "{shape} (module {module}): {r:?}"
            );
        }
    }
}

#[test]
fn an_exit_arm_write_ends_the_guard_end_relay() {
    // R-END-RELAY beside EXIT-ARM: the arm's writes reach the guard's end
    // (`c -> end`), so the end is no relay of its start: the solve completes
    // and `t` covers the arm's values, with the relay rule on or off.
    let src = "function f(n: number): number {\n\
               let g = 1; let t = 0;\n\
               for (let k = 0; k < n; k++) { if (g > 1e15) { return -1; } else { g = g * 3 + 1; } t = g; }\n\
               return t; }\n\
               console.log(f(10 + (Date.now() % 3)), f(40));\n";
    for no_end_relay in [false, true] {
        let r = ranges(
            src,
            FactsConfig {
                no_end_relay,
                ..Default::default()
            },
        );
        let t = r.get("t").copied().flatten();
        assert!(
            t.is_none_or(|(lo, hi)| lo <= 0 && hi >= 3_000_000_000_000_000),
            "no_end_relay {no_end_relay}: t {t:?}"
        );
    }
}
