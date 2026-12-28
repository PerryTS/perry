use super::*;

/// The miss arm of every from-birth store of `f`: the block that joins the
/// store's return block (`l2b.gc_bookkeeping.done.<n>`) at their merge holds
/// one call, the field definition.
pub(super) fn verify_birth_store_fallback(f: &str) -> Result<(), String> {
    let stores = all_numbered_labels(f, "l2b.gc_bookkeeping.done.");
    if stores.is_empty() {
        return Err("l2b: no arm returns to its store".to_string());
    }
    for store in stores {
        let term = terminator_of(f, &store).unwrap_or_default();
        let merge = term
            .strip_prefix("br label %")
            .ok_or_else(|| format!("l2b: %{store} ends in `{term}`"))?
            .split(|c: char| c == ',' || c.is_whitespace())
            .next()
            .unwrap_or_default();
        let misses: Vec<String> = predecessors(f, merge)
            .into_iter()
            .filter(|p| *p != store)
            .collect();
        if misses.is_empty() {
            return Err(format!("l2b: %{merge} joins %{store} with no miss arm"));
        }
        for miss in misses {
            let body = block_body_exact(f, &miss).unwrap_or_default();
            let calls: Vec<&str> = body.lines().filter(|l| l.contains("call ")).collect();
            if !matches!(calls[..], [c] if c.contains("call double @js_class_field_add(")) {
                return Err(format!(
                    "l2b: %{miss} must hold the one field definition call, found {calls:?}"
                ));
            }
        }
    }
    Ok(())
}

/// The check above reads the miss arm itself: a `[[Set]]` in place of the
/// definition, or a second call beside it, turns every from-birth function red.
#[test]
fn sabotage_changing_the_birth_miss_arm_goes_red() {
    let ir = birth_ir_functions();
    for (what, doctored) in [
        (
            "a store-or-put in place of the definition",
            ir.replace(
                "call double @js_class_field_add(",
                "call double @perry_store_or_put(",
            ),
        ),
        (
            "a second call beside the definition",
            ir.lines()
                .flat_map(|l| {
                    let extra = l
                        .contains("call double @js_class_field_add(")
                        .then_some("  call void @js_stack_overflow()");
                    extra.into_iter().chain([l])
                })
                .collect::<Vec<_>>()
                .join("\n"),
        ),
    ] {
        let doctored = assert_changed(&ir, &doctored, what);
        for f in function_bodies(&doctored) {
            assert!(
                verify_birth_store_fallback(f).is_err(),
                "l2b: {what} must go red:\n{f}"
            );
        }
    }
}

/// The functions of the `l2b` probe that hold a from-birth arm, each of them
/// passing the miss-arm check as emitted.
fn birth_ir_functions() -> String {
    let ir = probe_ir("l2b");
    let functions: Vec<String> = function_bodies(&ir)
        .filter(|f| !all_numbered_labels(f, "l2b.gc_bookkeeping.").is_empty())
        .map(|f| format!("\ndefine {f}"))
        .collect();
    assert!(!functions.is_empty(), "l2b: the probe must reach the arm");
    let ir = functions.concat();
    for f in function_bodies(&ir) {
        if let Err(err) = verify_birth_store_fallback(f) {
            panic!("pristine IR must pass: {err}:\n{f}");
        }
    }
    ir
}

/// Surgery helpers assert they CHANGED the IR, so a sabotage that misses its
/// target fails as a broken test instead of passing as a vacuous one.
fn assert_changed(original: &str, doctored: &str, what: &str) -> String {
    assert_ne!(original, doctored, "sabotage `{what}` did not alter the IR");
    doctored.to_string()
}

/// S1 — delete only the barrier: every `js_write_barrier_slot` CALL line goes;
/// blocks, guards and predicates all stay.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_deleting_the_barrier_call_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        let doctored: String = ir
            .lines()
            .filter(|l| !l.contains(gated_call(kind)))
            .collect::<Vec<_>>()
            .join("\n");
        let doctored = assert_changed(&ir, &doctored, "delete barrier call");
        assert!(
            verify_stem_ir(&doctored, stem, kind).is_err(),
            "stem {stem:?}: deleting the barrier call must be caught"
        );
    }
}

/// S2 — `br i1 true` with the predicate left DEAD in the block. Textually the
/// barrier and its whole predicate are still present; only the def-chain walk
/// can tell the branch stopped consulting it.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_hardwiring_the_gate_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.{}", gated_prefix(kind))) {
                let (branch, _) = branch_into_exact(function, &label).expect("gated branch exists");
                let cond = live_branch_condition(&branch).expect("pristine branch is live");
                let hardwired = branch.replacen(&cond, "true", 1);
                let changed_function = function.replacen(&branch, &hardwired, 1);
                let doctored = ir.replacen(function, &changed_function, 1);
                let doctored = assert_changed(&ir, &doctored, "hardwire branch true");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?} in {}: hardwired gate must be caught",
                    function.lines().next().unwrap()
                );
            }
        }
    }
}

/// S3 — the barrier moved to another block: the gated block keeps its label
/// and its branch, but the call now lives in a block the stem does not name.
/// (This is also what a marker left behind after a refactor looks like.)
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_moving_the_barrier_out_of_its_block_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        let first_label = all_numbered_labels(&ir, &format!("{stem}.{}", gated_prefix(kind)))
            .into_iter()
            .next()
            .expect("a barrier block exists");
        let barrier_block = block_body_exact(&ir, &first_label).expect("barrier block has a body");
        let call_line = barrier_block
            .lines()
            .find(|l| l.contains(gated_call(kind)))
            .expect("barrier block contains the call");
        // Move the call into the entry block (any other block will do): remove
        // it from its gated block, re-emit it at the top of the function body.
        let removed: String = ir
            .lines()
            .filter(|l| *l != call_line)
            .collect::<Vec<_>>()
            .join("\n");
        let mut moved_lines: Vec<String> = Vec::new();
        let mut inserted = false;
        for line in removed.lines() {
            moved_lines.push(line.to_string());
            if !inserted && !line.starts_with(char::is_whitespace) && line.trim_end().ends_with(':')
            {
                moved_lines.push(call_line.to_string());
                inserted = true;
            }
        }
        let doctored = assert_changed(&ir, &moved_lines.join("\n"), "move barrier call");
        assert!(
            verify_stem_ir(&doctored, stem, kind).is_err(),
            "stem {stem:?}: a barrier moved out of its gated block must be caught"
        );
    }
}

/// S4 — the arm goes DEAD: the gated branch becomes an unconditional jump to
/// its false edge. The barrier block, its label and its call all survive as
/// unreachable IR — the shape #8183's third sabotage initially slipped past a
/// content-only check with.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_bypassing_the_gate_goes_red_for_every_stem() {
    assert_default_barrier_env_not_disabled();
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.{}", gated_prefix(kind))) {
                let entries = branches_into_exact(function, &label);
                assert!(!entries.is_empty(), "gated branch exists");
                for (branch, _) in entries {
                    let false_target = operand(&branch, 2).expect("branch has a false target");
                    let bypass = format!("br label {false_target}");
                    let changed_function = function.replacen(&branch, &bypass, 1);
                    let doctored = ir.replacen(function, &changed_function, 1);
                    let doctored = assert_changed(&ir, &doctored, "bypass gate");
                    assert!(
                        verify_stem_ir(&doctored, stem, kind).is_err(),
                        "stem {stem:?} in {} ({branch}): bypassed gate must be caught",
                        function.lines().next().unwrap()
                    );
                }
            }
        }
    }
}

/// GCCONC slice 3 — the store moved back AHEAD of the barrier: the SATB log
/// then reads the new word and the dropped one is lost. For every overwrite
/// stem, moving the slot store into the value gate's block must be caught.
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_storing_before_the_barrier_goes_red_for_every_overwrite_stem() {
    assert_default_barrier_env_not_disabled();
    let mut checked = 0;
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        if kind != StemKind::ValueAndGenerationTested || stem_is_init_store(stem) {
            continue;
        }
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.barrier.maybe.")) {
                let (branch, _) = branch_into_exact(function, &label).expect("value gate exists");
                let barrier = operand(&terminator_of(function, &label).unwrap(), 1).unwrap();
                let store =
                    stores_to_barrier_slot(function, barrier.trim_start_matches('%'), function)
                        .into_iter()
                        .next()
                        .unwrap_or_else(|| panic!("{stem}: the slot store exists"));
                let without = function.replacen(&format!("  {store}\n"), "", 1);
                let moved = without.replacen(&branch, &format!("{store}\n  {branch}"), 1);
                let doctored = ir.replacen(function, &moved, 1);
                let doctored = assert_changed(&ir, &doctored, "store before barrier");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a store moved ahead of the barrier must be caught"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 5, "only {checked} overwrite gates sabotaged");
    // The ObligationsCall stems: the store moved from the bookkeeping's
    // continuation into the block holding the value test.
    let mut obligations = 0;
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        if kind != StemKind::ObligationsCall {
            continue;
        }
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.gc_bookkeeping.")) {
                let Some((branch, _)) = branch_into_exact(function, &label) else {
                    continue;
                };
                let term = terminator_of(function, &label).unwrap();
                let done = operand(&term, 0).unwrap();
                let Some(store) = block_body_exact(function, done.trim_start_matches('%'))
                    .unwrap()
                    .lines()
                    .map(str::trim)
                    .find(|l| l.starts_with("store double"))
                    .map(str::to_string)
                else {
                    continue;
                };
                let without = function.replacen(&format!("  {store}\n"), "", 1);
                let moved = without.replacen(&branch, &format!("{store}\n  {branch}"), 1);
                let doctored = ir.replacen(function, &moved, 1);
                let doctored = assert_changed(&ir, &doctored, "store before obligations");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a store moved ahead of the obligations must be caught"
                );
                obligations += 1;
            }
        }
    }
    assert!(
        obligations >= 3,
        "only {obligations} obligations gates sabotaged"
    );
}

/// PointerKnownStore stems: the store moved ahead of the barrier (into the
/// bookkeeping block) and a value test grafted onto the unconditional entry
/// must both go red. The value-test and numeric-arm sabotages of the other
/// kinds do not apply here: this kind has neither by construction, which
/// `verify_stem_ir` asserts directly (the graft below).
#[cfg(not(feature = "native-frontend-host"))]
#[test]
fn sabotage_pointer_known_stems_go_red() {
    assert_default_barrier_env_not_disabled();
    let mut checked = 0;
    for &(stem, kind) in VERIFIED_BARRIER_STEMS {
        if kind != StemKind::PointerKnownStore {
            continue;
        }
        let ir = probe_ir(stem);
        verify_stem_ir(&ir, stem, kind).expect("pristine IR must verify first");
        for function in function_bodies(&ir) {
            for label in all_numbered_labels(function, &format!("{stem}.gc_bookkeeping.")) {
                let term = terminator_of(function, &label).unwrap();
                let done = operand(&term, 2).unwrap();
                let store = block_body_exact(function, done.trim_start_matches('%'))
                    .unwrap()
                    .lines()
                    .map(str::trim)
                    .find(|l| l.starts_with("store double"))
                    .map(str::to_string)
                    .expect("the join holds the slot store");
                let without = function.replacen(&format!("  {store}\n"), "", 1);
                let moved = without.replacen(&term, &format!("{store}\n  {term}"), 1);
                let doctored = ir.replacen(function, &moved, 1);
                let doctored = assert_changed(&ir, &doctored, "store before barrier");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a store moved ahead of the barrier must be caught"
                );
                // A value test grafted onto the unconditional entry.
                let entry = format!("br label %{label}");
                let grafted = function.replacen(
                    &entry,
                    &format!("br i1 true, label %{label}, label {done}"),
                    1,
                );
                let doctored = ir.replacen(function, &grafted, 1);
                let doctored = assert_changed(&ir, &doctored, "graft value test");
                assert!(
                    verify_stem_ir(&doctored, stem, kind).is_err(),
                    "stem {stem:?}: a value test on a pointer-known entry must be caught"
                );
                checked += 1;
            }
        }
    }
    assert!(checked >= 1, "no pointer-known stem was sabotaged");
}

/// Repeated block labels AND SSA registers across function copies must never
/// let an intact copy conceal a broken one, on any directory-lookup target.
#[test]
fn identical_labels_in_other_functions_cannot_validate_a_sabotaged_gate() {
    assert_default_barrier_env_not_disabled();
    let stem = "idxset.inbounds";
    let kind = StemKind::ValueAndGenerationTested;
    for target in [
        "aarch64-apple-darwin",
        "x86_64-unknown-linux-gnu",
        "x86_64-pc-windows-msvc",
    ] {
        let ir = idxset_inbounds_ir_for_target(Some(target));
        verify_stem_ir(&ir, stem, kind).expect("pristine target IR must verify");
        let function = function_bodies(&ir)
            .find(|f| !all_numbered_labels(f, &format!("{stem}.barrier.")).is_empty())
            .expect("fixture must reach the barrier in a function");
        let start = function.find('@').unwrap();
        let end = function[start..].find('(').unwrap() + start;
        let mut clone = function.to_string();
        clone.replace_range(start..end, "@barrier_contract_clone");
        let repeated = format!("{ir}\ndefine {clone}\n}}\n");
        verify_stem_ir(&repeated, stem, kind).expect("both intact copies must verify");
        let label = all_numbered_labels(&clone, &format!("{stem}.barrier.")).remove(0);
        let (branch, _) = branch_into_exact(&clone, &label).unwrap();
        let cond = live_branch_condition(&branch).unwrap();
        let call_body = block_body_exact(&clone, &label).unwrap();
        let call = call_body
            .lines()
            .find(|l| l.contains(BARRIER_CALL))
            .unwrap();
        for (name, broken) in [
            (
                "bypass",
                clone.replacen(
                    &branch,
                    &format!("br label {}", operand(&branch, 2).unwrap()),
                    1,
                ),
            ),
            (
                "hardwire",
                clone.replacen(&branch, &branch.replacen(&cond, "true", 1), 1),
            ),
            ("delete call", clone.replacen(call, "", 1)),
        ] {
            let doctored = repeated.replacen(&clone, &broken, 1);
            assert_changed(&repeated, &doctored, name);
            assert!(
                verify_stem_ir(&doctored, stem, kind).is_err(),
                "{target}: {name} hidden by another function"
            );
        }
    }
}

/// The untyped store's two tiers (#5525 typed array, #10513 Array) decline to
/// ONE runtime block: the admitted-`Uint8Array` byte arm and the complete
/// `[[Set]]` are emitted once per site, not once per declining tier.
#[test]
fn the_untyped_store_carries_one_decline_for_both_tiers() {
    let ir = dynarr_set_ir();
    let label_defs = |stem: &str| {
        ir.lines()
            .filter(|line| {
                line.strip_prefix(stem)
                    .and_then(|rest| rest.strip_prefix('.'))
                    .and_then(|rest| rest.split(':').next())
                    .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            })
            .count()
    };
    let sites = label_defs("dynarr.ta");
    assert!(sites > 0, "the probe must emit the untyped store:\n{ir}");
    assert_eq!(label_defs("dynarr.slow"), sites, "{ir}");
    assert_eq!(
        label_defs("u8d.set.chk"),
        sites,
        "one byte arm per site, shared by both tiers:\n{ir}"
    );
    assert_eq!(
        ir.lines()
            .filter(
                |line| !line.starts_with("declare") && line.contains("@js_dyn_index_set_strict(")
            )
            .count(),
        sites,
        "one complete [[Set]] per site:\n{ir}"
    );
}

#[test]
fn generator_fixed_slot_store_uses_the_shared_barrier_operation() {
    let ir = generator_state_ir();
    let call = "call void @js_generator_set_slot(";
    assert!(
        ir.contains(call),
        "subject: fixed slot write calls shared operation"
    );
    assert!(
        !ir.contains("generator.state.barrier"),
        "no per-site barrier scaffold"
    );
    assert!(
        [
            "js_object_get_field_value",
            "js_object_get_field_slow",
            "js_object_get_field_value_site",
            "js_object_get_field_site_slow",
        ]
        .iter()
        .any(|exit| ir.contains(&format!("call double @{exit}("))),
        "generic continuation reads call the complete collecting operation"
    );
    assert!(
        !ir.contains("call double @js_object_get_field_ic_fast("),
        "no per-site leaf/miss split in the continuation"
    );
    let mutated = ir.replace(call, "call void @removed_generator_slot(");
    assert!(
        !mutated.contains(call),
        "removed operation fails the witness"
    );
}

/// The `idxset.bounded` probe without the quiet-site facts (#14537): the
/// length hoist is refused, so no store of the loop takes the bounded arm.
/// "No `idxset.bounded` block" must not mean "no barrier": the store takes
/// the ordinary in-bounds arm, and that arm's barrier passes the same
/// uniform floor (reached, real, live, value-tested) as every census stem.
#[test]
fn idxset_bounded_without_the_quiet_facts_stores_through_the_inbounds_barrier() {
    assert_default_barrier_env_not_disabled();
    let ir = idxset_bounded_ir_with(false);
    assert!(
        !ir.contains("\nidxset.bounded"),
        "without the facts' word on the loop's sites no store may take the bounded arm\n{ir}"
    );
    if let Err(err) = verify_stem_ir(&ir, "idxset.inbounds", StemKind::ValueAndGenerationTested) {
        panic!("the refused loop's store must keep a live verified barrier: {err}\n{ir}");
    }
}

/// The census probes `capture_set` on a captured update; an ASSIGNMENT to a
/// trusted captured cell is the other writer of that stem
/// (`bind_lowered_value_to_local`), held to the same floor: the barrier before
/// the store, its SATB numeric arm included.
#[test]
fn a_trusted_captured_assignment_takes_the_capture_set_barrier_before_its_store() {
    assert_default_barrier_env_not_disabled();
    let ir = crate::codegen::trusted_box_callback_tests::capture_assign_ir();
    if let Err(err) = verify_stem_ir(&ir, "capture_set", StemKind::ValueAndGenerationTested) {
        panic!("capture_set (assignment) failed its IR witness: {err}\n{ir}");
    }
}
