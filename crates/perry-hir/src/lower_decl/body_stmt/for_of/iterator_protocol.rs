use super::*;
use crate::lower::stmt_loops::for_await_targets::{
    is_fs_dir_for_await_target, is_node_readable_expr, is_readline_interface_for_await_target,
};
use crate::lower::{lazy_iter_for_stmts, wrap_lazy_for_of_body_close_on_throw};
use crate::lower_decl::helpers::{
    async_iterator_method_call, is_filehandle_readlines_for_await_target,
};

/// Iterator-protocol path for generator function calls.
///
/// Detect: `for [await] (const x of genFunc(...))` where genFunc is
/// function* / async function*. Without this path the for-of falls
/// through to the array-index desugar which segfaults on a real
/// iterator object. Mirrors `lower::lower_stmt`'s ForOf branch.
/// `None` declines this path and leaves driver selection to `lower_for_of_stmt`.
pub(super) fn lower_iterator_protocol_for_of(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    for_of_stmt: &ast::ForOfStmt,
) -> Result<Option<Vec<Stmt>>> {
    let mut result = Vec::new();
    let is_generator_call = if let ast::Expr::Call(call) = &*for_of_stmt.right {
        if let ast::Callee::Expr(callee_expr) = &call.callee {
            if let ast::Expr::Ident(ident) = &**callee_expr {
                ctx.generator_func_names.contains(ident.sym.as_ref())
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    let callee_is_async_gen = if let ast::Expr::Call(call) = &*for_of_stmt.right {
        if let ast::Callee::Expr(callee_expr) = &call.callee {
            if let ast::Expr::Ident(ident) = &**callee_expr {
                ctx.async_generator_func_names.contains(ident.sym.as_ref())
            } else {
                false
            }
        } else {
            false
        }
    } else {
        false
    };
    let needs_await = for_of_stmt.is_await || callee_is_async_gen;

    let is_timer_promises_interval_call = for_of_stmt.is_await
        && if let ast::Expr::Call(call) = &*for_of_stmt.right {
            if let ast::Callee::Expr(callee_expr) = &call.callee {
                match &**callee_expr {
                    ast::Expr::Ident(ident) => {
                        ctx.lookup_native_module(ident.sym.as_ref()).is_some_and(
                            |(module, method)| {
                                module.strip_prefix("node:").unwrap_or(module) == "timers/promises"
                                    && method == Some("setInterval")
                            },
                        ) || ctx
                            .lookup_imported_func(ident.sym.as_ref())
                            .is_some_and(|imported| imported == "setInterval")
                    }
                    ast::Expr::Member(member) => {
                        if let (ast::Expr::Ident(obj), ast::MemberProp::Ident(prop)) =
                            (&*member.obj, &member.prop)
                        {
                            prop.sym.as_ref() == "setInterval"
                                && ctx.lookup_local(obj.sym.as_ref()).is_none()
                        } else {
                            false
                        }
                    }
                    _ => false,
                }
            } else {
                false
            }
        } else {
            false
        };

    let iter_from_class: Option<crate::types::FuncId> =
        if let ast::Expr::New(new_expr) = &*for_of_stmt.right {
            if let ast::Expr::Ident(ident) = new_expr.callee.as_ref() {
                let class_name = ident.sym.to_string();
                ctx.iterator_func_for_class.get(&class_name).copied()
            } else {
                None
            }
        } else {
            None
        };

    let is_node_readable_for_await =
        for_of_stmt.is_await && is_node_readable_expr(ctx, &for_of_stmt.right);
    let is_filehandle_readlines_for_await =
        for_of_stmt.is_await && is_filehandle_readlines_for_await_target(ctx, &for_of_stmt.right);
    let is_fs_dir_for_await =
        for_of_stmt.is_await && is_fs_dir_for_await_target(ctx, &for_of_stmt.right);
    let is_readline_interface_for_await =
        for_of_stmt.is_await && is_readline_interface_for_await_target(ctx, &for_of_stmt.right);

    if is_generator_call
        || iter_from_class.is_some()
        || is_timer_promises_interval_call
        || is_node_readable_for_await
        || is_filehandle_readlines_for_await
        || is_fs_dir_for_await
        || is_readline_interface_for_await
    {
        let scope_mark = ctx.push_block_scope();
        let iter_expr_raw = lower_expr(ctx, &for_of_stmt.right)?;
        let iter_expr = if iter_from_class.is_some() {
            // Resolve the current Symbol.iterator property, including
            // prototype replacements, once at loop entry (#9788).
            Expr::GetIterator(Box::new(iter_expr_raw))
        } else if is_filehandle_readlines_for_await || is_fs_dir_for_await {
            async_iterator_method_call(iter_expr_raw, for_of_stmt.span.lo.0)
        } else if is_node_readable_for_await {
            Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: for_of_stmt.span.lo.0,
                    object: Box::new(iter_expr_raw),
                    property: "iterator".to_string(),
                }),
                args: vec![],
                type_args: vec![],
                byte_offset: for_of_stmt.span.lo.0,
                callee_text: None,
            }
        } else if is_readline_interface_for_await {
            Expr::NativeMethodCall {
                byte_offset: for_of_stmt.span.lo.0,
                module: "readline".to_string(),
                class_name: Some("Interface".to_string()),
                object: Some(Box::new(iter_expr_raw)),
                method: "iterator".to_string(),
                args: vec![],
            }
        } else if for_of_stmt.is_await && is_generator_call && !callee_is_async_gen {
            // Use CreateAsyncFromSyncIterator for a synchronous
            // generator in `for await`; the adapter awaits each
            // yielded value and performs IteratorClose on rejection.
            Expr::GetAsyncIterator(Box::new(iter_expr_raw))
        } else {
            iter_expr_raw
        };
        let iter_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__iter_{}", iter_id), iter_id, Type::Any));
        result.push(Stmt::Let {
            lexical: false,
            byte_offset: stmt.span().lo.0,
            id: iter_id,
            name: format!("__iter_{}", iter_id),
            ty: Type::Any,
            mutable: false,
            init: Some(iter_expr),
        });

        let result_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__result_{}", result_id), result_id, Type::Any));
        let raw_next_call = Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: for_of_stmt.span.lo.0,
                object: Box::new(Expr::LocalGet(iter_id)),
                property: "next".to_string(),
            }),
            args: vec![],
            type_args: vec![],
            byte_offset: for_of_stmt.span.lo.0,
            callee_text: None,
        };
        let next_call = if needs_await {
            Expr::Await(Box::new(raw_next_call), for_of_stmt.span.lo.0)
        } else {
            raw_next_call
        };
        if needs_await {
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id: result_id,
                name: format!("__result_{}", result_id),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Undefined),
            });
        }

        let binding_pat: Option<&ast::Pat> =
            if let ast::ForHead::VarDecl(var_decl) = &for_of_stmt.left {
                var_decl.decls.first().map(|d| &d.name)
            } else {
                None
            };
        let head_is_var = matches!(&for_of_stmt.left,
            ast::ForHead::VarDecl(var_decl) if var_decl.kind == ast::VarDeclKind::Var);
        let value_expr = if needs_await {
            Expr::PropertyGet {
                byte_end: 0,
                byte_offset: for_of_stmt.span.lo.0,
                object: Box::new(Expr::LocalGet(result_id)),
                property: "value".into(),
            }
        } else {
            Expr::LocalGet(result_id)
        };
        // Only a fresh identifier binding cannot throw; an assignment head can.
        let guard_binding = binding_pat.is_none_or(|p| !matches!(p, ast::Pat::Ident(_)));
        let value_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__gen_value_{value_id}"), value_id, Type::Any));
        let value_stmt = Stmt::Let {
            lexical: false,
            byte_offset: stmt.span().lo.0,
            id: value_id,
            name: format!("__gen_value_{value_id}"),
            ty: Type::Any,
            mutable: false,
            init: Some(value_expr.clone()),
        };
        let value_expr = if needs_await || !guard_binding {
            value_expr
        } else {
            Expr::LocalGet(value_id)
        };

        let mut body_stmts: Vec<Stmt> = Vec::new();
        match binding_pat {
            Some(ast::Pat::Ident(ident)) => {
                let name = ident.id.sym.to_string();
                let id = ctx.define_head_binding(head_is_var, &name, Type::Any, ident.id.span);
                ctx.mark_head_immutable(&for_of_stmt.left, &[(name.clone(), id)]);
                body_stmts.push(Stmt::Let {
                    lexical: false,
                    byte_offset: stmt.span().lo.0,
                    id,
                    name,
                    ty: Type::Any,
                    mutable: ctx.var_hoisted_ids.contains(&id),
                    init: Some(value_expr),
                });
            }
            Some(pat) => {
                let mut var_ids = Vec::new();
                crate::lower::collect_head_pattern_leaves(ctx, pat, head_is_var, &mut var_ids);
                ctx.mark_head_immutable(&for_of_stmt.left, &var_ids);
                let mut var_idx = 0usize;
                emit_for_of_pattern_binding(
                    ctx,
                    pat,
                    value_expr,
                    &var_ids,
                    &mut var_idx,
                    &mut body_stmts,
                )?;
            }
            None => {
                let item_id = ctx.define_local("__gen_item".to_string(), Type::Any);
                body_stmts.push(Stmt::Let {
                    lexical: false,
                    byte_offset: stmt.span().lo.0,
                    id: item_id,
                    name: "__gen_item".to_string(),
                    ty: Type::Any,
                    mutable: ctx.var_hoisted_ids.contains(&item_id),
                    init: Some(value_expr),
                });
                let binding = crate::lower::predefine_for_head(ctx, &for_of_stmt.left, Type::Any)?;
                body_stmts.extend(crate::lower::for_await_head_binding_stmts(
                    ctx,
                    &binding,
                    Expr::LocalGet(item_id),
                )?);
            }
        }
        let user_body = lower_body_stmt(ctx, &for_of_stmt.body)?;
        if needs_await {
            body_stmts.extend(user_body);
            crate::lower::async_iterator_close_driver(
                ctx,
                &mut result,
                iter_id,
                result_id,
                next_call,
                body_stmts,
                for_of_stmt.span.lo.0,
            );
        } else {
            let mut loop_body = Vec::new();
            if guard_binding {
                body_stmts.extend(user_body);
                loop_body.push(value_stmt);
                loop_body.push(wrap_lazy_for_of_body_close_on_throw(
                    ctx,
                    iter_id,
                    for_of_stmt.span.lo.0,
                    body_stmts,
                ));
            } else {
                // No user code runs in a lexical identifier binding.
                // Avoid a duplicate temporary GC root on the hot path.
                loop_body.extend(body_stmts);
                loop_body.push(wrap_lazy_for_of_body_close_on_throw(
                    ctx,
                    iter_id,
                    for_of_stmt.span.lo.0,
                    user_body,
                ));
            }
            result.extend(lazy_iter_for_stmts(
                ctx,
                iter_id,
                result_id,
                loop_body,
                for_of_stmt.span.lo.0,
            ));
        }

        ctx.pop_block_scope(scope_mark);
        return Ok(Some(result));
    }
    Ok(None)
}
