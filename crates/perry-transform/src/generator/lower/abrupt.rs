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

/// #4438 B2-finally: the re-raise appended to a yielding finally's
/// completion-check state. After the finally runs, a pending throw is re-thrown
/// (and re-routed by the dispatch wrapper to an enclosing handler, or propagated
/// when unhandled) and a pending return completes the generator with its value.
/// On the normal path (`kind == 0`) both checks are skipped.
///
/// The check runs in state `check` alone, so only the finallys whose interval
/// holds that state are routed to: listing the others would make the
/// transformed function grow with the square of its `finally` count.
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
    let finallys: Vec<FinallyRoute> = finallys
        .iter()
        .filter(|r| {
            let upper = r.protected_end_state.max(r.post_finally_state);
            r.protected_start_state <= check && check <= upper
        })
        .cloned()
        .collect();
    let finallys = finallys.as_slice();
    // Finishing an awaited close still has to unwind enclosing finalizers.
    // Returning here directly would skip, for example, MongoDB's outer
    // command cleanup after the inner event iterator's return has settled.
    let mut return_fallback = vec![Stmt::Expr(Expr::LocalSet(
        own.kind,
        Box::new(Expr::Number(0.0)),
    ))];
    return_fallback.extend(build_finally_run_stmts(
        finallys,
        state_id,
        true,
        hoisted_ids,
    ));
    return_fallback.push(Stmt::Expr(Expr::LocalSet(
        done_id,
        Box::new(Expr::Bool(true)),
    )));
    return_fallback.push(Stmt::Return(
        Some(make_iter_result(Expr::LocalGet(own.value), true)),
        fn_offset,
    ));
    let resume_return = build_abrupt_routing(
        &[],
        finallys,
        state_id,
        pending,
        &Expr::LocalGet(own.value),
        false,
        2.0,
        true,
        true,
        hoisted_ids,
        return_fallback,
    );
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

/// `result === null || (typeof result !== "object" && typeof result !== "function")`
/// — `Type(result) is not Object`. Used to enforce the spec requirement that a
/// delegated `return()`/`next()` result be an Object.
fn not_object_condition(result: Expr, byte_offset: u32) -> Expr {
    Expr::Logical {
        byte_offset,
        op: LogicalOp::Or,
        left: Box::new(Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(result.clone()),
            right: Box::new(Expr::Null),
        }),
        right: Box::new(Expr::Logical {
            byte_offset,
            op: LogicalOp::And,
            left: Box::new(Expr::Compare {
                byte_offset,
                op: CompareOp::Ne,
                left: Box::new(Expr::TypeOf(Box::new(result.clone()))),
                right: Box::new(Expr::String("object".to_string())),
            }),
            right: Box::new(Expr::Compare {
                byte_offset,
                op: CompareOp::Ne,
                left: Box::new(Expr::TypeOf(Box::new(result))),
                right: Box::new(Expr::String("function".to_string())),
            }),
        }),
    }
}

/// Build the `gen.return(v)` forwarding routes for a generator's `.return`
/// closure. When the generator is suspended inside a `yield *` delegation
/// (`state` within a recorded [`DelegationRoute`] interval), `return(v)` must
/// forward to the delegated iterator's `return` method rather than completing
/// the outer generator directly — spec `yield *` step 6.c:
///
/// ```text
///   return = GetMethod(iterator, "return")
///   if return is undefined -> return Completion(received)   // complete with v
///   innerResult = ? Await(? Call(return, iterator, «v»))
///   if Type(innerResult) is not Object -> throw a TypeError
///   if IteratorComplete(innerResult) -> return Completion{return, IteratorValue} // complete
///   else -> AsyncGeneratorYield(IteratorValue(innerResult))   // re-yield, stay suspended
/// ```
///
/// Each route emits an `if (state in interval) { ... }`; at most one matches and
/// it always returns, so control only falls through to the generic completion
/// path when not suspended in a `yield *`. The thrown `TypeError` and the
/// returned iter-results are caught / promise-wrapped by
/// `wrap_generator_resume_body`. Sync completion falls through to the outer finally.
#[allow(clippy::too_many_arguments)]
fn sync_delegate_call(route: &DelegationRoute, name: &str, value: LocalId) -> Expr {
    route.await_result(Expr::Call {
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
    })
}

pub(crate) fn build_yield_star_return_routes(
    delegations: &[DelegationRoute],
    state_id: LocalId,
    return_param_id: LocalId,
    done_id: LocalId,
    next_local_id: &mut u32,
    catches: &[CatchRoute],
    finallys: &[FinallyRoute],
    pending: &[PendingCompletion],
    hoisted_ids: &std::collections::HashSet<LocalId>,
    return_threw_id: Option<LocalId>,
) -> Vec<Stmt> {
    let mut out = Vec::with_capacity(delegations.len());
    for route in delegations {
        let m_id = alloc_local(next_local_id); // captured `return` method
        let r_id = alloc_local(next_local_id); // awaited inner result

        let in_interval = Expr::Logical {
            byte_offset: route.byte_offset,
            op: LogicalOp::And,
            left: Box::new(Expr::Compare {
                byte_offset: route.byte_offset,
                op: CompareOp::Gt,
                left: Box::new(Expr::LocalGet(state_id)),
                right: Box::new(Expr::Number(route.suspend_state_lo as f64)),
            }),
            right: Box::new(Expr::Compare {
                byte_offset: route.byte_offset,
                op: CompareOp::Le,
                left: Box::new(Expr::LocalGet(state_id)),
                right: Box::new(Expr::Number(route.suspend_state_hi as f64)),
            }),
        };

        // let __m = iterator.return;
        let read_method = Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: m_id,
            name: "__yield_star_ret_m".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: route.byte_offset,
                object: Box::new(Expr::LocalGet(route.iter_id)),
                property: "return".to_string(),
            }),
        };
        // if (__m === undefined || __m === null) { done = true; return {v, true}; }
        let mut no_method = Stmt::If {
            condition: Expr::Logical {
                byte_offset: route.byte_offset,
                op: LogicalOp::Or,
                left: Box::new(Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(m_id)),
                    right: Box::new(Expr::Undefined),
                }),
                right: Box::new(Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(m_id)),
                    right: Box::new(Expr::Null),
                }),
            },
            then_branch: vec![
                Stmt::Expr(Expr::LocalSet(done_id, Box::new(Expr::Bool(true)))),
                Stmt::Return(
                    Some(make_iter_result(Expr::LocalGet(return_param_id), true)),
                    route.byte_offset,
                ),
            ],
            else_branch: None,
        };
        // let __r = await __m.call(iterator, v);
        let call_ret = Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: r_id,
            name: "__yield_star_ret_r".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(if route.is_async {
                route.invoke_method(m_id, vec![Expr::LocalGet(return_param_id)])
            } else {
                Expr::Undefined
            }),
        };
        // if (Type(__r) is not Object) throw new TypeError(...);
        let obj_check = Stmt::If {
            condition: not_object_condition(Expr::LocalGet(r_id), route.byte_offset),
            then_branch: vec![Stmt::Throw(Expr::TypeErrorNew(
                Box::new(Expr::String("Iterator result is not an object".to_string())),
                route.byte_offset,
            ))],
            else_branch: None,
        };
        // if (__r.done) { done = true; return {__r.value, true}; }
        // else            return {__r.value, false};   // re-yield, generator not done
        let mut dispatch_done = Stmt::If {
            condition: Expr::PropertyGet {
                byte_end: 0,
                byte_offset: route.byte_offset,
                object: Box::new(Expr::LocalGet(r_id)),
                property: "done".to_string(),
            },
            then_branch: vec![
                Stmt::Expr(Expr::LocalSet(done_id, Box::new(Expr::Bool(true)))),
                Stmt::Return(
                    Some(make_iter_result(
                        Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: route.byte_offset,
                            object: Box::new(Expr::LocalGet(r_id)),
                            property: "value".to_string(),
                        },
                        true,
                    )),
                    route.byte_offset,
                ),
            ],
            else_branch: Some(vec![Stmt::Return(
                Some(make_iter_result(
                    Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: route.byte_offset,
                        object: Box::new(Expr::LocalGet(r_id)),
                        property: "value".to_string(),
                    },
                    false,
                )),
                route.byte_offset,
            )]),
        };

        let protocol = if route.is_async {
            vec![read_method, no_method, call_ret, obj_check, dispatch_done]
        } else {
            // A completed delegation is a return completion of the outer
            // generator too: run its enclosing finally through the shared path.
            if let Stmt::If { else_branch, .. } = &mut dispatch_done {
                // GeneratorYield returns an unfinished inner result unchanged.
                *else_branch = Some(vec![Stmt::Return(
                    Some(Expr::LocalGet(r_id)),
                    route.byte_offset,
                )]);
            }
            if let Stmt::If { then_branch, .. } = &mut dispatch_done {
                *then_branch = vec![Stmt::Expr(Expr::LocalSet(
                    return_param_id,
                    Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: route.byte_offset,
                        object: Box::new(Expr::LocalGet(r_id)),
                        property: "value".to_string(),
                    }),
                ))];
            }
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
            if let Stmt::If {
                condition,
                then_branch,
                else_branch,
            } = &mut no_method
            {
                *condition = Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(r_id)),
                    right: Box::new(Expr::Undefined),
                };
                then_branch.clear();
                *else_branch = Some(vec![dispatch_done]);
            }
            if catches.is_empty() && finallys.is_empty() {
                // The generator's existing resume handler completes on errors.
                vec![call_ret, no_method]
            } else {
                let error_id = alloc_local(next_local_id);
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
                if let Some(id) = return_threw_id {
                    on_error.push(Stmt::Expr(Expr::LocalSet(id, Box::new(Expr::Bool(true)))));
                }
                vec![Stmt::Try {
                    byte_offset: route.byte_offset,
                    body: vec![call_ret, no_method],
                    catch: Some(CatchClause {
                        param: Some((error_id, "__yield_star_return_e".to_string())),
                        body: on_error,
                    }),
                    finally: None,
                    forof_completion: None,
                }]
            }
        };
        out.push(Stmt::If {
            condition: in_interval,
            then_branch: protocol,
            else_branch: None,
        });
    }
    out
}

/// Build the `gen.throw(e)` forwarding routes for a generator's `.throw`
/// closure. When the generator is suspended inside a `yield *` delegation
/// (`state` within a recorded [`DelegationRoute`] interval), `throw(e)` must
/// forward to the delegated iterator's `throw` method rather than routing the
/// error into the outer generator's own catch handlers — spec `yield *` step 6.b:
///
/// ```text
///   throw = GetMethod(iterator, "throw")
///   if throw is undefined ->                         // close inner, then TypeError
///       AsyncIteratorClose(iterator, normal); throw a TypeError
///   innerResult = ? Await(? Call(throw, iterator, «e»))
///   if Type(innerResult) is not Object -> throw a TypeError
///   if IteratorComplete(innerResult) -> resume the outer body after the `yield *`
///                                       with IteratorValue(innerResult)
///   else -> AsyncGeneratorYield(IteratorValue(innerResult))   // re-yield, stay suspended
/// ```
///
/// Unlike `return`, the *done* case does NOT complete the outer generator — it
/// resumes execution after the `yield *` (which may yield again or run to
/// completion). Both the done (resume) and not-done (re-yield) cases are handled
/// uniformly: the awaited inner result is stored into the delegation's
/// `result_id`, the state is set to the drive loop's condition state
/// (`resume_state`), and control falls through to the caller's single shared
/// state dispatcher. The condition state reads `result.done` and either exits
/// the delegation (continuing the outer body) or re-yields `result.value`.
///
/// An abrupt completion *of the delegation protocol itself* — `iterator.throw`
/// rejecting, a non-object inner result, or the `throw`-undefined TypeError —
/// occurs at the `yield *` site, so an outer `try/catch` around the delegation
/// must be able to handle it (spec `?`/`ReturnIfAbrupt` semantics). The protocol
/// work is therefore wrapped in a generated `try/catch` whose handler routes the
/// caught error into the matching outer catch's linearized states (via
/// [`build_abrupt_routing`], then re-driving the dispatch loop, so a `yield`
/// inside that catch suspends) or, when no catch matches, runs pending
/// non-yielding finallys and re-throws to reject the generator.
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
    let mut branches = Vec::with_capacity(delegations.len());
    for route in delegations {
        let m_id = alloc_local(next_local_id); // captured `throw` method
        let ret_m_id = alloc_local(next_local_id); // `return` method (close path)
        let ic_id = alloc_local(next_local_id); // awaited inner-close result
        let de_id = alloc_local(next_local_id); // caught delegation-protocol error

        let in_interval = Expr::Logical {
            byte_offset: route.byte_offset,
            op: LogicalOp::And,
            left: Box::new(Expr::Compare {
                byte_offset: route.byte_offset,
                op: CompareOp::Gt,
                left: Box::new(Expr::LocalGet(state_id)),
                right: Box::new(Expr::Number(route.suspend_state_lo as f64)),
            }),
            right: Box::new(Expr::Compare {
                byte_offset: route.byte_offset,
                op: CompareOp::Le,
                left: Box::new(Expr::LocalGet(state_id)),
                right: Box::new(Expr::Number(route.suspend_state_hi as f64)),
            }),
        };

        // let __m = iterator.throw;
        let read_method = Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: m_id,
            name: "__yield_star_throw_m".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: route.byte_offset,
                object: Box::new(Expr::LocalGet(route.iter_id)),
                property: "throw".to_string(),
            }),
        };

        // Spec step 6.b.iii: `throw` undefined ⇒ AsyncIteratorClose the inner
        // iterator (give it a chance to run `return`) and then throw a TypeError.
        //   let __ret = iterator.return;
        //   if (__ret !== undefined && __ret !== null) {
        //       let __ic = await __ret.call(iterator);
        //       if (Type(__ic) is not Object) throw new TypeError(...);
        //   }
        //   throw new TypeError("The iterator does not provide a 'throw' method");
        let read_return = Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: ret_m_id,
            name: "__yield_star_close_m".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: route.byte_offset,
                object: Box::new(Expr::LocalGet(route.iter_id)),
                property: "return".to_string(),
            }),
        };
        let close_inner = Stmt::If {
            condition: Expr::Logical {
                byte_offset: route.byte_offset,
                op: LogicalOp::And,
                left: Box::new(Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Ne,
                    left: Box::new(Expr::LocalGet(ret_m_id)),
                    right: Box::new(Expr::Undefined),
                }),
                right: Box::new(Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Ne,
                    left: Box::new(Expr::LocalGet(ret_m_id)),
                    right: Box::new(Expr::Null),
                }),
            },
            then_branch: vec![
                Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: ic_id,
                    name: "__yield_star_close_r".to_string(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(if route.is_async {
                        route.invoke_method(ret_m_id, vec![])
                    } else {
                        Expr::Undefined
                    }),
                },
                Stmt::If {
                    condition: not_object_condition(Expr::LocalGet(ic_id), route.byte_offset),
                    then_branch: vec![Stmt::Throw(Expr::TypeErrorNew(
                        Box::new(Expr::String("Iterator result is not an object".to_string())),
                        route.byte_offset,
                    ))],
                    else_branch: None,
                },
            ],
            else_branch: None,
        };
        let no_method = Stmt::If {
            condition: Expr::Logical {
                byte_offset: route.byte_offset,
                op: LogicalOp::Or,
                left: Box::new(Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(m_id)),
                    right: Box::new(Expr::Undefined),
                }),
                right: Box::new(Expr::Compare {
                    byte_offset: route.byte_offset,
                    op: CompareOp::Eq,
                    left: Box::new(Expr::LocalGet(m_id)),
                    right: Box::new(Expr::Null),
                }),
            },
            then_branch: vec![
                read_return,
                close_inner,
                Stmt::Throw(Expr::TypeErrorNew(
                    Box::new(Expr::String(
                        "The iterator does not provide a 'throw' method".to_string(),
                    )),
                    route.byte_offset,
                )),
            ],
            else_branch: None,
        };

        // __del_result = await __m.call(iterator, e);
        let call_throw = Stmt::Expr(Expr::LocalSet(
            route.result_id,
            Box::new(if route.is_async {
                route.invoke_method(m_id, vec![Expr::LocalGet(throw_param_id)])
            } else {
                Expr::Undefined
            }),
        ));

        // if (Type(__del_result) is not Object) throw new TypeError(...);
        let obj_check = Stmt::If {
            condition: not_object_condition(Expr::LocalGet(route.result_id), route.byte_offset),
            then_branch: vec![Stmt::Throw(Expr::TypeErrorNew(
                Box::new(Expr::String("Iterator result is not an object".to_string())),
                route.byte_offset,
            ))],
            else_branch: None,
        };

        // On success, re-drive the dispatch loop from the drive loop's condition
        // state: it reads `__del_result.done` and either exits the loop (resuming
        // the outer body past the `yield *`) or re-yields `__del_result.value`.
        let set_state = if route.is_async {
            Stmt::Expr(Expr::LocalSet(
                state_id,
                Box::new(Expr::Number(route.resume_state as f64)),
            ))
        } else {
            Stmt::If {
                condition: Expr::PropertyGet {
                    byte_end: 0,
                    byte_offset: route.byte_offset,
                    object: Box::new(Expr::LocalGet(route.result_id)),
                    property: "done".to_string(),
                },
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
            }
        };

        // Wrap the protocol work so an abrupt completion at the `yield *` site
        // (inner `throw` rejection / non-object result / `throw`-undefined
        // TypeError) routes into the enclosing `try`'s catch states instead of
        // escaping straight to the generator-level rejection. `state` is still
        // the delegation suspend state here (set_state runs last, only on the
        // success path), so it falls inside the outer try's protected interval.
        // When no catch matches, run pending non-yielding finallys and re-throw
        // — identical to `build_async_throw_body`'s own async fallback. Routing
        // an abrupt completion *into* a YIELDING finally needs the
        // pending-completion re-raise machinery that is gated `!is_async_generator`
        // (an async yielding finally never re-raises the pending throw, so routing
        // there would swallow the error). That async-wide limitation is out of
        // scope here; matching the existing async fallback keeps the error
        // propagating rather than being silently dropped.
        let mut fallback = build_finally_run_stmts(finallys, state_id, false, hoisted_ids);
        fallback.push(Stmt::Throw(Expr::LocalGet(de_id)));
        let route_to_outer_catch = build_abrupt_routing(
            catches,
            if route.is_async { &[] } else { finallys },
            state_id,
            pending,
            &Expr::LocalGet(de_id),
            true,
            1.0,
            false,
            false,
            hoisted_ids,
            fallback,
        );
        let protocol_body = if route.is_async {
            vec![read_method, no_method, call_throw, obj_check, set_state]
        } else {
            let mut body = vec![Stmt::Expr(Expr::LocalSet(
                route.result_id,
                Box::new(sync_delegate_call(
                    route,
                    "js_iterator_delegate_throw",
                    throw_param_id,
                )),
            ))];
            // The drive loop now holds an inner result object.
            body.extend(
                route
                    .kind_id
                    .map(|kind| Stmt::Expr(Expr::LocalSet(kind, Box::new(Expr::Number(2.0))))),
            );
            body.push(set_state);
            body
        };
        if !route.is_async && catches.is_empty() && finallys.is_empty() {
            branches.push((in_interval, protocol_body));
            continue;
        }
        let protocol = Stmt::Try {
            byte_offset: route.byte_offset,
            body: protocol_body,
            catch: Some(CatchClause {
                param: Some((de_id, "__yield_star_throw_e".to_string())),
                body: route_to_outer_catch,
            }),
            finally: None,
            forof_completion: None,
        };
        branches.push((in_interval, vec![protocol]));
    }

    let mut out = fallback;
    for (condition, then_branch) in branches.into_iter().rev() {
        out = vec![Stmt::If {
            condition,
            then_branch,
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
            is_async: false,
            suspend_state_lo: 0,
            suspend_state_hi: 4,
            iter_id: 1,
            result_id: 2,
            kind_id: Some(8),
            resume_state: 1,
        };
        let mut next_local_id = 10;
        let routes = build_yield_star_return_routes(
            std::slice::from_ref(&route),
            3,
            4,
            5,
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
            is_async: false,
            suspend_state_lo: 0,
            suspend_state_hi: 4,
            iter_id: 1,
            result_id: 2,
            kind_id: Some(8),
            resume_state: 1,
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
