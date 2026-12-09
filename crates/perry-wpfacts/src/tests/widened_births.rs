//! WIDEN10 (owner 12-02): past the work bound (widened) a birth makes no
//! new maker context (`Model::made_at`): it is the allocation-site token
//! `Obj(tm, site)`. A tree of field initializers births one token per
//! maker chain before the switch (2^depth leaves); past it the tokens are
//! bounded by the sites, and the widened solve claims nothing the full
//! solve does not.
use super::*;

/// `C0`'s constructor births two `C1` (fields `a`, `b`) passed `this`,
/// each births two `C2`, ...: one token per maker chain (2^depth leaves),
/// each with its own birth run (the argument `this` is the run's own, so
/// no birth is the template run's, rule SINKBIRTH).
fn tree(depth: usize) -> String {
    let mut s = format!("class C{depth} {{ v = {depth}; constructor(public up: any) {{}} }}\n");
    for i in (0..depth).rev() {
        s += &format!(
            "class C{i} {{ a: any; b: any; constructor(public up: any) {{ this.a = new C{j}(this); this.b = new C{j}(this); }} }}\n",
            j = i + 1
        );
    }
    let path: String = (0..depth)
        .map(|i| if i % 2 == 0 { ".a" } else { ".b" })
        .collect();
    s += &format!("const r = new C0(null);\nexport const leaf = r{path}.v;\n");
    s
}

fn run(src: &str, bound: Option<u64>) -> ProgramFacts {
    let mut cfg = FactsConfig::default();
    cfg.max_work = bound;
    facts_with(src, cfg)
}

fn proven(pf: &ProgramFacts) -> Vec<(u32, String, String)> {
    pf.sites
        .iter()
        .map(|s| (s.byte_offset, s.key.clone(), format!("{:?}", s.verdict)))
        .filter(|(_, _, v)| !v.starts_with("No"))
        .collect()
}

/// RED before WIDEN10: the widened solve kept minting a maker context per
/// chain, so its tokens grew as the full solve's (2^depth).
#[test]
fn widened_births_are_bounded_by_the_sites() {
    let depth = 9;
    let src = tree(depth);
    let full = run(&src, None);
    assert!(
        !full.stats.widened && !full.stats.aborted,
        "{:?}",
        full.stats
    );
    assert!(
        full.stats.tokens > 1 << depth,
        "the full solve births per maker chain: {} tokens",
        full.stats.tokens
    );
    // A bound below the births: the switch comes before the tree.
    let cut = run(&src, Some(1_000));
    eprintln!(
        "full tokens {} work {}; widened tokens {} work {}",
        full.stats.tokens, full.stats.work, cut.stats.tokens, cut.stats.work
    );
    assert!(cut.stats.widened && !cut.stats.aborted, "{:?}", cut.stats);
    assert!(
        cut.stats.tokens < full.stats.tokens / 4,
        "widened tokens {} vs full {}",
        cut.stats.tokens,
        full.stats.tokens
    );
}

/// Sound: every site the widened solve proves, the full solve proves with
/// the same verdict.
#[test]
fn widened_births_claim_nothing_the_full_solve_does_not() {
    let src = tree(7);
    let full = run(&src, None);
    let all = proven(&full);
    assert!(!all.is_empty());
    let mut widened = 0;
    for b in [1_000u64, full.stats.work / 8, full.stats.work / 2] {
        let cut = run(&src, Some(b));
        if !cut.stats.widened || cut.stats.aborted {
            continue;
        }
        widened += 1;
        for v in proven(&cut) {
            assert!(all.contains(&v), "bound {b}: {v:?} not in the full solve");
        }
    }
    assert!(widened > 0, "no bound widened the solve");
}
