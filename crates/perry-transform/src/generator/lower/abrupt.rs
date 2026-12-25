//! Abrupt-completion routing for sync generators: catch/finally interval
//! conditions, the merged abrupt-routing if-chain, the dispatch-loop
//! try/catch wrapper, and the async `.throw()` catch-route builders. Split
//! out of `lower.rs`.

use super::*;

/// How the `try` that entered a suspending `finally` completed, kept while the
/// `finally` runs. Every entry writes `kind`: a `finally` finishes the
/// completion it was entered with, never one an earlier `finally` left.
#[derive(Clone, Copy)]
pub(crate) struct PendingCompletion {
    /// 0 = normal, 1 = throw, 2 = return.
    pub kind: LocalId,
    /// The error or the returned value.
    pub value: LocalId,
}

/// The single routing for an error delivered into a suspended activation:
/// a sync generator's `.throw(e)`, an async generator's error resume, and a
/// plain async function resumed by a rejected `await` (#12632). Spec-wise the
/// suspended `yield`/`await` throws, so this routes exactly like a throw
/// executing at that point: to the innermost enclosing `catch` (jump to its
/// linearized states) or yielding `finally` (record the pending throw + jump
/// in), running the non-yielding finallys it leaves on the way. The caller
/// appends the state dispatch the routed state continues in. When no handler
/// encloses the suspended state, the activation completes: pending
/// non-yielding finallys run (innermost first; a `return` inside one
/// supersedes the error) and the error propagates.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_throw_routing(
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    state_id: LocalId,
    done_id: LocalId,
    throw_param_id: LocalId,
    pending: &[PendingCompletion],
    hoisted_ids: &std::collections::HashSet<LocalId>,
) -> Vec<Stmt> {
    let mut fallback = vec![Stmt::Expr(Expr::LocalSet(
        done_id,
        Box::new(Expr::Bool(true)),
    ))];
    fallback.extend(build_finally_run_stmts(
        finallys,
        state_id,
        false,
        hoisted_ids,
    ));
    fallback.push(Stmt::Throw(Expr::LocalGet(throw_param_id)));
    build_abrupt_routing(
        catches,
        finallys,
        state_id,
        pending,
        &Expr::LocalGet(throw_param_id),
        true,
        1.0,
        false,
        false,
        hoisted_ids,
        fallback,
    )
}

pub(crate) fn catch_route_condition(
    route: &CatchRoute,
    state_id: LocalId,
    state_based: bool,
    inclusive_lower: bool,
) -> Expr {
    // Awaited rejection re-enters after the yield state has advanced to its
    // resume/post state, so lifted catch ownership is open on the start state
    // and closed on the post-catch state.
    //
    // #4438: for sync state-based routing the upper bound is
    // `protected_end_state` (the post-last-yield-in-try happy landing state),
    // which EXCLUDES the catch's own states — a throw inside the catch must
    // escape to an enclosing handler, not re-enter this one. The legacy inline
    // (async) path keeps `post_catch_state` as before.
    //
    // `inclusive_lower` selects `>=` vs `>` on the start state. The runtime
    // dispatch wrapper (a `throw` *executing* inside a try) uses `>=`: a throw
    // in the try's first state runs at exactly `protected_start_state`. The
    // `.throw()`-injection path uses `>`: it only fires while *suspended* at a
    // yield, whose resume state is already `> protected_start_state`, and a
    // yield sitting just before the try (state == protected_start) is outside
    // the try and must not be caught.
    let upper = if state_based {
        route.protected_end_state
    } else {
        route.post_catch_state
    };
    let lower_op = if inclusive_lower {
        CompareOp::Ge
    } else {
        CompareOp::Gt
    };
    Expr::Logical {
        byte_offset: route.byte_offset,
        op: LogicalOp::And,
        left: Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op: lower_op,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(route.protected_start_state as f64)),
        }),
        right: Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op: CompareOp::Le,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(upper as f64)),
        }),
    }
}

/// #4438 B2-finally: interval condition for routing an abrupt completion into a
/// yielding finally — `state` in (or `>=` for runtime throws) the protected try
/// interval, up to `protected_end_state` (which excludes the finally's own
/// states so a completion while suspended INSIDE the finally supersedes it).
pub(crate) fn finally_abrupt_condition(
    route: &FinallyRoute,
    state_id: LocalId,
    inclusive_lower: bool,
) -> Expr {
    let lower_op = if inclusive_lower {
        CompareOp::Ge
    } else {
        CompareOp::Gt
    };
    Expr::Logical {
        byte_offset: route.byte_offset,
        op: LogicalOp::And,
        left: Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op: lower_op,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(route.protected_start_state as f64)),
        }),
        right: Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op: CompareOp::Le,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(route.protected_end_state as f64)),
        }),
    }
}

/// Leave the generator from state `at` with the value in `value_id`, through
/// the finallys that enclose the state.
///
/// Only the finallys whose interval holds `at` are routed to: listing the
/// others would make the transformed function grow with the square of its
/// `finally` count.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_return_resume_stmts(
    value_id: LocalId,
    at: u32,
    pending: &[PendingCompletion],
    done_id: LocalId,
    state_id: LocalId,
    finallys: &[FinallyRoute],
    hoisted_ids: &std::collections::HashSet<LocalId>,
    fn_offset: u32,
) -> Vec<Stmt> {
    let finallys: Vec<FinallyRoute> = finallys
        .iter()
        .filter(|r| {
            let upper = r.protected_end_state.max(r.post_finally_state);
            r.protected_start_state <= at && at <= upper
        })
        .cloned()
        .collect();
    let mut fallback = build_finally_run_stmts(&finallys, state_id, true, hoisted_ids);
    fallback.push(Stmt::Expr(Expr::LocalSet(
        done_id,
        Box::new(Expr::Bool(true)),
    )));
    fallback.push(Stmt::Return(
        Some(make_iter_result(Expr::LocalGet(value_id), true)),
        fn_offset,
    ));
    build_abrupt_routing(
        &[],
        &finallys,
        state_id,
        pending,
        &Expr::LocalGet(value_id),
        false,
        2.0,
        true,
        true,
        hoisted_ids,
        fallback,
    )
}

/// #4438 B2-finally: the re-raise appended to a yielding finally's
/// completion-check state. After the finally runs, a pending throw is re-thrown
/// (and re-routed by the dispatch wrapper to an enclosing handler, or propagated
/// when unhandled) and a pending return completes the generator with its value.
/// On the normal path (`kind == 0`) both checks are skipped.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_completion_resume_stmts(
    route: &FinallyRoute,
    check: u32,
    pending: &[PendingCompletion],
    done_id: LocalId,
    state_id: LocalId,
    finallys: &[FinallyRoute],
    hoisted_ids: &std::collections::HashSet<LocalId>,
    fn_offset: u32,
) -> Vec<Stmt> {
    let own = pending[route.depth];
    // Finishing an awaited close still has to unwind enclosing finalizers.
    // Returning here directly would skip, for example, MongoDB's outer
    // command cleanup after the inner event iterator's return has settled.
    let mut resume_return = vec![Stmt::Expr(Expr::LocalSet(
        own.kind,
        Box::new(Expr::Number(0.0)),
    ))];
    resume_return.extend(build_return_resume_stmts(
        own.value,
        check,
        pending,
        done_id,
        state_id,
        finallys,
        hoisted_ids,
        fn_offset,
    ));
    vec![
        Stmt::If {
            condition: Expr::Compare {
                byte_offset: fn_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(own.kind)),
                right: Box::new(Expr::Number(1.0)),
            },
            then_branch: vec![
                Stmt::Expr(Expr::LocalSet(own.kind, Box::new(Expr::Number(0.0)))),
                Stmt::Throw(Expr::LocalGet(own.value)),
            ],
            else_branch: None,
        },
        Stmt::If {
            condition: Expr::Compare {
                byte_offset: fn_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(own.kind)),
                right: Box::new(Expr::Number(2.0)),
            },
            then_branch: resume_return,
            else_branch: None,
        },
    ]
}

/// #4438: build the merged abrupt-completion routing if-chain for sync
/// generators. A thrown error / returned value routes to the innermost
/// enclosing handler: a `catch` (jump to its linearized states) or a yielding
/// `finally` (record the pending completion + jump into the finally). Routes are
/// ordered innermost-first by the shared handler order `seq` (a try's `catch`
/// precedes its own `finally`; nested tries can share a protected start state,
/// so the start state cannot order them). Before the jump, every non-yielding
/// `finally` nested inside the chosen handler's try whose interval holds the
/// current state runs, innermost first: the completion leaves those try
/// statements on its way to the handler (#12632). `value_src` is the
/// error/return value; `pending_kind` is 1 (throw) or 2 (return) for finally
/// routes. `with_continue` appends `continue` (dispatch wrapper) vs falling
/// through (the throw/return closures, which append their own continuation
/// loop). When nothing matches the current state, `fallback` runs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_abrupt_routing(
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    state_id: LocalId,
    pending: &[PendingCompletion],
    value_src: &Expr,
    include_catch: bool,
    pending_kind: f64,
    with_continue: bool,
    inclusive_lower: bool,
    hoisted_ids: &std::collections::HashSet<LocalId>,
    fallback: Vec<Stmt>,
) -> Vec<Stmt> {
    // (seq, kind, index): kind 0 = catch, 1 = finally.
    let mut routes: Vec<(u32, u8, usize)> = Vec::new();
    if include_catch {
        for (i, r) in catches.iter().enumerate() {
            if r.catch_entry_state.is_some() {
                routes.push((r.seq, 0, i));
            }
        }
    }
    for (i, r) in finallys.iter().enumerate() {
        if r.finally_entry_state.is_some() {
            routes.push((r.seq, 1, i));
        }
    }
    // Innermost first.
    routes.sort_by_key(|r| r.0);

    let mut chain = fallback;
    for (seq, kind, idx) in routes.iter().rev() {
        let interval = if *kind == 0 {
            let route = &catches[*idx];
            (route.protected_start_state, route.protected_end_state)
        } else {
            let route = &finallys[*idx];
            (route.protected_start_state, route.protected_end_state)
        };
        let mut then_branch = build_finally_run_stmts_inner_to(
            finallys,
            *seq,
            interval,
            state_id,
            inclusive_lower,
            pending_kind == 2.0,
            hoisted_ids,
        );
        let (condition, jump) = if *kind == 0 {
            let route = &catches[*idx];
            let mut a = Vec::new();
            if let Some(cp_id) = route.param_id {
                a.push(Stmt::Expr(Expr::LocalSet(
                    cp_id,
                    Box::new(value_src.clone()),
                )));
            }
            a.push(Stmt::Expr(Expr::LocalSet(
                state_id,
                Box::new(Expr::Number(route.catch_entry_state.unwrap() as f64)),
            )));
            (
                catch_route_condition(route, state_id, true, inclusive_lower),
                a,
            )
        } else {
            let route = &finallys[*idx];
            let own = pending[route.depth];
            let mut a = vec![
                Stmt::Expr(Expr::LocalSet(
                    own.kind,
                    Box::new(Expr::Number(pending_kind)),
                )),
                Stmt::Expr(Expr::LocalSet(own.value, Box::new(value_src.clone()))),
                Stmt::Expr(Expr::LocalSet(
                    state_id,
                    Box::new(Expr::Number(route.finally_entry_state.unwrap() as f64)),
                )),
            ];
            // The loop-close finally reads which completion left the loop.
            if let (true, Some(completion)) = (pending_kind == 2.0, route.forof_completion) {
                a.push(Stmt::Expr(Expr::LocalSet(
                    completion,
                    Box::new(Expr::Number(1.0)),
                )));
            }
            (
                finally_abrupt_condition(route, state_id, inclusive_lower),
                a,
            )
        };
        then_branch.extend(jump);
        if with_continue {
            then_branch.push(Stmt::Continue);
        }
        chain = vec![Stmt::If {
            condition,
            then_branch,
            else_branch: Some(chain),
        }];
    }
    chain
}

/// #4438: wrap a state-dispatch loop body in a real `try/catch` whose handler
/// routes a throw executing during dispatch to the matching catch/finally
/// (`continue`) or runs pending non-yielding finallys + completes + rethrows
/// when unhandled. Used for the `.next()` loop and the `.throw()`/`.return()`
/// continuation loops alike.
#[allow(clippy::too_many_arguments)]
pub(crate) fn wrap_dispatch_loop(
    loop_body: Vec<Stmt>,
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    state_id: LocalId,
    done_id: LocalId,
    pending: &[PendingCompletion],
    err_id: LocalId,
    hoisted_ids: &std::collections::HashSet<LocalId>,
    fn_offset: u32,
) -> Vec<Stmt> {
    let handler = build_dispatch_catch_handler(
        catches,
        finallys,
        state_id,
        done_id,
        pending,
        err_id,
        hoisted_ids,
    );
    vec![Stmt::Try {
        byte_offset: fn_offset,
        body: loop_body,
        catch: Some(CatchClause {
            param: Some((err_id, "__gen_disp_err".to_string())),
            body: handler,
        }),
        finally: None,
        forof_completion: None,
    }]
}

/// #4438: the catch handler for the sync-generator dispatch loop. Routes a throw
/// executing inside a try (during a normal `.next()`) to the matching catch's
/// or yielding finally's states (and `continue`s the loop), or runs pending
/// non-yielding finallys + completes + rethrows when unhandled.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_dispatch_catch_handler(
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    state_id: LocalId,
    done_id: LocalId,
    pending: &[PendingCompletion],
    err_id: LocalId,
    hoisted_ids: &std::collections::HashSet<LocalId>,
) -> Vec<Stmt> {
    let mut fallback = vec![Stmt::Expr(Expr::LocalSet(
        done_id,
        Box::new(Expr::Bool(true)),
    ))];
    // The throw is executing, so it may sit in a try's first state (`>=`).
    fallback.extend(build_finally_run_stmts_inner_to(
        finallys,
        u32::MAX,
        (0, u32::MAX),
        state_id,
        true,
        false,
        hoisted_ids,
    ));
    fallback.push(Stmt::Throw(Expr::LocalGet(err_id)));
    build_abrupt_routing(
        catches,
        finallys,
        state_id,
        pending,
        &Expr::LocalGet(err_id),
        true,
        1.0,
        true,
        true,
        hoisted_ids,
        fallback,
    )
}

/// #4374: build the statements that run pending `finally` blocks on abrupt
/// completion (`.return()`/`.throw()`), innermost first. Each finally runs
/// only when the generator is suspended inside its protected state interval
/// (`state > protected_start && state <= post_finally`). A `return X` inside
/// a finally is rewritten to `return {value: X, done: true}` so it supersedes
/// the abrupt completion value; a `throw` inside a finally is left intact and
/// propagates out of the closure, so a finally with an enclosing handler is not
/// among them: it is `linearized`, like one that itself yields or awaits.
pub(crate) fn build_finally_run_stmts(
    finallys: &[FinallyRoute],
    state_id: LocalId,
    closing_return: bool,
    hoisted_ids: &std::collections::HashSet<LocalId>,
) -> Vec<Stmt> {
    build_finally_run_stmts_inner_to(
        finallys,
        u32::MAX,
        (0, u32::MAX),
        state_id,
        false,
        closing_return,
        hoisted_ids,
    )
}

/// [`build_finally_run_stmts`] for a completion headed to the handler with
/// order `seq`: only the finallys nested inside that handler's try (pushed
/// before it) run. `inclusive_lower` matches the routing mode: `true` when the
/// throw is executing during dispatch (it may sit in a try's first state),
/// `false` when injected while suspended at a yield/await. `interval` is the
/// first and last state that handler protects: a finally that shares no state
/// with it belongs to a `try` beside the handler's, not inside it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_finally_run_stmts_inner_to(
    finallys: &[FinallyRoute],
    seq: u32,
    interval: (u32, u32),
    state_id: LocalId,
    inclusive_lower: bool,
    closing_return: bool,
    hoisted_ids: &std::collections::HashSet<LocalId>,
) -> Vec<Stmt> {
    let mut out = Vec::new();
    let shares_a_state = |r: &FinallyRoute| {
        r.protected_start_state <= interval.1 && interval.0 <= r.post_finally_state
    };
    for route in finallys
        .iter()
        .filter(|r| !r.linearized && r.seq < seq && shares_a_state(r))
    {
        let mut body = route.body.clone();
        rewrite_hoisted_lets_in_stmts(&mut body, hoisted_ids);
        rewrite_catch_returns_to_iter_result(&mut body);
        // A `.return()` leaving a for-of from a yield is a return completion
        // of the loop body: mark it before the loop-close finally reads it.
        if let (true, Some(completion)) = (closing_return, route.forof_completion) {
            body.insert(
                0,
                Stmt::Expr(Expr::LocalSet(completion, Box::new(Expr::Number(1.0)))),
            );
        }
        out.push(Stmt::If {
            condition: finally_route_condition(route, state_id, inclusive_lower),
            then_branch: body,
            else_branch: None,
        });
    }
    out
}

pub(crate) fn finally_route_condition(
    route: &FinallyRoute,
    state_id: LocalId,
    inclusive_lower: bool,
) -> Expr {
    Expr::Logical {
        byte_offset: route.byte_offset,
        op: LogicalOp::And,
        left: Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op: if inclusive_lower {
                CompareOp::Ge
            } else {
                CompareOp::Gt
            },
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(route.protected_start_state as f64)),
        }),
        right: Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op: CompareOp::Le,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(route.post_finally_state as f64)),
        }),
    }
}

fn sync_delegate_call(route: &DelegationRoute, name: &str, value: LocalId) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: name.to_string(),
            param_types: vec![Type::Any, Type::Any],
            return_type: Type::Any,
        }),
        args: vec![Expr::LocalGet(route.iter_id), Expr::LocalGet(value)],
        type_args: vec![],
        byte_offset: route.byte_offset,
        callee_text: None,
    }
}

fn delegate_result_get(id: LocalId, property: &str, byte_offset: u32) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        byte_offset,
        object: Box::new(Expr::LocalGet(id)),
        property: property.to_string(),
    }
}

/// The generator is suspended inside this `yield *`.
fn suspended_in(route: &DelegationRoute, state_id: LocalId) -> Expr {
    let bound = |op, state: u32| {
        Box::new(Expr::Compare {
            byte_offset: route.byte_offset,
            op,
            left: Box::new(Expr::LocalGet(state_id)),
            right: Box::new(Expr::Number(state as f64)),
        })
    };
    Expr::Logical {
        byte_offset: route.byte_offset,
        op: LogicalOp::And,
        left: bound(CompareOp::Gt, route.suspend_state_lo),
        right: bound(CompareOp::Le, route.suspend_state_hi),
    }
}

/// An error of the inner iterator happens at the `yield *`: hand it to the
/// enclosing `catch` or `finally`, or run the pending finallys and throw it.
#[allow(clippy::too_many_arguments)]
fn handle_delegate_error(
    route: &DelegationRoute,
    body: Vec<Stmt>,
    error_id: LocalId,
    error_name: &str,
    after: Option<Stmt>,
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    state_id: LocalId,
    pending: &[PendingCompletion],
    hoisted_ids: &std::collections::HashSet<LocalId>,
) -> Stmt {
    let mut fallback = build_finally_run_stmts(finallys, state_id, false, hoisted_ids);
    fallback.push(Stmt::Throw(Expr::LocalGet(error_id)));
    let mut on_error = build_abrupt_routing(
        catches,
        finallys,
        state_id,
        pending,
        &Expr::LocalGet(error_id),
        true,
        1.0,
        false,
        false,
        hoisted_ids,
        fallback,
    );
    on_error.extend(after);
    Stmt::Try {
        byte_offset: route.byte_offset,
        body,
        catch: Some(CatchClause {
            param: Some((error_id, error_name.to_string())),
            body: on_error,
        }),
        finally: None,
        forof_completion: None,
    }
}

/// Build the `gen.return(v)` forwarding routes for a sync generator's
/// `.return` closure. While the generator is suspended inside a `yield *`
/// (`state` within a recorded [`DelegationRoute`] interval), `return(v)` goes
/// to the delegated iterator's `return` method (spec `yield *` step 6.c). A
/// missing method and a finished inner result fall through to the completion
/// of the outer generator, which runs its enclosing finallys; an unfinished
/// result is returned as it is. An async generator does this in the states of
/// its delegation loop (`async_delegate`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_yield_star_return_routes(
    delegations: &[DelegationRoute],
    state_id: LocalId,
    return_param_id: LocalId,
    next_local_id: &mut u32,
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    pending: &[PendingCompletion],
    hoisted_ids: &std::collections::HashSet<LocalId>,
    return_threw_id: Option<LocalId>,
) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(delegations.len());
    for route in delegations {
        let r_id = alloc_local(next_local_id);
        let call_ret = Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: r_id,
            name: "__yield_star_ret_r".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(sync_delegate_call(
                route,
                "js_iterator_delegate_return",
                return_param_id,
            )),
        };
        // if (r.done) v = r.value; else return r;
        let dispatch_done = Stmt::If {
            condition: delegate_result_get(r_id, "done", route.byte_offset),
            then_branch: vec![Stmt::Expr(Expr::LocalSet(
                return_param_id,
                Box::new(delegate_result_get(r_id, "value", route.byte_offset)),
            ))],
            else_branch: Some(vec![Stmt::Return(
                Some(Expr::LocalGet(r_id)),
                route.byte_offset,
            )]),
        };
        let has_method = Stmt::If {
            condition: Expr::Compare {
                byte_offset: route.byte_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(r_id)),
                right: Box::new(Expr::Undefined),
            },
            then_branch: vec![],
            else_branch: Some(vec![dispatch_done]),
        };
        let protocol = vec![call_ret, has_method];
        let protocol = if catches.is_empty() && finallys.is_empty() {
            // The generator's existing resume handler completes on errors.
            protocol
        } else {
            vec![handle_delegate_error(
                route,
                protocol,
                alloc_local(next_local_id),
                "__yield_star_return_e",
                return_threw_id
                    .map(|id| Stmt::Expr(Expr::LocalSet(id, Box::new(Expr::Bool(true))))),
                catches,
                finallys,
                state_id,
                pending,
                hoisted_ids,
            )]
        };
        out.push(Stmt::If {
            condition: suspended_in(route, state_id),
            then_branch: protocol,
            else_branch: None,
        });
    }
    out
}

/// Build the `gen.throw(e)` forwarding routes for a sync generator's `.throw`
/// closure: while suspended inside a `yield *`, the error goes to the
/// delegated iterator's `throw` method (spec `yield *` step 6.b). A finished
/// inner result continues the outer body after the `yield *`, unlike `return`.
///
/// The routes form one mutually-exclusive if/else chain around `fallback`.
/// Successful delegation and catch-routing paths fall through to the one state
/// dispatcher appended by the caller. Keeping that dispatcher outside the
/// chain is load-bearing: cloning it into every route makes transformed HIR
/// quadratic in the number of `yield*` sites.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_yield_star_throw_routes(
    delegations: &[DelegationRoute],
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    state_id: LocalId,
    throw_param_id: LocalId,
    pending: &[PendingCompletion],
    hoisted_ids: &std::collections::HashSet<LocalId>,
    next_local_id: &mut u32,
    fallback: Vec<Stmt>,
) -> Vec<Stmt> {
    let mut out = fallback;
    for route in delegations.iter().rev() {
        let protocol = vec![
            Stmt::Expr(Expr::LocalSet(
                route.result_id,
                Box::new(sync_delegate_call(
                    route,
                    "js_iterator_delegate_throw",
                    throw_param_id,
                )),
            )),
            // The drive loop now holds an inner result object.
            Stmt::Expr(Expr::LocalSet(route.kind_id, Box::new(Expr::Number(2.0)))),
            Stmt::If {
                condition: delegate_result_get(route.result_id, "done", route.byte_offset),
                // IteratorComplete was read once above: continue after the
                // drive loop instead of testing the result a second time.
                then_branch: vec![Stmt::Expr(Expr::LocalSet(
                    state_id,
                    Box::new(Expr::Number(route.suspend_state_hi as f64)),
                ))],
                // Keep the existing suspended resume state so next(v) drives
                // delegate.next(v), rather than re-yielding this throw result.
                else_branch: Some(vec![Stmt::Return(
                    Some(Expr::LocalGet(route.result_id)),
                    route.byte_offset,
                )]),
            },
        ];
        let protocol = if catches.is_empty() && finallys.is_empty() {
            protocol
        } else {
            vec![handle_delegate_error(
                route,
                protocol,
                alloc_local(next_local_id),
                "__yield_star_throw_e",
                None,
                catches,
                finallys,
                state_id,
                pending,
                hoisted_ids,
            )]
        };
        out = vec![Stmt::If {
            condition: suspended_in(route, state_id),
            then_branch: protocol,
            else_branch: Some(out),
        }];
    }
    out
}

#[cfg(test)]
mod sync_delegation_result_tests {
    use super::*;

    #[test]
    fn unfinished_return_and_throw_results_are_preserved() {
        let route = DelegationRoute {
            byte_offset: 0,
            suspend_state_lo: 0,
            suspend_state_hi: 4,
            iter_id: 1,
            result_id: 2,
            kind_id: 8,
        };
        let mut next_local_id = 10;
        let routes = build_yield_star_return_routes(
            std::slice::from_ref(&route),
            3,
            4,
            &mut next_local_id,
            &[],
            &[],
            &[],
            &std::collections::HashSet::new(),
            None,
        );
        let Stmt::If { then_branch, .. } = &routes[0] else {
            panic!("route");
        };
        let Stmt::If {
            else_branch: Some(protocol),
            ..
        } = &then_branch[1]
        else {
            panic!("method");
        };
        let Stmt::Let {
            id: result_id,
            init: Some(Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }),
            ..
        } = &then_branch[0]
        else {
            panic!("outlined result");
        };
        assert!(
            matches!(&**callee, Expr::ExternFuncRef { name, .. } if name == "js_iterator_delegate_return")
        );
        let Stmt::If {
            else_branch: Some(yielded),
            ..
        } = protocol.last().unwrap()
        else {
            panic!("done");
        };
        assert!(
            matches!(&yielded[0], Stmt::Return(Some(Expr::LocalGet(id)), _) if id == result_id)
        );
        let routes = build_yield_star_throw_routes(
            &[route],
            &[],
            &[],
            3,
            4,
            &[],
            &std::collections::HashSet::new(),
            &mut next_local_id,
            vec![Stmt::Throw(Expr::LocalGet(4))],
        );
        let Stmt::If { then_branch, .. } = &routes[0] else {
            panic!("route");
        };
        let Stmt::If {
            then_branch: finished,
            else_branch: Some(yielded),
            ..
        } = then_branch.last().unwrap()
        else {
            panic!("done");
        };
        assert!(matches!(
            &yielded[0],
            Stmt::Return(Some(Expr::LocalGet(2)), _)
        ));
        assert!(
            matches!(&finished[0], Stmt::Expr(Expr::LocalSet(3, value)) if matches!(**value, Expr::Number(4.0)))
        );
    }
    #[test]
    fn sync_protocol_calls_do_not_get_the_call_property() {
        let route = DelegationRoute {
            byte_offset: 0,
            suspend_state_lo: 0,
            suspend_state_hi: 4,
            iter_id: 1,
            result_id: 2,
            kind_id: 8,
        };
        for name in ["js_iterator_delegate_return", "js_iterator_delegate_throw"] {
            let call = sync_delegate_call(&route, name, 10);
            let (Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }) = call
            else {
                panic!("protocol work must be a shared runtime call");
            };
            assert!(
                matches!(*callee, Expr::ExternFuncRef { name: ref actual, .. } if actual == name)
            );
            assert!(matches!(
                args.as_slice(),
                [Expr::LocalGet(1), Expr::LocalGet(10)]
            ));
        }
    }
}
