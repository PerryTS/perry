//! The function expressions whose body never reads its own function object.
//!
//! A body's first parameter is the function object it runs for: it holds the
//! captured variables, the lexical `this` and `new.target` of an arrow, and it
//! is the callee of `arguments`, the owner of a generator's instances and the
//! home of a method. A body that asks for none of these runs the same without
//! one, so a call that is proven to run it needs no function object in hand
//! (`lower_call::proto_call`). `compile_closure` holds every such body to it
//! (`FnCtx::closure_object_unread`).

use std::collections::{HashMap, HashSet};

use perry_hir::{Expr, Stmt};

pub(super) fn env_free_closures(
    closures: &[(u32, Expr)],
    module_globals: &HashMap<u32, String>,
    scope_map: &crate::scope_env::ScopeMap,
) -> HashSet<u32> {
    closures
        .iter()
        .filter(|(_, c)| env_free(c, module_globals, scope_map))
        .map(|(id, _)| *id)
        .collect()
}

fn env_free(
    closure: &Expr,
    module_globals: &HashMap<u32, String>,
    scope_map: &crate::scope_env::ScopeMap,
) -> bool {
    let Expr::Closure {
        params,
        body,
        captures,
        captures_this: false,
        captures_new_target: false,
        enclosing_class: None,
        is_generator: false,
        ..
    } = closure
    else {
        return false;
    };
    params
        .iter()
        .all(|p| !p.is_rest && p.arguments_object.is_none())
        && !perry_hir::analysis::body_reads_new_target(body)
        && !body_names_function_object(params, body)
        && crate::type_analysis::compute_auto_captures_with_globals(
            params,
            body,
            captures,
            module_globals,
            scope_map,
        )
        .is_empty()
}

/// Whether the body, nested functions left out, holds an operation whose
/// lowering takes the running function object.
fn body_names_function_object(params: &[perry_hir::Param], body: &[Stmt]) -> bool {
    let mut found = false;
    let mut look = |e: &Expr| {
        found |= matches!(
            e,
            Expr::LinkGeneratorPrototype { .. }
                | Expr::ClassMethodHome { .. }
                | Expr::CurrentStepClosure
        );
    };
    for e in params.iter().filter_map(|p| p.default.clone()) {
        perry_hir::tdz_check::for_each_stmts_expr_shallow(&[Stmt::Expr(e)], &mut look);
    }
    perry_hir::tdz_check::for_each_stmts_expr_shallow(body, &mut look);
    found
}
