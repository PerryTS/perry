use super::*;

fn nested_closure_expr(depth: usize) -> Expr {
    let mut expr = Expr::Integer(1);
    for func_id in 0..depth as u32 {
        expr = Expr::Closure {
            type_params: Vec::new(),
            byte_offset: 0,
            func_id,
            params: Vec::new(),
            return_type: Type::Any,
            body: vec![Stmt::Return(Some(expr), 0)],
            captures: Vec::new(),
            mutable_captures: Vec::new(),
            captures_this: false,
            captures_new_target: false,
            construct_only: false,
            enclosing_class: None,
            is_arrow: false,
            is_async: false,
            is_generator: false,
            is_strict: false,
        };
    }
    expr
}

#[test]
fn inline_expr_skips_extremely_deep_closure_trees() {
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut expr = nested_closure_expr(MAX_INLINE_EXPR_RECURSION_DEPTH + 64);
            let mut exact_receiver_facts = ExactReceiverFacts::new();
            let mut next_local_id = 1;

            let hoisted = inline_calls_in_expr(
                &mut expr,
                InlineScope {
                    func_candidates: &HashMap::new(),
                    method_candidates: &HashMap::new(),
                    census: &WriteCensus::unwritten(),
                    preserve_loop_closures: false,
                },
                &mut exact_receiver_facts,
                &mut next_local_id,
            );

            assert!(hoisted.is_empty());
            assert!(exact_receiver_facts.is_empty());
        })
        .unwrap()
        .join()
        .unwrap();
}

/// Deeply nested `if (…) { leaf } else { <next level> }` chain — the
/// #6593 shape. Unlike the linear closure fixture above, every level
/// makes MULTIPLE guarded descents (condition expr, then-branch stmts,
/// else-branch stmts), which is exactly what made the pi bundle
/// unbounded twice over:
///  1. `inline_calls_in_stmts` had no guard at all, so the
///     stmts→stmts else-chain recursed once per level; and
///  2. even with the stmts guard, the eager
///     `then_some(InlineExprRecursionGuard)` refunded a depth unit on
///     every bail, so the condition's bail at cap let the else-branch
///     descend one level deeper — forever.
fn nested_if_else_chain(depth: usize) -> Vec<Stmt> {
    let mut stmts = vec![Stmt::Expr(Expr::Integer(0))];
    for _ in 0..depth {
        stmts = vec![Stmt::If {
            condition: Expr::Integer(1),
            then_branch: vec![Stmt::Expr(Expr::Integer(2))],
            else_branch: Some(stmts),
        }];
    }
    stmts
}

/// `function keep(e) { return e; }` with an untyped (non-primitive)
/// parameter: a local argument keeps its parameter-binding boundary, so
/// inlining `keep(x)` yields the setup `let e = x`.
fn keep_candidate() -> HashMap<FuncId, Function> {
    let param = perry_hir::Param {
        byte_offset: 0,
        id: 100,
        name: "e".to_string(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    };
    let keep = Function {
        byte_offset: 0,
        id: 7,
        name: "keep".to_string(),
        type_params: Vec::new(),
        params: vec![param],
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(Expr::LocalGet(100)), 0)],
        is_async: false,
        is_generator: false,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
        is_strict: false,
    };
    HashMap::from([(7, keep)])
}

fn call(callee: Expr, args: Vec<Expr>) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(callee),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }
}

fn inline_in(expr: &mut Expr, candidates: &HashMap<FuncId, Function>) -> Vec<Stmt> {
    let mut next_local_id = 1000;
    inline_calls_in_expr(
        expr,
        InlineScope {
            func_candidates: candidates,
            method_candidates: &HashMap::new(),
            census: &WriteCensus::unwritten(),
            preserve_loop_closures: false,
        },
        &mut ExactReceiverFacts::new(),
        &mut next_local_id,
    )
}

/// TypeScript's conditional-expression parser (prettier's typescript
/// plugin): `make(..., x = parseExpected(colon), present(x) ? ... : ...)`.
/// The setup of an inlined later argument is spliced in front of the
/// statement, so it must not move ahead of an earlier argument's store to
/// the local it reads.
#[test]
fn a_later_argument_setup_never_moves_ahead_of_an_earlier_store() {
    let candidates = keep_candidate();
    // opaque(x = 1, keep(x))
    let mut expr = call(
        Expr::FuncRef(99),
        vec![
            Expr::LocalSet(1, Box::new(Expr::Integer(1))),
            call(Expr::FuncRef(7), vec![Expr::LocalGet(1)]),
        ],
    );
    let setup = inline_in(&mut expr, &candidates);
    assert!(
        setup.iter().all(|stmt| !matches!(
            stmt,
            Stmt::Let {
                init: Some(Expr::LocalGet(1)),
                ..
            }
        )),
        "x is read in front of the statement, before `x = 1` stores it: {setup:?}"
    );
    // The same inside a comma sequence and a binary operand.
    for mut expr in [
        Expr::Sequence(vec![
            Expr::LocalSet(1, Box::new(Expr::Integer(1))),
            call(Expr::FuncRef(7), vec![Expr::LocalGet(1)]),
        ]),
        Expr::Binary {
            byte_offset: 0,
            op: perry_hir::BinaryOp::Add,
            left: Box::new(Expr::LocalSet(1, Box::new(Expr::Integer(1)))),
            right: Box::new(call(Expr::FuncRef(7), vec![Expr::LocalGet(1)])),
        },
    ] {
        let setup = inline_in(&mut expr, &candidates);
        assert!(
            setup.iter().all(|stmt| !matches!(
                stmt,
                Stmt::Let {
                    init: Some(Expr::LocalGet(1)),
                    ..
                }
            )),
            "x is read before its store: {setup:?}"
        );
    }
}

/// The guard does not cost the inlining where the move is unobservable:
/// earlier operands that only read, and a setup that only reads.
#[test]
fn a_later_argument_setup_still_inlines_after_reads() {
    let candidates = keep_candidate();
    // opaque(y, 2, keep(x))
    let mut expr = call(
        Expr::FuncRef(99),
        vec![
            Expr::LocalGet(2),
            Expr::Integer(2),
            call(Expr::FuncRef(7), vec![Expr::LocalGet(1)]),
        ],
    );
    let setup = inline_in(&mut expr, &candidates);
    assert!(
        matches!(
            setup.as_slice(),
            [Stmt::Let {
                init: Some(Expr::LocalGet(1)),
                ..
            }]
        ),
        "keep(x) should still inline: {setup:?}"
    );
    let (Expr::Call { args, .. } | Expr::RegionCall { args, .. }) = &expr else {
        panic!("the outer call stays a call")
    };
    assert!(matches!(args[2], Expr::LocalGet(_)), "{:?}", args[2]);
}

#[test]
fn inline_stmts_skips_extremely_deep_branching_stmt_trees() {
    // Deep enough that one stack frame per level overflows the 32MB
    // test stack if either the stmts-entry guard is missing or the
    // guard's bail path refunds budget (both variants crashed here
    // before the #6593 fix); shallow enough that the fixture's own
    // recursive drop glue stays far from the limit.
    const DEPTH: usize = MAX_INLINE_EXPR_RECURSION_DEPTH * 200;
    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            let mut stmts = nested_if_else_chain(DEPTH);
            let mut exact_receiver_facts = ExactReceiverFacts::new();
            let mut next_local_id = 1;

            inline_calls_in_stmts(
                &mut stmts,
                InlineScope {
                    func_candidates: &HashMap::new(),
                    method_candidates: &HashMap::new(),
                    census: &WriteCensus::unwritten(),
                    preserve_loop_closures: false,
                },
                &mut exact_receiver_facts,
                &mut next_local_id,
            );

            assert_eq!(stmts.len(), 1);
            assert!(exact_receiver_facts.is_empty());
        })
        .unwrap()
        .join()
        .unwrap();
}
