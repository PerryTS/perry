//! Rule R-GUARD-BIND on hand-built HIR: the rewrite, each near miss, and its
//! place in `post_inline_cleanups`.
use super::*;
use perry_hir::{ArgumentsObjectMeta, Param};

const N: LocalId = 1;
const X: LocalId = 2;
const R: LocalId = 3;
const Q: LocalId = 7;
/// The id the pass mints in these bodies (one past the largest, where no
/// `Q` is declared).
const B: LocalId = 4;

fn param(id: LocalId, ty: Type) -> Param {
    Param {
        id,
        name: format!("p{id}"),
        ty,
        default: None,
        decorators: vec![],
        is_rest: false,
        optional: false,
        arguments_object: None,
        byte_offset: 0,
    }
}

fn function(params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "guarded".into(),
        type_params: vec![],
        params,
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

fn get(id: LocalId) -> Box<Expr> {
    Box::new(Expr::LocalGet(id))
}

fn sub(left: LocalId, right: LocalId) -> Expr {
    Expr::Binary {
        op: BinaryOp::Sub,
        left: get(left),
        right: get(right),
        byte_offset: 0,
    }
}

fn bind(id: LocalId, init: Expr) -> Stmt {
    Stmt::Let {
        id,
        name: format!("v{id}"),
        ty: Type::Number,
        mutable: false,
        init: Some(init),
        byte_offset: 0,
        lexical: true,
    }
}

fn below_four(left: Expr) -> Expr {
    Expr::Compare {
        op: CompareOp::Lt,
        left: Box::new(left),
        right: Box::new(Expr::Integer(4)),
        byte_offset: 0,
    }
}

fn leave_if(test: Expr) -> Stmt {
    Stmt::If {
        condition: test,
        then_branch: vec![Stmt::Return(Some(Expr::Integer(0)), 0)],
        else_branch: None,
    }
}

fn read(id: LocalId) -> Stmt {
    Stmt::Expr(Expr::Void(get(id)))
}

fn looped(body: Vec<Stmt>) -> Stmt {
    Stmt::While {
        condition: Expr::Bool(true),
        body,
    }
}

/// The binding `id` the pass inserts for parameter `of`.
fn binding(id: LocalId, of: LocalId) -> Stmt {
    Stmt::Let {
        id,
        name: format!("__perry_guard_p{of}_{id}"),
        ty: Type::Number,
        mutable: false,
        init: Some(Expr::LocalGet(of)),
        byte_offset: 0,
        lexical: true,
    }
}

/// The binding of parameter `X`.
fn bound() -> Stmt {
    binding(B, X)
}

/// `(n: any, x: number)`: only `x` can be bound.
fn number_params() -> Vec<Param> {
    vec![param(N, Type::Any), param(X, Type::Number)]
}

/// `const r = n - x; if (r < 4) return 0;` and what follows.
fn named(rest: Vec<Stmt>) -> Vec<Stmt> {
    let mut body = vec![bind(R, sub(N, X)), leave_if(below_four(Expr::LocalGet(R)))];
    body.extend(rest);
    body
}

fn module_of(f: Function) -> Module {
    let mut module = Module::new("guarded");
    module.functions.push(f);
    module
}

fn optimize(f: Function) -> Vec<Stmt> {
    let mut module = module_of(f);
    run(&mut module);
    module.functions.remove(0).body
}

fn text(body: &[Stmt]) -> String {
    format!("{body:?}")
}

fn unchanged(f: Function) {
    let before = text(&f.body);
    assert_eq!(text(&optimize(f)), before);
}

#[test]
fn the_reads_behind_a_named_difference_guard_take_the_binding() {
    let got = optimize(function(
        number_params(),
        named(vec![read(X), looped(vec![read(X), read(N)])]),
    ));
    // The binding is a statement of the body's own list; the loop keeps its
    // shape and only reads the new name.
    let mut want = named(vec![bound()]);
    want.extend([read(B), looped(vec![read(B), read(N)])]);
    assert_eq!(text(&got), text(&want));
}

#[test]
fn the_direct_test_and_the_last_guard_of_the_run_count() {
    // `if (n - x < 4) return 0; const r = n - x; if (r < 4) return 0;`:
    // the binding follows the second guard, and the let between still
    // reads the parameter.
    let got = optimize(function(
        number_params(),
        vec![
            leave_if(below_four(sub(N, X))),
            bind(R, sub(N, X)),
            leave_if(below_four(Expr::LocalGet(R))),
            read(X),
        ],
    ));
    let want = vec![
        leave_if(below_four(sub(N, X))),
        bind(R, sub(N, X)),
        leave_if(below_four(Expr::LocalGet(R))),
        bound(),
        read(B),
    ];
    assert_eq!(text(&got), text(&want));
}

#[test]
fn the_minuend_of_the_tested_difference_is_left_alone() {
    // `n - x < 4` bounds `x` by `n`; `n` only from below, by a variable.
    let got = optimize(function(
        vec![param(N, Type::Number), param(X, Type::Number)],
        named(vec![read(X), read(N)]),
    ));
    let mut want = named(vec![binding(4, X)]);
    want.extend([read(4), read(N)]);
    assert_eq!(text(&got), text(&want));
}

#[test]
fn a_written_parameter_is_left_alone() {
    let write = Stmt::Expr(Expr::LocalSet(X, Box::new(Expr::Integer(1))));
    unchanged(function(number_params(), named(vec![read(X), write])));
}

#[test]
fn a_captured_parameter_is_left_alone() {
    // Another function's capture list names it (a closure body lifted out).
    let mut module = module_of(function(number_params(), named(vec![read(X)])));
    let mut other = function(vec![], vec![]);
    other.id = 2;
    other.captures = vec![X];
    module.functions.push(other);
    let before = text(&module.functions[0].body);
    run(&mut module);
    assert_eq!(text(&module.functions[0].body), before);
}

#[test]
fn an_arguments_object_keeps_every_parameter() {
    let mut params = number_params();
    params[0].arguments_object = Some(ArgumentsObjectMeta {
        strict: false,
        simple_parameters: true,
        mapped_parameter_ids: vec![(0, N), (1, X)],
        restricted_callee: false,
    });
    unchanged(function(params, named(vec![read(X)])));
}

#[test]
fn a_guard_that_does_not_leave_binds_nothing() {
    let stay = Stmt::If {
        condition: below_four(Expr::LocalGet(R)),
        then_branch: vec![read(N)],
        else_branch: None,
    };
    unchanged(function(
        number_params(),
        vec![bind(R, sub(N, X)), stay, read(X)],
    ));
}

#[test]
fn a_statement_before_the_guard_ends_the_run() {
    unchanged(function(
        number_params(),
        vec![
            bind(R, sub(N, X)),
            read(N),
            leave_if(below_four(Expr::LocalGet(R))),
            read(X),
        ],
    ));
}

#[test]
fn async_and_generator_bodies_are_left_alone() {
    for which in 0..3 {
        let mut f = function(number_params(), named(vec![read(X)]));
        match which {
            0 => f.is_async = true,
            1 => f.is_generator = true,
            _ => f.was_plain_async = true,
        }
        unchanged(f);
    }
}

#[test]
fn a_parameter_not_declared_number_or_not_plain_is_left_alone() {
    unchanged(function(
        vec![param(N, Type::Any), param(X, Type::Any)],
        named(vec![read(X)]),
    ));
    let mut params = number_params();
    params[1].default = Some(Expr::Integer(0));
    unchanged(function(params, named(vec![read(X)])));
    let mut params = number_params();
    params[1].is_rest = true;
    unchanged(function(params, named(vec![read(X)])));
}

#[test]
fn a_guard_with_no_read_behind_it_binds_nothing() {
    unchanged(function(number_params(), named(vec![read(N)])));
}

/// `if (x < lo) return lo; if (x > hi) return hi; <tail>`
fn clamp(lo: Expr, hi: Expr, tail: Expr) -> Vec<Stmt> {
    let leave = |op, bound: Expr| Stmt::If {
        condition: Expr::Compare {
            op,
            left: get(X),
            right: Box::new(bound.clone()),
            byte_offset: 0,
        },
        then_branch: vec![Stmt::Return(Some(bound), 0)],
        else_branch: None,
    };
    vec![
        leave(CompareOp::Lt, lo),
        leave(CompareOp::Gt, hi),
        Stmt::Return(Some(tail), 0),
    ]
}

#[test]
fn a_clamp_helper_keeps_the_body_codegen_knows() {
    let number = |id| param(id, Type::Number);
    unchanged(function(
        vec![number(X), number(N), number(R)],
        clamp(Expr::LocalGet(N), Expr::LocalGet(R), Expr::LocalGet(X)),
    ));
    let to_byte = |op| {
        let tail = Expr::Binary {
            op,
            left: get(X),
            right: Box::new(Expr::Integer(0)),
            byte_offset: 0,
        };
        let body = clamp(Expr::Integer(0), Expr::Integer(255), tail);
        function(vec![number(X)], body)
    };
    unchanged(to_byte(BinaryOp::BitOr));
    // Another tail is another function: its read takes the binding.
    assert_eq!(optimize(to_byte(BinaryOp::BitAnd)).len(), 4);
}

/// `const r = n - x; const q = r; if (q < 4) return 0; x;`: the guard tests
/// a copy of the difference, the shape an inlined call leaves.
fn through_a_copy() -> Function {
    function(
        number_params(),
        vec![
            bind(R, sub(N, X)),
            bind(Q, Expr::LocalGet(R)),
            leave_if(below_four(Expr::LocalGet(Q))),
            read(X),
        ],
    )
}

#[test]
fn the_pass_runs_after_the_copy_fold() {
    // Alone, the pass does not see the difference behind the copy.
    unchanged(through_a_copy());
    // In `post_inline_cleanups`, `scoped_copies` has folded the copy by the
    // time the pass runs: the guard tests the difference and the binding is
    // made. With the two passes the other way round it would not be.
    let mut module = module_of(through_a_copy());
    crate::post_inline_cleanups(&mut module);
    let want = named(vec![bound(), read(B)]);
    assert_eq!(text(&module.functions[0].body), text(&want));
    // And the copy fold leaves the binding alone when it runs again: the
    // source is a parameter, not a `let`.
    crate::scoped_copies::run(&mut module);
    assert_eq!(text(&module.functions[0].body), text(&want));
}

#[test]
fn the_off_switch_is_read() {
    // `PERRY_GUARD_BIND=0` in a child process: the positive test must fail
    // there (the body stays as it is).
    const CHILD: &str = "PERRY_GUARD_BIND_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return;
    }
    let out = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args([
            "--exact",
            "guard_bind::tests::the_reads_behind_a_named_difference_guard_take_the_binding",
        ])
        .env("PERRY_GUARD_BIND", "0")
        .env(CHILD, "1")
        .output()
        .expect("child runs");
    assert!(!out.status.success(), "the switch must turn the pass off");
}
