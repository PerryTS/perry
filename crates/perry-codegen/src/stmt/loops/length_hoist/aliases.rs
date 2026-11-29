//! Locals a loop body may make into another name for the Array a loop walks.

pub(super) fn guarded_array_aliases_for_loop(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    update: Option<&perry_hir::Expr>,
    body: &[perry_hir::Stmt],
) -> std::collections::HashSet<u32> {
    let mut aliases = std::collections::HashSet::new();
    aliases.insert(arr_id);
    let guarded_root = crate::expr::local_value_alias_root(ctx, arr_id);
    aliases.insert(guarded_root);
    for alias_id in ctx.local_value_aliases.keys() {
        if crate::expr::local_value_alias_root(ctx, *alias_id) == guarded_root {
            aliases.insert(*alias_id);
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        if let Some(update) = update {
            changed |= collect_guarded_array_aliases_in_expr(ctx, arr_id, update, &mut aliases);
        }
        changed |= collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, &mut aliases);
    }
    aliases
}

pub(in crate::stmt::loops) fn local_may_alias_guarded_array(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    local_id: u32,
    aliases: &std::collections::HashSet<u32>,
) -> bool {
    aliases.contains(&local_id)
        || crate::expr::local_value_alias_root(ctx, local_id)
            == crate::expr::local_value_alias_root(ctx, arr_id)
}

pub(in crate::stmt::loops) fn expr_may_resolve_to_guarded_array_alias(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    expr: &perry_hir::Expr,
    aliases: &std::collections::HashSet<u32>,
) -> bool {
    use perry_hir::Expr;
    match expr {
        Expr::LocalGet(id) => local_may_alias_guarded_array(ctx, arr_id, *id, aliases),
        Expr::LocalSet(_, value) => {
            expr_may_resolve_to_guarded_array_alias(ctx, arr_id, value, aliases)
        }
        Expr::Sequence(exprs) => exprs.last().is_some_and(|expr| {
            expr_may_resolve_to_guarded_array_alias(ctx, arr_id, expr, aliases)
        }),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            expr_may_resolve_to_guarded_array_alias(ctx, arr_id, then_expr, aliases)
                || expr_may_resolve_to_guarded_array_alias(ctx, arr_id, else_expr, aliases)
        }
        _ => false,
    }
}

fn collect_guarded_array_alias_for_local_write(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    target_id: u32,
    value: &perry_hir::Expr,
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    target_id != arr_id
        && expr_may_resolve_to_guarded_array_alias(ctx, arr_id, value, aliases)
        && aliases.insert(target_id)
}

fn collect_guarded_array_aliases_in_stmts(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    stmts: &[perry_hir::Stmt],
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    stmts
        .iter()
        .any(|stmt| collect_guarded_array_aliases_in_stmt(ctx, arr_id, stmt, aliases))
}

fn collect_guarded_array_aliases_in_stmt(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    stmt: &perry_hir::Stmt,
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    use perry_hir::Stmt;
    match stmt {
        Stmt::Let { id, init, .. } => init.as_ref().is_some_and(|expr| {
            collect_guarded_array_alias_for_local_write(ctx, arr_id, *id, expr, aliases)
                | collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
        }),
        Stmt::Expr(expr) | Stmt::Return(Some(expr), _) | Stmt::Throw(expr) => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
        }
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => false,
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, condition, aliases)
                | collect_guarded_array_aliases_in_stmts(ctx, arr_id, then_branch, aliases)
                | else_branch.as_ref().is_some_and(|body| {
                    collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
                })
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, condition, aliases)
                | collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_ref().is_some_and(|stmt| {
                collect_guarded_array_aliases_in_stmt(ctx, arr_id, stmt, aliases)
            }) | condition.as_ref().is_some_and(|expr| {
                collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
            }) | update.as_ref().is_some_and(|expr| {
                collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
            }) | collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
                | catch.as_ref().is_some_and(|catch| {
                    collect_guarded_array_aliases_in_stmts(ctx, arr_id, &catch.body, aliases)
                })
                | finally.as_ref().is_some_and(|body| {
                    collect_guarded_array_aliases_in_stmts(ctx, arr_id, body, aliases)
                })
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            collect_guarded_array_aliases_in_expr(ctx, arr_id, discriminant, aliases)
                | cases.iter().any(|case| {
                    case.test.as_ref().is_some_and(|expr| {
                        collect_guarded_array_aliases_in_expr(ctx, arr_id, expr, aliases)
                    }) | collect_guarded_array_aliases_in_stmts(ctx, arr_id, &case.body, aliases)
                })
        }
        Stmt::Labeled { body, .. } => {
            collect_guarded_array_aliases_in_stmt(ctx, arr_id, body.as_ref(), aliases)
        }
    }
}

fn collect_guarded_array_aliases_in_expr(
    ctx: &crate::expr::FnCtx<'_>,
    arr_id: u32,
    expr: &perry_hir::Expr,
    aliases: &mut std::collections::HashSet<u32>,
) -> bool {
    use perry_hir::Expr;
    let mut changed = match expr {
        Expr::LocalSet(id, value) => {
            collect_guarded_array_alias_for_local_write(ctx, arr_id, *id, value, aliases)
        }
        _ => false,
    };
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        changed |= collect_guarded_array_aliases_in_expr(ctx, arr_id, child, aliases);
    });
    changed
}
