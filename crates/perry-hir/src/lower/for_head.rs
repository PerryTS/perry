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
            let ast::MemberProp::Ident(field) = &member.prop else {
                return None;
            };
            let class = match member.obj.as_ref() {
                ast::Expr::This(_) => ctx.current_class.clone()?,
                object => match crate::lower_types::infer_type_from_expr(object, ctx) {
                    Type::Named(class) => class,
                    _ => return None,
                },
            };
            ctx.new_map_fields.get(&(class, field.sym.to_string()))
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

/// Head shapes the Map index fast path can bind directly out of the flat
/// entries buffer, skipping the `MapEntries` materialisation.
///
/// Shared by the two for-of desugars, which carried identical copies.
///
/// * `for (const [k, v] of m)`, `for (const [k] of m)`, `for (const [, v] of m)`
///   — each non-empty slot read with `MapEntryKeyAt` / `MapEntryValueAt`.
/// * `for (const e of m)` — one fresh `[k, v]` pair per step, exactly what the
///   language says the default Map iterator yields.
///
/// The single-ident arm is a **correctness** fix as much as a performance one:
/// `MapEntries` snapshots the whole Map up front, so before it was accepted
/// here `for (const e of m) { m.set(…) }` never saw its own append and
/// `m.delete(…)` never removed an entry the loop had not reached, both of
/// which node observes. Nested patterns, object patterns and defaults still
/// fall through so their destructuring semantics stay correct.
pub(crate) fn map_index_fast_path_head(left: &ast::ForHead) -> bool {
    let ast::ForHead::VarDecl(var_decl) = left else {
        return false;
    };
    let Some(decl) = var_decl.decls.first() else {
        return false;
    };
    match &decl.name {
        ast::Pat::Ident(_) => true,
        ast::Pat::Array(pat) => {
            (pat.elems.len() == 1 || pat.elems.len() == 2)
                && pat
                    .elems
                    .iter()
                    .all(|e| e.is_none() || matches!(e, Some(ast::Pat::Ident(_))))
        }
        _ => false,
    }
}

/// The `[key, value]` pair a single-ident Map for-of head binds each step.
///
/// One fresh 2-element Array per iteration, read out of the entries buffer at
/// the (delete-corrected) loop index — the same allocation node's Map iterator
/// makes, and live where the `MapEntries` materialisation it replaces was a
/// snapshot.
pub(crate) fn map_entry_pair(arr_id: LocalId, idx_id: LocalId) -> Expr {
    Expr::Array(
        vec![
            Expr::MapEntryKeyAt {
                map: Box::new(Expr::LocalGet(arr_id)),
                idx: Box::new(Expr::LocalGet(idx_id)),
            },
            Expr::MapEntryValueAt {
                map: Box::new(Expr::LocalGet(arr_id)),
                idx: Box::new(Expr::LocalGet(idx_id)),
            },
        ],
        None,
    )
}

/// Rewrite `for (… of m.values() / m.keys() / m.entries())` into the
/// equivalent direct-collection `for-of` so it reaches the delete-safe index
/// fast path below instead of the generic iterator protocol.
///
/// # Why
///
/// `for (const [k, v] of m)` is lowered to an index walk over the Map's flat
/// entries buffer and allocates nothing per step. Reaching the same entries
/// through `m.values()` produced a **Map iterator object** instead, and every
/// `.next()` on one builds a fresh `{ value, done }` result — an object, two
/// key strings, a keys array and a shape install, five heap allocations per
/// element, plus the allocation-driven collections that follow. On a 500 000
/// entry Map that is 805 ms against the direct form's 5 ms.
///
/// # What is rewritten, and what is not
///
/// The rewrite is gated on the receiver's static type proving `Map` / `Set`,
/// because the rewritten head is only equivalent for a real collection: on
/// anything else `for (const [, v] of x)` destructures each element rather
/// than reading entry values.
///
/// | subject | head | becomes |
/// |---|---|---|
/// | `m.entries()` | any [`map_index_fast_path_head`] shape | `for (<head> of m)` |
/// | `m.keys()` | plain ident `k` | `for (const [k] of m)` |
/// | `m.values()` | plain ident `v` | `for (const [, v] of m)` |
/// | `s.values()` / `s.keys()` | plain ident | `for (<head> of s)` |
///
/// `m.keys()` / `m.values()` with a destructuring head are left alone — `for
/// (const [a, b] of m.values())` destructures the *value*, which the rewritten
/// form would not do. `s.entries()` is left alone because it yields `[v, v]`
/// pairs, which `for (… of s)` does not. `for await` is left alone. Every
/// remaining head shape is left alone too, because the Map/Set *fallback* is a
/// `MapEntries` / `SetValues` materialisation — a snapshot, where the iterator
/// object is live — so rewriting onto it would change what a body that mutates
/// the collection observes.
///
/// # Divergences this does NOT introduce
///
/// A patched `Map.prototype.values`, a patched
/// `Map.prototype[Symbol.iterator]`, and an own-instance `values` shadow are
/// **already** ignored by Perry before this rewrite (verified against the node
/// oracle at the parent commit); the direct `for (… of m)` fast path has the
/// same property. A `class MyMap extends Map` receiver types as `Type::Named`,
/// not `Type::Generic`, so an overriding subclass method is never rewritten.
pub(crate) fn rewrite_collection_view_for_of(
    ctx: &LoweringContext,
    stmt: &ast::ForOfStmt,
) -> Option<ast::ForOfStmt> {
    if stmt.is_await {
        return None;
    }
    let ast::Expr::Call(call) = &*stmt.right else {
        return None;
    };
    if !call.args.is_empty() {
        return None;
    }
    let ast::Callee::Expr(callee) = &call.callee else {
        return None;
    };
    let ast::Expr::Member(member) = &**callee else {
        return None;
    };
    let ast::MemberProp::Ident(view) = &member.prop else {
        return None;
    };
    let view = view.sym.as_ref();
    if !matches!(view, "values" | "keys" | "entries") {
        return None;
    }
    let receiver_ty = resolve_for_of_iterable_type(ctx, &member.obj);
    let is_map = type_proves_collection(receiver_ty.as_ref(), "Map");
    let is_set = type_proves_collection(receiver_ty.as_ref(), "Set");

    let ast::ForHead::VarDecl(var_decl) = &stmt.left else {
        return None;
    };
    if var_decl.decls.len() != 1 {
        return None;
    }
    let decl = var_decl.decls.first()?;

    // Every arm below must land on a head shape the index fast path actually
    // accepts. That is not tidiness: the *fallbacks* for a Map/Set for-of are
    // `MapEntries` / `SetValues`, which materialise the whole collection up
    // front. Rewriting onto one of those would trade a live iteration for a
    // snapshot, so `for (const e of m.entries()) { m.set(…) }` would stop
    // seeing appended entries. Shapes the fast path would decline keep the
    // (slower, lazy, correct) iterator-object path instead.
    let left = if is_set {
        // Set: `keys()` and `values()` both yield the element, exactly what
        // `for (… of s)` binds — and the Set fast path takes a plain ident.
        // `entries()` yields `[v, v]`, which `for (… of s)` does not.
        match (view, &decl.name) {
            ("values" | "keys", ast::Pat::Ident(_)) => stmt.left.clone(),
            _ => return None,
        }
    } else if is_map {
        match view {
            // `for (… of m.entries())` and `for (… of m)` are the same
            // iteration in the language, for every head the index fast path
            // accepts.
            "entries" => {
                if !map_index_fast_path_head(&stmt.left) {
                    return None;
                }
                stmt.left.clone()
            }
            "keys" | "values" => {
                let ast::Pat::Ident(binding) = &decl.name else {
                    return None;
                };
                let slot = Some(ast::Pat::Ident(binding.clone()));
                let elems = if view == "keys" {
                    vec![slot]
                } else {
                    vec![None, slot]
                };
                let mut rewritten = (**var_decl).clone();
                rewritten.decls[0].name = ast::Pat::Array(ast::ArrayPat {
                    span: binding.id.span,
                    elems,
                    optional: false,
                    type_ann: None,
                });
                ast::ForHead::VarDecl(Box::new(rewritten))
            }
            _ => return None,
        }
    } else {
        return None;
    };

    Some(ast::ForOfStmt {
        span: stmt.span,
        is_await: false,
        left,
        right: member.obj.clone(),
        body: stmt.body.clone(),
    })
}

/// Build the cursor control for the Map/Set `for-of` fast path.
///
/// The fast path walks the backing entries buffer by RAW index (`arr_id`
/// holds the collection, `idx_id` the cursor). Two things can happen to the
/// raw layout while the body runs:
///
/// * a `delete` tombstones an entry in place (#9020) — raw indices are
///   stable, the cursor only has to step over the hole;
/// * a squeeze (`delete` past the tombstone threshold, `set` at capacity,
///   `clear`) moves survivors to lower raw indices — the cursor must move
///   down by exactly the number of removed slots below it.
///
/// Both are answered by ONE runtime call per step, `js_map_cursor_next` /
/// `js_set_cursor_next`: it rebases the cursor through the collection's
/// compaction log (every squeeze since the epoch the loop last recorded) and
/// returns the next live raw index, or `-1` when the extent is exhausted.
/// The loop keeps the epoch it last synchronised with in a state temp. Cost
/// per step is O(holes stepped over); nothing here is O(n), and nothing here
/// compacts — the reader-side "self-heal" compaction that preceded this made
/// a delete-during-`for…of` loop O(n) per delete and, when more than one
/// hole was squeezed at once, its `cursor-1` recovery skipped entries.
///
/// Returns `(init_lets, condition, body_prefix)`:
/// - `init_lets` — declare the state temps; push BEFORE the `for`.
/// - `condition` — replaces `idx < size`: rebases + advances `idx_id` and
///   yields whether an entry is available.
/// - `body_prefix` — empty; kept so both desugars keep their shape.
pub(crate) fn map_set_delete_safe_for_of(
    ctx: &mut LoweringContext,
    arr_id: LocalId,
    idx_id: LocalId,
    is_set: bool,
    byte_offset: u32,
) -> (Vec<Stmt>, Expr, Vec<Stmt>) {
    let ep_id = ctx.fresh_local(); // compaction epoch last synchronised with
    let nx_id = ctx.fresh_local(); // js_*_cursor_next result
    let (next_fn, epoch_fn) = if is_set {
        ("js_set_cursor_next", "js_set_compaction_epoch")
    } else {
        ("js_map_cursor_next", "js_map_compaction_epoch")
    };
    let extern_call = |name: &str, args: Vec<Expr>| -> Expr {
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: name.to_string(),
                param_types: Vec::new(),
                return_type: Type::Number,
            }),
            args,
            type_args: Vec::new(),
            byte_offset,
            callee_text: None,
        }
    };
    // nx = cursor_next(coll, idx, ep); ep = epoch(coll); idx = nx; nx >= 0
    let condition = Expr::Sequence(vec![
        Expr::LocalSet(
            nx_id,
            Box::new(extern_call(
                next_fn,
                vec![
                    Expr::LocalGet(arr_id),
                    Expr::LocalGet(idx_id),
                    Expr::LocalGet(ep_id),
                ],
            )),
        ),
        Expr::LocalSet(
            ep_id,
            Box::new(extern_call(epoch_fn, vec![Expr::LocalGet(arr_id)])),
        ),
        Expr::LocalSet(idx_id, Box::new(Expr::LocalGet(nx_id))),
        Expr::Compare {
            byte_offset,
            op: CompareOp::Ge,
            left: Box::new(Expr::LocalGet(nx_id)),
            right: Box::new(Expr::Number(0.0)),
        },
    ]);
    let mk_let = |id: LocalId, tag: &str, init: Expr| Stmt::Let {
        lexical: false,
        byte_offset,
        id,
        name: format!("__miter_{}_{}", tag, id),
        ty: Type::Number,
        mutable: true,
        init: Some(init),
    };
    let init_lets = vec![
        mk_let(ep_id, "ep", Expr::Number(0.0)),
        mk_let(nx_id, "nx", Expr::Number(0.0)),
    ];
    (init_lets, condition, Vec::new())
}
