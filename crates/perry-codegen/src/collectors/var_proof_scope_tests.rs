//! Which `var`s keep their declarator's proof past its statement list, and
//! what the lowering does with the answer.

use perry_hir::types::Type;
use perry_hir::{BinaryOp, CompareOp, Expr, Function, Module, Param, Stmt};

use super::{ProofScope, collect};
use crate::{CompileOptions, compile_module};

const C: u32 = 1;
const W: u32 = 2;

fn var(init: Expr) -> Stmt {
    Stmt::Let {
        lexical: false,
        byte_offset: 0,
        id: W,
        name: "w".to_string(),
        ty: Type::Any,
        mutable: true,
        init: Some(init),
    }
}

fn hoisted() -> Stmt {
    var(Expr::Undefined)
}

fn when_c(then_branch: Vec<Stmt>, else_branch: Option<Vec<Stmt>>) -> Stmt {
    Stmt::If {
        condition: Expr::LocalGet(C),
        then_branch,
        else_branch,
    }
}

fn while_c(body: Vec<Stmt>) -> Stmt {
    Stmt::While {
        condition: Expr::LocalGet(C),
        body,
    }
}

fn read() -> Stmt {
    Stmt::Expr(Expr::LocalGet(W))
}

fn is_undefined(e: Expr) -> Expr {
    Expr::Compare {
        byte_offset: 0,
        op: CompareOp::Eq,
        left: Box::new(e),
        right: Box::new(Expr::Undefined),
    }
}

/// `function f(c) { <body> }`, called from module init.
fn module(body: Vec<Stmt>) -> Module {
    let mut module = Module::new("var_proof_scope");
    module.init.push(Stmt::Expr(Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::FuncRef(1)),
        args: vec![Expr::Bool(false)],
        type_args: Vec::new(),
        byte_offset: 0,
        callee_text: None,
    }));
    module.functions.push(Function {
        byte_offset: 0,
        id: 1,
        name: "f".to_string(),
        type_params: Vec::new(),
        params: vec![Param {
            byte_offset: 0,
            id: C,
            name: "c".to_string(),
            ty: Type::Any,
            default: None,
            decorators: Vec::new(),
            is_rest: false,
            optional: false,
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
    });
    module
}

fn scope(body: Vec<Stmt>) -> Option<ProofScope> {
    collect(&module(body)).get(&W).copied()
}

fn ir(body: Vec<Stmt>) -> String {
    let opts = CompileOptions {
        emit_ir_only: true,
        output_type: "executable".to_string(),
        is_entry_module: true,
        ..Default::default()
    };
    let ir = String::from_utf8(compile_module(&module(body), opts).expect("codegen")).unwrap();
    ir.split("\ndefine ")
        .find(|f| f.lines().next().is_some_and(|l| l.contains("__f")))
        .expect("the body of f")
        .to_string()
}

/// The boolean picked by a compare; a folded test returns a constant.
fn tests_undefined(ir: &str) -> bool {
    ir.lines()
        .any(|l| l.contains("select i1") && l.contains(crate::nanbox::TAG_TRUE_I64))
}

#[test]
fn a_read_the_declarator_does_not_dominate_ends_the_proof_with_its_list() {
    let three = || var(Expr::Integer(3));
    let after = |s: Stmt| vec![hoisted(), s, read()];
    assert_eq!(
        scope(after(when_c(vec![three()], None))),
        Some(ProofScope::List)
    );
    assert_eq!(scope(after(while_c(vec![three()]))), Some(ProofScope::List));
    // The read of the first iteration is before the declarator.
    assert_eq!(
        scope(vec![hoisted(), while_c(vec![read(), three()])]),
        Some(ProofScope::List)
    );
}

#[test]
fn a_dominated_read_keeps_the_proof() {
    let three = || var(Expr::Integer(3));
    assert_eq!(scope(vec![hoisted(), three(), read()]), None);
    assert_eq!(scope(vec![hoisted(), while_c(vec![three(), read()])]), None);
    // The path without the declarator does not reach the read.
    let leaves = when_c(vec![three()], Some(vec![Stmt::Return(None, 0)]));
    assert_eq!(scope(vec![hoisted(), leaves, read()]), None);
}

#[test]
fn two_declarators_prove_nothing_about_each_others_reads() {
    let (s, n) = (|| var(Expr::String("s".into())), || var(Expr::Integer(3)));
    let arms = when_c(vec![s()], Some(vec![n()]));
    assert_eq!(scope(vec![hoisted(), arms, read()]), Some(ProofScope::List));
    // The loop's read sees the string first and the number after it.
    let again = while_c(vec![read(), when_c(vec![n()], None)]);
    assert_eq!(
        scope(vec![hoisted(), s(), again]),
        Some(ProofScope::Nowhere)
    );
    let straight = while_c(vec![n(), read()]);
    assert_eq!(
        scope(vec![hoisted(), s(), straight]),
        Some(ProofScope::List)
    );
}

#[test]
fn an_undefined_test_after_a_conditional_declarator_is_not_folded() {
    let test = |ends: bool| {
        ir(vec![
            hoisted(),
            when_c(
                vec![var(Expr::Integer(3))],
                ends.then(|| vec![Stmt::Return(None, 0)]),
            ),
            Stmt::Return(Some(is_undefined(Expr::LocalGet(W))), 0),
        ])
    };
    let open = test(false);
    assert!(tests_undefined(&open), "{open}");
    // Every path to the read ran the declarator: the test stays folded.
    let dominated = test(true);
    assert!(!tests_undefined(&dominated), "{dominated}");
}

#[test]
fn a_sum_after_two_declarators_is_dynamic() {
    let sum = Expr::Binary {
        byte_offset: 0,
        op: BinaryOp::Add,
        left: Box::new(Expr::LocalGet(W)),
        right: Box::new(Expr::Integer(1)),
    };
    let ir = ir(vec![
        hoisted(),
        when_c(
            vec![var(Expr::String("s".into()))],
            Some(vec![var(Expr::Integer(3))]),
        ),
        Stmt::Return(Some(sum), 0),
    ]);
    assert!(ir.contains("js_dynamic_string_or_number_add"), "{ir}");
}

#[test]
fn an_array_length_folds_only_where_one_literal_is_the_value() {
    let array = |n: i64| var(Expr::Array((0..n).map(Expr::Integer).collect(), None));
    let folded = |body: Vec<Stmt>| {
        let none = (Default::default(), Default::default());
        crate::collectors::escape_arrays::collect_non_escaping_arrays(&body, &none.0, &none.1)
            .contains_key(&W)
    };
    let length = || {
        Stmt::Expr(Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::LocalGet(W)),
            property: "length".to_string(),
            byte_offset: 0,
        })
    };
    assert!(folded(vec![hoisted(), array(3), length()]));
    assert!(!folded(vec![
        hoisted(),
        when_c(vec![array(3)], None),
        length()
    ]));
    assert!(!folded(vec![hoisted(), array(1), length(), array(2)]));
}
