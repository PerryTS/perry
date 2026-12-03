//! `lower_expr_assignment` — lowering of assignment-target expressions.
//! Extracted from the trunk `lower_expr.rs`. Pure code move.

use super::*;
use anyhow::{anyhow, Result};
use swc_ecma_ast as ast;

pub(crate) fn lower_expr_assignment(
    ctx: &mut LoweringContext,
    expr: &ast::Expr,
    value: Box<Expr>,
    byte_offset: u32,
) -> Result<Expr> {
    if let ast::Expr::Ident(ident) = expr {
        if let Some(&id) = ctx.native_completion_locals.get(ident.sym.as_ref()) {
            return Ok(Expr::LocalSet(id, value));
        }
    }
    match expr {
        // #6300: identifier stores — including the ones reached by unwrapping a
        // parenthesized / TS-cast assignment target below — go through the one
        // shared helper, so the `const`-immutability check can't be bypassed by
        // writing `(c as any) = 9` instead of `c = 9`.
        ast::Expr::Ident(ident) => crate::lower::expr_assign::lower_ident_assignment(
            ctx,
            ident.sym.to_string(),
            value,
            byte_offset,
        ),
        ast::Expr::Member(member) => {
            // A member store stands at its member token, as its read does.
            let byte_offset = crate::lower::member_token(member);
            if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                // #5938 follow-up: resolve scope-local class renames so a
                // colliding body-local `class X`'s static write targets the
                // renamed registrant, not the first same-named one.
                let obj_name = ctx.resolve_class_name(obj_ident.sym.as_ref());
                if ctx.lookup_class(&obj_name).is_some()
                    && ctx.static_field_access_targets_template(obj_ident.sym.as_ref(), &obj_name)
                {
                    if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                        let field_name = prop_ident.sym.to_string();
                        if ctx.has_static_field(&obj_name, &field_name) {
                            return Ok(Expr::StaticFieldSet {
                                byte_offset,
                                class_name: obj_name,
                                field_name,
                                value,
                            });
                        }
                    }
                }
            }
            let object_expr = lower_expr(ctx, &member.obj)?;
            // #5437: `PutValueSet` (and the private-name `PropertySet`) carry
            // the object expression in BOTH `target` and `receiver`, and codegen
            // evaluates both. When the object is itself an assignment to a local
            // — Next.js' React renderer does
            // `(r = n2(t = new nX(...), ...)).parentFlushed = !0` — duplicating
            // it re-runs the assignment (and the nested `new nX`), constructing
            // the Request twice with the now-reassigned `t` so its
            // resumableState became another Request → dynamic-SSR 500. Evaluate
            // the assignment ONCE as a prelude and read the just-assigned local
            // back from both slots (reusing the assignment's own already-slotted
            // local — a fresh temp gets no codegen stack slot in expression
            // position). Pure / non-assignment objects keep the long-standing
            // duplicate-in-place shape so codegen fast paths and IR are
            // unchanged.
            let reuse_id = if let Expr::LocalSet(set_id, _) = &object_expr {
                Some(*set_id)
            } else {
                None
            };
            let (prelude, object): (Option<Expr>, Box<Expr>) = match reuse_id {
                Some(id) => (Some(object_expr), Box::new(Expr::LocalGet(id))),
                None => (None, Box::new(object_expr.clone())),
            };
            let result = match &member.prop {
                ast::MemberProp::Ident(ident) => {
                    let property = ident.sym.to_string();
                    // Ordinary property assignment, with function prototype
                    // metadata synchronized for dynamic class parents (#711).
                    if property == "prototype" {
                        Expr::SetFunctionPrototype {
                            func: object,
                            proto: value,
                            strict: ctx.current_strict,
                        }
                    } else {
                        Expr::PutValueSet {
                            target: object.clone(),
                            key: Box::new(Expr::String(property)),
                            value,
                            receiver: object,
                            strict: ctx.current_strict,
                            element_offset: member.span.lo.0,
                            byte_offset: 0,
                            byte_end: 0,
                        }
                    }
                }
                ast::MemberProp::Computed(computed) => {
                    let index = Box::new(lower_expr(ctx, &computed.expr)?);
                    Expr::PutValueSet {
                        target: object.clone(),
                        key: index,
                        value,
                        receiver: object,
                        strict: ctx.current_strict,
                        element_offset: member.span.lo.0,
                        byte_offset: 0,
                        byte_end: 0,
                    }
                }
                ast::MemberProp::PrivateName(private) => {
                    let private_name = format!("#{}", private.name);
                    let object = expr_member::wrap_private_guard(
                        ctx,
                        object,
                        &private_name,
                        expr_member::PRIV_OP_WRITE,
                    );
                    let property = expr_member::private_storage_property(ctx, &private_name);
                    Expr::PropertySet {
                        object,
                        property,
                        value,
                        byte_offset,
                        byte_end: 0,
                    }
                }
            };
            Ok(match prelude {
                Some(p) => Expr::Sequence(vec![p, result]),
                None => result,
            })
        }
        // Recursively unwrap parens and type annotations
        ast::Expr::Paren(paren) => lower_expr_assignment(ctx, &paren.expr, value, byte_offset),
        ast::Expr::TsAs(ts_as) => lower_expr_assignment(ctx, &ts_as.expr, value, byte_offset),
        ast::Expr::TsNonNull(ts_nn) => lower_expr_assignment(ctx, &ts_nn.expr, value, byte_offset),
        ast::Expr::TsTypeAssertion(ts_ta) => {
            lower_expr_assignment(ctx, &ts_ta.expr, value, byte_offset)
        }
        ast::Expr::TsSatisfies(ts_sat) => {
            lower_expr_assignment(ctx, &ts_sat.expr, value, byte_offset)
        }
        _ => Err(anyhow!(
            "Unsupported expression as assignment target: {:?}",
            expr
        )),
    }
}
