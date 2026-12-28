//! The async-step driver for `was_plain_async` generators (the Promise-
//! returning step closure that drives the state machine). Split out of
//! `lower.rs`.

use super::*;
use crate::generator::build_box_release_stmts;

/// Build the async step driver without allocating the `__iter` object.
/// allocation entirely. Used for `was_plain_async = true` generators
/// where the iter object is never observable from user code (the
/// async-step driver wraps the generator into a Promise-returning
/// shape; the user never holds an iterator handle). Captures the
/// next/throw closures directly as locals so the step body's
/// `__iter.next(value)` becomes a single LocalGet+Call instead of a
/// PropertyGet+Call. Also drops the `return` closure (never invoked
/// for plain-async — spec `gen.return()` can't be called when the
/// function returns a Promise instead of an iterator).
pub fn build_async_step_driver_direct(
    next_body: Vec<Stmt>,
    next_param_id: LocalId,
    next_captures: Vec<LocalId>,
    next_mutable_captures: Vec<LocalId>,
    // The error resume's routing of `throw_param_id` to the enclosing
    // catch/finally of the suspended state (`build_throw_routing`), continued
    // by the inlined dispatch. `None` when no try encloses any await: the
    // error resume is then a plain rethrow.
    throw_routing: Option<Vec<Stmt>>,
    throw_param_id: LocalId,
    next_local_id: &mut u32,
    next_func_id: &mut u32,
    captures_this: bool,
    captures_new_target: bool,
    enclosing_class: Option<String>,
    is_strict: bool,
    // Boxed body and control locals in this activation. Named at terminal
    // states; runtime closure lifetime tracking defers publication for any
    // cell an escaped closure can still observe.
    release_ids: &[LocalId],
    fn_offset: u32,
) -> Vec<Stmt> {
    // #691 Phase 2: the step closure does not capture itself. Body
    // uses `Expr::CurrentStepClosure` (reads INLINE_TRAP.current_step
    // TLS) instead of `LocalGet(step_id)`. The wrapper still needs a local to hand the
    // freshly-constructed closure to `Expr::AsyncFirstCall`, but it's a regular immutable
    // let (no `js_box_alloc`).
    let step_id = alloc_local(next_local_id);

    // Step closure params + locals
    let value_param_id = alloc_local(next_local_id);
    let is_error_param_id = alloc_local(next_local_id);
    let catch_e_id = alloc_local(next_local_id);
    let step_self_id = alloc_local(next_local_id);
    let awaited_id = alloc_local(next_local_id);
    let resumed_id = alloc_local(next_local_id);

    let step_func_id = {
        let id = *next_func_id;
        *next_func_id += 1;
        id
    };

    let any_ty = Type::Any;
    let bool_ty = Type::Boolean;

    let promise_global = || Expr::GlobalGet(0);
    // #854: paired resolve-builder kept alongside the used promise_reject for
    // symmetry of the async-step driver; not emitted on the current path.
    let _promise_resolve = |arg: Expr| Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: fn_offset,
            object: Box::new(promise_global()),
            property: "resolve".to_string(),
        }),
        args: vec![arg],
        type_args: vec![],
        byte_offset: fn_offset,
        callee_text: None,
    };
    let promise_reject = |arg: Expr| Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: fn_offset,
            object: Box::new(promise_global()),
            property: "reject".to_string(),
        }),
        args: vec![arg],
        type_args: vec![],
        byte_offset: fn_offset,
        callee_text: None,
    };

    // Rewrite every Return inside next_body to LabeledBreak(__step_done)
    // so they fall through to step's post-dispatch code instead of
    // exiting step entirely. The IterResultSet expression sets the
    // (value, done) TLS slots; LabeledBreak escapes the inlined body.
    let step_done_label = "__step_done".to_string();
    let mut next_body = next_body;
    rewrite_returns_to_labeled_break(&mut next_body, &step_done_label);

    // The inlined next_body references `next_param_id` (the original
    // `__val` parameter of the next closure). After fusion that ID
    // becomes a local of step; we initialize it from value_param_id
    // before running the body.
    let next_value_let = Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id: next_param_id,
        name: "__val".to_string(),
        ty: any_ty.clone(),
        mutable: false,
        init: Some(Expr::LocalGet(value_param_id)),
    };
    // step body
    //   try {
    //     "__step_done": do {
    //        if (isError) {
    //            // no try around an await: throw value; (caught by outer try)
    //            // otherwise: route value to the suspended state's
    //            //   catch/finally, then run the inlined dispatch
    //        } else { let __val = value; <next_body inlined> }
    //     } while (false);
    //   } catch (e) {
    //     if (isError) return Promise.reject(e);
    //     return __step(e, true);
    //   }
    //   if (js_iter_result_get_done()) return Promise.resolve(js_iter_result_get_value());
    //   return AsyncStepChain(js_iter_result_get_value(), __step);
    let direct_routes_enabled = throw_routing.is_some();
    let throw_arm: Vec<Stmt> = if let Some(mut routing) = throw_routing {
        rewrite_returns_to_labeled_break(&mut routing, &step_done_label);
        let mut body = vec![Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: throw_param_id,
            name: "__throw_val".to_string(),
            ty: any_ty.clone(),
            mutable: false,
            init: Some(Expr::LocalGet(value_param_id)),
        }];
        body.extend(routing);
        body
    } else {
        // No try encloses an await: the error resume is a plain rethrow. The
        // outer try/catch sees `isError` and returns Promise.reject.
        vec![Stmt::Throw(Expr::LocalGet(value_param_id))]
    };
    let labeled_body = if direct_routes_enabled {
        let mut normal_tail = next_body;
        let normal_sent = if normal_tail.is_empty() {
            None
        } else {
            Some(normal_tail.remove(0))
        };
        // `__val` is bound in the normal arm alone: an error resume holds
        // the reason in the value parameter, and `__val` is the value of a
        // normal completion (the next body's `__gen_sent = __val`, its one
        // read).
        assert!(
            !normal_tail
                .iter()
                .any(|s| crate::deforest::stmt_references_local(s, next_param_id))
        );
        let direct_dispatch = Stmt::If {
            condition: Expr::LocalGet(is_error_param_id),
            then_branch: throw_arm,
            else_branch: normal_sent.map(|stmt| vec![next_value_let, stmt]),
        };
        let mut body = vec![direct_dispatch];
        body.extend(normal_tail);
        body
    } else {
        let mut else_branch: Vec<Stmt> = vec![next_value_let];
        else_branch.extend(next_body);
        let dispatch_inner = Stmt::If {
            condition: Expr::LocalGet(is_error_param_id),
            then_branch: throw_arm,
            else_branch: Some(else_branch),
        };
        vec![dispatch_inner]
    };

    // Wrap dispatch in `do { dispatch; } while(false)` so the
    // wrapping `Stmt::Labeled` registers its label on a loop —
    // codegen's `label_targets` map is populated only for for/while/
    // do-while bodies, so plain `Stmt::Labeled { body: If }` would
    // leave LabeledBreak with no jump target. DoWhile with a constant-
    // false condition runs the body exactly once.
    let labeled_loop = Stmt::Labeled {
        label: step_done_label.clone(),
        body: Box::new(Stmt::DoWhile {
            body: labeled_body,
            condition: Expr::Bool(false),
        }),
    };

    // #7933: the two terminal states of a plain-async activation. Everything
    // else in this body either suspends (`AsyncStepChain`) or re-enters the
    // step (`__step_self(e, true)`), and reaches one of these two later.
    //
    //   1. `IterResultGetDone` — the body ran to a `return` (which also set
    //      `__gen_done`), so the activation resolves.
    //   2. the catch arm's `isError` branch — an exception escaped the body
    //      while already in the error re-entry, i.e. no user `catch` handled
    //      it, so the activation rejects.
    //
    // A resume that still arrives afterwards is harmless: it writes `__gen_sent`
    // before reading it, then short-circuits on the un-released `__gen_done` and
    // re-runs these (idempotent) stores.
    let reject_arm: Vec<Stmt> = {
        let mut stmts = build_box_release_stmts(release_ids);
        stmts.push(Stmt::Return(
            Some(promise_reject(Expr::LocalGet(catch_e_id))),
            fn_offset,
        ));
        stmts
    };
    let resolve_arm: Vec<Stmt> = {
        let mut stmts = build_box_release_stmts(release_ids);
        // Optimized: AsyncStepDone reuses INLINE_TRAP_NEXT instead of
        // allocating a fresh `Promise.resolve(value)` Promise. Saves one
        // js_promise_resolved alloc per async function call (50k/run on
        // promise_all_chains). The return value already lives in the
        // iter-result TLS slot, and a box release neither allocates nor
        // collects, so ordering the releases first cannot disturb it.
        stmts.push(Stmt::Return(
            Some(Expr::AsyncStepDone {
                value: Box::new(Expr::IterResultGetValue),
                step_closure: Box::new(Expr::LocalGet(step_self_id)),
            }),
            fn_offset,
        ));
        stmts
    };

    // Settled self-next continuation: when the await that suspends this resume
    // is already determined and the runtime proves the FIFO round trip is
    // unobservable (`AsyncStepResumeNow`), the step re-runs its dispatch in
    // place with the awaited result as the next resume value. A decline falls
    // through to the ordinary `AsyncStepChain` publication, unchanged.
    // The admitted branch falls off the end of the loop body, so the loop's
    // ordinary back-edge safepoint poll (emitted at a non-terminated body end)
    // covers every in-place resume; the decline branch returns.
    // The awaited value is read from the iter-result cell once and handed on
    // by value: to the probe, to the decline publication, and (as the probe's
    // result) to the next resume. The probe returns the TDZ sentinel on a
    // decline, which `AsyncStepDeclined` tests: `__step_resumed` holds the
    // settled value OR that sentinel, so the next resume value is read
    // through `AsyncStepAdmitted`, the settled value alone.
    let continue_in_place = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: awaited_id,
            name: "__step_awaited".to_string(),
            ty: any_ty.clone(),
            mutable: false,
            init: Some(Expr::IterResultGetValue),
        },
        Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: resumed_id,
            name: "__step_resumed".to_string(),
            ty: any_ty.clone(),
            mutable: false,
            init: Some(Expr::AsyncStepResumeNow {
                value: Box::new(Expr::LocalGet(awaited_id)),
                step_closure: Box::new(Expr::LocalGet(step_self_id)),
            }),
        },
        Stmt::If {
            condition: Expr::AsyncStepDeclined(Box::new(Expr::LocalGet(resumed_id))),
            then_branch: vec![Stmt::Return(
                Some(Expr::AsyncStepChain {
                    value: Box::new(Expr::LocalGet(awaited_id)),
                    step_closure: Box::new(Expr::LocalGet(step_self_id)),
                }),
                fn_offset,
            )],
            else_branch: Some(vec![
                Stmt::Expr(Expr::LocalSet(
                    value_param_id,
                    Box::new(Expr::AsyncStepAdmitted {
                        resumed: Box::new(Expr::LocalGet(resumed_id)),
                        awaited: Box::new(Expr::LocalGet(awaited_id)),
                    }),
                )),
                Stmt::Expr(Expr::LocalSet(
                    is_error_param_id,
                    Box::new(Expr::Bool(false)),
                )),
            ]),
        },
    ];
    let mut resume_body = vec![
        Stmt::Try {
            byte_offset: fn_offset,
            body: vec![labeled_loop],
            catch: Some(CatchClause {
                param: Some((catch_e_id, "__step_catch_e".to_string())),
                body: vec![
                    Stmt::If {
                        condition: Expr::LocalGet(is_error_param_id),
                        then_branch: reject_arm,
                        else_branch: None,
                    },
                    // Use the step closure captured at entry so nested
                    // calls cannot disturb the TLS self-reference before
                    // the error re-entry path runs.
                    Stmt::Return(
                        Some(Expr::Call {
                            byte_end: 0,
                            callee: Box::new(Expr::LocalGet(step_self_id)),
                            args: vec![Expr::LocalGet(catch_e_id), Expr::Bool(true)],
                            type_args: vec![],
                            byte_offset: fn_offset,
                            callee_text: None,
                        }),
                        fn_offset,
                    ),
                ],
            }),
            finally: None,
            forof_completion: None,
        },
        Stmt::If {
            condition: Expr::IterResultGetDone,
            then_branch: resolve_arm,
            else_branch: None,
        },
    ];
    resume_body.extend(continue_in_place);
    let resume_loop = Stmt::While {
        condition: Expr::Bool(true),
        body: resume_body,
    };
    let step_body: Vec<Stmt> = vec![
        Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: step_self_id,
            name: "__step_self".to_string(),
            ty: any_ty.clone(),
            mutable: false,
            init: Some(Expr::CurrentStepClosure),
        },
        resume_loop,
    ];

    // #691 Phase 2: step_id is NOT captured — the body reads its own
    // pointer via `Expr::CurrentStepClosure` (INLINE_TRAP.current_step
    // TLS). This saves one capture slot per step closure and removes
    // the per-invocation `js_box_alloc` for step_id.
    let mut step_captures: Vec<LocalId> = next_captures;
    step_captures.sort();
    step_captures.dedup();
    let step_mut_captures: Vec<LocalId> = next_mutable_captures;

    let step_closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: fn_offset,
        func_id: step_func_id,
        params: vec![
            perry_hir::Param {
                byte_offset: fn_offset,
                id: value_param_id,
                name: "__step_value".to_string(),
                ty: any_ty.clone(),
                is_rest: false,
                optional: false,
                default: None,
                decorators: Vec::new(),
                arguments_object: None,
            },
            perry_hir::Param {
                byte_offset: fn_offset,
                id: is_error_param_id,
                name: "__step_is_error".to_string(),
                ty: bool_ty.clone(),
                is_rest: false,
                optional: false,
                default: None,
                decorators: Vec::new(),
                arguments_object: None,
            },
        ],
        return_type: any_ty.clone(),
        body: step_body,
        captures: step_captures,
        mutable_captures: step_mut_captures,
        captures_this,
        captures_new_target,
        enclosing_class: enclosing_class.clone(),
        is_arrow: false,
        is_strict,
        is_async: false,
        is_generator: false,
        construct_only: false,
    };

    // Outer wrapper:
    //   let __step = <step_closure>;     // #691 Phase 2: immutable,
    //                                    //   no js_box_alloc
    //   return AsyncFirstCall(__step);   // sets TLS, calls
    //                                    //   step(undefined, false)
    let mut wrapper: Vec<Stmt> = Vec::with_capacity(2);
    wrapper.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: step_id,
            name: "__async_step".to_string(),
            ty: any_ty.clone(),
            mutable: false,
            init: Some(step_closure),
        },
        Stmt::Return(
            Some(Expr::AsyncFirstCall {
                step_closure: Box::new(Expr::LocalGet(step_id)),
            }),
            fn_offset,
        ),
    ]);
    wrapper
}
