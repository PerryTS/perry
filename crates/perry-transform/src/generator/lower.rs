//! Generator-function state-machine lowering and async step-driver construction.
//!
//! The big `transform_generator_function*` entry points live here; cohesive
//! helper groups are split into sibling modules under `lower/`.

use super::*;

mod abrupt;
mod async_step;
mod call_this;
mod fixed_state;
mod private_brand;
mod resume;
mod yield_await;

// Re-export the moved items that the trunk (and sibling modules, via
// `use super::*`) reference. Globs do not propagate transitively in this
// repo, so spell every cross-module symbol explicitly.
pub(crate) use abrupt::{
    build_abrupt_routing, build_completion_resume_stmts, build_finally_run_stmts,
    build_throw_routing, build_yield_star_return_routes, build_yield_star_throw_routes,
    wrap_dispatch_loop, PendingCompletion,
};
pub(crate) use async_step::build_async_step_driver_direct;
pub(crate) use call_this::generator_body_uses_call_this;
pub(crate) use private_brand::restore_in_class_closures;
pub(crate) use resume::{wrap_async_gen_step_body, wrap_generator_resume_body};
pub(crate) use yield_await::await_async_generator_yield_operands;

/// #6709: read the currently-running step closure (`Expr::CurrentStepClosure`).
fn current_step() -> Expr {
    Expr::CurrentStepClosure
}

/// #6709: `AsyncStepChain(value, __step_self)` — suspend the async-generator
/// activation on the microtask queue (an inner `await`) and resume the step
/// when `value` settles.
fn async_step_chain(value: Expr) -> Expr {
    Expr::AsyncStepChain {
        value: Box::new(value),
        step_closure: Box::new(current_step()),
    }
}

/// #6709: `AsyncStepDone({value, done}, __step_self)` — settle THIS activation's
/// result Promise with the iterator-result object (a consumer `yield` or the
/// generator's completion) and stop, leaving the state machine suspended for
/// the next `.next()`.
fn async_step_resolve(iter_result: Expr) -> Expr {
    Expr::AsyncStepDone {
        value: Box::new(iter_result),
        step_closure: Box::new(current_step()),
    }
}

/// #6709: Build the `while (true) { <state dispatch> }` body over `states`.
///
/// `async_step = false` reproduces the historical sync-generator / busy-wait
/// shape: yield/done states `return {value, done}`, and (async-generator only)
/// `await` states busy-wait inline (`__sent = await value; continue`). This
/// feeds the `.return()` closure and sync generators unchanged.
///
/// `async_step = true` is the async-generator suspend shape: `await` states
/// `return AsyncStepChain(value, __step_self)` (suspend on the microtask
/// queue); yield/done states still emit `return {value, done}` here — the
/// caller runs [`wrap_iter_result_returns_in_async_step_done`] over the FINAL
/// step body afterward to convert every iter-result return into an
/// `AsyncStepDone` that settles the activation's result Promise. Splitting it
/// this way lets the wrap also cover returns that `wrap_dispatch_loop` and the
/// throw-routing inject later.
#[allow(clippy::too_many_arguments)]
fn build_dispatch_while_body(
    states: &[State],
    async_step: bool,
    fixed_state: bool,
    state_id: LocalId,
    done_id: LocalId,
    sent_id: LocalId,
    step_id: Option<LocalId>,
    // The generator function construct: the dispatch scaffolding that
    // completes the generator stands there.
    fn_offset: u32,
) -> Vec<Stmt> {
    let mut while_body: Vec<Stmt> = Vec::new();
    let mut cases = Vec::new();
    for state in states {
        let num = state.num;
        let mut case_body = state.body.clone();
        match &state.exit {
            StateExit::Yield {
                value,
                next_state,
                passthrough,
                byte_offset,
            } => {
                if body_contains_return(&case_body) {
                    prepend_done_before_returns(&mut case_body, done_id);
                    rewrite_returns_as_done(&mut case_body);
                }
                case_body.push(Stmt::Expr(Expr::LocalSet(
                    state_id,
                    Box::new(Expr::Number(*next_state as f64)),
                )));
                if let Some(kind_id) = passthrough {
                    // A sync `yield*` re-yields what its pull returned: a raw
                    // value from a fixed-state delegate, or its inner result
                    // object. The pull's kind is this step's kind.
                    let step_id = step_id.expect("passthrough yields are fixed-state");
                    case_body.push(Stmt::Expr(Expr::LocalSet(
                        step_id,
                        Box::new(Expr::LocalGet(*kind_id)),
                    )));
                    case_body.push(Stmt::Return(Some(value.clone()), *byte_offset));
                } else {
                    case_body.push(Stmt::Return(
                        Some(make_iter_result(value.clone(), false)),
                        *byte_offset,
                    ));
                }
            }
            StateExit::Await {
                value,
                next_state,
                byte_offset,
            } => {
                // A user `return X` can sit in a yield/await-free control-flow
                // block (e.g. `if (c) return X;`) that the linearizer's catch-all
                // accumulated into this Await state's body ahead of the `await`.
                // Rewrite it exactly like the Yield/Goto/Done arms so the step
                // closure settles via an iter-result completion (which the later
                // `wrap_iter_result_returns_in_async_step_done` pass converts to
                // `AsyncStepDone`) instead of escaping as a raw return with the
                // wrong completion shape / a stale `__done` flag.
                if body_contains_return(&case_body) {
                    prepend_done_before_returns(&mut case_body, done_id);
                    rewrite_returns_as_done(&mut case_body);
                }
                case_body.push(Stmt::Expr(Expr::LocalSet(
                    state_id,
                    Box::new(Expr::Number(*next_state as f64)),
                )));
                if async_step {
                    // Suspend on the microtask queue; resume delivers the
                    // settled value through `__sent`.
                    case_body.push(Stmt::Return(
                        Some(async_step_chain(value.clone())),
                        *byte_offset,
                    ));
                } else {
                    // Busy-wait fallback (the `.return()` continuation path):
                    // evaluate the await inline and continue to the next state.
                    case_body.push(Stmt::Expr(Expr::LocalSet(
                        sent_id,
                        Box::new(Expr::Await(Box::new(value.clone()), *byte_offset)),
                    )));
                    case_body.push(Stmt::Continue);
                }
            }
            StateExit::Goto(next_state) => {
                if body_contains_return(&case_body) {
                    prepend_done_before_returns(&mut case_body, done_id);
                    rewrite_returns_as_done(&mut case_body);
                }
                case_body.push(Stmt::Expr(Expr::LocalSet(
                    state_id,
                    Box::new(Expr::Number(*next_state as f64)),
                )));
                case_body.push(Stmt::Continue);
            }
            StateExit::Done => {
                let has_return = body_contains_return(&case_body);
                if has_return {
                    prepend_done_before_returns(&mut case_body, done_id);
                    rewrite_returns_as_done(&mut case_body);
                    let last_is_return = matches!(case_body.last(), Some(Stmt::Return(_, _)));
                    if !last_is_return {
                        case_body.push(Stmt::Expr(Expr::LocalSet(
                            done_id,
                            Box::new(Expr::Bool(true)),
                        )));
                        case_body.push(Stmt::Return(
                            Some(make_iter_result(Expr::Undefined, true)),
                            fn_offset,
                        ));
                    }
                } else {
                    case_body.push(Stmt::Expr(Expr::LocalSet(
                        done_id,
                        Box::new(Expr::Bool(true)),
                    )));
                    case_body.push(Stmt::Return(
                        Some(make_iter_result(Expr::Undefined, true)),
                        fn_offset,
                    ));
                }
            }
        }

        if fixed_state {
            cases.push(perry_hir::SwitchCase {
                test: Some(Expr::Number(num as f64)),
                body: case_body,
            });
            continue;
        }
        while_body.push(Stmt::If {
            condition: Expr::Compare {
                byte_offset: fn_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(state_id)),
                right: Box::new(Expr::Number(num as f64)),
            },
            then_branch: case_body,
            else_branch: None,
        });
    }

    // Default: done
    while_body.push(Stmt::Expr(Expr::LocalSet(
        done_id,
        Box::new(Expr::Bool(true)),
    )));
    while_body.push(Stmt::Return(
        Some(make_iter_result(Expr::Undefined, true)),
        fn_offset,
    ));
    if fixed_state {
        cases.push(perry_hir::SwitchCase {
            test: None,
            body: while_body,
        });
        return vec![Stmt::Switch {
            byte_offset: fn_offset,
            discriminant: Expr::LocalGet(state_id),
            cases,
        }];
    }
    while_body
}

/// #6709: Rewrite every `Stmt::Return(Some(<iter-result object>))` in an
/// async-generator step body into `return AsyncStepDone(<iter-result>,
/// __step_self)`, so a consumer `yield` / completion settles the activation's
/// result Promise with `{value, done}` instead of returning the raw object.
/// `AsyncStepChain` (await) returns are NOT iter-result objects, so they are
/// left untouched. Does not descend into nested closures (their returns are
/// their own). Recurses through control flow.
fn wrap_iter_result_returns_in_async_step_done(stmts: &mut Vec<Stmt>) {
    for stmt in stmts.iter_mut() {
        match stmt {
            Stmt::Return(Some(expr), _) => {
                if is_iter_result(expr) {
                    let inner = std::mem::replace(expr, Expr::Undefined);
                    *expr = async_step_resolve(inner);
                }
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                wrap_iter_result_returns_in_async_step_done(then_branch);
                if let Some(eb) = else_branch {
                    wrap_iter_result_returns_in_async_step_done(eb);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } | Stmt::For { body, .. } => {
                wrap_iter_result_returns_in_async_step_done(body);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                wrap_iter_result_returns_in_async_step_done(body);
                if let Some(c) = catch {
                    wrap_iter_result_returns_in_async_step_done(&mut c.body);
                }
                if let Some(f) = finally {
                    wrap_iter_result_returns_in_async_step_done(f);
                }
            }
            Stmt::Switch { cases, .. } => {
                for case in cases.iter_mut() {
                    wrap_iter_result_returns_in_async_step_done(&mut case.body);
                }
            }
            Stmt::Labeled { body, .. } => {
                let mut v = vec![std::mem::replace(body.as_mut(), Stmt::Break)];
                wrap_iter_result_returns_in_async_step_done(&mut v);
                **body = v.into_iter().next().unwrap();
            }
            _ => {}
        }
    }
}

/// Transform a single generator function into a state machine.
pub fn transform_generator_function(
    func: &mut Function,
    next_local_id: &mut u32,
    next_func_id: &mut u32,
) -> (Vec<LocalId>, Vec<LocalId>) {
    transform_generator_function_with_extra_captures(
        func,
        next_local_id,
        next_func_id,
        &[],
        &[],
        false,
        false,
        None,
    )
}

/// Issue #1021: variant that augments the internally-generated
/// next/return/throw/step closures with extra captures from an enclosing
/// scope. Used when this transform is applied to a synthetic Function
/// built from an `Expr::Closure` body — the body's `LocalGet`s to
/// outer-scope variables (e.g. `server` in `app.listen(port, async () =>
/// { ... server.close() })`) need those LocalIds in the step closure's
/// captures so Perry's transitive closure-capture mechanism (see
/// `expr.rs:4984-4997`) resolves them via the enclosing closure pointer.
///
/// For top-level fns (`extra_captures` empty) the behavior is identical
/// to the pre-refactor implementation.
pub fn transform_generator_function_with_extra_captures(
    func: &mut Function,
    next_local_id: &mut u32,
    next_func_id: &mut u32,
    extra_captures: &[LocalId],
    extra_mutable_captures: &[LocalId],
    captures_this: bool,
    captures_new_target: bool,
    enclosing_class: Option<String>,
) -> (Vec<LocalId>, Vec<LocalId>) {
    let provenance_first = *next_func_id;
    // Generator bodies run later inside synthesized step closures, so direct
    // `this` reads need the receiver from the original generator call.
    let fn_offset = func.byte_offset;
    let captures_this = captures_this || generator_body_uses_call_this(&func.body);
    let private_brand_id =
        private_brand::uses_private_names(&mut func.body).then(|| alloc_local(next_local_id));

    // Remember whether this was an async generator (`async function*`).
    // Async generators are still lowered via the same state-machine
    // transform, but:
    //
    //   (1) The outer wrapper must NOT be marked `is_async` anymore —
    //       otherwise `Stmt::Return` in the LLVM backend wraps the
    //       `{ next, return, throw }` iterator object in
    //       `js_promise_resolved`, so `gen.next()` at the call site
    //       dereferences a Promise pointer as if it were an object
    //       and segfaults.
    //
    //   (2) The `.next()` / `.return()` / `.throw()` closure bodies
    //       wrap their iter-result object in a resolved Promise, so
    //       callers can still write `await gen.next()` and get
    //       `{ value, done }` back (matching async-generator semantics
    //       where `.next()` always returns a Promise).
    //
    // A non-async generator keeps the direct iter-result return path.
    let is_async_generator = func.is_async;
    let fixed_state = !is_async_generator && !func.was_plain_async;
    let mut shared_with_user = std::collections::HashSet::new();
    fixed_state::collect_user_closure_refs(&func.body, &mut shared_with_user);
    func.is_async = false;

    // Spec: generator/async-generator parameter binding
    // (FunctionDeclarationInstantiation) runs *synchronously* when the function
    // is called — before the generator object is created — so an
    // iterator/RequireObjectCoercible/TDZ error during destructuring or default
    // evaluation throws at call time, not on the first `.next()`. Lowering
    // prepends the param prologue (default guards + destructuring binding) to
    // the body; here we lift those leading statements out so they run in the
    // outer wrapper (run-at-call) rather than state 0 of the state machine.
    // `gen_prologue_len` returns 0 for generators with no destructuring/default
    // params, leaving this fully inert for the common case.
    //
    // A method that reads `super` binds its lexical home
    // (`let __perry_method_home = ClassMethodHome`, perry-hir
    // `lower_decl/class_home.rs`). That expression names the CALLED method
    // object, so it runs in the outer wrapper too: evaluated inside the state
    // machine it names the step closure, and `super.m()` after an `await`
    // threw "value is not a function". It is found by its shape, not its
    // index: class-capture rebinds can be inserted ahead of it. It reads only
    // the callee, so running it first is order-preserving.
    let method_home: Vec<Stmt> = match func.body.iter().position(|stmt| {
        matches!(
            stmt,
            Stmt::Let {
                init: Some(Expr::ClassMethodHome { .. }),
                ..
            }
        )
    }) {
        Some(at) => vec![func.body.remove(at)],
        None => Vec::new(),
    };
    let prologue_len = super::gen_prologue_len(func.id);
    let mut param_prologue: Vec<Stmt> = method_home;
    if prologue_len > 0 && prologue_len <= func.body.len() {
        param_prologue.extend(func.body.drain(..prologue_len));
    }
    // Locals the prologue binds (destructured targets + scaffolding temps). They
    // are written in the outer wrapper but read by the state machine, so they
    // must be boxed captures like any other cross-state local.
    let prologue_hoist = collect_hoisted_vars(&param_prologue);

    // #321: hoist `yield` / `yield*` that live inside a larger expression
    // (`return (yield 1) + (yield 2)`, call args, array/object literals, etc.)
    // into ordered `let __ygen_N = yield E;` temps so the linearizer below only
    // ever encounters a yield at a position it already splits into states.
    // Without this, a buried yield falls into the linearizer's catch-all and
    // codegen lowers it via the "generators not implemented" arm (returns 0.0)
    // — the resumed value is dropped and the generator never suspends at it.
    // The temps land as `Stmt::Let` in the body, so `collect_hoisted_vars`
    // below picks them up and boxes/preallocates them like any other hoisted
    // local. Allocated before `local_id_before` so they are not double-counted
    // in `extra_local_ids`.
    hoist_yields_in_stmts(&mut func.body, next_local_id);

    // Async generators await each `yield` operand before delivering it (spec
    // `AsyncGeneratorYield(? Await(value))`). Run after `hoist_yields` so every
    // remaining yield is at a statement-level position this pass recognises.
    if is_async_generator {
        await_async_generator_yield_operands(&mut func.body, next_local_id);
        // #6709: hoist every non-top-level `await` (nested in a call arg, a
        // binary operand, an if/while condition, …) into a fresh
        // `let __awaitN = await <expr>;` at statement level — including the
        // yield-operand awaits just inserted above — so `linearize_body`'s
        // `StateExit::Await` arms see each `await` in a position they split
        // into a suspend state. Mirrors the plain-async pre-pass
        // (`transform_async_to_generator`), which does the same before it
        // rewrites `await`→`yield`.
        crate::async_to_generator::hoist_awaits_in_stmts(&mut func.body, next_local_id);
    }

    // A captured catch parameter becomes a `let` of its catch body first, so
    // the passes below give it one binding per entry, as they do any `let`.
    bind_catch_params_per_entry(&mut func.body, next_local_id);

    // #6354: a per-iteration binding a closure WRITES that also outlives a
    // suspend is fixed by neither #6345 path (a value snapshot would drop the
    // write, so it stays in `mutable_captures` and keeps its shared box). Back
    // each such binding with a one-element heap cell BEFORE the #6345 passes
    // run: the cell reference is then a read-only per-iteration capture the
    // snapshot below handles, while writes go to the shared element. See
    // `per_iteration.rs` part 3.
    // A loop that redeclares a parameter with `var` writes the parameter.
    let mut outer_ids: std::collections::HashSet<LocalId> =
        func.params.iter().map(|p| p.id).collect();
    outer_ids.extend(prologue_hoist.iter().map(|(id, _, _)| *id));
    let cell_ids = collect_written_suspended_loop_captures(&func.body, &outer_ids);
    rewrite_written_captures_to_cells(&mut func.body, &cell_ids, next_local_id);

    // #6345: decide which loop bindings must NOT be hoisted into the
    // activation-wide box frame, and snapshot the ones that outlive a suspend
    // into per-state locals. Both run BEFORE `linearize_body` so the inserted
    // `Let`s land in the same state as the closure that reads them, and before
    // `local_id_before` below so the new ids are not swept into
    // `extra_local_ids` (which is force-preallocated).
    let per_iteration_ids = collect_per_iteration_ids(&func.body, &outer_ids);
    let mut no_hoist_ids = snapshot_suspended_loop_captures(
        &mut func.body,
        next_local_id,
        &per_iteration_ids,
        &outer_ids,
    );
    no_hoist_ids.extend(per_iteration_ids);

    let state_id = alloc_local(next_local_id);
    let done_id = alloc_local(next_local_id);
    let sent_id = alloc_local(next_local_id); // value passed by caller via next(val)
    let executing_id = alloc_local(next_local_id);
    // A fixed-state record's fifth control: the kind of the step its resume
    // body returns (see `fixed_state::record_step_kinds`).
    let step_id = fixed_state.then(|| alloc_local(next_local_id));
    // Its sixth control: the instance's [[Prototype]] holder, written only by
    // the runtime at the birth (`js_generator_create`) and never read by the
    // body: the prototype object, or the owner function while its original
    // prototype is unmaterialized.
    let proto_ctl_id = fixed_state.then(|| alloc_local(next_local_id));
    // #4438 B2-finally: the completion record of a suspending `finally`, set
    // when it is entered and finished at its completion check. One per nesting
    // depth of such `finally` bodies: the deeper ones are added below.
    let mut pending = vec![PendingCompletion {
        kind: alloc_local(next_local_id),
        value: alloc_local(next_local_id),
    }];

    // #6709: the shared async-generator step closure. `.next(v)`/`.throw(e)`
    // are thin outer closures that call `js_async_generator_resume(__agstep,
    // v, is_error)`; `__agstep` drives the state machine and suspends inner
    // `await`s on the microtask queue. It is boxed + captured like the other
    // state-machine internals so `.next`/`.throw` resolve it per-call.
    // An async generator's single private step body takes its operation as
    // its second parameter: false = next, true = throw (also the values an
    // `await` re-entry passes), 2 = return. The step closure is the record's
    // body; the runtime birth (`js_async_generator_create`) owns it.
    let async_op_id = is_async_generator.then(|| alloc_local(next_local_id));

    // Collect all states from the generator body
    let mut states: Vec<State> = Vec::new();
    let mut current: Vec<Stmt> = Vec::new();
    let mut state_num: u32 = 0;

    // Track IDs allocated during linearization (e.g. yield* delegation vars)
    let local_id_before = *next_local_id;
    // Catch routes collected during linearization. Each route records the
    // state interval protected by one `try` plus the state after its `catch`.
    // The .throw() closure uses that interval to route a rejected await to
    // the matching catch handler instead of always using the first catch.
    let mut catches: Vec<CatchRoute> = Vec::new();
    // #4374: finally blocks collected during linearization, so the
    // .return()/.throw() closures can run pending finallys on abrupt
    // completion. Innermost finallys are pushed first (the recursion into a
    // try body collects nested finallys before the enclosing one).
    let mut finallys: Vec<FinallyRoute> = Vec::new();
    // Tell the linearizer whether `yield*` should delegate through the
    // async-iterator protocol (await each delegated `next()`); see the `yield*`
    // arms in `linearize.rs`.
    super::linearize::set_linearize_async_generator(is_async_generator);
    super::linearize::set_linearize_plain_async(func.was_plain_async);
    super::linearize::reset_delegation_routes();
    linearize_body(
        &func.body,
        &mut states,
        &mut current,
        &mut state_num,
        state_id,
        next_local_id,
        sent_id,
        &mut catches,
        &mut finallys,
    );
    // `yield *` delegation regions (async generators only), used below so that
    // `gen.return(v)` while suspended inside a `yield *` forwards into the
    // delegated iterator's `return` method (spec `yield *` step 6.c).
    let delegations = super::linearize::take_delegation_routes();
    let mut extra_local_ids: Vec<LocalId> = (local_id_before..*next_local_id).collect();

    // Push final state (code after last yield / end of function)
    states.push(State {
        num: state_num,
        body: current,
        exit: StateExit::Done,
    });
    extra_local_ids.extend(replayed_header_locals(&func.body, &states, local_id_before));

    if func.was_plain_async {
        super::linearize::pair_await_sites(&mut states, sent_id, next_local_id);
    }

    // #4438 B2-finally: whether any yielding finally needs the pending-completion
    // record + routing machinery (kept off for generators without one).
    let has_yielding_finally = finallys.iter().any(|f| f.finally_entry_state.is_some());
    let deepest = finallys
        .iter()
        .filter(|f| f.finally_entry_state.is_some())
        .map(|f| f.depth)
        .max();
    pending.resize_with(deepest.unwrap_or(0) + 1, || PendingCompletion {
        kind: alloc_local(next_local_id),
        value: alloc_local(next_local_id),
    });
    let pending_ids: Vec<LocalId> = pending
        .iter()
        .filter(|_| has_yielding_finally)
        .flat_map(|p| [p.kind, p.value])
        .collect();

    // Collect hoisted var IDs first so we know which Lets to rewrite.
    //
    // #6345: NOT every body `Let` may be hoisted. A `let`/`const` declared in a
    // loop gets a FRESH binding per iteration, and a closure made in iteration
    // k must capture iteration k's binding. Hoisting moves the declaration into
    // the activation-wide `PreallocateBoxes` frame (one box per call), which
    // collapses every iteration onto a single cell — so all closures read the
    // last value (`for (let i…) { const j = i; fns.push(() => j) }` printed the
    // final `j` N times). `no_hoist_ids` (computed above) holds the bindings
    // that keep their in-loop declaration — where codegen re-executes and
    // re-boxes them every iteration, exactly as the non-async path does — plus
    // the per-state snapshot locals. `var` and anything else live across an
    // `await` is excluded there and keeps today's hoisting.
    let mut hoisted_for_rewrite: Vec<(LocalId, String, Type)> = collect_hoisted_vars(&func.body)
        .into_iter()
        .filter(|(id, _, _)| !no_hoist_ids.contains(id))
        .collect();
    if fixed_state || func.was_plain_async {
        let locals = fixed_state::state_local_ids(
            &states,
            &shared_with_user,
            &catches,
            &finallys,
            &delegations,
        );
        hoisted_for_rewrite.retain(|(id, _, _)| !locals.contains(id));
        extra_local_ids.retain(|id| !locals.contains(id));
    }
    // A hoisted user binding keeps its declaration in its state body: the
    // declarator `const x = e` initializes the binding (it ends the dead zone
    // with the value); it is not an assignment. Codegen lowers a `Let` whose
    // id is already bound (the step closure's captured cell) as the store into
    // that cell, so no shadow slot appears, and every analysis sees the same
    // declaration a sync body has (`const` stays immutable, the binding keeps
    // its declared type). The outer wrapper only reserves the storage (the
    // stubs below). `decl_facts` is what those declarations say.
    let decl_facts = collect_hoisted_decl_facts(&func.body);
    // The compiler's own temps (linearization temps, the lifted parameter
    // prologue) are assigned, not declared, in the state bodies: they are the
    // ids rewritten from `Let` to `LocalSet` below.
    let mut hoisted_ids: std::collections::HashSet<LocalId> = Default::default();
    // Linearization allocates additional locals for state-spanning values
    // (including the resume and condition temporaries for a `yield` in a loop
    // condition). They are preallocated and captured below just like ordinary
    // hoisted bindings, so a `Let` left inside a resume state would allocate a
    // shadow box: the state writes the shadow, while later `LocalGet`s read the
    // untouched captured box. Rewrite those declarations to assignments to
    // the preallocated capture too.
    hoisted_ids.extend(extra_local_ids.iter().copied());
    // The lifted param prologue defines locals (destructured targets + temps)
    // that the state machine reads; treat them as hoisted so their `Let`s route
    // through the prealloc box (`js_box_set`) instead of shadowing the capture.
    for (id, _, _) in &prologue_hoist {
        hoisted_ids.insert(*id);
    }

    // #4438 B2-finally: append the completion-resume check to each yielding
    // finally's completion-check state. After the finally body runs (on either
    // the happy path or an abrupt completion routed into it), re-raise a pending
    // throw/return; on the normal path (kind 0) it's inert and the
    // state falls through to post-finally.
    //
    // Async generators need this for the same reason sync ones do: now that the
    // dispatch loop routes body-internal throws (below), a throw routed into a
    // yielding finally must be re-raised after the finally body — otherwise it is
    // silently swallowed.
    for route in &finallys {
        let Some(check) = route.completion_check_state else {
            continue;
        };
        let resume = build_completion_resume_stmts(
            route,
            check,
            &pending,
            done_id,
            state_id,
            &finallys,
            &hoisted_ids,
            fn_offset,
        );
        for state in &mut states {
            if state.num == check {
                state.body.extend(resume.iter().cloned());
            } else if matches!(state.exit, StateExit::Goto(next)
                if Some(next) == route.finally_entry_state)
            {
                // The end of the `try`: the `finally` is entered normally.
                state.body.push(Stmt::Expr(Expr::LocalSet(
                    pending[route.depth].kind,
                    Box::new(Expr::Number(0.0)),
                )));
            }
        }
    }

    // Rewrite `Let { id, init: Some(expr) }` → `Expr(LocalSet(id, expr))` for hoisted
    // variables inside state bodies. Without this, the Let creates a fresh local that
    // shadows the captured box, and subsequent mutations in other states don't see the
    // update.
    //
    // Issue #256: must recurse into nested control-flow (For/While/If/Try/Switch
    // bodies). A for-of loop inside a state body desugars to a `for (let i = 0;
    // i < arr.length; ++i) { let v = arr[i]; ... }` shape; without the recursion
    // the inner `let v` and `let i` stay as Lets and create shadow slots that
    // hide the outer captured box. Manifested as `for (const v of arr) sum += v`
    // returning sum=0 inside transformed async functions (test_issue_233).
    // A hoisted lexical binding the HIR seeds with the TDZ sentinel lives in
    // the activation's cell, like every hoisted binding: the dead zone is a
    // fact of that cell. The outer wrapper seeds it, once per activation, and
    // the state bodies' `PreallocateTdzBoxes` drop the binding: in the step
    // closure that statement would mint a second, step-local cell that no
    // capture reads, while the activation's cell started as `undefined`.
    let tdz_hoisted_ids: std::collections::HashSet<LocalId> = hoisted_for_rewrite
        .iter()
        .map(|(id, _, _)| *id)
        .filter(|id| decl_facts.tdz.contains(id))
        .filter(|id| !fixed_state || shared_with_user.contains(id))
        .collect();
    for state in &mut states {
        strip_tdz_preallocs_in_stmts(&mut state.body, &tdz_hoisted_ids);
        rewrite_hoisted_lets_in_stmts(&mut state.body, &hoisted_ids);
        // `let x;` of a TDZ-seeded binding ends its dead zone with
        // `undefined`. In the step closure the binding is a capture whose
        // cell the activation holds, so the declaration says so: it
        // initializes the cell with `undefined`. (A `var x;` keeps its value
        // and is never TDZ-seeded.)
        initialize_tdz_lets_in_stmts(&mut state.body, &decl_facts.tdz);
    }

    // Build the `while (true) { <state dispatch> }` body. #6709: for async
    // generators, `.next()`/`.throw()` drive the state machine through an
    // async-step driver, so `await` states must suspend on the microtask queue
    // (`async_step = true`). Sync generators and the `was_plain_async` path use
    // the historical shape (`async_step = false`); they have no `await` states.
    let while_body = build_dispatch_while_body(
        &states,
        is_async_generator,
        fixed_state,
        state_id,
        done_id,
        sent_id,
        step_id,
        fn_offset,
    );

    // The next() closure parameter — receives the value from next(val) calls
    let next_param_id = alloc_local(next_local_id);

    // #4374: clone the state-dispatch loop so the .throw() closure can
    // *continue* the state machine after running a catch handler.
    let while_body_for_throw = while_body.clone();
    // #4438 B2-finally: a `.return()` that routes into a yielding finally must
    // keep driving the state machine so the finally's `yield`s/`await`s run.
    // #8715: async generators delegate that continuation to the shared `__agstep`
    // step driver (see the `has_yielding_finally` branch below), so an `await`
    // inside the finally suspends on the microtask queue via `AsyncStepChain`
    // exactly as it does on the `.next()`/`.throw()` paths. Building an
    // async_step=false dispatch loop here instead would lower every such `await`
    // to a blocking busy-wait (`__sent = await v; continue`) — the finally analog
    // of the #8681 catch deadlock — so async generators build none. Sync
    // generators keep the busy-wait clone: they have no `await` states, so it
    // stays correct, and their `.return()` is a plain (non-driver) closure.
    let while_body_for_return = if is_async_generator {
        Vec::new()
    } else {
        while_body.clone()
    };

    // #4438: wrap each state-dispatch loop body in a real try/catch so a `throw`
    // *executing inside a try block during dispatch* is caught and routed to the
    // matching catch/finally (or runs pending finally + completes the generator
    // when unhandled). This applies to the `.next()` loop AND the
    // `.throw()`/`.return()` continuation loops — e.g. a `catch` that rethrows
    // must still run a non-yielding `finally` on the way out.
    //
    // Async generators need this exactly as much as sync ones. When a `try`
    // contains a `yield`, the linearizer destroys the `Stmt::Try` and re-emits the
    // catch body as its own states, reachable only by the dispatch handler setting
    // `__gen_state = catch_entry_state`. Gating the wrapper off for async
    // generators therefore left those states unreachable: every throw inside such a
    // `try` unwound past the state loop to the resume-body handler, which force-
    // completes the generator and rejects — i.e. `try {} catch {}` in an
    // `async function*` never caught anything.
    let has_state_based_catch = catches.iter().any(|r| r.catch_entry_state.is_some());
    let has_inlineable_finally = finallys.iter().any(|r| !r.linearized);
    let wrap_dispatch = has_state_based_catch || has_inlineable_finally || has_yielding_finally;
    let dispatch_body = if wrap_dispatch {
        let disp_err_id = alloc_local(next_local_id);
        wrap_dispatch_loop(
            while_body,
            &catches,
            &finallys,
            state_id,
            done_id,
            &pending,
            disp_err_id,
            &hoisted_ids,
            fn_offset,
        )
    } else {
        while_body
    };
    let while_body_for_throw = if wrap_dispatch {
        let disp_err_id = alloc_local(next_local_id);
        wrap_dispatch_loop(
            while_body_for_throw,
            &catches,
            &finallys,
            state_id,
            done_id,
            &pending,
            disp_err_id,
            &hoisted_ids,
            fn_offset,
        )
    } else {
        while_body_for_throw
    };
    // #8715: async generators no longer run a local `.return()` dispatch loop
    // (`while_body_for_return` is empty — they delegate to `__agstep`), so skip
    // wrapping it. Sync generators still wrap their busy-wait clone.
    let while_body_for_return = if wrap_dispatch && !is_async_generator {
        let disp_err_id = alloc_local(next_local_id);
        wrap_dispatch_loop(
            while_body_for_return,
            &catches,
            &finallys,
            state_id,
            done_id,
            &pending,
            disp_err_id,
            &hoisted_ids,
            fn_offset,
        )
    } else {
        while_body_for_return
    };

    // Build next() method body
    let mut next_resume_body = vec![
        // __sent = <param from next(val)>
        Stmt::Expr(Expr::LocalSet(
            sent_id,
            Box::new(Expr::LocalGet(next_param_id)),
        )),
        // if (__done) return { value: undefined, done: true };
        Stmt::If {
            condition: Expr::LocalGet(done_id),
            then_branch: vec![Stmt::Return(
                Some(make_iter_result(Expr::Undefined, true)),
                fn_offset,
            )],
            else_branch: None,
        },
        // while (true) { if-chain }
        Stmt::While {
            condition: Expr::Bool(true),
            body: dispatch_body,
        },
    ];

    // Build the new function body
    let mut new_body: Vec<Stmt> = Vec::new();
    if let Some(id) = private_brand_id {
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id,
            name: "__gen_private_brand".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::PrivateLexicalBrand(Box::new(Expr::This))),
        });
    }

    // Hoist variable declarations from the original body — collected
    // here (before the prealloc emit) so the prealloc set is complete.
    let mut hoisted = hoisted_for_rewrite;
    // Box + capture the lifted prologue's locals so the state machine can read
    // the destructured param values it bound in the outer wrapper.
    for v in &prologue_hoist {
        if !hoisted.iter().any(|(id, _, _)| *id == v.0) {
            hoisted.push(v.clone());
        }
    }
    for route in &catches {
        if let (Some(param_id), Some(param_name)) = (route.param_id, route.param_name.as_ref()) {
            if !hoisted.iter().any(|(id, _, _)| *id == param_id) {
                // Lifted catch routes run in the async throw arm, outside
                // codegen's normal Stmt::Try catch binding path, so their
                // params need cross-state boxes.
                hoisted.push((param_id, param_name.clone(), Type::Any));
            }
        }
    }

    // Issue #1029: the state-machine internals (`state`, `done`, `sent`)
    // plus hoisted user-vars and the transform-allocated `extra_local_ids`
    // are all captured-by-reference into the synthesized next/return/throw/
    // step closures (they're in `mutable_captures` of those closures).
    // Without an explicit box, the captures lower to NaN-boxed VALUES
    // (TAG_FALSE / TAG_UNDEFINED / 0), and the closure cache at
    // `js_closure_alloc_with_captures_singleton` (closure.rs:712) keys on
    // capture-bit-equality — every call to f() produces the same bits, so
    // the cache returns the SAME closure, whose slots still hold the
    // terminal-state values (done=true) from call 1. Subsequent calls
    // hit the `if (__gen_done) return iter_result(undefined, true)` short-
    // circuit and never run the body. Symptom: call 1 of any state-
    // machined fn returns the right value; calls 2+ return undefined.
    //
    // Emit a `Stmt::PreallocateBoxes` BEFORE the Lets. This:
    //   1. Marks every listed id in `ctx.boxed_vars` via
    //      `collect_prealloc_box_ids_in_stmts` (boxed_vars.rs:48-99) so
    //      LocalGet/LocalSet inside the step body route through
    //      js_box_get/js_box_set.
    //   2. Allocates a fresh box per call (stmt.rs:1082-1102 emits
    //      js_box_alloc into the entry block — runs every call).
    //   3. Makes the closure cache key the BOX POINTER (distinct address
    //      per call) — cache miss → fresh closure per call → correct
    //      idempotency.
    //
    // The subsequent Stmt::Let { id, init } no longer allocates a new
    // box; it routes through the prealloc_boxes branch in stmt.rs:594-614
    // and just js_box_set's the init value into the existing per-call
    // box. Net effect per call: one js_box_alloc + one js_box_set per id,
    // versus the pre-fix path which did one js_box_alloc inside the Let
    // (same cost, but the cache then hit on stale captures).
    // #4438 B2-finally: only allocate/box the pending-completion record when a
    // yielding finally exists (otherwise it's unused — keep other generators'
    // box set unchanged).
    let mut prealloc_ids: Vec<LocalId> = vec![state_id, done_id, sent_id, executing_id];
    prealloc_ids.extend(&pending_ids);
    for (var_id, _, _) in &hoisted {
        prealloc_ids.push(*var_id);
    }
    for extra_id in &extra_local_ids {
        prealloc_ids.push(*extra_id);
    }
    prealloc_ids.sort();
    prealloc_ids.dedup();
    if fixed_state {
        prealloc_ids.retain(|id| shared_with_user.contains(id));
    }
    // The activation's TDZ-seeded cells (`tdz_hoisted`, see the state-body
    // rewrite above) are allocated by their own statement below.
    let tdz_hoisted: Vec<LocalId> = prealloc_ids
        .iter()
        .copied()
        .filter(|id| tdz_hoisted_ids.contains(id))
        .collect();
    prealloc_ids.retain(|id| !tdz_hoisted_ids.contains(id));
    let mut preallocated: std::collections::HashSet<LocalId> =
        prealloc_ids.iter().copied().collect();
    preallocated.extend(tdz_hoisted.iter().copied());
    new_body.push(Stmt::PreallocateBoxes(prealloc_ids));
    if !tdz_hoisted.is_empty() {
        new_body.push(Stmt::PreallocateTdzBoxes(tdz_hoisted));
    }

    // let __state = 0
    new_body.push(Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id: state_id,
        name: "__gen_state".to_string(),
        ty: Type::Number,
        mutable: true,
        init: Some(Expr::Number(0.0)),
    });

    // let __done = false
    new_body.push(Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id: done_id,
        name: "__gen_done".to_string(),
        ty: Type::Boolean,
        mutable: true,
        init: Some(Expr::Bool(false)),
    });

    new_body.push(Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id: executing_id,
        name: "__gen_executing".to_string(),
        ty: Type::Boolean,
        mutable: true,
        init: Some(Expr::Bool(false)),
    });
    if let Some(step_id) = step_id {
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: step_id,
            name: "__gen_step".to_string(),
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Number(0.0)),
        });
    }
    if let Some(proto_ctl_id) = proto_ctl_id {
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: proto_ctl_id,
            name: "__gen_proto".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::Undefined),
        });
    }

    // #4438 B2-finally: the completion records.
    for own in pending.iter().filter(|_| has_yielding_finally) {
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: own.kind,
            name: "__gen_pending_type".to_string(),
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Number(0.0)),
        });
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: own.value,
            name: "__gen_pending_value".to_string(),
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::Undefined),
        });
    }

    // Hoisted storage. The binding's declaration stays in its state body and
    // initializes it; the outer wrapper only reserves the storage.
    // - A lexical binding the HIR seeds with the TDZ sentinel has its storage
    //   from that `PreallocateTdzBoxes`. It gets no stub: a `let x;` here would
    //   run the declaration early and end the dead zone, and a read before the
    //   real declaration would see `undefined` instead of throwing.
    // - A preallocated `const` gets no stub either: the box is its storage,
    //   and its one declaration stays its only binding statement (a `const`
    //   is never written, so analyses keep it immutable and single-bound).
    // - Everything else keeps the `let x;` stub, which allocates the box when
    //   the prealloc above did not.
    for (var_id, var_name, var_ty) in &hoisted {
        if decl_facts.tdz.contains(var_id)
            || (decl_facts.immutable.contains(var_id) && preallocated.contains(var_id))
        {
            continue;
        }
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: *var_id,
            name: var_name.clone(),
            ty: var_ty.clone(),
            mutable: true,
            init: None,
        });
    }
    // Also hoist any extra locals allocated during linearization (e.g. yield* delegation)
    for extra_id in &extra_local_ids {
        new_body.push(Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id: *extra_id,
            name: format!("__gen_tmp_{}", extra_id),
            ty: Type::Any,
            mutable: true,
            init: None,
        });
    }

    // __sent variable for two-way yield: stores value from next(val) calls
    new_body.push(Stmt::Let {
        lexical: false,
        byte_offset: 0, /*HPOS*/
        id: sent_id,
        name: "__gen_sent".to_string(),
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::Undefined),
    });

    // Run the lifted parameter prologue in the outer wrapper, after the box
    // stubs are in place (so its destructured-target `Let`s route to
    // `js_box_set` on the prealloc'd boxes the state machine captures) and
    // before the generator object is built/returned. Any iterator /
    // RequireObjectCoercible / TDZ error here propagates synchronously out of
    // the call, matching spec FunctionDeclarationInstantiation order.
    if !param_prologue.is_empty() {
        let mut prologue = param_prologue;
        rewrite_hoisted_lets_in_stmts(&mut prologue, &hoisted_ids);
        new_body.extend(prologue);
    }

    // Build captures: state, done, sent, params, hoisted vars, extra locals
    let mut captures = vec![state_id, done_id, sent_id, executing_id];
    captures.extend(private_brand_id);
    let mut mutable_captures = vec![state_id, done_id, sent_id, executing_id];
    mutable_captures.extend(step_id);
    mutable_captures.extend(proto_ctl_id);
    // #4438 B2-finally: the pending-completion record is read/written across the
    // next/throw/return closures, so capture it by reference like the other
    // state-machine internals (only when a yielding finally uses it).
    captures.extend(&pending_ids);
    mutable_captures.extend(&pending_ids);
    for param in &func.params {
        captures.push(param.id);
    }
    for (var_id, _, _) in &hoisted {
        captures.push(*var_id);
        mutable_captures.push(*var_id);
    }
    for extra_id in &extra_local_ids {
        captures.push(*extra_id);
        mutable_captures.push(*extra_id);
    }
    // Issue #1021: when transforming a closure body, the body may reference
    // LocalIds captured from outer scope. Add them so the internally-built
    // next/return/throw/step closures can resolve them transitively through
    // the enclosing closure pointer.
    for cap_id in extra_captures {
        captures.push(*cap_id);
    }
    for mcap_id in extra_mutable_captures {
        mutable_captures.push(*mcap_id);
    }
    captures.sort();
    captures.dedup();
    if let (Some(step_id), Some(proto_ctl_id)) = (step_id, proto_ctl_id) {
        // The shared resume boundary owns these six controls. User captures
        // follow them; codegen preserves explicit capture order.
        let controls = [
            state_id,
            done_id,
            sent_id,
            executing_id,
            step_id,
            proto_ctl_id,
        ];
        captures.retain(|id| !controls.contains(id));
        captures.splice(0..0, controls);
    }
    mutable_captures.sort();
    mutable_captures.dedup();

    let resume_op_id = fixed_state.then(|| alloc_local(next_local_id));
    let abrupt_captures = captures.clone();
    let resume_sync = |body: Vec<Stmt>| -> Stmt {
        if let Some(op_id) = resume_op_id {
            // Abrupt routing has selected a continuation state. Re-enter the
            // shared dispatch in this activation, with next(undefined).
            return Stmt::If {
                condition: Expr::Bool(true),
                then_branch: vec![
                    Stmt::Expr(Expr::LocalSet(sent_id, Box::new(Expr::Undefined))),
                    Stmt::Expr(Expr::LocalSet(next_param_id, Box::new(Expr::Undefined))),
                    Stmt::Expr(Expr::LocalSet(op_id, Box::new(Expr::Number(0.0)))),
                    Stmt::Continue,
                ],
                else_branch: None,
            };
        }
        Stmt::While {
            condition: Expr::Bool(true),
            body,
        }
    };

    let next_func_id_val = {
        let id = *next_func_id;
        *next_func_id += 1;
        id
    };
    // For the `was_plain_async` path we inline `next_body` directly
    // into the step closure (see below) rather than wrap it in a
    // separate `next_closure`. Defer building `next_closure` so we can
    // hand the raw `next_body` to `build_async_step_driver_direct`.

    let throw_param_id = alloc_local(next_local_id);
    if func.was_plain_async {
        // Issue #256: this function was originally a plain async function;
        // the async_to_generator pre-pass rewrote await→yield. Wrap the
        // iterator in an async-step driver so the function returns a
        // Promise that respects spec microtask ordering. See
        // `build_async_step_driver_direct` for the structure.
        //
        // Perf: for plain-async generators we skip the `__iter` object
        // allocation entirely AND the `return` closure (never invoked
        // for plain-async — the spec `return()` method only runs when
        // user code calls it directly on a generator object, which
        // can't happen here since the function returns a Promise, not
        // an iterator). We further FUSE the `__next` body directly
        // into the step closure body — eliminating the per-call
        // `__next` allocation, the closure dispatch, and the captures-
        // box re-lookup that the separate closure-call path required.
        // The throw path is inlined into the step's is-error arm: a rejected
        // `await` throws at the suspended state, routed by the same
        // `build_throw_routing` as a generator's `.throw()` (#12632) and then
        // continued by the step's dispatch loop. With no try around any await
        // (`catches` and `finallys` empty) it collapses to a pure rethrow.
        // Every cell in the activation is named at its terminal states. The
        // runtime publishes unobserved cells immediately; closure-visible
        // cells remain registered until the GC proves the final capturing
        // closure dead, so an escaped closure remains fully observable.
        let release_ids: Vec<LocalId> = {
            let machinery = [state_id, done_id, executing_id]
                .into_iter()
                .chain(pending_ids.iter().copied());
            let mut ids: Vec<LocalId> = hoisted
                .iter()
                .map(|(id, _, _)| *id)
                .chain(extra_local_ids.iter().copied())
                .chain(std::iter::once(sent_id))
                .chain(machinery)
                .collect();
            ids.sort();
            ids.dedup();
            ids
        };
        let throw_routing_for_step = if catches.is_empty() && finallys.is_empty() {
            None
        } else {
            // The step's catch re-enters with the error after an unhandled
            // throw during dispatch; the dispatch handler already ran the
            // pending finallys and completed the activation, so only reject.
            let mut routing = vec![Stmt::If {
                condition: Expr::LocalGet(done_id),
                then_branch: vec![Stmt::Throw(Expr::LocalGet(throw_param_id))],
                else_branch: None,
            }];
            routing.extend(build_throw_routing(
                &catches,
                &finallys,
                state_id,
                done_id,
                throw_param_id,
                &pending,
                &hoisted_ids,
            ));
            rewrite_iter_results_in_stmts(&mut routing);
            Some(routing)
        };
        let mut next_body_for_step = next_resume_body;
        rewrite_iter_results_in_stmts(&mut next_body_for_step);
        let wrapper_stmts = build_async_step_driver_direct(
            next_body_for_step,
            next_param_id,
            captures.clone(),
            mutable_captures.clone(),
            throw_routing_for_step,
            throw_param_id,
            next_local_id,
            next_func_id,
            captures_this,
            captures_new_target,
            enclosing_class.clone(),
            func.is_strict,
            &release_ids,
            fn_offset,
        );
        for s in wrapper_stmts {
            new_body.push(s);
        }
        // Keep was_plain_async = true so codegen can populate
        // local_async_funcs and is_promise_expr() correctly recognises
        // calls to this function as Promise-returning (issue #269 fix).
        // The flag is safe to keep set — the generator transform only
        // checks it here, and codegen only reads it.
    } else {
        // #6709: for async generators, the shared `__agstep` closure to bind
        // into a boxed local (emitted into `new_body` just before the iterator
        // object is returned). `None` for sync generators.
        let mut agstep_init: Option<Expr> = None;
        // Build .return(value) closure — immediately marks done and returns {value, done: true}
        let return_param_id = alloc_local(next_local_id);
        let return_func_id_val = {
            let id = *next_func_id;
            *next_func_id += 1;
            id
        };
        // #4374: `.return(v)` on a generator suspended inside a `try` must run
        // the pending `finally` blocks (innermost first) before completing.
        let mut return_resume_body: Vec<Stmt> = Vec::new();
        // Already-done generators just complete with {value: v, done: true} —
        // no finally re-run (the finally already ran on normal completion).
        return_resume_body.push(Stmt::If {
            condition: Expr::LocalGet(done_id),
            then_branch: vec![Stmt::Return(
                Some(make_iter_result(Expr::LocalGet(return_param_id), true)),
                fn_offset,
            )],
            else_branch: None,
        });
        // #4445: mark the generator "executing" while the resume runs (the
        // executing guard rejects a re-entrant resume).
        return_resume_body.push(Stmt::Expr(Expr::LocalSet(
            executing_id,
            Box::new(Expr::Bool(true)),
        )));
        // Spec `yield *` step 6.c: when suspended inside a `yield *`, `return(v)`
        // forwards to the delegated iterator's `return` method. Completed sync
        // delegations fall through to the outer generator's finally routing.
        let return_threw_id = if !is_async_generator
            && !delegations.is_empty()
            && (!catches.is_empty() || has_yielding_finally)
        {
            let id = alloc_local(next_local_id);
            return_resume_body.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id,
                name: "__yield_star_return_threw".to_string(),
                ty: Type::Boolean,
                mutable: true,
                init: Some(Expr::Bool(false)),
            });
            Some(id)
        } else {
            None
        };
        return_resume_body.extend(build_yield_star_return_routes(
            &delegations,
            state_id,
            return_param_id,
            done_id,
            next_local_id,
            &catches,
            &finallys,
            &pending,
            &hoisted_ids,
            return_threw_id,
        ));
        let completion_start = return_resume_body.len();
        // Unhandled path: mark done, run pending non-yielding finallys, return
        // {v, true}. A finally that itself `return`s supersedes `v` (rewritten to
        // an iter-result return inside build_finally_run_stmts); a finally that
        // throws propagates out of this closure.
        let mut return_fallback = vec![Stmt::Expr(Expr::LocalSet(
            done_id,
            Box::new(Expr::Bool(true)),
        ))];
        return_fallback.extend(build_finally_run_stmts(
            &finallys,
            state_id,
            true,
            &hoisted_ids,
        ));
        return_fallback.push(Stmt::Return(
            Some(make_iter_result(Expr::LocalGet(return_param_id), true)),
            fn_offset,
        ));
        if has_yielding_finally {
            // #4438 B2-finally: route `.return(v)` into the innermost enclosing
            // yielding finally — record the pending return and jump to
            // `finally_entry_state`. Catches don't catch a return completion, so
            // only finally routes apply; on no match, `return_fallback` completes
            // the generator directly (never reaching the continuation below).
            return_resume_body.extend(build_abrupt_routing(
                &catches,
                &finallys,
                state_id,
                &pending,
                &Expr::LocalGet(return_param_id),
                false,
                2.0,
                false,
                false,
                &hoisted_ids,
                return_fallback,
            ));
            if is_async_generator {
                // #8715: a matched route has set `state = finally_entry_state`
                // and recorded the pending return. The return arm is part of
                // the one step body: continue into its next arm (a fresh,
                // non-error resume with `undefined`), so the finally's `await`s
                // suspend on the microtask queue (`AsyncStepChain`) and its
                // completion-check state re-raises the pending return as
                // `{value, done: true}`.
                let op_id = async_op_id.expect("async generators own an op parameter");
                return_resume_body.push(Stmt::Expr(Expr::LocalSet(
                    return_param_id,
                    Box::new(Expr::Undefined),
                )));
                return_resume_body.push(Stmt::Expr(Expr::LocalSet(
                    op_id,
                    Box::new(Expr::Bool(false)),
                )));
            } else {
                // Sync generators re-drive the finally inline in this closure —
                // no microtask suspend is needed (they have no `await`), and the
                // finally's `yield`s return `{value, done: false}` directly.
                return_resume_body.push(resume_sync(while_body_for_return.clone()));
            }
        } else {
            return_resume_body.extend(return_fallback);
        }
        if let Some(error_id) = return_threw_id {
            let mut completion = return_resume_body.split_off(completion_start);
            if has_yielding_finally {
                completion.pop(); // All resumed routes share the dispatcher below.
            }
            return_resume_body.push(Stmt::If {
                condition: Expr::Unary {
                    op: UnaryOp::Not,
                    operand: Box::new(Expr::LocalGet(error_id)),
                },
                then_branch: completion,
                else_branch: None,
            });
            return_resume_body.push(resume_sync(while_body_for_return));
        }
        // #4445: wrap with the executing guard + a catch that clears `executing`
        // and marks `done` on any escaping throw (also wraps returns in a Promise
        // for async generators).
        let async_return_arm = is_async_generator.then(|| return_resume_body.clone());
        let return_catch_id = alloc_local(next_local_id);
        let return_body = if fixed_state {
            return_resume_body.drain(..2); // done/executing are shared boundary controls
            return_resume_body
        } else {
            wrap_generator_resume_body(
                return_resume_body,
                executing_id,
                done_id,
                return_catch_id,
                is_async_generator,
                fn_offset,
            )
        };
        let return_closure = Expr::Closure {
            type_params: Vec::new(),
            byte_offset: fn_offset,
            func_id: return_func_id_val,
            params: vec![perry_hir::Param {
                byte_offset: fn_offset,
                id: return_param_id,
                name: "__ret_val".to_string(),
                ty: Type::Any,
                is_rest: false,
                default: None,
                decorators: Vec::new(),
                arguments_object: None,
            }],
            return_type: Type::Any,
            body: return_body,
            captures: abrupt_captures.clone(),
            mutable_captures: mutable_captures.clone(),
            captures_this,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: enclosing_class.clone(),
            is_arrow: false,
            is_strict: func.is_strict,
            is_async: false,
            is_generator: false,
        };

        // Build .throw(error) closure. Each catch route owns the state interval
        // for the try body it protects, so multiple independent try/catch regions
        // in the same async function resume at the correct post-catch state.
        let throw_func_id_val = {
            let id = *next_func_id;
            *next_func_id += 1;
            id
        };
        // #5745: spec `yield *` step 6.b — when an async generator is suspended
        // inside a `yield *` and `gen.throw(e)` is called, forward the error into
        // the delegated iterator's `throw` (re-yielding or, on a `done` result,
        // resuming the outer body past the `yield *`) rather than routing it into
        // the outer generator's own catch handlers. Delegation routes and the
        // ordinary catch/throw fallback share one continuation dispatcher below;
        // copying that full dispatcher into every route makes HIR grow
        // quadratically for generators with many `yield*` sites.
        // #6709: for async generators `.throw(e)` is the error arm of the
        // shared step closure, so the thrown value arrives through the step's
        // value param (`next_param_id`) rather than a dedicated `.throw`
        // closure param. Sync generators keep the dedicated `throw_param_id`.
        let throw_val_id = if is_async_generator {
            next_param_id
        } else {
            throw_param_id
        };
        // #4374: continue the state machine after a catch — run the inlined
        // finally and reach the next yield/completion within the `.throw()` call.
        // The returned routing body deliberately excludes the dispatcher: all
        // routes below fall through to one shared copy.
        let ordinary_throw_fallback = build_throw_routing(
            &catches,
            &finallys,
            state_id,
            done_id,
            throw_val_id,
            &pending,
            &hoisted_ids,
        );
        let yield_star_throw_routes = build_yield_star_throw_routes(
            &delegations,
            &catches,
            &finallys,
            state_id,
            throw_val_id,
            &pending,
            &hoisted_ids,
            next_local_id,
            ordinary_throw_fallback,
        );
        let mut throw_resume_body = Vec::new();
        if is_async_generator {
            // A generator that `return()` finished keeps the state it was
            // suspended in. No handler of that state is open any more: the
            // request rejects (ECMA-262 27.6.1.4, state "completed").
            throw_resume_body.push(Stmt::If {
                condition: Expr::LocalGet(done_id),
                then_branch: vec![Stmt::Throw(Expr::LocalGet(throw_val_id))],
                else_branch: None,
            });
        }
        throw_resume_body.push(Stmt::Expr(Expr::LocalSet(
            executing_id,
            Box::new(Expr::Bool(true)),
        )));
        // Exactly one delegation route or the ordinary catch/throw fallback
        // runs, then every non-throwing path resumes through this shared loop.
        throw_resume_body.extend(yield_star_throw_routes);
        throw_resume_body.push(resume_sync(while_body_for_throw));
        // #6709: for async generators, `.next`/`.throw` are thin outer closures
        // driving a shared async-step `__agstep` closure so inner `await`s
        // suspend on the microtask queue; sync generators keep direct closures.
        let (next_closure, throw_closure) = if is_async_generator {
            // Non-error arm = the next dispatch (deliver `value` to `__sent`);
            // insert the executing flag before the dispatch loop.
            next_resume_body.insert(
                2,
                Stmt::Expr(Expr::LocalSet(executing_id, Box::new(Expr::Bool(true)))),
            );
            let is_error_param_id = async_op_id.expect("async generators own an op parameter");
            let agstep_func_id = {
                let id = *next_func_id;
                *next_func_id += 1;
                id
            };
            let agstep_catch_id = alloc_local(next_local_id);

            // `if (__is_error) { <throw routing> } else { <next dispatch> }`.
            // An `await` that REJECTS re-enters the step with __is_error = true,
            // routing the rejection to the enclosing catch exactly like an
            // explicit `.throw()`; a settled `await` re-enters with
            // __is_error = false, delivering the value through `__sent`.
            // `if (op == 2) { <return arm> }` first: its completions return,
            // and a route into a yielding finally falls through as next.
            let mut return_arm = async_return_arm.expect("async return arm");
            perry_hir::analysis::remap_local_ids_in_stmts(
                &mut return_arm,
                &std::collections::HashMap::from([(return_param_id, next_param_id)]),
            );
            let step_inner = vec![
                Stmt::If {
                    condition: Expr::Compare {
                        byte_offset: fn_offset,
                        op: CompareOp::Eq,
                        left: Box::new(Expr::LocalGet(is_error_param_id)),
                        right: Box::new(Expr::Number(2.0)),
                    },
                    then_branch: return_arm,
                    else_branch: None,
                },
                Stmt::If {
                    condition: Expr::LocalGet(is_error_param_id),
                    then_branch: throw_resume_body,
                    else_branch: Some(next_resume_body),
                },
            ];
            let mut step_body = wrap_async_gen_step_body(
                step_inner,
                executing_id,
                done_id,
                agstep_catch_id,
                fn_offset,
            );
            // Turn every `{value, done}` return into an `AsyncStepDone` that
            // settles the activation's result Promise; `AsyncStepChain` (await)
            // returns are left as-is.
            wrap_iter_result_returns_in_async_step_done(&mut step_body);

            let agstep_closure = Expr::Closure {
                type_params: Vec::new(),
                byte_offset: fn_offset,
                func_id: agstep_func_id,
                params: vec![
                    perry_hir::Param {
                        byte_offset: fn_offset,
                        id: next_param_id,
                        name: "__val".to_string(),
                        ty: Type::Any,
                        is_rest: false,
                        default: None,
                        decorators: Vec::new(),
                        arguments_object: None,
                    },
                    perry_hir::Param {
                        byte_offset: fn_offset,
                        id: is_error_param_id,
                        name: "__gen_op".to_string(),
                        ty: Type::Any,
                        is_rest: false,
                        default: None,
                        decorators: Vec::new(),
                        arguments_object: None,
                    },
                ],
                return_type: Type::Any,
                body: step_body,
                captures: captures.clone(),
                mutable_captures: mutable_captures.clone(),
                captures_this,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: enclosing_class.clone(),
                is_arrow: false,
                is_strict: func.is_strict,
                is_async: false,
                is_generator: false,
            };
            // The step closure is the record body the birth owns; there are no
            // own next/return/throw closures.
            agstep_init = Some(agstep_closure);
            (Expr::Undefined, Expr::Undefined)
        } else {
            let throw_catch_id = alloc_local(next_local_id);
            let throw_body = if fixed_state {
                throw_resume_body.remove(0); // executing is owned by the shared boundary
                throw_resume_body
            } else {
                wrap_generator_resume_body(
                    throw_resume_body,
                    executing_id,
                    done_id,
                    throw_catch_id,
                    is_async_generator,
                    fn_offset,
                )
            };
            let throw_closure = Expr::Closure {
                type_params: Vec::new(),
                byte_offset: fn_offset,
                func_id: throw_func_id_val,
                params: vec![perry_hir::Param {
                    byte_offset: fn_offset,
                    id: throw_param_id,
                    name: "__throw_val".to_string(),
                    ty: Type::Any,
                    is_rest: false,
                    default: None,
                    decorators: Vec::new(),
                    arguments_object: None,
                }],
                return_type: Type::Any,
                body: throw_body,
                captures: abrupt_captures.clone(),
                mutable_captures: mutable_captures.clone(),
                captures_this,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: enclosing_class.clone(),
                is_arrow: false,
                is_strict: func.is_strict,
                is_async: false,
                is_generator: false,
            };

            // Plain generator: build the iterator object and return it directly.
            let next_catch_id = alloc_local(next_local_id);
            let next_body = if fixed_state {
                next_resume_body.drain(..2); // sent/done are shared boundary controls
                next_resume_body
            } else {
                next_resume_body.insert(
                    2,
                    Stmt::Expr(Expr::LocalSet(executing_id, Box::new(Expr::Bool(true)))),
                );
                wrap_generator_resume_body(
                    next_resume_body,
                    executing_id,
                    done_id,
                    next_catch_id,
                    is_async_generator,
                    fn_offset,
                )
            };
            let next_closure = Expr::Closure {
                type_params: Vec::new(),
                byte_offset: fn_offset,
                func_id: next_func_id_val,
                params: vec![perry_hir::Param {
                    byte_offset: fn_offset,
                    id: next_param_id,
                    name: "__val".to_string(),
                    ty: Type::Any,
                    is_rest: false,
                    default: None,
                    decorators: Vec::new(),
                    arguments_object: None,
                }],
                return_type: Type::Any,
                body: next_body,
                captures: captures.clone(),
                mutable_captures: mutable_captures.clone(),
                captures_this,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: enclosing_class.clone(),
                is_arrow: false,
                is_strict: func.is_strict,
                is_async: false,
                is_generator: false,
            };
            (next_closure, throw_closure)
        };
        let iter_obj = if let Some(step) = agstep_init.take() {
            step
        } else if let Some(op_id) = resume_op_id {
            let Expr::Closure {
                body: mut next_body,
                ..
            } = next_closure
            else {
                unreachable!()
            };
            let Expr::Closure {
                body: mut return_body,
                ..
            } = return_closure
            else {
                unreachable!()
            };
            let Expr::Closure {
                body: mut throw_body,
                ..
            } = throw_closure
            else {
                unreachable!()
            };
            let subst = std::collections::HashMap::from([
                (return_param_id, next_param_id),
                (throw_param_id, next_param_id),
            ]);
            perry_hir::analysis::remap_local_ids_in_stmts(&mut return_body, &subst);
            perry_hir::analysis::remap_local_ids_in_stmts(&mut throw_body, &subst);
            // With no source abrupt routes, return/throw are entirely the
            // shared boundary's operation. The private one-argument ABI
            // records this fact in the existing function arity, without a
            // per-generator flag, table or emitted default operation arms.
            let next_only = catches.is_empty() && finallys.is_empty() && delegations.is_empty();
            let mut dispatch = if next_only {
                Vec::new()
            } else {
                vec![
                    Stmt::If {
                        condition: Expr::Compare {
                            byte_offset: fn_offset,
                            op: CompareOp::Eq,
                            left: Box::new(Expr::LocalGet(op_id)),
                            right: Box::new(Expr::Number(1.0)),
                        },
                        then_branch: return_body,
                        else_branch: None,
                    },
                    Stmt::If {
                        condition: Expr::Compare {
                            byte_offset: fn_offset,
                            op: CompareOp::Eq,
                            left: Box::new(Expr::LocalGet(op_id)),
                            right: Box::new(Expr::Number(2.0)),
                        },
                        then_branch: throw_body,
                        else_branch: None,
                    },
                ]
            };
            dispatch.append(&mut next_body);
            let mut params = vec![
                perry_hir::Param {
                    byte_offset: fn_offset,
                    id: op_id,
                    name: "__gen_op".into(),
                    ty: Type::Number,
                    is_rest: false,
                    default: None,
                    decorators: Vec::new(),
                    arguments_object: None,
                },
                perry_hir::Param {
                    byte_offset: fn_offset,
                    id: next_param_id,
                    name: "__gen_arg".into(),
                    ty: Type::Any,
                    is_rest: false,
                    default: None,
                    decorators: Vec::new(),
                    arguments_object: None,
                },
            ];
            if next_only {
                params.remove(0);
            }
            let mut body = if next_only {
                dispatch
            } else {
                vec![Stmt::While {
                    condition: Expr::Bool(true),
                    body: dispatch,
                }]
            };
            fixed_state::record_step_kinds(&mut body, step_id.expect("fixed-state record"));
            // 27.5.3.3 GeneratorResume: an abrupt completion of the body
            // completes the generator. The record body carries that itself,
            // as the source-level `try` lowering does any catch, so a caller
            // that enters it directly needs no trap of its own.
            let completion_catch_id = alloc_local(next_local_id);
            let body = resume::wrap_fixed_state_completion(
                body,
                executing_id,
                done_id,
                completion_catch_id,
                fn_offset,
            );
            Expr::Closure {
                type_params: Vec::new(),
                byte_offset: fn_offset,
                func_id: next_func_id_val,
                params,
                return_type: Type::Any,
                body,
                captures,
                mutable_captures: Vec::new(),
                captures_this,
                captures_new_target: false,
                construct_only: false,
                enclosing_class: enclosing_class.clone(),
                is_arrow: false,
                is_strict: func.is_strict,
                is_async: false,
                is_generator: false,
            }
        } else {
            Expr::Object(vec![
                ("next".to_string(), next_closure),
                ("return".to_string(), return_closure),
                ("throw".to_string(), throw_closure),
            ])
        };
        // #4141: wire the instance's `[[Prototype]]` chain
        // (`gen() → g.prototype → %Generator.prototype%`) so reflective
        // access via the instance (`Object.getPrototypeOf(Object.getPrototypeOf(
        // gen()))`) reaches the brand-checked prototype methods. The object
        // literal is hidden inside the wrapper in return position; escape
        // analysis leaves the unanalyzed allocation on the heap (correct — a
        // generator object always escapes via the return).
        let live_operation = resume_op_id.is_some_and(|operation| {
            matches!(&iter_obj, Expr::Closure {params,..} if params.iter().any(|p| p.id == operation))
        });
        let linked = Expr::LinkGeneratorPrototype {
            obj: Box::new(iter_obj),
            is_async: is_async_generator,
            fixed_state,
            i32_controls: if fixed_state {
                // The private protocol ABI supplies only 0/1/2 here; an
                // abrupt continuation writes 0. This parameter is compiler
                // machinery, not a value justified by a source annotation.
                let mut ids = vec![state_id, step_id.unwrap()];
                // A next-only entry has no operation parameter. Retaining its
                // unused id could collide with a later cloned local and mark
                // that unrelated slot as numeric control storage.
                if live_operation {
                    ids.push(resume_op_id.unwrap());
                }
                if has_yielding_finally {
                    ids.extend(pending.iter().map(|p| p.kind));
                }
                ids
            } else {
                Vec::new()
            },
            i1_controls: if fixed_state {
                vec![done_id, executing_id]
            } else {
                Vec::new()
            },
        };
        new_body.push(Stmt::Return(Some(linked), fn_offset));
    }

    if let Some(id) = private_brand_id {
        private_brand::restore_in_continuations(&mut new_body, id, next_local_id);
    }
    crate::native_function_provenance::derive_range(
        perry_hir::NativeFunctionTransform::Generator,
        func.id,
        provenance_first,
        *next_func_id,
    );
    func.body = new_body;
    func.is_generator = false;
    // Carry exact transform-created control identities, independently of
    // source names and annotations, into any admitted private async owner.
    let mut numbers = vec![state_id];
    if has_yielding_finally {
        numbers.extend(pending.iter().map(|p| p.kind));
    }
    (numbers, vec![done_id, executing_id])
}
