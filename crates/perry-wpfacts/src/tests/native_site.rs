//! NATIVE-SITE (WIDEN11, owner 12-02 under WIDEN10's yes): past the work
//! bound a node a builtin model makes while it runs at a call is the
//! call's (code position, ordinal) node of the first widened run there
//! (`Model::native_site_key`): the runs of later receivers at the call
//! join it, so the nodes stop growing per receiver. A shared node is of no
//! run (`Model::set_native_frame`), and the widened solve claims nothing
//! the full solve does not.
use super::*;

/// `n` array literals (one token each) reach one `forEach` call inside
/// `sum` (a run of its own, so the callback's result node is written the
/// run's frame) and one `slice` call: a builtin model run per receiver.
fn receivers(n: usize) -> String {
    let mut s = String::from(
        "function sum(a: any): number { let s = 0; a.forEach((v: any) => { s += v; }); return s; }\nconst all: any[] = [",
    );
    for i in 0..n {
        s += &format!("[{i}, {}], ", i + 1);
    }
    s += "];\nlet t = 0;\nconst out: any[] = [];\nfor (const a of all) { t += sum(a); out.push(a.slice(0)); }\n";
    s += "export const total = t;\nexport const first = out[0];\nconst obj = { k: 1 };\nexport const kv = obj.k;\n";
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

/// `# native-site shared=S framed=F` (`solve_counters`).
fn native_site(pf: &ProgramFacts) -> (u64, u64) {
    let l = pf
        .stats
        .solve_counters
        .iter()
        .find(|l| l.starts_with("# native-site "))
        .expect("native-site counters");
    let num = |k: &str| -> u64 {
        l.split_whitespace()
            .find_map(|w| w.strip_prefix(k))
            .and_then(|v| v.parse().ok())
            .expect("count")
    };
    (num("shared="), num("framed="))
}

/// RED before NATIVE-SITE: every widened run of a builtin model minted
/// its own nodes, so the widened solve's nodes grew per receiver as the
/// full solve's do. The claim is the nodes the widened solve saves per
/// receiver (the builtin runs' nodes it shares: 5 per receiver), not a
/// ratio of all nodes: a receiver's own nodes (its literal and, under
/// LIT-POS, the literal's index slots: +3 per receiver in both solves)
/// grow in both solves alike.
#[test]
fn widened_native_runs_share_their_nodes() {
    let (lo, hi) = (64, 128);
    let full = (run(&receivers(lo), None), run(&receivers(hi), None));
    let cut = (
        run(&receivers(lo), Some(1_000)),
        run(&receivers(hi), Some(1_000)),
    );
    for pf in [&full.0, &full.1] {
        assert!(!pf.stats.widened && !pf.stats.aborted, "{:?}", pf.stats);
    }
    for pf in [&cut.0, &cut.1] {
        assert!(pf.stats.widened && !pf.stats.aborted, "{:?}", pf.stats);
    }
    let grow = |a: &ProgramFacts, b: &ProgramFacts| b.stats.nodes as f64 - a.stats.nodes as f64;
    let (gf, gc) = (grow(&full.0, &full.1), grow(&cut.0, &cut.1));
    eprintln!(
        "nodes full {} -> {} (+{gf}); widened {} -> {} (+{gc}); shared {:?}",
        full.0.stats.nodes,
        full.1.stats.nodes,
        cut.0.stats.nodes,
        cut.1.stats.nodes,
        native_site(&cut.1)
    );
    let saved = (gf - gc) / (hi - lo) as f64;
    assert!(
        saved >= 4.0,
        "widened nodes per receiver {} vs full {}: saves {saved}",
        gc / (hi - lo) as f64,
        gf / (hi - lo) as f64
    );
}

/// RED with a per-run frame write on a shared node: the node the runs at
/// `forEach` share takes the frame of no run.
#[test]
fn shared_native_nodes_are_of_no_run() {
    let cut = run(&receivers(64), Some(1_000));
    assert!(cut.stats.widened && !cut.stats.aborted, "{:?}", cut.stats);
    let (shared, framed) = native_site(&cut);
    eprintln!("shared {shared} framed {framed}");
    assert!(shared > 0, "no builtin node was shared");
    assert_eq!(framed, 0, "a shared node is of a run");
}

/// Sound: every site the widened solve proves, the full solve proves with
/// the same verdict.
#[test]
fn widened_native_sites_claim_nothing_the_full_solve_does_not() {
    let src = receivers(64);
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
