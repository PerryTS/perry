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
    ("then leaves", "if (i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }"),
    ("else leaves", "if (i < 10) { if (q > 0) { i = i + 1000; } } else { return -1; }"),
    ("throw", "if (i >= 10) { throw new Error('x'); } else { if (q > 0) { i = i + 1000; } }"),
    ("nested if/else", "if (i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } else { if (i > 5) { i = 3; } } }"),
    ("for in the arm", "if (i >= 10) { return -1; } else { for (let j = 0; j < q; j++) { i = i + 1000; } }"),
    ("while in the arm", "if (i < 10) { while (q > 0) { i = i + 1000; q--; } } else { return -1; }"),
    ("try/catch", "if (i >= 10) { return -1; } else { try { if (q > 0) throw new Error('x'); } catch { i = 2000 + i; } }"),
    ("try/finally", "if (i >= 10) { return -1; } else { try { q = q + 1; } finally { if (q > 1) i = i + 1000; } }"),
    ("switch", "if (i >= 10) { return -1; } else { switch (q) { case 1: i = 4096; break; default: break; } }"),
    ("compound", "if (i >= 10) { return -1; } else { if (q > 0) { i += 1000; } }"),
    ("two bounds", "if (i < 0 || i >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }"),
    ("test of a copy", "const c = i; if (c >= 10) { return -1; } else { if (q > 0) { i = i + 1000; } }"),
    ("every path writes", "if (i >= 10) { return -1; } else { i = 1000 + q; }"),
    ("var declarator", "var j = i; if (j >= 10) { return -1; } else { if (q > 0) { var j = 1000; } } i = j;"),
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
