//! Lowering of destructuring assignment statements (e.g. `[a, b] = expr` as a statement).

use super::array_fast::{self, ArraySource};
use super::pattern_binding::{
    close_on_generator_return, lower_default_named, require_object_coercible,
    runtime_iterator_call, single_name_target,
};
use super::*;
use crate::tdz_check::extern_call;
use swc_common::Spanned;

#[derive(Clone)]
enum PreparedTarget {
    /// An identifier leaf, stored through `lower_ident_assignment` so a
    /// `const` throws TypeError and an unresolvable name follows the same
    /// sloppy-global / strict ReferenceError rules as `name = v` (#16804, #16805).
    Ident {
        name: String,
        byte_offset: u32,
    },
    Property {
        object: Expr,
        property: String,
    },
    /// `this.#field`: its store is not a [[Set]], and a static private field
    /// has no property under its key (`PropertySet` knows where it lives).
    Private {
        object: Expr,
        property: String,
        byte_offset: u32,
    },
    Index {
        object: Expr,
        index: Expr,
    },
    Array(ast::ArrayPat),
    Object(ast::ObjectPat),
    Skip,
}

fn fresh_destruct_local(ctx: &mut LoweringContext, prefix: &str, ty: Type) -> (LocalId, String) {
    let id = ctx.fresh_local();
    let name = format!("__{}_{}", prefix, id);
    ctx.locals.push((name.clone(), id, ty));
    (id, name)
}

pub(crate) fn lower_destructuring_assignment_stmt(
    ctx: &mut LoweringContext,
    pat: &ast::AssignTargetPat,
    rhs: &ast::Expr,
) -> Result<Vec<Stmt>> {
    // #10086: `[x, y] = [y, x]` and `[a, b] = <proven array>` do not need the
    // iterator protocol unless `Array.prototype[Symbol.iterator]` is patched.
    if let ast::AssignTargetPat::Array(arr_pat) = pat {
        if let Some((mut result, plan)) =
            array_fast::plan_for_source(ctx, &arr_pat.elems, rhs, arr_pat.span.lo.0)?
        {
            result.extend(lower_array_assignment_from_expr(
                ctx,
                arr_pat,
                ArraySource::Guarded(plan),
            )?);
            return Ok(result);
        }
    }
    let source = match rhs {
        ast::Expr::Ident(ident) if ident.sym == crate::lower::expr_assign::DESTRUCT_SOURCE => {
            ctx.used_assignment_source.take()
        }
        _ => None,
    };
    let source = source.unwrap_or_else(|| AssignmentSource::of(rhs));
    let mut rhs_expr = lower_expr(ctx, rhs)?;
    if let ast::AssignTargetPat::Object(obj_pat) = pat {
        if source.may_be_nullish && source.name.assignment_needs_check(obj_pat) {
            rhs_expr = require_object_coercible(rhs_expr, obj_pat, &source.name);
        }
    }
    let (tmp_id, tmp_name) = fresh_destruct_local(ctx, "destruct", Type::Any);

    let mut result = vec![Stmt::Let {
        lexical: false,
        byte_offset: pat.span().lo.0,
        id: tmp_id,
        name: tmp_name,
        ty: Type::Any,
        mutable: false,
        init: Some(rhs_expr),
    }];

    result.extend(match pat {
        ast::AssignTargetPat::Object(obj_pat) => {
            lower_object_assignment_from_local(ctx, obj_pat, tmp_id, &source.name)?
        }
        _ => lower_destructuring_assignment_stmt_from_local(ctx, pat, tmp_id)?,
    });
    Ok(result)
}

/// Helper for nested destructuring - assigns from an already-computed local.
pub(crate) fn lower_destructuring_assignment_stmt_from_local(
    ctx: &mut LoweringContext,
    pat: &ast::AssignTargetPat,
    source_id: LocalId,
) -> Result<Vec<Stmt>> {
    match pat {
        ast::AssignTargetPat::Array(arr_pat) => lower_array_assignment_from_expr(
            ctx,
            arr_pat,
            ArraySource::Iterator(Expr::LocalGet(source_id)),
        ),
        ast::AssignTargetPat::Object(obj_pat) => {
            let source = Expr::LocalGet(source_id);
            lower_object_assignment_from_expr(ctx, obj_pat, source, &PatternSource::Unnamed)
        }
        ast::AssignTargetPat::Invalid(_) => Err(anyhow!("Invalid assignment target pattern")),
    }
}

fn lower_array_assignment_from_expr(
    ctx: &mut LoweringContext,
    arr_pat: &ast::ArrayPat,
    mut source: ArraySource,
) -> Result<Vec<Stmt>> {
    let (iter_id, iter_name) = fresh_destruct_local(ctx, "destruct_iter", Type::Any);
    let (next_id, next_name) = fresh_destruct_local(ctx, "destruct_next", Type::Any);
    let (done_id, done_name) = fresh_destruct_local(ctx, "destruct_done", Type::Boolean);

    let mut result = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: arr_pat.span.lo.0,
            id: iter_id,
            name: iter_name,
            ty: Type::Any,
            mutable: false,
            init: Some(source.iter_init(iter_id)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: arr_pat.span.lo.0,
            id: next_id,
            name: next_name,
            ty: Type::Any,
            mutable: false,
            init: Some(source.next_init(iter_id, arr_pat.span.lo.0)),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: arr_pat.span.lo.0,
            id: done_id,
            name: done_name,
            ty: Type::Boolean,
            mutable: true,
            init: Some(Expr::Bool(false)),
        },
    ];

    let mut body = Vec::new();
    for (idx, elem) in arr_pat.elems.iter().enumerate() {
        if let Some(ast::Pat::Rest(rest_pat)) = elem {
            // AssignmentRestElement evaluates its target and drains every
            // remaining iterator value into a fresh Array, then performs the
            // assignment even when the iterator was already exhausted.  The
            // old `PreparedTarget::Skip` arm silently discarded this entire
            // operation, so `[...this.#x] = []` never performed its required
            // private-brand check.
            let (prepare, target, _) = prepare_assignment_target(ctx, &rest_pat.arg)?;
            body.extend(prepare);
            let (rest_id, rest_name) = fresh_destruct_local(ctx, "destruct_rest", Type::Any);
            let (rest_done_id, rest_done_name) =
                fresh_destruct_local(ctx, "destruct_rest_done", Type::Boolean);
            body.push(Stmt::Let {
                lexical: false,
                byte_offset: arr_pat.span.lo.0,
                id: rest_done_id,
                name: rest_done_name,
                ty: Type::Boolean,
                mutable: false,
                init: Some(Expr::LocalGet(done_id)),
            });
            body.push(Stmt::Expr(Expr::LocalSet(
                done_id,
                Box::new(Expr::Bool(true)),
            )));
            body.extend(source.rest(
                ctx,
                rest_id,
                rest_name,
                iter_id,
                next_id,
                rest_done_id,
                arr_pat.span.lo.0,
            ));
            body.push(Stmt::Expr(Expr::LocalSet(
                done_id,
                Box::new(Expr::Bool(true)),
            )));
            body.extend(assign_prepared_target(
                ctx,
                target,
                Expr::LocalGet(rest_id),
                &PatternSource::Unnamed,
            )?);
            break;
        }

        let (value_id, value_name) = fresh_destruct_local(ctx, "destruct_value", Type::Any);
        body.push(Stmt::Let {
            lexical: false,
            byte_offset: arr_pat.span.lo.0,
            id: value_id,
            name: value_name,
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::Undefined),
        });

        if let Some(elem_pat) = elem {
            let (prepare, target, default_value) = prepare_target_with_default(ctx, elem_pat)?;
            body.extend(prepare);
            let pull = iterator_next_value_stmts(
                ctx,
                iter_id,
                next_id,
                done_id,
                value_id,
                true,
                arr_pat.span.lo.0,
            );
            body.extend(source.pull(idx, value_id, pull));
            let assigned = value_with_default(ctx, Expr::LocalGet(value_id), default_value)?;
            let source_name = value_source(elem_pat, PatternSource::Unnamed);
            body.extend(assign_prepared_target(ctx, target, assigned, &source_name)?);
        } else {
            let pull = iterator_next_value_stmts(
                ctx,
                iter_id,
                next_id,
                done_id,
                value_id,
                false,
                arr_pat.span.lo.0,
            );
            body.extend(source.pull(idx, value_id, pull));
        }
    }

    let close_stmt = source.close(Stmt::Expr(runtime_iterator_call(
        "iteratorCloseIfNotDone",
        vec![Expr::LocalGet(iter_id), Expr::LocalGet(done_id)],
        arr_pat.span.lo.0,
    )));
    let (finally, forof_completion) =
        close_on_generator_return(ctx, arr_pat, &source, iter_id, done_id, &mut body);
    let (exc_id, exc_name) = fresh_destruct_local(ctx, "destruct_error", Type::Any);
    result.push(Stmt::Try {
        byte_offset: arr_pat.span.lo.0,
        body,
        catch: Some(CatchClause {
            param: Some((exc_id, exc_name)),
            body: vec![
                source.close(Stmt::Expr(runtime_iterator_call(
                    "iteratorCloseOnThrow",
                    vec![
                        Expr::LocalGet(iter_id),
                        Expr::LocalGet(done_id),
                        Expr::LocalGet(exc_id),
                    ],
                    arr_pat.span.lo.0,
                ))),
                Stmt::Throw(Expr::LocalGet(exc_id)),
            ],
        }),
        finally,
        forof_completion,
    });
    result.push(close_stmt);
    result.extend(source.release(&[iter_id, next_id]));

    Ok(result)
}

fn iterator_next_value_stmts(
    ctx: &mut LoweringContext,
    iter_id: LocalId,
    next_id: LocalId,
    done_id: LocalId,
    value_id: LocalId,
    read_value: bool,
    byte_offset: u32,
) -> Vec<Stmt> {
    let (step_id, step_name) = fresh_destruct_local(ctx, "destruct_step", Type::Boolean);
    let mut pull_next = vec![
        Stmt::Let {
            lexical: false,
            byte_offset,
            id: step_id,
            name: step_name,
            ty: Type::Boolean,
            mutable: false,
            init: Some(runtime_iterator_call(
                "iteratorStep",
                vec![
                    Expr::LocalGet(iter_id),
                    Expr::LocalGet(next_id),
                    Expr::LocalSet(
                        value_id,
                        Box::new(Expr::NativeMethodCall {
                            byte_offset,
                            module: "__perry_runtime".into(),
                            class_name: None,
                            object: None,
                            method: "iteratorStepOutput".into(),
                            args: vec![],
                        }),
                    ),
                    Expr::Bool(read_value),
                ],
                byte_offset,
            )),
        },
        Stmt::If {
            condition: Expr::Compare {
                byte_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(step_id)),
                right: Box::new(Expr::Bool(true)),
            },
            then_branch: vec![Stmt::Expr(Expr::LocalSet(
                done_id,
                Box::new(Expr::Bool(true)),
            ))],
            // IteratorStepValue already owns publication to the output slot.
            else_branch: Some(vec![]),
        },
    ];

    // IteratorStepValue marks [[Done]] on a next/done/value failure. Only
    // a successfully obtained value leaves the iterator open for binding errors.
    pull_next.insert(
        0,
        Stmt::Expr(Expr::LocalSet(done_id, Box::new(Expr::Bool(true)))),
    );
    if let Stmt::If {
        else_branch: Some(value_body),
        ..
    } = pull_next.last_mut().unwrap()
    {
        value_body.push(Stmt::Expr(Expr::LocalSet(
            done_id,
            Box::new(Expr::Bool(false)),
        )));
    }

    vec![Stmt::If {
        condition: Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(Expr::LocalGet(done_id)),
            right: Box::new(Expr::Bool(true)),
        },
        then_branch: vec![Stmt::Expr(Expr::LocalSet(
            value_id,
            Box::new(Expr::Undefined),
        ))],
        else_branch: Some(pull_next),
    }]
}

/// What the value assigned to `target` is called: its default, else `source`.
fn value_source(target: &ast::Pat, source: PatternSource) -> PatternSource {
    match target {
        ast::Pat::Assign(assign) => PatternSource::of(&assign.right),
        _ => source,
    }
}

/// Assigns from `source`, evaluated once.
fn lower_object_assignment_from_expr(
    ctx: &mut LoweringContext,
    obj_pat: &ast::ObjectPat,
    source: Expr,
    source_name: &PatternSource,
) -> Result<Vec<Stmt>> {
    let init = if source_name.assignment_needs_check(obj_pat) {
        require_object_coercible(source, obj_pat, source_name)
    } else if let Expr::LocalGet(id) = source {
        return lower_object_assignment_from_local(ctx, obj_pat, id, source_name);
    } else {
        source
    };
    let (id, name) = fresh_destruct_local(ctx, "destruct", Type::Any);
    let mut result = vec![Stmt::Let {
        lexical: false,
        byte_offset: obj_pat.span.lo.0,
        id,
        name,
        ty: Type::Any,
        mutable: false,
        init: Some(init),
    }];
    result.extend(lower_object_assignment_from_local(
        ctx,
        obj_pat,
        id,
        source_name,
    )?);
    Ok(result)
}

fn lower_object_assignment_from_local(
    ctx: &mut LoweringContext,
    obj_pat: &ast::ObjectPat,
    source_id: LocalId,
    source_name: &PatternSource,
) -> Result<Vec<Stmt>> {
    let source = Expr::LocalGet(source_id);
    let mut result = Vec::new();
    let mut computed_key_temps: Vec<LocalId> = Vec::new();

    for prop in &obj_pat.props {
        match prop {
            ast::ObjectPatProp::KeyValue(kv) => {
                let (key_prepare, get_value) = object_property_get_expr(
                    ctx,
                    &kv.key,
                    source.clone(),
                    &mut computed_key_temps,
                )?;
                result.extend(key_prepare);

                let (prepare, target, default_value) = prepare_target_with_default(ctx, &kv.value)?;
                result.extend(prepare);

                let (value_id, value_name) = fresh_destruct_local(ctx, "destruct_value", Type::Any);
                result.push(Stmt::Let {
                    lexical: false,
                    byte_offset: obj_pat.span.lo.0,
                    id: value_id,
                    name: value_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(get_value),
                });
                let assigned = value_with_default(ctx, Expr::LocalGet(value_id), default_value)?;
                let value_name = value_source(&kv.value, source_name.property(&kv.key));
                result.extend(assign_prepared_target(ctx, target, assigned, &value_name)?);
            }
            ast::ObjectPatProp::Assign(assign) => {
                let name = assign.key.sym.to_string();
                let (value_id, value_name) = fresh_destruct_local(ctx, "destruct_value", Type::Any);
                result.push(Stmt::Let {
                    lexical: false,
                    byte_offset: obj_pat.span.lo.0,
                    id: value_id,
                    name: value_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: assign.span.lo.0,
                        object: Box::new(source.clone()),
                        property: name.clone(),
                    }),
                });

                // `{ name = init }` (#14732): as in the declaration form, the
                // initializer runs only when the read is `undefined` (a NaN keeps
                // its value), and an anonymous function takes `name`.
                let read = Expr::LocalGet(value_id);
                let assigned = match &assign.value {
                    Some(init) => Expr::Conditional {
                        byte_offset: assign.span.lo.0,
                        condition: Box::new(super::pattern_binding::is_strictly_undefined(
                            read.clone(),
                            assign.span.lo.0,
                        )),
                        then_expr: Box::new(lower_default_named(ctx, init, Some(name.as_str()))?),
                        else_expr: Box::new(read),
                    },
                    None => read,
                };
                let byte_offset = assign.key.span.lo.0;
                result.push(Stmt::Expr(
                    crate::lower::expr_assign::lower_ident_assignment(
                        ctx,
                        name,
                        Box::new(assigned),
                        byte_offset,
                    )?,
                ));
            }
            ast::ObjectPatProp::Rest(rest) => {
                // `{ ...rest } = source` → rest = ObjectRest(source, [named keys]).
                let exclude_keys =
                    super::helpers::collect_static_object_pattern_keys(&obj_pat.props);
                // Computed keys (temps already holding the property key) are
                // excluded from the copy, so their getters run once (#15122).
                let rest_expr = Expr::ObjectRest {
                    object: Box::new(source.clone()),
                    exclude_keys,
                    computed_keys: computed_key_temps
                        .iter()
                        .map(|id| Expr::LocalGet(*id))
                        .collect(),
                };
                // Bind through the general target machinery so both an identifier
                // and a member-expression target (`({ ...a.b } = q)`) work — the
                // same path the KeyValue arm above uses. Rest patterns carry no
                // default.
                let (prepare, target, _default) = prepare_target_with_default(ctx, &rest.arg)?;
                result.extend(prepare);
                let rest_name = PatternSource::Unnamed;
                result.extend(assign_prepared_target(ctx, target, rest_expr, &rest_name)?);
            }
        }
    }

    Ok(result)
}

fn object_property_get_expr(
    ctx: &mut LoweringContext,
    key: &ast::PropName,
    source: Expr,
    // Collects the once-evaluated temp for each COMPUTED key so the `...rest`
    // handler can exclude it from the rest object (#6153).
    computed_key_temps: &mut Vec<LocalId>,
) -> Result<(Vec<Stmt>, Expr)> {
    match key {
        ast::PropName::Ident(ident) => Ok((
            Vec::new(),
            Expr::PropertyGet {
                byte_end: 0,
                byte_offset: key.span().lo.0,
                object: Box::new(source),
                property: ident.sym.to_string(),
            },
        )),
        ast::PropName::Str(s) => Ok((
            Vec::new(),
            Expr::PropertyGet {
                byte_end: 0,
                byte_offset: key.span().lo.0,
                object: Box::new(source),
                property: s.value.as_str().unwrap_or("").to_string(),
            },
        )),
        ast::PropName::Num(n) => Ok((
            Vec::new(),
            Expr::PropertyGet {
                byte_end: 0,
                byte_offset: key.span().lo.0,
                object: Box::new(source),
                property: crate::js_number_to_string(n.value),
            },
        )),
        ast::PropName::Computed(computed) => {
            let key_expr = extern_call(
                "js_object_literal_to_property_key",
                vec![lower_expr(ctx, &computed.expr)?],
                computed.span.lo.0,
            );
            let (key_id, key_name) = fresh_destruct_local(ctx, "destruct_key", Type::Any);
            computed_key_temps.push(key_id);
            Ok((
                vec![Stmt::Let {
                    lexical: false,
                    byte_offset: key.span().lo.0,
                    id: key_id,
                    name: key_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(key_expr),
                }],
                Expr::IndexGet {
                    element_offset: 0,
                    byte_offset: computed.span.lo.0,
                    byte_end: 0,
                    object: Box::new(source),
                    index: Box::new(Expr::LocalGet(key_id)),
                },
            ))
        }
        ast::PropName::BigInt(n) => Ok((
            Vec::new(),
            Expr::PropertyGet {
                byte_end: 0,
                byte_offset: key.span().lo.0,
                object: Box::new(source),
                property: n.value.to_string(),
            },
        )),
    }
}

fn prepare_target_with_default(
    ctx: &mut LoweringContext,
    pat: &ast::Pat,
) -> Result<(Vec<Stmt>, PreparedTarget, Option<(Expr, u32)>)> {
    if let ast::Pat::Assign(assign_pat) = pat {
        let (prepare, target, _) = prepare_assignment_target(ctx, &assign_pat.left)?;
        let default_value = lower_default_named(
            ctx,
            &assign_pat.right,
            single_name_target(&assign_pat.left).as_deref(),
        )?;
        // The default stands at its `target = default` element.
        return Ok((prepare, target, Some((default_value, assign_pat.span.lo.0))));
    }
    let (prepare, target, default_value) = prepare_assignment_target(ctx, pat)?;
    Ok((prepare, target, default_value))
}

fn prepare_assignment_target(
    ctx: &mut LoweringContext,
    pat: &ast::Pat,
) -> Result<(Vec<Stmt>, PreparedTarget, Option<(Expr, u32)>)> {
    match pat {
        ast::Pat::Ident(ident) => {
            let name = ident.id.sym.to_string();
            Ok((
                Vec::new(),
                PreparedTarget::Ident {
                    name,
                    byte_offset: ident.span.lo.0,
                },
                None,
            ))
        }
        ast::Pat::Array(nested_arr) => {
            Ok((Vec::new(), PreparedTarget::Array(nested_arr.clone()), None))
        }
        ast::Pat::Object(nested_obj) => {
            Ok((Vec::new(), PreparedTarget::Object(nested_obj.clone()), None))
        }
        ast::Pat::Expr(inner_expr) => match crate::lower::unwrap_transparent(inner_expr) {
            ast::Expr::Ident(ident) => Ok((
                Vec::new(),
                PreparedTarget::Ident {
                    name: ident.sym.to_string(),
                    byte_offset: ident.span.lo.0,
                },
                None,
            )),
            ast::Expr::Member(member) => {
                let mut prepare = Vec::new();
                let (object_id, object_name) =
                    fresh_destruct_local(ctx, "destruct_target", Type::Any);
                prepare.push(Stmt::Let {
                    lexical: false,
                    byte_offset: pat.span().lo.0,
                    id: object_id,
                    name: object_name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(lower_expr(ctx, &member.obj)?),
                });
                match &member.prop {
                    ast::MemberProp::Ident(prop_ident) => Ok((
                        prepare,
                        PreparedTarget::Property {
                            object: Expr::LocalGet(object_id),
                            property: prop_ident.sym.to_string(),
                        },
                        None,
                    )),
                    ast::MemberProp::Computed(computed) => {
                        let (key_id, key_name) =
                            fresh_destruct_local(ctx, "destruct_target_key", Type::Any);
                        prepare.push(Stmt::Let {
                            lexical: false,
                            byte_offset: pat.span().lo.0,
                            id: key_id,
                            name: key_name,
                            ty: Type::Any,
                            mutable: false,
                            init: Some(lower_expr(ctx, &computed.expr)?),
                        });
                        Ok((
                            prepare,
                            PreparedTarget::Index {
                                object: Expr::LocalGet(object_id),
                                index: Expr::LocalGet(key_id),
                            },
                            None,
                        ))
                    }
                    // Private-field assignment target, e.g.
                    // `[this.#field] = [v]` or `({a: this.#field} = src)`. Brand
                    // -guard the receiver so a write to a wrong receiver (or to
                    // a getter-only accessor / private method) throws TypeError,
                    // matching `this.#field = v`.
                    ast::MemberProp::PrivateName(private) => {
                        let private_name = format!("#{}", private.name);
                        let guarded = crate::lower::wrap_private_guard(
                            ctx,
                            Box::new(Expr::LocalGet(object_id)),
                            &private_name,
                            crate::lower::PRIV_OP_WRITE,
                        );
                        let property = crate::lower::private_storage_property(ctx, &private_name);
                        Ok((
                            prepare,
                            PreparedTarget::Private {
                                object: *guarded,
                                property,
                                byte_offset: private.span.lo.0,
                            },
                            None,
                        ))
                    }
                }
            }
            _ => Err(anyhow!(
                "Unsupported expression pattern in destructuring assignment"
            )),
        },
        ast::Pat::Rest(_) => Ok((Vec::new(), PreparedTarget::Skip, None)),
        _ => Ok((Vec::new(), PreparedTarget::Skip, None)),
    }
}

fn value_with_default(
    _ctx: &mut LoweringContext,
    value: Expr,
    default_value: Option<(Expr, u32)>,
) -> Result<Expr> {
    let Some((default_value, byte_offset)) = default_value else {
        return Ok(value);
    };

    Ok(Expr::Conditional {
        byte_offset,
        condition: Box::new(super::pattern_binding::is_strictly_undefined(
            value.clone(),
            byte_offset,
        )),
        then_expr: Box::new(default_value),
        else_expr: Box::new(value),
    })
}

fn assign_prepared_target(
    ctx: &mut LoweringContext,
    target: PreparedTarget,
    value: Expr,
    source_name: &PatternSource,
) -> Result<Vec<Stmt>> {
    match target {
        PreparedTarget::Ident { name, byte_offset } => Ok(vec![Stmt::Expr(
            crate::lower::expr_assign::lower_ident_assignment(
                ctx,
                name,
                Box::new(value),
                byte_offset,
            )?,
        )]),
        PreparedTarget::Property { object, property } => Ok(vec![Stmt::Expr(Expr::PutValueSet {
            target: Box::new(object.clone()),
            key: Box::new(Expr::String(property)),
            value: Box::new(value),
            receiver: Box::new(object),
            strict: ctx.current_strict,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })]),
        PreparedTarget::Private {
            object,
            property,
            byte_offset,
        } => Ok(vec![Stmt::Expr(Expr::PropertySet {
            object: Box::new(object),
            property,
            value: Box::new(value),
            byte_offset,
            byte_end: 0,
        })]),
        PreparedTarget::Index { object, index } => Ok(vec![Stmt::Expr(Expr::PutValueSet {
            target: Box::new(object.clone()),
            key: Box::new(index),
            value: Box::new(value),
            receiver: Box::new(object),
            strict: ctx.current_strict,
            element_offset: 0,
            byte_offset: 0,
            byte_end: 0,
        })]),
        PreparedTarget::Array(arr) => {
            let mut setup = Vec::new();
            let plan = array_fast::FastPlan::new(ctx, value, &mut setup, arr.span.lo.0);
            setup.extend(lower_array_assignment_from_expr(
                ctx,
                &arr,
                ArraySource::Guarded(plan),
            )?);
            Ok(setup)
        }
        PreparedTarget::Object(obj) => {
            lower_object_assignment_from_expr(ctx, &obj, value, source_name)
        }
        PreparedTarget::Skip => Ok(Vec::new()),
    }
}

#[cfg(test)]
mod iterator_close_tests {
    use super::*;

    #[test]
    fn iterator_step_failure_marks_done_before_next() {
        let source = r#"function iter(): any { return null; } let x; [x] = iter();"#;
        let parsed = perry_parser::parse_typescript(source, "destruct_close.ts").unwrap();
        let hir = crate::lower_module(&parsed, "destruct_close", "destruct_close.ts").unwrap();
        fn check(stmts: &[Stmt]) -> bool {
            for stmt in stmts {
                match stmt {
                    Stmt::If {
                        then_branch,
                        else_branch,
                        ..
                    } => {
                        if let Some(branch) = else_branch {
                            let next = branch.iter().position(|s| {
                                let Stmt::Let {
                                    init: Some(init), ..
                                } = s
                                else {
                                    return false;
                                };
                                let protocol = match init {
                                    Expr::Conditional { then_expr, .. } => then_expr.as_ref(),
                                    init => init,
                                };
                                matches!(protocol, Expr::NativeMethodCall { method, .. }
                                    if method == "iteratorStep")
                            });
                            if let Some(next) = next {
                                assert!(next > 0, "IteratorNext must be preceded by marking done");
                                assert!(matches!(&branch[next - 1],
                                    Stmt::Expr(Expr::LocalSet(_, value)) if matches!(**value, Expr::Bool(true))));
                                if let Stmt::If {
                                    else_branch: Some(value_body),
                                    ..
                                } = branch.last().unwrap()
                                {
                                    assert!(matches!(value_body.last().unwrap(),
                                        Stmt::Expr(Expr::LocalSet(_, value)) if matches!(**value, Expr::Bool(false))));
                                } else {
                                    panic!("expected value branch");
                                }
                                return true;
                            }
                            if check(branch) {
                                return true;
                            }
                        }
                        if check(then_branch) {
                            return true;
                        }
                    }
                    Stmt::Try { body, .. } => {
                        if check(body) {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            false
        }
        assert!(check(&hir.init), "test must reach the iterator pull branch");
    }
    #[test]
    fn iterator_rest_failure_is_already_done() {
        let source = r#"function iter(): any { return null; } let rest; [...rest] = iter();"#;
        let parsed = perry_parser::parse_typescript(source, "rest_close.ts").unwrap();
        let hir = crate::lower_module(&parsed, "rest_close", "rest_close.ts").unwrap();
        let body = match hir
            .init
            .iter()
            .find(|s| matches!(s, Stmt::Try { .. }))
            .unwrap()
        {
            Stmt::Try { body, .. } => body,
            _ => unreachable!(),
        };
        let rest = body
            .iter()
            .position(|s| {
                matches!(s,
                    Stmt::Let { init: Some(Expr::NativeMethodCall { method, .. }), .. }
                    if method == "iteratorRestToArray"
                ) || matches!(
                    s,
                    Stmt::Let {
                        init: Some(Expr::Array(_, _)),
                        ..
                    }
                )
            })
            .unwrap();
        let done_id = match &body[rest - 1] {
            Stmt::Expr(Expr::LocalSet(id, value)) if matches!(**value, Expr::Bool(true)) => *id,
            _ => panic!("draining must mark done before any iterator step"),
        };
        if matches!(
            &body[rest],
            Stmt::Let {
                init: Some(Expr::Array(_, _)),
                ..
            }
        ) {
            assert!(
                matches!(&body[rest + 2], Stmt::If {
                condition: Expr::Compare { op: CompareOp::Eq, left, right, .. }, ..
            } if matches!(left.as_ref(), Expr::LocalGet(id) if *id != done_id)
                && matches!(right.as_ref(), Expr::Bool(true))),
                "drain must test the saved pre-drain done bit"
            );
        }
        if let Stmt::Let {
            init: Some(Expr::NativeMethodCall { args, .. }),
            ..
        } = &body[rest]
        {
            assert!(
                matches!(args[2], Expr::LocalGet(id) if id != done_id),
                "rest must receive the saved pre-drain done bit"
            );
        }
    }
}

#[cfg(test)]
mod shorthand_default_tests {
    use super::*;

    fn lower(source: &str) -> Vec<Stmt> {
        let parsed = perry_parser::parse_typescript(source, "shorthand_default.ts").unwrap();
        crate::lower_module(&parsed, "shorthand_default", "shorthand_default.ts")
            .unwrap()
            .init
    }

    fn let_id(stmts: &[Stmt], wanted: &str) -> LocalId {
        stmts
            .iter()
            .find_map(|s| match s {
                Stmt::Let { id, name, .. } if name == wanted => Some(*id),
                _ => None,
            })
            .unwrap()
    }

    /// Every value stored into `target`, searching nested `if`/`try` bodies.
    fn stores_into<'a>(stmts: &'a [Stmt], target: LocalId, out: &mut Vec<&'a Expr>) {
        for stmt in stmts {
            match stmt {
                Stmt::Expr(Expr::LocalSet(id, value)) if *id == target => out.push(value),
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    stores_into(then_branch, target, out);
                    stores_into(else_branch.as_deref().unwrap_or(&[]), target, out);
                }
                Stmt::Try { body, .. } => stores_into(body, target, out),
                _ => {}
            }
        }
    }

    /// The store is `read === undefined ? <default> : read`, so the default is
    /// evaluated only on the undefined arm and a NaN read keeps its value.
    fn assert_defaulted(stmts: &[Stmt], name: &str, default: i64) {
        let mut stores = Vec::new();
        stores_into(stmts, let_id(stmts, name), &mut stores);
        assert_eq!(stores.len(), 1, "`{name}` must be assigned exactly once");
        let Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } = stores[0]
        else {
            panic!("`{name}` must be assigned through its default, got a bare read");
        };
        assert!(
            matches!(&**condition, Expr::Compare { op: CompareOp::Eq, right, .. }
                if matches!(**right, Expr::Undefined)),
            "`{name}` default must be gated on `=== undefined`"
        );
        assert!(
            matches!(**then_expr, Expr::Integer(n) if n == default),
            "`{name}` default must be {default}"
        );
        assert!(matches!(**else_expr, Expr::LocalGet(_)));
    }

    #[test]
    fn shorthand_default_is_applied() {
        let stmts = lower("let o: any; ({ o = 7 } = {});");
        assert_defaulted(&stmts, "o", 7);
    }

    #[test]
    fn nested_shorthand_default_is_applied() {
        let stmts = lower("let q: any, r: any; [[q = 1], { r = 2 }] = [[], {}];");
        assert_defaulted(&stmts, "r", 2);
    }
}

#[cfg(test)]
mod ident_target_tests {
    fn lower_debug(source: &str) -> anyhow::Result<String> {
        let parsed = perry_parser::parse_typescript(source, "ident_target.ts").unwrap();
        let hir = crate::lower_module(&parsed, "ident_target", "ident_target.ts")?;
        Ok(format!("{:?}", hir.init))
    }

    /// #16804: every identifier leaf goes through `lower_ident_assignment`,
    /// so a `const` leaf lowers to the const-assignment throw.
    #[test]
    fn const_leaf_throws() {
        for source in [
            "const c = 0; let a: any; [a, c] = [1, 2];",
            "const c = 0; ({ c } = { c: 1 });",
            "const c = 0; ({ k: c = 1 } = {});",
            "const c = 0; let a: any; [a, ...c] = [1, 2];",
            "const c = 0; for ([c] of [[1]]) {}",
            "const c = 0; for ({ c } of [{ c: 1 }]) {}",
        ] {
            let hir = lower_debug(source).unwrap();
            assert!(
                hir.contains("js_throw_type_error_const_assignment"),
                "{source}: const leaf must lower to the TypeError throw"
            );
        }
    }

    /// #16805: an undeclared identifier leaf is a run-time reference, not a
    /// compile error.
    #[test]
    fn undeclared_leaf_compiles() {
        for source in [
            "for ([missing] of []) {}",
            "[u1, ...u2] = [1, 2];",
            "({ u3, k: u4 = 1 } = {});",
            "function f() { 'use strict'; [s1] = [1]; }",
        ] {
            lower_debug(source).unwrap_or_else(|e| panic!("{source}: {e}"));
        }
    }
}
