//! Rule LOOP-STEP (`gen/narrow.rs`, "The update of a `for`"): the update of
//! `for (init; test; update) body` runs after test and body (ECMA-262
//! 14.7.4.3) and left to right (13.16.1), so a read the update makes after
//! its own write of a narrowed local is a read of a value no test has seen.
//! Ranges are read where they are consumed: the key of a field read call
//! (`at(k)` over a board born dense with 128 elements) and whether it is in
//! the floor; presence and `typeof` facts by the receivers of a `length`
//! read. Negative control: `PERRY_FACTS_SABOTAGE=loopstep`.

use super::range_tightening::{call, keys, program};
use super::*;

fn sabotage() -> FactsConfig {
    FactsConfig {
        sabotage: Some("loopstep".into()),
        ..Default::default()
    }
}

/// Reads the update makes after its write of the counter (`q*`), and the
/// locals such a read fills (`j*`).
fn after_the_write() -> String {
    program(
        "  down(): number { let j1 = 0; for (let q = 127; q >= 0; q--, j1 = q) {} return this.at(j1); }\n\
           bare(): number { let q = 127, j2 = 0; for (; q >= 0; q--, j2 = q) {} return this.at(j2); }\n\
           up(): number { let j3 = 0; for (let q = 0; q < 128; q++, j3 = q) {} return this.at(j3); }\n\
           inside(): number { let s = 0; for (let q4 = 0; q4 < 128; q4++, s += this.at(q4)) {} return s; }\n\
           assigned(): number { let s = 0; for (let q5 = 127; q5 >= 0; q5 = q5 - 1, s += this.at(q5)) {} return s; }\n\
           arm(c: boolean): number { let s = 0; for (let q6 = 0; q6 < 128; c ? q6++ : 0, s += this.at(q6)) {} return s; }\n\
           second(): number { let s = 0; let q7 = 0; for (let k = 0; k < 9 && q7 < 128; k++, q7++, s += this.at(q7)) {} return s; }\n\
           sameExpr(): number { let s = 0; for (let q8 = 0; q8 < 128; s += (q8++, this.at(q8))) {} return s; }\n\
           andArm(c: boolean): number { let s = 0; for (let q9 = 127; q9 >= 0; c && q9--, s += this.at(q9)) { if (!c) q9--; } return s; }",
        "b.down(), b.bare(), b.up(), b.inside(), b.assigned(), b.arm(true), b.arm(false), b.second(), b.sameExpr(), b.andArm(true), b.andArm(false)",
    )
}

const AFTER: [&str; 9] = [
    "at(j1)", "at(j2)", "at(j3)", "at(q4)", "at(q5)", "at(q6)", "at(q7)", "at(q8)", "at(q9)",
];

#[test]
fn a_read_after_the_update_write_is_not_the_tested_value() {
    let calls = keys(&after_the_write(), FactsConfig::default());
    for text in AFTER {
        let (k, in_floor) = call(&calls, text);
        assert!(
            k.is_none_or(|(lo, hi)| lo < 0 || hi > 127) && !in_floor,
            "{text}: {k:?} {in_floor}"
        );
    }
}

#[test]
fn the_sabotage_keeps_the_test_for_the_reads_after_the_write() {
    let calls = keys(&after_the_write(), sabotage());
    // Not `q5` (a direct `q5 = e` element of the sequence is a version of
    // its own, `narrow_assigned_expr`) and not `q9` (the body's write is
    // already in the end node).
    for text in AFTER
        .into_iter()
        .filter(|t| !["at(q5)", "at(q9)"].contains(t))
    {
        assert!(call(&calls, text).1, "{text}: {calls:?}");
    }
}

/// Reads the update makes before its write: they run first and keep the
/// test's range.
fn before_the_write() -> String {
    program(
        "  copy(): number { let k1 = 0; for (let q = 127; q >= 0; k1 = q, q--) {} return this.at(k1); }\n\
           inside(): number { let s = 0; for (let k2 = 0; k2 < 128; s += this.at(k2), k2++) {} return s; }\n\
           other(): number { let s = 0, n = 0; for (let k3 = 0; k3 < 128; n++, s += this.at(k3), k3++) {} return s + n; }\n\
           arm(c: boolean): number { let s = 0; for (let k4 = 0; k4 < 128; s += c ? this.at(k4) : 0, k4++) {} return s; }\n\
           body(): number { let s = 0; for (let k5 = 0; k5 < 128; k5++) s += this.at(k5); return s; }\n\
           next(): number { let s = 0; let k6 = 0; for (let q = 0; q < 128; q++, k6 = q) s += this.at(q + 0); for (let q = 0; q < 128; q++) s += this.at(q - 0); return s + k6; }",
        "b.copy(), b.inside(), b.other(), b.arm(true), b.arm(false), b.body(), b.next()",
    )
}

#[test]
fn a_read_before_the_update_write_keeps_the_test() {
    let calls = keys(&before_the_write(), FactsConfig::default());
    for text in [
        "at(k1)",
        "at(k2)",
        "at(k3)",
        "at(k4)",
        "at(k5)",
        "at(q + 0)",
        "at(q - 0)",
    ] {
        assert_eq!(call(&calls, text), (Some((0, 127)), true), "{text}");
    }
}

/// A write nested in the update (an arm of `?:` here): a direct element
/// `a = e` of the update's sequence is a version of its own
/// (`narrow_assigned_expr`) with or without this rule.
const GUARDS: &str = r#"
function mk(n: number): number[] | undefined { if (n > 1) return [n, 2]; }
function st(n: number): string | number { return n > 1 ? "ab" : n; }
function main(n: number) {
  let s = 0;
  for (let a = mk(n); a !== undefined; n > -9 ? (a = mk(n - 1)) : 0, s += a.length) { n -= 1; } // PRESENT-AFTER
  for (let b = mk(n); b !== undefined; s += b.length, b = mk(n - 1)) { n -= 1; } // PRESENT-BEFORE
  let d: number[] | undefined = [0];
  for (let c = mk(n); c !== undefined; n > -9 ? (c = mk(n - 1)) : 0, d = c) { n -= 1; }
  s += d.length; // PRESENT-COPY
  for (let x = st(n); typeof x === "string"; n > -9 ? (x = st(n - 1)) : 0, s += x.length) { n -= 1; } // TYPEOF-AFTER
  for (let y = st(n); typeof y === "string"; s += y.length, y = st(n - 1)) { n -= 1; } // TYPEOF-BEFORE
  console.log(s);
}
main(process.argv.length);
"#;

/// The receivers and primitive receiver kinds of the `length` reads on the
/// line of `marker`.
fn receivers(pf: &ProgramFacts, marker: &str) -> (Vec<String>, u16) {
    let m = GUARDS
        .find(marker)
        .unwrap_or_else(|| panic!("marker {marker}"));
    let start = GUARDS[..m].rfind('\n').map_or(0, |i| i + 1) as u32;
    let s: Vec<_> = (pf.sites.iter())
        .filter(|s| !s.is_call && s.key == "length" && (start..m as u32).contains(&s.byte_offset))
        .collect();
    assert!(!s.is_empty(), "no `length` site on the {marker} line");
    (
        s.iter().flat_map(|s| s.receivers.iter().cloned()).collect(),
        s.iter().fold(0, |a, s| a | s.receiver_prims),
    )
}

fn has_undefined(r: &(Vec<String>, u16)) -> bool {
    r.0.iter().any(|x| x.contains("undefined")) || r.1 & crate::model::prim::UNDEF != 0
}

#[test]
fn a_presence_fact_ends_at_the_update_write() {
    let pf = facts(GUARDS);
    for m in ["PRESENT-AFTER", "PRESENT-COPY"] {
        let r = receivers(&pf, m);
        assert!(has_undefined(&r), "{m}: {r:?}");
    }
    let r = receivers(&pf, "PRESENT-BEFORE");
    assert!(!has_undefined(&r), "PRESENT-BEFORE: {r:?}");
}

#[test]
fn a_typeof_fact_ends_at_the_update_write() {
    let pf = facts(GUARDS);
    let before = receivers(&pf, "TYPEOF-BEFORE");
    let after = receivers(&pf, "TYPEOF-AFTER");
    assert_eq!(before.1, crate::model::prim::STR, "{before:?}");
    assert_ne!(after.1 & !crate::model::prim::STR, 0, "{after:?}");
}

#[test]
fn the_sabotage_keeps_presence_and_typeof_past_the_write() {
    let pf = facts_with(GUARDS, sabotage());
    for m in ["PRESENT-AFTER", "PRESENT-COPY"] {
        let r = receivers(&pf, m);
        assert!(!has_undefined(&r), "{m}: {r:?}");
    }
    let after = receivers(&pf, "TYPEOF-AFTER");
    assert_eq!(after.1, crate::model::prim::STR, "{after:?}");
}
