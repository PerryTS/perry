use super::*;

/// Lower a `for…in` statement inside a function body.
pub(super) fn lower_for_in_stmt(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    for_in_stmt: &ast::ForInStmt,
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    // Desugar for-in to a for-of over Object.keys(obj) (same as in lower_stmt).
    // Push a block scope so loop variables don't leak.
    let for_scope_mark = ctx.push_block_scope();
    let head_binding = crate::lower::predefine_for_head(ctx, &for_in_stmt.left, Type::String)?;

    // Spill the receiver into a temp so each iteration can re-check
    // that the current key still exists (for-in deletion semantics).
    let obj_expr = lower_expr(ctx, &for_in_stmt.right)?;
    let obj_id = ctx.fresh_local();
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: stmt.span().lo.0,
        id: obj_id,
        name: format!("__forin_obj_{}", obj_id),
        ty: Type::Any,
        mutable: false,
        init: Some(obj_expr),
    });
    // for-in: own + inherited enumerable keys, nullish-safe (no throw).
    // See lower/stmt_loops.rs::lower_stmt_for_in for the rationale.
    let keys_expr = Expr::ForInKeys(Box::new(Expr::LocalGet(obj_id)));
    let keys_id = ctx.fresh_local();
    let idx_id = ctx.fresh_local();

    // Store keys array reference
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: stmt.span().lo.0,
        id: keys_id,
        name: format!("__keys_{}", keys_id),
        ty: Type::Array(Box::new(Type::String)),
        mutable: false,
        init: Some(keys_expr),
    });
    let len_id = ctx.fresh_local();
    // The loop's bound, bound once (DYNP E13): the begin call's `len`, which
    // may be below the keys' length when they are the receiver's own list.
    // A key list is a dense array (length <= ARRAY_MAX_CAPACITY < 2^31), so
    // `& 0x7fffffff` is the identity here; it states the bound as an int
    // in [0, i32::MAX], the shape the integer-local, range and `i < n`
    // loop rules read, like the counter's integer literal (DYNP E18/E19).
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: stmt.span().lo.0,
        id: len_id,
        name: format!("__n_{}", len_id),
        ty: Type::Number,
        mutable: false,
        init: Some(Expr::Binary {
            byte_offset: for_in_stmt.span.lo.0,
            op: crate::ir::BinaryOp::BitAnd,
            left: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: for_in_stmt.span.lo.0,
                object: Box::new(Expr::LocalGet(keys_id)),
                property: "length".to_string(),
            }),
            right: Box::new(Expr::Integer(0x7fff_ffff)),
        }),
    });

    // Lower the body and prepend the key binding/assignment
    let mut loop_body = lower_body_stmt(ctx, &for_in_stmt.body)?;
    let key_source = Expr::index_get_at(
        Box::new(Expr::LocalGet(keys_id)),
        Box::new(Expr::LocalGet(idx_id)),
        for_in_stmt.span.lo.0,
    );
    let binding_stmts =
        crate::lower::for_head_binding_stmts(ctx, &head_binding, key_source, Type::String)?;
    for (i, stmt) in binding_stmts.into_iter().enumerate() {
        loop_body.insert(i, stmt);
    }

    // Skip keys deleted from the receiver before they are visited.
    let loop_body =
        crate::lower::guard_for_in_body(obj_id, keys_id, idx_id, loop_body, for_in_stmt.span.lo.0);

    // Create the for loop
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
        condition: Some(Expr::Compare {
            byte_offset: for_in_stmt.span.lo.0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(idx_id)),
            right: Box::new(Expr::LocalGet(len_id)),
        }),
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
