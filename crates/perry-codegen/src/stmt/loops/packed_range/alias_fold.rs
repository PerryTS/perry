//! Folding `const` aliases of compound expressions into the range loop body.

use super::*;

/// #10743: fold a compound member assignment's alias `Let`s into its store.
///
/// HIR's `hoist_compound_member_assign` lowers `a[i] += 1` into two immutable
/// alias bindings followed by the store:
///
/// ```text
/// Let __cmpd_base_7 = LocalGet(a)
/// Let __cmpd_key_8  = LocalGet(i)
/// Expr(IndexSet { object: LocalGet(7), index: LocalGet(8),
///                 value: Binary { Add, IndexGet { LocalGet(7), LocalGet(8) }, 1 } })
/// ```
///
/// Those temporaries are LOAD-BEARING in HIR and must not be removed there.
/// The specification evaluates the base and the key exactly once and BEFORE
/// the right-hand side, and an RHS call can reassign the very bindings they
/// were read from — `a[i] += (() => { i = 1; return 5; })()` must store at the
/// index `i` held before the arrow ran. Deleting the spill in the lowering is
/// a spec violation, not an optimisation, which is why this lives in the
/// matcher instead.
///
/// Inside the matched subset the aliases are provably redundant.
/// [`packed_f64_range_loop_pure_expr_collect`] is a WHITELIST walk: it admits
/// no call, no closure, no `await`, no `Update` and no assignment anywhere in
/// the statement, and [`packed_f64_range_loop_store_collect`] routes every
/// part of the store through it. So nothing between the alias binding and the
/// store can write the locals the aliases read, and the folded statement has
/// exactly the semantics of the three it replaces.
///
/// The fold is used ONLY for the guarded fast clones. The slow clone keeps
/// the statements as written, so a failed guard — and every side exit — still
/// executes the specified evaluation order.
///
/// Why it is worth a pass of its own: `a[i] += 1` measured 277 instructions
/// per element against 24 for the byte-identical `a[i] = a[i] + 1`, purely
/// because the lowering hands the matcher three statements and the matcher
/// takes one. Unlike the general multi-statement tier (#10741) this needs no
/// mid-iteration side-exit discipline, because the folded-away statements
/// perform no stores: there is nothing to un-do when a guard fails partway.
pub(in crate::stmt) fn packed_f64_range_loop_compound_alias_fold(
    body: &[Stmt],
) -> Option<Vec<Stmt>> {
    use perry_hir::Expr;
    // A computed key spills two temps, a static property (`o.f += 1`) one.
    // Anything longer is not this shape.
    if body.len() < 2 || body.len() > 3 {
        return None;
    }
    let (aliases, last) = body.split_at(body.len() - 1);
    let mut map: std::collections::HashMap<u32, Expr> = std::collections::HashMap::new();
    for stmt in aliases {
        let Stmt::Let {
            id,
            name,
            mutable: false,
            init: Some(init),
            ..
        } = stmt
        else {
            return None;
        };
        // The compiler's own compound-assign spills only. A user `const` in
        // the loop body is the general multi-statement tier's problem, not
        // this one, and admitting it here would widen the claim above beyond
        // what the name guarantees (these temps are read only by the one
        // statement they were minted for).
        if !name.starts_with("__cmpd_") {
            return None;
        }
        if !packed_f64_range_loop_alias_init_is_stable(init) {
            return None;
        }
        // Fold through the aliases bound earlier, so the replacement stored
        // here is itself alias-free; a repeated id would make that untrue.
        let mut init = init.clone();
        packed_f64_range_loop_substitute_locals(&mut init, &map);
        if map.insert(*id, init).is_some() {
            return None;
        }
    }
    if map.is_empty() {
        return None;
    }
    let [Stmt::Expr(expr)] = last else {
        return None;
    };
    let mut folded = expr.clone();
    packed_f64_range_loop_substitute_locals(&mut folded, &map);
    // Defence in depth rather than a witnessed guard, and labelled as such:
    // a WRITE to an alias (`LocalSet`/`Update`) carries its target in a field
    // the substitution above does not visit, so a surviving mention would
    // mean the fold was partial. No shape reaching here from source can
    // produce one — `pure_expr_collect` rejects both nodes outright — so this
    // cannot be made to fail by a fixture, and it is a structural assertion,
    // not a check the differential suite witnesses.
    if map
        .keys()
        .any(|id| packed_f64_range_loop_expr_touches_local(&folded, *id))
    {
        return None;
    }
    Some(vec![Stmt::Expr(folded)])
}

/// The grammar an alias initialiser may take for
/// [`packed_f64_range_loop_compound_alias_fold`]: local reads, numeric
/// literals, and `+`/`-`/`*` over them.
///
/// Two properties are needed and both follow from the grammar. The tree is
/// side-effect-free, so the folded statement may evaluate a key twice — once
/// for the read index, once for the store index — where the original
/// evaluated it once. And its value cannot change between those two
/// evaluations, because the admitted statement writes no local at all.
/// #10718: [`packed_f64_range_loop_compound_alias_fold`] over a whole
/// statement list, for the DENSE walk. Every run of compiler-minted
/// `__cmpd_*` alias `Let`s is folded into the one statement that follows it;
/// every other statement is kept as written. `None` when nothing was folded,
/// when a run cannot be folded, or when an alias is still mentioned anywhere
/// in the result.
///
/// The single-statement fold's argument carries over per run: the aliases
/// are bound immediately before their statement, nothing runs between the
/// binding and the statement, and the statement itself is a whitelisted
/// walk that writes no local. The last check makes the "read only by the
/// statement they were minted for" property structural rather than assumed:
/// a later statement that read an alias would read a slot the fast clone
/// never writes, so it rejects the fold instead.
pub(in crate::stmt) fn packed_f64_range_loop_compound_alias_fold_all(
    body: &[Stmt],
) -> Option<Vec<Stmt>> {
    fn is_alias_let(stmt: &Stmt) -> Option<u32> {
        match stmt {
            Stmt::Let {
                id,
                name,
                mutable: false,
                init: Some(_),
                ..
            } if name.starts_with("__cmpd_") => Some(*id),
            _ => None,
        }
    }
    fn stmts_touch_local(stmts: &[Stmt], id: u32) -> bool {
        stmts.iter().any(|stmt| match stmt {
            Stmt::Let { init: None, .. } => false,
            Stmt::Let {
                id: bound,
                init: Some(init),
                ..
            } => *bound == id || packed_f64_range_loop_expr_touches_local(init, id),
            Stmt::Expr(expr) => packed_f64_range_loop_expr_touches_local(expr, id),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                packed_f64_range_loop_expr_touches_local(condition, id)
                    || stmts_touch_local(then_branch, id)
                    || else_branch
                        .as_deref()
                        .is_some_and(|branch| stmts_touch_local(branch, id))
            }
            // Any other statement is outside the dense grammar; answer
            // conservatively so the fold is refused rather than trusted.
            _ => true,
        })
    }
    let mut out = Vec::with_capacity(body.len());
    let mut aliases = Vec::new();
    let mut index = 0;
    while index < body.len() {
        if is_alias_let(&body[index]).is_none() {
            out.push(body[index].clone());
            index += 1;
            continue;
        }
        let start = index;
        while index < body.len() {
            match is_alias_let(&body[index]) {
                Some(id) => aliases.push(id),
                None => break,
            }
            index += 1;
        }
        if index == body.len() {
            return None;
        }
        out.extend(packed_f64_range_loop_compound_alias_fold(
            &body[start..=index],
        )?);
        index += 1;
    }
    if aliases.is_empty() || aliases.iter().any(|id| stmts_touch_local(&out, *id)) {
        return None;
    }
    Some(out)
}

fn packed_f64_range_loop_alias_init_is_stable(init: &perry_hir::Expr) -> bool {
    use perry_hir::{BinaryOp, Expr};
    match init {
        Expr::LocalGet(_) | Expr::Integer(_) | Expr::Number(_) => true,
        Expr::Binary {
            op, left, right, ..
        } => {
            matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul)
                && packed_f64_range_loop_alias_init_is_stable(left)
                && packed_f64_range_loop_alias_init_is_stable(right)
        }
        _ => false,
    }
}

/// Replace every `LocalGet(id)` in `expr` with `map[id]`. Replacements are
/// alias-free by construction, so a substituted subtree is not re-walked.
fn packed_f64_range_loop_substitute_locals(
    expr: &mut perry_hir::Expr,
    map: &std::collections::HashMap<u32, perry_hir::Expr>,
) {
    use perry_hir::Expr;
    if let Expr::LocalGet(id) = expr {
        if let Some(replacement) = map.get(id) {
            *expr = replacement.clone();
            return;
        }
    }
    perry_hir::walker::walk_expr_children_mut(expr, &mut |child| {
        packed_f64_range_loop_substitute_locals(child, map);
    });
}

/// Does `expr` mention `id` in ANY position — read, write, or update?
/// Wider than [`expr_mentions_local`], which only sees reads.
fn packed_f64_range_loop_expr_touches_local(expr: &perry_hir::Expr, id: u32) -> bool {
    use perry_hir::Expr;
    let hit = match expr {
        Expr::LocalGet(found) | Expr::LocalSet(found, _) | Expr::Update { id: found, .. } => {
            *found == id
        }
        _ => false,
    };
    if hit {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found {
            found = packed_f64_range_loop_expr_touches_local(child, id);
        }
    });
    found
}

/// #9253: is `index` an integer-producing expression over the loop counter and
/// loop-invariant integer locals — `k`, `i * size + k`, `k * size + j`?
///
/// This is a KIND proof, not a range proof. It deliberately does not try to
/// bound the value: `size` is typically a parameter with no callsite summary,
/// so `int_range_expr` answers `None` and any static window is unobtainable.
/// The read instead pays an unsigned `icmp ult idx, len` against the live
/// length, which rejects a negative index as a huge unsigned one and takes the
/// side exit — so non-negativity is not needed as a static fact either.
///
/// What IS needed is that the value materialises without wrapping, which the
/// lowering guarantees by computing the index in i64 from operands that are
/// each a proven i32 (`emit_object_array_write_index_i64` is the existing
/// precedent for the same arithmetic).
///
/// Leaves: the counter, any local proven integer-valued, and integer literals.
/// A non-counter local must additionally be loop-invariant — checked by the
/// caller, which has the loop body — because a leaf written inside the body
/// would make the index and the emitted i64 recomputation disagree.
/// Does `expr` read `id` anywhere? Used to keep the affine index arm to
/// counter-dependent indices; a wholly loop-invariant index belongs to a tier
/// that can prove a compile-time window for it.
pub(super) fn expr_mentions_local(expr: &perry_hir::Expr, id: u32) -> bool {
    use perry_hir::Expr;
    if matches!(expr, Expr::LocalGet(found) if *found == id) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        if !found {
            found = expr_mentions_local(child, id);
        }
    });
    found
}
