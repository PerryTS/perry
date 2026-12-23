use super::*;
use crate::lower::stmt_loops::for_await_targets::{
    is_web_readable_stream_expr, web_readable_stream_values_receiver,
};

/// Issue #237: `for await (const c of <ReadableStream>)`.
///
/// Lower to a getReader/read loop so the body sees Uint8Array
/// chunks. Detect by checking the iterable's registered native
/// instance type. `None` declines the ReadableStream path and lets the
/// caller continue dispatch (iterator protocol, then the generic async path).
pub(super) fn lower_web_stream_for_await(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    for_of_stmt: &ast::ForOfStmt,
) -> Result<Option<Vec<Stmt>>> {
    let mut result = Vec::new();
    // #1646: peel `as T` / `!` / `as const` / parens so
    // `for await (const v of rs as any)` (a common Web-Streams
    // idiom — the WHATWG ReadableStream async-iterator isn't in
    // the lib.dom.d.ts types Perry sees) is still recognised as a
    // ReadableStream and lowered to the getReader/read loop below.
    let stream_source =
        web_readable_stream_values_receiver(&for_of_stmt.right).unwrap_or(&for_of_stmt.right);
    let mut iter_inner: &ast::Expr = stream_source;
    loop {
        iter_inner = match iter_inner {
            ast::Expr::TsAs(x) => &x.expr,
            ast::Expr::TsNonNull(x) => &x.expr,
            ast::Expr::TsConstAssertion(x) => &x.expr,
            ast::Expr::Paren(x) => &x.expr,
            _ => break,
        };
    }
    let is_readable_stream = match iter_inner {
        ast::Expr::Ident(_) | ast::Expr::New(_) => is_web_readable_stream_expr(ctx, iter_inner),
        // #1670: `for await (const c of res.body)` — the stream
        // arrives as a bare `Member` (Any-typed). Recognise
        // `<obj>.body` on a Response/Request and `<ts>.readable` on
        // a TransformStream, mirroring `var_decl`'s native-instance
        // property mapping for typed-local binds.
        ast::Expr::Member(member) => {
            if let (ast::Expr::Ident(obj_ident), ast::MemberProp::Ident(prop_ident)) =
                (member.obj.as_ref(), &member.prop)
            {
                let prop = prop_ident.sym.as_ref();
                let class = ctx
                    .lookup_native_instance(obj_ident.sym.as_ref())
                    .map(|(_, c)| c);
                matches!(
                    (prop, class),
                    ("body", Some("Response"))
                        | ("body", Some("Request"))
                        | ("readable", Some("TransformStream"))
                )
            } else {
                false
            }
        }
        _ => false,
    };

    if is_readable_stream {
        let scope_mark = ctx.push_block_scope();
        let stream_expr = lower_expr(ctx, stream_source)?;

        // const __reader = stream.getReader();
        let reader_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__reader_{}", reader_id), reader_id, Type::Any));
        ctx.register_native_instance(
            format!("__reader_{}", reader_id),
            "readable_stream_reader".to_string(),
            "ReadableStreamDefaultReader".to_string(),
        );
        result.push(Stmt::Let {
            lexical: false,
            byte_offset: stmt.span().lo.0,
            id: reader_id,
            name: format!("__reader_{}", reader_id),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::NativeMethodCall {
                byte_offset: for_of_stmt.span.lo.0,
                module: "readable_stream".to_string(),
                class_name: Some("ReadableStream".to_string()),
                object: Some(Box::new(stream_expr)),
                method: "getReader".to_string(),
                args: vec![],
            }),
        });

        // let __res = await __reader.read();
        let res_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__res_{}", res_id), res_id, Type::Any));
        let read_call = || {
            Expr::Await(
                Box::new(Expr::NativeMethodCall {
                    byte_offset: for_of_stmt.span.lo.0,
                    module: "readable_stream_reader".to_string(),
                    class_name: Some("ReadableStreamDefaultReader".to_string()),
                    object: Some(Box::new(Expr::LocalGet(reader_id))),
                    method: "read".to_string(),
                    args: vec![],
                }),
                for_of_stmt.span.lo.0,
            )
        };
        result.push(Stmt::Let {
            lexical: false,
            byte_offset: stmt.span().lo.0,
            id: res_id,
            name: format!("__res_{}", res_id),
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::Undefined),
        });

        let item_name = if let ast::ForHead::VarDecl(var_decl) = &for_of_stmt.left {
            if let Some(decl) = var_decl.decls.first() {
                if let ast::Pat::Ident(ident) = &decl.name {
                    ident.id.sym.to_string()
                } else {
                    "__chunk".to_string()
                }
            } else {
                "__chunk".to_string()
            }
        } else {
            "__chunk".to_string()
        };
        let item_id = match &for_of_stmt.left {
            ast::ForHead::VarDecl(var_decl)
                if var_decl.kind == ast::VarDeclKind::Var
                    && matches!(
                        var_decl.decls.first().map(|d| &d.name),
                        Some(ast::Pat::Ident(_))
                    ) =>
            {
                ctx.var_declarator_target(&item_name, Type::Any)
            }
            _ => ctx.define_local(item_name.clone(), Type::Any),
        };

        let mut body_stmts: Vec<Stmt> = Vec::new();
        body_stmts.push(Stmt::Let {
            lexical: false,
            byte_offset: stmt.span().lo.0,
            id: item_id,
            name: item_name,
            ty: Type::Any,
            mutable: ctx.var_hoisted_ids.contains(&item_id),
            init: Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: for_of_stmt.span.lo.0,
                object: Box::new(Expr::LocalGet(res_id)),
                property: "value".to_string(),
            }),
        });
        let user_body = lower_body_stmt(ctx, &for_of_stmt.body)?;
        body_stmts.extend(user_body);

        // Advance-at-top driver (see lower_decl/body_stmt/for_await.rs):
        // `continue` must re-run the read, not re-process the same chunk.
        let mut loop_body = vec![
            Stmt::Expr(Expr::LocalSet(res_id, Box::new(read_call()))),
            Stmt::If {
                condition: Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: for_of_stmt.span.lo.0,
                    object: Box::new(Expr::LocalGet(res_id)),
                    property: "done".to_string(),
                },
                then_branch: vec![Stmt::Break],
                else_branch: None,
            },
        ];
        loop_body.extend(body_stmts);
        result.push(Stmt::While {
            condition: Expr::Bool(true),
            body: loop_body,
        });

        // reader.releaseLock(); — best-effort cleanup so the
        // stream stays usable after the loop body falls out.
        result.push(Stmt::Expr(Expr::NativeMethodCall {
            byte_offset: for_of_stmt.span.lo.0,
            module: "readable_stream_reader".to_string(),
            class_name: Some("ReadableStreamDefaultReader".to_string()),
            object: Some(Box::new(Expr::LocalGet(reader_id))),
            method: "releaseLock".to_string(),
            args: vec![],
        }));

        ctx.pop_block_scope(scope_mark);
        return Ok(Some(result));
    }
    Ok(None)
}
