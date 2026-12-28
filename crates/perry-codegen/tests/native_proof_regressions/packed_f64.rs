use super::*;

/// The versioned packed-f64 loop without the quiet-site facts. Its fast
/// clone is entered only when no call survived in its emitted blocks, and
/// that scan, not the length hoist's walker, is its proof: the clone is not
/// asked (#14537) and keeps its inline range store with the side exit. The
/// slow clone is an ordinary loop: without the facts' word on its sites the
/// hoist is refused and its condition reads `values.length` at every step.
fn assert_facts_less_packed_loop_keeps_the_fast_clone(ir: &str) {
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "the packed-f64 loop guard does not hang on the quiet-site facts:\n{ir}"
    );
    let body = ir
        .find("\nfor.packed_f64_fast.body.")
        .map(|at| &ir[at + 1..])
        .map(|rest| &rest[..rest.find("\n\n").unwrap_or(rest.len())])
        .unwrap_or_else(|| panic!("expected the packed-f64 fast body:\n{ir}"));
    assert!(
        body.contains("label %packed_f64_range_store.fast.")
            && body.contains("label %packed_f64_range_store.side_exit."),
        "the fast clone stores through the inline range store with its side exit:\n{body}\n\n{ir}"
    );
    let slow_cond = ir
        .find("\nfor.packed_f64_slow.cond.")
        .map(|at| &ir[at + 1..])
        .map(|rest| &rest[..rest.find("\n\n").unwrap_or(rest.len())])
        .unwrap_or_else(|| panic!("expected the packed-f64 slow condition:\n{ir}"));
    assert!(
        slow_cond.contains("label %plen."),
        "without the facts the slow clone reads its length at every step:\n{slow_cond}\n\n{ir}"
    );
}

#[test]
fn packed_f64_loop_store_update_without_quiet_facts_keeps_the_fast_clone() {
    let ir =
        compile_ir_for_module_with_opts(packed_f64_store_update_module(), empty_opts()).unwrap();
    assert_facts_less_packed_loop_keeps_the_fast_clone(&ir);
}

#[test]
fn packed_f64_loop_unary_math_store_without_quiet_facts_keeps_the_fast_clone() {
    let ir = compile_ir_for_module_with_opts(packed_f64_unary_math_store_module(), empty_opts())
        .unwrap();
    assert_facts_less_packed_loop_keeps_the_fast_clone(&ir);
}
