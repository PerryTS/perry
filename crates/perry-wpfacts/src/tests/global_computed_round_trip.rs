//! #15910: a read and a write of the global object under a key the solver
//! cannot name, and the parity cases that ran out of compile time on that
//! shape, reach the fixpoint far inside an explicit work bound.
use super::*;

fn converges(name: &str, src: &str, max_work: u64) {
    let pf = facts_with(
        src,
        FactsConfig {
            max_work: Some(max_work),
            ..Default::default()
        },
    );
    eprintln!(
        "{name}: work {} phase_work {}",
        pf.stats.work, pf.stats.phase_work
    );
    assert!(!pf.stats.aborted, "{name}: {:?}", pf.bound_error);
}

#[test]
fn unknown_key_round_trip_on_the_global_object() {
    converges(
        "round trip",
        "export {};
        const g: any = globalThis;
        const name: string = String(Math.random());
        g[name] = g[name];",
        1_000_000,
    );
}

macro_rules! parity_case {
    ($path:literal) => {
        (
            $path,
            include_str!(concat!("../../../../tests/parity/language/", $path, ".ts")),
        )
    };
}

#[test]
fn gap_cases_that_timed_out() {
    for (name, src) in [
        parity_case!("array/array-accessor-call-order"),
        parity_case!("iterator/iterator-step-record"),
        parity_case!("class/instanceof-alias-after-global-replaced"),
        parity_case!("class/instanceof-replaced-global-ctor"),
        parity_case!("function/qsctor2-builtins"),
        parity_case!("object/object-constructor-intrinsic"),
        parity_case!("object/anon-descriptor-semantics"),
        parity_case!("regex/regexp-cache"),
        parity_case!("array/array-side-mask-covers-a-pointer-stored-at-a-late-index"),
        parity_case!("generator/generator-intrinsic-shape-keys"),
        parity_case!("map/map-constructor-getter"),
        parity_case!("regex/regexp-typed-sites"),
    ] {
        converges(name, src, 20_000_000);
    }
}
