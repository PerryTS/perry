//! Unit tests of the per-iteration bindings of a function that suspends.

use super::*;

#[test]
fn loop_local_used_after_await_stays_hoisted() {
    let id = 1;
    let body = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id,
                name: "value".into(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::String("x".into())),
            },
            Stmt::Expr(Expr::Await(Box::new(Expr::Integer(0)), 0)),
            Stmt::Expr(Expr::LocalGet(id)),
        ],
    }];

    assert!(!collect_per_iteration_ids(&body, &HashSet::new()).contains(&id));
}

#[test]
fn for_loop_local_used_after_await_stays_hoisted() {
    let id = 1;
    let body = vec![Stmt::For {
        init: None,
        condition: Some(Expr::Bool(true)),
        update: None,
        body: vec![
            Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id,
                name: "value".into(),
                ty: Type::Any,
                mutable: false,
                init: Some(Expr::String("x".into())),
            },
            Stmt::Expr(Expr::Await(Box::new(Expr::Integer(0)), 0)),
            Stmt::Expr(Expr::LocalGet(id)),
        ],
    }];

    assert!(!collect_per_iteration_ids(&body, &HashSet::new()).contains(&id));
}

#[test]
fn a_labelled_loop_head_keeps_one_binding_per_iteration() {
    let id = 1;
    let body = vec![Stmt::Labeled {
        label: "outer".into(),
        body: Box::new(Stmt::For {
            init: Some(Box::new(Stmt::Let {
                lexical: false,
                byte_offset: 0,
                id,
                name: "i".into(),
                ty: Type::Any,
                mutable: true,
                init: Some(Expr::Integer(0)),
            })),
            condition: Some(Expr::LocalGet(id)),
            update: None,
            body: Vec::new(),
        }),
    }];

    assert!(collect_per_iteration_ids(&body, &HashSet::new()).contains(&id));
}

/// `catch (e) { <closure reading e>; <between> }` with `body` as the try
/// body, inside a loop when `in_loop`; the clause after the rewrite.
fn rewritten_catch(in_loop: bool, body: Vec<Stmt>, labeled: bool) -> perry_hir::CatchClause {
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 900,
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(Expr::LocalGet(1)), 0)],
        captures: vec![1],
        mutable_captures: Vec::new(),
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_strict: false,
        is_async: false,
        is_generator: false,
    };
    let mut stmt = Stmt::Try {
        byte_offset: 0,
        body,
        catch: Some(perry_hir::CatchClause {
            param: Some((1, "e".into())),
            body: vec![Stmt::Expr(closure)],
        }),
        finally: None,
        forof_completion: None,
    };
    if labeled {
        stmt = Stmt::Labeled {
            label: "l".into(),
            body: Box::new(stmt),
        };
    }
    let mut stmts = if in_loop {
        vec![Stmt::While {
            condition: Expr::Bool(true),
            body: vec![stmt],
        }]
    } else {
        vec![stmt]
    };
    let mut next = 10;
    bind_catch_params_per_entry(&mut stmts, &mut next);
    let mut stmt = stmts.remove(0);
    if let Stmt::While { mut body, .. } = stmt {
        stmt = body.remove(0);
    }
    if let Stmt::Labeled { body, .. } = stmt {
        stmt = *body;
    }
    let Stmt::Try {
        catch: Some(clause),
        ..
    } = stmt
    else {
        unreachable!("the try stays a try");
    };
    clause
}

#[test]
fn captured_catch_param_of_a_split_try_is_a_let_per_entry() {
    let suspend = || vec![Stmt::Expr(Expr::Await(Box::new(Expr::Integer(0)), 0))];
    for labeled in [false, true] {
        let clause = rewritten_catch(true, suspend(), labeled);
        assert_eq!(clause.param.as_ref().map(|(id, _)| *id), Some(10));
        assert!(
            matches!(
                clause.body.first(),
                Some(Stmt::Let {
                    id: 1,
                    init: Some(Expr::LocalGet(10)),
                    ..
                })
            ),
            "{:?}",
            clause.body
        );
    }
    // One entry per activation, or no state split: nothing to do.
    for clause in [
        rewritten_catch(false, suspend(), false),
        rewritten_catch(true, Vec::new(), false),
    ] {
        assert_eq!(clause.param.as_ref().map(|(id, _)| *id), Some(1));
        assert_eq!(clause.body.len(), 1);
    }
}

const X: LocalId = 2;

fn read_x() -> Expr {
    Expr::LocalGet(X)
}

fn guard_x() -> Expr {
    Expr::ClassIsFirstEvaluation {
        value: Box::new(Expr::LocalGet(X)),
        template: "C".into(),
    }
}

/// A loop body that declares `x` after a closure (`closure_body`) uses it:
/// `prealloc` allocates its box first, and `between` runs after the closure
/// and before the declaration. Returns the loop's statements after the cell
/// rewrite.
fn forward_cell_loop(prealloc: Stmt, closure_body: Vec<Stmt>, between: Vec<Stmt>) -> Vec<Stmt> {
    forward_cell_loop_in(prealloc, closure_body, between, false)
}

fn closure_over(id: LocalId, body: Vec<Stmt>) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 900,
        params: Vec::new(),
        return_type: Type::Any,
        body,
        captures: vec![id],
        mutable_captures: vec![id],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_strict: false,
        is_async: false,
        is_generator: false,
    }
}

/// [`forward_cell_loop`], optionally with everything after the closure
/// wrapped in a `try` the way `using` wraps the rest of its scope: the
/// declaration is then in a list of its own, nested under the prealloc's.
fn forward_cell_loop_in(
    prealloc: Stmt,
    closure_body: Vec<Stmt>,
    between: Vec<Stmt>,
    rest_in_try: bool,
) -> Vec<Stmt> {
    let (x, read) = (X, 3);
    let closure = closure_over(x, closure_body);
    let mut loop_body = vec![
        prealloc,
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: read,
            name: "read".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(closure),
        },
    ];
    let mut rest = between;
    rest.extend([
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: x,
            name: "x".into(),
            ty: Type::Any,
            mutable: false,
            init: Some(Expr::Integer(1)),
        },
        Stmt::Expr(Expr::Await(Box::new(Expr::Integer(0)), 0)),
    ]);
    if rest_in_try {
        loop_body.push(Stmt::Try {
            byte_offset: 0,
            body: rest,
            catch: None,
            finally: Some(vec![Stmt::Expr(Expr::Undefined)]),
            forof_completion: None,
        });
    } else {
        loop_body.extend(rest);
    }
    let mut body = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: loop_body,
    }];
    rewrite_written_captures_to_cells(&mut body, &HashSet::from([x]), &mut 1000);
    let Stmt::While { body, .. } = body.remove(0) else {
        unreachable!("the loop stays a loop");
    };
    body
}

fn closure_body(stmts: &[Stmt]) -> &[Stmt] {
    let Some(Stmt::Let {
        init: Some(Expr::Closure { body, .. }),
        ..
    }) = stmts.iter().find(|s| matches!(s, Stmt::Let { id: 3, .. }))
    else {
        panic!("the closure declaration is gone: {stmts:?}");
    };
    body
}

fn closure_return(stmts: &[Stmt]) -> &Expr {
    let [Stmt::Return(Some(read), _)] = closure_body(stmts) else {
        panic!("the closure body changed shape: {:?}", closure_body(stmts));
    };
    read
}

fn reads_closure(read: Expr) -> Vec<Stmt> {
    vec![Stmt::Return(Some(read), 0)]
}

fn writes_closure(write: Expr) -> Vec<Stmt> {
    vec![Stmt::Expr(write)]
}

/// The statements of the loop body that store into slot `slot` of cell `X`.
fn count_slot_stores(stmts: &[Stmt], slot: i64) -> usize {
    format!("{stmts:?}")
        .matches(&format!(
            "IndexSet {{ object: LocalGet({X}), index: Integer({slot}), value:"
        ))
        .count()
}

// A forward-captured binding whose box was allocated in the dead zone
// keeps its dead zone in the cell: born `[undefined, false]`, set by the
// declaration, read through the flag.
#[test]
fn dead_zone_binding_keeps_its_dead_zone_in_the_cell() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateTdzBoxes(vec![2]),
        reads_closure(read_x()),
        vec![],
    );
    assert!(
        !stmts
            .iter()
            .any(|s| matches!(s, Stmt::PreallocateTdzBoxes(_))),
        "{stmts:?}"
    );
    let Stmt::Let {
        id: 2,
        init: Some(Expr::Array(slots, _)),
        ..
    } = &stmts[0]
    else {
        panic!("the cell is not created where the box was: {stmts:?}");
    };
    assert!(
        matches!(slots.as_slice(), [Expr::Undefined, Expr::Bool(false)]),
        "{slots:?}"
    );
    let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = closure_return(&stmts)
    else {
        panic!("the read is not checked: {:?}", closure_return(&stmts));
    };
    assert!(
        matches!(condition.as_ref(), Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::Integer(1)))
    );
    assert!(
        matches!(then_expr.as_ref(), Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::Integer(0)))
    );
    assert!(format!("{else_expr:?}").contains(perry_hir::tdz_check::TDZ_THROW));
    // the declaration stores the value, then marks the cell initialized
    let decl = stmts
        .iter()
        .find_map(|s| match s {
            Stmt::Expr(Expr::Sequence(parts)) => Some(parts),
            _ => None,
        })
        .expect("the declaration is a store into the cell");
    assert!(
        matches!(
            decl.as_slice(),
            [
                Expr::IndexSet { .. },
                Expr::IndexSet { value, .. },
            ] if matches!(value.as_ref(), Expr::Bool(true))
        ),
        "{decl:?}"
    );
}

// `using` wraps the statements after its resource in a `try`, which puts a
// later declaration in a list of its own while the box is preallocated at
// the scope's entry: the declaration still fills the cell that exists
// before the closure, rather than building a second one the closure never
// sees.
#[test]
fn declaration_inside_a_try_wrapper_fills_the_cell_created_at_the_prealloc() {
    let stmts = forward_cell_loop_in(
        Stmt::PreallocateTdzBoxes(vec![X]),
        reads_closure(read_x()),
        vec![],
        true,
    );
    assert!(
        !stmts
            .iter()
            .any(|s| matches!(s, Stmt::PreallocateTdzBoxes(_))),
        "{stmts:?}"
    );
    let Stmt::Let {
        id: X,
        init: Some(Expr::Array(slots, _)),
        ..
    } = &stmts[0]
    else {
        panic!("the cell is not created where the box was: {stmts:?}");
    };
    assert!(
        matches!(slots.as_slice(), [Expr::Undefined, Expr::Bool(false)]),
        "{slots:?}"
    );
    let Some(Stmt::Try { body, .. }) = stmts.iter().find(|s| matches!(s, Stmt::Try { .. })) else {
        panic!("the wrapper is gone: {stmts:?}");
    };
    assert!(
        !body.iter().any(|s| matches!(s, Stmt::Let { id: X, .. })),
        "the declaration must not build another cell: {body:?}"
    );
    let Some(Stmt::Expr(Expr::Sequence(decl))) = body.first() else {
        panic!("the declaration is not a store into the cell: {body:?}");
    };
    assert!(
        matches!(
            decl.as_slice(),
            [Expr::IndexSet { .. }, Expr::IndexSet { value, .. }]
                if matches!(value.as_ref(), Expr::Bool(true))
        ),
        "{decl:?}"
    );
    assert!(
        matches!(closure_return(&stmts), Expr::Conditional { .. }),
        "the read stays checked against the dead zone: {:?}",
        closure_return(&stmts)
    );
}

// A box that was never in a dead zone has nothing to keep: a one-slot
// cell and plain reads.
#[test]
fn plain_forward_binding_stays_a_one_slot_cell() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateBoxes(vec![2]),
        reads_closure(read_x()),
        vec![],
    );
    let Stmt::Let {
        id: 2,
        init: Some(Expr::Array(slots, _)),
        ..
    } = &stmts[0]
    else {
        panic!("the cell is not created where the box was: {stmts:?}");
    };
    assert!(matches!(slots.as_slice(), [Expr::Undefined]), "{slots:?}");
    assert!(
        matches!(
            closure_return(&stmts),
            Expr::IndexGet { .. } | Expr::RegionOut { .. }
        ),
        "{:?}",
        closure_return(&stmts)
    );
}

// The first-evaluation guard is an internal read: in the dead zone it
// sees `undefined`, it does not throw.
#[test]
fn first_evaluation_guard_reads_the_dead_zone_cell_unchecked() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateTdzBoxes(vec![2]),
        reads_closure(guard_x()),
        vec![],
    );
    let Expr::ClassIsFirstEvaluation { value, .. } = closure_return(&stmts) else {
        panic!("{:?}", closure_return(&stmts));
    };
    assert!(
        matches!(value.as_ref(), Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::Integer(0))),
        "{value:?}"
    );
}

fn is_cell_value_read(e: &Expr) -> bool {
    matches!(
        e,
        Expr::IndexGet { object, index , .. } | Expr::RegionOut { object, index, .. }
            if matches!(object.as_ref(), Expr::LocalGet(X))
                && matches!(index.as_ref(), Expr::Integer(0))
    )
}

// A write of a dead-zone cell evaluates its value, then checks the flag
// and throws without leaving the value behind; only the declaration's
// store sets the flag.
#[test]
fn dead_zone_write_is_checked_and_only_the_declaration_initializes() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateTdzBoxes(vec![X]),
        writes_closure(Expr::LocalSet(X, Box::new(Expr::Integer(9)))),
        vec![],
    );
    let [Stmt::Expr(Expr::Sequence(write))] = closure_body(&stmts) else {
        panic!(
            "the write is not staged and checked: {:?}",
            closure_body(&stmts)
        );
    };
    let [
        Expr::IndexSet { value, .. },
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        },
    ] = write.as_slice()
    else {
        panic!("{write:?}");
    };
    assert!(matches!(value.as_ref(), Expr::Integer(9)), "{value:?}");
    assert!(
        matches!(condition.as_ref(), Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::Integer(1)))
    );
    assert!(is_cell_value_read(then_expr), "{then_expr:?}");
    let Expr::Sequence(throwing) = else_expr.as_ref() else {
        panic!("{else_expr:?}");
    };
    assert!(
        matches!(
            throwing.as_slice(),
            [Expr::IndexSet { value, .. }, _] if matches!(value.as_ref(), Expr::Undefined)
        ),
        "the failed write must not leave its value: {throwing:?}"
    );
    assert!(format!("{throwing:?}").contains(perry_hir::tdz_check::TDZ_THROW));
    // the declaration alone raises the flag
    assert_eq!(count_slot_stores(&stmts, 1), 1, "{stmts:?}");
}

// A class that captures `x` too makes it an array ahead of this pass, so
// the checked store is `x[0] = check_then(x, 9)`. No check may keep an
// operand that is no binding.
#[test]
fn a_checked_store_into_a_class_captured_binding_loses_the_check() {
    let check = perry_hir::tdz_check::check_then(X, "x", Expr::Integer(9), 0);
    let store = Expr::IndexSet {
        object: Box::new(Expr::LocalGet(X)),
        index: Box::new(Expr::Integer(0)),
        value: Box::new(check),
        element_offset: 0,
        byte_offset: 0,
        byte_end: 0,
    };
    for prealloc in [
        Stmt::PreallocateTdzBoxes(vec![X]),
        Stmt::PreallocateBoxes(vec![X]),
    ] {
        let tdz = matches!(prealloc, Stmt::PreallocateTdzBoxes(_));
        let stmts = forward_cell_loop(prealloc, writes_closure(store.clone()), vec![]);
        let [Stmt::Expr(Expr::IndexSet { object, value, .. })] = closure_body(&stmts) else {
            panic!("{:?}", closure_body(&stmts));
        };
        assert!(matches!(value.as_ref(), Expr::Integer(9)), "{value:?}");
        // The array is read through the cell's flag.
        match object.as_ref() {
            Expr::Conditional { then_expr, .. } if tdz => {
                assert!(is_cell_value_read(then_expr), "{then_expr:?}")
            }
            object => assert!(!tdz && is_cell_value_read(object), "{object:?}"),
        }
    }
}

// A check that stands alone tests the cell's flag.
#[test]
fn a_lone_check_of_a_dead_zone_cell_tests_its_flag() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateTdzBoxes(vec![X]),
        writes_closure(perry_hir::tdz_check::check(X, "x", 0)),
        vec![],
    );
    let [
        Stmt::Expr(Expr::Conditional {
            then_expr,
            else_expr,
            ..
        }),
    ] = closure_body(&stmts)
    else {
        panic!("{:?}", closure_body(&stmts));
    };
    assert!(matches!(then_expr.as_ref(), Expr::Undefined));
    assert!(format!("{else_expr:?}").contains(perry_hir::tdz_check::TDZ_THROW));
}

// `x++` reads `x` first, so it throws in the dead zone before it changes
// anything.
#[test]
fn dead_zone_update_is_checked_before_it_changes_the_cell() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateTdzBoxes(vec![X]),
        writes_closure(Expr::Update {
            id: X,
            op: UpdateOp::Increment,
            prefix: false,
        }),
        vec![],
    );
    let [Stmt::Expr(Expr::Sequence(update))] = closure_body(&stmts) else {
        panic!("the update is not checked: {:?}", closure_body(&stmts));
    };
    let [
        Expr::Conditional { else_expr, .. },
        Expr::IndexUpdate { .. },
    ] = update.as_slice()
    else {
        panic!("{update:?}");
    };
    assert!(format!("{else_expr:?}").contains(perry_hir::tdz_check::TDZ_THROW));
    assert_eq!(count_slot_stores(&stmts, 1), 1, "{stmts:?}");
}

// A cell that replaced a plain box has no dead zone: its writes and
// updates stay bare element accesses.
#[test]
fn plain_forward_binding_writes_stay_unchecked() {
    let stmts = forward_cell_loop(
        Stmt::PreallocateBoxes(vec![X]),
        vec![
            Stmt::Expr(Expr::LocalSet(X, Box::new(Expr::Integer(9)))),
            Stmt::Expr(Expr::Update {
                id: X,
                op: UpdateOp::Increment,
                prefix: false,
            }),
        ],
        vec![],
    );
    assert!(
        matches!(
            closure_body(&stmts),
            [
                Stmt::Expr(Expr::IndexSet { .. }),
                Stmt::Expr(Expr::IndexUpdate { .. })
            ]
        ),
        "{:?}",
        closure_body(&stmts)
    );
}

fn class_new(args: Vec<Expr>, cap_args_appended: u32) -> Expr {
    Expr::New {
        byte_end: 0,
        class_name: "Holder".into(),
        args,
        type_args: Vec::new(),
        byte_offset: 0,
        cap_args_appended,
    }
}

// The class-capture snapshots and the capture forwards of `new C()` are
// Perry's own reads: a class declared before a dead-zone binding it
// captures snapshots it while it is still `undefined`, so they read the
// value slot and do not throw. User arguments are the program's reads.
#[test]
fn class_capture_operands_read_the_dead_zone_cell_unchecked() {
    let between = vec![
        Stmt::Expr(Expr::RegisterClassCaptures {
            class_name: "Holder".into(),
            captures: vec![read_x()],
        }),
        Stmt::Expr(Expr::RefreshClassExprCaptures {
            byte_offset: 0,
            class_value: Box::new(Expr::Undefined),
            captures: vec![read_x()],
            template: "Holder".into(),
            env_class: None,
        }),
        Stmt::Expr(Expr::ClassExprFresh {
            template: "Holder".into(),
            evaluation_owner: None,
            named_statics: Vec::new(),
            computed_keys: Vec::new(),
            computed_statics: Vec::new(),
            static_init_order: Vec::new(),
            captured_args: vec![read_x()],
            shared_first_evaluation: None,
            evaluated_parent: None,
            definition_steps: Vec::new(),
        }),
        Stmt::Expr(class_new(vec![read_x(), read_x()], 1)),
    ];
    let stmts = forward_cell_loop(
        Stmt::PreallocateTdzBoxes(vec![X]),
        reads_closure(read_x()),
        between,
    );
    let mut seen = 0;
    for s in &stmts {
        let Stmt::Expr(e) = s else { continue };
        match e {
            Expr::RegisterClassCaptures { captures, .. }
            | Expr::RefreshClassExprCaptures { captures, .. }
            | Expr::ClassExprFresh {
                captured_args: captures,
                ..
            } => {
                assert!(
                    matches!(captures.as_slice(), [c] if is_cell_value_read(c)),
                    "{e:?}"
                );
                seen += 1;
            }
            Expr::New { args, .. } => {
                let [user, forwarded] = args.as_slice() else {
                    panic!("{e:?}");
                };
                assert!(
                    matches!(user, Expr::Conditional { .. }),
                    "the program's own argument is a checked read: {user:?}"
                );
                assert!(is_cell_value_read(forwarded), "{forwarded:?}");
                seen += 1;
            }
            _ => {}
        }
    }
    assert_eq!(seen, 4, "{stmts:?}");
}

/// `while (true) { let x = <init>; <closure>; await 0; x }` after the
/// passes in the order `lower` runs them.
fn written_loop(init: Expr, closure_body: Vec<Stmt>) -> String {
    let mut body = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: vec![
            Stmt::Let {
                lexical: true,
                byte_offset: 0,
                id: X,
                name: "x".into(),
                ty: Type::Array(Box::new(Type::Any)),
                mutable: true,
                init: Some(init),
            },
            Stmt::Expr(closure_over(X, closure_body)),
            Stmt::Expr(Expr::Yield {
                value: None,
                delegate: false,
                byte_offset: 0,
            }),
            Stmt::Expr(Expr::LocalGet(X)),
        ],
    }];
    let mut next = 1000;
    let cells = collect_written_suspended_loop_captures(&body, &HashSet::new());
    rewrite_written_captures_to_cells(&mut body, &cells, &mut next);
    let kept = collect_per_iteration_ids(&body, &HashSet::new());
    snapshot_suspended_loop_captures(&mut body, &mut next, &kept, &HashSet::new());
    format!("{body:?}")
}

fn push_x() -> Stmt {
    Stmt::Expr(Expr::ArrayPush {
        array_id: X,
        value: Box::new(Expr::Integer(1)),
        field_writeback: None,
    })
}

/// `while (true) { let x = yield; () => x++ }`: nothing follows the closure,
/// but the initializer puts `x` in the box of the activation.
#[test]
fn a_written_binding_with_a_suspending_initializer_is_a_cell() {
    let suspended = Expr::Yield {
        value: None,
        delegate: false,
        byte_offset: 0,
    };
    let write = Stmt::Expr(Expr::Update {
        id: X,
        op: perry_hir::UpdateOp::Increment,
        prefix: false,
    });
    let body = vec![Stmt::While {
        condition: Expr::Bool(true),
        body: vec![
            Stmt::Let {
                lexical: true,
                byte_offset: 0,
                id: X,
                name: "x".into(),
                ty: Type::Any,
                mutable: true,
                init: Some(suspended),
            },
            Stmt::Expr(closure_over(X, vec![write])),
        ],
    }];
    let cells = |outer: &[LocalId]| {
        let outer = outer.iter().copied().collect();
        assert!(collect_per_iteration_ids(&body, &outer).is_empty());
        collect_written_suspended_loop_captures(&body, &outer)
    };
    assert_eq!(cells(&[]), HashSet::from([X]));
    // `var x` that redeclares a parameter.
    assert!(cells(&[X]).is_empty());
}

/// `while (true) { yield; switch (..) { case 0: const x = 1; default: x } }`:
/// no suspend stands between the dead zone and the read, but the next
/// iteration reads `x` without its declaration.
#[test]
fn a_dead_zone_that_another_branch_reads_restarts_in_a_loop_that_suspends() {
    let declare = || Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id: X,
        name: "x".into(),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::Integer(1)),
    };
    let suspend = || {
        Stmt::Expr(Expr::Yield {
            value: None,
            delegate: false,
            byte_offset: 0,
        })
    };
    let cells = |body: Vec<Stmt>| {
        let body = vec![Stmt::While {
            condition: Expr::Bool(true),
            body,
        }];
        collect_written_suspended_loop_captures(&body, &HashSet::new())
    };
    let branches = || Stmt::If {
        condition: Expr::GlobalGet(0),
        then_branch: vec![declare()],
        else_branch: Some(vec![Stmt::Expr(read_x())]),
    };
    let seed = || Stmt::PreallocateTdzBoxes(vec![X]);
    assert_eq!(
        cells(vec![suspend(), seed(), branches()]),
        HashSet::from([X])
    );
    // The box of a loop in one state is made by each iteration.
    assert!(cells(vec![seed(), branches()]).is_empty());
    // So is the box of a declaration that dominates its reads.
    assert!(cells(vec![suspend(), seed(), declare(), Stmt::Expr(read_x())]).is_empty());
}

#[test]
fn a_closure_that_only_pushes_gets_a_copy_of_the_binding() {
    let text = written_loop(Expr::Array(Vec::new(), None), vec![push_x()]);
    assert!(text.contains("init: Some(LocalGet(2))"), "{text}");
    assert!(text.contains("ArrayPush { array_id: 1000"), "{text}");
    assert!(text.contains("mutable_captures: [1000]"), "{text}");
}

#[test]
fn a_pushed_and_assigned_binding_is_a_cell() {
    let assign = Stmt::Expr(Expr::LocalSet(X, Box::new(Expr::Null)));
    let text = written_loop(Expr::Array(Vec::new(), None), vec![push_x(), assign]);
    assert!(!text.contains("ArrayPush"), "{text}");
    assert!(text.contains("property: \"push\""), "{text}");
    assert!(
        text.contains("captures: [1000], mutable_captures: []"),
        "{text}"
    );
}

#[test]
fn a_cell_with_a_suspended_initializer_is_made_after_the_resume() {
    let assign = Stmt::Expr(Expr::LocalSet(X, Box::new(Expr::Null)));
    let resume = Expr::Yield {
        value: None,
        delegate: false,
        byte_offset: 0,
    };
    let text = written_loop(resume, vec![assign]);
    assert!(
        text.contains("id: 1000, name: \"__resumed_1000\""),
        "{text}"
    );
    assert!(
        text.contains("init: Some(Array([LocalGet(1000)], None))"),
        "{text}"
    );
}

#[test]
fn copies_of_a_declaration_in_one_loop_are_block_scoped_and_a_var_is_not() {
    let x = || Stmt::Let {
        lexical: true,
        byte_offset: 0,
        id: X,
        name: "x".into(),
        ty: Type::Any,
        mutable: false,
        init: Some(Expr::Integer(1)),
    };
    let branch = |tail| Stmt::If {
        condition: Expr::Bool(true),
        then_branch: vec![x(), Stmt::Expr(Expr::LocalGet(X)), tail],
        else_branch: None,
    };
    let copies = Stmt::While {
        condition: Expr::Bool(true),
        body: vec![branch(Stmt::Continue), branch(Stmt::Break)],
    };
    assert!(loop_scoped_ids(std::slice::from_ref(&copies), &HashSet::new()).contains(&X));
    assert!(loop_scoped_ids(&[x(), copies], &HashSet::new()).is_empty());
}
