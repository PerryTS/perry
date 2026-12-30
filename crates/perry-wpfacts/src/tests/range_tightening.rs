//! R1 (range tightening): a rule's result is not widened past the rule over
//! its operands (`solve::grow_rule_range`), and a counter write in a branch
//! that always leaves does not end the narrowed reads after it
//! (`gen::narrow`, "Writes on a leaving path"). Each verdict is read where it
//! is consumed: the key interval of a field read call (`at(k)` over a board
//! born dense with 128 elements) and whether it is in the floor.

use super::*;

/// Call text, key interval, in floor.
pub(super) type KeyRange = (String, Option<(i64, i64)>, bool);

/// `(call text, key interval, in floor)` of every field read call of `src`.
pub(super) fn keys(src: &str, cfg: FactsConfig) -> Vec<KeyRange> {
    let pf = facts_with(src, cfg);
    let mut out = Vec::new();
    for mb in &pf.bindings {
        for (offset, c) in &mb.field_read_calls {
            // Offsets are 1-based.
            let rest = &src[*offset as usize - 1..];
            let end = rest.find(';').unwrap_or(rest.len());
            let key = mb
                .call_arg_ranges
                .binary_search_by_key(offset, |(o, _)| *o)
                .ok()
                .and_then(|at| mb.call_arg_ranges[at].1.get(c.index_arg as usize).copied())
                .flatten();
            out.push((rest[..end].to_string(), key, c.in_floor));
        }
    }
    out
}

pub(super) fn call(calls: &[KeyRange], text: &str) -> (Option<(i64, i64)>, bool) {
    let c = calls
        .iter()
        .find(|(t, ..)| t.starts_with(text))
        .unwrap_or_else(|| panic!("no call {text}: {calls:?}"));
    (c.1, c.2)
}

const BOARD: &str = "class B {\n\
  board: number[] = new Array(128).fill(0);\n\
  at(i: number): number { return this.board[i] ?? 0; }\n";

pub(super) fn program(methods: &str, calls: &str) -> String {
    format!("{BOARD}{methods}\n}}\nconst b = new B();\nconsole.log({calls});\n")
}

/// The shapes of the C3 probe (qb9 c3/probe/rg): one method per key.
fn probe() -> String {
    program(
        "  mulOnly(): number { let s = 0; for (let r = 0; r < 8; r++) s += this.at(r * 16); return s; }\n\
           mulAdd(): number { let s = 0; for (let r = 0; r < 8; r++) for (let f = 0; f < 8; f++) s += this.at(r * 16 + f); return s; }\n\
           addOnly(): number { let s = 0; for (let r = 0; r < 8; r++) for (let f = 0; f < 8; f++) s += this.at(r + f); return s; }\n\
           down(): number { let s = 0; for (let r = 7; r >= 0; r--) for (let f = 0; f < 8; f++) s += this.at(r * 16 - f + 7); return s; }\n\
           skip(): number { let s = 0; for (let q = 0; q < 128; q++) { if ((q & 0x88) !== 0) { q += 7; continue; } s += this.at(q + 0); } return s; }\n\
           plain(): number { let s = 0; for (let q = 0; q < 128; q++) { if ((q & 0x88) !== 0) continue; s += this.at(q - 0); } return s; }\n\
           elseLeaves(): number { let s = 0; for (let q = 0; q < 128; q++) { if ((q & 0x88) === 0) { s += 1; } else { q += 7; continue; } s += this.at(q * 1); } return s; }",
        "b.mulOnly(), b.mulAdd(), b.addOnly(), b.down(), b.skip(), b.plain(), b.elseLeaves()",
    )
}

#[test]
fn a_sum_of_two_counters_is_their_hull() {
    let calls = keys(&probe(), FactsConfig::default());
    assert_eq!(call(&calls, "at(r * 16)"), (Some((0, 112)), true));
    assert_eq!(call(&calls, "at(r * 16 + f)"), (Some((0, 119)), true));
    assert_eq!(call(&calls, "at(r + f)"), (Some((0, 14)), true));
    assert_eq!(call(&calls, "at(r * 16 - f + 7)"), (Some((0, 119)), true));
}

#[test]
fn a_write_in_a_branch_that_leaves_keeps_the_narrowed_reads() {
    let calls = keys(&probe(), FactsConfig::default());
    assert_eq!(call(&calls, "at(q + 0)"), (Some((0, 127)), true));
    assert_eq!(call(&calls, "at(q - 0)"), (Some((0, 127)), true));
    assert_eq!(call(&calls, "at(q * 1)"), (Some((0, 127)), true));
}

/// In the production order: how far an interval widens without the rules
/// depends on the order its steps arrive in, and some orders end narrow.
#[test]
fn the_switches_off_give_the_widened_intervals_back() {
    if super::key_replay::one_at_a_time() {
        return;
    }
    let rules_off = keys(
        &probe(),
        FactsConfig {
            no_exact_rules: true,
            ..Default::default()
        },
    );
    let (k, _) = call(&rules_off, "at(r + f)");
    assert!(k.is_some_and(|(_, hi)| hi > 14), "{k:?}");
    let (k, in_floor) = call(&rules_off, "at(r * 16 + f)");
    assert!(k.is_some_and(|(_, hi)| hi > 127) && !in_floor, "{k:?}");
    let writes_off = keys(
        &probe(),
        FactsConfig {
            no_leaving_writes: true,
            ..Default::default()
        },
    );
    let (k, in_floor) = call(&writes_off, "at(q + 0)");
    assert!(k.is_some_and(|(_, hi)| hi > 127) && !in_floor, "{k:?}");
    // A bare `continue` writes nothing: narrowed either way.
    assert_eq!(call(&writes_off, "at(q - 0)"), (Some((0, 127)), true));
}

/// Negative controls: a write that reaches a later read keeps it wide.
fn reaching() -> String {
    program(
        "  falls(): number { let s = 0; for (let q = 0; q < 128; q++) { if ((q & 0x88) !== 0) { q += 7; } s += this.at(q + 0); } return s; }\n\
           inSwitch(k: number): number { let s = 0; for (let q = 0; q < 128; q++) { switch (k) { case 1: if (q > 3) { q += 200; break; } s += 1; } s += this.at(q - 0); } return s; }\n\
           inTry(): number { let s = 0; for (let q = 0; q < 128; q++) { try { if (q > 3) { q += 200; continue; } } finally { s += this.at(q * 1); } } return s; }\n\
           labeled(): number { let s = 0; outer: for (let q = 0; q < 128; q++) { if ((q & 0x88) !== 0) { q += 200; continue outer; } s += this.at(q | 0); } return s; }\n\
           sumPast(): number { let s = 0; for (let r = 0; r < 8; r++) for (let f = 0; f < 8; f++) s += this.at(r * 16 + f + 9); return s; }",
        "b.falls(), b.inSwitch(1), b.inSwitch(2), b.inTry(), b.labeled(), b.sumPast()",
    )
}

#[test]
fn a_write_that_reaches_a_later_read_keeps_it_wide() {
    let calls = keys(&reaching(), FactsConfig::default());
    for (text, reach) in [
        // `q + 7` falls through to the read.
        ("at(q + 0)", 134),
        // The `break` lands after the `switch`, before the read.
        ("at(q - 0)", 327),
        // The `finally` runs after the `continue`.
        ("at(q * 1)", 327),
        // A labeled jump is not followed (conservative).
        ("at(q | 0)", 327),
        // The sum's hull is past the floor.
        ("at(r * 16 + f + 9)", 128),
    ] {
        let (k, in_floor) = call(&calls, text);
        assert!(
            k.is_none_or(|(_, hi)| hi >= reach) && !in_floor,
            "{text}: {k:?} {in_floor}"
        );
    }
}

#[test]
fn the_sabotage_arms_claim_a_read_in_the_floor_that_is_not() {
    let leaving = keys(
        &reaching(),
        FactsConfig {
            sabotage: Some("leavingwrite".into()),
            ..Default::default()
        },
    );
    assert!(call(&leaving, "at(q + 0)").1, "{leaving:?}");
    let exact = keys(
        &reaching(),
        FactsConfig {
            sabotage: Some("exactrule".into()),
            ..Default::default()
        },
    );
    assert!(call(&exact, "at(r * 16 + f + 9)").1, "{exact:?}");
}

/// R-WEB-DERIVED: a local written once per iteration from a scaled counter
/// (`row = 8 * i`, the jpeg IDCT shape) is read through its R-ASSIGNED
/// version, whose start is a relay: the reads see the join of the values
/// written ([0,56]), not that join widened to the 127 rung.
fn derived() -> String {
    program(
        "  rows(): number { let s = 0; for (let i = 0; i < 8; i++) { const row = 8 * i; s += this.at(row + 7); s += this.at(row + 0); } return s; }\n\
           later(c: boolean): number { let s = 0; for (let i = 0; i < 8; i++) { let row = 8 * i; if (c && i === 5) row = 100; s += this.at(row + 1); } return s; }\n\
           captured(): number { let s = 0; let row = 0; const bump = () => { row += 64; }; for (let i = 0; i < 8; i++) { row = 8 * i; if (i & 1) bump(); s += this.at(row - 0); } return s; }",
        "b.rows(), b.later(true), b.captured()",
    )
}

#[test]
fn a_version_of_a_scaled_counter_holds_the_values_written() {
    let calls = keys(&derived(), FactsConfig::default());
    assert_eq!(call(&calls, "at(row + 7)"), (Some((7, 63)), true));
    assert_eq!(call(&calls, "at(row + 0)"), (Some((0, 56)), true));
}

#[test]
fn a_later_write_or_a_capturing_closure_keeps_the_read_wide() {
    let calls = keys(&derived(), FactsConfig::default());
    // The read after the `if` sees the end node: the def joined with 100.
    let (k, _) = call(&calls, "at(row + 1)");
    assert!(k.is_none_or(|(_, hi)| hi >= 101), "{k:?}");
    // A closure writes `row`: no version, the local's node (past 120).
    let (k, in_floor) = call(&calls, "at(row - 0)");
    assert!(k.is_none_or(|(_, hi)| hi >= 120) && !in_floor, "{k:?}");
}

/// In the production order, as `the_switches_off_give_the_widened_intervals_back`.
#[test]
fn the_version_relay_switch_off_widens_the_version_again() {
    if super::key_replay::one_at_a_time() {
        return;
    }
    let calls = keys(
        &derived(),
        FactsConfig {
            no_version_relay: true,
            ..Default::default()
        },
    );
    let (k, in_floor) = call(&calls, "at(row + 7)");
    assert!(k.is_some_and(|(_, hi)| hi > 63) && !in_floor, "{k:?}");
}

/// R-WEB-DERIVED's termination: a parameter stepped and written back
/// through the recursive call's parameter makes a cycle of relays (the
/// version start, the parameter) with one step rule on it. The solve ends;
/// where no test bounds the stepped value the read is wide (the step's
/// result widens past `WIDEN_LIMIT`), and where one does it still holds the
/// value the run reads.
#[test]
fn a_parameter_stepped_through_recursion_terminates_wide() {
    let src = program(
        "  rec(n: number, d: number): number { n = n + 1; if (d > 5) return this.at(n - 0); return this.rec(n, d + 1); }\n\
           rec2(n: number, m: number): number { n = n + 2; m = n; if (m > 9) return this.at(m * 1); return this.rec2(m, n); }",
        "b.rec(0, 0), b.rec2(1, 0)",
    );
    let calls = keys(&src, FactsConfig::default());
    let (k, in_floor) = call(&calls, "at(n - 0)");
    assert!(k.is_none_or(|(_, hi)| hi > 127) && !in_floor, "{k:?}");
    // rec2(1, 0) reads at(11).
    let (k, _) = call(&calls, "at(m * 1)");
    assert!(k.is_none_or(|(lo, hi)| lo <= 11 && 11 <= hi), "{k:?}");
}
