//! BOUND1 R-WORK (I4): every solver step is charged to the work bound (edge probes, node births,
//! rule attaches, the rules' dedup probes and per-element scans), not only pops and deliveries.
//! Negative control `PERRY_FACTS_SABOTAGE=work`: the old accounting.
use super::*;
use crate::Stats;

/// A spread-heavy program: objects with many keys copied into many targets, so most of the
/// solver's steps are rule scans and duplicate probes.
fn spread_heavy() -> String {
    let mut s = String::from("const src: any = {");
    for i in 0..30 {
        s += &format!(" k{i}: {i},");
    }
    s += " };\nconst all: any[] = [];\n";
    for i in 0..40 {
        s += &format!(
            "const o{i}: any = {{ ...src, extra{i}: {i} }};\nObject.assign(o{i}, src, {{ more{i}: 1 }});\nall.push({{ ...o{i} }});\n"
        );
    }
    s += "console.log(all.length);\n";
    s
}

fn stats(sabotage: Option<&str>, max_work: Option<u64>) -> Stats {
    let path = "t.ts".to_string();
    let src = spread_heavy();
    let module = perry_parser::parse_typescript(&src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "t", &path).expect("lowers");
    let cfg = FactsConfig {
        sabotage: sabotage.map(str::to_string).or_else(|| {
            std::env::var("WPFACTS_TEST_SABOTAGE")
                .ok()
                .filter(|s| !s.is_empty())
        }),
        max_work,
        ..FactsConfig::default()
    };
    crate::compute(&[(path, &hir)], &cfg).stats
}

/// The steps beside pops and deliveries are work: the program's count is well above the old one.
#[test]
fn work_charge_counts_every_step() {
    let new = stats(None, Some(0)).work;
    let old = stats(Some("work"), Some(0)).work;
    assert!(
        new >= old + old / 2,
        "R-WORK charges edge probes, births, attaches and rule scans: work {new} vs old {old}"
    );
}

/// The count decides where an explicit limit stops: a limit between the old and the new count stops
/// the solve under R-WORK (no fact claimed; the compile fails) and does not under the old accounting.
#[test]
fn work_charge_moves_the_bound() {
    let new = stats(None, Some(0)).work;
    let old = stats(Some("work"), Some(0)).work;
    assert!(new > old, "{new} vs {old}");
    let bound = old + (new - old) / 2;
    let charged = stats(None, Some(bound));
    assert!(
        charged.aborted,
        "solve stopped at the limit {bound}: work {}",
        charged.work
    );
    let uncharged = stats(Some("work"), Some(bound));
    assert!(
        !uncharged.aborted,
        "old accounting stays under {bound}: work {}",
        uncharged.work
    );
}
