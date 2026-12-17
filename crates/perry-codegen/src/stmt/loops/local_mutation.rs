//! Whether a statement or expression may write a given local.

pub(in crate::stmt) fn stmts_mutate_local(stmts: &[perry_hir::Stmt], local_id: u32) -> bool {
    stmts.iter().any(|stmt| stmt_mutates_local(stmt, local_id))
}

fn stmt_mutates_local(stmt: &perry_hir::Stmt, local_id: u32) -> bool {
    use perry_hir::Stmt;
    if perry_hir::walker::stmt_writes_local_itself(stmt, local_id) {
        return true;
    }
    match stmt {
        Stmt::Let { init, .. } => init
            .as_ref()
            .is_some_and(|expr| expr_mutates_local(expr, local_id)),
        Stmt::Expr(expr) | Stmt::Return(Some(expr), _) | Stmt::Throw(expr) => {
            expr_mutates_local(expr, local_id)
        }
        Stmt::Return(None, _)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => false,
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_mutates_local(condition, local_id)
                || stmts_mutate_local(then_branch, local_id)
                || else_branch
                    .as_ref()
                    .is_some_and(|body| stmts_mutate_local(body, local_id))
        }
        Stmt::While { condition, body } => {
            expr_mutates_local(condition, local_id) || stmts_mutate_local(body, local_id)
        }
        Stmt::DoWhile { body, condition } => {
            stmts_mutate_local(body, local_id) || expr_mutates_local(condition, local_id)
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            init.as_ref()
                .is_some_and(|stmt| stmt_mutates_local(stmt.as_ref(), local_id))
                || condition
                    .as_ref()
                    .is_some_and(|expr| expr_mutates_local(expr, local_id))
                || update
                    .as_ref()
                    .is_some_and(|expr| expr_mutates_local(expr, local_id))
                || stmts_mutate_local(body, local_id)
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            stmts_mutate_local(body, local_id)
                || catch
                    .as_ref()
                    .is_some_and(|catch| stmts_mutate_local(&catch.body, local_id))
                || finally
                    .as_ref()
                    .is_some_and(|body| stmts_mutate_local(body, local_id))
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            expr_mutates_local(discriminant, local_id)
                || cases.iter().any(|case| {
                    case.test
                        .as_ref()
                        .is_some_and(|expr| expr_mutates_local(expr, local_id))
                        || stmts_mutate_local(&case.body, local_id)
                })
        }
        Stmt::Labeled { body, .. } => stmt_mutates_local(body.as_ref(), local_id),
    }
}

pub(in crate::stmt) fn expr_mutates_local(expr: &perry_hir::Expr, local_id: u32) -> bool {
    use perry_hir::Expr;
    if perry_hir::walker::expr_writes_local_itself(expr, local_id) {
        return true;
    }
    match expr {
        Expr::LocalSet(_, value) => expr_mutates_local(value, local_id),
        Expr::Update { .. } => false,
        Expr::Closure { params, body, .. } => {
            params.iter().any(|param| {
                param
                    .default
                    .as_ref()
                    .is_some_and(|expr| expr_mutates_local(expr, local_id))
            }) || stmts_mutate_local(body, local_id)
        }
        _ => {
            let mut found = false;
            perry_hir::walker::walk_expr_children(expr, &mut |child| {
                if !found && expr_mutates_local(child, local_id) {
                    found = true;
                }
            });
            found
        }
    }
}

#[cfg(test)]
mod tests {
    use perry_hir::{types::Type, Expr, Stmt};

    fn let_of(id: u32, init: Expr) -> Stmt {
        Stmt::Let {
            id,
            name: "a".into(),
            ty: Type::Any,
            mutable: true,
            init: Some(init),
            byte_offset: 0,
            lexical: false,
        }
    }

    /// `var a = [..8]; for (...) { if (c) { var a = [1, 2]; } }`: the `var`
    /// declarator in the loop is a `Let` of the walked local and writes it.
    #[test]
    fn a_var_declarator_in_the_loop_mutates_the_local() {
        let body = vec![Stmt::If {
            condition: Expr::Bool(true),
            then_branch: vec![let_of(7, Expr::Integer(2))],
            else_branch: None,
        }];
        assert!(super::stmts_mutate_local(&body, 7));
        assert!(!super::stmts_mutate_local(&body, 8));
    }
}
