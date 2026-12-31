//! `Stmt::Switch` lowering.

use super::*;
use crate::types::I64;

/// `switch (disc) { case A: ...; break; case B: ...; default: ... }`
/// lowering. Each case gets a (test, body) block pair; bodies fall
/// through to the next body block (not the next test) to honor JS
/// fall-through. The default body is positioned wherever the default
/// case appears in source order. `break` inside a case branches to
/// the exit block via the `loop_targets` mechanism.
///
/// We don't use LLVM's `switch` instruction because the discriminant
/// is a NaN-boxed double whose equality semantics differ from i32
/// switch (NaN != NaN).
///
/// All-numeric switches: when EVERY case test is a compile-time
/// integer-valued numeric literal, the discriminant is
/// dispatched through a balanced binary-search tree of `fcmp` branches —
/// O(log n) compares instead of O(n) `js_switch_strict_equals` calls. Only the
/// DISPATCH changes: bodies keep source order and fall-through, the default
/// body is still the no-match target, and duplicate case values still resolve
/// to the first (source-order) clause. See [`numeric_literal_dispatch_plan`]
/// for why this is unobservable.
///
/// Every other switch keeps the in-order test tower, but a case whose test is
/// a string, numeric, boolean, `null` or `undefined` literal is decided inline
/// (see [`emit_literal_case_test`]); only other case expressions still call
/// `js_switch_strict_equals`.
pub(crate) fn lower_switch(
    ctx: &mut FnCtx<'_>,
    discriminant: &perry_hir::Expr,
    cases: &[perry_hir::SwitchCase],
) -> Result<()> {
    // Only transform-owned fixed generator controls have a native integer
    // contract. JS discriminants retain their NaN and strict-equality rules.
    let fixed_control = matches!(discriminant, perry_hir::Expr::LocalGet(id)
        if ctx.fixed_generator_state
        && crate::expr::is_compiler_private_async_i32_control_local(ctx, *id));
    let integer_plan = fixed_control
        .then(|| numeric_literal_dispatch_plan(cases))
        .flatten()
        .filter(|plan| {
            plan.iter()
                .all(|(n, _)| *n >= i32::MIN as f64 && *n <= i32::MAX as f64)
        });
    let dv = if integer_plan.is_some() {
        crate::expr::lower_expr_as_i32(ctx, discriminant)?
    } else {
        lower_expr(ctx, discriminant)?
    };

    let tree_plan = numeric_literal_dispatch_plan(cases);

    // Allocate body blocks (and, for the tower lowering, test blocks) for
    // every case up front so we can wire up the fall-through edges before
    // each block is filled in. The tree lowering creates its dispatch blocks
    // on the fly instead of per-case test blocks (an unfilled block would
    // have no terminator and fail LLVM verification).
    let mut test_blocks: Vec<usize> = Vec::with_capacity(cases.len());
    let mut body_blocks: Vec<usize> = Vec::with_capacity(cases.len());
    for (i, case) in cases.iter().enumerate() {
        if tree_plan.is_none() {
            let test_name = if case.test.is_some() {
                format!("switch.test{}", i)
            } else {
                format!("switch.default_test{}", i)
            };
            test_blocks.push(ctx.new_block(&test_name));
        }
        body_blocks.push(ctx.new_block(&format!("switch.body{}", i)));
    }
    let exit_idx = ctx.new_block("switch.exit");
    let exit_label = ctx.block_label(exit_idx);

    if cases.is_empty() {
        ctx.block().br(&exit_label);
        ctx.current_block = exit_idx;
        return Ok(());
    }

    // Find the default case index, if any. The "no case matched" target
    // is the default's body block; if there's no default, it is exit.
    let default_idx = cases.iter().position(|c| c.test.is_none());
    let no_match_target_label = match default_idx {
        Some(i) => ctx.block_label(body_blocks[i]),
        None => exit_label.clone(),
    };

    // Another case can use the value of a `const` that its declaration, in a
    // case that did not run, has not given it. A captured binding outlives this
    // activation: a resumed generator enters its state `switch` anew after the
    // declaration ran. Its cell answers (`emit_is_declared`).
    let flagged: Vec<u32> = cases
        .iter()
        .flat_map(|case| &case.body)
        .filter_map(|stmt| match stmt {
            perry_hir::Stmt::Let {
                id, mutable: false, ..
            } if ctx.strings.tdz_seeded.contains(id)
                && !ctx.module_globals.contains_key(id)
                && !ctx.closure_captures.contains_key(id) =>
            {
                Some(*id)
            }
            _ => None,
        })
        .collect();
    for id in &flagged {
        let flag = ctx.func.alloca_entry(crate::types::I1);
        ctx.block().store(crate::types::I1, "false", &flag);
        ctx.initialized_lets.flags.insert(*id, flag);
    }

    // A case test that is not a literal can collect, and the discriminant is
    // compared after it: it is held in a root and read again for every test.
    let tests_collect = tree_plan.is_none()
        && crate::rooting::any_operand_may_collect(
            ctx,
            cases.iter().filter_map(|case| case.test.as_ref()),
        );
    let mut held = crate::rooting::open_rooted_group(1);
    let held_dv = held.adopt(ctx, discriminant, &dv, tests_collect);
    // The root ends in one block that every outcome of the tests passes, so
    // each outcome branches to a block of its own that names it there.
    let rooted = held.is_rooted();
    let outcome_blocks: Vec<usize> = if rooted {
        (0..=cases.len())
            .map(|i| ctx.new_block(&format!("switch.outcome{i}")))
            .collect()
    } else {
        Vec::new()
    };
    let test_no_match_label = match outcome_blocks.last() {
        Some(&block) => ctx.block_label(block),
        None => no_match_target_label.clone(),
    };

    if let Some(plan) = &integer_plan {
        let arms = plan
            .iter()
            .map(|(value, index)| {
                format!(
                    "i32 {}, label %{}",
                    *value as i32,
                    ctx.block_label(body_blocks[*index])
                )
            })
            .collect::<Vec<_>>()
            .join(" ");
        ctx.block().emit_raw(format!(
            "switch i32 {dv}, label %{no_match_target_label} [ {arms} ]"
        ));
        ctx.block().mark_terminated();
        if let perry_hir::Expr::LocalGet(state) = discriminant {
            // Known-state continues of the enclosing dispatch loop jump
            // straight to their case body (see resume_locals.rs).
            if let Some(loop_index) = ctx
                .loop_targets
                .iter()
                .rposition(|(c, _b, _d)| !c.is_empty())
            {
                let targets = plan
                    .iter()
                    .map(|(value, index)| (*value as i32, ctx.block_label(body_blocks[*index])))
                    .collect();
                crate::expr::resume_locals::begin_dispatch(ctx, *state, targets, loop_index);
            }
        }
    } else {
        match &tree_plan {
            Some(plan) => {
                // Dense numeric switch: dispatch through a balanced
                // comparison tree. Case tests are
                // all literals, so skipping their (side-effect-free) in-order
                // evaluation is unobservable.
                emit_numeric_tree_dispatch(ctx, &dv, plan, &body_blocks, &no_match_target_label);
            }
            None => {
                // Branch from the discriminant block into the first *case* test.
                // A leading `default:` is skipped — its body only runs when no
                // case test anywhere in the block matches.
                let first_case_test = cases.iter().position(|c| c.test.is_some());
                match first_case_test {
                    Some(i) => {
                        let first_test_label = ctx.block_label(test_blocks[i]);
                        ctx.block().br(&first_test_label);
                    }
                    None => {
                        // Only a default clause: run it unconditionally.
                        ctx.block().br(&no_match_target_label);
                    }
                }
            }
        }
    }

    // Push break target. A switch has NO continue target — the cont slot is an
    // empty sentinel so `Stmt::Continue` skips this entry and resolves to the
    // innermost enclosing LOOP. Pushing the exit label for both would make `continue` inside
    // a switch-in-loop branch to the switch EXIT and behave like `break` (#5989).
    ctx.loop_targets
        .push((String::new(), exit_label.clone(), ctx.try_depth));

    // If this switch carries a pending label (from an enclosing
    // `a: switch (...)`), register it so `break a;` resolves to THIS
    // switch's exit even when the break sits inside a *nested* switch.
    // Without this, `LabeledBreak` falls back to the innermost
    // `loop_targets` entry — the nested switch's own exit — so the break
    // escapes only the inner switch and execution falls through into the
    // outer switch's remaining code (e.g. react-reconciler's
    // `switch (type.$$typeof) { case CTX: t = 10; break a; }`, where the
    // case body's `break a` was landing in the invalid-element tail and
    // every Context.Provider became fiber tag 29 → children dropped).
    let consumed_labels = std::mem::take(&mut ctx.pending_labels);
    for lbl in &consumed_labels {
        ctx.label_targets.insert(
            lbl.clone(),
            (exit_label.clone(), exit_label.clone(), ctx.try_depth),
        );
    }

    // Compile each test block (tower lowering only — the tree already emitted
    // its dispatch blocks above). Each test decides `dv === test` (inline for
    // literal tests, `js_switch_strict_equals` otherwise), jumps to the body
    // on match, otherwise jumps to the next *case* test (or to
    // no_match_target if this is the last). The default clause is NOT part of
    // the test chain: per spec CaseBlockEvaluation, every case test —
    // including ones written *after* `default:` — is tried first, and the
    // default body only runs when no case matched. A non-match at the
    // default's source position must therefore skip over it to the next case
    // test.
    if tree_plan.is_none() {
        for (i, case) in cases.iter().enumerate() {
            ctx.current_block = test_blocks[i];
            let body_label = ctx.block_label(match outcome_blocks.get(i) {
                Some(&block) => block,
                None => body_blocks[i],
            });
            let next_case_test = ((i + 1)..cases.len()).find(|&j| cases[j].test.is_some());
            let next_label = match next_case_test {
                Some(j) => ctx.block_label(test_blocks[j]),
                None => test_no_match_label.clone(),
            };

            if let Some(test_expr) = case.test.as_ref() {
                let dv = held.reread(ctx, held_dv)?;
                if emit_literal_case_test(ctx, &dv, test_expr, &body_label, &next_label)? {
                    continue;
                }
                let cv = lower_expr(ctx, test_expr)?;
                let dv = held.reread(ctx, held_dv)?;
                // Value records' check mode (L4): a case test is
                // an identity comparison.
                if integer_plan.is_none() {
                    crate::expr::record_witness::identity(ctx, &dv, &cv, "switch case");
                }
                // CaseClauseIsSelected is strict equality (`===`). One runtime
                // helper covers every value-kind correctly: string content
                // compare (heap + SSO), IEEE numeric compare (NaN never
                // matches, -0 == +0, int32-boxed == raw double), and bit
                // identity for objects/null/undefined/booleans. The previous
                // two-path lowering (js_get_string_pointer_unified +
                // js_string_equals, raw bit compare otherwise) made
                // `switch (1)` match `case '1'` through the unified getter's
                // number→string property-key coercion (S12.11_A1_T2) and
                // `switch (NaN)` match `case NaN` through bit equality.
                let blk = ctx.block();
                let i32_eq = blk.call(
                    crate::types::I32,
                    "js_switch_strict_equals",
                    &[(crate::types::DOUBLE, &dv), (crate::types::DOUBLE, &cv)],
                );
                let cmp = blk.icmp_ne(crate::types::I32, &i32_eq, "0");
                blk.cond_br(&cmp, &body_label, &next_label);
            } else {
                // Default case test block: unconditional jump to its body.
                ctx.block().br(&body_label);
            }
        }
    }

    if rooted {
        let chosen_idx = ctx.new_block("switch.chosen");
        let chosen_label = ctx.block_label(chosen_idx);
        let mut outcomes = Vec::with_capacity(outcome_blocks.len());
        for (i, &block) in outcome_blocks.iter().enumerate() {
            ctx.current_block = block;
            ctx.block().br(&chosen_label);
            outcomes.push((i.to_string(), ctx.block_label(block)));
        }
        ctx.current_block = chosen_idx;
        let incoming: Vec<(&str, &str)> = outcomes
            .iter()
            .map(|(value, label)| (value.as_str(), label.as_str()))
            .collect();
        let chosen = ctx.block().phi(crate::types::I32, &incoming);
        held.release(ctx);
        let arms = body_blocks
            .iter()
            .enumerate()
            .map(|(i, &block)| format!("i32 {i}, label %{}", ctx.block_label(block)))
            .collect::<Vec<_>>()
            .join(" ");
        ctx.block().emit_raw(format!(
            "switch i32 {chosen}, label %{no_match_target_label} [ {arms} ]"
        ));
        ctx.block().mark_terminated();
    } else {
        held.release(ctx);
    }

    // Compile each body block. Bodies fall through to the next body
    // (NOT the next test) unless terminated by `break`/`return`/etc.
    for (i, case) in cases.iter().enumerate() {
        ctx.current_block = body_blocks[i];
        lower_stmts(ctx, &case.body)?;
        if !ctx.block().is_terminated() {
            let next_body_label = if i + 1 < body_blocks.len() {
                ctx.block_label(body_blocks[i + 1])
            } else {
                exit_label.clone()
            };
            ctx.block().br(&next_body_label);
        }
    }

    for id in &flagged {
        ctx.initialized_lets.flags.remove(id);
    }
    ctx.loop_targets.pop();
    crate::expr::resume_locals::end_dispatch(ctx);
    ctx.current_block = exit_idx;
    Ok(())
}

/// Decide whether this switch qualifies for the binary-search dispatch tree
/// and, if so, return its plan: the unique case values sorted ascending, each
/// paired with the index of the FIRST case clause carrying that value.
///
/// Qualification rules — each one guards an observable-semantics requirement:
///
/// - Every non-default case test must be `Expr::Number` / `Expr::Integer`.
///   JS evaluates case-test expressions in source order until one matches
///   (spec CaseBlockEvaluation), so reordering tests into a tree is only
///   legal when every test is a side-effect-free literal whose evaluation
///   cannot be observed. (`case -3:` qualifies too: HIR lowering folds unary
///   minus over numeric literals — including `-0` → `Number(-0.0)` — so it
///   arrives here as a literal, see lower_expr/arm_unary.rs.)
/// - Values must be finite and integer-valued. This keeps every tree constant
///   well clear of the subnormal range, where a raw module-slot object
///   pointer's bit pattern (top16 == 0, see `normalize_raw_object_bits`)
///   decodes to a denormal double: such a discriminant flows through the
///   tree's numeric path as that denormal, which can never `fcmp oeq` an
///   integer-valued constant — same no-match verdict the tower's
///   `js_switch_strict_equals` (which re-tags the pointer) produces. NaN and
///   ±Infinity literals are rejected with the same check for simplicity.
/// - Duplicate values keep the FIRST clause (stable sort by value preserves
///   source order among equals; dedup retains the leading element), matching
///   the tower's first-test-wins order. `Expr::Integer` converts via
///   `as f64` — exactly how `literals_vars::lower` materializes it — so two
///   i64 literals that collapse to one double here also compare equal at
///   runtime under the tower.
/// - The default clause (test == None) is skipped: it is not part of the
///   test chain; the tree's no-match edge targets its body.
fn numeric_literal_dispatch_plan(cases: &[perry_hir::SwitchCase]) -> Option<Vec<(f64, usize)>> {
    let mut vals: Vec<(f64, usize)> = Vec::with_capacity(cases.len());
    for (i, case) in cases.iter().enumerate() {
        let Some(test) = case.test.as_ref() else {
            continue;
        };
        let v = integral_numeric_literal(test)?;
        vals.push((v, i));
    }
    vals.sort_by(|a, b| {
        a.0.partial_cmp(&b.0)
            .expect("case values are finite (checked above)")
    });
    vals.dedup_by(|later, first| later.0 == first.0);
    if vals.is_empty() {
        return None;
    }
    Some(vals)
}

/// Emit the O(log n) dispatch for a qualifying numeric switch: walk a
/// balanced binary-search tree of `fcmp oeq`/`fcmp olt` branches over the
/// sorted case values, on the discriminant's own bits.
///
/// That is `js_switch_strict_equals`' numeric arm. A Number is a plain double,
/// its one encoding. Every other value (a string, a boolean, undefined, null,
/// a pointer, and a real NaN) is a NaN bit pattern, which fails every ordered
/// `fcmp` in the tree and falls out at the no-match edge: it can never
/// strictly equal a number.
fn emit_numeric_tree_dispatch(
    ctx: &mut FnCtx<'_>,
    dv: &str,
    plan: &[(f64, usize)],
    body_blocks: &[usize],
    no_match_label: &str,
) {
    emit_numeric_tree_range(
        ctx,
        dv,
        plan,
        0,
        plan.len() - 1,
        body_blocks,
        no_match_label,
    );
}

/// Fill `ctx.current_block` with the dispatch for `plan[lo..=hi]`:
///
/// ```text
///   fcmp oeq x, v[mid]  → body[mid]
///   fcmp olt x, v[mid]  → subtree(lo, mid-1)   (or no-match if empty)
///   otherwise           → subtree(mid+1, hi)   (or no-match if empty)
/// ```
///
/// Every leaf edge ends in an `oeq` guard, so a discriminant that is between
/// case values (e.g. 2.5 against integer cases), below the minimum, above the
/// maximum, or NaN (all ordered fcmps false → always takes the ≥ edge until
/// the run ends) lands on the no-match label.
fn emit_numeric_tree_range(
    ctx: &mut FnCtx<'_>,
    canonical: &str,
    plan: &[(f64, usize)],
    lo: usize,
    hi: usize,
    body_blocks: &[usize],
    no_match_label: &str,
) {
    let mid = lo + (hi - lo) / 2;
    let (value, case_idx) = plan[mid];
    let value_lit = crate::nanbox::double_literal(value);
    let body_label = ctx.block_label(body_blocks[case_idx]);

    let eq = ctx.block().fcmp("oeq", canonical, &value_lit);
    if lo == hi {
        ctx.block().cond_br(&eq, &body_label, no_match_label);
        return;
    }

    let cmp_idx = ctx.new_block("switch.bst");
    let cmp_label = ctx.block_label(cmp_idx);
    ctx.block().cond_br(&eq, &body_label, &cmp_label);
    ctx.current_block = cmp_idx;

    let lt = ctx.block().fcmp("olt", canonical, &value_lit);
    let left = (mid > lo).then(|| ctx.new_block("switch.bst"));
    let right = (mid < hi).then(|| ctx.new_block("switch.bst"));
    let left_label = left.map_or_else(|| no_match_label.to_string(), |b| ctx.block_label(b));
    let right_label = right.map_or_else(|| no_match_label.to_string(), |b| ctx.block_label(b));
    ctx.block().cond_br(&lt, &left_label, &right_label);

    if let Some(b) = left {
        ctx.current_block = b;
        emit_numeric_tree_range(
            ctx,
            canonical,
            plan,
            lo,
            mid - 1,
            body_blocks,
            no_match_label,
        );
    }
    if let Some(b) = right {
        ctx.current_block = b;
        emit_numeric_tree_range(
            ctx,
            canonical,
            plan,
            mid + 1,
            hi,
            body_blocks,
            no_match_label,
        );
    }
}

/// A compile-time integer-valued finite numeric literal, as the double
/// `literals_vars::lower` materializes it.
fn integral_numeric_literal(test: &perry_hir::Expr) -> Option<f64> {
    use perry_hir::Expr;
    let v = match test {
        Expr::Number(f) => *f,
        Expr::Integer(n) => *n as f64,
        _ => return None,
    };
    (v.is_finite() && v.fract() == 0.0).then_some(v)
}

/// Emit an inline `===` case test for a literal case expression and branch to
/// `body_label` on a match, `next_label` otherwise. Returns `false` (emitting
/// nothing) for any other case expression, which keeps the runtime helper.
///
/// Each arm restates `js_switch_strict_equals` for its literal kind:
/// - string literal: the same inline decision `x === "lit"` uses
///   (`expr::lower_string_literal_strict_eq`: pooled identity, SSO
///   immediate, heap length and bytes);
/// - integer-valued numeric literal: `fcmp oeq` on the discriminant's bits
///   (NaN and every non-number, a NaN pattern, never match; `-0 === 0`);
/// - `true`/`false`/`null`/`undefined`: singleton bit identity.
///
/// Literals have no evaluation side effects, so skipping their lowering is
/// unobservable. `Expr::WtfString` stays on the helper (its pool bytes are
/// WTF-8, not `str::as_bytes`).
fn emit_literal_case_test(
    ctx: &mut FnCtx<'_>,
    dv: &str,
    test: &perry_hir::Expr,
    body_label: &str,
    next_label: &str,
) -> Result<bool> {
    use perry_hir::Expr;
    let hit = match test {
        Expr::String(lit) => {
            let lit_box = lower_expr(ctx, test)?;
            crate::expr::lower_string_literal_strict_eq(ctx, dv, &lit_box, lit)
        }
        Expr::Bool(_) | Expr::Null | Expr::Undefined => {
            let tag = match test {
                Expr::Bool(true) => crate::nanbox::TAG_TRUE_I64,
                Expr::Bool(false) => crate::nanbox::TAG_FALSE_I64,
                Expr::Null => crate::nanbox::TAG_NULL_I64,
                _ => crate::nanbox::TAG_UNDEFINED_I64,
            };
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(dv);
            blk.icmp_eq(I64, &bits, tag)
        }
        _ => match integral_numeric_literal(test) {
            Some(value) => ctx
                .block()
                .fcmp("oeq", dv, &crate::nanbox::double_literal(value)),
            None => return Ok(false),
        },
    };
    ctx.block().cond_br(&hit, body_label, next_label);
    Ok(true)
}
