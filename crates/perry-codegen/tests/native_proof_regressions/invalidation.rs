//! LOWERING (#7505): nothing here is pinned any more, and that is the point.
//!
//! Fifteen tests used to pin `NativeRootsPin::native()` because their subject —
//! buffer/length fact invalidation — is lowering-independent but their
//! *assertion* was not: `assert_buffer_store_uses_dynamic_fallback` proved the
//! absence of a native buffer GEP with a MODULE-WIDE
//! `!ir.contains("getelementptr inbounds i8")`, and the shadow-stack lowering's
//! own inline slot addressing (#7088) emits exactly that instruction for
//! reasons that have nothing to do with a buffer store. Under `PERRY_RS4GC=0`
//! all fifteen reported a stale proof that was never emitted.
//!
//! The pin stopped the false alarm without making the assertion right: the
//! proxy still could not tell the native buffer GEP it meant to catch from an
//! unrelated proven access elsewhere in the module, or from any other
//! `inbounds i8` a future pass emits. The assertion now follows the data flow
//! instead — `native_proof_support::native_buffer_element_geps` accepts only an
//! `inbounds` GEP taken off a pointer loaded out of a Buffer view's DATA slot,
//! and refuses to certify a function that lowered no buffer view at all. So the
//! claim holds under both lowerings, unpinned, and
//! `the_native_buffer_gep_detector_fires_on_a_proven_store` (below) is what
//! proves the reader can still see the thing it is asserting the absence of.

use super::*;

/// The control for every `assert_buffer_store_uses_dynamic_fallback` in this
/// file: the SAME store with its proof intact must emit the unchecked native
/// element address, under BOTH lowerings.
///
/// Without this, the fifteen negatives below are once again a claim nobody has
/// watched go the other way. With it, a reader that stopped recognising the
/// native buffer GEP — the failure mode that made the old module-wide grep
/// vacuous — turns this test red instead of turning those fifteen green.
#[test]
fn the_native_buffer_gep_detector_fires_on_a_proven_store() {
    let proven = || {
        vec![
            buffer_let(1, "src", int(8)),
            buffer_let(2, "dst", int(8)),
            for_loop(3, length(2), vec![buffer_set(2, local(3))]),
            Stmt::Return(Some(int(0)), 0),
        ]
    };

    let native = {
        let _pin = NativeRootsPin::native();
        compile_ir("proven_buffer_store_native.ts", proven())
    };
    assert_native_buffer_element_access(probe_body(&native), "proven store, native roots");

    let shadow = {
        let _pin = NativeRootsPin::shadow();
        compile_ir("proven_buffer_store_shadow.ts", proven())
    };
    assert_native_buffer_element_access(probe_body(&shadow), "proven store, shadow stack");

    // …and the invalidated twin of that same store does not, in either
    // lowering. This is the differential the pins were standing in for.
    let invalidated = || {
        vec![
            buffer_let(1, "buf", int(8)),
            for_loop(
                2,
                length(1),
                vec![
                    number_let(3, "j", true, bit_or_zero(local(2))),
                    Stmt::Expr(Expr::LocalSet(3, Box::new(int(16)))),
                    buffer_set(1, local(3)),
                ],
            ),
            Stmt::Return(Some(int(0)), 0),
        ]
    };
    for (pin_native, name) in [
        (true, "invalidated_native.ts"),
        (false, "invalidated_shadow.ts"),
    ] {
        let ir = {
            let _pin = if pin_native {
                NativeRootsPin::native()
            } else {
                NativeRootsPin::shadow()
            };
            compile_ir(name, invalidated())
        };
        assert_buffer_store_uses_dynamic_fallback(&ir);
    }
}

fn block_between<'a>(ir: &'a str, start: &str, end: &str) -> &'a str {
    let start_pos = ir.find(start).unwrap_or_else(|| {
        panic!("missing block start marker {start:?} in IR:\n{ir}");
    });
    let after_start = &ir[start_pos + 1..];
    let end_pos = after_start.find(end).unwrap_or_else(|| {
        panic!("missing block end marker {end:?} after {start:?} in IR:\n{ir}");
    });
    &after_start[..end_pos]
}

#[test]
fn localset_invalidates_native_i32_alias_facts() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop(
            2,
            length(1),
            vec![
                number_let(3, "j", true, bit_or_zero(local(2))),
                Stmt::Expr(Expr::LocalSet(3, Box::new(int(16)))),
                buffer_set(1, local(3)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("native_i32_alias_invalidation.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn update_invalidates_native_i32_alias_facts() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop(
            2,
            length(1),
            vec![
                number_let(3, "j", true, bit_or_zero(local(2))),
                Stmt::Expr(increment(3)),
                buffer_set(1, local(3)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("native_i32_alias_update_invalidation.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn localset_invalidates_min_length_facts() {
    let body = vec![
        buffer_let(1, "src", int(8)),
        buffer_let(2, "dst", int(8)),
        number_let(3, "n", true, Expr::MathMin(vec![length(1), length(2)])),
        Stmt::Expr(Expr::LocalSet(3, Box::new(int(16)))),
        for_loop(4, local(3), vec![buffer_set(2, local(4))]),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("min_length_invalidation.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn localset_invalidates_active_bounded_buffer_index_facts() {
    let body = vec![
        number_let(1, "n", false, int(8)),
        buffer_let(2, "buf", local(1)),
        for_loop(
            3,
            local(1),
            vec![
                Stmt::Expr(Expr::LocalSet(3, Box::new(int(16)))),
                buffer_set(2, local(3)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("bounded_buffer_index_invalidation.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn inner_loop_bounded_buffer_fact_is_removed_after_outer_fact_invalidation() {
    let body = vec![
        number_let(1, "n", false, int(8)),
        buffer_let(2, "a", local(1)),
        buffer_let(3, "b", int(8)),
        for_loop(
            4,
            local(1),
            vec![
                for_loop(
                    5,
                    length(3),
                    vec![Stmt::Expr(Expr::LocalSet(4, Box::new(int(16))))],
                ),
                buffer_set(3, local(5)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("nested_loop_scope_invalidation.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

/// The condition block that starts a versioned loop copy. `dispatch` (the
/// guard's target) enters the copy through its `for.reenter` block, which the
/// latch poll also branches to and which is laid out after the copy's blocks.
fn loop_copy_condition<'a>(body: &'a str, dispatch: &str) -> &'a str {
    let successor = |label: &str| {
        block_between(body, &format!("\n{label}:"), "\n\n")
            .rsplit("label %")
            .next()
            .and_then(|l| l.split([',', ' ', '\n']).next())
            .expect("a loop copy's entry blocks end in a branch")
    };
    let reenter = successor(dispatch);
    assert!(reenter.starts_with("for.reenter."), "{reenter}:\n{body}");
    successor(reenter)
}

/// A stale length source never certifies a native store. A counter-versioned
/// loop (fa6faf8bfa, 97ce0b74eb) has two copies: the CHECKED copy keeps the
/// `js_buffer_set` fallback, and the FAST copy is entered only when the entry
/// guard proves the counter's last value is within the length the runtime
/// returned for this buffer (`js_buffer_length`), not the invalidated source.
/// So every unchecked native element address must sit in the fast copy, and a
/// conjunct of its guard must compare against that runtime length.
fn assert_stale_length_store_is_checked_or_runtime_versioned(ir: &str) {
    let body = probe_body(ir);
    let geps = native_proof_support::native_buffer_element_geps(body);
    if geps.is_empty() {
        assert_buffer_store_uses_dynamic_fallback(ir);
        return;
    }
    assert!(
        body.contains("call void @js_buffer_set"),
        "the checked copy must keep the Buffer store fallback:\n{body}"
    );
    let defs: std::collections::HashMap<&str, &str> = body
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('%'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(reg, def)| (reg.trim(), def.trim()))
        .collect();
    let guard = body
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("br i1 ") && line.contains("label %for.counter.fast."))
        .unwrap_or_else(|| {
            panic!("native buffer GEP(s) {geps:?} outside a counter-versioned loop:\n{body}")
        });
    let label_after = |line: &str, prefix: &str| -> String {
        let at = line.find(prefix).expect("branch label") + "label %".len();
        line[at..]
            .split(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap()
            .to_string()
    };
    let copy_entry = |dispatch: &str| -> usize {
        let target = loop_copy_condition(body, dispatch);
        body.find(&format!("\n{target}:"))
            .unwrap_or_else(|| panic!("missing loop copy {target}:\n{body}"))
    };
    let fast = copy_entry(&label_after(guard, "label %for.counter.fast."));
    let checked = copy_entry(&label_after(guard, "label %for.counter.checked."));
    for gep in &geps {
        let at = body.find(&format!("\n  {gep} = ")).expect("GEP definition");
        let in_fast = if fast < checked {
            (fast..checked).contains(&at)
        } else {
            at >= fast
        };
        assert!(
            in_fast,
            "native buffer GEP {gep} outside the guarded fast copy:\n{body}"
        );
    }
    // The guard: `and i1` conjuncts down to an `icmp sle i64 %last, %len` whose
    // `%len` widens a slot written only from `js_buffer_length`.
    let runtime_length_slot = |slot: &str| {
        let stores: Vec<&str> = body
            .lines()
            .map(str::trim)
            .filter(|line| {
                line.starts_with("store i32 ") && line.ends_with(&format!(", ptr {slot}"))
            })
            .collect();
        !stores.is_empty()
            && stores.iter().all(|line| {
                let value = line["store i32 ".len()..].split(',').next().unwrap();
                defs.get(value)
                    .is_some_and(|def| def.starts_with("call i32 @js_buffer_length("))
            })
    };
    let runtime_bound = |def: &str| {
        def.strip_prefix("icmp sle i64 ")
            .and_then(|ops| ops.split(", ").nth(1))
            .and_then(|len| defs.get(len))
            .and_then(|def| def.strip_prefix("zext i32 "))
            .and_then(|wide| defs.get(wide.split(' ').next().unwrap()))
            .and_then(|def| def.strip_prefix("load i32, ptr "))
            .is_some_and(runtime_length_slot)
    };
    let mut work = vec![guard["br i1 ".len()..].split(',').next().unwrap()];
    let mut found = false;
    while let Some(reg) = work.pop() {
        let Some(def) = defs.get(reg) else { continue };
        if let Some(ops) = def.strip_prefix("and i1 ") {
            work.extend(ops.split(", ").filter(|op| op.starts_with('%')));
        } else if runtime_bound(def) {
            found = true;
        }
    }
    assert!(
        found,
        "fast copy with native buffer GEP(s) {geps:?} is not guarded by the runtime \
         buffer length:\n{body}"
    );
}

/// What the local length bound cannot prove, the entry guard of a
/// counter-versioned loop must test: for `i <= n` the guard's end is the
/// bound PLUS ONE (`counter_entry_check`: `last = bound` for `<=`, the end is
/// `last + 1`), and for a counter that may start below zero the guard tests
/// the counter's entry value `>= 0`. Either the store stays the checked
/// `js_buffer_set` alone, or [`assert_stale_length_store_is_checked_or_runtime_versioned`]
/// holds AND the guard carries these conjuncts.
fn assert_out_of_range_counter_store_is_entry_guarded(ir: &str, inclusive: bool) {
    assert_stale_length_store_is_checked_or_runtime_versioned(ir);
    let body = probe_body(ir);
    if native_proof_support::native_buffer_element_geps(body).is_empty() {
        return;
    }
    let defs: std::collections::HashMap<&str, &str> = body
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with('%'))
        .filter_map(|line| line.split_once(" = "))
        .map(|(reg, def)| (reg.trim(), def.trim()))
        .collect();
    let guard = body
        .lines()
        .map(str::trim)
        .find(|line| line.starts_with("br i1 ") && line.contains("label %for.counter.fast."))
        .expect("checked above: a counter-versioned loop");
    let mut conjuncts = Vec::new();
    let mut work = vec![guard["br i1 ".len()..].split(',').next().unwrap()];
    while let Some(reg) = work.pop() {
        let Some(def) = defs.get(reg) else { continue };
        if let Some(ops) = def.strip_prefix("and i1 ") {
            work.extend(ops.split(", ").filter(|op| op.starts_with('%')));
        } else {
            conjuncts.push(*def);
        }
    }
    // The counter slot: the one the fast copy's condition compares.
    let fast_entry = guard
        .split("label %")
        .nth(1)
        .and_then(|l| l.split([',', ' ']).next())
        .expect("fast label");
    let cond_label = loop_copy_condition(body, fast_entry);
    let cond_block = block_between(body, &format!("\n{cond_label}:"), "\n\n");
    let counter_slot = cond_block
        .lines()
        .map(str::trim)
        .find_map(|line| line.split_once(" = load i32, ptr ").map(|(_, slot)| slot))
        .unwrap_or_else(|| panic!("the fast condition loads its counter:\n{cond_block}"));
    let counter_floor = conjuncts.iter().any(|def| {
        def.strip_prefix("icmp sge i32 ")
            .and_then(|ops| ops.strip_suffix(", 0"))
            .and_then(|x| defs.get(x))
            .is_some_and(|load| *load == format!("load i32, ptr {counter_slot}"))
    });
    assert!(
        counter_floor,
        "the fast copy's guard must test the counter's entry value >= 0 \
         (counter slot {counter_slot}); conjuncts {conjuncts:?}:\n{body}"
    );
    if inclusive {
        // `end = last + 1` with `last` the sign-extended bound itself, not `bound - 1`.
        let end_is_bound_plus_one = conjuncts.iter().any(|def| {
            def.strip_prefix("icmp sle i64 ")
                .and_then(|ops| ops.split(", ").next())
                .and_then(|end| defs.get(end))
                .and_then(|end| end.strip_prefix("add i64 "))
                .and_then(|ops| ops.strip_suffix(", 1"))
                .and_then(|last| defs.get(last))
                .is_some_and(|last| last.starts_with("sext i32 "))
        });
        assert!(
            end_is_bound_plus_one,
            "for `i <= n` the guard must admit only `n + 1 <= length`; \
             conjuncts {conjuncts:?}:\n{body}"
        );
    }
}

#[test]
fn localset_invalidates_buffer_view_local_length_sources() {
    let body = vec![
        number_let(1, "n", true, int(8)),
        buffer_let(2, "buf", local(1)),
        Stmt::Expr(Expr::LocalSet(1, Box::new(int(16)))),
        for_loop(3, local(1), vec![buffer_set(2, local(3))]),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("buffer_length_source_invalidation.ts", body);
    assert_stale_length_store_is_checked_or_runtime_versioned(&ir);
}

#[test]
fn update_invalidates_buffer_view_local_length_sources() {
    let body = vec![
        number_let(1, "n", true, int(8)),
        buffer_let(2, "buf", local(1)),
        Stmt::Expr(increment(1)),
        for_loop(3, local(1), vec![buffer_set(2, local(3))]),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("buffer_length_source_update_invalidation.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn negative_loop_counter_does_not_emit_inbounds_buffer_gep() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop_with_start_and_update(
            2,
            int(-1),
            length(1),
            Some(increment(2)),
            vec![buffer_set(1, local(2))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("negative_loop_counter_buffer_bounds.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn decrementing_loop_update_does_not_emit_inbounds_buffer_gep() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop_with_start_and_update(
            2,
            int(0),
            length(1),
            Some(decrement(2)),
            vec![buffer_set(1, local(2))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("decrementing_loop_update_buffer_bounds.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn body_counter_mutation_does_not_emit_inbounds_buffer_gep() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop(
            2,
            length(1),
            vec![Stmt::Expr(decrement(2)), buffer_set(1, local(2))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("body_counter_mutation_buffer_bounds.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn inclusive_length_loop_does_not_emit_inbounds_buffer_gep() {
    let body = vec![
        buffer_let(1, "buf", int(8)),
        for_loop_with_op_start_and_update(
            2,
            int(0),
            CompareOp::Le,
            length(1),
            Some(increment(2)),
            vec![buffer_set(1, local(2))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("inclusive_length_loop_buffer_bounds.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
    let cond_ir = block_between(&ir, "\nfor.cond.", "\nfor.body.");
    // An overflow-exit counter leaves on its overflow flag first; the bound
    // compare is in the in-range block that branch continues to.
    let cond_ir = if cond_ir.contains("label %for.cond.in_range.") {
        block_between(&ir, "\nfor.cond.in_range.", "\n\n")
    } else {
        cond_ir
    };
    assert!(
        cond_ir.contains("icmp sle i32"),
        "`i <= buf.length` with hoisted i32 length must lower as signed <=:\n{cond_ir}"
    );
    assert!(
        !cond_ir.contains("icmp slt i32"),
        "`i <= buf.length` must not be narrowed to signed <:\n{cond_ir}"
    );
}

#[test]
fn inclusive_array_length_write_uses_extension_capable_index_set_path() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop_with_op_start_and_update(
            2,
            int(0),
            CompareOp::Le,
            length(1),
            Some(increment(2)),
            vec![array_set(1, local(2), local(2))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("inclusive_array_length_write.ts", body);
    assert!(
        ir.contains("\nidxset.check_cap."),
        "`arr[i]` under `i <= arr.length` must keep the capacity check path:\n{ir}"
    );
    assert!(
        ir.contains("\nidxset.extend_inline."),
        "`arr[i]` under `i <= arr.length` must keep the inline length-extension path:\n{ir}"
    );
    assert!(
        ir.contains("call i64 @js_array_set_f64_extend"),
        "`arr[i]` under `i <= arr.length` must keep the realloc-capable fallback:\n{ir}"
    );
}

fn array_alias_let(id: u32, name: &str, source_id: u32) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: name.to_string(),
        ty: Type::Array(Box::new(Type::Number)),
        mutable: false,
        init: Some(local(source_id)),
    }
}

fn assert_no_packed_f64_loop(ir: &str) {
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "invalidated array proof must not emit a packed-f64 loop guard:\n{ir}"
    );
    assert!(
        !ir.contains("for.packed_f64_fast"),
        "invalidated array proof must not emit the packed-f64 fast clone:\n{ir}"
    );
}

fn assert_no_packed_f64_loop_artifacts(artifact: &serde_json::Value) {
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["consumer"].as_str(),
                Some(
                    "packed_f64_loop_guard"
                        | "packed_f64_loop_load"
                        | "packed_f64_loop_store"
                        | "packed_f64_loop_store_side_exit"
                )
            ) || record["expr_kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("PackedF64Loop"))
                || record_has_raw_f64_layout_fact(record, "consumed_facts", "consumed")
                    && record["consumer"]
                        .as_str()
                        .is_some_and(|consumer| consumer.starts_with("packed_f64_loop"))
        }),
        "invalidated alias mutation must not emit packed-f64 loop artifact records:\n{artifact:#}"
    );
}

fn assert_no_packed_i32_loop(ir: &str) {
    assert!(
        !ir.contains("for.packed_i32_fast"),
        "invalidated array proof must not emit a packed-i32 fast clone:\n{ir}"
    );
}

fn assert_no_packed_u32_loop(ir: &str) {
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_u32_array_loop_guard"),
        "invalidated array proof must not emit a packed-u32 loop guard:\n{ir}"
    );
    assert!(
        !ir.contains("for.packed_u32_fast"),
        "invalidated array proof must not emit a packed-u32 fast clone:\n{ir}"
    );
}

fn assert_no_packed_i32_loop_artifacts(artifact: &serde_json::Value) {
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["consumer"].as_str(),
                Some(
                    "packed_i32_loop_guard"
                        | "packed_i32_loop_fallback"
                        | "packed_i32_loop_load"
                        | "packed_i32_loop_load_f64"
                )
            ) || record["expr_kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("PackedI32Loop"))
                || record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_i32")
        }),
        "invalidated alias mutation must not emit packed-i32 loop artifact records:\n{artifact:#}"
    );
}

fn assert_no_packed_u32_loop_artifacts(artifact: &serde_json::Value) {
    let records = artifact["records"].as_array().unwrap();
    assert!(
        !records.iter().any(|record| {
            matches!(
                record["consumer"].as_str(),
                Some(
                    "packed_u32_loop_guard"
                        | "packed_u32_loop_fallback"
                        | "packed_u32_loop_load"
                        | "packed_u32_loop_load_f64"
                )
            ) || record["expr_kind"]
                .as_str()
                .is_some_and(|kind| kind.starts_with("PackedU32Loop"))
                || record_has_array_kind_fact(record, "consumed_facts", "consumed", "packed_u32")
        }),
        "invalidated alias mutation must not emit packed-u32 loop artifact records:\n{artifact:#}"
    );
}

fn record_has_effect_fact(
    record: &serde_json::Value,
    list: &str,
    state: &str,
    detail: &str,
) -> bool {
    record[list].as_array().is_some_and(|facts| {
        facts.iter().any(|fact| {
            fact["kind"] == "effect"
                && fact["state"] == state
                && fact["fact_id"]
                    .as_str()
                    .is_some_and(|fact_id| fact_id.ends_with(detail))
        })
    })
}

fn packed_read_sum_loop_body(prefix: Vec<Stmt>) -> Vec<Stmt> {
    let mut body = vec![number_array_let(1, "arr", vec![1, 2, 3])];
    body.extend(prefix);
    body.extend([
        number_let(3, "sum", true, int(0)),
        for_loop(
            4,
            length(1),
            vec![Stmt::Expr(Expr::LocalSet(
                3,
                Box::new(add(local(3), index_get(1, local(4)))),
            ))],
        ),
        Stmt::Return(Some(local(3)), 0),
    ]);
    body
}

#[test]
fn packed_f64_read_loop_uses_stable_noalias_array_proof() {
    let ir = compile_ir(
        "packed_f64_read_loop_stable_array.ts",
        packed_read_sum_loop_body(Vec::new()),
    );

    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "stable noalias numeric array should get a packed-f64 loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_f64_fast"),
        "stable noalias numeric array should emit the packed-f64 fast clone:\n{ir}"
    );
}

#[test]
fn packed_i32_read_loop_uses_i32_specific_loop_guard_and_no_slow_helper_in_fast_clone() {
    let body = vec![
        int32_array_let(1, "arr", vec![1, 2, 3]),
        number_let(3, "sum", true, int(0)),
        for_loop(
            4,
            length(1),
            vec![Stmt::Expr(Expr::LocalSet(
                3,
                Box::new(add(local(3), index_get(1, local(4)))),
            ))],
        ),
        Stmt::Return(Some(local(3)), 0),
    ];

    let ir = compile_ir("packed_i32_read_loop_stable_array.ts", body);
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_i32_array_loop_guard"),
        "stable noalias Int32[] should get a packed-i32 loop guard:\n{ir}"
    );
    assert!(
        !ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "packed-i32 proof must not reuse the f64 loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_i32_fast"),
        "stable noalias Int32[] should emit the packed-i32 fast clone:\n{ir}"
    );
    let fast_clone = block_between(
        &ir,
        "\nfor.packed_i32_fast.cond.",
        "\nfor.packed_i32_fast.exit.",
    );
    assert!(
        !fast_clone.contains("js_typed_feedback_array_index_get_fallback_boxed")
            && !fast_clone.contains("js_array_get_f64"),
        "packed-i32 fast clone should use raw-slot loads without slow helpers:\n{fast_clone}"
    );
}

#[test]
fn packed_f64_read_loop_accepts_prior_array_alias_behind_guard() {
    // A prior alias binding once rejected the packed-f64 READ version
    // outright. The store arm has accepted this hazard for a while, and the
    // read arm now follows the same argument: the entry guard revalidates
    // the ACTUAL array, and the matched call-free body cannot use the alias
    // to reshape it mid-loop (stores/calls are rejected by the body walk).
    // The version must therefore EXIST — guard plus fast and slow clones —
    // never an unguarded fast path.
    let ir = compile_ir(
        "packed_f64_read_loop_alias_hazard.ts",
        packed_read_sum_loop_body(vec![array_alias_let(2, "alias", 1)]),
    );

    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "aliased read loop should version behind the loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_f64_fast") && ir.contains("for.packed_f64_slow"),
        "aliased read loop should emit both clones:\n{ir}"
    );
}

#[test]
fn preloop_dynamic_call_versions_packed_read_loop_behind_guard() {
    // A pre-loop dynamic call once rejected the packed-f64 READ version
    // outright (whole-function materialization hazard). The guard runs
    // AFTER the call and validates whatever state the call left behind, and
    // the call-free body cannot invalidate it mid-loop — the same contract
    // `guarded_put_value_store_loop_accepts_conservative_preloop_call_hazard`
    // pins for stores. The version must exist, behind the guard.
    let body = packed_read_sum_loop_body(vec![Stmt::Expr(extern_call(
        "native_touch",
        Vec::new(),
        Type::Void,
    ))]);
    let opts = native_library_opts(vec![("native_touch", vec![], "void")]);

    let ir = compile_ir_with_opts("preloop_dynamic_call_array_hazard.ts", body, opts);
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "pre-loop-call read loop should version behind the loop guard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_f64_fast") && ir.contains("for.packed_f64_slow"),
        "pre-loop-call read loop should emit both clones:\n{ir}"
    );
    // The SLOW clone keeps the uncached per-iteration length read — the
    // hazard still blocks static length reuse outside the guarded clone.
    let slow_start = ir
        .find("\nfor.packed_f64_slow")
        .expect("expected slow clone");
    assert!(
        ir[slow_start..].contains("plen."),
        "slow clone must keep the uncached length read:\n{ir}"
    );
}

#[test]
fn guarded_put_value_store_loop_accepts_conservative_preloop_call_hazard() {
    let body = vec![
        number_array_let(1, "arr", vec![1, 2, 3]),
        Stmt::Expr(extern_call("native_touch", Vec::new(), Type::Void)),
        for_loop(
            2,
            length(1),
            vec![Stmt::Expr(Expr::PutValueSet {
                target: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(add(index_get(1, local(2)), int(1))),
                receiver: Box::new(local(1)),
                strict: true,
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            })],
        ),
        Stmt::Return(Some(index_get(1, int(0))), 0),
    ];
    let opts = native_library_opts(vec![("native_touch", vec![], "void")]);

    let ir = compile_ir_with_opts("packed_f64_guarded_put_value_store.ts", body, opts);
    assert!(
        ir.contains("call i32 @js_typed_feedback_packed_f64_array_loop_guard"),
        "an exact, guarded in-bounds store loop should not inherit an unrelated pre-loop call \
         hazard:\n{ir}"
    );
    assert!(
        ir.contains("for.packed_f64_fast"),
        "the transformed PutValueSet store must emit the packed-f64 fast clone:\n{ir}"
    );
}

#[test]
fn mixed_layout_numeric_window_loop_uses_transactional_bulk_helper() {
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "arr".to_string(),
            ty: Type::Array(Box::new(Type::Any)),
            mutable: true,
            init: Some(Expr::Array(vec![int(1), int(2), int(3)], None)),
        },
        for_loop(
            2,
            length(1),
            vec![Stmt::Expr(Expr::PutValueSet {
                target: Box::new(local(1)),
                key: Box::new(local(2)),
                value: Box::new(add(index_get(1, local(2)), int(1))),
                receiver: Box::new(local(1)),
                strict: true,
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            })],
        ),
        Stmt::Return(Some(index_get(1, int(0))), 0),
    ];

    let ir = compile_ir("mixed_layout_numeric_window.ts", body);
    assert!(
        ir.contains("call i64 @js_array_numeric_range_add_len"),
        "an any[] numeric update window should use the transactional bulk helper:\n{ir}"
    );
    assert!(
        ir.contains("for.numeric_range_add_fallback"),
        "the bulk helper must retain a generic-loop fallback for mixed/non-array values:\n{ir}"
    );
}

#[test]
fn mixed_layout_numeric_window_accepts_runtime_validated_start_expression() {
    let body = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "arr".to_string(),
            ty: Type::Array(Box::new(Type::Any)),
            mutable: true,
            init: Some(Expr::Array(vec![int(1), int(2), int(3)], None)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 2,
            name: "offset".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(int(0)),
        },
        for_loop_with_start_and_update(
            3,
            add(local(2), int(1)),
            length(1),
            Some(increment(3)),
            vec![Stmt::Expr(Expr::PutValueSet {
                target: Box::new(local(1)),
                key: Box::new(local(3)),
                value: Box::new(add(index_get(1, local(3)), int(1))),
                receiver: Box::new(local(1)),
                strict: true,
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            })],
        ),
        Stmt::Return(Some(index_get(1, int(1))), 0),
    ];

    let ir = compile_ir("mixed_layout_numeric_window_dynamic_start.ts", body);
    assert!(
        ir.contains("call i64 @js_array_numeric_range_add_len"),
        "the transactional helper, not an unsafe compile-time cast, validates the start value:\n{ir}"
    );
}

/// The loops below are compiled with the quiet-site facts the solve gives a
/// local Array literal (`with_quiet_sites`): since #14537 a facts-less
/// compile refuses every ordinary hoist, so without them these claims would
/// hold whatever the walker does with the alias. With every site claimed
/// quiet, the only reason left to drop the proof is the length change
/// itself.
fn assert_array_alias_blocks_loop_proof(ir: &str) {
    let cond_ir = block_between(ir, "\nfor.cond.", "\nfor.body.");
    assert!(
        cond_ir.contains("plen."),
        "aliased array loop must keep a live length read in the condition:\n{cond_ir}"
    );
    assert!(
        ir.contains("\nidxset.check_cap."),
        "aliased array loop must keep the checked IndexSet path:\n{ir}"
    );
    assert!(
        !ir.contains("\nidxset.bounded_numeric_fast."),
        "aliased array loop must not install bounded-index facts:\n{ir}"
    );
}

fn aliased_array_loop(mutator: Expr) -> Vec<Stmt> {
    vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        array_alias_let(2, "alias", 1),
        for_loop(
            3,
            length(1),
            vec![Stmt::Expr(mutator), array_set(1, local(3), local(3))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ]
}

#[test]
fn local_array_alias_push_blocks_length_and_bounds_proofs() {
    let body = aliased_array_loop(Expr::ArrayPush {
        array_id: 2,
        value: Box::new(int(1)),
        field_writeback: None,
    });

    let ir = compile_ir_quiet("array_alias_push_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn local_array_alias_pop_blocks_length_and_bounds_proofs() {
    let body = aliased_array_loop(Expr::ArrayPop(2));

    let ir = compile_ir_quiet("array_alias_pop_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn local_array_alias_splice_blocks_length_and_bounds_proofs() {
    let body = aliased_array_loop(Expr::ArraySplice {
        array_id: 2,
        start: Box::new(int(0)),
        delete_count: Some(Box::new(int(0))),
        items: vec![int(1)],
    });

    let ir = compile_ir_quiet("array_alias_splice_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn local_array_alias_length_set_blocks_length_and_bounds_proofs() {
    let body = aliased_array_loop(Expr::PropertySet {
        object: Box::new(local(2)),
        property: "length".to_string(),
        value: Box::new(int(0)),
        byte_offset: 0,
        byte_end: 0,
    });

    let ir = compile_ir_quiet("array_alias_length_set_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn indirect_array_alias_from_container_blocks_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 5,
            name: "box".to_string(),
            ty: Type::Array(Box::new(Type::Array(Box::new(Type::Number)))),
            mutable: false,
            init: Some(Expr::Array(vec![local(1)], None)),
        },
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0,
                    id: 6,
                    name: "alias".to_string(),
                    ty: Type::Array(Box::new(Type::Number)),
                    mutable: false,
                    init: Some(index_get(5, int(0))),
                },
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 6,
                    value: Box::new(int(1)),
                    field_writeback: None,
                }),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("array_container_alias_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn direct_array_length_set_blocks_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(Expr::PropertySet {
                    object: Box::new(local(1)),
                    property: "length".to_string(),
                    value: Box::new(int(0)),
                    byte_offset: 0,
                    byte_end: 0,
                }),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("array_length_set_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn non_mutating_array_alias_preserves_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        array_alias_let(2, "alias", 1),
        for_loop(
            3,
            length(1),
            vec![array_set(1, local(3), local(3)), Stmt::Expr(local(2))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("array_non_mutating_alias_keeps_loop_proof.ts", body);
    let cond_ir = block_between(&ir, "\nfor.cond.", "\nfor.body.");
    assert!(
        !cond_ir.contains("plen."),
        "non-mutating alias should not force a live length read in the condition:\n{cond_ir}"
    );
    assert!(
        ir.contains("\nidxset.bounded_numeric_fast."),
        "non-mutating alias should keep the bounded IndexSet path:\n{ir}"
    );
}

#[test]
fn loop_length_effect_artifact_records_consumed_preservation_fact() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(length(1)),
                array_set(1, local(2), add(local(2), int(1))),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("array_loop_length_effect_preserves.ts", body.clone());
    let cond_ir = block_between(&ir, "\nfor.cond.", "\nfor.body.");
    assert!(
        !cond_ir.contains("plen."),
        "accepted length effect should keep the hoisted length slot:\n{cond_ir}"
    );
    assert!(
        ir.contains("\nidxset.bounded_numeric_fast."),
        "accepted length effect should keep bounded IndexSet facts:\n{ir}"
    );

    let artifact =
        compile_artifact_json_quiet("artifact_array_loop_length_effect_preserves.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "loop_array_length_effect"
                && record_has_effect_fact(
                    record,
                    "consumed_facts",
                    "consumed",
                    "preserves_array_length",
                )
                && record_has_note(record, "loop_length_proof=accepted")
        }),
        "expected accepted loop length effect artifact:\n{artifact:#}"
    );
}

#[test]
fn async_microtask_effect_blocks_length_and_bounds_proofs_with_artifact_reason() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(Expr::Await(Box::new(Expr::Undefined), 0)),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("array_await_blocks_loop_proof.ts", body.clone());
    assert_array_alias_blocks_loop_proof(&ir);

    let artifact = compile_artifact_json("artifact_array_await_blocks_loop_proof.ts", body);
    let records = artifact["records"].as_array().unwrap();
    assert!(
        records.iter().any(|record| {
            record["consumer"] == "loop_array_length_effect"
                && record_has_effect_fact(
                    record,
                    "rejected_facts",
                    "rejected",
                    "async_microtask_escape",
                )
                && record_has_note(record, "loop_length_proof=rejected")
        }),
        "expected rejected async/microtask loop length effect artifact:\n{artifact:#}"
    );
}

#[test]
fn local_array_alias_generic_receiver_call_blocks_length_and_bounds_proofs() {
    let body = aliased_array_loop(call(
        Expr::PropertyGet {
            byte_end: 0,
            byte_offset: 0,
            object: Box::new(local(2)),
            property: "push".to_string(),
        },
        vec![int(1)],
    ));

    let ir = compile_ir_quiet("array_alias_generic_call_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn generic_call_blocks_length_and_bounds_proofs_even_without_direct_array_arg() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(extern_call("native_touch", Vec::new(), Type::Void)),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];
    let opts = native_library_opts(vec![("native_touch", vec![], "void")]);

    let ir = compile_ir_with_opts(
        "array_unknown_call_blocks_loop_proof.ts",
        body,
        with_quiet_sites(opts),
    );
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn nested_array_escape_to_call_blocks_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(extern_call(
                    "native_touch",
                    vec![Expr::Array(vec![local(1)], None)],
                    Type::Void,
                )),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];
    let opts = native_library_opts(vec![("native_touch", vec!["jsvalue"], "void")]);

    let ir = compile_ir_with_opts(
        "array_nested_escape_call_blocks_loop_proof.ts",
        body,
        with_quiet_sites(opts),
    );
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn object_nested_array_escape_to_call_blocks_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(extern_call(
                    "native_touch",
                    vec![Expr::Object(vec![("arr".to_string(), local(1))])],
                    Type::Void,
                )),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];
    let opts = native_library_opts(vec![("native_touch", vec!["jsvalue"], "void")]);

    let ir = compile_ir_with_opts(
        "array_object_escape_call_blocks_loop_proof.ts",
        body,
        with_quiet_sites(opts),
    );
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn native_method_call_blocks_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                Stmt::Expr(native_module_call("process", "cwd", Vec::new())),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("array_native_call_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn loop_local_array_alias_blocks_length_and_bounds_proofs() {
    let body = vec![
        number_array_let(1, "arr", vec![0, 0, 0]),
        for_loop(
            2,
            length(1),
            vec![
                array_alias_let(3, "alias", 1),
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 3,
                    value: Box::new(int(1)),
                    field_writeback: None,
                }),
                array_set(1, local(2), local(2)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir_quiet("loop_local_array_alias_blocks_loop_proof.ts", body);
    assert_array_alias_blocks_loop_proof(&ir);
}

#[test]
fn loop_local_array_alias_push_blocks_packed_f64_loop_and_artifacts() {
    let body = vec![
        number_array_let(1, "arr", vec![1, 2, 3]),
        number_let(3, "sum", true, int(0)),
        for_loop(
            4,
            length(1),
            vec![
                array_alias_let(2, "alias", 1),
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 2,
                    value: Box::new(int(4)),
                    field_writeback: None,
                }),
                Stmt::Expr(Expr::LocalSet(
                    3,
                    Box::new(add(local(3), index_get(1, local(4)))),
                )),
            ],
        ),
        Stmt::Return(Some(local(3)), 0),
    ];

    let ir = compile_ir("packed_f64_loop_local_alias_push.ts", body.clone());
    assert_no_packed_f64_loop(&ir);

    let artifact = compile_artifact_json("artifact_packed_f64_loop_local_alias_push.ts", body);
    assert_no_packed_f64_loop_artifacts(&artifact);
}

#[test]
fn loop_local_array_alias_push_blocks_packed_i32_loop_and_artifacts() {
    let body = vec![
        int32_array_let(1, "arr", vec![1, 2, 3]),
        number_let(3, "sum", true, int(0)),
        for_loop(
            4,
            length(1),
            vec![
                array_alias_let(2, "alias", 1),
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 2,
                    value: Box::new(int(4)),
                    field_writeback: None,
                }),
                Stmt::Expr(Expr::LocalSet(
                    3,
                    Box::new(bit_or_zero(add(local(3), index_get(1, local(4))))),
                )),
            ],
        ),
        Stmt::Return(Some(local(3)), 0),
    ];

    let ir = compile_ir("packed_i32_loop_local_alias_push.ts", body.clone());
    assert_no_packed_f64_loop(&ir);
    assert_no_packed_i32_loop(&ir);

    let artifact = compile_artifact_json("artifact_packed_i32_loop_local_alias_push.ts", body);
    assert_no_packed_i32_loop_artifacts(&artifact);
}

#[test]
fn loop_local_array_alias_push_blocks_packed_u32_loop_and_artifacts() {
    let body = vec![
        u32_array_let(1, "arr", vec![0, 4_000_000_000]),
        number_let(3, "word", true, ushr_zero(int(0))),
        for_loop(
            4,
            length(1),
            vec![
                array_alias_let(2, "alias", 1),
                Stmt::Expr(Expr::ArrayPush {
                    array_id: 2,
                    value: Box::new(int(5)),
                    field_writeback: None,
                }),
                Stmt::Expr(Expr::LocalSet(
                    3,
                    Box::new(ushr_zero(index_get(1, local(4)))),
                )),
            ],
        ),
        Stmt::Return(Some(local(3)), 0),
    ];

    let ir = compile_ir("packed_u32_loop_local_alias_push.ts", body.clone());
    assert_no_packed_f64_loop(&ir);
    assert_no_packed_i32_loop(&ir);
    assert_no_packed_u32_loop(&ir);

    let artifact = compile_artifact_json("artifact_packed_u32_loop_local_alias_push.ts", body);
    assert_no_packed_u32_loop_artifacts(&artifact);
}

#[test]
fn inclusive_local_length_bound_does_not_use_local_length_bound_fact() {
    let body = vec![
        number_let(1, "n", false, int(8)),
        buffer_let(2, "buf", local(1)),
        for_loop_with_op_start_and_update(
            3,
            int(0),
            CompareOp::Le,
            local(1),
            Some(increment(3)),
            vec![buffer_set(2, local(3))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("inclusive_local_length_bound.ts", body);
    // The loop is counter-versioned (fa6faf8bfa / 97ce0b74eb): its fast copy
    // takes native stores only behind an entry guard on the runtime length.
    assert_out_of_range_counter_store_is_entry_guarded(&ir, true);
}

#[test]
fn negative_loop_counter_does_not_use_local_length_bound_fact() {
    let body = vec![
        number_let(1, "n", false, int(8)),
        buffer_let(2, "buf", local(1)),
        for_loop_with_start_and_update(
            3,
            int(-1),
            local(1),
            Some(increment(3)),
            vec![buffer_set(2, local(3))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("negative_counter_local_length_bound.ts", body);
    assert_out_of_range_counter_store_is_entry_guarded(&ir, false);
}

#[test]
fn body_mutation_of_local_bound_does_not_use_local_length_bound_fact() {
    let body = vec![
        number_let(1, "n", true, int(1)),
        buffer_let(2, "buf", local(1)),
        for_loop(
            3,
            local(1),
            vec![
                Stmt::Expr(Expr::LocalSet(1, Box::new(int(16)))),
                buffer_set(2, local(3)),
            ],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("body_mutates_local_bound.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn negative_loop_counter_does_not_use_min_length_bound_fact() {
    let body = vec![
        buffer_let(1, "src", int(8)),
        buffer_let(2, "dst", int(8)),
        number_let(3, "n", false, Expr::MathMin(vec![length(1), length(2)])),
        for_loop_with_start_and_update(
            4,
            int(-1),
            local(3),
            Some(increment(4)),
            vec![buffer_set(2, local(4))],
        ),
        Stmt::Return(Some(int(0)), 0),
    ];

    let ir = compile_ir("negative_counter_min_length_bound.ts", body);
    assert_buffer_store_uses_dynamic_fallback(&ir);
}

#[test]
fn bitwise_truncated_division_does_not_emit_sdiv_i32() {
    let quotient = bit_or_zero(div(local(1), local(2)));
    let divide_by_zero = bit_or_zero(div(local(1), int(0)));
    let overflow = bit_or_zero(div(int(i32::MIN as i64), int(-1)));
    let body = vec![
        number_let(1, "x", false, int(8)),
        number_let(2, "y", false, int(2)),
        Stmt::Return(Some(add(add(quotient, divide_by_zero), overflow)), 0),
    ];

    let ir = compile_ir("i32_division_regression.ts", body);
    assert!(
        !ir.contains("sdiv i32"),
        "`(a / b) | 0` must not lower to LLVM signed integer division:\n{ir}"
    );
    assert!(
        ir.contains("fdiv double"),
        "`(a / b) | 0` should lower through JS double division:\n{ir}"
    );
    // AArch64 converts with the JavaScript semantics in one instruction.
    assert!(
        ir.contains("call i32 @llvm.aarch64.fjcvtzs(")
            || ir.contains("call double @llvm.fabs.f64("),
        "ToInt32 after division should keep the NaN/Infinity guard:\n{ir}"
    );
}
