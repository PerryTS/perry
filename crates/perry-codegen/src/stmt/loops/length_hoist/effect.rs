//! What a loop body may do to the length of the Array it walks.

use super::*;
use crate::expr::effect_fact;
use crate::expr::record_value::FactsRecord;
use crate::native_value::{LoweredValue, MaterializationReason};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::stmt::loops) enum LoopArrayLengthEffect {
    Preserves,
    AliasLengthMutation,
    ArrayLengthMutation,
    DynamicPropertyWrite,
    UnknownCallEscape,
    AsyncMicrotask,
    AggregateAliasEscape,
    MaterializationHazard,
    Reassignment,
    UnsupportedExpression,
}

impl LoopArrayLengthEffect {
    fn detail(self) -> &'static str {
        match self {
            Self::Preserves => "preserves_array_length",
            Self::AliasLengthMutation => "alias_may_mutate_array_length",
            Self::ArrayLengthMutation => "array_length_may_change",
            Self::DynamicPropertyWrite => "dynamic_property_write",
            Self::UnknownCallEscape => "unknown_call_escape",
            Self::AsyncMicrotask => "async_microtask_escape",
            Self::AggregateAliasEscape => "aggregate_alias_escape",
            Self::MaterializationHazard => "materialization_hazard",
            Self::Reassignment => "tracked_local_reassignment",
            Self::UnsupportedExpression => "unsupported_effect",
        }
    }

    fn materialization_reason(self) -> Option<MaterializationReason> {
        match self {
            Self::Preserves => None,
            Self::AliasLengthMutation | Self::AggregateAliasEscape => {
                Some(MaterializationReason::UnknownAlias)
            }
            Self::MaterializationHazard => Some(MaterializationReason::UnknownAlias),
            Self::DynamicPropertyWrite => Some(MaterializationReason::DynamicPropertyAccess),
            Self::UnknownCallEscape | Self::AsyncMicrotask => {
                Some(MaterializationReason::UnknownCallEscape)
            }
            Self::Reassignment => Some(MaterializationReason::Reassignment),
            Self::ArrayLengthMutation | Self::UnsupportedExpression => {
                Some(MaterializationReason::UnknownBounds)
            }
        }
    }
}

pub(in crate::stmt::loops) fn record_loop_array_length_effect(
    ctx: &mut FnCtx<'_>,
    arr_id: u32,
    effect: LoopArrayLengthEffect,
    consumed: bool,
) {
    let lowered = LoweredValue::js_value("0.0");
    let fact = effect_fact(
        Some(arr_id),
        if consumed { "consumed" } else { "rejected" },
        effect.detail(),
        effect.materialization_reason(),
    );
    let mut consumed_facts = Vec::new();
    let mut rejected_facts = Vec::new();
    if consumed {
        consumed_facts.push(fact);
    } else {
        rejected_facts.push(fact);
    }
    ctx.record_lowered_value_with_access_mode_and_facts(
        "LoopArrayLengthEffect",
        Some(arr_id),
        "loop_array_length_effect",
        &lowered,
        FactsRecord {
            bounds_state: None,
            alias_state: None,
            access_mode: None,
            materialization_reason: None,
            scalar_conversion: None,
            buffer_access: None,
            extra_consumed_facts: consumed_facts,
            extra_rejected_facts: rejected_facts,
            emitted_inbounds: false,
            emitted_noalias: false,
            notes: vec![
                format!("loop_length_effect={}", effect.detail()),
                format!(
                    "loop_length_proof={}",
                    if consumed { "accepted" } else { "rejected" }
                ),
            ],
        },
    );
}

fn first_blocking_loop_effect<I>(effects: I) -> LoopArrayLengthEffect
where
    I: IntoIterator<Item = LoopArrayLengthEffect>,
{
    effects
        .into_iter()
        .find(|effect| *effect != LoopArrayLengthEffect::Preserves)
        .unwrap_or(LoopArrayLengthEffect::Preserves)
}

pub(super) fn stmts_array_length_effect(
    ctx: &crate::expr::FnCtx<'_>,
    stmts: &[perry_hir::Stmt],
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> LoopArrayLengthEffect {
    first_blocking_loop_effect(stmts.iter().map(|stmt| {
        stmt_array_length_effect(ctx, stmt, arr_id, bounded_idx_id, has_strict_bound, aliases)
    }))
}

fn stmt_array_length_effect(
    ctx: &crate::expr::FnCtx<'_>,
    s: &perry_hir::Stmt,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> LoopArrayLengthEffect {
    use perry_hir::Stmt;
    // A declaration of the walked Array's local or of the bounded index in
    // the loop (`var a = [1, 2];` redeclaring the walked `var a`) rebinds
    // it, as an assignment would.
    if perry_hir::walker::stmt_writes_local_itself(s, arr_id)
        || perry_hir::walker::stmt_writes_local_itself(s, bounded_idx_id)
    {
        return LoopArrayLengthEffect::Reassignment;
    }
    match s {
        Stmt::Expr(e) | Stmt::Throw(e) => {
            expr_array_length_effect(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }
        Stmt::Return(opt, _) => opt.as_ref().map_or(LoopArrayLengthEffect::Preserves, |e| {
            expr_array_length_effect(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::Let { init, .. } => init.as_ref().map_or(LoopArrayLengthEffect::Preserves, |e| {
            expr_array_length_effect(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => first_blocking_loop_effect(
            std::iter::once(expr_array_length_effect(
                ctx,
                condition,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ))
            .chain(then_branch.iter().map(|stmt| {
                stmt_array_length_effect(
                    ctx,
                    stmt,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }))
            .chain(else_branch.iter().flat_map(|body| {
                body.iter().map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })),
        ),
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            first_blocking_loop_effect(
                std::iter::once(expr_array_length_effect(
                    ctx,
                    condition,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                ))
                .chain(body.iter().map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })),
            )
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => first_blocking_loop_effect(
            init.iter()
                .map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
                .chain(condition.iter().map(|expr| {
                    expr_array_length_effect(
                        ctx,
                        expr,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                }))
                .chain(update.iter().map(|expr| {
                    expr_array_length_effect(
                        ctx,
                        expr,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                }))
                .chain(body.iter().map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })),
        ),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => first_blocking_loop_effect(
            body.iter()
                .map(|stmt| {
                    stmt_array_length_effect(
                        ctx,
                        stmt,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
                .chain(catch.iter().flat_map(|catch| {
                    catch.body.iter().map(|stmt| {
                        stmt_array_length_effect(
                            ctx,
                            stmt,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    })
                }))
                .chain(finally.iter().flat_map(|body| {
                    body.iter().map(|stmt| {
                        stmt_array_length_effect(
                            ctx,
                            stmt,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    })
                })),
        ),
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => first_blocking_loop_effect(
            std::iter::once(expr_array_length_effect(
                ctx,
                discriminant,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ))
            .chain(cases.iter().flat_map(|case| {
                case.test
                    .iter()
                    .map(|expr| {
                        expr_array_length_effect(
                            ctx,
                            expr,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    })
                    .chain(case.body.iter().map(|stmt| {
                        stmt_array_length_effect(
                            ctx,
                            stmt,
                            arr_id,
                            bounded_idx_id,
                            has_strict_bound,
                            aliases,
                        )
                    }))
            })),
        ),
        Stmt::Labeled { body, .. } => stmt_array_length_effect(
            ctx,
            body.as_ref(),
            arr_id,
            bounded_idx_id,
            has_strict_bound,
            aliases,
        ),
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {
            LoopArrayLengthEffect::Preserves
        }
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {
            LoopArrayLengthEffect::Preserves
        }
    }
}

pub(super) fn expr_array_length_effect(
    ctx: &crate::expr::FnCtx<'_>,
    e: &perry_hir::Expr,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> LoopArrayLengthEffect {
    use perry_hir::{ArrayElement, Expr};
    let walk = |sub: &Expr| {
        expr_array_length_effect(ctx, sub, arr_id, bounded_idx_id, has_strict_bound, aliases)
    };
    // A site that may run program code is a call (`crate::quiet`).
    if aliases.quiet && !crate::quiet::site(ctx, e) {
        return LoopArrayLengthEffect::UnknownCallEscape;
    }
    match e {
        Expr::ArrayPush {
            array_id, value, ..
        } => {
            if aliases.local_may_be(ctx, arr_id, *array_id) {
                LoopArrayLengthEffect::AliasLengthMutation
            } else {
                walk(value)
            }
        }
        Expr::ArrayPop(id) | Expr::ArrayShift(id) => {
            if aliases.local_may_be(ctx, arr_id, *id) {
                LoopArrayLengthEffect::AliasLengthMutation
            } else {
                LoopArrayLengthEffect::Preserves
            }
        }
        Expr::ArraySplice {
            array_id,
            start,
            delete_count,
            items,
        } => {
            if aliases.local_may_be(ctx, arr_id, *array_id) {
                LoopArrayLengthEffect::AliasLengthMutation
            } else {
                first_blocking_loop_effect(
                    std::iter::once(walk(start))
                        .chain(delete_count.iter().map(|expr| walk(expr)))
                        .chain(items.iter().map(walk)),
                )
            }
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            if let Expr::LocalGet(id) = object.as_ref()
                && aliases.local_may_be(ctx, arr_id, *id)
            {
                if has_strict_bound
                    && matches!(index.as_ref(), Expr::LocalGet(idx_id) if *idx_id == bounded_idx_id)
                {
                    return walk(value);
                }
                return LoopArrayLengthEffect::ArrayLengthMutation;
            }
            if aliases.store_may_reach(ctx, arr_id, object) {
                return LoopArrayLengthEffect::AliasLengthMutation;
            }
            first_blocking_loop_effect([walk(object), walk(index), walk(value)])
        }
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            let target_is_arr = matches!(target.as_ref(), Expr::LocalGet(id) if aliases.local_may_be(ctx, arr_id, *id));
            let receiver_is_arr = matches!(receiver.as_ref(), Expr::LocalGet(id) if aliases.local_may_be(ctx, arr_id, *id));
            if target_is_arr || receiver_is_arr {
                if target_is_arr
                    && receiver_is_arr
                    && has_strict_bound
                    && matches!(key.as_ref(), Expr::LocalGet(idx_id) if *idx_id == bounded_idx_id)
                {
                    return walk(value);
                }
                return LoopArrayLengthEffect::DynamicPropertyWrite;
            }
            if aliases.store_may_reach(ctx, arr_id, target)
                || aliases.store_may_reach(ctx, arr_id, receiver)
            {
                return LoopArrayLengthEffect::AliasLengthMutation;
            }
            first_blocking_loop_effect([walk(target), walk(key), walk(value), walk(receiver)])
        }
        Expr::LocalSet(..) | Expr::Update { .. }
            if perry_hir::walker::expr_writes_local_itself(e, arr_id)
                || perry_hir::walker::expr_writes_local_itself(e, bounded_idx_id) =>
        {
            LoopArrayLengthEffect::Reassignment
        }
        Expr::LocalSet(_, value) => walk(value),
        Expr::Update { .. } => LoopArrayLengthEffect::Preserves,
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                // Only a PROVEN reader or `equals` runs no program code: an
                // unproven one may dispatch to a patched `Buffer.prototype`
                // member.
                if (is_buffer_numeric_read_method(property) || property == "equals")
                    && is_static_buffer_receiver(ctx, object)
                    && crate::builtin_proto::native_member_proven(ctx, callee)
                {
                    return first_blocking_loop_effect(
                        std::iter::once(walk(object)).chain(args.iter().map(walk)),
                    );
                }
            }
            LoopArrayLengthEffect::UnknownCallEscape
        }
        Expr::NativeMethodCall { .. } | Expr::CallSpread { .. } => {
            LoopArrayLengthEffect::UnknownCallEscape
        }
        Expr::Closure { .. } => LoopArrayLengthEffect::UnknownCallEscape,
        Expr::Await(operand, _) | Expr::QueueMicrotask(operand) => {
            let operand_effect = walk(operand);
            if operand_effect != LoopArrayLengthEffect::Preserves {
                operand_effect
            } else {
                LoopArrayLengthEffect::AsyncMicrotask
            }
        }
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => {
            first_blocking_loop_effect([walk(left), walk(right)])
        }
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand) => walk(operand),
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => first_blocking_loop_effect([walk(condition), walk(then_expr), walk(else_expr)]),
        Expr::PropertyGet { object, .. } => walk(object),
        Expr::PropertySet { .. } => LoopArrayLengthEffect::DynamicPropertyWrite,
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            first_blocking_loop_effect([walk(object), walk(index)])
        }
        Expr::Uint8ArrayGet { array, index, .. } => {
            first_blocking_loop_effect([walk(array), walk(index)])
        }
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            ..
        } => first_blocking_loop_effect([walk(array), walk(index), walk(value)]),
        Expr::BufferIndexGet { buffer, index, .. } => {
            first_blocking_loop_effect([walk(buffer), walk(index)])
        }
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            ..
        } => first_blocking_loop_effect([walk(buffer), walk(index), walk(value)]),
        Expr::MathImul(a, b) | Expr::MathPow(a, b) => {
            first_blocking_loop_effect([walk(a), walk(b)])
        }
        Expr::MathMin(elems) | Expr::MathMax(elems) => {
            first_blocking_loop_effect(elems.iter().map(walk))
        }
        Expr::MathAbs(a)
        | Expr::MathSqrt(a)
        | Expr::MathFloor(a)
        | Expr::MathCeil(a)
        | Expr::MathRound(a)
        | Expr::MathTrunc(a)
        | Expr::MathSign(a)
        | Expr::MathF16round(a) => walk(a),
        Expr::Array(elements, _) => first_blocking_loop_effect(elements.iter().map(|expr| {
            if expr_may_resolve_to_guarded_array_alias(ctx, arr_id, expr, &aliases.ids) {
                LoopArrayLengthEffect::AggregateAliasEscape
            } else {
                walk(expr)
            }
        })),
        Expr::ArraySpread(elements) => {
            first_blocking_loop_effect(elements.iter().map(|el| match el {
                ArrayElement::Expr(e) => {
                    if expr_may_resolve_to_guarded_array_alias(ctx, arr_id, e, &aliases.ids) {
                        LoopArrayLengthEffect::AggregateAliasEscape
                    } else {
                        walk(e)
                    }
                }
                ArrayElement::Spread(e) => walk(e),
                ArrayElement::Hole => LoopArrayLengthEffect::Preserves,
            }))
        }
        Expr::Object(fields) => first_blocking_loop_effect(fields.iter().map(|(_, value)| {
            if expr_may_resolve_to_guarded_array_alias(ctx, arr_id, value, &aliases.ids) {
                LoopArrayLengthEffect::AggregateAliasEscape
            } else {
                walk(value)
            }
        })),
        Expr::LocalGet(_)
        | Expr::GlobalGet(_)
        | Expr::FuncRef(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::String(_)
        | Expr::WtfString(_) => LoopArrayLengthEffect::Preserves,
        _ => LoopArrayLengthEffect::UnsupportedExpression,
    }
}
