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
        parity_case!("array/test_gap_12015_array_accessor_call_order"),
        parity_case!("iterator/test_gap_iterator_step_record"),
        parity_case!("class/test_gap_instanceof_alias_after_global_replaced"),
        parity_case!("class/test_gap_instanceof_replaced_global_ctor"),
        parity_case!("function/test_gap_qsctor2_builtins"),
        parity_case!("object/test_gap_11868_object_constructor_intrinsic"),
        parity_case!("object/test_gap_anon_descriptor_semantics"),
        parity_case!("regex/test_gap_10179_regexp_cache"),
        parity_case!("array/test_gap_array_side_mask_covers_a_pointer_stored_at_a_late_index"),
        parity_case!("generator/test_gap_generator_intrinsic_shape_keys"),
        parity_case!("map/test_gap_11869_map_constructor_getter"),
        parity_case!("regex/test_gap_regexp_typed_sites"),
    ] {
        converges(name, src, 20_000_000);
    }
}
