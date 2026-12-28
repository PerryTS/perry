//! The `ast::Expr::OptChain` arm of `lower_expr_impl`, extracted to a helper.
//! Side-effecting optional-chain bases use lexical expression temporaries.

use super::*;
use crate::types::LocalId;
use anyhow::Result;
use swc_ecma_ast as ast;

/// Whether `expr` is (or transparently wraps) an optional chain.
///
/// The call arm below has one branch that may only run for a receiver an
/// upstream optional chain produced, because it reads that receiver's lowered
/// `Expr::Conditional` as a short-circuit test. Lowered shape cannot answer
/// "did a `?.` build this?" — a user's own ternary is the same shape — so the
/// question is asked of the AST, before lowering erases the distinction.
/// Parens and the erased TS wrappers are transparent: `(a?.b)?.c()` and
/// `(a?.b as T)?.c()` are still chains.
fn receiver_is_optional_chain(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::OptChain(_) => true,
        ast::Expr::Paren(paren) => receiver_is_optional_chain(&paren.expr),
        ast::Expr::TsAs(inner) => receiver_is_optional_chain(&inner.expr),
        ast::Expr::TsNonNull(inner) => receiver_is_optional_chain(&inner.expr),
        ast::Expr::TsSatisfies(inner) => receiver_is_optional_chain(&inner.expr),
        ast::Expr::TsTypeAssertion(inner) => receiver_is_optional_chain(&inner.expr),
        ast::Expr::TsConstAssertion(inner) => receiver_is_optional_chain(&inner.expr),
        _ => false,
    }
}

// Keep captures outside the conditional so both its guard and continuation
// read the same value. Peel upstream captures before composing another link;
// its conditional must remain visible to the existing short-circuit lowering.
fn capture_base(
    ctx: &mut LoweringContext,
    mut value: Expr,
    bindings: &mut Vec<(LocalId, Expr)>,
    preserve_chain_conditional: bool,
) -> Expr {
    while let Expr::ScopedTemp {
        id,
        value: init,
        body,
    } = value
    {
        bindings.push((id, *init));
        value = *body;
    }
    let repeatable = matches!(
        value,
        Expr::LocalGet(_)
            | Expr::GlobalGet(_)
            | Expr::This
            | Expr::Undefined
            | Expr::Null
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::String(_)
            | Expr::Bool(_)
            | Expr::FuncRef(_)
            | Expr::ClassRef(_)
            | Expr::NativeModuleRef(_)
    );
    if repeatable || (preserve_chain_conditional && matches!(value, Expr::Conditional { .. })) {
        value
    } else {
        let id = ctx.fresh_local();
        bindings.push((id, value));
        Expr::LocalGet(id)
    }
}

/// One step of an optional chain's lowered short-circuit spine.
enum SpineFrame {
    /// A `?.` guard: `condition ? then_expr : <rest of the spine>`, at its offset.
    Guard(Box<Expr>, Box<Expr>, u32),
    /// A temporary the chain bound for the rest of the spine (a link's
    /// receiver, evaluated once inside the upstream guard).
    Temp(LocalId, Box<Expr>),
}

/// Split the lowered value of an optional chain into its short-circuit frames
/// (outermost first) and the live expression at the end of the spine.
///
/// Only called on a value the AST says an optional chain produced
/// (`receiver_is_optional_chain`). Each `?.` link lowers to a Conditional whose
/// then-branch is the short-circuit result `undefined` and whose else-branch
/// continues the chain (possibly through a temporary binding that link's
/// receiver), so a chain of several links is a spine of such frames. A user's
/// own ternary cannot sit on that spine: it is only part of a chain inside
/// parentheses, which end the chain.
fn split_short_circuit_spine(mut value: Expr) -> (Expr, Vec<SpineFrame>) {
    let mut frames = Vec::new();
    loop {
        match value {
            Expr::Conditional {
                condition,
                then_expr,
                else_expr,
                byte_offset,
            } if frames.is_empty() || matches!(*then_expr, Expr::Undefined) => {
                frames.push(SpineFrame::Guard(condition, then_expr, byte_offset));
                value = *else_expr;
            }
            Expr::ScopedTemp {
                id,
                value: init,
                body,
            } if !frames.is_empty() => {
                frames.push(SpineFrame::Temp(id, init));
                value = *body;
            }
            live => return (live, frames),
        }
    }
}

/// Re-wrap `live` in the frames [`split_short_circuit_spine`] removed.
fn rebuild_short_circuit_spine(frames: Vec<SpineFrame>, live: Expr) -> Expr {
    frames
        .into_iter()
        .rev()
        .fold(live, |live, frame| match frame {
            SpineFrame::Guard(condition, then_expr, byte_offset) => Expr::Conditional {
                byte_offset,
                condition,
                then_expr,
                else_expr: Box::new(live),
            },
            SpineFrame::Temp(id, value) => Expr::ScopedTemp {
                id,
                value,
                body: Box::new(live),
            },
        })
}

/// `delete o?.a.b`: delete the member at the live end of the chain. A chain
/// that stopped has nothing to delete, and the operator gives `true`.
pub(crate) fn lower_optional_delete(
    ctx: &mut LoweringContext,
    chain: &ast::OptChainExpr,
) -> Result<Expr> {
    let mut value = lower_opt_chain_expr(ctx, chain)?;
    let mut bindings = Vec::new();
    while let Expr::ScopedTemp { id, value: v, body } = value {
        bindings.push((id, *v));
        value = *body;
    }
    let (live, mut frames) = split_short_circuit_spine(value);
    for frame in &mut frames {
        if let SpineFrame::Guard(_, stopped, _) = frame {
            **stopped = Expr::Bool(true);
        }
    }
    let deleted = rebuild_short_circuit_spine(frames, Expr::Delete(Box::new(live)));
    Ok(bind_bases(deleted, bindings))
}

fn bind_bases(mut body: Expr, bindings: Vec<(LocalId, Expr)>) -> Expr {
    for (id, value) in bindings.into_iter().rev() {
        body = Expr::ScopedTemp {
            id,
            value: Box::new(value),
            body: Box::new(body),
        };
    }
    body
}

pub(crate) fn lower_opt_chain_expr(
    ctx: &mut LoweringContext,
    opt_chain: &ast::OptChainExpr,
) -> Result<Expr> {
    // Optional chaining: obj?.prop or obj?.[index] or obj?.method()
    // Convert to: obj == null ? undefined : obj.prop
    match &*opt_chain.base {
        ast::OptChainBase::Member(member) => {
            // #6719: `Symbol?.iterator` (and `Symbol?.["iterator"]` /
            // `Symbol?.[name]`) must resolve the well-known symbol, exactly like
            // the non-optional `Symbol.iterator` / `Symbol["iterator"]` (#6676)
            // forms — the dot/bracket folds live in `lower_member_inner`, which
            // this optional-chain arm never reaches, so without this a
            // well-known symbol read via `?.` fell through to a generic property
            // get on the `Symbol` constructor and returned `undefined` (a class
            // keyed with `[Symbol?.iterator]` was then not iterable). `Symbol` is
            // a non-nullish global, so `Symbol?.iterator === Symbol.iterator` and
            // the `?.` short-circuit is dead — the resolver returns the fold
            // directly.
            if let Some(folded) = expr_member::try_fold_symbol_well_known_member(
                ctx,
                member.obj.as_ref(),
                &member.prop,
            )? {
                return Ok(folded);
            }
            // obj?.prop -> obj == null ? undefined : obj.prop
            let mut bindings = Vec::new();
            let base = lower_expr(ctx, &member.obj)?;
            let obj_expr = capture_base(
                ctx,
                base,
                &mut bindings,
                !opt_chain.optional && receiver_is_optional_chain(&member.obj),
            );
            // A non-optional link after an upstream optional chain
            // (`o.m?.(x).length`, `a?.b.c`) continues INSIDE that chain's
            // live branch: the upstream value is evaluated once, and its
            // short-circuit skips the rest (#11910 — guarding the whole
            // upstream Conditional again evaluated it twice, calling `o.m`
            // twice).
            //
            // An upstream chain of several `?.` links lowers to NESTED guards
            // (`o?.s?.x()` is `o == null ? undefined : (o.s == null ?
            // undefined : o.s.x())`), so the live branch is the end of the
            // whole short-circuit spine, not the outer guard's else branch:
            // continuing `.y` on the inner guard read `.y` of its
            // `undefined` short-circuit result and threw.
            let (obj_expr, upstream) =
                if !opt_chain.optional && receiver_is_optional_chain(&member.obj) {
                    match split_short_circuit_spine(obj_expr) {
                        (live, frames) if !frames.is_empty() => (live, Some(frames)),
                        (live, _) => (live, None),
                    }
                } else {
                    (obj_expr, None)
                };
            // A call continued by this link is bound once (the codegen reads
            // an optional method call's method once only in this form).
            let (obj_expr, call_temp) = match obj_expr {
                call @ (Expr::Call { .. } | Expr::RegionCall { .. }) if upstream.is_some() => {
                    let id = ctx.fresh_local();
                    (Expr::LocalGet(id), Some((id, call)))
                }
                other => (other, None),
            };

            // Get the property access
            let prop_expr = match &member.prop {
                ast::MemberProp::Ident(ident) => {
                    let prop_name = ident.sym.to_string();
                    // RegExp exec/match `.index` / `.groups` / `.input`
                    // are real own properties on the result array
                    // (regex.rs), so they resolve as a generic
                    // PropertyGet — no thread-local fold. This keeps a
                    // stored result correct after an intervening match
                    // on another regex.
                    Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: crate::lower::member_token(member),
                        object: Box::new(obj_expr.clone()),
                        property: prop_name,
                    }
                }
                ast::MemberProp::Computed(comp) => {
                    let index = lower_expr(ctx, &comp.expr)?;
                    Expr::IndexGet {
                        element_offset: member.span.lo.0,
                        byte_offset: crate::lower::member_token(member),
                        byte_end: 0,
                        object: Box::new(obj_expr.clone()),
                        index: Box::new(index),
                    }
                }
                ast::MemberProp::PrivateName(private) => {
                    let private_name = format!("#{}", private.name);
                    let object = expr_member::wrap_private_guard(
                        ctx,
                        Box::new(obj_expr.clone()),
                        &private_name,
                        expr_member::PRIV_OP_READ,
                    );
                    let property = expr_member::private_storage_property(ctx, &private_name);
                    Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: crate::lower::member_token(member),
                        object,
                        property,
                    }
                }
            };

            // Issue #388: optional chaining short-circuits on
            // null OR undefined per spec. Use `LooseEq` so the
            // comparison `obj == null` matches both — strict
            // `===` only matches null, leaving undefined to
            // fall through and dereference (returning
            // `[object Object]` for Map.get's missing value).
            if let Some(frames) = upstream {
                // The link itself is not optional: a nullish upstream value
                // throws from the property read, as in node.
                let live = match call_temp {
                    Some((id, call)) => Expr::ScopedTemp {
                        id,
                        value: Box::new(call),
                        body: Box::new(prop_expr),
                    },
                    None => prop_expr,
                };
                return Ok(bind_bases(
                    rebuild_short_circuit_spine(frames, live),
                    bindings,
                ));
            }
            Ok(bind_bases(
                Expr::Conditional {
                    byte_offset: opt_chain.span.lo.0,
                    condition: Box::new(Expr::Compare {
                        byte_offset: opt_chain.span.lo.0,
                        op: CompareOp::LooseEq,
                        left: Box::new(obj_expr),
                        right: Box::new(Expr::Null),
                    }),
                    then_expr: Box::new(Expr::Undefined),
                    else_expr: Box::new(prop_expr),
                },
                bindings,
            ))
        }
        ast::OptChainBase::Call(call) => {
            // OptChain(Call) is `<expr>?.(args)` — the `?.` is between the
            // callee and the call parens (e.g. `obj.method?.(args)`), NOT
            // `obj?.method(args)` (which SWC parses as Call(OptChain(Member))
            // and is handled via the regular Call lowering path).
            //
            // So the short-circuit must check the *function value* (the
            // callee), not the receiver (#830).
            let callee = &call.callee;
            if let ast::Expr::SuperProp(super_prop) =
                crate::lower::expr_member::unwrap_transparent(callee)
            {
                return lower_super_optional_call(ctx, super_prop, call, opt_chain.span.lo.0);
            }

            // Parentheses and the TS-only wrappers keep the callee's Reference
            // (ECMA-262 13.2.9.2), so `(o.m as F)?.(x)` binds `this` = `o`.
            let callee = expr_call::unwrap_call_callee_ts_wrappers(callee);
            if let ast::Expr::Member(member) = callee {
                let at = opt_chain.span.lo.0;
                if let Some(e) = lower_private_accessor_optional_call(ctx, member, call, at)? {
                    return Ok(e);
                }
            }

            // Check for spread arguments
            let has_spread = call.args.iter().any(|arg| arg.spread.is_some());

            let args = call
                .args
                .iter()
                .map(|arg| lower_expr(ctx, &arg.expr))
                .collect::<Result<Vec<_>>>()?;

            // Lower callee as plain MemberExpr, unwrapping inner OptChain.
            // SWC may wrap the callee member access in an OptChain too.
            // We must NOT re-lower via lower_expr which would nest Conditionals.
            //
            // `callee_from_chain` records the `foo?.bar?.(args)` shape: the
            // callee is itself an optional chain, so `check_expr` is the
            // *receiver* (`foo`) rather than the function value. In that
            // case the receiver short-circuit alone is not enough — the
            // function value (`foo.bar`) must ALSO be null-checked before
            // the call, or an `undefined` property is invoked and throws
            // "X is not a function" (issue #4699: zod `safeParse`'s
            // `iss.inst?._zod.def?.error?.(iss)` error-map probe).
            let mut bindings = Vec::new();
            let mut callee_from_chain = false;
            // True when the CALLEE's member access itself is optional
            // (`recv?.method(args)` — the `?.` before the method name),
            // as opposed to `callee_from_chain` which tracks the optional
            // CALL token (`recv.method?.(args)`). Needed for the
            // inner-Conditional nesting path below: when the receiver is
            // produced by an upstream optional chain (`a?.b?.method(args)`)
            // its lowered form is itself a Conditional, so the standard
            // receiver null-guard (built on the non-Conditional path) is
            // skipped — leaving `(a.b).method(args)` to dereference an
            // `undefined` receiver and throw "reading 'method'" instead of
            // short-circuiting (the `a?.b?.some(...)` wall). This flag lets
            // the nesting branch re-add that receiver guard.
            let mut opt_member_chain = false;
            // The computed key of an optional call's callee (`o[k()]?.(args)`)
            // when evaluating it twice is observable: the member appears in
            // the function-value guard and in the call, the key runs once,
            // inside the receiver's own `?.` guard.
            let mut key_bindings = Vec::new();
            // True when the RECEIVER is itself an optional chain, so its
            // lowered `Expr::Conditional` really is a short-circuit and may be
            // destructured as one. See `receiver_is_optional_chain`.
            let receiver_is_chain;
            let (check_expr, callee_expr) = {
                let mut lower_member_flat = |member: &ast::MemberExpr| -> Result<(Expr, Expr)> {
                    let base = lower_expr(ctx, &member.obj)?;
                    let obj = capture_base(
                        ctx,
                        base,
                        &mut bindings,
                        receiver_is_optional_chain(&member.obj),
                    );
                    if let Some(prop) = expr_call::written_node_member_callee(ctx, member)? {
                        return Ok((obj, prop));
                    }
                    let prop = match &member.prop {
                        ast::MemberProp::Ident(id) => Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: crate::lower::member_token(member),
                            object: Box::new(obj.clone()),
                            property: id.sym.to_string(),
                        },
                        ast::MemberProp::Computed(c) => {
                            let mut idx = lower_expr(ctx, &c.expr)?;
                            if opt_chain.optional && !matches!(idx, Expr::WellKnownSymbol(_)) {
                                idx = capture_base(ctx, idx, &mut key_bindings, false);
                            }
                            Expr::IndexGet {
                                element_offset: member.span.lo.0,
                                byte_offset: crate::lower::member_token(member),
                                byte_end: 0,
                                object: Box::new(obj.clone()),
                                index: Box::new(idx),
                            }
                        }
                        ast::MemberProp::PrivateName(private) => {
                            let private_name = format!("#{}", private.name);
                            let guarded = expr_member::wrap_private_guard(
                                ctx,
                                Box::new(obj.clone()),
                                &private_name,
                                expr_member::PRIV_OP_READ,
                            );
                            let property =
                                expr_member::private_storage_property(ctx, &private_name);
                            Expr::PropertyGet {
                                byte_end: 0,
                                byte_offset: crate::lower::member_token(member),
                                object: guarded,
                                property,
                            }
                        }
                    };
                    Ok((obj, prop))
                };
                match callee {
                    // Simple `obj.method?.(args)`: check the function value
                    // (prop), call the function (prop) — codegen still sees
                    // a PropertyGet callee so `this` binds to obj.
                    ast::Expr::Member(m) => {
                        receiver_is_chain = receiver_is_optional_chain(&m.obj);
                        let (_, prop) = lower_member_flat(m)?;
                        (prop.clone(), prop)
                    }
                    ast::Expr::OptChain(inner) => match &*inner.base {
                        // The callee is itself an optional chain. Two
                        // distinct shapes land here, told apart by whether
                        // THIS chain link's call is optional
                        // (`opt_chain.optional`, the `?.(` token):
                        //
                        //  • `foo?.bar?.(args)` (optional call): check the
                        //    receiver (foo) so the inner `?.` short-circuit
                        //    works, AND flag that the function value
                        //    (foo.bar) needs its own null-check before the
                        //    call (#4699 — an `undefined` property must
                        //    short-circuit, not throw "X is not a function").
                        //
                        //  • `foo?.bar(args)` (non-optional call, only the
                        //    member is optional): this is an ordinary method
                        //    call guarded by the receiver. It must NOT get a
                        //    function-value guard: a missing method throws
                        //    (`s?.nope()`), it does not short-circuit. Leaving
                        //    `callee_from_chain` false yields the plain
                        //    `recv == null ? undefined : recv.method(args)`,
                        //    and codegen binds `this` from the PropertyGet
                        //    callee + dispatches the builtin normally.
                        ast::OptChainBase::Member(m) => {
                            callee_from_chain = opt_chain.optional;
                            // `inner.optional` is the `?.` on the method
                            // member itself (`recv?.method`). Capture it so
                            // the inner-Conditional nesting path can guard
                            // the receiver when it is `undefined`.
                            opt_member_chain = inner.optional;
                            receiver_is_chain = receiver_is_optional_chain(&m.obj);
                            lower_member_flat(m)?
                        }
                        _ => {
                            receiver_is_chain = true;
                            let base = lower_expr(ctx, callee)?;
                            let ce = capture_base(
                                ctx,
                                base,
                                &mut bindings,
                                receiver_is_optional_chain(callee),
                            );
                            (ce.clone(), ce)
                        }
                    },
                    _ => {
                        receiver_is_chain = receiver_is_optional_chain(callee);
                        let base = lower_expr(ctx, callee)?;
                        let ce = capture_base(
                            ctx,
                            base,
                            &mut bindings,
                            receiver_is_optional_chain(callee),
                        );
                        (ce.clone(), ce)
                    }
                }
            };

            // Destructure ONLY a Conditional that an upstream OPTIONAL CHAIN
            // produced (`a?.b?.method(args)`) — never a Conditional the user
            // wrote. A ternary receiver lowers to exactly the same `Expr::
            // Conditional` shape, and this branch reads its condition and
            // then-branch as if they were a short-circuit test: `(c ? o :
            // undefined)?.write(x)` became `c ? o : undefined.write(x)` —
            // returning the receiver when `c` held, and throwing "Cannot read
            // properties of undefined" when it did not, where node returns
            // `undefined`. The question the branch needs answered is where the
            // Conditional CAME FROM, which only the AST can say, so ask it
            // there rather than inferring it from the lowered shape.
            if receiver_is_chain {
                // If check_expr is already a Conditional from an inner optional chain,
                // nest the outer call inside its else branch instead of creating another Conditional.
                // This avoids duplicating side-effecting expressions (like ArrayShift/ArrayPop).
                if let Expr::Conditional { .. } = check_expr {
                    // The receiver is the live end of the upstream chain's
                    // whole short-circuit spine (several `?.` links nest
                    // their guards), not just the outer guard's else branch.
                    let (inner_else, mut upstream_frames) = split_short_circuit_spine(check_expr);
                    let SpineFrame::Guard(inner_cond, inner_then, inner_offset) =
                        upstream_frames.remove(0)
                    else {
                        unreachable!("a Conditional spine starts with its guard");
                    };
                    let inner_else = Box::new(inner_else);
                    // Evaluate the live continuation once, inside the upstream
                    // guard. Hoisting it outside would run getters/calls on
                    // the nullish short-circuit path.
                    let mut live_bindings = Vec::new();
                    let inner_else =
                        Box::new(capture_base(ctx, *inner_else, &mut live_bindings, false));
                    // The receiver of the method call is `inner_else` (the
                    // un-short-circuited result of the upstream chain, e.g.
                    // `a.b` for `a?.b?.method(args)`). Keep a copy so an
                    // optional method member (`?.method`) can null-guard it.
                    // Captured whenever the method member is optional and the
                    // receiver is side-effect-free (it appears twice: in the
                    // guard and in the call). Used by BOTH the optional-call
                    // (`?.method?.(args)`) and plain-call (`?.method(args)`)
                    // branches — in the optional-call branch the function-value
                    // nullish guard would otherwise read `(a.b).method` off a
                    // null/undefined `a.b` and throw before short-circuiting.
                    let receiver_for_member_guard =
                        if opt_member_chain && opt_call_receiver_repeatable(&inner_else) {
                            Some(inner_else.as_ref().clone())
                        } else {
                            None
                        };
                    // Build the callee with inner_else as the object (not the full Conditional)
                    let mut fixed_callee = callee_expr;
                    if let Some(object) = member_object(&mut fixed_callee) {
                        *object = inner_else;
                    }
                    let call_at = optional_call_at(&fixed_callee, opt_chain.span.lo.0);
                    let outer_call = if has_spread {
                        spread_call(fixed_callee.clone(), &call.args, args, call_at)
                    } else {
                        Expr::Call {
                            byte_end: 0,
                            callee: Box::new(fixed_callee.clone()),
                            args,
                            type_args: Vec::new(),
                            byte_offset: call_at,
                            callee_text: None,
                        }
                    };
                    // For `foo?.bar?.(args)` the function value (`bar` on the
                    // un-short-circuited receiver) must itself be null-checked
                    // before calling — otherwise an `undefined` property is
                    // invoked and throws "X is not a function" (#4699).
                    let else_expr: Box<Expr> = if callee_from_chain {
                        let guarded_call = guard_function_value(
                            ctx,
                            fixed_callee,
                            outer_call,
                            opt_chain.span.lo.0,
                        );
                        let guarded_call = bind_bases(guarded_call, key_bindings);
                        // `a?.b?.method?.(args)` — the function-value guard above
                        // reads `(a.b).method`, which THROWS when the upstream
                        // `a.b` is null/undefined (it lowered to a Conditional, so
                        // the receiver here is the un-short-circuited `a.b`). Wrap
                        // it in an outer receiver-nullish short-circuit so the
                        // chain returns `undefined` instead of throwing
                        // "Cannot read properties of <nullish> (reading 'method')".
                        match receiver_for_member_guard {
                            Some(recv) => Box::new(Expr::Conditional {
                                byte_offset: opt_chain.span.lo.0,
                                condition: Box::new(Expr::Compare {
                                    byte_offset: opt_chain.span.lo.0,
                                    op: CompareOp::LooseEq,
                                    left: Box::new(recv),
                                    right: Box::new(Expr::Null),
                                }),
                                then_expr: Box::new(Expr::Undefined),
                                else_expr: Box::new(guarded_call),
                            }),
                            None => Box::new(guarded_call),
                        }
                    } else if let Some(recv) = receiver_for_member_guard {
                        // `a?.b?.method(args)` — the method member (`?.method`)
                        // is optional and its receiver (`a.b`) comes from an
                        // upstream optional chain, so it lowered to a Conditional
                        // and this branch lost the per-receiver null-guard that
                        // the non-Conditional path applies. Re-add it: if the
                        // RECEIVER is nullish, short-circuit to undefined instead
                        // of reading `.method` off `undefined` and throwing
                        // "Cannot read properties of undefined (reading 'method')"
                        // (the `a?.b?.some(...)` wall). The guard tests the
                        // receiver value directly — NOT the function value
                        // `(a.b).method`, which would itself throw while reading
                        // `.method` off the `undefined` receiver during guard
                        // evaluation. The receiver appears twice (guard + call),
                        // so this is only reached when it is side-effect-free
                        // (`receiver_for_member_guard` is None otherwise).
                        let guard_cond = Expr::Compare {
                            byte_offset: opt_chain.span.lo.0,
                            op: CompareOp::LooseEq,
                            left: Box::new(recv),
                            right: Box::new(Expr::Null),
                        };
                        Box::new(Expr::Conditional {
                            byte_offset: opt_chain.span.lo.0,
                            condition: Box::new(guard_cond),
                            then_expr: Box::new(Expr::Undefined),
                            else_expr: Box::new(outer_call),
                        })
                    } else {
                        Box::new(outer_call)
                    };
                    return Ok(bind_bases(
                        Expr::Conditional {
                            byte_offset: inner_offset,
                            condition: inner_cond,
                            then_expr: inner_then,
                            else_expr: Box::new(rebuild_short_circuit_spine(
                                upstream_frames,
                                bind_bases(*else_expr, live_bindings),
                            )),
                        },
                        bindings,
                    ));
                }
            }

            // Keep the function value for the `foo?.bar?.(args)` guard
            // (see callee_from_chain) before it is moved into the call.
            let func_value_for_guard = if callee_from_chain {
                Some(callee_expr.clone())
            } else {
                None
            };

            // Build the call expression
            let call_at = optional_call_at(&callee_expr, opt_chain.span.lo.0);
            let call_expr = if has_spread {
                spread_call(callee_expr, &call.args, args, call_at)
            } else {
                // Try to fold known array methods (`.map`/`.filter`/etc.)
                // into their dedicated HIR variants here, since the regular
                // `lower_expr` Call array fast-path is on the AST CallExpr
                // path and never sees the synthetic Expr::Call we build
                // for `obj?.method(args)`.
                try_fold_array_method_call(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(callee_expr),
                    args,
                    type_args: Vec::new(),
                    byte_offset: call_at,
                    callee_text: None,
                })
            };

            // For `foo?.bar?.(args)` the receiver check below guards `foo`,
            // but the function value `foo.bar` must ALSO be null-checked
            // before the call — otherwise an `undefined` property is
            // invoked and throws "X is not a function" (#4699).
            let else_expr: Box<Expr> = match func_value_for_guard {
                Some(func_value) => Box::new(bind_bases(
                    guard_function_value(ctx, func_value, call_expr, opt_chain.span.lo.0),
                    std::mem::take(&mut key_bindings),
                )),
                None => Box::new(call_expr),
            };

            // Issue #388: optional chaining short-circuits on
            // null OR undefined per spec. Use `LooseEq` so the
            // comparison `check_expr == null` matches both —
            // strict `===` only matches null, leaving
            // undefined to fall through and produce
            // `[object Object]` (or worse) when the receiver
            // is `Map.get(missing)` etc.
            //
            // For `obj.method?.(args)` `check_expr` is the function value
            // `obj.method`, for `recv?.method(args)` the receiver.
            let condition = opt_call_func_nullish_guard(check_expr, opt_chain.span.lo.0);
            // The key of `obj[key]?.(args)` runs after `obj` and before both
            // member reads (a `foo?.[key]?.()` key was bound above).
            bindings.append(&mut key_bindings);
            Ok(bind_bases(
                Expr::Conditional {
                    byte_offset: opt_chain.span.lo.0,
                    condition: Box::new(condition),
                    then_expr: Box::new(Expr::Undefined),
                    else_expr,
                },
                bindings,
            ))
        }
    }
}

/// `super.m?.(args)` / `super[k]?.(args)`. The callee is a SuperProperty
/// reference (MakeSuperPropertyReference, 13.3.7.1) whose this value is the
/// current `this`; the optional call (13.3.9.1) gets the member once, yields
/// `undefined` when it is nullish, and otherwise calls it with that this value
/// (EvaluateCall, 13.3.6.2), the receiver the plain `super.m(args)` binds.
/// The call is the intrinsic Call(F, this, args) (`ReflectApply` over the
/// argument list), not a lookup of the member's overridable `.call`.
fn lower_super_optional_call(
    ctx: &mut LoweringContext,
    super_prop: &ast::SuperPropExpr,
    call: &ast::OptCall,
    at: u32,
) -> Result<Expr> {
    let member = crate::lower::expr_misc::lower_super_prop(ctx, super_prop)?;
    call_member_value(ctx, member, Expr::This, call, at, Vec::new())
}

/// `recv.#g?.(args)` of a private accessor, whose getter runs once. `None` for
/// every other callee: reading a field again before the call shows nothing.
fn lower_private_accessor_optional_call(
    ctx: &mut LoweringContext,
    member: &ast::MemberExpr,
    call: &ast::OptCall,
    at: u32,
) -> Result<Option<Expr>> {
    let ast::MemberProp::PrivateName(private) = &member.prop else {
        return Ok(None);
    };
    let name = format!("#{}", private.name);
    if !ctx
        .resolve_private(&name)
        .is_some_and(|(_, _, m)| matches!(m.kind, PrivKind::Get | PrivKind::GetSet))
    {
        return Ok(None);
    }
    let mut bindings = Vec::new();
    let base = lower_expr(ctx, &member.obj)?;
    let this = capture_base(ctx, base, &mut bindings, false);
    let read = Expr::PropertyGet {
        byte_end: 0,
        byte_offset: crate::lower::member_token(member),
        object: expr_member::wrap_private_guard(
            ctx,
            Box::new(this.clone()),
            &name,
            expr_member::PRIV_OP_READ,
        ),
        property: expr_member::private_storage_property(ctx, &name),
    };
    call_member_value(ctx, read, this, call, at, bindings).map(Some)
}

/// `member?.(args)` with `this_arg`: `member` is read once, and called as the
/// value it gave (EvaluateCall, 13.3.6.2). `bindings` come before the read.
fn call_member_value(
    ctx: &mut LoweringContext,
    member: Expr,
    this_arg: Expr,
    call: &ast::OptCall,
    at: u32,
    bindings: Vec<(LocalId, Expr)>,
) -> Result<Expr> {
    let mut elements = Vec::with_capacity(call.args.len());
    for arg in &call.args {
        let value = lower_expr(ctx, &arg.expr)?;
        elements.push(if arg.spread.is_some() {
            ArrayElement::Spread(value)
        } else {
            ArrayElement::Expr(value)
        });
    }
    Ok(call_value(ctx, member, this_arg, elements, at, bindings))
}

/// [`call_member_value`] of evaluated arguments.
fn call_value(
    ctx: &mut LoweringContext,
    member: Expr,
    this_arg: Expr,
    elements: Vec<ArrayElement>,
    at: u32,
    mut bindings: Vec<(LocalId, Expr)>,
) -> Expr {
    let func = capture_base(ctx, member, &mut bindings, false);
    let call_expr = Expr::ReflectApply {
        func: Box::new(func.clone()),
        this_arg: Box::new(this_arg),
        args: Box::new(argument_array(elements)),
    };
    bind_bases(
        Expr::Conditional {
            byte_offset: at,
            condition: Box::new(Expr::Compare {
                byte_offset: at,
                op: CompareOp::LooseEq,
                left: Box::new(func),
                right: Box::new(Expr::Null),
            }),
            then_expr: Box::new(Expr::Undefined),
            else_expr: Box::new(call_expr),
        },
        bindings,
    )
}

/// `func_value == null ? undefined : call`, where `call` calls `func_value`. A
/// private member is read once, because its getter shows a second read.
fn guard_function_value(
    ctx: &mut LoweringContext,
    mut func_value: Expr,
    call: Expr,
    at: u32,
) -> Expr {
    let private_receiver = matches!(&func_value, Expr::PropertyGet { object, .. }
            if matches!(object.as_ref(), Expr::PrivateGuard { .. }))
    .then(|| member_object(&mut func_value).map(|object| (**object).clone()))
    .flatten();
    match (private_receiver, call) {
        (Some(this), Expr::Call { args, .. }) => {
            let elements = args.into_iter().map(ArrayElement::Expr).collect();
            call_value(ctx, func_value, this, elements, at, Vec::new())
        }
        (Some(this), Expr::CallSpread { args, .. }) => {
            call_value(ctx, func_value, this, call_elements(args), at, Vec::new())
        }
        (_, call) => Expr::Conditional {
            byte_offset: at,
            condition: Box::new(opt_call_func_nullish_guard(func_value, at)),
            then_expr: Box::new(Expr::Undefined),
            else_expr: Box::new(call),
        },
    }
}

fn call_elements(args: Vec<CallArg>) -> Vec<ArrayElement> {
    args.into_iter()
        .map(|arg| match arg {
            CallArg::Expr(e) => ArrayElement::Expr(e),
            CallArg::Spread(e) => ArrayElement::Spread(e),
        })
        .collect()
}

/// The object a member read is of, inside the brand check of a private name.
fn member_object(member: &mut Expr) -> Option<&mut Box<Expr>> {
    let mut object = match member {
        Expr::PropertyGet { object, .. } | Expr::IndexGet { object, .. } => object,
        _ => return None,
    };
    while matches!(object.as_ref(), Expr::PrivateGuard { .. }) {
        let Expr::PrivateGuard { object: inner, .. } = &mut **object else {
            unreachable!("matched above");
        };
        object = inner;
    }
    Some(object)
}

/// `callee(...args)` for a chain link whose argument list has a spread.
fn spread_call(callee: Expr, source: &[ast::ExprOrSpread], args: Vec<Expr>, at: u32) -> Expr {
    Expr::CallSpread {
        byte_offset: at,
        byte_end: 0,
        callee: Box::new(callee),
        args: source
            .iter()
            .zip(args)
            .map(|(arg, value)| match arg.spread {
                Some(_) => CallArg::Spread(value),
                None => CallArg::Expr(value),
            })
            .collect(),
        type_args: Vec::new(),
        callee_text: None,
    }
}

/// Where an optional call stands: a method call (`a?.b()`, `a.b?.()`,
/// `a?.[k]()`) at its callee member read's token (the call and that read
/// are two kinds there), any other call at the chain's start.
fn optional_call_at(callee: &Expr, start: u32) -> u32 {
    match callee {
        Expr::PropertyGet { byte_offset, .. } | Expr::IndexGet { byte_offset, .. } => *byte_offset,
        _ => start,
    }
}

/// The optional chain a call's callee parenthesizes, `(o?.m)(x)`, where the
/// chain ends in a member. Parentheses end the chain but keep its Reference
/// (ECMA-262 13.2.9.2, 13.3.9.1). `None` without parentheses around the
/// chain: `o?.m!(x)` is still inside it.
pub(crate) fn parenthesized_chain_member(callee: &ast::Expr) -> Option<&ast::OptChainExpr> {
    let mut parenthesized = false;
    let mut e = callee;
    loop {
        e = match e {
            ast::Expr::Paren(x) => {
                parenthesized = true;
                &x.expr
            }
            ast::Expr::TsAs(x) => &x.expr,
            ast::Expr::TsNonNull(x) => &x.expr,
            ast::Expr::TsSatisfies(x) => &x.expr,
            ast::Expr::TsTypeAssertion(x) => &x.expr,
            ast::Expr::TsConstAssertion(x) => &x.expr,
            ast::Expr::TsInstantiation(x) => &x.expr,
            ast::Expr::OptChain(chain)
                if parenthesized && matches!(&*chain.base, ast::OptChainBase::Member(_)) =>
            {
                return Some(chain);
            }
            _ => return None,
        };
    }
}

/// `(o?.m)(args)`: read the member once, then call it with `this` = the object
/// it was read from (EvaluateCall, 13.3.6.2). A chain that stopped gives
/// `undefined`, and calling that throws after the arguments ran. `None` when
/// the member does not lower to a property read of an object (a builtin
/// static, whose function takes no receiver).
pub(crate) fn lower_chain_reference_call(
    ctx: &mut LoweringContext,
    chain: &ast::OptChainExpr,
    args: Vec<CallArg>,
) -> Result<Option<Expr>> {
    let mut value = lower_opt_chain_expr(ctx, chain)?;
    let mut bindings = Vec::new();
    while let Expr::ScopedTemp { id, value: v, body } = value {
        bindings.push((id, *v));
        value = *body;
    }
    if !matches!(value, Expr::Conditional { .. }) {
        return Ok(None);
    }
    let (mut live, frames) = split_short_circuit_spine(value);
    let Some(object) = member_object(&mut live) else {
        return Ok(None);
    };
    let elements = call_elements(args);
    let single_guard = matches!(frames.as_slice(), [SpineFrame::Guard(..)]);
    let (func, this_arg) = match object.as_ref() {
        // One `?.`, right before the member: the object is a value already.
        Expr::LocalGet(_) | Expr::This if single_guard => {
            let this_arg = (**object).clone();
            (rebuild_short_circuit_spine(frames, live), this_arg)
        }
        // The object is read inside the chain: the live end hands out the
        // reference's object and value together.
        _ => {
            let base = ctx.fresh_local();
            let read = std::mem::replace(object, Box::new(Expr::LocalGet(base)));
            let pair = Expr::ScopedTemp {
                id: base,
                value: read,
                body: Box::new(Expr::Array(vec![Expr::LocalGet(base), live], None)),
            };
            let reference = ctx.fresh_local();
            bindings.push((reference, rebuild_short_circuit_spine(frames, pair)));
            let part = |index: i64| Expr::Conditional {
                byte_offset: chain.span.lo.0,
                condition: Box::new(Expr::Compare {
                    byte_offset: chain.span.lo.0,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(reference)),
                    right: Box::new(Expr::Undefined),
                }),
                then_expr: Box::new(Expr::Undefined),
                else_expr: Box::new(Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                    object: Box::new(Expr::LocalGet(reference)),
                    index: Box::new(Expr::Integer(index)),
                }),
            };
            (part(1), part(0))
        }
    };
    let call = Expr::ReflectApply {
        func: Box::new(func),
        this_arg: Box::new(this_arg),
        args: Box::new(argument_array(elements)),
    };
    Ok(Some(bind_bases(call, bindings)))
}

/// The argument list of an intrinsic Call as an array value.
fn argument_array(elements: Vec<ArrayElement>) -> Expr {
    if elements.iter().any(|e| !matches!(e, ArrayElement::Expr(_))) {
        return Expr::ArraySpread(elements);
    }
    Expr::Array(
        elements
            .into_iter()
            .map(|e| match e {
                ArrayElement::Expr(v) => v,
                _ => unreachable!("checked: every element is positional"),
            })
            .collect(),
        None,
    )
}
