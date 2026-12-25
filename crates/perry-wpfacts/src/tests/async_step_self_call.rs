//! Rule NESTED-SITE-RUN: the object of an async generator is its step closure,
//! and the step resumes itself after an `await`. That call folds onto the site
//! the closure was made at, also in a run keyed by such an object, which names
//! no site (#18151). A run per resuming call made new generator objects, each
//! of which was a new run.
use super::*;

/// Solves `src`: it reaches its fixpoint, and with few runs. The runs are what
/// multiplied: without the rule the levels below take more than 300, and the
/// recursions had more than 1000 when a bound stopped them; with it each takes
/// fewer than 170, about 1.5 million units of work. The bounds here only end a
/// solve that grows.
#[track_caller]
fn converges(src: &str) {
    let src = format!("{src}\nh(2).next().then((r: any) => console.log(r.value));\n");
    let module = perry_parser::parse_typescript(&src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
    let cfg = FactsConfig {
        max_work: Some(40_000_000),
        max_pts: Some(16_000_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(
        !pf.stats.aborted && !pf.stats.widened,
        "the solve reaches its fixpoint: {:?}",
        pf.stats
    );
    assert!(
        pf.stats.instances <= 200,
        "{} runs of the steps",
        pf.stats.instances
    );
}

#[test]
fn a_generator_that_delegates_to_itself() {
    converges("async function* h(n: number): any { yield n; if (n) yield* h(n - 1); }");
}

#[test]
fn a_generator_that_iterates_itself() {
    converges(
        "async function* h(n: number): any { yield n; if (n) for await (const y of h(n - 1)) yield y; }",
    );
}

#[test]
fn two_generators_that_delegate_to_each_other() {
    converges(
        "async function* g(n: number): any { yield n; if (n) yield* h(n - 1); }
         async function* h(n: number): any { yield n; if (n) yield* g(n - 1); }",
    );
}

/// No recursion: a run per resuming call was a factor for each level.
#[test]
fn levels_of_delegation_do_not_multiply() {
    converges(
        "async function* f(n: number): any { yield n; }
         async function* g(n: number): any { yield* f(n); yield* f(n); }
         async function* h(n: number): any { yield* g(n); yield* g(n); }",
    );
}
