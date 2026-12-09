use super::*;

pub(super) fn lower_runtime_for_await_iterator_body(
    ctx: &mut LoweringContext,
    for_of_stmt: &ast::ForOfStmt,
    source_expr: Expr,
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    let scope_mark = ctx.push_block_scope();

    let iter_id = ctx.fresh_local();
    ctx.locals
        .push((format!("__iter_{}", iter_id), iter_id, Type::Any));
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: for_of_stmt.span.lo.0,
        id: iter_id,
        name: format!("__iter_{}", iter_id),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::GetAsyncIterator(Box::new(source_expr))),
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
    let next_call = Expr::Await(Box::new(raw_next_call), for_of_stmt.span.lo.0);
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: for_of_stmt.span.lo.0,
        id: result_id,
        name: format!("__result_{}", result_id),
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::Undefined),
    });

    let binding_pat = match &for_of_stmt.left {
        ast::ForHead::VarDecl(var_decl) => var_decl
            .decls
            .first()
            .map(|decl| &decl.name)
            .ok_or_else(|| anyhow!("for-await-of requires a variable declaration"))?,
        ast::ForHead::Pat(pat) => pat,
        _ => return Err(anyhow!("Unsupported for-await-of left-hand side")),
    };
    let mut var_ids = Vec::new();
    collect_for_of_pattern_leaves(ctx, binding_pat, &mut var_ids);
    if var_ids.is_empty() {
        return Err(anyhow!("Unsupported for-await-of binding pattern"));
    }

    let mut body_stmts = Vec::new();
    let mut var_idx = 0;
    emit_for_of_pattern_binding(
        ctx,
        binding_pat,
        Expr::PropertyGet {
            byte_end: 0,
            byte_offset: for_of_stmt.span.lo.0,
            object: Box::new(Expr::LocalGet(result_id)),
            property: "value".to_string(),
        },
        &var_ids,
        &mut var_idx,
        &mut body_stmts,
    )?;
    body_stmts.extend(lower_body_stmt(ctx, &for_of_stmt.body)?);
    crate::lower::async_iterator_close_driver(
        ctx,
        &mut result,
        iter_id,
        result_id,
        next_call,
        body_stmts,
        for_of_stmt.span.lo.0,
    );

    ctx.pop_block_scope(scope_mark);
    Ok(result)
}
