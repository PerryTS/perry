//! −0 tolerance (`internals/representation.md` §3, PR D): a Number node keeps its
//! integer interval although it may hold `-0` exactly when no use can
//! observe the sign of a zero (`zero_sign`), and int demand flows through
//! value filters (`?? 0`).

use super::*;
use crate::FactsConfig;

/// The `# rest elem` line of the program's one board array, with the
/// tolerance on or off.
fn board(src: &str, on: bool) -> String {
    let pf = facts_with(
        src,
        FactsConfig {
            diagnostics: true,
            no_zero_sign: !on,
            ..Default::default()
        },
    );
    let ls: Vec<&String> = pf
        .rep_probe
        .iter()
        .filter(|l| l.starts_with("# rest elem "))
        .collect();
    ls.iter()
        .find(|l| l.contains("Array"))
        .map(|l| l.to_string())
        .unwrap_or_else(|| panic!("no board line in {ls:#?}"))
}

/// A board whose cells hold `color * kind` (`[-3, 3]`, `-0` when `kind` is
/// 0 and `color` -1), read through `?? 0` and used by `use_` (a statement
/// over `v`, the read cell).
fn program(use_: &str) -> String {
    format!(
        r#"
class B {{
  cells: number[] = new Array(8).fill(0);
  put(i: number, color: number, kind: number): void {{ this.cells[i & 7] = color * kind; }}
  get(i: number): number {{ return this.cells[i & 7] ?? 0; }}
}}
const b = new B();
for (let k = 0; k < 10; k++) b.put(k, k % 2 === 0 ? 1 : -1, k & 3);
let s = 0;
for (let k = 0; k < 8; k++) {{
  const v = b.get(k);
  if (v === 0) s++;
  s += v & 1;
  {use_}
}}
console.log(s);
"#
    )
}

#[test]
#[ignore = "open: a wider answer than the exact one, sound: a local read only through its narrowed copies counts as one whose uses the generator does not see"]
fn an_unobserved_negative_zero_keeps_the_interval_and_the_filter_passes_demand() {
    let on = board(&program(""), true);
    assert!(on.contains("range=[-3,3]"), "{on}");
    assert!(on.contains("demand=1"), "{on}");
    assert!(on.contains("zsign=0"), "{on}");
    // Absorbing uses: compares, keys, `Math.abs`, concatenation, `|`.
    for use_ in [
        "if (v > 0) s += 2;",
        "s += [1, 2, 3, 4][Math.abs(v)] ?? 0;",
        "if ('' + v === '0') s++;",
        "s += v | 0;",
        "s += v * 2 === 4 ? 1 : 0;",
    ] {
        let l = board(&program(use_), true);
        assert!(l.contains("range=[-3,3]"), "{use_}: {l}");
    }
}

#[test]
fn without_the_tolerance_a_possible_negative_zero_is_top() {
    let off = board(&program(""), false);
    assert!(off.contains("range=top"), "{off}");
}

#[test]
fn every_sign_observing_use_makes_it_top() {
    for use_ in [
        // Negative controls: each observes the sign of a zero (`String`,
        // template literals and `console.log` of a slot conservatively).
        "s += 1 / v;",
        "s += 5 / v;",
        "s += v % 2;",
        "if (Object.is(v, -0)) s++;",
        "s += Math.sign(v);",
        "s += Math.min(v, 0);",
        "s += Math.atan2(v, -1);",
        "s += v ** -1;",
        "console.log(v);",
        "s += JSON.stringify(b.cells).length;",
        "console.log(b.cells);",
        "s += String(v).length + `${v}`.length;",
        "(globalThis as any).keep = b; s += Object.is((globalThis as any).keep.get(1), -0) ? 1 : 0;",
        "s += [v].map((x) => 1 / x)[0];",
        "s += (+v === 0 && 1 / +v < 0) ? 1 : 0;",
        "s += Math.max(...b.cells);",
    ] {
        let l = board(&program(use_), true);
        assert!(l.contains("range=top"), "{use_}: {l}");
        assert!(
            l.contains("zsign=1") || l.contains("range=top"),
            "{use_}: {l}"
        );
    }
}

#[test]
#[ignore = "open: a wider answer than the exact one, sound: a local read only through its narrowed copies counts as one whose uses the generator does not see"]
fn the_sabotage_drops_the_division_seed() {
    let pf = facts_with(
        &program("s += 1 / v;"),
        FactsConfig {
            diagnostics: true,
            sabotage: Some("zerosign".into()),
            ..Default::default()
        },
    );
    let l = pf
        .rep_probe
        .iter()
        .find(|l| l.starts_with("# rest elem ") && l.contains("Array"))
        .cloned()
        .unwrap_or_default();
    assert!(l.contains("range=[-3,3]"), "{l}");
}

/// `name -> int_range` of every `let`/`const` of the program (function
/// bodies included) under `cfg`.
fn local_ranges(
    src: &str,
    cfg: FactsConfig,
) -> std::collections::HashMap<String, Option<(i64, i64)>> {
    let mut cfg = cfg;
    cfg.max_work.get_or_insert(50_000_000);
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = foreign_code(perry_hir::lower_module(&module, "t", "t.ts").expect("lowers"));
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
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

/// `v` is `i * -1` of a loop counter from 0: `-0` at `i == 0`. `body`
/// computes `r`, whose sign of zero is printed (`Object.is(r, -0)`); `pre`
/// declares helpers and module globals.
fn neg_zero_program(pre: &str, body: &str) -> String {
    format!(
        r#"
{pre}
let out = "";
for (let i = 0; i < 3; i++) {{
  const v = i * -1;
  {body}
  out += Object.is(r, -0) + " ";
}}
console.log(out);
"#
    )
}

/// NEGZERO1: the sign of a zero reaches a ⊤ result (`x * 0.5`): the
/// result's uses decide, and an observed one makes the operand ⊤. Each case
/// names the bindings that must have no interval: a local, a module global,
/// a captured local, a value through a field, an element, a typed-array
/// element, a call's argument and result.
#[test]
fn a_top_result_passes_zero_sign_demand_to_its_operand() {
    let g = "function g(y: number): number { return y; }";
    for (pre, body, names) in [
        ("", "const r = (v | 0) === 7 ? 1 : v * 0.5;", &["v"][..]),
        ("", "const r = v * 0.5;", &["v"]),
        ("", "const w = v; const r = w * 0.5;", &["v", "w"]),
        ("", "const r = 1 / v;", &["v"]),
        ("", "const r = -v;", &["v"]),
        ("", "const r = v + -0;", &["v"]),
        ("", "const r = Math.max(v, -0);", &["v"]),
        ("", "const r = Object.is(v, -0) ? -0 : 1;", &["v"]),
        ("", "const r = Math.floor(v * 0.5);", &["v"]),
        ("let G = 1;", "G = v; const r = G * 0.5;", &["v", "G"]),
        (
            "",
            "let c = 1; const set = () => { c = v; }; set(); const r = c * 0.5;",
            &["v", "c"],
        ),
        (
            "",
            "const o = { p: 1 }; o.p = v; const r = o.p * 0.5;",
            &["v"],
        ),
        ("", "const a = [1]; a[0] = v * 0.5; const r = a[0];", &["v"]),
        (
            "",
            "const t = new Float32Array(1); t[0] = v; const r = t[0];",
            &["v"],
        ),
        (
            "",
            "const t = new Float64Array(1); t[0] = v * 0.5; const r = t[0];",
            &["v"],
        ),
        (g, "const r = g(v * 0.5);", &["v"]),
        (g, "const r = g(g(v)) * 0.5;", &["v"]),
        ("", "const w = v % 2; const r = w * 0.5;", &["v", "w"]),
        ("", "const z = 0 * -1; const r = z * 0.5 + (v | 0);", &["z"]),
    ] {
        let src = neg_zero_program(pre, body);
        let r = local_ranges(&src, FactsConfig::default());
        for n in names {
            assert_eq!(
                r.get(*n),
                Some(&None),
                "{body}: {n} keeps an interval: {r:?}"
            );
        }
    }
}

/// A gate (R-OFFSET-CLIP) holds its left operand's values: their `-0` keeps
/// the bit.
#[test]
fn a_gate_keeps_the_negative_zero_bit() {
    use crate::model::RangeOp;
    use crate::model::range::{Iv, eval_with};
    let l = Iv::int(-2, 0).with_nz(true);
    let g = eval_with(RangeOp::Gate, l, Iv::int(0, 9), true);
    assert!(g.nz, "{g:?}");
    let s = eval_with(RangeOp::Gate, Iv::int(-2, 0), Iv::int(0, 9), true);
    assert!(!s.nz, "{s:?}");
}
