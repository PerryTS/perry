//! An `%IteratorPrototype%` helper whose receiver's `next` or `return` is a
//! helper again (ECMA-262 27.1.4): each step the helper makes runs the helper
//! on the same receiver. The step is one call per (root, member), so the
//! solve ends.
use super::*;

/// Solves `src` within the work bound.
#[track_caller]
fn converges(src: &str) {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let cfg = FactsConfig {
        max_work: Some(500_000),
        ..FactsConfig::default()
    };
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &cfg);
    assert!(
        !pf.stats.aborted && !pf.stats.widened,
        "the solve reaches its fixpoint: {:?}",
        pf.stats
    );
}

#[test]
fn a_next_that_is_a_helper_joins_its_step() {
    converges(
        r#"
const it: any = () => 1;
it.next = (Iterator.prototype as any).map;
console.log(typeof (Iterator.prototype as any).map.call(it, (x: any) => x));
"#,
    );
}

#[test]
fn a_return_that_is_a_helper_joins_its_step() {
    converges(
        r#"
const it: any = { next: () => ({ done: true, value: 1 }) };
it.return = (Iterator.prototype as any).drop;
console.log(typeof (Iterator.prototype as any).drop.call(it, 1));
"#,
    );
}

#[test]
fn a_generator_whose_next_is_a_helper_joins_its_step() {
    converges(
        r#"
function* g() { yield 1; }
const it: any = g();
it.next = (Iterator.prototype as any).map;
console.log(typeof it.map((x: any) => x));
"#,
    );
}
