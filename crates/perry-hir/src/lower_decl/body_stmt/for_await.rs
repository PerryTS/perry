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

    let binding = crate::lower::predefine_for_head(ctx, &for_of_stmt.left, Type::Any)?;
    let val_id = ctx.fresh_local();
    let val_name = format!("__for_await_val_{val_id}");
    ctx.locals.push((val_name.clone(), val_id, Type::Any));
    // Materialize `IteratorValue(nextResult)` as the first statement so
    // `async_iterator_close_driver` can mark the iterator active after reading
    // `.value` and before destructuring/assignment (which may throw).
    let mut body_stmts = vec![Stmt::Let {
        lexical: false,
        byte_offset: for_of_stmt.span.lo.0,
        id: val_id,
        name: val_name,
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: for_of_stmt.span.lo.0,
            object: Box::new(Expr::LocalGet(result_id)),
            property: "value".to_string(),
        }),
    }];
    body_stmts.extend(crate::lower::for_await_head_binding_stmts(
        ctx,
        &binding,
        Expr::LocalGet(val_id),
    )?);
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

#[cfg(test)]
mod tests {
    #[test]
    fn for_await_of_destructuring_patterns_lower() {
        for (name, src) in [
            (
                "assign-array-member-target",
                "async function f(iter: any) { const o: any = {}; for await ([o.x] of iter) {} }",
            ),
            (
                "assign-empty-array",
                "async function f(iter: any) { for await ([] of iter) {} }",
            ),
            (
                "assign-empty-object",
                "async function f(iter: any) { for await ({} of iter) {} }",
            ),
            (
                "assign-object-member-target",
                "async function f(iter: any) { const o: any = {}; for await ({ a: o.x } of iter) {} }",
            ),
            (
                "assign-member-head",
                "async function f(iter: any) { const o: any = {}; for await (o.x of iter) {} }",
            ),
            (
                "decl-nested-array",
                "async function f(iter: any) { for await (const [a, [b]] of iter) { console.log(a, b); } }",
            ),
            (
                "top-level-assign-array-member",
                "const o: any = {}; for await ([o.x] of ([] as any)) {}",
            ),
        ] {
            let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
            crate::lower_module(&ast, "t", "t.ts")
                .unwrap_or_else(|e| panic!("{name} failed to lower: {e}"));
        }
    }

    /// `for await (const [a] of iter)` binds through the value's iterator
    /// lazily (one step, then close), so the head must not materialize the
    /// value with `ForOfToArray`, which drains the iterator first.
    #[test]
    fn for_await_of_decl_array_pattern_binds_lazily() {
        for (name, src) in [
            (
                "function-body",
                "async function f(iter: any) { for await (const [a] of iter) { console.log(a); } }",
            ),
            (
                "top-level",
                "const iter: any = null; for await (const [a] of iter) { console.log(a); }",
            ),
        ] {
            let ast = perry_parser::parse_typescript(src, "t.ts").expect("parses");
            let module = crate::lower_module(&ast, "t", "t.ts")
                .unwrap_or_else(|e| panic!("{name} failed to lower: {e}"));
            let hir = format!("{module:?}");
            assert!(
                !hir.contains("ForOfToArray"),
                "{name}: for-await array head drains the value eagerly: {hir}"
            );
        }
    }
}
