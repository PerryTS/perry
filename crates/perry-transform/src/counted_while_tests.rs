//! Both rules on hand-built HIR, each near miss, and the off switches (each
//! switch reruns the test it guards in a child process, where it must fail).
use super::*;
use perry_hir::types::Type;

const S: LocalId = 1;
const I: LocalId = 2;
const A: LocalId = 3;

fn get(id: LocalId) -> Box<Expr> {
    Box::new(Expr::LocalGet(id))
}

fn bin(op: BinaryOp, left: Box<Expr>, right: Expr) -> Expr {
    Expr::Binary {
        op,
        left,
        right: Box::new(right),
        byte_offset: 0,
    }
}

fn decl(id: LocalId, init: Expr) -> Stmt {
    Stmt::Let {
        id,
        name: format!("v{id}"),
        ty: Type::Any,
        mutable: true,
        init: Some(init),
        byte_offset: 0,
        lexical: true,
    }
}

fn set(id: LocalId, value: Expr) -> Stmt {
    Stmt::Expr(Expr::LocalSet(id, Box::new(value)))
}

fn add_element() -> Stmt {
    set(S, bin(BinaryOp::Add, get(S), Expr::LocalGet(I)))
}

fn step() -> Stmt {
    set(I, bin(BinaryOp::Add, get(I), Expr::Integer(1)))
}

fn counted(body: Vec<Stmt>) -> Stmt {
    Stmt::While {
        condition: Expr::Compare {
            op: CompareOp::Lt,
            left: get(I),
            right: get(A),
            byte_offset: 0,
        },
        body,
    }
}

fn function(body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "f".into(),
        type_params: vec![],
        params: vec![],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: vec![],
        decorators: vec![],
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn rewritten(f: Function) -> String {
    let mut module = Module::new("m");
    module.functions.push(f);
    run(&mut module);
    format!("{:?}", module.functions[0].body)
}

/// `run` leaves `body` as it is.
fn unchanged(body: Vec<Stmt>, why: &str) {
    let before = format!("{body:?}");
    assert_eq!(before, rewritten(function(body)), "{why}");
}

fn sum(body: Vec<Stmt>, after: Vec<Stmt>) -> Vec<Stmt> {
    let mut all = vec![
        decl(I, Expr::Integer(0)),
        decl(S, Expr::Integer(0)),
        counted(body),
    ];
    all.extend(after);
    all.push(Stmt::Return(Some(Expr::LocalGet(S)), 0));
    all
}

#[test]
fn a_counted_while_is_a_for_with_its_counter() {
    let Stmt::While { condition, .. } = counted(vec![]) else {
        unreachable!()
    };
    let Stmt::Expr(update) = step() else {
        unreachable!()
    };
    let expected = vec![
        decl(S, Expr::Integer(0)),
        Stmt::For {
            init: Some(Box::new(decl(I, Expr::Integer(0)))),
            condition: Some(condition),
            update: Some(update),
            body: vec![add_element()],
        },
        Stmt::Return(Some(Expr::LocalGet(S)), 0),
    ];
    assert_eq!(
        rewritten(function(sum(vec![add_element(), step()], vec![]))),
        format!("{expected:?}")
    );
}

#[test]
fn a_while_that_a_for_would_change_stays() {
    let when = |s: Stmt| Stmt::If {
        condition: Expr::Bool(true),
        then_branch: vec![s],
        else_branch: None,
    };
    unchanged(
        sum(vec![when(Stmt::Continue), add_element(), step()], vec![]),
        "a continue skips the update",
    );
    unchanged(
        sum(
            vec![
                when(Stmt::LabeledContinue("l".into())),
                add_element(),
                step(),
            ],
            vec![],
        ),
        "a labeled continue may skip it",
    );
    unchanged(
        sum(vec![add_element(), step()], vec![Stmt::Expr(*get(I))]),
        "the counter is read after the loop",
    );
    unchanged(
        sum(vec![add_element(), step(), step()], vec![]),
        "the counter is written twice",
    );
    unchanged(sum(vec![step()], vec![]), "there is nothing but the update");
    let mut late = sum(vec![add_element(), step()], vec![]);
    late[0] = decl(I, *get(A));
    unchanged(late, "the initializer is no literal");
    let mut f = function(sum(vec![add_element(), step()], vec![]));
    f.is_async = true;
    let before = format!("{:?}", f.body);
    assert_eq!(before, rewritten(f), "an async body");
}

#[test]
fn a_continue_of_an_inner_loop_does_not_matter() {
    let inner = Stmt::While {
        condition: Expr::Bool(false),
        body: vec![Stmt::Continue],
    };
    let out = rewritten(function(sum(vec![inner, add_element(), step()], vec![])));
    assert!(out.contains("For {"), "{out}");
}

fn two_stores() -> Vec<Stmt> {
    vec![
        decl(S, Expr::Integer(0)),
        set(S, bin(BinaryOp::Add, get(S), Expr::LocalGet(A))),
        set(S, bin(BinaryOp::UShr, get(S), Expr::Integer(0))),
        Stmt::Return(Some(Expr::LocalGet(S)), 0),
    ]
}

#[test]
fn a_coerced_store_is_one_store() {
    let expected = vec![
        decl(S, Expr::Integer(0)),
        set(
            S,
            bin(
                BinaryOp::UShr,
                Box::new(bin(BinaryOp::Add, get(S), Expr::LocalGet(A))),
                Expr::Integer(0),
            ),
        ),
        Stmt::Return(Some(Expr::LocalGet(S)), 0),
    ];
    assert_eq!(rewritten(function(two_stores())), format!("{expected:?}"));
}

#[test]
fn a_store_a_throw_can_expose_stays() {
    let mut guarded = two_stores();
    let body = guarded.drain(1..3).collect();
    guarded.insert(
        1,
        Stmt::Try {
            byte_offset: 0,
            body,
            catch: None,
            finally: Some(vec![]),
            forof_completion: None,
        },
    );
    unchanged(guarded, "a try can observe the first store");

    let mut object = two_stores();
    object[1] = set(S, *get(A));
    unchanged(object, "the first value may be an object");

    let mut other = two_stores();
    other[2] = set(S, bin(BinaryOp::UShr, get(S), *get(A)));
    unchanged(other, "the operand is no literal");

    // A binding another function mentions.
    let mut module = Module::new("m");
    module.functions.push(function(two_stores()));
    module
        .functions
        .push(function(vec![Stmt::Expr(Expr::LocalGet(S))]));
    let before = format!("{:?}", module.functions[0].body);
    run(&mut module);
    assert_eq!(before, format!("{:?}", module.functions[0].body));
}

fn fails_with(test: &str, var: &str) {
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!("counted_while::tests::{test}"),
            "--nocapture",
        ])
        .env(var, "0")
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&child.stdout).contains("running 1 test"),
        "the rerun did not find {test}"
    );
    assert!(!child.status.success(), "{test} must fail under {var}=0");
}

#[test]
fn the_off_switches_keep_the_source_form() {
    fails_with(
        "a_counted_while_is_a_for_with_its_counter",
        "PERRY_COUNTED_WHILE",
    );
    fails_with("a_coerced_store_is_one_store", "PERRY_COERCED_STORE");
}
