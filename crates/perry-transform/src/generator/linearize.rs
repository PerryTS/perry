//! Body linearization: split generator body into state-machine states keyed by yield points.

use super::*;

thread_local! {
    /// Whether the generator currently being linearized is an `async function*`.
    /// Set by `transform_generator_function_with_extra_captures` right before it
    /// calls `linearize_body` (linearization is fully synchronous, so a
    /// thread-local avoids threading a bool through ~14 recursive call sites).
    /// Read by the `yield*` arms to pick the async vs sync delegation protocol.
    static LINEARIZE_IS_ASYNC_GEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// The function is an `async` function that is no generator: its caller can
    /// only resume it, never `return()` into it.
    static LINEARIZE_IS_PLAIN_ASYNC: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// `yield *` delegation suspend-state intervals collected while linearizing an
    /// generator. After linearization the `.return()` closure consults these
    /// so that `gen.return(v)` while suspended inside a `yield *` forwards to the
    /// delegated iterator's `return` method (spec `yield *` step 6.c) instead of
    /// completing the outer generator directly. Same thread-local rationale as
    /// `LINEARIZE_IS_ASYNC_GEN` (avoids threading a sink through every recursive
    /// `linearize_body` call site).
    static LINEARIZE_DELEGATIONS: std::cell::RefCell<Vec<DelegationRoute>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// How many `try` statements with a `catch` or `finally` of their own
    /// enclose the statement being linearized, inside the same function.
    static LINEARIZE_HANDLERS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Linearize `f`'s statements as code whose errors an enclosing `try` handles.
fn inside_handler<R>(f: impl FnOnce() -> R) -> R {
    let outer = LINEARIZE_HANDLERS.with(|c| c.replace(c.get() + 1));
    let result = f();
    LINEARIZE_HANDLERS.with(|c| c.set(outer));
    result
}

fn has_enclosing_handler() -> bool {
    LINEARIZE_HANDLERS.with(|c| c.get()) > 0
}

pub(crate) fn set_linearize_async_generator(v: bool) {
    LINEARIZE_IS_ASYNC_GEN.with(|c| c.set(v));
}

pub(crate) fn linearize_async_generator() -> bool {
    LINEARIZE_IS_ASYNC_GEN.with(|c| c.get())
}

pub(crate) fn set_linearize_plain_async(v: bool) {
    LINEARIZE_IS_PLAIN_ASYNC.with(|c| c.set(v));
}

fn linearize_plain_async() -> bool {
    LINEARIZE_IS_PLAIN_ASYNC.with(|c| c.get())
}

/// Clear any `yield *` delegation routes left over from a previous generator.
pub(crate) fn reset_delegation_routes() {
    LINEARIZE_DELEGATIONS.with(|c| c.borrow_mut().clear());
}

/// Drain the `yield *` delegation routes collected during the last linearization.
pub(crate) fn take_delegation_routes() -> Vec<DelegationRoute> {
    LINEARIZE_DELEGATIONS.with(|c| std::mem::take(&mut *c.borrow_mut()))
}

/// One `yield *` delegation region in a generator. The outer generator is
/// "suspended inside this `yield *`" whenever its state id is in
/// `(suspend_state_lo, suspend_state_hi]` — the same exclusive-lower/inclusive-
/// upper convention as [`FinallyRoute`]. `iter_id` is the captured delegated
/// iterator (the `this` for its `return`/`throw` methods).
#[derive(Clone)]
pub struct DelegationRoute {
    pub is_async: bool,
    pub suspend_state_lo: u32,
    pub suspend_state_hi: u32,
    pub iter_id: LocalId,
    /// The drive loop's iter-result local (`__del_result`). `gen.throw(e)`
    /// forwards into the delegated iterator's `throw`, stores the awaited
    /// result here, then re-drives the state machine so the loop's condition
    /// state observes `__del_result.done` (spec `yield *` step 6.b.ii.5-7).
    pub result_id: LocalId,
    /// Sync delegations: the step kind of the value in `result_id` (0 a raw
    /// yielded value, 1 a raw completion value, 2 an inner result object; see
    /// `js_iterator_delegate_kind`). Async delegations always hold objects.
    pub kind_id: Option<LocalId>,
    /// The drive loop's condition-check state — where `gen.throw(e)` re-enters
    /// the dispatch loop after writing `result_id`, so a `done` inner result
    /// resumes the outer body after the `yield *` and a not-`done` result
    /// re-yields. This is the `while` loop's `cond_state`, which the linearizer
    /// emits as `suspend_state_lo + 1` (the non-empty pre-loop state always
    /// takes `suspend_state_lo`).
    pub resume_state: u32,
    /// Source offset of the `yield*` expression this route delegates for.
    pub byte_offset: u32,
}

impl DelegationRoute {
    pub fn invoke_method(&self, method: LocalId, args: Vec<Expr>) -> Expr {
        debug_assert!(self.is_async, "sync protocol work lives in the runtime");
        let mut call_args = vec![Expr::LocalGet(self.iter_id)];
        call_args.extend(args);
        let call = Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: self.byte_offset,
                object: Box::new(Expr::LocalGet(method)),
                property: "call".to_string(),
            }),
            args: call_args,
            type_args: vec![],
            byte_offset: self.byte_offset,
            callee_text: None,
        };
        self.await_result(call)
    }

    pub fn await_result(&self, call: Expr) -> Expr {
        if self.is_async {
            Expr::Await(Box::new(call), self.byte_offset)
        } else {
            call
        }
    }
}

/// The drive loop of a SYNC `yield*` re-yields the inner result object itself
/// (spec GeneratorYield(innerResult)). The loop body is linearized by the
/// ordinary statement walker, so the re-yield is spelled as a plain `yield`
/// of this marker call around the result local; the walker turns it into a
/// `passthrough` Yield exit and the marker never reaches codegen.
const YIELD_RESULT_MARKER: &str = "__perry_generator_yield_inner_result";

fn passthrough_yield(result_id: LocalId, kind_id: LocalId, byte_offset: u32) -> Expr {
    Expr::Yield {
        byte_offset,
        value: Some(Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: YIELD_RESULT_MARKER.to_string(),
                param_types: vec![Type::Any, Type::Number],
                return_type: Type::Any,
            }),
            args: vec![Expr::LocalGet(result_id), Expr::LocalGet(kind_id)],
            type_args: vec![],
            byte_offset: byte_offset,
            callee_text: None,
        })),
        delegate: false,
    }
}

/// The re-yielded pull value and the local holding its step kind.
fn passthrough_result(value: &Expr) -> Option<(Expr, LocalId)> {
    match value {
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. }
            if args.len() == 2 =>
        {
            match (callee.as_ref(), &args[1]) {
                (Expr::ExternFuncRef { name, .. }, Expr::LocalGet(kind_id))
                    if name == YIELD_RESULT_MARKER =>
                {
                    Some((args[0].clone(), *kind_id))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Resolve a `yield*` operand into its iterator. An async generator delegates
/// through the async-iterator protocol (`GetAsyncIterator`, which honours
/// `[Symbol.asyncIterator]` and wraps a sync iterable via
/// CreateAsyncFromSyncIterator); a sync generator uses `GetIterator`.
fn delegate_get_iterator(inner: Expr) -> Expr {
    if linearize_async_generator() {
        Expr::GetAsyncIterator(Box::new(inner))
    } else {
        Expr::GetIterator(Box::new(inner))
    }
}

/// Wrap a delegated-iterator `next()`/`return()`/`throw()` call. In an async
/// generator the delegated iterator's methods return a promise of the
/// iter-result, which must be awaited before `.value`/`.done` are read (`await`
/// is a synchronous promise-drain in codegen). Sync generators read the
/// iter-result directly.
fn delegate_await(call: Expr, byte_offset: u32) -> Expr {
    if linearize_async_generator() {
        Expr::Await(Box::new(call), byte_offset)
    } else {
        call
    }
}

/// Spec `yield *` in an **async** generator awaits each delegated
/// `next()`/`return()`/`throw()` result and then requires it to be an Object —
/// `If Type(innerResult) is not Object, throw a TypeError exception`
/// (AsyncGeneratorYield delegation; also enforced by the
/// `%AsyncFromSyncIteratorPrototype%` wrapper for a wrapped sync iterator).
/// Returns the guard statement (empty for sync generators, where
/// `IteratorComplete`/`IteratorValue` read `.done`/`.value` off a primitive via
/// `GetV` and never throw). `result_id` holds the just-awaited iter-result.
fn delegate_result_object_check(result_id: LocalId, byte_offset: u32) -> Vec<Stmt> {
    if !linearize_async_generator() {
        return Vec::new();
    }
    // not Object  <=>  result === null
    //                  || (typeof result !== "object" && typeof result !== "function")
    let not_object = Expr::Logical {
        byte_offset,
        op: LogicalOp::Or,
        left: Box::new(Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(Expr::LocalGet(result_id)),
            right: Box::new(Expr::Null),
        }),
        right: Box::new(Expr::Logical {
            byte_offset,
            op: LogicalOp::And,
            left: Box::new(Expr::Compare {
                byte_offset,
                op: CompareOp::Ne,
                left: Box::new(Expr::TypeOf(Box::new(Expr::LocalGet(result_id)))),
                right: Box::new(Expr::String("object".to_string())),
            }),
            right: Box::new(Expr::Compare {
                byte_offset,
                op: CompareOp::Ne,
                left: Box::new(Expr::TypeOf(Box::new(Expr::LocalGet(result_id)))),
                right: Box::new(Expr::String("function".to_string())),
            }),
        }),
    };
    vec![Stmt::If {
        condition: not_object,
        then_branch: vec![Stmt::Throw(Expr::TypeErrorNew(
            Box::new(Expr::String("Iterator result is not an object".to_string())),
            0,
        ))],
        else_branch: None,
    }]
}

/// Invoke the captured delegated `[[NextMethod]]` (`del_next_id`) with `this` =
/// the delegated iterator (`del_iter_id`). Spec `yield *` reads `next` exactly
/// once at iterator-record creation (GetIterator) and re-uses the captured
/// method for every pull, so the desugar must NOT re-read `del_iter.next` on
/// each loop iteration (that re-ran the iterator's `get next` accessor and an
/// extra property read, diverging from Node's operation order — test262
/// yield-star-{async,sync}-next, yield-star-next-*).
///
/// Generated shape:
///   typeof __del_next === "function"
///     ? __del_next.call(__del_iter, arg)   // observable case: captured method
///     : __del_iter.next(arg)               // fallback: method dispatch
///
/// The captured-method path calls through `.call` (reads Function.prototype,
/// not the iterator's getters, and binds `this` for builtin/inherited `next`
/// thunks — e.g. the array-iterator prototype's `next`). The fallback covers
/// builtin iterators that expose no *readable* `next` property (string and
/// typed-array iterators dispatch `.next()` through the class-id method tower);
/// for those, re-reading is harmless because there is no observable getter.
fn delegate_next_call(
    del_next_id: LocalId,
    del_iter_id: LocalId,
    arg: Expr,
    byte_offset: u32,
) -> Expr {
    // Spec passes `received.[[Value]]` to every inner `next()` — including the
    // first pull, where `received` is `NormalCompletion(undefined)`. So the
    // delegated `next` is ALWAYS called with exactly one argument (the first
    // pull with an explicit `undefined`, not argless — test262
    // yield-star-{sync,async}-next assert `next args.length === 1`).
    let call_args = vec![Expr::LocalGet(del_iter_id), arg.clone()];
    let method_args = vec![arg.clone()];
    // A sync delegate's pull is one runtime operation: Call(captured next,
    // iterator, « received ») plus the spec's result-is-Object check. It
    // never reads `Function.prototype.call`, and a sync generator delegate
    // stepped through its intrinsic `next` resumes its record directly.
    let captured_call = if linearize_async_generator() {
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset,
                object: Box::new(Expr::LocalGet(del_next_id)),
                property: "call".to_string(),
            }),
            args: call_args,
            type_args: vec![],
            byte_offset,
            callee_text: None,
        }
    } else {
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: "js_iterator_delegate_step".to_string(),
                param_types: vec![Type::Any, Type::Any, Type::Any],
                return_type: Type::Any,
            }),
            args: vec![
                Expr::LocalGet(del_iter_id),
                Expr::LocalGet(del_next_id),
                arg,
            ],
            type_args: vec![],
            byte_offset,
            callee_text: None,
        }
    };
    Expr::Conditional {
        byte_offset: 0, /*HPOS*/
        condition: Box::new(Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(Expr::TypeOf(Box::new(Expr::LocalGet(del_next_id)))),
            right: Box::new(Expr::String("function".to_string())),
        }),
        then_expr: Box::new(captured_call),
        else_expr: Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset,
                object: Box::new(Expr::LocalGet(del_iter_id)),
                property: "next".to_string(),
            }),
            args: method_args,
            type_args: vec![],
            byte_offset,
            callee_text: None,
        }),
    }
}

/// A sync pull's step kind: 0 a raw yielded value, 1 a raw completion value
/// (a fixed-state delegate stepped through its intrinsic `next`, read from its
/// record), or 2 an inner result object. It reads one record control.
fn delegate_kind_set(
    kind_id: LocalId,
    del_next_id: LocalId,
    del_iter_id: LocalId,
    byte_offset: u32,
) -> Stmt {
    Stmt::Expr(Expr::LocalSet(
        kind_id,
        Box::new(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: "js_iterator_delegate_kind".to_string(),
                param_types: vec![Type::Any, Type::Any],
                return_type: Type::Number,
            }),
            args: vec![Expr::LocalGet(del_iter_id), Expr::LocalGet(del_next_id)],
            type_args: vec![],
            byte_offset,
            callee_text: None,
        }),
    ))
}

fn kind_is(kind_id: LocalId, kind: f64, byte_offset: u32) -> Expr {
    Expr::Compare {
        byte_offset,
        op: CompareOp::Eq,
        left: Box::new(Expr::LocalGet(kind_id)),
        right: Box::new(Expr::Number(kind)),
    }
}

/// Emit the common `yield *` delegation prelude + driving loop into `current`
/// and linearize it. Shared by all three desugar positions (statement-level
/// `yield* e`, `return yield* e`, `let x = yield* e`). Returns the local id
/// holding the delegated iterator's completion value — spec
/// `IteratorValue(innerResult)` read once from the final `{value, done: true}`
/// result. The read happens unconditionally even at statement level (where the
/// value is discarded), because a `value` getter that throws must still fire and
/// reject the generator (test262 yield-star-next-call-value-get-abrupt).
#[allow(clippy::too_many_arguments)]
fn emit_yield_star_loop(
    inner: &Expr,
    byte_offset: u32,
    states: &mut Vec<State>,
    current: &mut Vec<Stmt>,
    state_num: &mut u32,
    state_id: LocalId,
    next_local_id: &mut u32,
    sent_id: LocalId,
    catches: &mut Vec<CatchRoute>,
    finallys: &mut Vec<FinallyRoute>,
) -> LocalId {
    let del_iter_id = alloc_local(next_local_id);
    let del_next_id = alloc_local(next_local_id);
    let del_result_id = alloc_local(next_local_id);
    // Sync: the pulled value's step kind. A fixed-state delegate hands back
    // its raw value, so no IteratorResult exists between the two generators.
    let del_kind_id = (!linearize_async_generator()).then(|| alloc_local(next_local_id));

    // #1831: resolve the iterator (a generator *call* already is its iterator;
    // an arbitrary iterable resolves via `[Symbol.iterator]` /
    // `[Symbol.asyncIterator]`).
    current.push(Stmt::Expr(Expr::LocalSet(
        del_iter_id,
        Box::new(delegate_get_iterator(inner.clone())),
    )));
    // Capture `[[NextMethod]]` once (see `delegate_next_call`).
    current.push(Stmt::Expr(Expr::LocalSet(
        del_next_id,
        Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: byte_offset,
            object: Box::new(Expr::LocalGet(del_iter_id)),
            property: "next".to_string(),
        }),
    )));
    // Initial pull: `received` starts as `NormalCompletion(undefined)`, so the
    // first inner `next()` gets an explicit `undefined` argument. In an async
    // generator the pull is awaited: linearize it so the await is a suspend
    // point (a state of its own), not an inline await.
    linearize_body(
        &[Stmt::Expr(Expr::LocalSet(
            del_result_id,
            Box::new(delegate_await(
                delegate_next_call(del_next_id, del_iter_id, Expr::Undefined, byte_offset),
                byte_offset,
            )),
        ))],
        states,
        current,
        state_num,
        state_id,
        next_local_id,
        sent_id,
        catches,
        finallys,
    );
    current.extend(
        del_kind_id.map(|kind| delegate_kind_set(kind, del_next_id, del_iter_id, byte_offset)),
    );
    // Async `yield *`: the awaited iter-result must be an Object or `next()`
    // throws a TypeError (test262 yield-star-next-non-object-ignores-then).
    current.extend(delegate_result_object_check(del_result_id, byte_offset));

    // #1832: in-loop pull forwards the outer resume value (`outer.next(v)` →
    // `sent_id`) into the delegated iterator's `next(v)`.
    let reyield = match del_kind_id {
        None => Stmt::Expr(Expr::Yield {
            byte_offset,
            value: Some(Box::new(Expr::PropertyGet {
                byte_end: 0,
                byte_offset: byte_offset,
                object: Box::new(Expr::LocalGet(del_result_id)),
                property: "value".to_string(),
            })),
            delegate: false,
        }),
        Some(kind) => Stmt::Expr(passthrough_yield(del_result_id, kind, byte_offset)),
    };
    let mut while_body = vec![
        // Spec step `received be AsyncGeneratorYield(? IteratorValue(innerResult))`.
        // Unlike a plain `yield x` (which is `AsyncGeneratorYield(? Await(x))` and
        // is handled by the #4777 await pass), the DELEGATED value is NOT awaited:
        // current `AsyncGeneratorYield` does not await its operand, so a delegated
        // promise value flows through un-unwrapped (test262
        // yield-star-promise-not-unwrapped). Only the `next()` RESULT is awaited
        // (via `delegate_await` on the pull below). A sync generator
        // instead re-yields the inner result object unchanged.
        reyield,
        Stmt::Expr(Expr::LocalSet(
            del_result_id,
            Box::new(delegate_await(
                delegate_next_call(
                    del_next_id,
                    del_iter_id,
                    Expr::LocalGet(sent_id),
                    byte_offset,
                ),
                byte_offset,
            )),
        )),
    ];
    while_body.extend(
        del_kind_id.map(|kind| delegate_kind_set(kind, del_next_id, del_iter_id, byte_offset)),
    );
    // Same Object-check on the in-loop pull (async generators only).
    while_body.extend(delegate_result_object_check(del_result_id, byte_offset));
    let not_done = Expr::Unary {
        op: UnaryOp::Not,
        operand: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset: byte_offset,
            object: Box::new(Expr::LocalGet(del_result_id)),
            property: "done".to_string(),
        }),
    };
    let while_stmt = Stmt::While {
        // Sync: an inner result object answers IteratorComplete by [[Get]];
        // a raw pull value is unfinished exactly when it was yielded.
        condition: match del_kind_id {
            None => not_done,
            Some(kind) => Expr::Conditional {
                byte_offset: 0, /*HPOS*/
                condition: Box::new(kind_is(kind, 2.0, byte_offset)),
                then_expr: Box::new(not_done),
                else_expr: Box::new(kind_is(kind, 0.0, byte_offset)),
            },
        },
        body: while_body,
    };

    // Record the suspend-state interval of the drive loop's single re-yield so
    // `gen.return(v)` issued while suspended here forwards into the
    // delegated iterator's `return` (spec `yield *` step 6.c) rather than
    // completing the outer generator outright. The loop's only suspendable state
    // is the inner `yield`, whose resume state lands in `(lo, hi]`.
    let deleg_lo = *state_num;
    linearize_body(
        &[while_stmt],
        states,
        current,
        state_num,
        state_id,
        next_local_id,
        sent_id,
        catches,
        finallys,
    );
    {
        let deleg_hi = *state_num;
        LINEARIZE_DELEGATIONS.with(|c| {
            c.borrow_mut().push(DelegationRoute {
                is_async: linearize_async_generator(),
                suspend_state_lo: deleg_lo,
                suspend_state_hi: deleg_hi,
                iter_id: del_iter_id,
                result_id: del_result_id,
                kind_id: del_kind_id,
                // `current` always holds the iterator-setup prelude pushed above,
                // so the `while` linearizer emits a non-empty pre-loop state at
                // `deleg_lo` and the condition state at `deleg_lo + 1`.
                resume_state: deleg_lo + 1,
                byte_offset,
            })
        });
    }

    // Spec step 6.a.vi: `If done is true, then Return ? IteratorValue(innerResult)`.
    // Read the final result's `.value` exactly once into a dedicated local. This
    // runs on the loop-exit (done) path, so a throwing `value` getter rejects the
    // generator here regardless of position — including bare statement-level
    // `yield* e`, where the value is otherwise discarded.
    let del_value_id = alloc_local(next_local_id);
    let inner_value = Expr::PropertyGet {
        byte_end: 0,
        byte_offset: byte_offset,
        object: Box::new(Expr::LocalGet(del_result_id)),
        property: "value".to_string(),
    };
    current.push(Stmt::Expr(Expr::LocalSet(
        del_value_id,
        Box::new(match del_kind_id {
            None => inner_value,
            // A raw completion value is the delegate's return value itself.
            Some(kind) => Expr::Conditional {
                byte_offset: 0, /*HPOS*/
                condition: Box::new(kind_is(kind, 2.0, byte_offset)),
                then_expr: Box::new(inner_value),
                else_expr: Box::new(Expr::LocalGet(del_result_id)),
            },
        }),
    )));

    del_value_id
}

pub struct State {
    pub num: u32,
    pub body: Vec<Stmt>,
    pub exit: StateExit,
}

pub enum StateExit {
    /// Yield a value and advance to next_state. With `passthrough`, `value`
    /// is what a sync `yield*` pull returned and the local holds that pull's
    /// step kind: a fixed-state delegate's raw yielded value (kind 0), or an
    /// inner result object the step returns as-is (kind 2, spec
    /// GeneratorYield(innerResult): no re-wrap, no `value` read).
    Yield {
        value: Expr,
        next_state: u32,
        passthrough: Option<LocalId>,
        /// Source offset of the yield expression the state ends at; the
        /// dispatch scaffolding that yields stands there.
        byte_offset: u32,
    },
    /// #6709: async-generator `await` suspend point. Distinct from `Yield`:
    /// the value is awaited on the microtask queue (via `AsyncStepChain`) and
    /// the generator resumes WITHOUT returning `{value, done}` to the
    /// consumer — the enclosing `.next()`/`.throw()` result Promise stays
    /// pending until a real consumer `Yield` or completion is reached. Only
    /// produced when linearizing an `async function*` body.
    Await {
        value: Expr,
        next_state: u32,
        byte_offset: u32,
    },
    /// Goto another state (non-yielding transition)
    Goto(u32),
    /// Function is done
    Done,
}

#[derive(Clone)]
pub struct CatchRoute {
    pub param_id: Option<LocalId>,
    pub param_name: Option<String>,
    pub body: Vec<Stmt>,
    pub protected_start_state: u32,
    pub post_catch_state: u32,
    /// #4438: upper bound of the protected suspended-state interval for routing
    /// a thrown error into this catch. Covers the try-body states (and the
    /// post-last-yield happy landing state) but EXCLUDES the catch's own states,
    /// so a `throw` executing inside the catch propagates to an enclosing
    /// handler instead of re-entering this one. For sync generators the catch
    /// body is linearized into the state machine (`catch_entry_state`); async
    /// generators still inline `body` into the `.throw()` closure and ignore
    /// these two fields.
    pub protected_end_state: u32,
    /// #4438: first state of the linearized catch body. `Some` for sync
    /// generators (runtime throws + `.throw()` route here); `None` when the
    /// catch was not linearized into states.
    pub catch_entry_state: Option<u32>,
    /// Position of this route in the function's one handler order (catches
    /// and finallys share the sequence; see [`next_route_seq`]). A route is
    /// pushed after every route nested inside its try body, so among the
    /// routes whose interval holds a state the smallest `seq` is the
    /// innermost handler.
    pub seq: u32,
    /// Source offset of the `try` statement this route desugars.
    pub byte_offset: u32,
}

/// A `finally` block that protects a state interval. On abrupt completion
/// (`.return()`/`.throw()`) while the generator is suspended inside the
/// protected interval, the finally body must run before the generator
/// completes — innermost finally first (#4374).
///
/// `protected_start_state`/`post_finally_state` use the same suspended-state
/// convention as [`CatchRoute`]: a finally applies when
/// `state > protected_start_state && state <= post_finally_state`.
#[derive(Clone)]
pub struct FinallyRoute {
    pub body: Vec<Stmt>,
    pub protected_start_state: u32,
    pub post_finally_state: u32,
    /// `true` if the finally body is linearized into states: it suspends
    /// (`yield`, `await`, the await-using path), or an enclosing handler of the
    /// same function catches what it throws. Any other finally is inlined into
    /// the `.return()`/`.throw()` closures.
    pub linearized: bool,
    /// #4438 B2-finally: for a linearized finally, the first state of its
    /// body. Abrupt completion (`.throw()`/`.return()`/runtime
    /// throw) while suspended in the protected try interval routes here so the
    /// finally's own `yield`s suspend; on completion the pending throw/return
    /// is re-raised. `None` for an inlined finally.
    pub finally_entry_state: Option<u32>,
    /// #4438 B2-finally: upper bound of the protected suspended-state interval
    /// for routing into a yielding finally. Covers the try body but EXCLUDES
    /// the finally's own states, so an abrupt completion while suspended INSIDE
    /// the finally supersedes the pending one instead of re-entering it.
    pub protected_end_state: u32,
    /// #4438 B2-finally: the state whose body, after the finally completes,
    /// re-raises a pending throw/return completion (the completion check is
    /// appended in `transform_generator_function`).
    pub completion_check_state: Option<u32>,
    /// How many suspending `finally` bodies this `try` stands in. Such a body
    /// holds its own completion while it runs, so each depth has a record of
    /// its own ([`PendingCompletion`](super::lower::abrupt::PendingCompletion)).
    pub depth: usize,
    /// Shared handler order with [`CatchRoute::seq`]: smaller is inner.
    pub seq: u32,
    /// The completion local of the synchronous `for...of` whose close this
    /// finally is (carried from the HIR `Try`). A `.return()` injected while
    /// suspended inside the loop is a return completion: it sets the local to
    /// 1 before this finally runs, so the loop closes its iterator
    /// (ECMA-262 27.5.3.4 GeneratorResumeAbrupt, 14.7.5.7 IteratorClose).
    pub forof_completion: Option<LocalId>,
    /// Source offset of the `try` statement this route desugars.
    pub byte_offset: u32,
}

/// The next handler sequence number. `catches` and `finallys` only ever grow
/// during linearization and every recursion shares them, so their combined
/// length is a strictly increasing order in which inner handlers (pushed
/// while linearizing a try body) precede the handlers of the try enclosing
/// them, and a try's catch precedes its own finally.
pub(crate) fn next_route_seq(catches: &[CatchRoute], finallys: &[FinallyRoute]) -> u32 {
    (catches.len() + finallys.len()) as u32
}

/// Normalize statements built from a loop HEADER (a condition or update the
/// header arms move into the loop body / update state) into the statement
/// shapes this linearizer splits. `hoist_yields_in_stmts` and — for an async
/// generator — `await_async_generator_yield_operands` ran over the function
/// body before linearization, but neither descends into loop headers, so a
/// header yield reaches this point un-hoisted and, in an `async function*`,
/// with its operand never awaited (spec `AsyncGeneratorYield(? Await(v))`:
/// `yield promise` in a loop condition delivered the promise itself, #10419).
fn normalize_loop_header_stmts(stmts: &mut Vec<Stmt>, next_local_id: &mut u32) {
    hoist_yields_in_stmts(stmts, next_local_id);
    if linearize_async_generator() {
        super::lower::await_async_generator_yield_operands(stmts, next_local_id);
    }
}

/// A plain-async yield suspends at exactly one continuation. Pair it before
/// hoisting rewrites the receiving declaration. Allocate outside the frame's
/// extra-local range: these IDs name facts, never runtime storage.
pub(super) fn pair_await_sites(states: &mut [State], sent: LocalId, next_id: &mut u32) {
    for index in 0..states.len() {
        let StateExit::Yield {
            value, next_state, ..
        } = &mut states[index].exit
        else {
            continue;
        };
        let site = alloc_local(next_id);
        let target = *next_state;
        *value = Expr::AwaitSite {
            site,
            resume: false,
            value: Box::new(std::mem::replace(value, Expr::Undefined)),
        };
        let continuation = &mut states[target as usize];
        assert_eq!(continuation.num, target);
        let read = Expr::AwaitSite {
            site,
            resume: true,
            value: Box::new(Expr::LocalGet(sent)),
        };
        // Linearize emits a declaration, a return of make_iter_result,
        // or a discarded result (which still has a verification point).
        let body = &mut continuation.body;
        let result = match body.first_mut() {
            Some(Stmt::Let { init, .. }) => init.as_mut(),
            Some(Stmt::Return(Some(Expr::Object(fields)), _)) => fields.first_mut().map(|(_, v)| v),
            _ => None,
        };
        match result {
            Some(v) if matches!(&*v, Expr::LocalGet(id) if *id == sent) => *v = read,
            _ => body.insert(0, Stmt::Expr(read)),
        }
    }
}

/// Linearize the generator body into a sequence of states.
/// Splits at yield points and handles for-loops with yields.
pub fn linearize_body(
    stmts: &[Stmt],
    states: &mut Vec<State>,
    current: &mut Vec<Stmt>,
    state_num: &mut u32,
    state_id: LocalId,
    #[allow(unused_variables)] next_local_id: &mut u32,
    sent_id: LocalId,
    catches: &mut Vec<CatchRoute>,
    finallys: &mut Vec<FinallyRoute>,
) {
    for stmt in stmts {
        match stmt {
            // yield* delegation: iterate the inner iterator and yield each value
            Stmt::Expr(Expr::Yield {
                value: Some(inner),
                delegate: true,
                byte_offset: ys_off,
            }) => {
                // Desugar `yield* inner` into a drive loop:
                //   let __del_iter = GetIterator(inner);
                //   let __del_next = __del_iter.next;          // captured ONCE
                //   let __del_result = __del_next.call(__del_iter);
                //   while (!__del_result.done) {
                //     yield __del_result.value;
                //     __del_result = __del_next.call(__del_iter, __sent);
                //   }
                // (see `emit_yield_star_loop` for the shared implementation).
                emit_yield_star_loop(
                    inner,
                    *ys_off,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // yield expr at statement level (non-delegate)
            Stmt::Expr(Expr::Yield {
                value,
                delegate: false,
                byte_offset,
                ..
            })
            | Stmt::Expr(Expr::Yield {
                value, byte_offset, ..
            }) => {
                let yield_val = value
                    .as_ref()
                    .map(|v| *v.clone())
                    .unwrap_or(Expr::Undefined);
                let (yield_val, passthrough) = match passthrough_result(&yield_val) {
                    Some((result, kind_id)) => (result, Some(kind_id)),
                    None => (yield_val, None),
                };
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Yield {
                        byte_offset: *byte_offset,
                        value: yield_val,
                        next_state: *state_num,
                        passthrough,
                    },
                });
            }

            // #6709: async-generator `await` suspend points. After
            // `hoist_awaits_in_stmts` every remaining `await` sits in a
            // statement-level position (bare `await x;`, `let v = await x;`,
            // `return await x;`, `throw await x;`); split each into its own
            // `StateExit::Await` state so the enclosing `.next()`/`.throw()`
            // step driver suspends on the microtask queue instead of
            // busy-waiting. The awaited (settled/rejected) value is delivered
            // back through `__sent`, mirroring the two-way `yield` resume
            // channel. Only fires for async generators (`Expr::Await` never
            // reaches the linearizer otherwise — plain async fns rewrite
            // `await`→`yield` upstream, sync generators have no `await`).
            Stmt::Expr(Expr::Await(inner, off)) if linearize_async_generator() => {
                let await_val = (**inner).clone();
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Await {
                        byte_offset: *off,
                        value: await_val,
                        next_state: *state_num,
                    },
                });
                // Bare `await x;` — result discarded, no continuation binding.
            }
            // `x = await e;` — the shape the `yield *` desugar emits for each
            // awaited delegated pull (`__del_result = await next.call(..)`).
            // Generated after the await-hoisting pass, so it must split here
            // too; left inline it lowered to the busy-wait await, which never
            // settles under an embedder's event loop.
            Stmt::Expr(Expr::LocalSet(id, value))
                if linearize_async_generator() && matches!(value.as_ref(), Expr::Await(_, _)) =>
            {
                let Expr::Await(inner, off) = value.as_ref() else {
                    unreachable!()
                };
                let await_val = (**inner).clone();
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Await {
                        byte_offset: *off,
                        value: await_val,
                        next_state: *state_num,
                    },
                });
                current.push(Stmt::Expr(Expr::LocalSet(
                    *id,
                    Box::new(Expr::LocalGet(sent_id)),
                )));
            }
            Stmt::Let {
                id,
                init: Some(Expr::Await(inner, off)),
                mutable,
                ty,
                name,
                ..
            } if linearize_async_generator() => {
                let await_val = (**inner).clone();
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Await {
                        byte_offset: *off,
                        value: await_val,
                        next_state: *state_num,
                    },
                });
                // Resumed value (the settled await result) arrives via __sent.
                current.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: *id,
                    init: Some(Expr::LocalGet(sent_id)),
                    mutable: *mutable,
                    ty: ty.clone(),
                    name: name.clone(),
                });
            }
            Stmt::Return(Some(Expr::Await(inner, off)), roff) if linearize_async_generator() => {
                let await_val = (**inner).clone();
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Await {
                        byte_offset: *off,
                        value: await_val,
                        next_state: *state_num,
                    },
                });
                // `return await x` — the awaited value (__sent) is the return.
                current.push(Stmt::Return(
                    Some(make_iter_result(Expr::LocalGet(sent_id), true)),
                    *roff,
                ));
                let cont_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: cont_state,
                    body: std::mem::take(current),
                    exit: StateExit::Done,
                });
            }
            Stmt::Throw(Expr::Await(inner, off)) if linearize_async_generator() => {
                let await_val = (**inner).clone();
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Await {
                        byte_offset: *off,
                        value: await_val,
                        next_state: *state_num,
                    },
                });
                // `throw await x` — throw the awaited value (__sent).
                current.push(Stmt::Throw(Expr::LocalGet(sent_id)));
            }

            // #34: `return yield* inner` — delegation in return position.
            // The earlier catch-all arm (`Return(Some(Yield { .. }))`) ignored
            // the `delegate` flag and yielded `inner` itself as a single
            // (non-delegated) value, so the outer generator handed the raw
            // delegated object straight to its consumer. For `yield* effect`
            // that consumer is effect's `yieldWrapGet`, which expects a
            // `YieldWrap` (produced by the effect's `[Symbol.iterator]`) and
            // threw "BUG: yieldWrapGet" on the bare effect. Desugar identically
            // to the `Let`-initializer delegation arm (drive the inner
            // iterator, re-yielding each value through the iterator protocol),
            // then `return { value: <final>, done: true }` so the iterator's
            // completion value becomes the generator's return value.
            Stmt::Return(
                Some(Expr::Yield {
                    value: Some(inner),
                    delegate: true,
                    byte_offset: ys_off,
                }),
                roff,
            ) => {
                let del_value_id = emit_yield_star_loop(
                    inner,
                    *ys_off,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );

                // The iterator's final `value` (read once by `emit_yield_star_loop`
                // as spec `IteratorValue`) is the value of `yield* inner`, which is
                // exactly what `return yield* inner` returns. Wrap it as the
                // generator's terminal {value, done:true} and flush a Done state.
                current.push(Stmt::Return(
                    Some(make_iter_result(Expr::LocalGet(del_value_id), true)),
                    *roff,
                ));
                let cont_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: cont_state,
                    body: std::mem::take(current),
                    exit: StateExit::Done,
                });
            }

            // return (yield expr)  — i.e. `return await x` after async→generator rewrite
            // The yield must be emitted as a real yield state so the async-step driver can
            // await the expression; the continuation state then returns {value: __sent, done: true}
            // where __sent is the resolved value delivered back by the step driver.
            Stmt::Return(Some(yield_expr @ Expr::Yield { byte_offset, .. }), roff) => {
                let yield_val = if let Expr::Yield { value, .. } = yield_expr {
                    value
                        .as_ref()
                        .map(|v| *v.clone())
                        .unwrap_or(Expr::Undefined)
                } else {
                    unreachable!()
                };
                // Flush pre-return code as a yield state
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Yield {
                        byte_offset: *byte_offset,
                        value: yield_val,
                        next_state: *state_num,
                        passthrough: None,
                    },
                });
                // Continuation state: return { value: __sent, done: true }
                current.push(Stmt::Return(
                    Some(make_iter_result(Expr::LocalGet(sent_id), true)),
                    *roff,
                ));
                let cont_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: cont_state,
                    body: std::mem::take(current),
                    exit: StateExit::Done,
                });
            }

            // return expr (terminal - ends the generator)
            Stmt::Return(val, roff) => {
                // Add the return with {value: expr, done: true} wrapping
                let return_val = val.clone().unwrap_or(Expr::Undefined);
                current.push(Stmt::Return(
                    Some(make_iter_result(return_val, true)),
                    *roff,
                ));
                // Flush current as a terminal state
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Done,
                });
            }

            // While condition containing a yield (direct-generator
            // `while (yield …)` / `while ((x = yield …) !== s)`; async fns'
            // awaited conditions are restructured at the hoist layer before
            // they become yields, so this arm covers the generator case).
            // The condition's yield must not be cloned into the cond_state (#5933). Restructure to the
            // per-iteration form and recurse; `hoist_yields_in_stmts`
            // normalizes the condition's yields to the statement positions
            // the Let-with-yield arms handle.
            //
            //   while (true) {
            //     let __loop_cond_yield_N = <cond>;
            //     if (!__loop_cond_yield_N) break;
            //     <body>
            //   }
            Stmt::While { condition, body }
                if super::hoist_yields::expr_contains_yield(condition) =>
            {
                let t = alloc_local(next_local_id);
                let mut prefix = vec![Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: t,
                    name: format!("__loop_cond_yield_{}", t),
                    ty: Type::Any,
                    mutable: true,
                    init: Some(condition.clone()),
                }];
                normalize_loop_header_stmts(&mut prefix, next_local_id);
                prefix.push(Stmt::If {
                    condition: Expr::Unary {
                        op: UnaryOp::Not,
                        operand: Box::new(Expr::LocalGet(t)),
                    },
                    then_branch: vec![Stmt::Break],
                    else_branch: None,
                });
                prefix.extend(body.iter().cloned());
                let restructured = Stmt::While {
                    condition: Expr::Bool(true),
                    body: prefix,
                };
                linearize_body(
                    std::slice::from_ref(&restructured),
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // do-while with a yield in the condition: first-iteration-flag
            // desugar (same as the body-yield DoWhile arm below), which puts
            // the yield into a While condition — the arm above then applies
            // on recursion, and `continue` correctly falls through to the
            // condition evaluation.
            Stmt::DoWhile { body, condition }
                if super::hoist_yields::expr_contains_yield(condition) =>
            {
                let first_id = alloc_local(next_local_id);
                current.push(Stmt::Expr(Expr::LocalSet(
                    first_id,
                    Box::new(Expr::Bool(true)),
                )));
                let mut while_body = Vec::with_capacity(body.len() + 1);
                while_body.push(Stmt::Expr(Expr::LocalSet(
                    first_id,
                    Box::new(Expr::Bool(false)),
                )));
                while_body.extend(body.iter().cloned());
                let while_stmt = Stmt::While {
                    condition: Expr::Logical {
                        byte_offset: condition.byte_offset().unwrap_or(0),
                        op: LogicalOp::Or,
                        left: Box::new(Expr::LocalGet(first_id)),
                        right: Box::new(condition.clone()),
                    },
                    body: while_body,
                };
                linearize_body(
                    std::slice::from_ref(&while_stmt),
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // For-loop with a yield in the CONDITION or UPDATE slot: move
            // the yielding slot(s) into the body (condition → body-top
            // check; update → body-end with loop-level `continue`s prefixed
            // by it so the continue → update → condition order holds), then
            // recurse — the For/While arms below handle the rest.
            Stmt::For {
                init,
                condition,
                update,
                body,
            } if condition
                .as_ref()
                .is_some_and(super::hoist_yields::expr_contains_yield)
                || (update
                    .as_ref()
                    .is_some_and(super::hoist_yields::expr_contains_yield)
                    && !stmts_have_continue_inside_try_finally(body)) =>
            {
                let cond_yields = condition
                    .as_ref()
                    .is_some_and(super::hoist_yields::expr_contains_yield);
                let upd_yields = update
                    .as_ref()
                    .is_some_and(super::hoist_yields::expr_contains_yield)
                    // Abrupt-completion ordering: see the async twin — a
                    // continue inside try/finally must not have the update
                    // prefixed ahead of the finally (#5934 review).
                    && !stmts_have_continue_inside_try_finally(body);
                let mut new_body = Vec::with_capacity(body.len() + 3);
                if cond_yields {
                    let t = alloc_local(next_local_id);
                    let mut prefix = vec![Stmt::Let {
                        lexical: false,
                        byte_offset: 0, /*HPOS*/
                        id: t,
                        name: format!("__loop_cond_yield_{}", t),
                        ty: Type::Any,
                        mutable: true,
                        init: condition.clone(),
                    }];
                    normalize_loop_header_stmts(&mut prefix, next_local_id);
                    new_body.append(&mut prefix);
                    new_body.push(Stmt::If {
                        condition: Expr::Unary {
                            op: UnaryOp::Not,
                            operand: Box::new(Expr::LocalGet(t)),
                        },
                        then_branch: vec![Stmt::Break],
                        else_branch: None,
                    });
                }
                let mut taken_body = body.clone();
                if upd_yields {
                    let mut upd_stmts = vec![Stmt::Expr(update.clone().unwrap())];
                    normalize_loop_header_stmts(&mut upd_stmts, next_local_id);
                    prefix_loop_continues(&mut taken_body, &upd_stmts);
                    new_body.append(&mut taken_body);
                    new_body.extend(upd_stmts);
                } else {
                    new_body.append(&mut taken_body);
                }
                let new_for = Stmt::For {
                    init: init.clone(),
                    condition: if cond_yields { None } else { condition.clone() },
                    update: if upd_yields { None } else { update.clone() },
                    body: new_body,
                };
                linearize_body(
                    std::slice::from_ref(&new_for),
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // For-loop containing yield(s) — in the body, or in an update the
            // header arm above left in place (a `continue` inside
            // try/finally must run the finally BEFORE the update, which the
            // move-to-body-end rewrite cannot express). The update is then
            // linearized in its own `continue`-target state below (#10419).
            Stmt::For {
                init,
                condition,
                update,
                body,
            } if body_contains_yield(body)
                || update
                    .as_ref()
                    .is_some_and(super::hoist_yields::expr_contains_yield) =>
            {
                // State N: pre-loop code + init, goto condition check
                let init_state = *state_num;
                *state_num += 1;
                let mut init_body = std::mem::take(current);
                // Add init statement (typically `let i = start`)
                // But we need to convert it to an assignment since the var is hoisted
                if let Some(init_stmt) = init {
                    match init_stmt.as_ref() {
                        Stmt::Let {
                            id,
                            init: Some(init_expr),
                            ..
                        } => {
                            init_body
                                .push(Stmt::Expr(Expr::LocalSet(*id, Box::new(init_expr.clone()))));
                        }
                        other => init_body.push(other.clone()),
                    }
                }
                let cond_state = *state_num;
                states.push(State {
                    num: init_state,
                    body: init_body,
                    exit: StateExit::Goto(cond_state),
                });

                // State N+1: condition check
                *state_num += 1;
                let body_state = *state_num;
                // Condition check: if true, fall through to body; if false, done
                let cond_body = if let Some(cond) = condition {
                    // Build the done return as part of the else branch
                    vec![Stmt::If {
                        condition: Expr::Unary {
                            op: UnaryOp::Not,
                            operand: Box::new(cond.clone()),
                        },
                        then_branch: vec![
                            // Loop ended - jump past the loop
                            Stmt::Expr(Expr::LocalSet(
                                state_id,
                                Box::new(Expr::Number(0.0)), // placeholder, fixed below
                            )),
                            // Continue the while(true) so the Goto exit doesn't overwrite state
                            Stmt::Continue,
                        ],
                        else_branch: None,
                    }]
                } else {
                    vec![]
                };
                // We'll fix the after-loop state number after processing body
                states.push(State {
                    num: cond_state,
                    body: cond_body,
                    exit: StateExit::Goto(body_state),
                });

                // Pre-rewrite the body so any top-level `break` / `continue`
                // inside (but NOT inside nested loops / switch / closure)
                // becomes a placeholder state assignment + dispatch-continue.
                // After body processing we know what the loop's break and
                // continue targets are; the fix-up pass below replaces the
                // sentinel numbers. Without this, `for (let i ...) { await
                // x; if (cond) break; }` lowers the inner `break` as a raw
                // `Stmt::Break` — the state-machine-emitted while(true) loop
                // exits early, then the post-dispatch code reads the scratch
                // iter-result set by the await (done=false), returns
                // `AsyncStepChain(stale_promise, step)`, and the chain loops
                // forever on a stale promise. Same shape covers `continue`
                // skipping the body tail without going through the update.
                let body_states_before = states.len();
                let body_current_before = current.len();
                let body_catches_before = catches.len();
                let mut body_rewritten = body.clone();
                rewrite_break_continue_in_stmts(&mut body_rewritten, state_id, next_local_id);

                // Process loop body (may contain yields)
                linearize_body(
                    &body_rewritten,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );

                // Body-tail state: contains the user body's residual stmts
                // (everything after the last yield in the body). On fall-
                // through it transitions to `update_state` so the for-loop
                // semantics (run body, run update, re-check cond) hold.
                let tail_state = *state_num;
                *state_num += 1;
                let tail_body = std::mem::take(current);

                // `continue` target: a dedicated state that ONLY runs the
                // update expression and then jumps back to cond. Distinct
                // from `tail_state` so a user-`continue` from inside the
                // body skips the post-continue body residual but still runs
                // the for-loop's update expression. Without this split, a
                // user `continue` written inside the post-yield body region
                // would land back in the tail state, re-execute the body
                // residual, and (depending on guard placement) loop forever
                // on the same iteration.
                let update_state = *state_num;

                // Push tail_state pointing at update_state.
                states.push(State {
                    num: tail_state,
                    body: tail_body,
                    exit: StateExit::Goto(update_state),
                });
                // Update statements, then the state that jumps back to
                // cond_state. A yield in the update is split into its own
                // states starting AT `update_state` (the first state pushed
                // takes that number); without one, the final push below IS
                // `update_state`, exactly as before.
                if let Some(upd) = update {
                    let mut upd_stmts = vec![Stmt::Expr(upd.clone())];
                    if super::hoist_yields::expr_contains_yield(upd) {
                        normalize_loop_header_stmts(&mut upd_stmts, next_local_id);
                        linearize_body(
                            &upd_stmts,
                            states,
                            current,
                            state_num,
                            state_id,
                            next_local_id,
                            sent_id,
                            catches,
                            finallys,
                        );
                    } else {
                        current.append(&mut upd_stmts);
                    }
                }
                let update_tail_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: update_tail_state,
                    body: std::mem::take(current),
                    exit: StateExit::Goto(cond_state),
                });

                // Fix up the condition state's false branch to jump to after-loop state
                let after_loop_state = *state_num;
                // Find the condition state and fix the placeholder
                for state in states.iter_mut() {
                    if state.num == cond_state {
                        fix_placeholder_state(&mut state.body, state_id, after_loop_state);
                    }
                }
                // Fix break / continue placeholders that landed in the
                // newly-created states (from body and tail_state) or in
                // the trailing `current` buffer (none for For — tail_state
                // already drained it, but covered for symmetry).
                fix_break_continue_sentinels(
                    &mut states[body_states_before..],
                    state_id,
                    after_loop_state,
                    update_state,
                );
                fix_break_continue_sentinels_in_stmts(
                    &mut current[body_current_before..],
                    state_id,
                    after_loop_state,
                    update_state,
                );
                // Async-generator `.throw()` closures inline catch-route bodies
                // verbatim; fix any break/continue sentinels they captured from
                // this loop body (a user `continue`/`break` inside a `catch`).
                fix_break_continue_sentinels_in_catches(
                    &mut catches[body_catches_before..],
                    state_id,
                    after_loop_state,
                    update_state,
                );
            }

            // While-loop containing yield(s) - similar to for-loop
            Stmt::While {
                condition,
                body: while_body,
            } if body_contains_yield(while_body) => {
                // Pre-loop code gets its own state (if non-empty)
                let pre_body = std::mem::take(current);
                if !pre_body.is_empty() {
                    let pre_state = *state_num;
                    *state_num += 1;
                    let cond_target = *state_num; // will be the cond_state below
                    states.push(State {
                        num: pre_state,
                        body: pre_body,
                        exit: StateExit::Goto(cond_target),
                    });
                }

                let cond_state = *state_num;
                *state_num += 1;

                let body_state = *state_num;
                // Condition check
                states.push(State {
                    num: cond_state,
                    body: vec![Stmt::If {
                        condition: Expr::Unary {
                            op: UnaryOp::Not,
                            operand: Box::new(condition.clone()),
                        },
                        then_branch: vec![
                            Stmt::Expr(Expr::LocalSet(
                                state_id,
                                Box::new(Expr::Number(0.0)), // placeholder
                            )),
                            Stmt::Continue,
                        ],
                        else_branch: None,
                    }],
                    exit: StateExit::Goto(body_state),
                });

                // Pre-rewrite while body's break/continue sentinels.
                // For a while-loop, `continue` jumps back to the condition
                // state (no separate update); `break` jumps to after_loop.
                let while_states_before = states.len();
                let while_current_before = current.len();
                let while_catches_before = catches.len();
                let mut while_body_rewritten = while_body.clone();
                rewrite_break_continue_in_stmts(&mut while_body_rewritten, state_id, next_local_id);

                // Process body
                linearize_body(
                    &while_body_rewritten,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );

                // After body, goto condition
                let loop_back_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: loop_back_state,
                    body: std::mem::take(current),
                    exit: StateExit::Goto(cond_state),
                });

                // Fix placeholder
                let after_loop = *state_num;
                for state in states.iter_mut() {
                    if state.num == cond_state {
                        fix_placeholder_state(&mut state.body, state_id, after_loop);
                    }
                }
                // Fix break / continue sentinels inside the while-body states
                // (`continue` here jumps to the cond_state; `break` jumps to
                // after_loop).
                fix_break_continue_sentinels(
                    &mut states[while_states_before..],
                    state_id,
                    after_loop,
                    cond_state,
                );
                fix_break_continue_sentinels_in_stmts(
                    &mut current[while_current_before..],
                    state_id,
                    after_loop,
                    cond_state,
                );
                // Async-generator `.throw()` closures inline catch-route bodies
                // verbatim; fix any break/continue sentinels they captured from
                // this loop body (a user `continue`/`break` inside a `catch`).
                fix_break_continue_sentinels_in_catches(
                    &mut catches[while_catches_before..],
                    state_id,
                    after_loop,
                    cond_state,
                );
            }

            // Try-catch/finally containing yield(s) — linearize the try body and
            // the catch body into states (#4438) so a `throw` during dispatch is
            // routed to the catch and a `yield` inside the catch suspends.
            //
            // #4438: the guard must also fire when the yield lives ONLY in the
            // catch body (e.g. `try { throw } catch (e) { yield }`). Pre-fix that
            // fell into the catch-all, which emitted the whole `Stmt::Try`
            // literally and the catch's `yield` hit the codegen
            // `Expr::Yield => double_literal(0.0)` arm and was swallowed.
            Stmt::Try {
                body,
                catch,
                finally,
                forof_completion,
                byte_offset: try_offset,
            } if body_contains_yield(body)
                || finally.as_ref().is_some_and(|f| body_contains_yield(f))
                || catch.as_ref().is_some_and(|c| body_contains_yield(&c.body)) =>
            {
                // #4438: flush any pending pre-try code (e.g. a `throw` or
                // assignment sitting between a preceding `yield` and this `try`)
                // as its own state, so the try's protected interval starts
                // cleanly at the try body. Without this the pre-try code lands in
                // the try's first state and a throw there is wrongly routed to
                // THIS try's handler instead of an enclosing one.
                if !current.is_empty() {
                    let pre_state = *state_num;
                    *state_num += 1;
                    states.push(State {
                        num: pre_state,
                        body: std::mem::take(current),
                        exit: StateExit::Goto(*state_num),
                    });
                }
                let protected_start_state = *state_num;

                // Issue #256: widen the guard to also fire when yields live ONLY
                // in the finally block. `await using` desugars to
                // `try { body } finally { await dispose() }` — the body may have
                // no awaits while the finally has one, and pre-fix this fell into
                // the catch-all which compiled the whole try/finally as a single
                // unit inside one state — the yield-in-finally then hit the
                // codegen `Expr::Yield => double_literal(0.0)` arm and the await
                // was silently fire-and-forgotten.
                if body_contains_yield(body) {
                    // Linearize the try body directly (yields become normal states)
                    inside_handler(|| {
                        linearize_body(
                            body,
                            states,
                            current,
                            state_num,
                            state_id,
                            next_local_id,
                            sent_id,
                            catches,
                            finallys,
                        );
                    });
                } else {
                    // Body has no yields: push as-is to current state.
                    for s in body {
                        current.push(s.clone());
                    }
                }

                // Issue #621 / #4438: if the try has a catch handler, split the
                // post-await happy-path continuation (currently in `current`)
                // from the catch and post-try-catch continuations, and linearize
                // the catch body into its own states.
                //
                // The catch body becomes real states in the normal `.next()` dispatch, so a runtime
                // `throw` inside the try is caught there and a `yield` inside the catch is not swallowed.
                // The happy path skips them;
                // runtime throws (via the dispatch-loop try/catch in lower.rs) and
                // `.throw()` route into `catch_entry_state` for sync generators.
                let post_catch_state;
                if let Some(catch_clause) = catch {
                    // Flush the happy-path tail (post-last-yield-in-try code) as
                    // its own landing state. The last yield inside the try resumes
                    // here on a normal `.next()`; it must skip the catch states.
                    let happy_state = *state_num;
                    *state_num += 1;
                    let happy_idx = states.len();
                    states.push(State {
                        num: happy_state,
                        body: std::mem::take(current),
                        exit: StateExit::Goto(0), // patched to post_catch below
                    });
                    // Throws while suspended in the try body (states
                    // protected_start..=happy_state) route to the catch. Catch
                    // states (> happy_state) are EXCLUDED so a `throw` inside the
                    // catch escapes to an enclosing handler, not back into here.
                    let protected_end_state = happy_state;

                    // Linearize the catch body into states.
                    let catch_entry_state = *state_num;
                    let mut catch_current = Vec::new();
                    if body_contains_yield(&catch_clause.body) {
                        let mut linearize_catch = || {
                            linearize_body(
                                &catch_clause.body,
                                states,
                                &mut catch_current,
                                state_num,
                                state_id,
                                next_local_id,
                                sent_id,
                                catches,
                                finallys,
                            );
                        };
                        if finally.is_some() {
                            inside_handler(linearize_catch);
                        } else {
                            linearize_catch();
                        }
                    } else {
                        for s in &catch_clause.body {
                            catch_current.push(s.clone());
                        }
                    }
                    // The catch tail falls through to the code after try/catch.
                    let catch_tail_state = *state_num;
                    *state_num += 1;
                    let catch_tail_idx = states.len();
                    states.push(State {
                        num: catch_tail_state,
                        body: std::mem::take(&mut catch_current),
                        exit: StateExit::Goto(0), // patched below
                    });

                    post_catch_state = *state_num;
                    states[happy_idx].exit = StateExit::Goto(post_catch_state);
                    states[catch_tail_idx].exit = StateExit::Goto(post_catch_state);

                    let (param_id, param_name) = catch_clause
                        .param
                        .as_ref()
                        .map(|(id, name)| (Some(*id), Some(name.clone())))
                        .unwrap_or((None, None));
                    let seq = next_route_seq(catches, finallys);
                    catches.push(CatchRoute {
                        seq,
                        param_id,
                        param_name,
                        body: catch_clause.body.clone(),
                        protected_start_state,
                        post_catch_state,
                        protected_end_state,
                        catch_entry_state: Some(catch_entry_state),
                        byte_offset: *try_offset,
                    });
                } else {
                    post_catch_state = *state_num;
                }

                // Finally block.
                if let Some(fin) = finally {
                    // A finally that runs on the way to an enclosing handler
                    // can itself throw, and that error belongs to the handler.
                    // As states it is routed like any other throw. Closing a
                    // `for...of` for an error drops the error of the close, so
                    // a plain async function, which has no `return()`, never
                    // throws from one here.
                    let error_is_routed = has_enclosing_handler()
                        && (forof_completion.is_none() || !linearize_plain_async());
                    let suspends = body_contains_yield(fin);
                    if error_is_routed || suspends {
                        // #4438 B2-finally: the finally is linearized into
                        // states with a clean entry so abrupt completion can route
                        // INTO it (its `yield`s suspend) and re-raise the pending
                        // throw/return once it finishes.
                        //
                        // Flush the happy-path tail currently in `current` (the
                        // post-last-yield try code, when there's no catch) as its
                        // own state so the finally starts fresh — the abrupt path
                        // must not re-run the try tail.
                        //
                        // One that does not suspend also runs in that tail:
                        // the normal path passes the states by. A throw there
                        // is routed into them and finds the finally marked as
                        // run (`finally_inline`), so it only goes on outwards.
                        if !suspends {
                            current.extend(fin.iter().cloned());
                        }
                        let tail_state = *state_num;
                        *state_num += 1;
                        let tail_idx = states.len();
                        states.push(State {
                            num: tail_state,
                            body: std::mem::take(current),
                            exit: StateExit::Goto(0), // patched to finally_entry below
                        });
                        let finally_entry_state = *state_num;
                        states[tail_idx].exit = StateExit::Goto(finally_entry_state);
                        // Throws/returns while suspended in the try body (states
                        // protected_start..=tail_state) route into the finally.
                        // The finally's own states (> tail_state) are excluded.
                        let finally_protected_end = tail_state;

                        // Linearize the finally body into states.
                        let nested = finallys.len();
                        linearize_body(
                            fin,
                            states,
                            current,
                            state_num,
                            state_id,
                            next_local_id,
                            sent_id,
                            catches,
                            finallys,
                        );
                        for route in &mut finallys[nested..] {
                            route.depth += 1;
                        }

                        // Flush the finally tail as the completion-check state.
                        // `transform_generator_function` appends the re-raise of a
                        // pending throw/return to this state's body; on the normal
                        // path (no pending) it just falls through to post-finally.
                        let completion_state = *state_num;
                        *state_num += 1;
                        let comp_idx = states.len();
                        states.push(State {
                            num: completion_state,
                            body: std::mem::take(current),
                            exit: StateExit::Goto(0), // patched to post_finally below
                        });
                        let post_finally_state = *state_num;
                        states[comp_idx].exit = StateExit::Goto(post_finally_state);
                        if !suspends {
                            states[tail_idx].exit = StateExit::Goto(post_finally_state);
                        }

                        let seq = next_route_seq(catches, finallys);
                        finallys.push(FinallyRoute {
                            depth: 0,
                            seq,
                            body: fin.clone(),
                            protected_start_state,
                            post_finally_state,
                            linearized: true,
                            finally_entry_state: Some(finally_entry_state),
                            protected_end_state: finally_protected_end,
                            completion_check_state: Some(completion_state),
                            forof_completion: *forof_completion,
                            byte_offset: *try_offset,
                        });
                    } else {
                        // #4374: any other finally is inlined into the
                        // .return()/.throw()/dispatch closures on abrupt
                        // completion (and pushed as-is for the happy path).
                        let seq = next_route_seq(catches, finallys);
                        finallys.push(FinallyRoute {
                            depth: 0,
                            seq,
                            body: fin.clone(),
                            protected_start_state,
                            post_finally_state: post_catch_state,
                            linearized: false,
                            finally_entry_state: None,
                            protected_end_state: post_catch_state,
                            completion_check_state: None,
                            forof_completion: *forof_completion,
                            byte_offset: *try_offset,
                        });
                        for s in fin {
                            current.push(s.clone());
                        }
                    }
                }
            }

            // If-statement containing yield(s) — linearize both branches
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } if body_contains_yield(then_branch)
                || else_branch.as_ref().is_some_and(|e| body_contains_yield(e)) =>
            {
                // Flush pre-if code as its own state
                let pre_state = *state_num;
                *state_num += 1;
                let pre_body = std::mem::take(current);

                let then_state = *state_num;
                // else_state and after_state are fixed below.
                let else_state_placeholder = 0u32; // fixed below

                states.push(State {
                    num: pre_state,
                    body: {
                        let mut b = pre_body;
                        b.push(Stmt::If {
                            condition: condition.clone(),
                            then_branch: vec![
                                Stmt::Expr(Expr::LocalSet(
                                    state_id,
                                    Box::new(Expr::Number(then_state as f64)),
                                )),
                                Stmt::Continue,
                            ],
                            else_branch: Some(vec![
                                Stmt::Expr(Expr::LocalSet(
                                    state_id,
                                    Box::new(Expr::Number(else_state_placeholder as f64)),
                                )),
                                Stmt::Continue,
                            ]),
                        });
                        b
                    },
                    exit: StateExit::Done, // won't be reached (branches above jump)
                });

                // Linearize then-branch
                linearize_body(
                    then_branch,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
                // After then-branch, flush into a goto-after state
                let then_end_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: then_end_state,
                    body: std::mem::take(current),
                    exit: StateExit::Goto(0), // placeholder for after_state
                });

                // Linearize else-branch
                let else_state = *state_num;
                if let Some(else_stmts) = else_branch {
                    linearize_body(
                        else_stmts,
                        states,
                        current,
                        state_num,
                        state_id,
                        next_local_id,
                        sent_id,
                        catches,
                        finallys,
                    );
                }
                let else_end_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: else_end_state,
                    body: std::mem::take(current),
                    exit: StateExit::Goto(0), // placeholder for after_state
                });

                let after_state = *state_num;

                // Fix else_state_placeholder in pre_state
                for state in states.iter_mut() {
                    if state.num == pre_state {
                        fix_placeholder_state(&mut state.body, state_id, else_state);
                    }
                }
                // Fix then_end → after and else_end → after
                for state in states.iter_mut() {
                    if state.num == then_end_state || state.num == else_end_state {
                        if let StateExit::Goto(ref mut target) = state.exit {
                            if *target == 0 {
                                *target = after_state;
                            }
                        }
                    }
                }
            }

            // Let with yield* delegation initializer: `const x = yield* inner()`.
            // Per spec: x receives the value returned by inner when it completes
            // (the `value` field of `{value, done: true}`). Without this arm
            // the catch-all below treated `yield*` like `yield`, sending the
            // iterator object itself as the yielded value and assigning __sent
            // (typically undefined) to x — both wrong.
            Stmt::Let {
                id,
                init:
                    Some(Expr::Yield {
                        value: Some(inner),
                        delegate: true,
                        byte_offset: ys_off,
                    }),
                mutable,
                ty,
                name,
                ..
            } => {
                let del_value_id = emit_yield_star_loop(
                    inner,
                    *ys_off,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );

                // The iterator's final `value` (read once by `emit_yield_star_loop`
                // as spec `IteratorValue`) becomes the value of `yield* expr`.
                current.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: *id,
                    init: Some(Expr::LocalGet(del_value_id)),
                    mutable: *mutable,
                    ty: ty.clone(),
                    name: name.clone(),
                });
            }

            // Let with yield initializer: `const x = yield expr` (two-way yield)
            // After resuming, `x` receives the value passed by the caller via next(val),
            // which is stored in __sent by the next() closure preamble.
            Stmt::Let {
                id,
                init:
                    Some(Expr::Yield {
                        value, byte_offset, ..
                    }),
                mutable,
                ty,
                name,
                ..
            } => {
                let yield_val = value
                    .as_ref()
                    .map(|v| *v.clone())
                    .unwrap_or(Expr::Undefined);
                let this_state = *state_num;
                *state_num += 1;
                states.push(State {
                    num: this_state,
                    body: std::mem::take(current),
                    exit: StateExit::Yield {
                        byte_offset: *byte_offset,
                        value: yield_val,
                        next_state: *state_num,
                        passthrough: None,
                    },
                });
                // Assign __sent (the value from next(val)) to the target local
                current.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: *id,
                    init: Some(Expr::LocalGet(sent_id)),
                    mutable: *mutable,
                    ty: ty.clone(),
                    name: name.clone(),
                });
            }

            // `do { B } while (C)` containing yield(s): desugar to a flagged
            // `while` so the existing While arm splits the embedded yield into
            // resume states (#1824).
            //
            //   __dw_first = true                 (extra local, auto-boxed)
            //   while (__dw_first || C) {
            //     __dw_first = false;
            //     B
            //   }
            //
            // The flag makes the first iteration run unconditionally while
            // keeping `continue` correct (it jumps to the condition; the flag
            // is already false so C is re-checked) and short-circuiting C on
            // the first iteration (matching do-while, where C is not evaluated
            // before the first body run).
            Stmt::DoWhile { body, condition } if body_contains_yield(body) => {
                let first_id = alloc_local(next_local_id);
                current.push(Stmt::Expr(Expr::LocalSet(
                    first_id,
                    Box::new(Expr::Bool(true)),
                )));
                let mut while_body = Vec::with_capacity(body.len() + 1);
                while_body.push(Stmt::Expr(Expr::LocalSet(
                    first_id,
                    Box::new(Expr::Bool(false)),
                )));
                while_body.extend(body.iter().cloned());
                let while_stmt = Stmt::While {
                    condition: Expr::Logical {
                        byte_offset: condition.byte_offset().unwrap_or(0),
                        op: LogicalOp::Or,
                        left: Box::new(Expr::LocalGet(first_id)),
                        right: Box::new(condition.clone()),
                    },
                    body: while_body,
                };
                linearize_body(
                    std::slice::from_ref(&while_stmt),
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // `label: <loop>` containing yield(s): linearize the wrapped loop
            // so the embedded yield is split into resume states (#1824). `break label` / `continue
            // label` that target this loop from its own body level are first
            // rewritten to plain break/continue, which the loop's own
            // linearization then maps to its state targets. A labeled
            // completion that escapes a *nested* loop cannot be rewritten that
            // way — a plain completion there would bind to the nested loop —
            // so it is unwound through a carrier local first (#9199), and the
            // single break/continue sentinel per loop never has to name a
            // distant target.
            Stmt::Labeled { label, body } if body_contains_yield(std::slice::from_ref(&**body)) => {
                let mut inner = (**body).clone();
                match &mut inner {
                    Stmt::For { body, .. }
                    | Stmt::While { body, .. }
                    | Stmt::DoWhile { body, .. } => {
                        super::break_continue::desugar_labeled_escape_across_nested_loops(
                            body,
                            label,
                            next_local_id,
                        );
                        rewrite_labeled_bc_in_stmts(body, label, next_local_id);
                    }
                    // A statically-typed array `for...of` lowers to a runtime
                    // `ArrayIterationPatched` guard whose two branches contain
                    // the iterator-protocol and indexed loops, respectively.
                    // The source label still targets either generated loop,
                    // but wrapping the guard means neither loop sees the label
                    // directly. Rewrite the completions in both loop bodies
                    // before the guard is split into generator states (#9198).
                    Stmt::If {
                        condition: Expr::ArrayIterationPatched,
                        then_branch,
                        else_branch: Some(else_branch),
                    } => {
                        rewrite_labeled_bc_in_lowered_for_of_arm(then_branch, label, next_local_id);
                        rewrite_labeled_bc_in_lowered_for_of_arm(else_branch, label, next_local_id);
                    }
                    // A `for...of` that holds an iterator record lowers to
                    // `try { <setup>; <loop> } finally { <release> }`, so the
                    // source label names the try and the loop is its last
                    // statement. Completing that loop completes the try body,
                    // so `break label` is the loop's own break and `continue
                    // label` its own continue; the finally still runs on the
                    // way out. Rewrite them on that loop, exactly as for a
                    // directly labeled loop (#9199).
                    try_stmt @ Stmt::Try { .. } => {
                        if let Some(body) = super::break_continue::loop_body_mut(try_stmt) {
                            super::break_continue::desugar_labeled_escape_across_nested_loops(
                                body,
                                label,
                                next_local_id,
                            );
                            rewrite_labeled_bc_in_stmts(body, label, next_local_id);
                        }
                    }
                    // A labeled yielding SWITCH: `break label` at case-body
                    // level is the switch's own break — rewrite it to plain
                    // `break` so the yielding-switch desugar below folds it
                    // into the done-flag (#5868).
                    Stmt::Switch { cases, .. } => {
                        for case in cases.iter_mut() {
                            super::break_continue::desugar_labeled_escape_across_nested_loops(
                                &mut case.body,
                                label,
                                next_local_id,
                            );
                            rewrite_labeled_bc_in_stmts(&mut case.body, label, next_local_id);
                        }
                    }
                    _ => {}
                }
                linearize_body(
                    std::slice::from_ref(&inner),
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // `switch` containing yield(s) — in a case body, a case test, or
            // the discriminant: desugar into a match-index + guarded-`if`
            // chain (see `desugar_switch_to_ifs`) and recurse, so the
            // existing `If` linearization splits the yield into resume
            // states (#5868).
            Stmt::Switch {
                discriminant,
                cases,
                byte_offset,
            } if super::hoist_yields::expr_contains_yield(discriminant)
                || cases.iter().any(|c| {
                    body_contains_yield(&c.body)
                        || c.test
                            .as_ref()
                            .is_some_and(super::hoist_yields::expr_contains_yield)
                }) =>
            {
                let desugared = super::break_continue::desugar_switch_to_ifs(
                    discriminant,
                    cases,
                    *byte_offset,
                    next_local_id,
                );
                linearize_body(
                    &desugared,
                    states,
                    current,
                    state_num,
                    state_id,
                    next_local_id,
                    sent_id,
                    catches,
                    finallys,
                );
            }

            // Regular statement (no yield) - accumulate
            other => {
                current.push(other.clone());
            }
        }
    }
}

#[path = "linearize/labeled.rs"]
mod labeled;
use labeled::rewrite_labeled_bc_in_lowered_for_of_arm;
use labeled::rewrite_labeled_bc_in_stmts;
