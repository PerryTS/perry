//! `for-in` / `for-of` loop-head target resolution.
//!
//! Extracted from `lower/stmt_loops.rs` (2,000-LOC cap). Resolves every
//! legal loop-head shape — fresh decl bindings (ident + destructuring
//! patterns), bare-ident / member-expression assignment targets, and
//! destructuring-assignment heads — into a `ForHeadBinding` consumed by
//! the for-of / for-in desugars in `stmt_loops.rs` and
//! `lower_decl/body_stmt.rs`.

use crate::types::{LocalId, Type};
use anyhow::{Result, anyhow};
use swc_ecma_ast as ast;

use super::*;
use crate::ir::*;

/// Pre-resolved `for-in` / `for-of` head target. Built BEFORE the loop body
/// is lowered (so pattern leaves are in scope for body references), consumed
/// AFTER (to build the per-iteration binding statements).
pub(crate) enum ForHeadBinding {
    /// `for (var/let/const x …)` — fresh per-loop binding.
    DeclIdent { name: String, id: LocalId },
    /// `for (var/let/const [x, y] …)` / object patterns — leaves pre-defined.
    DeclPattern {
        pat: ast::Pat,
        var_ids: Vec<(String, LocalId)>,
    },
    /// `for (x …)` / `for ((x) …)` where `x` resolves to an existing
    /// binding — plain assignment each iteration (the binding leaks).
    AssignLocal { name: String, id: LocalId },
    /// `for (x …)` where the name has no binding: a member of an enclosing
    /// `with` object, or a property of the global object.
    AssignName { name: String },
    /// `for (x.y …)` / `for (x[k] …)` — member store each iteration.
    AssignMember { member: ast::MemberExpr },
    /// `for ([a, b] …)` with pre-existing targets — destructuring
    /// assignment each iteration.
    AssignPattern { pat: ast::AssignTargetPat },
}

/// Phase A: resolve the head, defining any fresh bindings so the loop body
/// (lowered next) sees them. `elem_ty` types a simple decl-ident binding.
pub(crate) fn predefine_for_head(
    ctx: &mut LoweringContext,
    left: &ast::ForHead,
    elem_ty: Type,
) -> Result<ForHeadBinding> {
    match left {
        ast::ForHead::VarDecl(var_decl) => {
            let decl = var_decl
                .decls
                .first()
                .ok_or_else(|| anyhow!("for head requires a variable declaration"))?;
            match &decl.name {
                ast::Pat::Ident(ident) => {
                    let name = ident.id.sym.to_string();
                    let id = ctx.define_head_binding(
                        var_decl.kind == ast::VarDeclKind::Var,
                        &name,
                        elem_ty,
                        ident.id.span,
                    );
                    if var_decl.kind == ast::VarDeclKind::Const {
                        // `for (const k in/of …) { k = 1; }` → TypeError.
                        ctx.mark_local_immutable(id);
                    }
                    Ok(ForHeadBinding::DeclIdent { name, id })
                }
                pat => {
                    let mut var_ids = Vec::new();
                    crate::lower::collect_head_pattern_leaves(
                        ctx,
                        pat,
                        var_decl.kind == ast::VarDeclKind::Var,
                        &mut var_ids,
                    );
                    ctx.mark_head_immutable(left, &var_ids);
                    Ok(ForHeadBinding::DeclPattern {
                        pat: pat.clone(),
                        var_ids,
                    })
                }
            }
        }
        ast::ForHead::Pat(pat) => match pat.as_ref() {
            ast::Pat::Ident(ident) => Ok(assign_ident(ctx, ident.id.sym.to_string())),
            // `for (o.x! of l)`: a target under parentheses or a TypeScript
            // assertion is the target it wraps.
            ast::Pat::Expr(expr) => match crate::patched_builtins::peel(expr) {
                ast::Expr::Ident(ident) => Ok(assign_ident(ctx, ident.sym.to_string())),
                ast::Expr::Member(member) => Ok(ForHeadBinding::AssignMember {
                    member: member.clone(),
                }),
                other => Err(anyhow!(
                    "Unsupported for-in/for-of head expression: {:?}",
                    std::mem::discriminant(other)
                )),
            },
            ast::Pat::Array(arr_pat) => Ok(ForHeadBinding::AssignPattern {
                pat: ast::AssignTargetPat::Array(arr_pat.clone()),
            }),
            ast::Pat::Object(obj_pat) => Ok(ForHeadBinding::AssignPattern {
                pat: ast::AssignTargetPat::Object(obj_pat.clone()),
            }),
            other => Err(anyhow!(
                "Unsupported for-in/for-of head pattern: {:?}",
                std::mem::discriminant(other)
            )),
        },
        _ => Err(anyhow!("Unsupported for-in/for-of left-hand side")),
    }
}

fn assign_ident(ctx: &mut LoweringContext, name: String) -> ForHeadBinding {
    if !ctx.active_with_envs_for_ident(&name).is_empty() {
        return ForHeadBinding::AssignName { name };
    }
    match ctx.lookup_local(&name) {
        Some(id) => ForHeadBinding::AssignLocal { name, id },
        // A plain assignment to a function or class name writes no binding, so
        // the head keeps one of its own.
        None if ctx.lookup_func(&name).is_some() || ctx.lookup_class(&name).is_some() => {
            let id = ctx.define_sloppy_implicit_global(name.clone());
            ForHeadBinding::AssignLocal { name, id }
        }
        None => ForHeadBinding::AssignName { name },
    }
}

/// Phase B: build the per-iteration statements that bind/assign `source`
/// (the current key/element) into the head target.
pub(crate) fn for_head_binding_stmts(
    ctx: &mut LoweringContext,
    binding: &ForHeadBinding,
    source: Expr,
    elem_ty: Type,
) -> Result<Vec<Stmt>> {
    match binding {
        ForHeadBinding::DeclIdent { name, id } => Ok(vec![Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: *id,
            name: name.clone(),
            ty: elem_ty,
            mutable: ctx.var_hoisted_ids.contains(id),
            init: Some(source),
        }]),
        ForHeadBinding::DeclPattern { pat, var_ids } => {
            let mut out = Vec::new();
            let mut var_idx = 0usize;
            // An array pattern iterates the bound value — for for-in keys
            // (strings) that means destructuring by code point. ForOfToArray
            // handles strings/arrays/iterables uniformly.
            let source = if matches!(pat, ast::Pat::Array(_)) {
                Expr::ForOfToArray(Box::new(source))
            } else {
                source
            };
            crate::lower::emit_for_of_pattern_binding(
                ctx,
                pat,
                source,
                var_ids,
                &mut var_idx,
                &mut out,
            )?;
            Ok(out)
        }
        ForHeadBinding::AssignLocal { name, id } => {
            if ctx.is_local_immutable(*id) {
                return Ok(vec![Stmt::Expr(Expr::Sequence(vec![
                    source,
                    Expr::LocalGet(*id),
                    super::expr_assign::throw_type_error_const_assignment(name, 0),
                ]))]);
            }
            let source = ctx.guard_store(*id, name, source, 0);
            Ok(vec![Stmt::Expr(Expr::LocalSet(*id, Box::new(source)))])
        }
        ForHeadBinding::AssignName { name } => Ok(vec![Stmt::Expr(
            super::expr_assign::lower_ident_assignment(ctx, name.clone(), Box::new(source), 0)?,
        )]),
        ForHeadBinding::AssignMember { member } => {
            let object = Box::new(lower_expr(ctx, &member.obj)?);
            let assign = match &member.prop {
                ast::MemberProp::Ident(prop) => Expr::PropertySet {
                    object,
                    property: prop.sym.to_string(),
                    value: Box::new(source),
                    byte_offset: crate::lower::member_token(member),
                    byte_end: 0,
                },
                ast::MemberProp::Computed(c) => Expr::IndexSet {
                    object,
                    index: Box::new(lower_expr(ctx, &c.expr)?),
                    value: Box::new(source),
                    element_offset: 0,
                    byte_offset: crate::lower::member_token(member),
                    byte_end: 0,
                },
                ast::MemberProp::PrivateName(p) => {
                    // `for (o.#f of iter)` — assign each iteration value to the
                    // private field, brand-guarding the receiver (write op) so a
                    // receiver without the field throws TypeError per spec
                    // (test262 elements/privatefieldset-typeerror-6/7).
                    let private_name = format!("#{}", p.name);
                    let object = crate::lower::expr_member::wrap_private_guard(
                        ctx,
                        object,
                        &private_name,
                        crate::lower::expr_member::PRIV_OP_WRITE,
                    );
                    let property =
                        crate::lower::expr_member::private_storage_property(ctx, &private_name);
                    Expr::PropertySet {
                        object,
                        property,
                        value: Box::new(source),
                        byte_offset: crate::lower::member_token(member),
                        byte_end: 0,
                    }
                }
            };
            Ok(vec![Stmt::Expr(assign)])
        }
        ForHeadBinding::AssignPattern { pat } => {
            let tmp_id = ctx.fresh_local();
            let tmp_name = format!("__forhead_{}", tmp_id);
            ctx.locals.push((tmp_name.clone(), tmp_id, Type::Any));
            let mut out = vec![Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: tmp_id,
                name: tmp_name,
                ty: Type::Any,
                mutable: false,
                init: Some(source),
            }];
            out.extend(
                crate::destructuring::lower_destructuring_assignment_stmt_from_local(
                    ctx, pat, tmp_id,
                )?,
            );
            Ok(out)
        }
    }
}

/// Phase B for a `for await` head. A declaration pattern goes straight to
/// the for-of pattern binder, as synchronous `for (const [a] of …)` does: an
/// array pattern takes only the steps it needs from the value's iterator and
/// then closes it. The `ForOfToArray` wrap `for_head_binding_stmts` applies
/// for for-in keys would drain that iterator before binding.
pub(crate) fn for_await_head_binding_stmts(
    ctx: &mut LoweringContext,
    binding: &ForHeadBinding,
    source: Expr,
) -> Result<Vec<Stmt>> {
    if let ForHeadBinding::DeclPattern { pat, var_ids } = binding {
        let mut out = Vec::new();
        let mut var_idx = 0usize;
        crate::lower::emit_for_of_pattern_binding(
            ctx,
            pat,
            source,
            var_ids,
            &mut var_idx,
            &mut out,
        )?;
        return Ok(out);
    }
    for_head_binding_stmts(ctx, binding, source, Type::Any)
}

/// Wrap a desugared for-in loop body so a key that is deleted from the
/// receiver *before it is visited* is skipped, per ECMAScript for-in deletion
/// semantics (EnumerateObjectProperties: "If a property that has not yet been
/// visited during enumeration is deleted, then it will not be visited").
///
/// The keys are snapshotted once (`ForInKeys`), so without this guard a key
/// deleted mid-iteration would still be visited. `obj_id` holds the receiver
/// (spilled to a temp by the caller so it can be re-read each iteration),
/// `keys_id`/`idx_id` the snapshot array and cursor.
///
/// Objects/functions go through `key in obj`, which is `false` for a deleted
/// key and skips it. The `in` operator *throws* on a primitive receiver, so a
/// primitive (whose snapshot holds its own indices and the enumerable keys of
/// its prototype chain) is rechecked through `key in Object(obj)`. Nullish
/// receivers never reach here (empty snapshot).
pub(crate) fn guard_for_in_body(
    obj_id: LocalId,
    keys_id: LocalId,
    idx_id: LocalId,
    body: Vec<Stmt>,
    byte_offset: u32,
) -> Vec<Stmt> {
    let key = || {
        Box::new(Expr::IndexGet {
            element_offset: 0,
            byte_offset,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(keys_id)),
            index: Box::new(Expr::LocalGet(idx_id)),
        })
    };
    let type_is = |name: &str| Expr::Compare {
        byte_offset,
        op: CompareOp::Eq,
        left: Box::new(Expr::TypeOf(Box::new(Expr::LocalGet(obj_id)))),
        right: Box::new(Expr::String(name.to_string())),
    };
    let guard = Expr::Conditional {
        byte_offset,
        condition: Box::new(Expr::Logical {
            byte_offset,
            op: LogicalOp::Or,
            left: Box::new(type_is("object")),
            right: Box::new(type_is("function")),
        }),
        then_expr: Box::new(Expr::In {
            property: key(),
            object: Box::new(Expr::LocalGet(obj_id)),
        }),
        else_expr: Box::new(Expr::In {
            property: key(),
            object: Box::new(Expr::ObjectCoerce(Box::new(Expr::LocalGet(obj_id)))),
        }),
    };
    vec![Stmt::If {
        condition: guard,
        then_branch: body,
        else_branch: None,
    }]
}

/// Resolve the static type of a `for-of` subject expression.
///
/// Shared by the two for-of desugars (`lower/stmt_loops.rs` for module-level
/// statements, `lower_decl/body_stmt.rs` for function bodies), which carried
/// byte-identical copies of this match.
///
/// Issue #302: resolve the iterable type from either a local variable or a
/// class instance field (`this.someMap`) — it was limited to `Ident`, so
/// `for (const [k, v] of this.someMap)` produced a raw Map handle whose
/// `.length` read 0 and the loop body never ran. Issue #311 extends the same
/// treatment to plain object property access (`obj.m` where `obj` is a local
/// with an inferred `Type::Object` shape), which had the identical
/// silently-zero-iterations symptom from a different missing arm.
pub(crate) fn resolve_for_of_iterable_type(
    ctx: &LoweringContext,
    subject: &ast::Expr,
) -> Option<Type> {
    match declared_iterable_type(ctx, subject) {
        None | Some(Type::Any) => new_map_source(ctx, subject).cloned(),
        known => known,
    }
}

/// The `Map` type `new Map(..)` names. `new Map` reads the live global and may
/// construct anything (#11869), so this types no binding: it tells a loop which
/// walk to try, and the loop asks the value at entry (`collection_walk`).
pub(crate) fn new_map_type(ctx: &LoweringContext, init: &ast::Expr) -> Option<Type> {
    let ast::Expr::New(new_expr) = init else {
        return None;
    };
    let ast::Expr::Ident(callee) = new_expr.callee.as_ref() else {
        return None;
    };
    if callee.sym.as_ref() != "Map"
        || ctx.classes_index.contains_key("Map")
        || ctx.shadows_unqualified_global("Map")
        || crate::lower::constructs_written_global(ctx, new_expr)
    {
        return None;
    }
    let of = new_expr.type_args.iter().flat_map(|args| &args.params);
    Some(Type::Generic {
        base: "Map".to_string(),
        type_args: of
            .map(|t| crate::lower_types::extract_ts_type_with_ctx(t, Some(ctx)))
            .collect(),
    })
}

/// The type of the `new Map(..)` that `subject`, a local or an instance field
/// of no known type, was initialized with.
fn new_map_source<'a>(ctx: &'a LoweringContext, subject: &ast::Expr) -> Option<&'a Type> {
    match subject {
        ast::Expr::Ident(ident) => ctx
            .new_map_locals
            .get(&ctx.lookup_local(ident.sym.as_ref())?),
        ast::Expr::Member(member) => {
            let field = match &member.prop {
                ast::MemberProp::Ident(field) => field.sym.to_string(),
                ast::MemberProp::PrivateName(field) => format!("#{}", field.name),
                ast::MemberProp::Computed(_) => return None,
            };
            let class = match member.obj.as_ref() {
                ast::Expr::This(_) => ctx.current_class.clone()?,
                object => match crate::lower_types::infer_type_from_expr(object, ctx) {
                    Type::Named(class) => class,
                    _ => return None,
                },
            };
            ctx.new_map_fields.get(&(class, field))
        }
        _ => None,
    }
}

fn declared_iterable_type(ctx: &LoweringContext, subject: &ast::Expr) -> Option<Type> {
    match subject {
        ast::Expr::Ident(ident) => ctx.lookup_local_type(ident.sym.as_ref()).cloned(),
        ast::Expr::Member(m) => {
            if matches!(m.obj.as_ref(), ast::Expr::This(_)) {
                if let (Some(cls), ast::MemberProp::Ident(p)) = (ctx.current_class.clone(), &m.prop)
                {
                    ctx.lookup_class_field_type(&cls, p.sym.as_ref()).cloned()
                } else {
                    None
                }
            } else if let ast::MemberProp::Ident(p) = &m.prop {
                match crate::lower_types::infer_type_from_expr(&m.obj, ctx) {
                    Type::Object(ot) => ot.properties.get(p.sym.as_ref()).map(|pi| pi.ty.clone()),
                    // Class instance: receiver is `new Example()` or a local
                    // typed `Example`. Consult the same class_field_types
                    // registry the `this.<field>` arm uses (populated for #302).
                    Type::Named(cls) => ctx.lookup_class_field_type(&cls, p.sym.as_ref()).cloned(),
                    _ => None,
                }
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Does `ty` prove the value is a `Map` / a `Set`?
///
/// Issue #542/#543: a `Map<K, V> | undefined` parameter narrows to a Map after
/// `if (!m) return;`, but the narrowing is not propagated into the type, so the
/// union arm has to be accepted here too.
pub(crate) fn type_proves_collection(ty: Option<&Type>, base_name: &str) -> bool {
    let is_base = |t: &Type| matches!(t, Type::Generic { base, .. } if base == base_name);
    match ty {
        Some(t) if is_base(t) => true,
        Some(Type::Union(variants)) => variants.iter().any(is_base),
        _ => false,
    }
}
