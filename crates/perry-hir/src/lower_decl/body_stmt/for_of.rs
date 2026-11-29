use super::detect::{
    is_fs_dir_for_await_target, is_node_readable_expr, is_readline_interface_for_await_target,
    is_web_readable_stream_expr, web_readable_stream_values_receiver,
};
use super::for_await::lower_runtime_for_await_iterator_body;
use super::*;
use crate::lower::{lazy_iter_for_stmts, lazy_or_index_elem, wrap_lazy_for_of_body_close_on_throw};
use crate::lower_decl::helpers::{
    async_iterator_method_call, is_filehandle_readlines_for_await_target,
};

/// Lower a `for…of` / `for await…of` statement inside a function body.
pub(super) fn lower_for_of_stmt(
    ctx: &mut LoweringContext,
    stmt: &ast::Stmt,
    for_of_stmt: &ast::ForOfStmt,
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    // `for (… of m.values()/keys()/entries())` on a statically-proven
    // Map/Set is the direct-collection loop written another way; see
    // `for_head::rewrite_collection_view_for_of`.
    let view_rewrite = crate::lower::rewrite_collection_view_for_of(ctx, for_of_stmt);
    let for_of_stmt = view_rewrite.as_ref().unwrap_or(for_of_stmt);
    // A short array literal: a counted loop over its elements
    // (`lower::for_of_guard`).
    if let Some(stmts) = crate::lower::lower_body_literal_for_of(ctx, for_of_stmt)? {
        result.extend(stmts);
        return Ok(result);
    }

    // --- Issue #237: `for await (const c of <ReadableStream>)` ---
    // Lower to a getReader/read loop so the body sees Uint8Array
    // chunks. Detect by checking the iterable's registered native
    // instance type. Falls through to the generic async-iterator
    // path if not a ReadableStream.
    if for_of_stmt.is_await {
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
            let item_id = ctx.define_local(item_name.clone(), Type::Any);

            let mut body_stmts: Vec<Stmt> = Vec::new();
            body_stmts.push(Stmt::Let {
                byte_offset: stmt.span().lo.0,
                id: item_id,
                name: item_name,
                ty: Type::Any,
                mutable: false,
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
            return Ok(result);
        }
    }

    // --- Iterator-protocol path for generator function calls ---
    // Detect: `for [await] (const x of genFunc(...))` where genFunc is
    // function* / async function*. Without this path the for-of falls
    // through to the array-index desugar which segfaults on a real
    // iterator object. Mirrors `lower::lower_stmt`'s ForOf branch.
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
        };
        let next_call = if needs_await {
            Expr::Await(Box::new(raw_next_call), for_of_stmt.span.lo.0)
        } else {
            raw_next_call
        };
        if needs_await {
            result.push(Stmt::Let {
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
        let guard_binding = binding_pat.is_some_and(|p| !matches!(p, ast::Pat::Ident(_)));
        let value_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__gen_value_{value_id}"), value_id, Type::Any));
        let value_stmt = Stmt::Let {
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
                let id = ctx.define_local(name.clone(), Type::Any);
                body_stmts.push(Stmt::Let {
                    byte_offset: stmt.span().lo.0,
                    id,
                    name,
                    ty: Type::Any,
                    mutable: false,
                    init: Some(value_expr),
                });
            }
            Some(pat) => {
                let mut var_ids = Vec::new();
                collect_for_of_pattern_leaves(ctx, pat, &mut var_ids);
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
                    byte_offset: stmt.span().lo.0,
                    id: item_id,
                    name: "__gen_item".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(value_expr),
                });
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
        return Ok(result);
    }

    // Desugar for-of to a regular for loop (same as in lower_stmt).
    // Push a block scope so loop variables and internal temporaries don't leak.
    let for_scope_mark = ctx.push_block_scope();

    // Detect string iteration BEFORE lowering — each iteration yields a
    // 1-char string via str[i] rather than an array element.
    let is_string_iter = crate::lower::is_ast_string_expr(ctx, &for_of_stmt.right);

    let arr_expr = lower_expr(ctx, &for_of_stmt.right)?;

    // Issue #302 (class instance fields) + #311 (plain object property
    // access) — see `for_head::resolve_for_of_iterable_type`, which
    // both for-of desugars share.
    let iterable_type: Option<Type> =
        crate::lower::resolve_for_of_iterable_type(ctx, &for_of_stmt.right);

    // Fast path: `for (const [k, v] of mapExpr)` reads flat entries
    // directly via `MapEntryKeyAt` / `MapEntryValueAt` — no pair-Array
    // materialization. Mirrors the same detection in `lower::lower_stmt`.
    // Issue #542/#543: also accept `Type::Union([Generic{Map}, Void])`
    // (the shape produced by `Map<K, V> | undefined` parameters /
    // return types). After the `if (!m) return;` narrowing, the type
    // is morally `Map<K, V>` but perry doesn't propagate the narrow
    // through the union type, so `for (const [k, v] of m)` would fall
    // through to array iteration and read garbage from MapHeader bytes.
    let type_contains_map =
        |ty: &Type| -> bool { matches!(ty, Type::Generic { base, .. } if base == "Map") };
    let is_iterable_map = match &iterable_type {
        Some(Type::Generic { base, .. }) if base == "Map" => true,
        Some(Type::Union(variants)) => variants.iter().any(type_contains_map),
        _ => false,
    };
    // Preserve Map<K, V>'s generic arguments through the separate
    // function/method-body for-of lowerer.  The loop body is lowered
    // after its bindings are pre-defined, so using `Any` there makes
    // every operation in the body permanently dynamic even though the
    // entry reads themselves retain enough information to infer K/V.
    // Mirrors the module-init lowerer in `lower/stmt_loops.rs`,
    // including its narrowed `Map<K, V> | undefined` support.
    let map_type_args: Option<Vec<Type>> = if is_iterable_map {
        match &iterable_type {
            Some(Type::Generic { base, type_args }) if base == "Map" => Some(type_args.clone()),
            Some(Type::Union(variants)) => variants.iter().find_map(|variant| match variant {
                Type::Generic { base, type_args } if base == "Map" => Some(type_args.clone()),
                _ => None,
            }),
            _ => None,
        }
    } else {
        None
    };
    // The head shapes the index fast path accepts — and why the
    // single-ident one is a correctness fix, not just a faster route —
    // live in `for_head::map_index_fast_path_head`.
    let map_kv_fastpath = is_iterable_map
        && crate::lower::map_index_fast_path_head(&for_of_stmt.left, !for_of_stmt.is_await);
    // Fast path: `for (const x of setExpr)` reads elements directly
    // via `SetValueAt` (→ `js_set_value_at`) instead of materializing
    // the buffer with `js_set_to_array`.
    // Issue #542/#543: also accept `Type::Union([Generic{Set}, Void])`.
    let type_contains_set =
        |ty: &Type| -> bool { matches!(ty, Type::Generic { base, .. } if base == "Set") };
    let is_iterable_set = match &iterable_type {
        Some(Type::Generic { base, .. }) if base == "Set" => true,
        Some(Type::Union(variants)) => variants.iter().any(type_contains_set),
        _ => false,
    };
    let set_fastpath = is_iterable_set
        && match &for_of_stmt.left {
            ast::ForHead::VarDecl(var_decl) => match var_decl.decls.first() {
                Some(decl) => matches!(&decl.name, ast::Pat::Ident(_)),
                None => false,
            },
            _ => false,
        };
    // If the iterable is a Map or Set, wrap in MapEntries / SetValues
    // to materialize it as an array for the index-based loop.
    // Fast-path Map+[k,v] / Set+ident iterables stay unwrapped — the
    // loop reads entries directly via runtime helpers below.
    // Issue #542/#543: handle `Map | undefined` / `Set | undefined`
    // shapes via the same `is_iterable_map` / `is_iterable_set` flags
    // (which now Union-aware) instead of a fresh narrow match here.
    // Issue #578: typed-array iterables in function-body for-of.
    // Same materialization fix as the module-init lowering path —
    // wrap in `Expr::ArrayFrom` so iteration sees the byte values
    // not the byte buffer reinterpreted as f64s.
    let is_iterable_typed_array =
        crate::lower::for_of_guard::is_numeric_typed_array(iterable_type.as_ref());
    // #321: when the receiver's static type can NOT be proven to
    // be a plain Array — an `any`-typed Map/Set (effect's
    // `for (const [tag, s] of that.unsafeMap)`, where `that` is an
    // untyped function parameter), an object carrying a custom
    // `[Symbol.iterator]`, etc. — the index-based loop below would
    // read `.length` off the wrong handle (Map/Set → 0) and
    // iterate zero times. Route those through the runtime default
    // iterator (`js_for_of_to_array`). Strings, typed arrays, and
    // statically-proven Map/Set/Array keep their existing fast
    // paths. Mirrors the module-init path in
    // `lower::stmt_loops::lower_stmt_for_of`.
    let proven_array = match &iterable_type {
        Some(Type::Array(_)) => true,
        Some(Type::Generic { base, .. }) => base == "Array",
        _ => false,
    };
    let needs_runtime_iterator = !is_string_iter
        && !is_iterable_map
        && !is_iterable_set
        && !is_iterable_typed_array
        && !proven_array;
    if for_of_stmt.is_await && needs_runtime_iterator {
        // `lower_runtime_for_await_iterator_body` opens and closes its
        // own block scope, so the one pushed above (`for_scope_mark`)
        // must be popped before this early return — otherwise it leaks
        // an unbalanced `inside_block_scope` increment that survives the
        // enclosing function boundary and corrupts the #1758
        // pre-registration reuse gate for later module-level vars
        // (see lower/stmt_loops.rs for the full rationale).
        ctx.pop_block_scope(for_scope_mark);
        return lower_runtime_for_await_iterator_body(ctx, for_of_stmt, arr_expr);
    }
    // Ordinary arrays are a representation of the same synchronous record.
    let use_lazy_iter = needs_runtime_iterator || (proven_array && !for_of_stmt.is_await);
    let arr_expr = if is_iterable_map {
        if map_kv_fastpath {
            arr_expr
        } else {
            Expr::MapEntries(Box::new(arr_expr))
        }
    } else if is_iterable_set {
        if set_fastpath {
            arr_expr
        } else {
            Expr::SetValues(Box::new(arr_expr))
        }
    } else if is_iterable_typed_array {
        // A real typed array LIVE (body writes like `ta[1] = 64` are
        // observed mid-loop), any other value drained by its iterator.
        // Mirrors the module-init path in stmt_loops.rs.
        crate::lower::for_of_guard::admitted_typed_array_holder(
            ctx,
            arr_expr,
            &mut result,
            for_of_stmt.span.lo.0,
        )
    } else if use_lazy_iter {
        arr_expr
    } else if is_string_iter {
        // #10062: index an array of code points, not the string's
        // UTF-16 code units. Shares the runtime string iterator's
        // WTF-8 conversion, including lone-surrogate preservation.
        Expr::ForOfToArray(Box::new(arr_expr))
    } else {
        arr_expr
    };

    // Materialized strings use an Array<String> holder so codegen
    // indexes whole code points rather than UTF-16 code units.
    // For an identifier iterable like `for (const word of words)` where
    // `words: string[]`, extract the element type from the local's
    // declared Array<T> so the loop variable gets the right type.
    let inferred_elem_type: Option<Type> = map_type_args
        .as_ref()
        .filter(|type_args| type_args.len() >= 2)
        .map(|type_args| {
            // for-of over Map yields [K, V] tuples
            Type::Tuple(vec![type_args[0].clone(), type_args[1].clone()])
        })
        .or_else(|| match &iterable_type {
            Some(Type::Array(elem)) => Some((**elem).clone()),
            Some(Type::Generic { base, type_args }) if base == "Array" && type_args.len() == 1 => {
                Some(type_args[0].clone())
            }
            Some(Type::Generic { base, type_args }) if base == "Set" && !type_args.is_empty() => {
                Some(type_args[0].clone())
            }
            _ => None,
        });
    // For the Map fast path the holder must be typed Map so
    // `__m.size` resolves through `is_map_expr` to `js_map_size`.
    let holder_type = if is_string_iter && !use_lazy_iter {
        Type::Array(Box::new(Type::String))
    } else if map_kv_fastpath {
        Type::Generic {
            base: "Map".to_string(),
            type_args: vec![
                map_type_args
                    .as_ref()
                    .and_then(|types| types.first())
                    .cloned()
                    .unwrap_or(Type::Any),
                map_type_args
                    .as_ref()
                    .and_then(|types| types.get(1))
                    .cloned()
                    .unwrap_or(Type::Any),
            ],
        }
    } else if set_fastpath {
        // Holder typed as Set so `__s.size` resolves through
        // `is_set_expr` to `js_set_size` instead of `.length`.
        if let Some(Type::Generic { base, type_args }) = iterable_type.clone() {
            if base == "Set" {
                Type::Generic {
                    base: "Set".to_string(),
                    type_args,
                }
            } else {
                Type::Any
            }
        } else {
            Type::Any
        }
    } else if use_lazy_iter {
        Type::Any // holds the iterator, not an array
    } else if is_iterable_typed_array {
        Type::Any // a typed array or the Array its admission drained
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
        byte_offset: stmt.span().lo.0,
        id: arr_id,
        name: format!("__arr_{}", arr_id),
        ty: holder_type.clone(),
        mutable: false,
        init: Some(arr_expr),
    });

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
                        let id = ctx.define_local_spanned(
                            name.clone(),
                            item_hir_type.clone(),
                            ident.id.span,
                        );
                        if var_decl.kind == ast::VarDeclKind::Const {
                            // `for (const x of …) { x = 1; }` → TypeError.
                            ctx.mark_local_immutable(id);
                        }
                        vec![(name, id)]
                    }
                    ast::Pat::Array(arr_pat) => {
                        // Collect ALL leaves — incl. defaults, rest,
                        // and nested patterns. The Map [k, v] fast
                        // path keeps its positional Ident-only walk
                        // (its gate guarantees all-Ident patterns).
                        let mut ids = Vec::new();
                        if map_kv_fastpath {
                            for (slot, elem_pat) in arr_pat.elems.iter().enumerate() {
                                if let Some(ast::Pat::Ident(ident)) = elem_pat {
                                    let name = ident.id.sym.to_string();
                                    let ty = if let Type::Tuple(types) = &item_hir_type {
                                        types.get(slot).cloned().unwrap_or(Type::Any)
                                    } else {
                                        Type::Any
                                    };
                                    let id =
                                        ctx.define_local_spanned(name.clone(), ty, ident.id.span);
                                    ids.push((name, id));
                                }
                            }
                        } else {
                            collect_for_of_pattern_leaves(ctx, &decl.name, &mut ids);
                        }
                        ids
                    }
                    ast::Pat::Object(_) => {
                        let mut ids = Vec::new();
                        collect_for_of_pattern_leaves(ctx, &decl.name, &mut ids);
                        ids
                    }
                    _ => {
                        let name = get_binding_name(&decl.name)?;
                        let id =
                            ctx.define_local_spanned(name.clone(), Type::Any, decl.name.span());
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
                        let init = if set_fastpath {
                            Expr::SetValueAt {
                                set: Box::new(Expr::LocalGet(arr_id)),
                                idx: Box::new(Expr::LocalGet(idx_id)),
                            }
                        } else if map_kv_fastpath {
                            crate::lower::map_entry_pair(arr_id, idx_id)
                        } else {
                            item_expr
                        };
                        vec![Stmt::Let {
                            byte_offset: stmt.span().lo.0,
                            id,
                            name,
                            ty: item_hir_type.clone(),
                            mutable: false,
                            init: Some(init),
                        }]
                    }
                    ast::Pat::Array(arr_pat) => {
                        if map_kv_fastpath {
                            // Map [k, v] / [k] / [, v] fast path: read
                            // each requested entry slot directly. No
                            // `__item` Array materialization. Skipped
                            // slots emit no binding.
                            let mut stmts: Vec<Stmt> = Vec::new();
                            let mut var_idx = 0;
                            for (slot, elem) in arr_pat.elems.iter().enumerate() {
                                let Some(ast::Pat::Ident(_)) = elem else {
                                    continue;
                                };
                                let (name, id) = var_ids[var_idx].clone();
                                var_idx += 1;
                                let (ty, init) = if slot == 0 {
                                    (
                                        map_type_args
                                            .as_ref()
                                            .and_then(|types| types.first())
                                            .cloned()
                                            .unwrap_or(Type::Any),
                                        Expr::MapEntryKeyAt {
                                            map: Box::new(Expr::LocalGet(arr_id)),
                                            idx: Box::new(Expr::LocalGet(idx_id)),
                                        },
                                    )
                                } else {
                                    (
                                        map_type_args
                                            .as_ref()
                                            .and_then(|types| types.get(1))
                                            .cloned()
                                            .unwrap_or(Type::Any),
                                        Expr::MapEntryValueAt {
                                            map: Box::new(Expr::LocalGet(arr_id)),
                                            idx: Box::new(Expr::LocalGet(idx_id)),
                                        },
                                    )
                                };
                                stmts.push(Stmt::Let {
                                    byte_offset: stmt.span().lo.0,
                                    id,
                                    name,
                                    ty,
                                    mutable: false,
                                    init: Some(init),
                                });
                            }
                            stmts
                        } else {
                            // Shared pattern-binding emitter — handles
                            // defaults, rest elements, and nested
                            // patterns (the previous inline walk
                            // silently skipped non-Ident elements).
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
                            byte_offset: stmt.span().lo.0,
                            id,
                            name,
                            ty: Type::Any,
                            mutable: false,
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
                byte_offset: stmt.span().lo.0,
                id,
                name: format!("__forof_value_{id}"),
                ty: Type::Any,
                mutable: false,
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
    let condition = if map_kv_fastpath || set_fastpath {
        let (init_lets, cond, prefix) = crate::lower::map_set_delete_safe_for_of(
            ctx,
            arr_id,
            idx_id,
            set_fastpath,
            for_of_stmt.span.lo.0,
        );
        result.extend(init_lets);
        let mut body = prefix;
        body.append(&mut loop_body);
        loop_body = body;
        cond
    } else {
        Expr::Compare {
            byte_offset: for_of_stmt.span.lo.0,
            op: CompareOp::Lt,
            left: Box::new(Expr::LocalGet(idx_id)),
            right: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: for_of_stmt.span.lo.0,
                object: Box::new(Expr::LocalGet(arr_id)),
                property: "length".to_string(),
            }),
        }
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
