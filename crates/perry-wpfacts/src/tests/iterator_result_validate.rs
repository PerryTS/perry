use super::*;

/// Every stop the solve reports for `src` (STOP_ON_TOP capture), after the
/// async/generator transforms the compile pipeline runs.
fn stops_of(src: &str) -> Vec<String> {
    let ast = perry_parser::parse_typescript(src, "iter.ts").unwrap();
    let mut hir = perry_hir::lower_module(&ast, "iter", "iter.ts").unwrap();
    assert!(
        format!("{hir:?}").contains("js_iterator_result_validate"),
        "for await must lower to the validator"
    );
    perry_transform::transform_async_to_generator(&mut hir);
    perry_transform::transform_generators(&mut hir);
    crate::topstop::capture_on();
    let _ = compute(&[("iter.ts".into(), &hir)], &FactsConfig::default());
    crate::topstop::take_captured()
}

fn validate_stops(src: &str) -> Vec<String> {
    stops_of(src)
        .into_iter()
        .filter(|s| s.contains("js_iterator_result_validate"))
        .collect()
}

/// `js_iterator_result_validate` returns its object argument and otherwise
/// throws the runtime's TypeError (`perry-runtime` `symbol/iterator.rs`): the
/// `for await` check over an async generator creates no unknown value.
#[test]
fn for_await_over_an_async_generator_has_no_validate_stop() {
    let stops = validate_stops(include_str!("iterator_result_validate_gen.ts"));
    assert!(stops.is_empty(), "{}", stops.join("\n"));
}

/// The same check over an object with a custom `[Symbol.asyncIterator]`
/// whose `next` returns plain result objects.
#[test]
fn for_await_over_a_custom_async_iterable_has_no_validate_stop() {
    let stops = validate_stops(include_str!("iterator_result_validate_custom.ts"));
    assert!(stops.is_empty(), "{}", stops.join("\n"));
}
