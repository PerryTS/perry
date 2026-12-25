use super::*;

/// Lower a C-style `for` statement inside a function body.
pub(super) fn lower_for_stmt(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    for_stmt: &ast::ForStmt,
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    // Push a block scope covering init/test/update/body, so
    // `for (let i = 0; ...)` bindings don't leak to the enclosing scope.
    let for_scope_mark = ctx.push_block_scope();
    let init = if let Some(init) = &for_stmt.init {
        match init {
            ast::VarDeclOrExpr::VarDecl(var_decl) => {
                let is_var = var_decl.kind == ast::VarDeclKind::Var;
                let is_const = var_decl.kind == ast::VarDeclKind::Const;
                if is_var {
                    for decl in var_decl.decls.iter() {
                        if let Some(init_ast) = decl.init.as_ref() {
                            result.extend(predeclare_implicit_assignment_targets(ctx, init_ast));
                        }
                        // A destructuring declarator (`for (var {a} = o; …)`)
                        // routes through the shared pattern-binding helper
                        // rather than `get_binding_name`, which only handles
                        // plain idents. The bound ids are var-hoisted so they
                        // escape the for's block scope, matching plain
                        // `var`-decl destructuring.
                        if is_destructuring_pattern(&decl.name) {
                            let init_expr = decl
                                .init
                                .as_ref()
                                .map(|e| lower_expr(ctx, e))
                                .transpose()?
                                .ok_or_else(|| anyhow!("Destructuring requires an initializer"))?;
                            let stmts = crate::destructuring::lower_pattern_binding(
                                ctx,
                                &decl.name,
                                init_expr,
                                &crate::lower::for_init_source(decl),
                                true,
                                true,
                            )?;
                            for stmt in &stmts {
                                if let Stmt::Let { id, .. } = stmt {
                                    ctx.var_hoisted_ids.insert(*id);
                                }
                            }
                            result.extend(stmts);
                            continue;
                        }
                        let name = get_binding_name(&decl.name)?;
                        let init_expr =
                            decl.init.as_ref().map(|e| lower_expr(ctx, e)).transpose()?;
                        let id = if init_expr.is_some() {
                            ctx.var_declarator_target(&name, Type::Any)
                        } else {
                            ctx.var_binding(&name, Type::Any)
                        };
                        ctx.record_local_source_span(id, decl.name.span());
                        result.push(Stmt::Let {
                            lexical: false,
                            byte_offset: stmt.span().lo.0,
                            id,
                            name,
                            ty: Type::Any,
                            mutable: true,
                            init: init_expr,
                        });
                    }
                    None
                } else {
                    // A multi-declarator lexical head cannot fit in the
                    // HIR's single `For::init` slot. Lower the complete
                    // head into the loop-scoped prelude in source order,
                    // registering each binding before the next
                    // initializer is lowered.
                    //
                    // #9106 carve-out: when hoisting the tail around a
                    // literal-initialized first declarator is provably
                    // unobservable, keep that declarator in `For::init`
                    // — the versioned counted-loop matchers key their
                    // counter on it (`for (let i = 0, len = arr.length;
                    // i < len; i++)`).
                    let first_decl_keeps_init_slot = var_decl.decls.len() == 1
                        || crate::lower_decl::for_head_first_decl_keeps_init_slot(&var_decl.decls);
                    for decl in
                        var_decl
                            .decls
                            .iter()
                            .skip(if first_decl_keeps_init_slot { 1 } else { 0 })
                    {
                        if let Some(init_ast) = decl.init.as_ref() {
                            result.extend(predeclare_implicit_assignment_targets(ctx, init_ast));
                        }
                        // `for (let {a} = o, i = 0; …)` — a destructuring
                        // declarator binds via the shared helper into the
                        // pre-loop init block.
                        if is_destructuring_pattern(&decl.name) {
                            let init_expr = decl
                                .init
                                .as_ref()
                                .map(|e| lower_expr(ctx, e))
                                .transpose()?
                                .ok_or_else(|| anyhow!("Destructuring requires an initializer"))?;
                            let stmts = crate::destructuring::lower_pattern_binding(
                                ctx,
                                &decl.name,
                                init_expr,
                                &crate::lower::for_init_source(decl),
                                !is_const,
                                false,
                            )?;
                            for stmt in &stmts {
                                crate::lower_decl::collect_let_decls_in_stmt(
                                    stmt,
                                    &mut ctx.classic_for_lexical_bindings,
                                );
                            }
                            result.extend(stmts);
                            continue;
                        }
                        let name = get_binding_name(&decl.name)?;
                        let init_expr =
                            decl.init.as_ref().map(|e| lower_expr(ctx, e)).transpose()?;
                        // #7547: same type computation as an ordinary
                        // `let`/`const`, not a hardcoded `Any`.
                        let ty = crate::destructuring::for_init_decl_type(ctx, decl);
                        let id =
                            ctx.define_local_spanned(name.clone(), ty.clone(), decl.name.span());
                        if is_const {
                            ctx.mark_local_immutable(id);
                        }
                        ctx.classic_for_lexical_bindings.insert(id);
                        result.push(Stmt::Let {
                            lexical: false,
                            byte_offset: stmt.span().lo.0,
                            id,
                            name,
                            ty,
                            mutable: true,
                            init: init_expr,
                        });
                    }
                    if !first_decl_keeps_init_slot {
                        None
                    } else if let Some(decl) = var_decl.decls.first() {
                        if let Some(init_ast) = decl.init.as_ref() {
                            result.extend(predeclare_implicit_assignment_targets(ctx, init_ast));
                        }
                        // A destructuring first-declarator can't be a single
                        // `Stmt::Let` (it lowers to several binds), so emit it
                        // into the pre-loop init block and leave the for's own
                        // init empty. It still runs exactly once before the
                        // first test, preserving for-init semantics.
                        if is_destructuring_pattern(&decl.name) {
                            let init_expr = decl
                                .init
                                .as_ref()
                                .map(|e| lower_expr(ctx, e))
                                .transpose()?
                                .ok_or_else(|| anyhow!("Destructuring requires an initializer"))?;
                            let stmts = crate::destructuring::lower_pattern_binding(
                                ctx,
                                &decl.name,
                                init_expr,
                                &crate::lower::for_init_source(decl),
                                !is_const,
                                false,
                            )?;
                            for stmt in &stmts {
                                crate::lower_decl::collect_let_decls_in_stmt(
                                    stmt,
                                    &mut ctx.classic_for_lexical_bindings,
                                );
                            }
                            result.extend(stmts);
                            None
                        } else {
                            let name = get_binding_name(&decl.name)?;
                            let init_expr =
                                decl.init.as_ref().map(|e| lower_expr(ctx, e)).transpose()?;
                            // #7547: the loop variable of
                            // `for (let j = 0; …)`. Typing it is what
                            // unblocks every expression computed from
                            // it — see `for_init_decl_type`.
                            let ty = crate::destructuring::for_init_decl_type(ctx, decl);
                            let id = ctx.define_local_spanned(
                                name.clone(),
                                ty.clone(),
                                decl.name.span(),
                            );
                            if is_const {
                                ctx.mark_local_immutable(id);
                            }
                            Some(Box::new(Stmt::Let {
                                lexical: false,
                                byte_offset: stmt.span().lo.0,
                                id,
                                name,
                                ty,
                                mutable: true,
                                init: init_expr,
                            }))
                        }
                    } else {
                        None
                    }
                }
            }
            ast::VarDeclOrExpr::Expr(expr) => {
                result.extend(predeclare_implicit_assignment_targets(ctx, expr));
                Some(Box::new(Stmt::Expr(lower_expr(ctx, expr)?)))
            }
        }
    } else {
        None
    };
    let condition = for_stmt
        .test
        .as_ref()
        .map(|e| lower_expr(ctx, e))
        .transpose()?;
    let update = for_stmt
        .update
        .as_ref()
        .map(|e| lower_expr(ctx, e))
        .transpose()?;
    let body = lower_control_body_stmt(ctx, &for_stmt.body)?;
    // `for (i = 0; i < holder.arr.length; i++) … holder.arr[i] …`
    // repeats a by-name property lookup every iteration AND keeps the
    // loop out of the packed-array machinery entirely, since that
    // matcher wants a bare local. Hoisting the receiver read is worth
    // 20.58 ns/iteration versus 0.50 hand-hoisted (node: 0.54). The
    // pass refuses unless the read is provably side-effect free and
    // the loop cannot rebind or write it — see the module docs.
    let lowered_for = finish_for_with_property_array_hoist(ctx, init, condition, update, body);
    ctx.pop_block_scope(for_scope_mark);
    result.extend(lowered_for);

    Ok(result)
}
