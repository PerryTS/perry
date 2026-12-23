use std::collections::HashSet;

pub fn collect_closure_refs_in_stmts<'a>(
    stmts: &'a [crate::Stmt],
    seen: &mut HashSet<crate::types::FuncId>,
    out: &mut Vec<(crate::types::FuncId, &'a crate::Expr)>,
) {
    for s in stmts {
        match s {
            crate::Stmt::Expr(e) | crate::Stmt::Throw(e) => {
                collect_closure_refs_in_expr(e, seen, out);
            }
            crate::Stmt::Return(opt, _) => {
                if let Some(e) = opt {
                    collect_closure_refs_in_expr(e, seen, out);
                }
            }
            crate::Stmt::Let { init, .. } => {
                if let Some(e) = init {
                    collect_closure_refs_in_expr(e, seen, out);
                }
            }
            crate::Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                collect_closure_refs_in_expr(condition, seen, out);
                collect_closure_refs_in_stmts(then_branch, seen, out);
                if let Some(eb) = else_branch {
                    collect_closure_refs_in_stmts(eb, seen, out);
                }
            }
            crate::Stmt::While { condition, body } => {
                collect_closure_refs_in_expr(condition, seen, out);
                collect_closure_refs_in_stmts(body, seen, out);
            }
            crate::Stmt::DoWhile { body, condition } => {
                collect_closure_refs_in_stmts(body, seen, out);
                collect_closure_refs_in_expr(condition, seen, out);
            }
            crate::Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init_stmt) = init {
                    collect_closure_refs_in_stmts(std::slice::from_ref(init_stmt), seen, out);
                }
                if let Some(cond) = condition {
                    collect_closure_refs_in_expr(cond, seen, out);
                }
                if let Some(upd) = update {
                    collect_closure_refs_in_expr(upd, seen, out);
                }
                collect_closure_refs_in_stmts(body, seen, out);
            }
            crate::Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                collect_closure_refs_in_expr(discriminant, seen, out);
                for case in cases {
                    if let Some(test) = &case.test {
                        collect_closure_refs_in_expr(test, seen, out);
                    }
                    collect_closure_refs_in_stmts(&case.body, seen, out);
                }
            }
            crate::Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                collect_closure_refs_in_stmts(body, seen, out);
                if let Some(c) = catch {
                    collect_closure_refs_in_stmts(&c.body, seen, out);
                }
                if let Some(f) = finally {
                    collect_closure_refs_in_stmts(f, seen, out);
                }
            }
            crate::Stmt::Labeled { body, .. } => {
                collect_closure_refs_in_stmts(std::slice::from_ref(body.as_ref()), seen, out);
            }
            _ => {}
        }
    }
}

pub fn collect_closure_refs_in_expr<'a>(
    e: &'a crate::Expr,
    seen: &mut HashSet<crate::types::FuncId>,
    out: &mut Vec<(crate::types::FuncId, &'a crate::Expr)>,
) {
    use crate::Expr;

    // Step 1 — register `e` itself when it's a closure, and descend into
    // its body. The centralized walker (Step 2) only visits direct `Expr`
    // children of a `Closure` (its `Param.default` exprs); the body is a
    // `Vec<Stmt>` and is intentionally outside its responsibility per
    // `crate::walker` module docs, so we descend manually here.
    if let Expr::Closure { func_id, body, .. } = e {
        if seen.insert(*func_id) {
            out.push((*func_id, e));
        }
        collect_closure_refs_in_stmts(body, seen, out);
    }

    // Step 2 — recurse into every direct sub-expression by delegating to
    // the centralized exhaustive walker.
    //
    // A hand-written match with a `_ => {}` catch-all drops closures hidden inside variants
    // such as `Expr::NetCreateServer { connection_listener }`, `Expr::ProxyNew { handler }`,
    // `Expr::ProxyApply { args }` and the Reflect.* family, which shows up as "use of
    // undefined value @perry_closure_*" link errors at clang time (#318).
    //
    // Delegating to `walk_expr_children` gives us compile-time
    // enforcement: any new HIR variant added to `ir.rs` becomes a
    // `non-exhaustive match` error in `walker.rs` until it's listed
    // there, as for the four other walker consumers (`substitute_locals`,
    // `find_max_local_id`, `collect_local_refs_expr`, `remap_local_ids_in_expr`).
    crate::walker::walk_expr_children(e, &mut |sub| {
        collect_closure_refs_in_expr(sub, seen, out);
    });
}

// Cross-module `declare`s are not collected by a pre-walker scan: it would miss any
// `Expr::ExternFuncRef` hidden in a variant the walker doesn't recurse into (Closure body,
// ArrayMap callback, Stmt::Try, etc.) and clang would report "use of undefined value
// @perry_fn_*". They are emitted lazily from `lower_call.rs` via `FnCtx.pending_declares`,
// drained back into the module after each compile_function/method/closure/static call.

/// The one definition emitted for each closure FuncId. Creation expressions
/// may be copied, but their body is emitted once in this stable order.
pub fn emitted_closures(module: &crate::Module) -> Vec<(crate::types::FuncId, &crate::Expr)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for f in &module.functions {
        collect_closure_refs_in_stmts(&f.body, &mut seen, &mut out);
    }
    for c in &module.classes {
        for f in c
            .methods
            .iter()
            .chain(c.getters.iter().map(|(_, f)| f))
            .chain(c.setters.iter().map(|(_, f)| f))
            .chain(&c.static_methods)
            .chain(c.computed_members.iter().map(|m| &m.function))
            .chain(&c.constructor)
        {
            collect_closure_refs_in_stmts(&f.body, &mut seen, &mut out);
        }
        for field in c.fields.iter().chain(&c.static_fields) {
            if let Some(e) = &field.init {
                collect_closure_refs_in_expr(e, &mut seen, &mut out);
            }
        }
    }
    collect_closure_refs_in_stmts(&module.init, &mut seen, &mut out);
    out
}

/// Pairs `(creation, body)` of ids that name one binding: a closure literal
/// copied into another frame captures that frame's binding, and the one
/// emitted body names it by its own id. Every fact that decides how the
/// binding is stored must hold for both ids.
pub fn shared_capture_bindings(
    module: &crate::Module,
) -> Vec<(crate::types::LocalId, crate::types::LocalId)> {
    let emitted: std::collections::HashMap<_, _> = emitted_closures(module).into_iter().collect();
    let mut out = Vec::new();
    crate::walker::module_for_each_expr(module, &mut |e| {
        let crate::Expr::Closure {
            func_id, captures, ..
        } = e
        else {
            return;
        };
        let Some(crate::Expr::Closure { captures: body, .. }) = emitted.get(func_id) else {
            return;
        };
        let pairs = captures.iter().zip(body).filter(|(a, b)| a != b);
        out.extend(pairs.map(|(a, b)| (*a, *b)));
    });
    out
}
