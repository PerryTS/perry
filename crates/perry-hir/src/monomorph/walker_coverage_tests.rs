//! Monomorphization reaches generic calls under every `Expr` variant, not
//! only the ones its walkers enumerate (#10654). `Math.sin(…)` lowers to
//! `Expr::MathSin`, which none of them names.

use crate::ir::{Expr, Function, Module, Stmt};
use crate::lower::expr_function::closure_type_params_tests::lower_src;
use crate::types::Type;

fn monomorphized(src: &str) -> Module {
    let mut module = lower_src(src);
    super::monomorphize_module(&mut module);
    module
}

fn function<'m>(module: &'m Module, name: &str) -> &'m Function {
    module
        .functions
        .iter()
        .find(|f| f.name == name)
        .unwrap_or_else(|| panic!("no function `{name}`"))
}

/// Every `Call` in `stmts` (outside nested closures).
fn calls(stmts: &[Stmt]) -> Vec<&Expr> {
    fn expr<'a>(e: &'a Expr, out: &mut Vec<&'a Expr>) {
        if matches!(e, Expr::Call { .. }) {
            out.push(e);
        }
        crate::walker::walk_expr_children(e, &mut |child| expr(child, out));
    }
    let mut out = Vec::new();
    for stmt in stmts {
        crate::walker::stmt_any_expr(stmt, &mut |e| {
            expr(e, &mut out);
            false
        });
    }
    out
}

const GENERIC_UNDER_SIN: &str = "function id<T>(x: T): T { return x; }
    function f(): number { return Math.sin(id<number>(1)); }";

#[test]
fn a_generic_call_under_an_unlisted_variant_is_specialized() {
    let module = monomorphized(GENERIC_UNDER_SIN);
    assert!(
        module.functions.iter().any(|f| f.name.starts_with("id$")),
        "{:?}",
        module.functions.iter().map(|f| &f.name).collect::<Vec<_>>()
    );
}

#[test]
fn a_generic_call_under_an_unlisted_variant_targets_its_specialization() {
    let module = monomorphized(GENERIC_UNDER_SIN);
    let generic = function(&module, "id").id;
    let callees: Vec<_> = calls(&function(&module, "f").body)
        .into_iter()
        .filter_map(|call| match call {
            Expr::Call { callee, .. } => match callee.as_ref() {
                Expr::FuncRef(id) => Some(*id),
                _ => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(callees.len(), 1, "{callees:?}");
    assert_ne!(callees[0], generic, "the call still targets generic `id`");
}

#[test]
fn a_forward_call_under_an_unlisted_variant_is_padded() {
    let module = monomorphized(
        "function f(): number { return Math.sin(g(1)); }
        function g(a: number, b?: number): number { return a; }",
    );
    let arg_counts: Vec<usize> = calls(&function(&module, "f").body)
        .into_iter()
        .map(|call| match call {
            Expr::Call { args, .. } => args.len(),
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(arg_counts, vec![2]);
}

#[test]
fn a_specialized_body_substitutes_under_an_unlisted_variant() {
    let module = monomorphized(
        "function id<T>(x: T): T { return x; }
        function g<T>(x: T): number { return Math.sin(id<T>(x)); }
        function f(): number { return g<number>(1); }",
    );
    let specialized = module
        .functions
        .iter()
        .find(|f| f.name.starts_with("g$"))
        .expect("g is specialized");
    let type_args: Vec<&Vec<Type>> = calls(&specialized.body)
        .into_iter()
        .map(|call| match call {
            Expr::Call { type_args, .. } => type_args,
            _ => unreachable!(),
        })
        .collect();
    assert!(
        type_args.iter().all(|args| !args
            .iter()
            .any(crate::monomorph::infer::type_contains_type_var)),
        "{type_args:?}"
    );
}
