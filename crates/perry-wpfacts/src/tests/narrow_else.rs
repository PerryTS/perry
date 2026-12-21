//! NARROWELSE1: the branches of an `if`, of `?:` and the cases of a `switch`
//! that run instead of each other do not hand their writes to one another
//! (`Gen::narrow_arm_start`, `narrow_arms_join`), and the code after them
//! sees a write of either. Each verdict is read where it is consumed: the key
//! of a field read call (`at(k)` over a board born dense with 128 elements)
//! and whether it is in the floor.

use super::range_tightening::{call, keys, program};
use super::*;

/// Reads that must stay at the test's bound: the arm they are in is not
/// reached after the write of the arm that runs instead of it.
fn exclusive() -> String {
    program(
        "  ifElse(c: boolean): number { let s = 0; let q = 0; while (q < 128) { if (c) { q = q + 3; } else { s += this.at(q + 0); q++; } } return s; }\n\
           ternary(c: boolean): number { let s = 0; let q = 0; while (q < 128) { s += c ? (q = q + 3) : this.at(q - 0); q++; } return s; }\n\
           switchCase(k: number): number { let s = 0; let q = 0; while (q < 128) { switch (k) { case 1: q = q + 3; break; case 2: s += this.at(q * 1); } q++; } return s; }\n\
           nested(c: boolean, d: boolean): number { let s = 0; let q = 0; while (q < 128) { if (c) { q = q + 3; } else if (d) { q = q + 5; } else { s += this.at(q | 0); q++; } } return s; }\n\
           thenLeaves(c: boolean): number { let s = 0; for (let q = 0; q < 128; q++) { if (c) { q += 7; continue; } else { s += 1; } s += this.at(q >>> 0); } return s; }",
        "b.ifElse(true), b.ifElse(false), b.ternary(true), b.ternary(false), b.switchCase(1), b.switchCase(2), b.nested(true, false), b.nested(false, true), b.nested(false, false), b.thenLeaves(true), b.thenLeaves(false)",
    )
}

fn at_the_bound(text: &str) {
    let calls = keys(&exclusive(), FactsConfig::default());
    assert_eq!(call(&calls, text), (Some((0, 127)), true), "{text}");
}

#[test]
fn the_else_branch_does_not_see_the_then_branch_write() {
    at_the_bound("at(q + 0)");
}

#[test]
fn the_else_expression_does_not_see_the_then_expression_write() {
    at_the_bound("at(q - 0)");
}

#[test]
fn a_case_does_not_see_the_write_of_a_case_that_breaks() {
    at_the_bound("at(q * 1)");
}

#[test]
fn a_nested_else_does_not_see_the_writes_of_the_branches_before_it() {
    at_the_bound("at(q | 0)");
}

#[test]
fn a_then_branch_that_continues_keeps_the_else_branch_read_at_the_bound() {
    at_the_bound("at(q >>> 0)");
}

/// A write in one arm reaches the code after the statement.
fn reaching() -> String {
    program(
        "  thenWrite(c: boolean): number { let s = 0; for (let q = 0; q < 128; q++) { if (c) { q += 7; } s += this.at(q + 0); } return s; }\n\
           elseWrite(c: boolean): number { let s = 0; for (let q = 0; q < 128; q++) { if (c) { s += 1; } else { q += 7; } s += this.at(q - 0); } return s; }\n\
           nestedWrite(c: boolean, d: boolean): number { let s = 0; for (let q = 0; q < 128; q++) { if (c) { if (d) { q += 7; } else { s += 1; } } else { s += 2; } s += this.at(q * 1); } return s; }\n\
           ternaryWrite(c: boolean): number { let s = 0; for (let q = 0; q < 128; q++) { s += c ? (q += 9) : 0; s += this.at(q | 0); } return s; }\n\
           caseWrite(k: number): number { let s = 0; for (let q = 0; q < 128; q++) { switch (k) { case 1: q += 9; break; case 2: s += 1; } s += this.at(q >>> 0); } return s; }\n\
           fallWrite(k: number): number { let s = 0; for (let q = 0; q < 128; q++) { switch (k) { case 1: q += 9; case 2: s += this.at(q ^ 0); } } return s; }\n\
           thenReturns(c: boolean): number { let s = 0; for (let q = 0; q < 128; q++) { if (c) { q += 7; } else { return s; } s += this.at(q << 0); } return s; }",
        "b.thenWrite(true), b.thenWrite(false), b.elseWrite(true), b.elseWrite(false), b.nestedWrite(true, true), b.nestedWrite(true, false), b.nestedWrite(false, true), b.ternaryWrite(true), b.ternaryWrite(false), b.caseWrite(1), b.caseWrite(2), b.fallWrite(1), b.fallWrite(2), b.thenReturns(true), b.thenReturns(false)",
    )
}

#[test]
fn a_write_in_an_arm_reaches_the_code_after_it() {
    let calls = keys(&reaching(), FactsConfig::default());
    for (text, reach) in [
        ("at(q + 0)", 128),
        ("at(q - 0)", 128),
        ("at(q * 1)", 128),
        ("at(q | 0)", 128),
        ("at(q >>> 0)", 128),
        ("at(q ^ 0)", 128),
        ("at(q << 0)", 128),
    ] {
        let (k, in_floor) = call(&calls, text);
        assert!(
            k.is_none_or(|(_, hi)| hi >= reach) && !in_floor,
            "{text}: {k:?} {in_floor}"
        );
    }
}

#[test]
fn the_sabotage_forgets_the_writes_of_the_first_arm() {
    let calls = keys(
        &reaching(),
        FactsConfig {
            sabotage: Some("narrowelse".into()),
            ..Default::default()
        },
    );
    for text in ["at(q * 1)", "at(q | 0)"] {
        assert!(call(&calls, text).1, "{text}: {calls:?}");
    }
}
