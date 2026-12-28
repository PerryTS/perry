use super::for_await::lower_runtime_for_await_iterator_body;
use super::*;
use crate::lower::{lazy_or_index_elem, wrap_lazy_for_of_body_close_on_throw};

mod iterator_protocol;

/// Lower a `for…of` / `for await…of` statement inside a function body.
pub(super) fn lower_for_of_stmt(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    for_of_stmt: &ast::ForOfStmt,
) -> Result<Vec<Stmt>> {
    if ctx.is_native_file {
        let counted = ast::Stmt::For(crate::native_mode::counted_for_of(for_of_stmt));
        return lower_body_stmt(ctx, &counted);
    }
    let mut result = Vec::new();
    // A short array literal: a counted loop over its elements
    // (`lower::for_of_guard`).
    if let Some(stmts) = crate::lower::lower_body_literal_for_of(ctx, for_of_stmt)? {
        result.extend(stmts);
        return Ok(result);
    }

    if let Some(stmts) = iterator_protocol::lower_iterator_protocol_for_of(ctx, stmt, for_of_stmt)?
    {
        return Ok(stmts);
    }

    // Desugar for-of to a regular for loop (same as in lower_stmt).
    // Push a block scope so loop variables and internal temporaries don't leak.
    let for_scope_mark = ctx.push_block_scope();

    // Detect string iteration BEFORE lowering — each iteration yields a
    // 1-char string via str[i] rather than an array element.
    let is_string_iter = crate::lower::is_ast_string_expr(ctx, &for_of_stmt.right);

    let arr_expr = lower_expr(ctx, &for_of_stmt.right)?;

    let iterable_type: Option<Type> =
        crate::lower::resolve_for_of_iterable_type(ctx, &for_of_stmt.right);
    let is_iterable_typed_array =
        crate::lower::for_of_guard::is_numeric_typed_array(iterable_type.as_ref());
    let proven_array = match &iterable_type {
        Some(Type::Array(_)) => true,
        Some(Type::Generic { base, .. }) => base == "Array",
        _ => false,
    };
    let needs_runtime_iterator = !is_string_iter && !is_iterable_typed_array && !proven_array;
    if for_of_stmt.is_await && needs_runtime_iterator {
        ctx.pop_block_scope(for_scope_mark);
        return lower_runtime_for_await_iterator_body(ctx, for_of_stmt, arr_expr);
    }
    // Ordinary arrays and collections share the same synchronous IteratorRecord.
    let use_lazy_iter = needs_runtime_iterator || (proven_array && !for_of_stmt.is_await);
    let arr_expr = if is_iterable_typed_array {
        crate::lower::for_of_guard::admitted_typed_array_holder(
            ctx,
            arr_expr,
            &mut result,
            for_of_stmt.span.lo.0,
        )
    } else if use_lazy_iter {
        arr_expr
    } else if is_string_iter {
        Expr::ForOfToArray(Box::new(arr_expr))
    } else {
        arr_expr
    };

    let inferred_elem_type: Option<Type> = match &iterable_type {
        Some(Type::Array(elem)) => Some((**elem).clone()),
        Some(Type::Generic { base, type_args }) if base == "Array" && type_args.len() == 1 => {
            Some(type_args[0].clone())
        }
        _ => None,
    };
    let holder_type = if is_string_iter && !use_lazy_iter {
        Type::Array(Box::new(Type::String))
    } else if use_lazy_iter || is_iterable_typed_array {
        Type::Any
    } else if let Some(ref elem) = inferred_elem_type {
        Type::Array(Box::new(elem.clone()))
    } else {
        Type::Array(Box::new(Type::Any))
    };
    let item_hir_type = if is_string_iter {
        Type::String
    } else if is_iterable_typed_array {
        Type::Any // Numbers only when the admission held
    } else if let Some(elem) = inferred_elem_type {
        elem
    } else {
        Type::Any
    };

    let arr_id = ctx.fresh_local();
    let idx_id = ctx.fresh_local();
    ctx.locals
        .push((format!("__arr_{}", arr_id), arr_id, holder_type.clone()));
    ctx.locals
        .push((format!("__idx_{}", idx_id), idx_id, Type::Number));
    // Lazy path: `arr_id` holds the iterator, `result_id` the last next().
    let result_id = ctx.fresh_local();
    if use_lazy_iter {
        ctx.locals
            .push((format!("__result_{}", result_id), result_id, Type::Any));
    }
    let mut record = use_lazy_iter.then(|| {
        crate::iterator_record::IteratorRecordPlan::new_typed(
            ctx,
            arr_expr.clone(),
            if proven_array {
                Type::Array(Box::new(item_hir_type.clone()))
            } else {
                Type::Any
            },
            &mut result,
            for_of_stmt.span.lo.0,
        )
    });
    let arr_expr = record
        .as_mut()
        .map_or(arr_expr, |r| r.guarded_get_iterator(arr_id));
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: stmt.span().lo.0,
        id: arr_id,
        name: format!("__arr_{}", arr_id),
        ty: holder_type.clone(),
        mutable: false,
        init: Some(arr_expr),
    });
    let collection_types = if needs_runtime_iterator {
        crate::lower::collection_binding_types(ctx, for_of_stmt)
    } else {
        Vec::new()
    };
    // IMPORTANT: Define iteration variables BEFORE lowering the body
    let item_id = ctx.fresh_local();
    ctx.locals.push((
        format!("__item_{}", item_id),
        item_id,
        item_hir_type.clone(),
    ));

    // Pre-define all variables from the pattern
    let var_ids: Vec<(String, u32)> = match &for_of_stmt.left {
        ast::ForHead::VarDecl(var_decl) => {
            if let Some(decl) = var_decl.decls.first() {
                match &decl.name {
                    ast::Pat::Ident(ident) => {
                        let name = ident.id.sym.to_string();
                        let id = ctx.define_head_binding(
                            var_decl.kind == ast::VarDeclKind::Var,
                            &name,
                            item_hir_type.clone(),
                            ident.id.span,
                        );
                        vec![(name, id)]
                    }
                    ast::Pat::Array(_) => {
                        let mut ids = Vec::new();
                        crate::lower::collect_head_pattern_leaves(
                            ctx,
                            &decl.name,
                            var_decl.kind == ast::VarDeclKind::Var,
                            &mut ids,
                        );
                        ids
                    }
                    ast::Pat::Object(_) => {
                        let mut ids = Vec::new();
                        crate::lower::collect_head_pattern_leaves(
                            ctx,
                            &decl.name,
                            var_decl.kind == ast::VarDeclKind::Var,
                            &mut ids,
                        );
                        ids
                    }
                    _ => {
                        let name = get_binding_name(&decl.name)?;
                        let id = ctx.define_head_binding(
                            var_decl.kind == ast::VarDeclKind::Var,
                            &name,
                            Type::Any,
                            decl.name.span(),
                        );
                        vec![(name, id)]
                    }
                }
            } else {
                return Err(anyhow!("for-of requires a variable declaration"));
            }
        }
        ast::ForHead::Pat(_) => Vec::new(),
        _ => return Err(anyhow!("Unsupported for-of left-hand side")),
    };
    ctx.type_collection_bindings(result_id, &var_ids, collection_types);
    // `for (const x of …) { x = 1; }` → TypeError.
    ctx.mark_head_immutable(&for_of_stmt.left, &var_ids);

    // `for (<expr-or-pattern> of …)` heads: resolve the target
    // before the body (see lower/stmt_loops.rs).
    let pat_head_binding = if matches!(&for_of_stmt.left, ast::ForHead::Pat(_)) {
        Some(crate::lower::predefine_for_head(
            ctx,
            &for_of_stmt.left,
            item_hir_type.clone(),
        )?)
    } else {
        None
    };

    // NOW lower the body
    let mut loop_body = lower_body_stmt(ctx, &for_of_stmt.body)?;

    // Build binding statements using pre-defined variable IDs
    // IteratorValue errors do not close; binding errors do.
    let binding_value = if use_lazy_iter
        && match &for_of_stmt.left {
            ast::ForHead::VarDecl(decl) => decl
                .decls
                .first()
                .is_some_and(|d| !matches!(d.name, ast::Pat::Ident(_))),
            ast::ForHead::Pat(_) => true,
            _ => false,
        } {
        let id = ctx.fresh_local();
        ctx.locals
            .push((format!("__forof_value_{id}"), id, Type::Any));
        Some(id)
    } else {
        None
    };
    let binding_stmts = match &for_of_stmt.left {
        ast::ForHead::VarDecl(var_decl) => {
            if let Some(decl) = var_decl.decls.first() {
                // `for await (const x of arr)`: spec ECMA-262 §14.7.5.10
                // — each iteration awaits the value yielded by the
                // iterator. For plain-array iterables (the common
                // shape; the iterator-protocol path above already
                // handles `for await ... of asyncGen()`), wrap the
                // per-element `arr[i]` access in `Expr::Await` so a
                // `Promise.resolve(n)` element is unwrapped to `n`
                // before binding. Without this, `for await (const x of
                // [Promise.resolve(1), …]) sum += x` binds `x` to a
                // raw Promise object and `sum += x` produces NaN.
                // Mirrors the same fix in `lower.rs::lower_stmt`'s
                // module-init for-of arm. `use_lazy_iter` implies
                // `!is_await`, so the await arm is always the index path.
                let item_expr = if for_of_stmt.is_await {
                    let raw_item_expr = Expr::index_get_at(
                        Box::new(Expr::LocalGet(arr_id)),
                        Box::new(Expr::LocalGet(idx_id)),
                        for_of_stmt.span.lo.0,
                    );
                    Expr::Await(Box::new(raw_item_expr), for_of_stmt.span.lo.0)
                } else {
                    if let Some(id) = binding_value {
                        Expr::LocalGet(id)
                    } else {
                        lazy_or_index_elem(
                            use_lazy_iter,
                            arr_id,
                            idx_id,
                            result_id,
                            for_of_stmt.span.lo.0,
                        )
                    }
                };

                match &decl.name {
                    ast::Pat::Ident(_) => {
                        let (name, id) = var_ids[0].clone();
                        vec![Stmt::Let {
                            lexical: false,
                            byte_offset: stmt.span().lo.0,
                            id,
                            name,
                            ty: item_hir_type.clone(),
                            mutable: ctx.var_hoisted_ids.contains(&id),
                            init: Some(item_expr),
                        }]
                    }
                    ast::Pat::Array(_) => {
                        let mut stmts = Vec::new();
                        let mut var_idx = 0usize;
                        emit_for_of_pattern_binding(
                            ctx,
                            &decl.name,
                            item_expr,
                            &var_ids,
                            &mut var_idx,
                            &mut stmts,
                        )?;
                        stmts
                    }
                    ast::Pat::Object(_) => {
                        let mut stmts = Vec::new();
                        let mut var_idx = 0usize;
                        emit_for_of_pattern_binding(
                            ctx,
                            &decl.name,
                            item_expr,
                            &var_ids,
                            &mut var_idx,
                            &mut stmts,
                        )?;
                        stmts
                    }
                    _ => {
                        let (name, id) = var_ids[0].clone();
                        vec![Stmt::Let {
                            lexical: false,
                            byte_offset: stmt.span().lo.0,
                            id,
                            name,
                            ty: Type::Any,
                            mutable: ctx.var_hoisted_ids.contains(&id),
                            init: Some(lazy_or_index_elem(
                                use_lazy_iter,
                                arr_id,
                                idx_id,
                                result_id,
                                for_of_stmt.span.lo.0,
                            )),
                        }]
                    }
                }
            } else {
                return Err(anyhow!("for-of requires a variable declaration"));
            }
        }
        ast::ForHead::Pat(_) => {
            let binding = pat_head_binding
                .as_ref()
                .ok_or_else(|| anyhow!("for-of pattern head not pre-resolved"))?;
            let mut source = if let Some(id) = binding_value {
                Expr::LocalGet(id)
            } else {
                lazy_or_index_elem(
                    use_lazy_iter,
                    arr_id,
                    idx_id,
                    result_id,
                    for_of_stmt.span.lo.0,
                )
            };
            if for_of_stmt.is_await && !use_lazy_iter {
                source = Expr::Await(Box::new(source), for_of_stmt.span.lo.0);
            }
            crate::lower::for_head_binding_stmts(ctx, binding, source, item_hir_type.clone())?
        }
        _ => return Err(anyhow!("Unsupported for-of left-hand side")),
    };

    if use_lazy_iter {
        let mut full_body = Vec::new();
        let mut guarded_stmts = Vec::new();
        if let Some(id) = binding_value {
            full_body.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id,
                name: format!("__forof_value_{id}"),
                ty: Type::Any,
                mutable: ctx.var_hoisted_ids.contains(&id),
                init: Some(Expr::LocalGet(result_id)),
            });
            guarded_stmts.extend(binding_stmts);
        } else {
            full_body.extend(binding_stmts);
        }
        guarded_stmts.extend(loop_body);
        full_body.push(wrap_lazy_for_of_body_close_on_throw(
            ctx,
            arr_id,
            for_of_stmt.span.lo.0,
            guarded_stmts,
        ));
        result.extend(
            record
                .as_ref()
                .unwrap()
                .drive(ctx, arr_id, result_id, full_body),
        );
        ctx.pop_block_scope(for_scope_mark);
        return Ok(result);
    }
    // Prepend the binding statements to the loop body
    for (i, stmt) in binding_stmts.into_iter().enumerate() {
        loop_body.insert(i, stmt);
    }

    // Map/Set fast path re-derives the cursor each iteration so a mid-loop
    // `delete` (which compacts the entries array) can't skip an entry
    // (#6075). Array/String/iterator paths keep `idx < length`.
    let condition = Expr::Compare {
        byte_offset: for_of_stmt.span.lo.0,
        op: CompareOp::Lt,
        left: Box::new(Expr::LocalGet(idx_id)),
        right: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: for_of_stmt.span.lo.0,
            object: Box::new(Expr::LocalGet(arr_id)),
            property: "length".to_string(),
        }),
    };
    // Create the for loop
    //
    // #7766: `Integer(0)`, not `Number(0.0)` — same shape as a
    // user-written `let i = 0`, and the same change as the module-init
    // for-of desugar (`lower/stmt_loops.rs`). The integer-local
    // collector seeds on the literal kind, so a `Number(0.0)` counter
    // never gets a canonical i32 slot and every i32-counter loop
    // optimization silently declines the `for…of` spelling.
    result.push(Stmt::For {
        init: Some(Box::new(Stmt::Let {
            lexical: false,
            byte_offset: stmt.span().lo.0,
            id: idx_id,
            name: format!("__idx_{}", idx_id),
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Integer(0)),
        })),
        condition: Some(condition),
        update: Some(Expr::Update {
            id: idx_id,
            op: UpdateOp::Increment,
            prefix: true,
        }),
        body: loop_body,
    });
    ctx.pop_block_scope(for_scope_mark);

    Ok(result)
}
