//! SEEDSTOP1: `PERRY_FACTS_STOP_AT_UNKNOWN` / `PERRY_FACTS_UNKNOWN_SEEDS`
//! (`unknown_seeds`) name where ⊤ is born, before it spreads.

use super::*;

/// Switches the capture off when the test ends, also on a panic, so no
/// later test on this thread runs the diagnostic.
struct Off;
impl Drop for Off {
    fn drop(&mut self) {
        crate::unknown_seeds::take_captured();
    }
}

/// The list-mode lines of a solve of `src`.
fn seeds(src: &str) -> Vec<String> {
    let _off = Off;
    crate::unknown_seeds::capture(0, true);
    let _ = facts(src);
    crate::unknown_seeds::take_captured()
        .concat()
        .lines()
        .map(str::to_string)
        .collect()
}

/// The `SEED #k` lines.
fn seed_lines(src: &str) -> Vec<String> {
    seeds(src)
        .into_iter()
        .filter(|l| l.starts_with("SEED #"))
        .collect()
}

/// The block of the n-th seed of a solve of `src`.
fn stop_at(src: &str, n: u64) -> String {
    let _off = Off;
    crate::unknown_seeds::capture(n, false);
    let _ = facts(src);
    crate::unknown_seeds::take_captured().concat()
}

/// Some seed has reason id `id` and its words contain `why`.
fn has(lines: &[String], id: &str, why: &str) -> bool {
    lines
        .iter()
        .any(|l| l.contains(&format!(" reason={id} ")) && l.contains(why))
}

fn show(lines: &[String]) -> String {
    lines.join("\n")
}

/// The reach of the first seed line with `id` and `why`.
fn reach(lines: &[String], id: &str, why: &str) -> u64 {
    lines
        .iter()
        .find(|l| l.contains(&format!(" reason={id} ")) && l.contains(why))
        .and_then(|l| l.split("reach=").nth(1))
        .and_then(|r| r.split(' ').next())
        .and_then(|r| r.parse().ok())
        .unwrap_or_else(|| panic!("no seed {id} ({why}):\n{}", show(lines)))
}

const FORMAT: &str = "import { formatWithOptions } from 'node:util';\nconst r: any = formatWithOptions({}, process.argv[2]);\n";
const EVAL: &str = "const v: any = eval(process.argv[2]);\nconst k = v.a;\n";

#[test]
fn seed_native_module_result() {
    let l = seed_lines(&format!("{FORMAT}const k = r.x;\n"));
    assert!(
        has(&l, "origin.gen/native_result", "formatWithOptions"),
        "{}",
        show(&l)
    );
}

#[test]
fn seed_sink_of_unmodeled_code() {
    let l = seed_lines(&format!("{FORMAT}const k = r.x;\n"));
    assert!(
        has(&l, "sink.unmodeled", "every value reaching"),
        "{}",
        show(&l)
    );
}

#[test]
fn seed_eval_result() {
    let l = seed_lines(EVAL);
    assert!(
        has(&l, "origin.gen_call", "js_eval_in_scope"),
        "{}",
        show(&l)
    );
}

#[test]
fn seed_function_constructor() {
    let l = seed_lines("const f: any = new Function(process.argv[2]);\nconst k = f().a;\n");
    assert!(
        has(
            &l,
            "origin.builtins/call_effects/dynamic_code",
            "unction constructor"
        ),
        "{}",
        show(&l)
    );
}

#[test]
fn seed_unseen_import() {
    let l = seed_lines("import { x } from './elsewhere';\nconst k = (x as any).a;\n");
    assert!(has(&l, "origin.gen/import_values", ""), "{}", show(&l));
}

#[test]
fn callback_parameters_are_the_callee_seed() {
    // Unknown code calls the callback: its parameters hold that code's
    // values, so they are the unknown callee's seed, not seeds of their own.
    let src = format!("{FORMAT}r(function (a: any, b: any) {{ return a.x + b.y; }});\n");
    let l = seed_lines(&src);
    assert!(
        !l.iter().any(|l| l.contains(" reason=untraced.")),
        "{}",
        show(&l)
    );
    assert!(
        !l.iter().any(|l| l.contains("param of escaped function")),
        "{}",
        show(&l)
    );
    assert!(
        reach(&l, "origin.gen/native_result", "formatWithOptions") >= 2,
        "{}",
        show(&l)
    );
}

#[test]
fn no_seed_in_a_closed_program() {
    let all = seeds("const a = { x: 1 };\nconst b = a.x + 1;\nconst c = [b, 2].length;\n");
    assert!(
        all.first()
            .is_some_and(|h| h.starts_with("UNKNOWN SEEDS: 0 seeds")),
        "{}",
        show(&all)
    );
    assert!(
        !all.iter().any(|l| l.starts_with("SEED #")),
        "{}",
        show(&all)
    );
}

#[test]
fn stop_at_two_names_the_second_seed() {
    let list = seed_lines(EVAL);
    assert!(list.len() >= 2, "{}", show(&list));
    let b = stop_at(EVAL, 2);
    assert!(b.starts_with("UNKNOWN SEED #2 reason="), "{b}");
    assert!(b.contains("  before #1: "), "{b}");
    let second = list[1]
        .split(" reason=")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap();
    assert!(
        b.contains(&format!("reason={second}")),
        "{b}\n{}",
        show(&list)
    );
    let first = stop_at(EVAL, 1);
    assert!(first.starts_with("UNKNOWN SEED #1 reason="), "{first}");
    assert!(!first.contains("before #"), "{first}");
}

#[test]
fn reach_counts_the_sites_the_seed_blocks() {
    let l = seeds(&format!(
        "{FORMAT}const a = r.a;\nconst b = r.b;\nconst c = r.c;\n"
    ));
    assert!(
        reach(&l, "origin.gen/native_result", "formatWithOptions") >= 3,
        "{}",
        show(&l)
    );
    assert!(
        l.iter()
            .any(|l| l.starts_with("SEEDCLASS origin.gen/native_result seeds=1")),
        "{}",
        show(&l)
    );
    assert!(l.iter().any(|l| l.starts_with("SEEDTOP #")), "{}", show(&l));
}
