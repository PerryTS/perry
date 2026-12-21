//! Rule ARG-WRITE (`gen/narrow.rs`, "Writes in an argument list"). A call
//! evaluates its arguments left to right before its body runs (ECMA-262
//! 13.3.6.1, 13.3.8.1), so what an asserting call (rule ASSERT-CALL) or a
//! predicate call implies holds of the values passed. A local a later
//! argument writes holds another value when the call completes. Before,
//! `chk(i, q > 0 ? (i = i + 1000) : 0)` narrowed `i` by `chk`'s guard
//! `x >= 10` all the same: `t = i` below was proven `[0, 9]` while `i`
//! held 1000+.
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

const HEAD: &str = "\
function chk(x: number, y: number): void { if (x >= 10) throw new Error('big'); }
function chkBoth(x: number, y: number): void { if (x < 0) throw new Error('neg'); if (x >= 10) throw new Error('big'); }
function chkLt(x: number, n: number, z: number): void { if (x >= n) throw new Error('big'); }
function ok(x: number, y: number): boolean { return x < 10; }
function id(x: number): number { return x; }
";

/// `f(i0, q)` with `i0` in `[0, 99999]`; `t` is what the local `i` holds
/// after `body`. A solved interval may be widened to the next rung
/// (`[0, 9]` to `[0, 127]`), so the tests ask whether `t` is claimed
/// within `[0, 127]` (narrowed by the call's guard) or not (a write of the
/// argument list: 1000 or more, or -1).
fn program(body: &str) -> String {
    format!(
        "{HEAD}function f(i0: number, q: number): number {{ let i = i0; {body} let t = 0; t = i; return t; }}\n\
         let s = 0;\nfor (let k = 0; k < 100000; k++) s += f(k, k & 1);\nconsole.log(s);\n"
    )
}

fn narrowed(t: Option<(i64, i64)>) -> bool {
    t.is_some_and(|(lo, hi)| lo >= 0 && hi <= 127)
}

/// The argument list writes `i` after `i` was passed.
const ARG_WRITES: &[(&str, &str)] = &[
    ("assignment", "chk(i, q > 0 ? (i = i + 1000) : 0);"),
    (
        "after an early exit",
        "if (i >= 10) return -1; chk(i, q > 0 ? (i = i + 1000) : 0);",
    ),
    ("nested", "chk(i, id(id(q > 0 ? (i = i + 1000) : 0) + 1));"),
    ("compound", "chk(i, q > 0 ? (i += 1000) : 0);"),
    ("prefix update", "chkBoth(i, --i);"),
    ("postfix update", "chkBoth(i, i--);"),
    ("logical", "chk(i, (i ||= 1000));"),
    ("destructuring", "chk(i, ([i] = [i + 1000])[0]);"),
    ("third argument", "chkLt(i, 10, (i = i + 1000, 0));"),
    (
        "predicate, early exit",
        "if (!ok(i, q > 0 ? (i = i + 1000) : 0)) return -1;",
    ),
    (
        "predicate under &&",
        "if (!(q >= 0 && ok(i, (i = i + 1000)))) return -1;",
    ),
];

/// The argument list leaves `i` alone: the guard's interval holds.
const ARG_KEEPS: &[(&str, &str)] = &[
    ("no write", "chk(i, q);"),
    (
        "another local written",
        "let u = 0; chk(i, q > 0 ? (u = u + 1000) : 0); q = u;",
    ),
    ("read only", "chk(i, id(i) + q);"),
    ("written before the call", "i = i + q; chk(i, 0);"),
    ("two guards", "chkBoth(i, q);"),
    ("predicate", "if (!ok(i, q)) return -1;"),
];

#[test]
fn a_local_the_argument_list_writes_is_not_narrowed_by_the_call() {
    let wrong: Vec<String> = ARG_WRITES
        .iter()
        .filter_map(|(shape, body)| {
            let r = ranges(&program(body), FactsConfig::default());
            let t = r.get("t").copied().flatten();
            narrowed(t).then(|| format!("{shape}: t {t:?}"))
        })
        .collect();
    assert!(wrong.is_empty(), "`t` claimed within [0, 127]: {wrong:#?}");
}

#[test]
fn a_local_the_argument_list_keeps_is_narrowed() {
    let lost: Vec<String> = ARG_KEEPS
        .iter()
        .filter_map(|(shape, body)| {
            let r = ranges(&program(body), FactsConfig::default());
            let t = r.get("t").copied().flatten();
            (!narrowed(t)).then(|| format!("{shape}: t {t:?}"))
        })
        .collect();
    assert!(lost.is_empty(), "`t` is within [0, 127]: {lost:#?}");
}

#[test]
fn sabotage_assertw_claims_the_guards_interval_again() {
    for (shape, body) in [ARG_WRITES[0], ARG_WRITES[1], ARG_WRITES[9]] {
        let r = ranges(
            &program(body),
            FactsConfig {
                sabotage: Some("assertw".into()),
                ..Default::default()
            },
        );
        let t = r.get("t").copied().flatten();
        assert!(narrowed(t), "{shape}: {r:?}");
    }
}

#[test]
fn the_write_scan_sees_a_with_statement_fallback_write() {
    // Sloppy code: `with (o) { i = 5; }` writes `o.i` or, when `o` has no
    // such property, the local (`Expr::WithSet`'s fallback). The loop-entry
    // and definite-assignment scans (`stmt_writes`) count it.
    let src = "var o = {};\nfunction f(i, q) { with (o) { i = 5; } with (o) { q; } return i; }\nconsole.log(f(1, 2));\n";
    let module = perry_parser::parse_typescript(src, "t.js").expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", "t.js").expect("lowers"));
    let f = hir
        .functions
        .iter()
        .find(|f| f.name == "f")
        .expect("function f");
    let (i, q) = (f.params[0].id, f.params[1].id);
    let wrote = |id: u32| {
        f.body
            .iter()
            .any(|s| crate::r#gen::narrow::stmt_writes(s, id))
    };
    assert!(wrote(i), "{:?}", f.body);
    assert!(!wrote(q), "{:?}", f.body);
}
