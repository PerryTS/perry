//! `yield*` of an async generator (ECMA-262 `YieldExpression : yield *`).
//!
//! The delegation is an ordinary loop over the received completion, linearized
//! like user code: every `await` of the protocol is a state, so it suspends,
//! and an error or a return of the inner iterator happens in a state of the
//! enclosing `try`, whose `catch` and `finally` handle it.

use super::*;

const NEXT: f64 = 0.0;
const THROW: f64 = 1.0;
const RETURN: f64 = 2.0;
/// `throw()` reached an iterator without that method, which is being closed.
const CLOSE: f64 = 3.0;
/// The delegation ends the generator: `received` holds the returned value.
const FINISH: f64 = 4.0;

/// One `yield*`, as the step closure sees it.
pub(crate) struct AsyncDelegation {
    /// The state a resumption after a delegated value enters. No other
    /// suspension of the generator ends in it.
    resume_state: u32,
    /// The state after the loop, which finishes a `return()`.
    end_state: u32,
    kind_id: LocalId,
    received_id: LocalId,
    byte_offset: u32,
}

/// Emit the delegation into the state list. Returns the local holding the
/// value of the `yield*` expression, read once from the last inner result.
#[allow(clippy::too_many_arguments)]
pub(super) fn emit(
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
) -> (LocalId, AsyncDelegation) {
    let iter_id = alloc_local(next_local_id);
    let next_id = alloc_local(next_local_id);
    let kind_id = alloc_local(next_local_id);
    let received_id = alloc_local(next_local_id);
    let method_id = alloc_local(next_local_id);
    let result_id = alloc_local(next_local_id);

    let get = |object: LocalId, property: &str| Expr::PropertyGet {
        byte_end: 0,
        byte_offset,
        object: Box::new(Expr::LocalGet(object)),
        property: property.to_string(),
    };
    let set = |id: LocalId, value: Expr| Stmt::Expr(Expr::LocalSet(id, Box::new(value)));
    let set_kind = |kind: f64| set(kind_id, Expr::Number(kind));
    let when = |condition: Expr, then_branch: Vec<Stmt>, else_branch: Option<Vec<Stmt>>| Stmt::If {
        condition,
        then_branch,
        else_branch,
    };
    let kind_is = |kind: f64| is_number(kind_id, kind, byte_offset);
    let no_method = || Expr::Logical {
        byte_offset,
        op: LogicalOp::Or,
        left: Box::new(is(method_id, Expr::Undefined, byte_offset)),
        right: Box::new(is(method_id, Expr::Null, byte_offset)),
    };
    let call_method = |args: Vec<Expr>| {
        let mut call_args = vec![Expr::LocalGet(iter_id)];
        call_args.extend(args);
        let call = Expr::Call {
            byte_end: 0,
            callee: Box::new(get(method_id, "call")),
            args: call_args,
            type_args: vec![],
            byte_offset,
            callee_text: None,
        };
        set(result_id, call)
    };
    let received = || Expr::LocalGet(received_id);
    let no_throw_method = || {
        Stmt::Throw(Expr::TypeErrorNew(
            Box::new(Expr::String(
                "The iterator does not provide a 'throw' method.".to_string(),
            )),
            byte_offset,
        ))
    };

    let on_throw = vec![
        set(method_id, get(iter_id, "throw")),
        when(
            no_method(),
            vec![
                set(method_id, get(iter_id, "return")),
                when(no_method(), vec![no_throw_method()], None),
                set_kind(CLOSE),
                call_method(vec![]),
            ],
            Some(vec![call_method(vec![received()])]),
        ),
    ];
    let on_return = vec![
        set(method_id, get(iter_id, "return")),
        when(
            no_method(),
            vec![set_kind(FINISH), set(result_id, received())],
            Some(vec![call_method(vec![received()])]),
        ),
    ];
    let pull = super::linearize::delegate_next_call(next_id, iter_id, received(), byte_offset);
    let loop_body = vec![
        when(
            kind_is(NEXT),
            vec![set(result_id, pull)],
            Some(vec![when(kind_is(THROW), on_throw, Some(on_return))]),
        ),
        set(
            result_id,
            Expr::Await(Box::new(Expr::LocalGet(result_id)), byte_offset),
        ),
        when(
            kind_is(FINISH),
            vec![set(received_id, Expr::LocalGet(result_id)), Stmt::Break],
            None,
        ),
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: "js_iterator_result_validate".to_string(),
                param_types: vec![Type::Any],
                return_type: Type::Any,
            }),
            args: vec![Expr::LocalGet(result_id)],
            type_args: vec![],
            byte_offset,
            callee_text: None,
        }),
        when(kind_is(CLOSE), vec![no_throw_method()], None),
        when(
            get(result_id, "done"),
            vec![
                when(
                    kind_is(RETURN),
                    vec![set(received_id, get(result_id, "value")), set_kind(FINISH)],
                    None,
                ),
                Stmt::Break,
            ],
            None,
        ),
        set_kind(NEXT),
        // AsyncGeneratorYield(IteratorValue(innerResult)): a delegated promise
        // is yielded as it is, unlike the operand of a plain `yield`.
        Stmt::Expr(Expr::Yield {
            byte_offset,
            value: Some(Box::new(get(result_id, "value"))),
            delegate: false,
        }),
        set(received_id, Expr::LocalGet(sent_id)),
    ];

    current.push(set(
        iter_id,
        Expr::GetAsyncIterator(Box::new(inner.clone())),
    ));
    current.push(set(next_id, get(iter_id, "next")));
    current.push(set_kind(NEXT));
    current.push(set(received_id, Expr::Undefined));
    let first = states.len();
    linearize_body(
        &[Stmt::While {
            condition: Expr::Bool(true),
            body: loop_body,
        }],
        states,
        current,
        state_num,
        state_id,
        next_local_id,
        sent_id,
        catches,
        finallys,
    );
    let resume_state = states[first..]
        .iter()
        .find_map(|state| match state.exit {
            StateExit::Yield { next_state, .. } => Some(next_state),
            _ => None,
        })
        .expect("the delegation loop yields");
    let end_state = *state_num;
    *state_num += 1;
    states.push(State {
        num: end_state,
        body: std::mem::take(current),
        exit: StateExit::Goto(*state_num),
    });

    let value_id = alloc_local(next_local_id);
    current.push(set(value_id, get(result_id, "value")));
    let delegation = AsyncDelegation {
        resume_state,
        end_state,
        kind_id,
        received_id,
        byte_offset,
    };
    (value_id, delegation)
}

impl AsyncDelegation {
    /// `if (state === resume && op && !done) { kind = op; op = next; }`: the
    /// request that resumes the delegation is a completion the loop hands on.
    /// A generator that ended while it read the delegated value keeps the
    /// resume state, and its requests settle as on any ended generator. Codegen
    /// tests `op` as the boolean `next` and `throw` send, so `return`, a
    /// number, has a test of its own.
    pub(super) fn receive(&self, state_id: LocalId, op_id: LocalId, done_id: LocalId) -> Stmt {
        let offset = self.byte_offset;
        let and = |left: Expr, right: Expr| Expr::Logical {
            byte_offset: offset,
            op: LogicalOp::And,
            left: Box::new(left),
            right: Box::new(right),
        };
        let is_completion = Expr::Logical {
            byte_offset: offset,
            op: LogicalOp::Or,
            left: Box::new(is_number(op_id, RETURN, offset)),
            right: Box::new(Expr::LocalGet(op_id)),
        };
        let not_done = Expr::Unary {
            op: UnaryOp::Not,
            operand: Box::new(Expr::LocalGet(done_id)),
        };
        Stmt::If {
            condition: and(
                is_number(state_id, self.resume_state as f64, offset),
                and(is_completion, not_done),
            ),
            then_branch: vec![
                Stmt::Expr(Expr::LocalSet(
                    self.kind_id,
                    Box::new(Expr::Conditional {
                        byte_offset: offset,
                        condition: Box::new(is_number(op_id, RETURN, offset)),
                        then_expr: Box::new(Expr::Number(RETURN)),
                        else_expr: Box::new(Expr::Number(THROW)),
                    }),
                )),
                Stmt::Expr(Expr::LocalSet(op_id, Box::new(Expr::Bool(false)))),
            ],
            else_branch: None,
        }
    }

    /// Leave the generator from the end state with the value `return()` gave.
    pub(super) fn finish_return(
        &self,
        states: &mut [State],
        pending: &[lower::PendingCompletion],
        done_id: LocalId,
        state_id: LocalId,
        finallys: &[FinallyRoute],
        hoisted_ids: &std::collections::HashSet<LocalId>,
    ) {
        let state = states
            .iter_mut()
            .find(|state| state.num == self.end_state)
            .expect("the delegation has an end state");
        state.body.push(Stmt::If {
            condition: is_number(self.kind_id, FINISH, self.byte_offset),
            then_branch: lower::build_return_resume_stmts(
                self.received_id,
                self.end_state,
                pending,
                done_id,
                state_id,
                finallys,
                hoisted_ids,
                self.byte_offset,
            ),
            else_branch: None,
        });
    }
}

fn is(id: LocalId, value: Expr, byte_offset: u32) -> Expr {
    Expr::Compare {
        byte_offset,
        op: CompareOp::Eq,
        left: Box::new(Expr::LocalGet(id)),
        right: Box::new(value),
    }
}

fn is_number(id: LocalId, value: f64, byte_offset: u32) -> Expr {
    is(id, Expr::Number(value), byte_offset)
}
