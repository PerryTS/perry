use super::*;

/// Facts for `src` after the async/generator transforms the compile pipeline
/// runs, with every stop the solve reports (STOP_ON_TOP capture).
fn solve(src: &str, get_async_iterator: bool) -> (perry_hir::Module, ProgramFacts, Vec<String>) {
    let ast = perry_parser::parse_typescript(src, "await.ts").unwrap();
    let mut hir = perry_hir::lower_module(&ast, "await", "await.ts").unwrap();
    assert_eq!(
        format!("{hir:?}").contains("GetAsyncIterator"),
        get_async_iterator,
        "the loop's GetIterator(async)"
    );
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
    crate::topstop::capture_on();
    let pf = compute(&[("await.ts".into(), &hir)], &FactsConfig::default());
    let stops = crate::topstop::take_captured();
    (hir, pf, stops)
}

/// Does the body of `class.probe` run?
fn runs(hir: &perry_hir::Module, pf: &ProgramFacts, class: &str) -> bool {
    let c = hir.classes.iter().find(|c| c.name == class).unwrap();
    let m = c.methods.iter().find(|m| m.name == "probe").unwrap();
    pf.body_reach.bodies.iter().any(|(_, id, _)| *id == m.id)
}

/// `for await (x of src)` (GetIterator(src, async), ECMA-262 7.4.3; the loop
/// variable is IteratorValue of each awaited `next()` result): the classes in
/// `seen` reach the loop variable, `Unused` (constructed, never iterated)
/// does not, and nothing stops. `get_async_iterator`: the loop lowers to
/// `Expr::GetAsyncIterator` (a call of an async generator function steps
/// the generator directly).
fn check(src: &str, get_async_iterator: bool, seen: &[&str]) {
    let (hir, pf, stops) = solve(src, get_async_iterator);
    assert!(stops.is_empty(), "{}", stops.join("\n"));
    assert!(pf.body_reach.complete);
    for class in seen {
        assert!(
            runs(&hir, &pf, class),
            "{class}.probe must run on the loop variable"
        );
    }
    assert!(!runs(&hir, &pf, "Unused"), "Unused.probe must not run");
}

/// An async generator: its own `[Symbol.asyncIterator]` returns itself, and
/// `next()` settles to the yielded value's result.
#[test]
fn for_await_over_an_async_generator_gets_the_yielded_values() {
    check(include_str!("for_await_values_gen.ts"), false, &["Yielded"]);
}

/// A class with `[Symbol.asyncIterator]`: the method's result is the
/// iterator, its `next()` results are awaited.
#[test]
fn for_await_over_a_class_async_iterable_gets_its_values() {
    check(include_str!("for_await_values_class.ts"), true, &["Custom"]);
}

/// An object literal with `[Symbol.asyncIterator]` whose `next` is async.
#[test]
fn for_await_over_a_literal_async_iterable_gets_its_values() {
    check(include_str!("for_await_values_literal.ts"), true, &["Lit"]);
}

/// An array the loop does not know to be one: no `@@asyncIterator`, so
/// CreateAsyncFromSyncIterator over its array iterator; each element is
/// awaited (a promise's settled value).
#[test]
fn for_await_over_an_array_gets_the_awaited_elements() {
    check(
        include_str!("for_await_values_array.ts"),
        true,
        &["Plain", "Settled"],
    );
}

/// A sync generator: CreateAsyncFromSyncIterator over the generator; each
/// yielded value is awaited.
#[test]
fn for_await_over_a_sync_generator_gets_the_awaited_values() {
    check(
        include_str!("for_await_values_syncgen.ts"),
        true,
        &["Plain", "Settled"],
    );
}
