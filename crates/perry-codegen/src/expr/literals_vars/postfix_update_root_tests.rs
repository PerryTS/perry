//! #15566: postfix `v++` / `v--` on a local that is not proven a Number
//! returns its ToNumeric value, a BigInt pointer for a BigInt local. That value
//! is live across `js_numeric_step`, which allocates the stepped BigInt, so it
//! is held in a root slot across the call and the result is reloaded from it.
//! A prefix update and a discarded postfix update keep no such root.
use crate::expr::class_field_barrier_tests::ir_opts;
use crate::{compile_module, CompileOptions};
use perry_hir::types::Type;
use perry_hir::{Expr, Function, Module, ModuleInitKind, Param, Stmt, UpdateOp};

const V: u32 = 1;
const BUMP: u32 = 2;

fn opts() -> CompileOptions {
    let mut o = ir_opts();
    o.is_entry_module = false;
    o
}

fn update(prefix: bool) -> Expr {
    Expr::Update {
        id: V,
        op: UpdateOp::Increment,
        prefix,
    }
}

/// `function probe(v: any) { <body> }`.
fn probe(body: Vec<Stmt>) -> Function {
    Function {
        byte_offset: 0,
        id: 1,
        name: "probe".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: V,
            name: "v".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            arguments_object: None,
        }],
        return_type: Type::Any,
        body,
        is_async: false,
        is_generator: false,
        is_strict: true,
        is_exported: true,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    }
}

/// The `define` blocks of `f` that reach `js_numeric_step`.
fn stepping_functions(f: Function) -> Vec<String> {
    let mut m = Module::new("postfix_update_root.ts");
    m.functions = vec![f];
    m.init_kind = ModuleInitKind::Eager;
    let ir =
        String::from_utf8(compile_module(&m, opts()).expect("module compiles")).expect("UTF-8 IR");
    let out: Vec<String> = ir
        .split("\ndefine ")
        .skip(1)
        .map(|f| f.split("\n}\n").next().unwrap_or(f).to_string())
        .filter(|f| f.contains("@js_numeric_step("))
        .collect();
    assert!(
        !out.is_empty(),
        "no function reaches js_numeric_step:\n{ir}"
    );
    out
}

/// Whether the `js_to_numeric` result is stored to a slot before
/// `js_numeric_step` and that slot is loaded after it, so the value the
/// update yields is the one the collector can relocate. A native root stores
/// the value through its `bitcast`/`inttoptr` to `ptr addrspace(1)`.
fn old_value_rooted_across_step(body: &str) -> bool {
    let lines: Vec<&str> = body.lines().map(str::trim).collect();
    let Some(coerced) = lines
        .iter()
        .find(|l| l.contains("@js_to_numeric("))
        .and_then(|l| l.split(' ').next())
    else {
        return false;
    };
    let Some(step) = lines.iter().position(|l| l.contains("@js_numeric_step(")) else {
        return false;
    };
    let names = |l: &str| -> Vec<String> {
        l.split([' ', ',', '(', ')'])
            .filter(|t| t.starts_with('%'))
            .map(str::to_string)
            .collect()
    };
    let mut aliases = vec![coerced.to_string()];
    let mut slots = Vec::new();
    for l in &lines[..step] {
        let operands = names(l);
        let Some(value) = operands.iter().find(|n| aliases.contains(n)).cloned() else {
            continue;
        };
        if l.starts_with("store ") {
            slots.extend(operands.into_iter().filter(|n| *n != value));
        } else if l.contains(" = bitcast ") || l.contains(" = inttoptr ") {
            aliases.extend(operands.first().cloned());
        }
    }
    lines[step..].iter().any(|l| {
        l.contains(" = load ")
            && names(l.split(" = load ").nth(1).unwrap_or(""))
                .iter()
                .any(|n| slots.contains(n))
    })
}

#[test]
fn postfix_update_result_is_rooted_across_the_numeric_step() {
    for body in stepping_functions(probe(vec![Stmt::Return(Some(update(false)), 0)])) {
        assert!(
            old_value_rooted_across_step(&body),
            "the postfix result must be stored to a root before js_numeric_step and reloaded after it:\n{body}"
        );
    }
}

/// `function probe(v: any) { const bump = () => v++; bump(); return v++; }`:
/// `v` is captured and mutated, so it is boxed; the closure takes the captured
/// arm and `probe` the boxed-local arm.
#[test]
fn captured_and_boxed_postfix_results_are_rooted_across_the_numeric_step() {
    let closure = Expr::Closure {
        type_params: Vec::new(),
        byte_offset: 0,
        func_id: 3,
        params: Vec::new(),
        return_type: Type::Any,
        body: vec![Stmt::Return(Some(update(false)), 0)],
        captures: vec![V],
        mutable_captures: vec![V],
        captures_this: false,
        captures_new_target: false,
        construct_only: false,
        enclosing_class: None,
        is_arrow: true,
        is_async: false,
        is_generator: false,
        is_strict: true,
    };
    let bodies = stepping_functions(probe(vec![
        Stmt::Let {
            lexical: true,
            byte_offset: 0,
            id: BUMP,
            name: "bump".to_string(),
            ty: Type::Any,
            mutable: false,
            init: Some(closure),
        },
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::LocalGet(BUMP)),
            args: Vec::new(),
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
        Stmt::Return(Some(update(false)), 0),
    ]));
    assert_eq!(
        bodies.len(),
        2,
        "both probe and the closure step v:\n{bodies:#?}"
    );
    for body in bodies {
        assert!(
            old_value_rooted_across_step(&body),
            "the postfix result must be stored to a root before js_numeric_step and reloaded after it:\n{body}"
        );
    }
}

#[test]
fn prefix_and_discarded_updates_keep_no_old_value_root() {
    let prefix = vec![Stmt::Return(Some(update(true)), 0)];
    let discarded = vec![
        Stmt::Expr(update(false)),
        Stmt::Return(Some(Expr::LocalGet(V)), 0),
    ];
    for body in [prefix, discarded] {
        for ir in stepping_functions(probe(body)) {
            assert!(
                !old_value_rooted_across_step(&ir),
                "the old value is not the result, so it needs no root:\n{ir}"
            );
        }
    }
}
