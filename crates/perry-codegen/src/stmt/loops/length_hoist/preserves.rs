//! Whether a statement or expression leaves the walked Array's length unchanged.

use super::*;

pub(super) fn stmt_preserves_array_length(
    ctx: &crate::expr::FnCtx<'_>,
    s: &perry_hir::Stmt,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> bool {
    use perry_hir::Stmt;
    // A declaration of the walked Array's local or of the bounded index in
    // the loop rebinds it, as an assignment would.
    if perry_hir::walker::stmt_writes_local_itself(s, arr_id)
        || perry_hir::walker::stmt_writes_local_itself(s, bounded_idx_id)
    {
        return false;
    }
    match s {
        Stmt::Expr(e) | Stmt::Throw(e) => {
            expr_preserves_array_length(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }
        Stmt::Return(opt, _) => opt.as_ref().is_none_or(|e| {
            expr_preserves_array_length(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::Let { init, .. } => init.as_ref().is_none_or(|e| {
            expr_preserves_array_length(ctx, e, arr_id, bounded_idx_id, has_strict_bound, aliases)
        }),
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_preserves_array_length(
                ctx,
                condition,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ) && then_branch.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && else_branch.as_ref().is_none_or(|b| {
                b.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            expr_preserves_array_length(
                ctx,
                condition,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ) && body.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            })
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_ref().is_none_or(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && condition.as_ref().is_none_or(|e| {
                expr_preserves_array_length(
                    ctx,
                    e,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && update.as_ref().is_none_or(|e| {
                expr_preserves_array_length(
                    ctx,
                    e,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && body.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            })
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            body.iter().all(|s| {
                stmt_preserves_array_length(
                    ctx,
                    s,
                    arr_id,
                    bounded_idx_id,
                    has_strict_bound,
                    aliases,
                )
            }) && catch.as_ref().is_none_or(|c| {
                c.body.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            }) && finally.as_ref().is_none_or(|b| {
                b.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_preserves_array_length(
                ctx,
                discriminant,
                arr_id,
                bounded_idx_id,
                has_strict_bound,
                aliases,
            ) && cases.iter().all(|c| {
                c.test.as_ref().is_none_or(|e| {
                    expr_preserves_array_length(
                        ctx,
                        e,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                }) && c.body.iter().all(|s| {
                    stmt_preserves_array_length(
                        ctx,
                        s,
                        arr_id,
                        bounded_idx_id,
                        has_strict_bound,
                        aliases,
                    )
                })
            })
        }
        Stmt::Labeled { body, .. } => stmt_preserves_array_length(
            ctx,
            body.as_ref(),
            arr_id,
            bounded_idx_id,
            has_strict_bound,
            aliases,
        ),
        Stmt::Break | Stmt::Continue | Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => true,
        // Clearing box cells mutates no array.
        Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => true,
    }
}

pub(super) fn is_static_buffer_receiver(
    ctx: &crate::expr::FnCtx<'_>,
    object: &perry_hir::Expr,
) -> bool {
    matches!(
        crate::type_analysis::static_type_of(ctx, object),
        Some(perry_hir::types::Type::Named(name)) if name == "Buffer"
    )
}

pub(super) fn is_buffer_numeric_read_method(method: &str) -> bool {
    matches!(
        method,
        "readUInt8"
            | "readUint8"
            | "readInt8"
            | "readUInt16BE"
            | "readUint16BE"
            | "readUInt16LE"
            | "readUint16LE"
            | "readInt16BE"
            | "readInt16LE"
            | "readUInt32BE"
            | "readUint32BE"
            | "readUInt32LE"
            | "readUint32LE"
            | "readInt32BE"
            | "readInt32LE"
            | "readFloatBE"
            | "readFloatLE"
            | "readDoubleBE"
            | "readDoubleLE"
    )
}

pub(super) fn expr_preserves_array_length(
    ctx: &crate::expr::FnCtx<'_>,
    e: &perry_hir::Expr,
    arr_id: u32,
    bounded_idx_id: u32,
    has_strict_bound: bool,
    aliases: &named_len::Names,
) -> bool {
    use perry_hir::{ArrayElement, Expr};
    let walk = |sub: &Expr| {
        expr_preserves_array_length(ctx, sub, arr_id, bounded_idx_id, has_strict_bound, aliases)
    };
    // A site that may run program code is a call (`crate::quiet`): the
    // code it runs is not this loop's, and may change any length.
    if aliases.quiet && !crate::quiet::site(ctx, e) {
        return false;
    }
    match e {
        Expr::ArrayPush {
            array_id, value, ..
        } => !aliases.local_may_be(ctx, arr_id, *array_id) && walk(value),
        Expr::ArrayPop(id) | Expr::ArrayShift(id) => !aliases.local_may_be(ctx, arr_id, *id),
        Expr::ArraySplice {
            array_id,
            start,
            delete_count,
            items,
        } => {
            !aliases.local_may_be(ctx, arr_id, *array_id)
                && walk(start)
                && delete_count.as_ref().is_none_or(|e| walk(e))
                && items.iter().all(&walk)
        }
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => {
            // `arr[bounded_i] = expr` is the only IndexSet on `arr`
            // we accept, and only under a strict `i < arr.length`
            // guard. With `i <= arr.length`, `i == length` can extend
            // the array and invalidate a hoisted length.
            if let Expr::LocalGet(id) = object.as_ref() {
                if aliases.local_may_be(ctx, arr_id, *id) {
                    if has_strict_bound {
                        if let Expr::LocalGet(idx_id) = index.as_ref() {
                            if *idx_id == bounded_idx_id {
                                return walk(value);
                            }
                        }
                    }
                    return false;
                }
            }
            !aliases.store_may_reach(ctx, arr_id, object)
                && walk(object)
                && walk(index)
                && walk(value)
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
                if target_is_arr && receiver_is_arr && has_strict_bound {
                    if let Expr::LocalGet(idx_id) = key.as_ref() {
                        if *idx_id == bounded_idx_id {
                            return walk(value);
                        }
                    }
                }
                return false;
            }
            !aliases.store_may_reach(ctx, arr_id, target)
                && !aliases.store_may_reach(ctx, arr_id, receiver)
                && walk(target)
                && walk(key)
                && walk(value)
                && walk(receiver)
        }
        // Reassigning the bounded index would invalidate the bound.
        // Reassigning the array variable would also invalidate (we'd
        // be tracking the wrong array).
        Expr::LocalSet(_, value) => {
            !perry_hir::walker::expr_writes_local_itself(e, arr_id)
                && !perry_hir::walker::expr_writes_local_itself(e, bounded_idx_id)
                && walk(value)
        }
        // Mutating either the array binding or the bounded index invalidates
        // the loop-local inbounds proof. The normal `for` update expression is
        // outside the body and is checked separately before facts are emitted.
        Expr::Update { .. } => {
            !perry_hir::walker::expr_writes_local_itself(e, arr_id)
                && !perry_hir::walker::expr_writes_local_itself(e, bounded_idx_id)
        }
        // Calls are dynamic boundaries until an effect summary proves the
        // callee cannot mutate or expose the guarded array. Accepting
        // `mutate([arr])`, `mutate({ arr })`, or a closure captured from an
        // outer scope would make the cached length and bounded-index facts
        // unsound.
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                // Only a PROVEN reader runs no program code (see above).
                if (is_buffer_numeric_read_method(property) || property == "equals")
                    && is_static_buffer_receiver(ctx, object)
                    && crate::builtin_proto::native_member_proven(ctx, callee)
                {
                    return walk(object) && args.iter().all(&walk);
                }
            }
            false
        }
        // The Error-family construction nodes allocate an error object and
        // store their own message; none of them can reach an unrelated local
        // array, so they preserve `arr.length`. Together with the `Stmt::Throw`
        // admission above this is what keeps `if (bad) throw new Error(…)` —
        // the #9151 shape — on the packed fast path.
        //
        // Identity is not in question at this layer: HIR emits these nodes only
        // for the INTRINSIC constructor (`lower_new` gates them on
        // `!shadowed_by_user_binding`). A user `class Error { … }`, or any other
        // shadowing binding, lowers to `Expr::New`/`NewDynamic` instead and is
        // still rejected by the fallback below — checking the NAME here would be
        // a wrong-answer bug rather than a missed optimisation. The message and
        // options operands are arbitrary expressions and are still walked.
        Expr::ErrorNew(message, _) => message.as_ref().is_none_or(|m| walk(m)),
        Expr::TypeErrorNew(message, _)
        | Expr::RangeErrorNew(message, _)
        | Expr::ReferenceErrorNew(message, _)
        | Expr::SyntaxErrorNew(message, _) => walk(message),
        Expr::ErrorNewWithCause { message, cause, .. } => walk(message) && walk(cause),
        Expr::ErrorNewWithOptions {
            message, options, ..
        } => walk(message) && walk(options),
        Expr::NativeMethodCall { .. } | Expr::CallSpread { .. } => false,
        Expr::Closure { .. } => false,
        Expr::Binary { left, right, .. }
        | Expr::Compare { left, right, .. }
        | Expr::Logical { left, right, .. } => walk(left) && walk(right),
        Expr::Unary { operand, .. }
        | Expr::Void(operand)
        | Expr::TypeOf(operand)
        | Expr::Delete(operand)
        | Expr::StringCoerce(operand)
        | Expr::TemplateStringCoerce(operand)
        | Expr::ObjectCoerce(operand)
        | Expr::BooleanCoerce(operand)
        | Expr::NumberCoerce(operand) => walk(operand),
        // Await can resume after user code/microtasks have run, so it cannot
        // preserve cached array length or bounded-index facts without a future
        // effect summary for the awaited value.
        Expr::Await(_, _) => false,
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => walk(condition) && walk(then_expr) && walk(else_expr),
        Expr::PropertyGet { object, .. } => walk(object),
        // A property write can be `arr.length = ...`, can hit a setter, or can
        // otherwise run dynamic object semantics. Keep length hoisting behind a
        // future effect summary instead of assuming writes preserve the guarded
        // array length.
        Expr::PropertySet { .. } => false,
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            walk(object) && walk(index)
        }
        // Buffer / Uint8Array reads + writes preserve the underlying array
        // length — Buffer.alloc allocates a fixed-capacity blob, and the
        // GEP-based fast path (`Expr::Uint8ArrayGet`/`Set`,
        // `Expr::BufferIndexGet`/`Set`) doesn't extend it. Without these
        // arms the default `_ => false` arm rejects bodies that touch
        // a Buffer, blocking the `i < dst.length` peephole on
        // `for (let i = 0; i < dst.length; i++) dst[i]` patterns —
        // image_convolution's FNV-1a checksum loop is the canonical
        // example, ~24M iterations through `fcmp olt double` instead of
        // `icmp slt i32`.
        Expr::Uint8ArrayGet { array, index, .. } => walk(array) && walk(index),
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            ..
        } => walk(array) && walk(index) && walk(value),
        Expr::BufferIndexGet { buffer, index, .. } => walk(buffer) && walk(index),
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            ..
        } => walk(buffer) && walk(index) && walk(value),
        // Pure arithmetic intrinsics — `Math.imul(a, b)` lowers to
        // `Expr::MathImul`, `Math.abs/sqrt/pow/floor/ceil/round` etc. all
        // bottom out as numeric ops with no side effects on the bounded
        // array. image_conv's FNV-1a body uses Math.imul and was rejecting
        // the peephole until this arm landed.
        Expr::MathImul(a, b) | Expr::MathPow(a, b) => walk(a) && walk(b),
        Expr::MathMin(elems) | Expr::MathMax(elems) => elems.iter().all(&walk),
        Expr::MathAbs(a)
        | Expr::MathSqrt(a)
        | Expr::MathFloor(a)
        | Expr::MathCeil(a)
        | Expr::MathRound(a)
        | Expr::MathTrunc(a)
        | Expr::MathSign(a)
        | Expr::MathF16round(a) => walk(a),
        Expr::Array(elements, _) => elements.iter().all(|expr| {
            !expr_may_resolve_to_guarded_array_alias(ctx, arr_id, expr, &aliases.ids) && walk(expr)
        }),
        Expr::ArraySpread(elements) => elements.iter().all(|el| match el {
            ArrayElement::Expr(e) => {
                !expr_may_resolve_to_guarded_array_alias(ctx, arr_id, e, &aliases.ids) && walk(e)
            }
            ArrayElement::Spread(e) => walk(e),
            ArrayElement::Hole => true,
        }),
        Expr::Object(fields) => fields.iter().all(|(_, v)| {
            !expr_may_resolve_to_guarded_array_alias(ctx, arr_id, v, &aliases.ids) && walk(v)
        }),
        Expr::LocalGet(_)
        | Expr::GlobalGet(_)
        | Expr::FuncRef(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::String(_)
        | Expr::WtfString(_) => true,
        // Default: conservative reject for HIR variants we haven't
        // analyzed. Better to lose the optimization than to silently
        // hoist past a body that mutates the array.
        _ => false,
    }
}
