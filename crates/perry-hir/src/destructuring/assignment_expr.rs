//! Lowering of destructuring assignment expressions (`[a, b] = expr` as a value).

use super::*;
use swc_common::Spanned;

/// Lower a destructuring assignment expression.
/// For [a, b] = expr or { a, b } = expr, we generate a Sequence expression:
///   1. Assign each element/property to the corresponding target
///   2. Return the RHS value (assignment expressions evaluate to RHS)
///
/// The RHS value is referenced once per target, since temps created in
/// expression context aren't visible to codegen. Only a pattern holding an
/// `await` or `yield` reaches this; every other one runs the statement
/// lowering (`expr_assign::assignment_iife`), which evaluates the RHS once.
pub(crate) fn lower_destructuring_assignment(
    ctx: &mut LoweringContext,
    pat: &ast::AssignTargetPat,
    value: Box<Expr>,
) -> Result<Expr> {
    match pat {
        ast::AssignTargetPat::Array(arr_pat) => {
            // Array destructuring assignment: [a, b] = expr
            // Desugar to:
            //   a = expr[0];
            //   b = expr[1];
            //   expr (result)
            //
            // We reference the RHS value directly. This works because:
            // 1. The RHS is typically a local variable or simple expression
            // 2. Creating a temp in expression context is problematic for codegen

            let mut exprs = Vec::new();

            // Now assign each element
            for (idx, elem) in arr_pat.elems.iter().enumerate() {
                if let Some(elem_pat) = elem {
                    let index_expr = Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: elem_pat.span().lo.0,
                        byte_end: 0,
                        object: value.clone(),
                        index: Box::new(Expr::Number(idx as f64)),
                    };

                    match elem_pat {
                        ast::Pat::Ident(ident) => {
                            let name = ident.id.sym.to_string();
                            let ident_offset = ident.id.span.lo.0;
                            // #16804/#16805: the one identifier-store path (const, sloppy global,
                            // strict ReferenceError, `with`).
                            exprs.push(crate::lower::expr_assign::lower_ident_assignment(
                                ctx,
                                name,
                                Box::new(index_expr),
                                ident_offset,
                            )?);
                        }
                        ast::Pat::Expr(inner_expr) => {
                            // Expression pattern like [obj.prop] = arr
                            match inner_expr.as_ref() {
                                ast::Expr::Member(member) => {
                                    let object = Box::new(lower_expr(ctx, &member.obj)?);
                                    match &member.prop {
                                        ast::MemberProp::Ident(prop_ident) => {
                                            let property = prop_ident.sym.to_string();
                                            exprs.push(Expr::PropertySet {
                                                object,
                                                property,
                                                value: Box::new(index_expr),
                                                byte_offset: crate::lower::member_token(member),
                                                byte_end: 0,
                                            });
                                        }
                                        ast::MemberProp::Computed(computed) => {
                                            let index = Box::new(lower_expr(ctx, &computed.expr)?);
                                            exprs.push(Expr::IndexSet {
                                                object,
                                                index,
                                                value: Box::new(index_expr),
                                                element_offset: 0,
                                                byte_offset: crate::lower::member_token(member),
                                                byte_end: 0,
                                            });
                                        }
                                        // `[this.#field] = arr` — brand-guard the
                                        // receiver so a wrong-receiver write throws.
                                        ast::MemberProp::PrivateName(private) => {
                                            let private_name = format!("#{}", private.name);
                                            let object = crate::lower::wrap_private_guard(
                                                ctx,
                                                object,
                                                &private_name,
                                                crate::lower::PRIV_OP_WRITE,
                                            );
                                            let property = crate::lower::private_storage_property(
                                                ctx,
                                                &private_name,
                                            );
                                            exprs.push(Expr::PropertySet {
                                                object,
                                                property,
                                                value: Box::new(index_expr),
                                                byte_offset: crate::lower::member_token(member),
                                                byte_end: 0,
                                            });
                                        }
                                    }
                                }
                                _ => {
                                    return Err(anyhow!(
                                        "Unsupported expression pattern in destructuring"
                                    ));
                                }
                            }
                        }
                        ast::Pat::Rest(_) => {
                            // Rest pattern in assignment: [...rest] = arr (skipped).
                        }
                        ast::Pat::Array(nested_arr) => {
                            // Nested array destructuring: [[a, b], c] = expr
                            // Recursively lower with the indexed element as the value
                            let nested_target = ast::AssignTargetPat::Array(nested_arr.clone());
                            let nested_expr = lower_destructuring_assignment(
                                ctx,
                                &nested_target,
                                Box::new(index_expr),
                            )?;
                            exprs.push(nested_expr);
                        }
                        ast::Pat::Object(nested_obj) => {
                            // Nested object destructuring: [{ a, b }, c] = expr
                            let nested_target = ast::AssignTargetPat::Object(nested_obj.clone());
                            let nested_expr = lower_destructuring_assignment(
                                ctx,
                                &nested_target,
                                Box::new(index_expr),
                            )?;
                            exprs.push(nested_expr);
                        }
                        _ => {
                            // Other patterns (Assign with default, etc.) are skipped.
                        }
                    }
                }
                // If elem is None, it's a hole like [a, , c] - skip it
            }

            // The result of the assignment is the original RHS value
            exprs.push(*value);

            Ok(Expr::Sequence(exprs))
        }
        ast::AssignTargetPat::Object(obj_pat) => {
            // Object destructuring assignment: { a, b } = expr
            // Desugar to:
            //   a = expr.a;
            //   b = expr.b;
            //   expr (result)

            let mut exprs = Vec::new();
            // Computed keys destructured here (`{ [k]: t }`), for the rest
            // exclusion below. A pure-expression Sequence has no statement slot
            // to spill a key to, so the key is lowered again for the exclusion.
            let mut computed_excl_keys: Vec<Expr> = Vec::new();

            // Now assign each property
            for prop in &obj_pat.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => {
                        // { key: target } - extract obj.key into target
                        let prop_expr = match &kv.key {
                            ast::PropName::Ident(ident) => Expr::PropertyGet {
                                byte_end: 0,
                                byte_offset: kv.key.span().lo.0,
                                object: value.clone(),
                                property: ident.sym.to_string(),
                            },
                            ast::PropName::Str(s) => Expr::PropertyGet {
                                byte_end: 0,
                                byte_offset: kv.key.span().lo.0,
                                object: value.clone(),
                                property: s.value.as_str().unwrap_or("").to_string(),
                            },
                            ast::PropName::Num(n) => Expr::PropertyGet {
                                byte_end: 0,
                                byte_offset: kv.key.span().lo.0,
                                object: value.clone(),
                                property: n.value.to_string(),
                            },
                            ast::PropName::Computed(computed) => {
                                // `{ [k]: target }` → target = obj[k]; also record
                                // the key so `...rest` can exclude it below.
                                computed_excl_keys.push(lower_expr(ctx, &computed.expr)?);
                                Expr::IndexGet {
                                    element_offset: 0,
                                    byte_offset: computed.span.lo.0,
                                    byte_end: 0,
                                    object: value.clone(),
                                    index: Box::new(lower_expr(ctx, &computed.expr)?),
                                }
                            }
                            _ => continue, // BigInt property names, etc.
                        };

                        match &*kv.value {
                            ast::Pat::Ident(ident) => {
                                let name = ident.id.sym.to_string();
                                let ident_offset = ident.id.span.lo.0;
                                // #16804/#16805: the one identifier-store path (const, sloppy global,
                                // strict ReferenceError, `with`).
                                exprs.push(crate::lower::expr_assign::lower_ident_assignment(
                                    ctx,
                                    name,
                                    Box::new(prop_expr),
                                    ident_offset,
                                )?);
                            }
                            ast::Pat::Array(nested_arr) => {
                                let nested_target = ast::AssignTargetPat::Array(nested_arr.clone());
                                let nested_expr = lower_destructuring_assignment(
                                    ctx,
                                    &nested_target,
                                    Box::new(prop_expr),
                                )?;
                                exprs.push(nested_expr);
                            }
                            ast::Pat::Object(nested_obj) => {
                                let nested_target =
                                    ast::AssignTargetPat::Object(nested_obj.clone());
                                let nested_expr = lower_destructuring_assignment(
                                    ctx,
                                    &nested_target,
                                    Box::new(prop_expr),
                                )?;
                                exprs.push(nested_expr);
                            }
                            _ => {
                                // Other patterns are skipped.
                            }
                        }
                    }
                    ast::ObjectPatProp::Assign(assign) => {
                        // Shorthand: { a } means { a: a }
                        let name = assign.key.sym.to_string();
                        let ident_offset = assign.key.span.lo.0;
                        let prop_expr = Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: assign.span.lo.0,
                            object: value.clone(),
                            property: name.clone(),
                        };

                        // #16804/#16805: the one identifier-store path (const, sloppy global,
                        // strict ReferenceError, `with`).
                        exprs.push(crate::lower::expr_assign::lower_ident_assignment(
                            ctx,
                            name,
                            Box::new(prop_expr),
                            ident_offset,
                        )?);
                    }
                    ast::ObjectPatProp::Rest(rest) => {
                        // `({ a, b, ...rest } = obj)` → rest = ObjectRest(obj, ["a","b"]).
                        // Collect the statically-named keys to exclude and bind the rest to a fresh
                        // object of the remaining own keys.
                        let exclude_keys =
                            super::helpers::collect_static_object_pattern_keys(&obj_pat.props);
                        // Computed keys are excluded from the copy, not deleted
                        // after it, so their getters run once (#15122).
                        let rest_expr = Expr::ObjectRest {
                            object: value.clone(),
                            exclude_keys,
                            computed_keys: computed_excl_keys
                                .drain(..)
                                .map(super::helpers::to_property_key)
                                .collect(),
                        };
                        match &*rest.arg {
                            ast::Pat::Ident(ident) => {
                                let name = ident.id.sym.to_string();
                                let ident_offset = ident.id.span.lo.0;
                                // #16804/#16805: the one identifier-store path (const, sloppy global,
                                // strict ReferenceError, `with`).
                                exprs.push(crate::lower::expr_assign::lower_ident_assignment(
                                    ctx,
                                    name,
                                    Box::new(rest_expr),
                                    ident_offset,
                                )?);
                            }
                            // A non-identifier object-rest target (e.g. `({...a.b} = q)`)
                            // is legal JS but not emitted by real codegen (the React
                            // Compiler always binds a fresh identifier); fail loudly
                            // instead of silently dropping the rest.
                            _ => {
                                return Err(anyhow!(
                                    "Unsupported object-rest assignment target: only a plain identifier is supported"
                                ));
                            }
                        }
                    }
                }
            }

            // The result of the assignment is the original RHS value
            exprs.push(*value);

            Ok(Expr::Sequence(exprs))
        }
        ast::AssignTargetPat::Invalid(_) => Err(anyhow!("Invalid assignment target pattern")),
    }
}
