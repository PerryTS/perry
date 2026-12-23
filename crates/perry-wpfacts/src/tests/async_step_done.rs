//! `AsyncStepDone(value)` is `Promise.resolve(value)` where an async step
//! ends (the HIR's definition). An async generator object is its step
//! closure, so `it.next()` returns that promise: a `.then` handler receives
//! the iterator result `{ value, done }` (ECMA-262 27.6.1.2,
//! 27.6.3.4 AsyncGeneratorCompleteStep). Before, the step's value was the
//! raw record: `await` hid it, but a handler never ran.

use super::*;

/// Whether `hit` is an active body in `src` (generators transformed).
fn hit_runs(src: &str) -> bool {
    let module = perry_parser::parse_typescript(src, "t.ts").expect("parses");
    let mut hir = perry_hir::lower_module(&module, "t", "t.ts").expect("lowers");
    perry_transform::transform_generators(&mut hir);
    let pf = crate::compute(&[("t.ts".to_string(), &hir)], &FactsConfig::default());
    assert!(pf.body_reach.complete, "activated");
    let id = hir
        .functions
        .iter()
        .find(|f| f.name == "hit")
        .expect("hit")
        .id;
    pf.body_reach.bodies.iter().any(|(_, i, _)| *i == id)
}

#[test]
fn a_then_handler_on_async_generator_next_receives_the_record() {
    assert!(hit_runs(
        r#"
function hit(r: any) { return r.value; }
async function* rows() { yield 1; }
const it = rows();
it.next().then((r) => console.log(hit(r)));
"#
    ));
}

#[test]
fn a_then_handler_after_return_receives_the_done_record() {
    assert!(hit_runs(
        r#"
function hit(r: any) { return r.done; }
async function* rows() { yield 1; }
const it = rows();
it.return(5);
it.next().then((r) => console.log(hit(r)));
"#
    ));
}
