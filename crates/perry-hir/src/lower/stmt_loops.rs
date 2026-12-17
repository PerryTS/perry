//! `for...of` and `for...in` statement lowering.
//!
//! Extracted from `lower/stmt.rs` so that file stays under the 2,000-LOC
//! soft cap. Both arms produce significant generated HIR — the for-of arm
//! covers the generator iterator-protocol path, the
//! `*[Symbol.iterator]()`-based class path, the `for await (... of ...)`
//! async path, and the regular indexed-array path. The for-in arm
//! desugars to a for-of over `Object.keys(...)`.
//!
//! The match arms inside `lower_stmt` collapse to one-line delegations
//! to `lower_stmt_for_of` / `lower_stmt_for_in`.

use crate::types::{LocalId, Type};
use anyhow::{anyhow, Result};
use swc_common::Spanned;
use swc_ecma_ast as ast;

use super::*;
use crate::ir::*;

mod async_iterator_close;
pub(crate) use async_iterator_close::emit_driver as async_iterator_close_driver;
pub(crate) mod for_await_targets;
use for_await_targets::{
    is_filehandle_readlines_for_await_target, is_fs_dir_for_await_target,
    is_fs_promises_glob_for_await_target, is_node_readable_for_await_target,
    is_readline_interface_for_await_target, is_web_readable_stream_expr,
    web_readable_stream_values_receiver,
};

fn async_iterator_method_call(iterable: Expr, byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::IndexGet {
            element_offset: 0,
            byte_offset,
            byte_end: 0,
            object: Box::new(iterable),
            index: Box::new(Expr::WellKnownSymbol("asyncIterator")),
        }),
        args: vec![],
        type_args: vec![],
        byte_offset,
        callee_text: None,
    }
}

/// Element source for a `for...of` binding: `__result.value` on the lazy
/// iterator path, `__arr[__idx]` on the materialized-array path.
pub(crate) fn lazy_or_index_elem(
    use_lazy_iter: bool,
    arr_id: LocalId,
    idx_id: LocalId,
    result_id: LocalId,
    byte_offset: u32,
) -> Expr {
    if use_lazy_iter {
        Expr::LocalGet(result_id)
    } else {
        Expr::IndexGet {
            element_offset: 0,
            byte_offset: byte_offset,
            byte_end: 0,
            object: Box::new(Expr::LocalGet(arr_id)),
            index: Box::new(Expr::LocalGet(idx_id)),
        }
    }
}

/// Iterator-driver loop with the ADVANCE AT THE TOP of the body:
///   while (true) { __result = <next_call>; if (__result.done) break; <bind + body> }
/// `continue` in the user body falls to the `while` condition and re-runs the
/// advance. The previous shape — `while (!__result.done) { <body>;
/// __result = next() }` — put the advance at the body TAIL, so a `continue`
/// skipped it and re-processed the SAME result forever (the footgun
/// the footgun `lazy_iter_for_stmt` documents; the await-capable drivers
/// here cannot carry an `await` in a `for` update clause, so they use this
/// shape). An SSE consumer's `continue` on ping hung a bundled CLI app.
///
/// The async cleanup driver disables close before advancing, so this
/// normal-completion exit never triggers a spurious IteratorClose.
fn iter_driver_while_stmt(result_id: LocalId, next_call: Expr, rest: Vec<Stmt>) -> Stmt {
    let mut body = vec![
        Stmt::Expr(Expr::LocalSet(result_id, Box::new(next_call))),
        Stmt::If {
            condition: Expr::PropertyGet {
                byte_end: 0,
                byte_offset: 0,
                object: Box::new(Expr::LocalGet(result_id)),
                property: "done".to_string(),
            },
            then_branch: vec![Stmt::Break],
            else_branch: None,
        },
    ];
    body.extend(rest);
    Stmt::While {
        condition: Expr::Bool(true),
        body,
    }
}

/// Native step writes the compiler-owned value binding and returns done.
/// The LocalSet operand records the output write for every HIR visitor.
pub(crate) fn iterator_step_call(
    iter_id: LocalId,
    next_id: LocalId,
    value_id: LocalId,
    byte_offset: u32,
) -> Expr {
    Expr::NativeMethodCall {
        byte_offset,
        module: "__perry_runtime".to_string(),
        class_name: None,
        object: None,
        method: "iteratorStep".to_string(),
        args: vec![
            Expr::LocalGet(iter_id),
            Expr::LocalGet(next_id),
            Expr::LocalSet(
                value_id,
                Box::new(Expr::NativeMethodCall {
                    byte_offset,
                    module: "__perry_runtime".into(),
                    class_name: None,
                    object: None,
                    method: "iteratorStepOutput".into(),
                    args: vec![],
                }),
            ),
        ],
    }
}

pub(crate) fn iterator_next_method_call(iter_id: LocalId, byte_offset: u32) -> Expr {
    Expr::NativeMethodCall {
        byte_offset,
        module: "__perry_runtime".into(),
        class_name: None,
        object: None,
        method: "iteratorNextMethod".into(),
        args: vec![Expr::LocalGet(iter_id)],
    }
}

/// Advance in the condition: continue always executes the next step.
pub(crate) fn lazy_iter_for_stmts(
    ctx: &mut LoweringContext,
    iter_id: LocalId,
    result_id: LocalId,
    loop_body: Vec<Stmt>,
    byte_offset: u32,
) -> Vec<Stmt> {
    let next_id = ctx.fresh_local();
    ctx.locals
        .push((format!("__iter_next_{next_id}"), next_id, Type::Any));
    vec![
        Stmt::Let {
            lexical: false,
            byte_offset,
            id: next_id,
            name: format!("__iter_next_{next_id}"),
            ty: Type::Any,
            mutable: false,
            init: Some(iterator_next_method_call(iter_id, byte_offset)),
        },
        Stmt::For {
            init: Some(Box::new(Stmt::Let {
                lexical: false,
                byte_offset,
                id: result_id,
                name: format!("__result_{}", result_id),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Undefined),
            })),
            condition: Some(Expr::Unary {
                op: UnaryOp::Not,
                operand: Box::new(iterator_step_call(iter_id, next_id, result_id, byte_offset)),
            }),
            update: None,
            body: loop_body,
        },
    ]
}

/// Use the runtime GetMethod/Call entry: read `return` once and preserve
/// the iterator as the receiver without consulting a user-visible `.call`.
fn iterator_close_stmt(iter_id: LocalId, byte_offset: u32) -> Stmt {
    Stmt::Expr(Expr::NativeMethodCall {
        byte_offset,
        module: "__perry_runtime".to_string(),
        class_name: None,
        object: None,
        method: "iteratorCloseIfNotDone".to_string(),
        args: vec![Expr::LocalGet(iter_id), Expr::Bool(false)],
    })
}

/// Record a label only for the for-of loop it directly targets (including
/// label chains). Lowering the body can then distinguish `continue here`
/// from a continue that exits to an outer loop.
pub(crate) fn record_iterator_loop_label(ctx: &mut LoweringContext, body: &ast::Stmt, label: &str) {
    match body {
        ast::Stmt::Labeled(labeled) => record_iterator_loop_label(ctx, &labeled.body, label),
        ast::Stmt::ForOf(loop_stmt) => ctx
            .iterator_loop_labels
            .push((loop_stmt.span.lo.0, label.to_string())),
        _ => {}
    }
}

fn iterator_completion_stmt(state_id: LocalId, state: f64) -> Stmt {
    Stmt::Expr(Expr::LocalSet(state_id, Box::new(Expr::Number(state))))
}

/// One existing body handler also owns close on control-flow completion.
/// State 0 means normal/continue, 1 means an outgoing break/return, and 2
/// means close has started. The finally-inlining pass runs inner user
/// finallies before this close and evaluates return operands first. Setting
/// 2 BEFORE GetMethod/Call prevents a close error caught here from closing
/// again. Body throws still close once and retain their original exception.
pub(crate) fn wrap_lazy_for_of_body_close_on_throw(
    ctx: &mut LoweringContext,
    iter_id: LocalId,
    loop_byte_offset: u32,
    mut body: Vec<Stmt>,
) -> Stmt {
    let state_id = ctx.fresh_local();
    let state_name = format!("__forof_completion_{}", state_id);
    ctx.locals
        .push((state_name.clone(), state_id, Type::Number));
    let loop_labels: Vec<String> = ctx
        .iterator_loop_labels
        .iter()
        .filter(|(offset, _)| *offset == loop_byte_offset)
        .map(|(_, label)| label.clone())
        .collect();
    mark_iterator_completion_on_abrupt(ctx, &mut body, state_id, None, None, &[], &loop_labels);
    body.insert(
        0,
        Stmt::Let {
            lexical: false,
            byte_offset: loop_byte_offset,
            id: state_id,
            name: state_name,
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Number(0.0)),
        },
    );
    let err_id = ctx.fresh_local();
    let err_name = format!("__forof_err_{}", err_id);
    ctx.locals.push((err_name.clone(), err_id, Type::Any));

    let close_on_throw = Stmt::If {
        condition: Expr::Compare {
            byte_offset: loop_byte_offset,
            op: CompareOp::Ne,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(2.0)),
        },
        then_branch: vec![
            iterator_completion_stmt(state_id, 2.0),
            Stmt::Throw(Expr::NativeMethodCall {
                byte_offset: loop_byte_offset,
                module: "__perry_runtime".to_string(),
                class_name: None,
                object: None,
                method: "iteratorCloseOnThrow".to_string(),
                args: vec![
                    Expr::LocalGet(iter_id),
                    Expr::Bool(false),
                    Expr::LocalGet(err_id),
                ],
            }),
        ],
        else_branch: None,
    };
    Stmt::Try {
        byte_offset: loop_byte_offset,
        body,
        catch: Some(CatchClause {
            param: Some((err_id, err_name)),
            body: vec![close_on_throw, Stmt::Throw(Expr::LocalGet(err_id))],
        }),
        finally: Some(vec![Stmt::If {
            condition: Expr::Compare {
                byte_offset: loop_byte_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(state_id)),
                right: Box::new(Expr::Number(1.0)),
            },
            then_branch: vec![
                iterator_completion_stmt(state_id, 2.0),
                iterator_close_stmt(iter_id, loop_byte_offset),
            ],
            else_branch: None,
        }]),
        forof_completion: Some(state_id),
    }
}

fn iterator_completion_snapshot(
    ctx: &mut LoweringContext,
    stmts: &mut Vec<Stmt>,
    state_id: LocalId,
) -> LocalId {
    let id = ctx.fresh_local();
    let name = format!("__forof_incoming_{}", id);
    ctx.locals.push((name.clone(), id, Type::Number));
    stmts.push(Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id,
        name,
        ty: Type::Number,
        mutable: ctx.var_hoisted_ids.contains(&id),
        init: Some(Expr::LocalGet(state_id)),
    });
    id
}

fn iterator_completion_restore(state_id: LocalId, saved_id: LocalId) -> Stmt {
    Stmt::Expr(Expr::LocalSet(state_id, Box::new(Expr::LocalGet(saved_id))))
}

/// Rewrite a synchronous `for...of` body so every abrupt completion that
/// escapes the loop requests IteratorClose in its enclosing finally. Per spec ForIn/OfBodyEvaluation:
/// an unlabeled `break` that targets this loop, a labeled `break`/`continue`
/// that targets an enclosing construct, and a `return` all close the iterator.
/// Unlabeled `continue` (next iteration) and `break`/`continue` captured by a
/// loop/switch nested *within* the body do not. `throw` is intentionally not
/// rewritten here: a `throw` caught by an in-body `try/catch` must not close,
/// and the uncaught case is handled separately.
///
/// Captured exits restore the completion present when their target was entered.
/// This cancels a return overridden by an inner exit from finally, but retains
/// an outer return when a loop inside its cleanup completes normally.
/// Switches supply only a break target. Labels carry their own entry snapshot.
/// Continuing a label on this for-of resets the pending close.
fn mark_iterator_completion_on_abrupt(
    ctx: &mut LoweringContext,
    stmts: &mut Vec<Stmt>,
    state_id: LocalId,
    break_target: Option<LocalId>,
    continue_target: Option<LocalId>,
    inner_labels: &[(String, LocalId)],
    loop_labels: &[String],
) {
    let mut rewritten = Vec::with_capacity(stmts.len());
    for stmt in stmts.drain(..) {
        match stmt {
            Stmt::Continue => {
                rewritten.push(match continue_target {
                    Some(saved_id) => iterator_completion_restore(state_id, saved_id),
                    None => iterator_completion_stmt(state_id, 0.0),
                });
                rewritten.push(Stmt::Continue);
            }
            Stmt::Break => {
                rewritten.push(match break_target {
                    Some(saved_id) => iterator_completion_restore(state_id, saved_id),
                    None => iterator_completion_stmt(state_id, 1.0),
                });
                rewritten.push(Stmt::Break);
            }
            Stmt::LabeledBreak(label) => {
                rewritten.push(match inner_labels.iter().rev().find(|(l, _)| l == &label) {
                    Some((_, saved_id)) => iterator_completion_restore(state_id, *saved_id),
                    None => iterator_completion_stmt(state_id, 1.0),
                });
                rewritten.push(Stmt::LabeledBreak(label));
            }
            Stmt::LabeledContinue(label) => {
                rewritten.push(match inner_labels.iter().rev().find(|(l, _)| l == &label) {
                    Some((_, saved_id)) => iterator_completion_restore(state_id, *saved_id),
                    None => iterator_completion_stmt(
                        state_id,
                        if loop_labels.contains(&label) {
                            0.0
                        } else {
                            1.0
                        },
                    ),
                });
                rewritten.push(Stmt::LabeledContinue(label));
            }
            Stmt::Return(value, off) => {
                // Operand failure remains a throw, not an outgoing return.
                // Register the value as Any so cleanup can allocate/collect
                // while the pending return remains rooted.
                let value = value.map(|operand| {
                    let id = ctx.fresh_local();
                    let name = format!("__forof_return_{}", id);
                    ctx.locals.push((name.clone(), id, Type::Any));
                    rewritten.push(Stmt::Let {
                        lexical: false,
                        byte_offset: 0, /*HPOS*/
                        id,
                        name,
                        ty: Type::Any,
                        mutable: ctx.var_hoisted_ids.contains(&id),
                        init: Some(operand),
                    });
                    Expr::LocalGet(id)
                });
                rewritten.push(iterator_completion_stmt(state_id, 1.0));
                rewritten.push(Stmt::Return(value, off));
            }
            Stmt::If {
                condition,
                mut then_branch,
                mut else_branch,
            } => {
                mark_iterator_completion_on_abrupt(
                    ctx,
                    &mut then_branch,
                    state_id,
                    break_target,
                    continue_target,
                    inner_labels,
                    loop_labels,
                );
                if let Some(else_stmts) = else_branch.as_mut() {
                    mark_iterator_completion_on_abrupt(
                        ctx,
                        else_stmts,
                        state_id,
                        break_target,
                        continue_target,
                        inner_labels,
                        loop_labels,
                    );
                }
                rewritten.push(Stmt::If {
                    condition,
                    then_branch,
                    else_branch,
                });
            }
            Stmt::Try {
                mut body,
                mut catch,
                mut finally,
                forof_completion,
                byte_offset,
            } => {
                mark_iterator_completion_on_abrupt(
                    ctx,
                    &mut body,
                    state_id,
                    break_target,
                    continue_target,
                    inner_labels,
                    loop_labels,
                );
                if let Some(c) = catch.as_mut() {
                    // A handled override cancels only completion originating
                    // in this try. A catch inside a pending return's cleanup
                    // inherits state 1 and must retain that pending return.
                    let mut entry = Vec::new();
                    let saved_id = iterator_completion_snapshot(ctx, &mut entry, state_id);
                    body.splice(0..0, entry);
                    c.body
                        .insert(0, iterator_completion_restore(state_id, saved_id));
                    mark_iterator_completion_on_abrupt(
                        ctx,
                        &mut c.body,
                        state_id,
                        break_target,
                        continue_target,
                        inner_labels,
                        loop_labels,
                    );
                }
                if let Some(f) = finally.as_mut() {
                    mark_iterator_completion_on_abrupt(
                        ctx,
                        f,
                        state_id,
                        break_target,
                        continue_target,
                        inner_labels,
                        loop_labels,
                    );
                }
                rewritten.push(Stmt::Try {
                    byte_offset,
                    body,
                    catch,
                    finally,
                    forof_completion,
                });
            }
            Stmt::While {
                condition,
                mut body,
            } => {
                let saved_id = iterator_completion_snapshot(ctx, &mut rewritten, state_id);
                mark_iterator_completion_on_abrupt(
                    ctx,
                    &mut body,
                    state_id,
                    Some(saved_id),
                    Some(saved_id),
                    inner_labels,
                    loop_labels,
                );
                rewritten.push(Stmt::While { condition, body });
            }
            Stmt::DoWhile {
                mut body,
                condition,
            } => {
                let saved_id = iterator_completion_snapshot(ctx, &mut rewritten, state_id);
                mark_iterator_completion_on_abrupt(
                    ctx,
                    &mut body,
                    state_id,
                    Some(saved_id),
                    Some(saved_id),
                    inner_labels,
                    loop_labels,
                );
                rewritten.push(Stmt::DoWhile { body, condition });
            }
            Stmt::For {
                init,
                condition,
                update,
                mut body,
            } => {
                let saved_id = iterator_completion_snapshot(ctx, &mut rewritten, state_id);
                mark_iterator_completion_on_abrupt(
                    ctx,
                    &mut body,
                    state_id,
                    Some(saved_id),
                    Some(saved_id),
                    inner_labels,
                    loop_labels,
                );
                rewritten.push(Stmt::For {
                    init,
                    condition,
                    update,
                    body,
                });
            }
            Stmt::Switch {
                discriminant,
                mut cases,
                byte_offset,
            } => {
                let saved_id = iterator_completion_snapshot(ctx, &mut rewritten, state_id);
                for case in cases.iter_mut() {
                    mark_iterator_completion_on_abrupt(
                        ctx,
                        &mut case.body,
                        state_id,
                        Some(saved_id),
                        continue_target,
                        inner_labels,
                        loop_labels,
                    );
                }
                rewritten.push(Stmt::Switch {
                    byte_offset,
                    discriminant,
                    cases,
                });
            }
            Stmt::Labeled { label, mut body } => {
                let saved_id = iterator_completion_snapshot(ctx, &mut rewritten, state_id);
                let mut labels = inner_labels.to_vec();
                labels.push((label.clone(), saved_id));
                let mut body_vec = vec![*body];
                mark_iterator_completion_on_abrupt(
                    ctx,
                    &mut body_vec,
                    state_id,
                    break_target,
                    continue_target,
                    &labels,
                    loop_labels,
                );
                // Snapshot preludes belong before the labeled target; retain
                // the actual loop as the label body (including label chains).
                body = Box::new(body_vec.pop().unwrap());
                rewritten.extend(body_vec);
                rewritten.push(Stmt::Labeled { label, body });
            }
            other => rewritten.push(other),
        }
    }
    *stmts = rewritten;
}

fn lower_runtime_for_await_iterator(
    ctx: &mut LoweringContext,
    module: &mut Module,
    for_of_stmt: &ast::ForOfStmt,
    source_expr: Expr,
) -> Result<()> {
    let for_scope_mark = ctx.push_block_scope();
    let iter_id = ctx.fresh_local();
    ctx.locals
        .push((format!("__iter_{}", iter_id), iter_id, Type::Any));
    module.init.push(Stmt::Let {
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
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: for_of_stmt.span.lo.0,
        id: result_id,
        name: format!("__result_{}", result_id),
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::Undefined),
    });

    let binding = super::for_head::predefine_for_head(ctx, &for_of_stmt.left, Type::Any)?;
    let val_id = ctx.fresh_local();
    let val_name = format!("__for_await_val_{val_id}");
    ctx.locals.push((val_name.clone(), val_id, Type::Any));
    // Materialize `IteratorValue(nextResult)` as the first statement so
    // `async_iterator_close::emit_driver` can mark the iterator active after
    // reading `.value` and before destructuring/assignment (which may throw).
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
    body_stmts.extend(super::for_head::for_await_head_binding_stmts(
        ctx,
        &binding,
        Expr::LocalGet(val_id),
    )?);
    let init_before = module.init.len();
    if let ast::Stmt::Block(block) = &*for_of_stmt.body {
        for s in &block.stmts {
            lower_stmt(ctx, module, s)?;
        }
    } else {
        lower_stmt(ctx, module, &for_of_stmt.body)?;
    }
    let mut user_body: Vec<Stmt> = module.init.drain(init_before..).collect();
    body_stmts.append(&mut user_body);
    async_iterator_close::emit_driver(
        ctx,
        &mut module.init,
        iter_id,
        result_id,
        next_call,
        body_stmts,
        for_of_stmt.span.lo.0,
    );

    ctx.pop_block_scope(for_scope_mark);
    Ok(())
}

/// Lower a synchronous consumer once; its record may use an array cursor.
pub(super) fn lower_stmt_for_of_inner(
    ctx: &mut LoweringContext,
    module: &mut Module,
    for_of_stmt: &ast::ForOfStmt,
) -> Result<()> {
    // `for (… of m.values()/keys()/entries())` on a statically-proven Map/Set
    // is the direct-collection loop written another way; rewrite it to that
    // form so it reaches the delete-safe index fast path instead of building a
    // `{ value, done }` object per element.
    let view_rewrite = rewrite_collection_view_for_of(ctx, for_of_stmt);
    let for_of_stmt = view_rewrite.as_ref().unwrap_or(for_of_stmt);

    // --- Iterator protocol path for generators ---
    // Detect: for (const x of genFunc(...)) where genFunc is function*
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

    // Detect whether the called generator was an `async function*`.
    // Async generators always return `Promise<{value, done}>` from
    // `.next()`, so the iterator-protocol loop must `await` each
    // call before reading `.value` / `.done`. Either the user
    // wrote `for await (...)` (SWC `is_await`) or the callee was
    // declared async — both must trigger awaiting.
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

    // Also detect: for (const x of new Range(...)) where Range
    // defines `*[Symbol.iterator]()`. We lowered that method as
    // a synthesized top-level generator function taking `this`
    // as its first parameter; this identifies the iterator-protocol loop.
    // The actual iterator method is looked up at runtime so mutations count.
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
        for_of_stmt.is_await && is_node_readable_for_await_target(ctx, &for_of_stmt.right);
    let is_filehandle_readlines_for_await =
        for_of_stmt.is_await && is_filehandle_readlines_for_await_target(ctx, &for_of_stmt.right);
    let is_fs_dir_for_await =
        for_of_stmt.is_await && is_fs_dir_for_await_target(ctx, &for_of_stmt.right);
    let is_fs_promises_glob_for_await =
        for_of_stmt.is_await && is_fs_promises_glob_for_await_target(ctx, &for_of_stmt.right);
    let is_readline_interface_for_await =
        for_of_stmt.is_await && is_readline_interface_for_await_target(ctx, &for_of_stmt.right);

    if is_generator_call
        || iter_from_class.is_some()
        || is_timer_promises_interval_call
        || is_node_readable_for_await
        || is_filehandle_readlines_for_await
        || is_fs_dir_for_await
        || is_fs_promises_glob_for_await
        || is_readline_interface_for_await
    {
        // Lower to iterator protocol:
        //   let __iter = genFunc(...);                     // generator-fn path
        //   let __iter = GetIterator(new Range(...));      // class path
        //   let __iter = readable.iterator();              // node:stream path
        //   let __result = __iter.next();
        //   while (!__result.done) { const x = __result.value; body; __result = __iter.next(); }
        let for_scope_mark = ctx.push_block_scope();
        let iter_expr = lower_expr(ctx, &for_of_stmt.right)?;
        // A fresh instance still observes prototype mutations at loop entry.
        let iter_expr = if iter_from_class.is_some() {
            // Resolve the current Symbol.iterator property, including
            // prototype replacements, once at loop entry (#9788).
            Expr::GetIterator(Box::new(iter_expr))
        } else if is_filehandle_readlines_for_await || is_fs_dir_for_await {
            async_iterator_method_call(iter_expr, for_of_stmt.span.lo.0)
        } else if is_node_readable_for_await {
            Expr::Call {
                byte_end: 0,
                callee: Box::new(Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: for_of_stmt.span.lo.0,
                    object: Box::new(iter_expr),
                    property: "iterator".to_string(),
                }),
                args: vec![],
                type_args: vec![],
                byte_offset: for_of_stmt.span.lo.0,
                callee_text: None,
            }
        } else if is_readline_interface_for_await {
            // rl.iterator() -> readline async-iterator object; .next() then
            // awaits each line. Dispatched explicitly to js_readline_iterator.
            Expr::NativeMethodCall {
                byte_offset: for_of_stmt.span.lo.0,
                module: "readline".to_string(),
                class_name: Some("Interface".to_string()),
                object: Some(Box::new(iter_expr)),
                method: "iterator".to_string(),
                args: vec![],
            }
        } else if for_of_stmt.is_await && is_generator_call && !callee_is_async_gen {
            // A sync generator used by `for await` must be adapted through
            // CreateAsyncFromSyncIterator. Awaiting only its raw `next()`
            // result does not await `result.value`, and therefore neither
            // preserves a rejected yielded promise nor closes the generator.
            Expr::GetAsyncIterator(Box::new(iter_expr))
        } else {
            iter_expr
        };
        let iter_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__iter_{}", iter_id), iter_id, Type::Any));
        module.init.push(Stmt::Let {
            lexical: false,
            byte_offset: for_of_stmt.span.lo.0,
            id: iter_id,
            name: format!("__iter_{}", iter_id),
            ty: Type::Any,
            mutable: false,
            init: Some(iter_expr),
        });

        let result_id = ctx.fresh_local();
        ctx.locals
            .push((format!("__result_{}", result_id), result_id, Type::Any));
        // __result = __iter.next()
        // For async generators / `for await ... of`, wrap the
        // call in `Expr::Await` so the resolved iter-result
        // (`{value, done}`) is what's stored, not the Promise.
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
            module.init.push(Stmt::Let {
                lexical: false,
                byte_offset: for_of_stmt.span.lo.0,
                id: result_id,
                name: format!("__result_{}", result_id),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Undefined),
            });
        }

        // Extract the loop variable binding pattern.
        // For a simple Ident (`for (const x of gen())`), bind value directly to x.
        // For Array/Object destructuring (`for (const [a, b] of gen())`), pre-register
        // all leaf variables via collect_for_of_pattern_leaves (so the body can reference
        // them), then emit the destructuring assignments via emit_for_of_pattern_binding.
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
            byte_offset: for_of_stmt.span.lo.0,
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

        // Lower loop body
        let mut body_stmts = Vec::new();
        match binding_pat {
            Some(ast::Pat::Ident(ident)) => {
                let name = ident.id.sym.to_string();
                let id = ctx.define_head_binding(head_is_var, &name, Type::Any, ident.id.span);
                body_stmts.push(Stmt::Let {
                    lexical: false,
                    byte_offset: for_of_stmt.span.lo.0,
                    id,
                    name,
                    ty: Type::Any,
                    mutable: ctx.var_hoisted_ids.contains(&id),
                    init: Some(value_expr),
                });
            }
            Some(pat) => {
                // Pre-register leaf vars before lowering the body so the body can
                // reference them, then emit destructuring assignments.
                let mut var_ids = Vec::new();
                crate::lower::collect_head_pattern_leaves(
                    ctx,
                    pat,
                    head_is_var,
                    &mut var_ids,
                );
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
                    byte_offset: for_of_stmt.span.lo.0,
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
        // Lower user body statements. Snapshot module.init and drain body stmts.
        // Handle both Block bodies (`for (...) { ... }`) AND single-statement
        // bodies (`for (...) console.log(v);`). Pre-fix the brace-less
        // form was silently dropped — `for (const v of gen()) doThing(v);`
        // produced no output at all.
        let init_before = module.init.len();
        if let ast::Stmt::Block(block) = &*for_of_stmt.body {
            for s in &block.stmts {
                lower_stmt(ctx, module, s)?;
            }
        } else {
            lower_stmt(ctx, module, &for_of_stmt.body)?;
        }
        let user_body: Vec<Stmt> = module.init.drain(init_before..).collect();
        if needs_await {
            body_stmts.extend(user_body);
            async_iterator_close::emit_driver(
                ctx,
                &mut module.init,
                iter_id,
                result_id,
                next_call,
                body_stmts,
                for_of_stmt.span.lo.0,
            );
        } else {
            let loop_body = if guard_binding {
                body_stmts.extend(user_body);
                vec![
                    value_stmt,
                    wrap_lazy_for_of_body_close_on_throw(
                        ctx,
                        iter_id,
                        for_of_stmt.span.lo.0,
                        body_stmts,
                    ),
                ]
            } else {
                // Identifier initialization cannot execute user code. Preserve
                // the direct value binding; an extra Any temporary would add a
                // second moving-GC root on every successful iteration.
                body_stmts.push(wrap_lazy_for_of_body_close_on_throw(
                    ctx,
                    iter_id,
                    for_of_stmt.span.lo.0,
                    user_body,
                ));
                body_stmts
            };
            module.init.extend(lazy_iter_for_stmts(
                ctx,
                iter_id,
                result_id,
                loop_body,
                for_of_stmt.span.lo.0,
            ));
        }

        ctx.pop_block_scope(for_scope_mark);
        return Ok(());
    }

    // --- #1646: `for await (const c of <Web ReadableStream>)` ---
    // The WHATWG ReadableStream async-iterator (Node 17+) drains via
    // getReader()/read(). The DOM lib types don't declare it, so user code
    // writes `for await (const v of rs as any)`; peel `as T` / `!` / parens
    // and recognise a Web stream by its native-instance registration OR its
    // inferred `Named("ReadableStream")` type (a directly-constructed
    // `new ReadableStream(...)` local carries only the latter). Without this
    // the loop falls through to the array-index desugar below, reads
    // `.length` on the numeric stream handle (0) and silently iterates zero
    // times. Mirrors the function-body path in `lower_decl/body_stmt.rs`.
    if for_of_stmt.is_await {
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
            // #1670: `for await (const c of res.body)` — `res.body` is a
            // `ReadableStream` but arrives as a bare `Member` (Any-typed), so
            // the Ident arm above misses it. Recognise `<obj>.body` on a
            // Response/Request and `<ts>.readable` on a TransformStream, the
            // same native-instance property mapping `var_decl` uses when those
            // reads are bound to a typed local. Without this the loop falls
            // through to the array-index desugar and iterates zero times.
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
            let for_scope_mark = ctx.push_block_scope();
            // `as T` etc. are erased by lower_expr; for `rs.values()` lower
            // the underlying stream receiver because this branch drives the
            // reader loop directly.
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
            module.init.push(Stmt::Let {
                lexical: false,
                byte_offset: for_of_stmt.span.lo.0,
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
            let read_call = |reader_id: u32| {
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
            let res_id = ctx.fresh_local();
            ctx.locals
                .push((format!("__res_{}", res_id), res_id, Type::Any));
            module.init.push(Stmt::Let {
                lexical: false,
                byte_offset: for_of_stmt.span.lo.0,
                id: res_id,
                name: format!("__res_{}", res_id),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Undefined),
            });

            // Loop variable: const <name> = __res.value;
            let item_name = if let ast::ForHead::VarDecl(var_decl) = &for_of_stmt.left {
                var_decl
                    .decls
                    .first()
                    .and_then(|decl| match &decl.name {
                        ast::Pat::Ident(ident) => Some(ident.id.sym.to_string()),
                        _ => None,
                    })
                    .unwrap_or_else(|| "__chunk".to_string())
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
                byte_offset: for_of_stmt.span.lo.0,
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
            // Lower user body (lower_stmt appends to module.init; drain it).
            let init_before = module.init.len();
            if let ast::Stmt::Block(block) = &*for_of_stmt.body {
                for s in &block.stmts {
                    lower_stmt(ctx, module, s)?;
                }
            } else {
                lower_stmt(ctx, module, &for_of_stmt.body)?;
            }
            let mut user_body: Vec<Stmt> = module.init.drain(init_before..).collect();
            body_stmts.append(&mut user_body);
            // while (true) { __res = await read(); if (__res.done) break; body }
            module.init.push(iter_driver_while_stmt(
                res_id,
                read_call(reader_id),
                body_stmts,
            ));

            // reader.releaseLock(); — best-effort cleanup.
            module.init.push(Stmt::Expr(Expr::NativeMethodCall {
                byte_offset: for_of_stmt.span.lo.0,
                module: "readable_stream_reader".to_string(),
                class_name: Some("ReadableStreamDefaultReader".to_string()),
                object: Some(Box::new(Expr::LocalGet(reader_id))),
                method: "releaseLock".to_string(),
                args: vec![],
            }));

            ctx.pop_block_scope(for_scope_mark);
            return Ok(());
        }
    }

    // --- Standard array-based for-of path ---
    // Desugar for-of to a regular for loop:
    // for (const x of arr) { body }
    // becomes:
    // { let __arr = arr; for (let __i = 0; __i < __arr.length; __i++) { const x = __arr[__i]; body } }
    // Push a block scope so loop variables and internal temporaries don't leak.
    let for_scope_mark = ctx.push_block_scope();

    // Detect string iteration BEFORE lowering (so we can use the AST-level type info).
    // for (const ch of "hello") — each iteration yields a 1-char string via str[i].
    let is_string_iter = is_ast_string_expr(ctx, &for_of_stmt.right);

    // `for (const [k, v] of h)` where h is a Headers handle: WHATWG
    // Fetch spec says iteration of a Headers object yields `[key,
    // value]` pairs sorted by key. Without this rewrite, for-of falls
    // through to the generic array path and reads `.length` on the
    // raw handle (returns 0 → silent empty loop). Refs #576.
    let is_headers_iter = match &*for_of_stmt.right {
        ast::Expr::Ident(ident) => matches!(
            ctx.lookup_native_instance(ident.sym.as_ref()),
            Some((_, "Headers"))
        ),
        _ => false,
    };

    // Lower the iterable expression (the array)
    let arr_expr = lower_expr(ctx, &for_of_stmt.right)?;
    let arr_expr = if is_headers_iter {
        Expr::NativeMethodCall {
            byte_offset: for_of_stmt.span.lo.0,
            module: "Headers".to_string(),
            class_name: Some("Headers".to_string()),
            object: Some(Box::new(arr_expr)),
            method: "entries".to_string(),
            args: vec![],
        }
    } else {
        arr_expr
    };

    // Issue #302: resolve iterable type from either local var or
    // class instance field (`this.someMap`), plus #311's plain object
    // property access — see `for_head::resolve_for_of_iterable_type`,
    // which both for-of desugars share.
    let iterable_type: Option<Type> = resolve_for_of_iterable_type(ctx, &for_of_stmt.right);

    // If the iterable is a Map, wrap in MapEntries to convert to array
    // This handles: for (const [k, v] of myMap) { ... } AND
    // for (const [k, v] of this.classMap) { ... } per #302.
    let mut map_key_type: Option<Type> = None;
    let mut map_val_type: Option<Type> = None;
    // Issue #542/#543: also accept Type::Union containing Map (the
    // shape produced by `Map<K, V> | undefined` parameters/returns).
    let type_contains_map =
        |ty: &Type| -> bool { matches!(ty, Type::Generic { base, .. } if base == "Map") };
    let is_iterable_map = match &iterable_type {
        Some(Type::Generic { base, .. }) if base == "Map" => true,
        Some(Type::Union(variants)) => variants.iter().any(type_contains_map),
        _ => false,
    };
    // Fast path: iterate the Map's flat entries buffer directly instead of
    // materializing it — see `for_head::map_index_fast_path_head` for the head
    // shapes it accepts and why the single-ident one is a correctness fix.
    // Detected here so the iterable expression stays unwrapped and a different
    // binding/bound shape is emitted below.
    let map_kv_fastpath =
        is_iterable_map && map_index_fast_path_head(&for_of_stmt.left, !for_of_stmt.is_await);
    // Fast path: `for (const x of setExpr)` with a single-Ident
    // binding. Reads elements directly via `SetValueAt` (→
    // `js_set_value_at`) instead of materializing the buffer with
    // `js_set_to_array`. ECS hot paths (changeset.removes, etc.)
    // iterate Sets repeatedly; this saves an Array alloc per loop.
    // Issue #542/#543: also accept Type::Union containing Set.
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
    // Issue #542/#543: dispatch on `is_iterable_map` / `is_iterable_set`
    // so the Union-with-Map / Union-with-Set shapes also wrap correctly
    // (matches the same fix applied to `lower_decl.rs`'s for-of arm).
    // Extract the Map's K/V type args from whichever variant carries
    // them (direct Generic or the Union's Map arm).
    let map_type_args: Option<Vec<Type>> = if is_iterable_map {
        match &iterable_type {
            Some(Type::Generic { base, type_args }) if base == "Map" => Some(type_args.clone()),
            Some(Type::Union(variants)) => variants.iter().find_map(|v| match v {
                Type::Generic { base, type_args } if base == "Map" => Some(type_args.clone()),
                _ => None,
            }),
            _ => None,
        }
    } else {
        None
    };
    // Issue #578: typed-array iterables. Wrap in `Expr::ArrayFrom`
    // so the holder is a regular Array of materialized element values.
    // Without this, the generated `for (let i=0; i<__arr.length; ++i)
    // __item = __arr[i]` loop reads f64s straight off the typed
    // array's byte-packed storage and yields raw bit reinterpretations.
    // `js_array_clone` (the runtime backing of `ArrayFrom`) detects the
    // typed-array tag and materializes through the per-kind accessor.
    let is_iterable_typed_array =
        crate::lower::for_of_guard::is_numeric_typed_array(iterable_type.as_ref());
    // #321: the for-of desugar reads `__arr.length` / `__arr[i]` and so
    // assumes the iterable is a plain Array. When the receiver's static
    // type can NOT be proven to be an Array — an `any`-typed Map/Set
    // (effect's `for (const [tag, s] of self.unsafeMap)`), an untyped
    // JS-source value, a `Type::Object` / class instance carrying a
    // custom `[Symbol.iterator]`, etc. — that assumption silently reads
    // `.length` off the wrong handle (Map/Set → 0) and iterates zero
    // times. Detect "the type proves a plain Array" so everything else
    // routes through the runtime default-iterator (`js_for_of_to_array`).
    //
    // We deliberately DON'T wrap the statically-resolved kinds handled
    // above (Map/Set/typed-array via their own paths, strings via
    // code-point materialization, Headers via its entries rewrite) nor proven arrays — those keep their existing fast paths.
    let proven_array = match &iterable_type {
        Some(Type::Array(_)) => true,
        Some(Type::Generic { base, .. }) => base == "Array",
        _ => false,
    };
    let needs_runtime_iterator = !is_string_iter
        && !is_headers_iter
        && !is_iterable_map
        && !is_iterable_set
        && !is_iterable_typed_array
        && !proven_array;
    if for_of_stmt.is_await && needs_runtime_iterator {
        // `lower_runtime_for_await_iterator` pushes and pops its own block
        // scope, so the one opened above (`for_scope_mark`) must be closed
        // here before delegating — otherwise this early return leaks an
        // unbalanced `inside_block_scope` increment. That leak persists
        // across the enclosing function boundary (enter/exit_scope do not
        // save/restore `inside_block_scope`), so a later module-level
        // `var X = <expr>` sees `inside_block_scope != 0` and the #1758
        // pre-registration reuse gate (var_decl.rs) silently allocates a
        // fresh LocalId instead of reusing the pre-scanned one. A sibling
        // closure that forward-referenced `X` then binds the orphaned
        // pre-registration slot (never written) and calling it throws
        // `value is not a function` (claude-code bundle e8/K8).
        ctx.pop_block_scope(for_scope_mark);
        return lower_runtime_for_await_iterator(ctx, module, for_of_stmt, arr_expr);
    }
    // #for-of lazy iterator protocol: a generic/untyped iterable (custom
    // iterator, generator object, any-typed value) must be driven lazily —
    // pull one element via `__iter.next()` per iteration and run IteratorClose
    // (`__iter.return()`) on an abrupt completion (break / labeled break /
    // labeled continue escaping the loop / return). The previous
    // `ForOfToArray` materialization eagerly drained the iterator up front,
    // which (a) runs a generator past the point a `break` should have closed
    // it and (b) made IteratorClose impossible. `is_await` is already handled
    // by the early return above, so this is always the synchronous path.
    // Ordinary arrays are a representation of the same synchronous record.
    let use_lazy_iter = needs_runtime_iterator || (proven_array && !for_of_stmt.is_await);
    let arr_expr = if is_iterable_map {
        if let Some(args) = map_type_args.as_ref() {
            if args.len() >= 2 {
                map_key_type = Some(args[0].clone());
                map_val_type = Some(args[1].clone());
            }
        }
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
        // Iterate a real typed array LIVE, so element writes made by the
        // loop body are observed (test262 *-mutate.js); any other value is
        // drained by its iterator (`for_of_guard::admitted_typed_array_holder`).
        crate::lower::for_of_guard::admitted_typed_array_holder(
            ctx,
            arr_expr,
            &mut module.init,
            for_of_stmt.span.lo.0,
        )
    } else if use_lazy_iter {
        // GetIterator(obj): obj[Symbol.iterator](). Drives the lazy loop below.
        arr_expr
    } else if is_string_iter {
        // #10062: string indexing yields UTF-16 code units, while for-of
        // yields code points. Materialize with the same WTF-8 conversion as
        // the runtime string iterator, then index the resulting array.
        Expr::ForOfToArray(Box::new(arr_expr))
    } else {
        arr_expr
    };

    // Determine the array element type: String for strings, Tuple(K, V) for Maps, Any otherwise.
    // For an identifier iterable like `for (const word of words)` where
    // `words: string[]`, extract the element type from the local's
    // declared Array<T> so the synthesized iteration variable gets
    // the right type (was always Any, breaking `word.length` etc.).
    // #302: also draws Set + class-field Array element types
    // from the resolved `iterable_type` above instead of
    // re-doing the Ident lookup here.
    let elem_type = if is_string_iter {
        Type::String
    } else if let (Some(k), Some(v)) = (&map_key_type, &map_val_type) {
        Type::Tuple(vec![k.clone(), v.clone()])
    } else if is_iterable_typed_array {
        // Issue #578 binds Numbers only for a real typed array; the holder
        // may be the drained Array of another iterable.
        Type::Any
    } else {
        match &iterable_type {
            Some(Type::Array(elem)) => (**elem).clone(),
            Some(Type::Generic { base, type_args }) if base == "Array" && type_args.len() == 1 => {
                type_args[0].clone()
            }
            Some(Type::Generic { base, type_args }) if base == "Set" && !type_args.is_empty() => {
                type_args[0].clone()
            }
            _ => Type::Any,
        }
    };
    // The __arr holder's type: Array<String> for materialized strings, Map for
    // the Map-fast-path so `__m.size` resolves through `is_map_expr`,
    // Array otherwise.
    let arr_type = if is_string_iter && !use_lazy_iter {
        Type::Array(Box::new(Type::String))
    } else if map_kv_fastpath {
        Type::Generic {
            base: "Map".to_string(),
            type_args: vec![
                map_key_type.clone().unwrap_or(Type::Any),
                map_val_type.clone().unwrap_or(Type::Any),
            ],
        }
    } else if set_fastpath {
        Type::Generic {
            base: "Set".to_string(),
            type_args: vec![elem_type.clone()],
        }
    } else if use_lazy_iter {
        // Holds the iterator object, not an array.
        Type::Any
    } else if is_iterable_typed_array {
        // A typed array or the Array its admission drained.
        Type::Any
    } else {
        Type::Array(Box::new(elem_type.clone()))
    };

    // Create internal variables for the array and index
    let arr_id = ctx.fresh_local();
    let idx_id = ctx.fresh_local();
    // Register these in the context so they can be looked up
    ctx.locals
        .push((format!("__arr_{}", arr_id), arr_id, arr_type.clone()));
    ctx.locals
        .push((format!("__idx_{}", idx_id), idx_id, Type::Number));

    // For the lazy iterator path `arr_id` holds the iterator and `result_id`
    // holds the most recent `__iter.next()` result `{ value, done }`.
    let result_id = ctx.fresh_local();
    if use_lazy_iter {
        ctx.locals
            .push((format!("__result_{}", result_id), result_id, Type::Any));
    }

    let mut record = use_lazy_iter.then(|| {
        if crate::destructuring::spread_free_array_literal(&for_of_stmt.right).is_some() {
            if let Expr::Array(values, _) = &arr_expr {
                return crate::iterator_record::IteratorRecordPlan::literal(
                    ctx,
                    values.clone(),
                    &mut module.init,
                    for_of_stmt.span.lo.0,
                );
            }
        }
        crate::iterator_record::IteratorRecordPlan::new_typed(
            ctx,
            arr_expr.clone(),
            if proven_array {
                Type::Array(Box::new(elem_type.clone()))
            } else {
                Type::Any
            },
            &mut module.init,
            for_of_stmt.span.lo.0,
        )
    });
    let arr_expr = record
        .as_mut()
        .map_or(arr_expr, |r| r.guarded_get_iterator(arr_id));
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: for_of_stmt.span.lo.0,
        id: arr_id,
        name: format!("__arr_{}", arr_id),
        ty: arr_type,
        mutable: false,
        init: Some(arr_expr),
    });

    // IMPORTANT: Define iteration variables BEFORE lowering the body
    // so the body can reference them
    let item_id = ctx.fresh_local();
    ctx.locals
        .push((format!("__item_{}", item_id), item_id, elem_type.clone()));

    // Pre-define all variables from the pattern so body can reference them
    let var_ids: Vec<(String, u32)> = match &for_of_stmt.left {
        ast::ForHead::VarDecl(var_decl) => {
            if let Some(decl) = var_decl.decls.first() {
                match &decl.name {
                    ast::Pat::Ident(ident) => {
                        let name = ident.id.sym.to_string();
                        let id = ctx.define_head_binding(
                            var_decl.kind == ast::VarDeclKind::Var,
                            &name,
                            elem_type.clone(),
                            ident.id.span,
                        );
                        if var_decl.kind == ast::VarDeclKind::Const {
                            // `for (const x of …) { x = 1; }` → TypeError.
                            ctx.mark_local_immutable(id);
                        }
                        vec![(name, id)]
                    }
                    ast::Pat::Array(arr_pat) => {
                        // Collect ALL leaves — incl. defaults (`[a, b = f()]`),
                        // rest (`[h, ...t]`), and nested patterns — so the body
                        // sees every binding. The Tuple [k, v] typing for the
                        // Map fast path only applies to all-Ident patterns,
                        // which collect in the same positional order.
                        let mut ids = Vec::new();
                        if map_kv_fastpath {
                            for (idx, elem) in arr_pat.elems.iter().enumerate() {
                                if let Some(ast::Pat::Ident(ident)) = elem {
                                    let name = ident.id.sym.to_string();
                                    let var_type = if let Type::Tuple(ref types) = elem_type {
                                        types.get(idx).cloned().unwrap_or(Type::Any)
                                    } else {
                                        Type::Any
                                    };
                                    let id = ctx.define_head_binding(
                                        var_decl.kind == ast::VarDeclKind::Var,
                                        &name,
                                        var_type,
                                        ident.id.span,
                                    );
                                    ids.push((name, id));
                                }
                            }
                        } else {
                            crate::lower::collect_head_pattern_leaves(
                                ctx,
                                &decl.name,
                                var_decl.kind == ast::VarDeclKind::Var,
                                &mut ids,
                            );
                        }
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

    // `for (<expr-or-pattern> of …)` heads (bare ident, member expr,
    // destructuring assignment): resolve the target before the body so any
    // sloppy implicit global it creates is in scope.
    let pat_head_binding = if matches!(&for_of_stmt.left, ast::ForHead::Pat(_)) {
        Some(predefine_for_head(
            ctx,
            &for_of_stmt.left,
            elem_type.clone(),
        )?)
    } else {
        None
    };

    // NOW lower the body - variables are defined so body can reference them
    let mut loop_body = lower_body_stmt(ctx, &for_of_stmt.body)?;

    // Build binding statements using the pre-defined variable IDs
    // IteratorValue errors do not close; errors while assigning its value do.
    let guard_bindings = use_lazy_iter
        && match &for_of_stmt.left {
            ast::ForHead::VarDecl(decl) => decl
                .decls
                .first()
                .is_some_and(|d| !matches!(d.name, ast::Pat::Ident(_))),
            ast::ForHead::Pat(_) => true,
            _ => false,
        };
    let binding_value = if guard_bindings {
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
                // says each iteration must Await the value yielded by
                // the iterator. For a plain-array iterable that means
                // `await arr[i]` — unwraps a Promise element into its
                // resolved value before binding. Without this, `for
                // await (const x of [Promise.resolve(1), …])` would
                // bind `x = <Promise object>` and any numeric op would
                // see NaN. The iterator-protocol path above already
                // wraps the `__iter.next()` call in `Expr::Await` for
                // async generators; this brings the array-iteration
                // path to parity.
                let item_expr = if use_lazy_iter {
                    // Lazy path: the element is `__result.value`.
                    if let Some(id) = binding_value {
                        Expr::LocalGet(id)
                    } else {
                        Expr::LocalGet(result_id)
                    }
                } else {
                    let raw_item_expr = Expr::IndexGet {
                        element_offset: 0,
                        byte_offset: for_of_stmt.span.lo.0,
                        byte_end: 0,
                        object: Box::new(Expr::LocalGet(arr_id)),
                        index: Box::new(Expr::LocalGet(idx_id)),
                    };
                    if for_of_stmt.is_await {
                        Expr::Await(Box::new(raw_item_expr), for_of_stmt.span.lo.0)
                    } else {
                        raw_item_expr
                    }
                };

                match &decl.name {
                    ast::Pat::Ident(_) => {
                        // Simple binding: for (const x of arr)
                        let (name, id) = var_ids[0].clone();
                        let init = if set_fastpath {
                            Expr::SetValueAt {
                                set: Box::new(Expr::LocalGet(arr_id)),
                                idx: Box::new(Expr::LocalGet(idx_id)),
                            }
                        } else if map_kv_fastpath {
                            map_entry_pair(arr_id, idx_id)
                        } else {
                            item_expr
                        };
                        vec![Stmt::Let {
                            lexical: false,
                            byte_offset: for_of_stmt.span.lo.0,
                            id,
                            name,
                            ty: elem_type.clone(),
                            mutable: ctx.var_hoisted_ids.contains(&id),
                            init: Some(init),
                        }]
                    }
                    ast::Pat::Array(arr_pat) => {
                        if map_kv_fastpath {
                            // Map [k, v] / [k] / [, v] fast path: read
                            // each requested entry slot directly from
                            // the Map's flat buffer at the loop index.
                            // No `__item` Array materialization. Skipped
                            // slots ([,v] etc.) emit no binding.
                            let key_ty = map_key_type.clone().unwrap_or(Type::Any);
                            let val_ty = map_val_type.clone().unwrap_or(Type::Any);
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
                                        key_ty.clone(),
                                        Expr::MapEntryKeyAt {
                                            map: Box::new(Expr::LocalGet(arr_id)),
                                            idx: Box::new(Expr::LocalGet(idx_id)),
                                        },
                                    )
                                } else {
                                    (
                                        val_ty.clone(),
                                        Expr::MapEntryValueAt {
                                            map: Box::new(Expr::LocalGet(arr_id)),
                                            idx: Box::new(Expr::LocalGet(idx_id)),
                                        },
                                    )
                                };
                                stmts.push(Stmt::Let {
                                    lexical: false,
                                    byte_offset: for_of_stmt.span.lo.0,
                                    id,
                                    name,
                                    ty,
                                    mutable: ctx.var_hoisted_ids.contains(&id),
                                    init: Some(init),
                                });
                            }
                            stmts
                        } else {
                            // Array destructuring: for (const [a, b] of arr).
                            // Route through the shared pattern-binding emitter
                            // so defaults (`[a, b = f()]`), rest elements, and
                            // nested patterns all bind (the previous inline
                            // walk silently skipped non-Ident elements —
                            // test262 for-of scope-* probes).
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
                        // Object destructuring: for (const { a, b } of arr).
                        // Shared emitter — handles defaults, rest props, and
                        // nested patterns uniformly.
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
                            byte_offset: for_of_stmt.span.lo.0,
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
            for_head_binding_stmts(ctx, binding, source, elem_type.clone())?
        }
        _ => return Err(anyhow!("Unsupported for-of left-hand side")),
    };

    if use_lazy_iter {
        let mut full_body = Vec::new();
        let mut guarded_stmts = Vec::new();
        if let Some(id) = binding_value {
            full_body.push(Stmt::Let {
                lexical: false,
                byte_offset: for_of_stmt.span.lo.0,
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
        module.init.extend(
            record
                .as_ref()
                .unwrap()
                .drive(ctx, arr_id, result_id, full_body),
        );
        ctx.pop_block_scope(for_scope_mark);
        return Ok(());
    }

    // Prepend the binding statements to the loop body
    for (i, stmt) in binding_stmts.into_iter().enumerate() {
        loop_body.insert(i, stmt);
    }

    // Loop bound. Map/Set fast paths read `.size` (lowered by
    // codegen to `js_map_size` / `js_set_size`); regular path uses
    // `__arr.length` against the materialized iterable.
    // Map/Set fast path re-derives the cursor each iteration so a mid-loop
    // `delete` (which compacts the entries array) can't skip an entry (#6075).
    // Array/String/iterator paths keep the plain `idx < length` bound.
    let condition = if map_kv_fastpath || set_fastpath {
        let (init_lets, cond, prefix) =
            map_set_delete_safe_for_of(ctx, arr_id, idx_id, set_fastpath, for_of_stmt.span.lo.0);
        for s in init_lets {
            module.init.push(s);
        }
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
    // Create the for loop:
    // for (let __i = 0; __i < __arr.length; __i++) { ... }
    //
    // #7766: the init is `Integer(0)`, not `Number(0.0)` — the same shape a
    // user-written `let i = 0` lowers to. The counter is integral by
    // construction (zero init, `++` only), and the literal kind is what the
    // integer-local collector seeds on (`collect_integer_let_ids`): with
    // `Number(0.0)` the desugared counter never joined `integer_locals`,
    // never got a canonical i32 slot, and every i32-counter loop
    // optimization — the element-shape versioned clone included — silently
    // declined the `for…of` spelling of a loop it served in indexed form.
    module.init.push(Stmt::For {
        init: Some(Box::new(Stmt::Let {
            lexical: false,
            byte_offset: for_of_stmt.span.lo.0,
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
    Ok(())
}

pub(crate) fn lower_stmt_for_in(
    ctx: &mut LoweringContext,
    module: &mut Module,
    for_in_stmt: &ast::ForInStmt,
) -> Result<()> {
    // Desugar for-in to a for-of over Object.keys(obj):
    // for (const key in obj) { body }
    // becomes:
    // { let __keys = Object.keys(obj); for (let __i = 0; __i < __keys.length; __i++) { const key = __keys[__i]; body } }
    // Push a block scope so the loop key and internal temporaries don't leak.
    let for_scope_mark = ctx.push_block_scope();

    // Resolve the head target (defines fresh decl bindings so the body
    // lowered below can reference them).
    let head_binding = predefine_for_head(ctx, &for_in_stmt.left, Type::String)?;

    // Lower the object expression once, spilling it into a temp so each
    // iteration can re-check that the current key still exists on the
    // receiver (for-in deletion semantics — see `guard_for_in_body`).
    let obj_expr = lower_expr(ctx, &for_in_stmt.right)?;
    let obj_id = ctx.fresh_local();
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: for_in_stmt.span.lo.0,
        id: obj_id,
        name: format!("__forin_obj_{}", obj_id),
        ty: Type::Any,
        mutable: false,
        init: Some(obj_expr),
    });

    // for-in enumerates the receiver's own AND inherited enumerable string
    // keys (deduplicated), and is a no-op — not a throw — on null/undefined.
    // `ForInKeys` carries those semantics; `ObjectKeys` (Object.keys) would
    // throw on nullish and miss inherited keys. Refs language/statements/for-in
    // S12.6.4_A1/A2 (nullish) and A6/A6.1 (prototype chain).
    let keys_expr = Expr::ForInKeys(Box::new(Expr::LocalGet(obj_id)));

    // Create internal variables for the keys array and index
    let keys_id = ctx.fresh_local();
    let idx_id = ctx.fresh_local();

    // Store keys array reference: let __keys = Object.keys(obj)
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: for_in_stmt.span.lo.0,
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
    module.init.push(Stmt::Let {
        lexical: false,
        byte_offset: for_in_stmt.span.lo.0,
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

    // Lower the body
    let mut loop_body = lower_body_stmt(ctx, &for_in_stmt.body)?;

    // Prepend the key binding/assignment: <head> = __keys[__i]
    let key_source = Expr::IndexGet {
        element_offset: 0,
        byte_offset: for_in_stmt.span.lo.0,
        byte_end: 0,
        object: Box::new(Expr::LocalGet(keys_id)),
        index: Box::new(Expr::LocalGet(idx_id)),
    };
    let binding_stmts = for_head_binding_stmts(ctx, &head_binding, key_source, Type::String)?;
    for (i, stmt) in binding_stmts.into_iter().enumerate() {
        loop_body.insert(i, stmt);
    }

    // Skip keys deleted from the receiver before they are visited.
    let loop_body = guard_for_in_body(obj_id, keys_id, idx_id, loop_body, for_in_stmt.span.lo.0);

    // Create the for loop:
    // for (let __i = 0; __i < __keys.length; __i++) { ... }
    module.init.push(Stmt::For {
        init: Some(Box::new(Stmt::Let {
            lexical: false,
            byte_offset: for_in_stmt.span.lo.0,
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
    Ok(())
}
