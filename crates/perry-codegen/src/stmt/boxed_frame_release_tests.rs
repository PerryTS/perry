//! #10464: an ordinary frame releases the box cells it minted.
//!
//! Each fixture pairs the released shape with the holder the runtime cannot
//! count, so the assertions discriminate in both directions: dropping the
//! frame release loses the positive assertions, releasing too much trips the
//! negative ones.

use perry_hir::types::Type;
use perry_hir::{ArgumentsObjectMeta, Expr, Function, Module, Param, Stmt};

const RELEASE: &str = "call void @js_box_scope_release(i64 ";

fn param(id: u32, name: &str) -> Param {
    Param {
        byte_offset: 0,
        id,
        name: name.into(),
        ty: Type::Any,
        default: None,
        decorators: Vec::new(),
        is_rest: false,
        optional: false,
        arguments_object: None,
    }
}

fn closure(func_id: u32, body: Vec<Stmt>, captures: Vec<u32>) -> Expr {
    Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id,
        params: Vec::new(),
        return_type: Type::Any,
        body,
        mutable_captures: captures.clone(),
        captures,
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: true,
    }
}

fn let_stmt(id: u32, init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id,
        name: format!("v{id}"),
        ty: Type::Any,
        mutable: true,
        init: Some(init),
    }
}

fn function(name: &str, params: Vec<Param>, body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: name.into(),
        type_params: Vec::new(),
        params,
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

fn function_ir(f: Function) -> String {
    let mut module = Module::new("boxed_frame_release.ts");
    let needle = format!("__{}(", f.name);
    module.functions.push(f);
    let ir = String::from_utf8(
        crate::compile_module(&module, super::prealloc_module_global_tests::ir_opts()).unwrap(),
    )
    .unwrap();
    ir.split("\ndefine ")
        .find(|block| block.lines().next().is_some_and(|l| l.contains(&needle)))
        .unwrap_or_else(|| panic!("no define for {needle}:\n{ir}"))
        .to_string()
}

/// Every `ret` of the frame is preceded by one release per slot it names.
fn releases_before_each_ret(ir: &str) -> Vec<usize> {
    let lines: Vec<&str> = ir.lines().collect();
    let mut counts = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("ret ") {
            let mut n = 0;
            for prev in lines[..i].iter().rev() {
                let t = prev.trim_start();
                if t.starts_with("call void @js_shadow_frame_pop") || t.contains("= load i64, ptr")
                {
                    continue;
                }
                if t.starts_with(RELEASE) {
                    n += 1;
                    continue;
                }
                break;
            }
            counts.push(n);
        }
    }
    counts
}

#[test]
fn captured_reassigned_let_is_left_to_gc_at_every_return() {
    // function counter(flag) { let n = 0; const inc = () => { n = 1 };
    //   if (flag) return inc; return n; }
    let body = vec![
        let_stmt(10, Expr::Integer(0)),
        let_stmt(
            11,
            closure(
                2,
                vec![Stmt::Expr(Expr::LocalSet(10, Box::new(Expr::Integer(1))))],
                vec![10],
            ),
        ),
        Stmt::If {
            condition: Expr::LocalGet(1),
            then_branch: vec![Stmt::Return(Some(Expr::LocalGet(11)), 0)],
            else_branch: None,
        },
        Stmt::Return(Some(Expr::LocalGet(10)), 0),
    ];
    let ir = function_ir(function("counter", vec![param(1, "flag")], body));
    assert!(
        ir.contains("call i64 @js_box_alloc_bits("),
        "premise: n is boxed\n{ir}"
    );
    assert!(
        ir.contains("js_closure_alloc_small"),
        "premise: the closure captures the shared box at birth\n{ir}"
    );
    let per_ret = releases_before_each_ret(&ir);
    assert!(per_ret.len() >= 2, "both returns must be lowered:\n{ir}");
    assert!(
        per_ret.iter().all(|n| *n == 0),
        "no return explicitly releases a GC cell ({per_ret:?}):\n{ir}"
    );
    // Outside a loop the declaration runs once: no previous-iteration release.
    let alloc = ir.find("call i64 @js_box_alloc_bits(").unwrap();
    assert!(
        !ir[..alloc].contains(RELEASE),
        "no release before a one-shot mint:\n{ir}"
    );
}

#[test]
fn loop_declaration_allocates_gc_cells_without_manual_release() {
    // while (flag) { let x = 0; keep = () => { x = 1 }; }
    let body = vec![
        Stmt::While {
            condition: Expr::LocalGet(1),
            body: vec![
                let_stmt(20, Expr::Integer(0)),
                let_stmt(
                    21,
                    closure(
                        3,
                        vec![Stmt::Expr(Expr::LocalSet(20, Box::new(Expr::Integer(1))))],
                        vec![20],
                    ),
                ),
            ],
        },
        Stmt::Return(Some(Expr::Undefined), 0),
    ];
    let ir = function_ir(function("looped", vec![param(1, "flag")], body));
    let lines: Vec<&str> = ir.lines().map(str::trim_start).collect();
    let alloc = lines
        .iter()
        .position(|l| l.contains("call i64 @js_box_alloc_bits("))
        .expect("premise: x is boxed");
    assert!(lines[alloc].contains("js_box_alloc_bits"));
    assert!(
        !ir.contains(RELEASE),
        "cells are reclaimed by tracing:\n{ir}"
    );
}

#[test]
fn mapped_arguments_parameter_is_never_released_by_its_frame() {
    // Sloppy `function f(a, b) { const g = () => { a = 1; b = 2 }; return arguments; }`
    // with only `a` mapped: the Arguments object aliases a's cell raw.
    let mut arguments = param(3, "arguments");
    arguments.arguments_object = Some(ArgumentsObjectMeta {
        strict: false,
        simple_parameters: true,
        mapped_parameter_ids: vec![(0, 1)],
        restricted_callee: false,
    });
    let body = vec![
        let_stmt(
            30,
            closure(
                4,
                vec![
                    Stmt::Expr(Expr::LocalSet(1, Box::new(Expr::Integer(1)))),
                    Stmt::Expr(Expr::LocalSet(2, Box::new(Expr::Integer(2)))),
                ],
                vec![1, 2],
            ),
        ),
        Stmt::Return(Some(Expr::LocalGet(3)), 0),
    ];
    let mut f = function(
        "sloppy",
        vec![param(1, "a"), param(2, "b"), arguments],
        body,
    );
    f.is_strict = false;
    let ir = function_ir(f);
    assert!(
        ir.contains("js_arguments_object_map_index"),
        "premise: a is mapped\n{ir}"
    );
    // #11506: the object is born with room for its one alias, so the
    // `map_index` store after it cannot allocate while `args_obj` is a bare
    // register.
    let alloc = ir
        .lines()
        .find(|line| line.contains("@js_arguments_object_alloc_mapped("))
        .unwrap_or_else(|| panic!("a mapped object must be born with its alias room\n{ir}"));
    assert!(
        alloc.trim_end().ends_with("i32 1)"),
        "room for exactly the one mapped parameter: {alloc}"
    );
    assert_eq!(
        ir.matches("call i64 @js_box_alloc_bits(").count(),
        2,
        "premise: both parameters are boxed:\n{ir}"
    );
    let per_ret = releases_before_each_ret(&ir);
    assert!(
        !per_ret.is_empty() && per_ret.iter().all(|n| *n == 0),
        "both parameters are owned by GC ({per_ret:?}):\n{ir}"
    );
}

#[test]
fn plain_async_step_is_born_fresh_with_its_cells() {
    // An activation frame: OWN is named by the step closure's terminal
    // `ReleaseBoxes`, OUTER is an ordinary captured-and-reassigned local.
    const OWN: u32 = 40;
    const OUTER: u32 = 41;
    let step = closure(
        5,
        vec![
            Stmt::Expr(Expr::LocalSet(OUTER, Box::new(Expr::Integer(1)))),
            Stmt::Expr(Expr::LocalSet(OWN, Box::new(Expr::Integer(2)))),
            Stmt::ReleaseBoxes(vec![OWN]),
            Stmt::Return(Some(Expr::Undefined), 0),
        ],
        vec![OWN, OUTER],
    );
    let body = vec![
        Stmt::PreallocateBoxes(vec![OWN]),
        let_stmt(OUTER, Expr::Integer(0)),
        let_stmt(42, step),
        Stmt::Return(Some(Expr::LocalGet(42)), 0),
    ];
    let ir = function_ir(function("activation", Vec::new(), body));
    // OWN is preallocated, so it lives in a (one-slot) scope object; OUTER,
    // with no grouping pass run here, keeps a per-binding box.
    assert_eq!(
        ir.matches("call i64 @js_box_alloc_bits(").count()
            + ir.matches("call i64 @js_scope_alloc(").count(),
        2,
        "premise: both cells are minted by this frame:\n{ir}"
    );
    assert!(
        ir.contains("call i64 @js_closure_alloc_small(")
            && !ir.contains("call i64 @js_closure_alloc_with_captures_singleton("),
        "a cached step closure would keep what its activation last awaited:\n{ir}"
    );
    let per_ret = releases_before_each_ret(&ir);
    assert!(
        !per_ret.is_empty() && per_ret.iter().all(|n| *n == 0),
        "both enclosing and activation cells are GC-owned ({per_ret:?}):\n{ir}"
    );
}
