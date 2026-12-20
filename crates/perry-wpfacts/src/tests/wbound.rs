//! WBOUND (2026-11-25, owner yes 11-25): the solve's work bound
//! (`FactsConfig::max_work`, `Model::past_work_bound`) holds wherever work is
//! charged, also inside one instance fill and one rule replay.
use super::*;

fn run(src: &str, max_work: Option<u64>) -> ProgramFacts {
    let path = "main.ts".to_string();
    let module = perry_parser::parse_typescript(src, &path).expect("parses");
    let hir = perry_hir::lower_module(&module, "main", &path).expect("lowers");
    let list: Vec<(String, &perry_hir::Module)> = vec![(path, &hir)];
    let cfg = FactsConfig {
        max_work,
        ..Default::default()
    };
    crate::compute(&list, &cfg)
}

fn fixture(variant: u32, n: usize) -> String {
    let mut s = String::new();
    let reads: Vec<String> = (0..n).map(|i| format!("o.k{i}")).collect();
    let calls: Vec<String> = (0..n).map(|i| format!("o.m{i}()")).collect();
    let lits: Vec<String> = (0..n).map(|i| format!("{{k{i}: {i}}}")).collect();
    let ctors: Vec<String> = (0..n).map(|i| format!("new C{i}()")).collect();
    for i in 0..n {
        let ms: Vec<String> = (0..n)
            .map(|j| format!("m{j}() {{ return {i}; }}"))
            .collect();
        if variant == 1 {
            s += &format!("class C{i} {{ {} }}\n", ms.join(" "));
        }
    }
    match variant {
        0 => s += &format!("function f(o: any) {{ return {}; }}\n", reads.join(" + ")),
        _ => s += &format!("function f(o: any) {{ return {}; }}\n", calls.join(" + ")),
    }
    let elems = if variant == 0 {
        lits.join(", ")
    } else {
        ctors.join(", ")
    };
    s += &format!("const xs: any[] = [{elems}];\n");
    // The callee arrives late: after the elements, through a chain.
    s += "let g: any = f;\n";
    for _ in 0..40 {
        s += "g = [g][0];\n";
    }
    s += "let t = 0; for (const x of xs) t += g(x);\nconsole.log(t);\n";
    s
}

/// The precise graph checks its work bound during generation, fill and replay.
/// Its caller discards the interrupted graph and finishes in the finite domain.
#[test]
fn wbound_holds_inside_one_fill_and_replay() {
    // v=0: member reads of a parameter that holds n literals (rule replays
    // in the fill); v=1: method calls on n class instances (ThisTo /
    // callee replays).
    for (v, n) in [(0u32, 60usize), (1, 30)] {
        let src = fixture(v, n);
        let full = run(&src, None);
        assert!(
            !full.stats.aborted && !full.stats.widened,
            "v={v}: no bound, no widening"
        );
        assert!(
            full.stats.work > 30_000,
            "v={v}: the fixture does enough work"
        );
        let path = "main.ts";
        let module = perry_parser::parse_typescript(&src, path).expect("parses");
        let hir = perry_hir::lower_module(&module, "main", path).expect("lowers");
        let sorted = [(path, &hir)];
        for bound in [1, full.stats.work / 2] {
            let cfg = FactsConfig {
                max_work: Some(bound),
                ..Default::default()
            };
            let act = crate::model::Act {
                inert: true,
                ..Default::default()
            };
            let (mut graph, _, _) = crate::generate(
                &sorted,
                &cfg,
                None,
                None,
                Some(act),
                crate::Hold::Midway,
                std::time::Instant::now(),
                0,
            );
            let gen_work = graph.m.work.get();
            graph.m.solve();
            let charged = graph.m.work.get();
            assert!(
                graph.m.aborted && graph.m.work_exceeded(),
                "v={v} b={bound}"
            );
            // BOUND1 R-WORK: building the graph is charged too (node
            // births, edge probes) before the solve's first check; past
            // what the build charged, the solve stops within one step.
            assert!(
                charged <= bound.max(gen_work) + 100,
                "v={v} b={bound}: charged {charged}, the build {gen_work}"
            );
            // Past an explicit limit the analysis stops, claims nothing and
            // names the limit: the compile fails (owner 2026-12-12: there
            // is no fallback to regenerate in).
            let pf = run(&src, Some(bound));
            assert!(pf.stats.aborted && !pf.stats.widened, "v={v} b={bound}");
            assert!(pf.sites.is_empty(), "v={v} b={bound}: no fact claimed");
            let e = pf.bound_error.as_deref().unwrap_or_default();
            assert!(
                e.contains("max_work") && e.contains("PERRY_FACTS_MAX_WORK"),
                "v={v} b={bound}: {e}"
            );
        }
    }
}
