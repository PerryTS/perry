//! SEED1: a dump (`PERRY_FACTS_DUMP`: diagnostics with the birth census)
//! does not change what `PERRY_FACTS_STOP_ON_TOP` reports. A seed made by
//! `Model::add_top` is named by its origin and its own solver line in both
//! modes, not by the rule that happens to run or by `solve.rs`.
use super::*;

/// The first STOP block's `rule:` and `solver:` lines.
fn first_stop(src: &str, dump: bool) -> (String, String) {
    let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let hir = perry_hir::lower_module(&ast, "t", "t.ts").expect("lowers");
    let mut cfg = FactsConfig {
        diagnostics: dump,
        birth_census: dump,
        ..FactsConfig::default()
    };
    cfg.max_work.get_or_insert(50_000_000);
    crate::topstop::capture_on();
    let _ = compute(&[("t.ts".to_string(), &hir)], &cfg);
    let blocks = crate::topstop::take_captured();
    let first = blocks.first().expect("a STOP block");
    let line = |p: &str| {
        first
            .lines()
            .find(|l| l.starts_with(p))
            .unwrap_or_default()
            .to_string()
    };
    (line("  rule:"), line("  solver:"))
}

/// An async generator's result is an `add_top` seed made during generation
/// (`gen::walk::body`).
#[test]
fn a_dump_keeps_the_stop_naming_an_add_top_seed() {
    let src = "async function* g() { yield 1; }\nconsole.log(g());\n";
    let plain = first_stop(src, false);
    let dump = first_stop(src, true);
    assert!(
        plain.0.contains("async/generator function result"),
        "{plain:?}"
    );
    assert!(!plain.1.contains("src/solve.rs"), "{plain:?}");
    assert_eq!(plain, dump);
}
