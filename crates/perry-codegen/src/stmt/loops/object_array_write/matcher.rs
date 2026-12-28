//! Matching a `for` loop to the object-array write shape.

use super::*;

/// Keep the transactional clone small enough that unrolling does not turn a
/// compact hot loop into an instruction-cache liability. Four fields covers
/// the measured #6812 gap while preserving a fixed-size, allocation-free
/// preflight ABI.
pub(super) const MAX_OBJECT_ARRAY_WRITE_FIELDS: usize = 4;

/// #6812 (w8): caps for the leading numeric-temp run. Substituting a temp
/// duplicates its tree at every use (`let b = a + a;` doubles per level), so
/// both the temp count and every parsed tree's node count are budgeted —
/// the range/emit walkers recurse over these trees and must stay on a
/// bounded stack for generated/inlined bodies of any size.
const MAX_OBJECT_ARRAY_WRITE_TEMPS: usize = 8;

/// #6812 (w9): one (alias, temps, writes) group of a multi-group body.
/// Group 0 lives in the flat `ObjectArrayWriteLoop` fields (the peel and
/// dynamic-bound logic reference it); groups 1+ live in `extra_groups`.
pub(super) struct ObjectArrayWriteGroup {
    pub(super) array_id: u32,
    pub(super) properties: Vec<String>,
    pub(super) values: Vec<ObjectArrayWriteNumber>,
}

const MAX_OBJECT_ARRAY_WRITE_GROUPS: usize = 2;

/// #6812 (w12): a table-driven write lane — `o[K[idx]] = v` where `K` is a
/// loop-invariant local holding an array of strings and `idx` is an
/// integer-valued, range-proven index expression. The preflight guard
/// resolves EVERY table entry to a slot up front (reusing the numeric
/// guard's receiver validation); the nest indexes the resolved slot table.
pub(super) struct KeyTableLane {
    pub(super) table_id: u32,
    pub(super) index: ObjectArrayWriteNumber,
    /// hi+1 of the proven index range: the guard requires the table to hold
    /// at least this many string entries (capped at 4 — the shared guard's
    /// lane width).
    pub(super) required_len: u32,
}

pub(super) struct ObjectArrayWriteLoop {
    pub(super) outer_counter_id: u32,
    pub(super) outer_start: i32,
    pub(super) outer_bound: i32,
    pub(super) inner_counter_id: u32,
    /// The fast loop may start inside the dense array. The range guard proves
    /// exactly `[inner_start, inner_bound)` before the raw clone runs.
    pub(super) inner_start: i32,
    /// Constant inner bound, or — when `inner_bound_from_length` — the 16M
    /// ceiling used only by the finite-range proof (the runtime bound is the
    /// matched array's own length, resolved by the preflight guard).
    pub(super) inner_bound: i32,
    /// #6812: `for (let i = 0; i < arr.length; i++)` over the SAME array the
    /// loop writes into. The guard receives a `u32::MAX` sentinel, validates
    /// the array first, resolves the scan length from the header (rejecting
    /// > 16M so the fast nest can never outrun the proven prefix), and the
    /// emitter loads the length register after guard-ok.
    pub(super) inner_bound_from_length: bool,
    pub(super) array_id: u32,
    pub(super) properties: Vec<String>,
    pub(super) values: Vec<ObjectArrayWriteNumber>,
    /// #6812 (w9): additional monomorphic groups over their own arrays —
    /// the inliner's output for a helper applied to parallel arrays. Each
    /// gets its own preflight guard call; the fast nest interleaves the
    /// groups' stores. Empty for the classic single-array body.
    pub(super) extra_groups: Vec<ObjectArrayWriteGroup>,
    /// #6812 (w12): when set, the (single-group) body is exactly ONE
    /// table-driven write; `properties` is empty and `values[0]` holds the
    /// stored value expression.
    pub(super) key_table: Option<KeyTableLane>,
}

fn match_nonnegative_constant_i32(expr: &perry_hir::Expr) -> Option<i32> {
    match expr {
        perry_hir::Expr::Integer(n) => i32::try_from(*n).ok().filter(|n| *n >= 0),
        perry_hir::Expr::Number(n)
            if n.is_finite() && n.fract() == 0.0 && *n >= 0.0 && *n <= i32::MAX as f64 =>
        {
            Some(*n as i32)
        }
        _ => None,
    }
}

fn match_constant_counted_for(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
) -> Option<(u32, i32, i32)> {
    use perry_hir::{CompareOp, Expr, UpdateOp};
    let (counter_id, start) = match init? {
        Stmt::Let {
            id,
            init: Some(start),
            ..
        } => (*id, match_nonnegative_constant_i32_with_ctx(ctx, start)?),
        _ => return None,
    };
    let bound = match condition? {
        Expr::Compare {
            op: CompareOp::Lt,
            left,
            right,
            ..
        } if matches!(left.as_ref(), Expr::LocalGet(id) if *id == counter_id) => {
            match_nonnegative_constant_i32_with_ctx(ctx, right)?
        }
        _ => return None,
    };
    if !matches!(
        update?,
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } if *id == counter_id
    ) || start >= bound
    {
        return None;
    }
    Some((counter_id, start, bound))
}

fn match_nonnegative_constant_i32_with_ctx(ctx: &FnCtx<'_>, expr: &perry_hir::Expr) -> Option<i32> {
    match expr {
        // The clone does not read the variable: a read that can throw keeps
        // the ordinary loop.
        perry_hir::Expr::LocalGet(id)
            if !crate::expr::tdz_module_check::read_can_throw(ctx, *id) =>
        {
            let value = *ctx.const_number_locals.get(id)?;
            (value >= 0.0 && value <= i32::MAX as f64 && value.fract() == 0.0)
                .then_some(value as i32)
        }
        _ => match_nonnegative_constant_i32(expr),
    }
}

/// Match the bounded #6809/#6812 object-write micro shape. This is deliberately
/// a separate, much narrower proof than generic loop purity: the fast clone
/// has no side exits after its one runtime scan, so it may commit multiple
/// stores per iteration without a replay protocol.
pub(super) fn match_object_array_write_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<ObjectArrayWriteLoop> {
    use perry_hir::Expr;

    if !ctx.pending_labels.is_empty() {
        return None;
    }
    let (outer_counter_id, outer_start, outer_bound) =
        match_constant_counted_for(ctx, init, condition, update)?;
    let mut dyn_len_source: Option<u32> = None;
    let (inner_counter_id, inner_start, inner_bound, inner_body): (u32, i32, i32, &[Stmt]) =
        match body {
            [
                Stmt::For {
                    init: inner_init,
                    condition: inner_condition,
                    update: inner_update,
                    body: inner_body,
                },
            ] => {
                if let Some((id, start, bound)) = match_constant_counted_for(
                    ctx,
                    inner_init.as_deref(),
                    inner_condition.as_ref(),
                    inner_update.as_ref(),
                ) {
                    (id, start, bound, inner_body.as_slice())
                } else {
                    // `for (let i = 0; i < xs.length; i++)` — the bound is the
                    // length of some local; required below to be the SAME
                    // array this loop writes into (which the matched body
                    // cannot mutate structurally: only field stores on the
                    // element alias are admitted).
                    use perry_hir::UpdateOp;
                    let (id, start) = match inner_init.as_deref()? {
                        Stmt::Let {
                            id,
                            init: Some(start),
                            ..
                        } => (*id, match_nonnegative_constant_i32_with_ctx(ctx, start)?),
                        _ => return None,
                    };
                    let len_source = match inner_condition.as_ref()? {
                        Expr::Compare {
                            op: perry_hir::CompareOp::Lt,
                            left,
                            right,
                            ..
                        } if matches!(left.as_ref(), Expr::LocalGet(l) if *l == id) => {
                            match right.as_ref() {
                                Expr::PropertyGet {
                                    object, property, ..
                                } if property == "length" => match object.as_ref() {
                                    Expr::LocalGet(src) => *src,
                                    _ => return None,
                                },
                                _ => return None,
                            }
                        }
                        _ => return None,
                    };
                    if !matches!(
                        inner_update.as_ref()?,
                        Expr::Update {
                            id: uid,
                            op: UpdateOp::Increment,
                            ..
                        } if *uid == id
                    ) {
                        return None;
                    }
                    dyn_len_source = Some(len_source);
                    // 16M is the guard's hard cap in sentinel mode, so it is
                    // a sound ceiling for the finite-range proof.
                    (id, start, 16_000_000, inner_body.as_slice())
                }
            }
            // `let i = 0; while (i < N) { …; i++ }` is the same counted loop
            // spelled differently. The store-shape constraints below admit
            // ONLY PutValueSet statements between the alias binding and the
            // trailing increment — no `continue` (which would skip a
            // while-loop's trailing increment but not a for-update) or other
            // control flow can be present in a matched body. The emitter
            // already finalizes both counter slots after the fast nest, so
            // the function-scoped `i` observes its post-loop value.
            [
                Stmt::Let {
                    id: while_counter,
                    init: Some(counter_init),
                    ..
                },
                Stmt::While {
                    condition: while_cond,
                    body: while_body,
                },
            ] => {
                use perry_hir::{CompareOp, UpdateOp};
                let start = match_nonnegative_constant_i32_with_ctx(ctx, counter_init)?;
                let bound = match while_cond {
                    Expr::Compare {
                        op: CompareOp::Lt,
                        left,
                        right,
                        ..
                    } if matches!(left.as_ref(), Expr::LocalGet(id) if id == while_counter) => {
                        match_nonnegative_constant_i32_with_ctx(ctx, right)?
                    }
                    _ => return None,
                };
                let Some((last, head)) = while_body.split_last() else {
                    return None;
                };
                if !matches!(
                    last,
                    Stmt::Expr(Expr::Update {
                        id,
                        op: UpdateOp::Increment,
                        ..
                    }) if id == while_counter
                ) {
                    return None;
                }
                (*while_counter, start, bound, head)
            }
            _ => return None,
        };
    // A constant non-zero start can use the range preflight while retaining
    // absolute array indexes in the raw clone.
    if inner_start < 0
        || inner_start >= inner_bound
        || inner_bound > 16_000_000
        // A runtime length can be below the source start. In that case the
        // original loop leaves its counter at `start`, while the existing
        // fast completion path publishes `length`; keep that separate loop
        // dimension on the semantic path until completion uses max(start,
        // length).
        || (inner_start != 0 && dyn_len_source.is_some())
        || outer_counter_id == inner_counter_id
        || ctx.boxed_vars.contains(&outer_counter_id)
        || ctx.boxed_vars.contains(&inner_counter_id)
    {
        return None;
    }

    // #6812 (w9): the body is a SEQUENCE of up to
    // MAX_OBJECT_ARRAY_WRITE_GROUPS (alias, temps, writes) groups — the
    // shape the inliner produces for a write helper applied to parallel
    // arrays (`setC(objs[i], r + i); setC(objsB[i], r - i);`). Every group
    // is monomorphic on its own array; a `Let` whose init is `arr[i]`
    // starts the next group (a numeric-init `Let` is a temp). `let`
    // aliases qualify: each group's region admits only its temps and
    // PutValueSets on its alias, so reassignment is structurally
    // impossible; captures are excluded via `boxed_vars`.
    struct ParsedGroup {
        array_id: u32,
        properties: Vec<String>,
        values: Vec<ObjectArrayWriteNumber>,
    }
    fn alias_split<'a>(stmts: &'a [Stmt], inner_counter_id: u32) -> Option<(u32, u32, &'a [Stmt])> {
        let Some((
            Stmt::Let {
                id: alias_id,
                init:
                    Some(
                        Expr::IndexGet { object, index, .. }
                        | Expr::RegionOut { object, index, .. },
                    ),
                ..
            },
            tail,
        )) = stmts.split_first()
        else {
            return None;
        };
        let (Expr::LocalGet(array_id), Expr::LocalGet(index_id)) =
            (object.as_ref(), index.as_ref())
        else {
            return None;
        };
        if *index_id != inner_counter_id {
            return None;
        }
        Some((*alias_id, *array_id, tail))
    }

    let mut temps = std::collections::HashMap::new();
    let mut key_table: Option<KeyTableLane> = None;
    let mut groups: Vec<ParsedGroup> = Vec::new();
    let mut alias_ids: Vec<u32> = Vec::new();
    let mut array_ids: Vec<u32> = Vec::new();
    let mut rest: &[Stmt] = inner_body;
    while !rest.is_empty() {
        if groups.len() >= MAX_OBJECT_ARRAY_WRITE_GROUPS {
            return None;
        }
        let (alias_id, array_id, tail) = alias_split(rest, inner_counter_id)?;
        if array_id == outer_counter_id
            || array_id == inner_counter_id
            || array_id == alias_id
            || alias_ids.contains(&array_id)
            || array_ids.contains(&alias_id)
            || alias_ids.contains(&alias_id)
            || ctx.boxed_vars.contains(&array_id)
            || ctx.boxed_vars.contains(&alias_id)
            || ctx.module_globals.contains_key(&array_id)
            || !ctx.locals.contains_key(&array_id)
            || ctx.scalar_replaced.contains_key(&array_id)
            || ctx.pod_records.contains_key(&array_id)
            || temps.contains_key(&alias_id)
        {
            return None;
        }
        alias_ids.push(alias_id);
        array_ids.push(array_id);

        // #6812 (w8): a leading run of body-local immutable numeric temps
        // between the alias and the writes. Each temp's init must parse in
        // the pure-numeric grammar (over counters, constants, and earlier
        // temps); write values then resolve `LocalGet(temp)` by
        // substitution, so the emitter and the finite-range proof see the
        // trees the user could have written inline. A `Let` whose init is
        // the NEXT group's `arr[i]` alias ends the run instead (handled by
        // the store loop below rejecting it as a non-store only if no
        // stores were parsed). A captured (boxed) temp or one that fails
        // the grammar rejects the loop — statements are never skipped.
        let mut cursor = tail;
        while let Some((
            Stmt::Let {
                id: temp_id,
                mutable: false,
                init: Some(temp_init),
                ..
            },
            t2,
        )) = cursor.split_first()
        {
            if matches!(temp_init, Expr::IndexGet { .. } | Expr::RegionOut { .. }) {
                // Next group's alias — but a group needs >= 1 store first,
                // enforced below when the store loop parses nothing.
                break;
            }
            if ctx.boxed_vars.contains(temp_id) || temps.len() >= MAX_OBJECT_ARRAY_WRITE_TEMPS {
                return None;
            }
            let parsed = match_object_array_write_number(
                temp_init,
                outer_counter_id,
                inner_counter_id,
                &temps,
            )?;
            // Substitution can compound: `let b = a + a; let c = b + b;`
            // doubles the tree per level, so a size budget — not a
            // temp-count cap alone — keeps the recursive range/emit walkers
            // on bounded stacks.
            if object_array_write_number_node_count(&parsed) > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES {
                return None;
            }
            temps.insert(*temp_id, parsed);
            cursor = t2;
        }

        let mut properties = Vec::new();
        let mut values = Vec::new();
        while let Some((Stmt::Expr(effect), t2)) = cursor.split_first() {
            let Expr::PutValueSet {
                target,
                key,
                value,
                receiver,
                ..
            } = effect
            else {
                return None;
            };
            if !matches!(
                (target.as_ref(), receiver.as_ref()),
                (Expr::LocalGet(target_id), Expr::LocalGet(receiver_id))
                    if *target_id == alias_id && *receiver_id == alias_id
            ) {
                return None;
            }
            // #6812 (w12): `o[K[idx]] = v` — a table-driven lane. Only as
            // the SOLE store of the sole group (v1); recognized before the
            // static key forms and finalized after the loop.
            if let Expr::IndexGet {
                object: table_obj,
                index: table_idx,
                ..
            }
            | Expr::RegionOut {
                object: table_obj,
                index: table_idx,
                ..
            } = key.as_ref()
            {
                if let Expr::LocalGet(table_id) = table_obj.as_ref() {
                    if properties.is_empty()
                        && values.is_empty()
                        && groups.is_empty()
                        && key_table.is_none()
                        && t2.is_empty()
                        && dyn_len_source.is_none()
                        && *table_id != outer_counter_id
                        && *table_id != inner_counter_id
                        && *table_id != alias_id
                        && *table_id != array_id
                        && !ctx.boxed_vars.contains(table_id)
                        && !ctx.module_globals.contains_key(table_id)
                        && ctx.locals.contains_key(table_id)
                        && !ctx.scalar_replaced.contains_key(table_id)
                        && !ctx.pod_records.contains_key(table_id)
                    {
                        let idx = match_object_array_write_number(
                            table_idx,
                            outer_counter_id,
                            inner_counter_id,
                            &temps,
                        );
                        if let Some(idx) = idx {
                            if object_array_write_number_node_count(&idx)
                                <= MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES
                                && object_array_write_number_integer_valued(&idx)
                            {
                                if let Some((idx_lo, idx_hi)) =
                                    object_array_write_number_finite_range(
                                        &idx,
                                        outer_start,
                                        outer_bound,
                                        inner_start,
                                        inner_bound,
                                    )
                                {
                                    if idx_lo >= 0.0 && idx_hi <= 3.0 {
                                        let value = match_object_array_write_number(
                                            value,
                                            outer_counter_id,
                                            inner_counter_id,
                                            &temps,
                                        )?;
                                        if object_array_write_number_node_count(&value)
                                            > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES
                                        {
                                            return None;
                                        }
                                        object_array_write_number_finite_range(
                                            &value,
                                            outer_start,
                                            outer_bound,
                                            inner_start,
                                            inner_bound,
                                        )?;
                                        key_table = Some(KeyTableLane {
                                            table_id: *table_id,
                                            index: idx,
                                            required_len: idx_hi as u32 + 1,
                                        });
                                        values.push(value);
                                        cursor = t2;
                                        continue;
                                    }
                                }
                            }
                        }
                        return None;
                    }
                }
                return None;
            }
            if key_table.is_some() {
                // v1: a table-driven lane must be the group's only store.
                return None;
            }
            let property = crate::expr::proxy_reflect::static_write_key(ctx, key.as_ref())?;
            let value =
                match_object_array_write_number(value, outer_counter_id, inner_counter_id, &temps)?;
            // Same size budget as the temps: a value combining several
            // substituted temps must still hand the recursive range/emit
            // walkers a bounded tree.
            if object_array_write_number_node_count(&value) > MAX_OBJECT_ARRAY_WRITE_NUMBER_NODES {
                return None;
            }
            object_array_write_number_finite_range(
                &value,
                outer_start,
                outer_bound,
                inner_start,
                inner_bound,
            )?;
            properties.push(property);
            values.push(value);
            if properties.len() > MAX_OBJECT_ARRAY_WRITE_FIELDS {
                return None;
            }
            cursor = t2;
        }
        if properties.is_empty() && key_table.is_none() {
            return None;
        }
        groups.push(ParsedGroup {
            array_id,
            properties,
            values,
        });
        rest = cursor;
    }
    if groups.is_empty() {
        return None;
    }
    // Dynamic bound: `i < xs.length` must read the SAME array being written,
    // and only the classic single-group body qualifies (the sentinel guard
    // resolves the scan length from ITS OWN array's header; a second group's
    // guard would resolve a different length).
    if let Some(len_source) = dyn_len_source {
        if groups.len() > 1 || len_source != groups[0].array_id {
            return None;
        }
    }

    // v1: a key-table lane is exclusive — single group, sole store. Its
    // wrapper currently exposes only the zero-based prefix guard; keep a
    // non-zero range on the ordinary dynamic-key path rather than scanning
    // receivers the generated loop never uses.
    if key_table.is_some()
        && (inner_start != 0 || groups.len() != 1 || !groups[0].properties.is_empty())
    {
        return None;
    }
    let first = groups.remove(0);
    Some(ObjectArrayWriteLoop {
        outer_counter_id,
        outer_start,
        outer_bound,
        inner_counter_id,
        inner_start,
        inner_bound,
        inner_bound_from_length: dyn_len_source.is_some(),
        array_id: first.array_id,
        properties: first.properties,
        values: first.values,
        key_table,
        extra_groups: groups
            .into_iter()
            .map(|g| ObjectArrayWriteGroup {
                array_id: g.array_id,
                properties: g.properties,
                values: g.values,
            })
            .collect(),
    })
}

impl ObjectArrayWriteLoop {
    /// The header form predicted for the objects this record describes (`HeaderForm`:
    /// every ordinary object has the meta word today). Sites take their slot base
    /// from here, never from the type byte.
    pub(crate) fn form(&self) -> crate::target_layout::HeaderForm {
        crate::target_layout::HeaderForm::Meta
    }
}
