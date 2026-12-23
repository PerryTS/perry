//! A site copy that never runs constrains nothing (`Model::holds_nothing`,
//! `Model::dead_copies_dropped`).
//!
//! The transform inlines `put(y)` and `get(z)` at their only calls: the
//! clone keeps the element offset, so each element site has two HIR copies,
//! the inlined one (its receiver holds the `new K(n)` owner) and the
//! original body (no call is left: its receiver holds nothing). The site's
//! facts are judged on the copy that runs. A function nobody calls keeps a
//! dead site: every copy holds nothing, refused `receiver:empty`.

use crate::FactsConfig;
use std::collections::HashMap;

fn solve(inline: bool) -> crate::ProgramFacts {
    let module = perry_parser::parse_typescript(SRC, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    if inline {
        perry_transform::inline_functions(
            &mut hir,
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
        );
    }
    let cfg = FactsConfig {
        diagnostics: true,
        max_work: Some(50_000_000),
        ..FactsConfig::default()
    };
    crate::compute(&[("t.ts".to_string(), &hir)], &cfg)
}

/// SWC offsets are 1-based.
fn at(text: &str) -> u32 {
    assert_eq!(SRC.matches(text).count(), 1, "`{text}` names one site");
    SRC.find(text).expect("site in source") as u32 + 1
}

fn ta_line(pf: &crate::ProgramFacts, text: &str) -> String {
    let head = format!("# ta_element module=0 offset={} ", at(text));
    pf.rep_probe
        .iter()
        .find(|l| l.starts_with(&head))
        .unwrap_or_else(|| panic!("no `{head}` line"))[head.len()..]
        .to_string()
}

fn ta_kind(pf: &crate::ProgramFacts, text: &str) -> Option<u8> {
    let offset = at(text);
    pf.bindings_for("t.ts")
        .expect("module bindings")
        .ta_elements
        .iter()
        .find(|(o, _)| *o == offset)
        .map(|(_, k)| *k)
}

fn quiet(pf: &crate::ProgramFacts, text: &str) -> bool {
    pf.bindings_for("t.ts")
        .expect("module bindings")
        .quiet_elements
        .contains(&at(text))
}

const SRC: &str = r#"
function put(d: any): void {
  d[6] = 1;
}
function get(a: any, i: number): number {
  return a[i];
}
function never(e: any): void {
  e[2] = 3;
}
const y = new Uint8Array(32);
put(y);
const z = [1, 2, 3];
console.log(y[6], get(z, 1));
"#;

#[test]
fn inlined_call_leaves_a_dead_original_copy() {
    let pf = solve(true);
    assert_eq!(
        ta_kind(&pf, "d[6] = 1"),
        Some(1),
        "{}",
        ta_line(&pf, "d[6] = 1")
    );
    assert!(
        quiet(&pf, "a[i]"),
        "quiet element read through the inlined copy"
    );
}

#[test]
fn a_site_no_copy_of_which_runs_stays_refused() {
    let pf = solve(true);
    assert_eq!(ta_kind(&pf, "e[2] = 3"), None);
    assert_eq!(ta_line(&pf, "e[2] = 3"), "refused=receiver:empty");
}

#[test]
fn without_inlining_the_single_copy_decides() {
    let pf = solve(false);
    assert_eq!(
        ta_kind(&pf, "d[6] = 1"),
        Some(1),
        "{}",
        ta_line(&pf, "d[6] = 1")
    );
    assert!(quiet(&pf, "a[i]"));
}
